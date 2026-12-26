package com.tapsay.mic

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.max

enum class ConnectionStatus {
    UNPAIRED,
    CONNECTING,
    CONNECTED,
    DISCONNECTED,
}

data class MainUiState(
    val status: ConnectionStatus = ConnectionStatus.UNPAIRED,
    val pcName: String? = null,
    val channel: ConnectionChannel? = null,
    /** Address currently being attempted, e.g. "192.168.100.120:47654" or "蓝牙 GAME5080". */
    val endpoint: String? = null,
    /** Why the last attempt failed; stays visible until the next attempt succeeds. */
    val error: String? = null,
    val recording: Boolean = false,
    val latched: Boolean = false,
    val aiPolish: Boolean = false,
    val level: Float = 0f,
    val elapsedSeconds: Int = 0,
    val notice: String? = null,
)

/**
 * Coordinates the unified multi-channel [DeviceStore], mDNS fallback, network WebSocket
 * [TapSayClient], Classic Bluetooth [BluetoothTapSayClient], and [AudioCapture].
 */
class MainViewModel(application: Application) : AndroidViewModel(application) {
    private val deviceStore = DeviceStore(application)
    private val uiPrefs = UiPrefs(application)
    private val networkClient = TapSayClient()
    private val btClient = BluetoothTapSayClient(application)
    private val nsdDiscovery = NsdDiscovery(application)

    private val _uiState = MutableStateFlow(MainUiState())
    val uiState: StateFlow<MainUiState> = _uiState.asStateFlow()

    private val _themeMode = MutableStateFlow(uiPrefs.themeMode)
    val themeMode: StateFlow<ThemeMode> = _themeMode.asStateFlow()

    private val _language = MutableStateFlow(uiPrefs.language)
    val language: StateFlow<AppLanguage> = _language.asStateFlow()

    /** Every configured computer, newest first. */
    private val _devices = MutableStateFlow(deviceStore.list())
    val devices: StateFlow<List<Device>> = _devices.asStateFlow()

    /** Computers visible on the main screen switcher. */
    private val _homeDevices = MutableStateFlow(deviceStore.list().filter { it.showOnHome })
    val homeDevices: StateFlow<List<Device>> = _homeDevices.asStateFlow()

    /** Key of the active computer. */
    private val _activeKey = MutableStateFlow(deviceStore.current()?.key)
    val activeKey: StateFlow<String?> = _activeKey.asStateFlow()

    /** System-bonded Bluetooth devices for binding/adding in Settings. */
    private val _btDevices = MutableStateFlow<List<BtDeviceInfo>>(emptyList())
    val btDevices: StateFlow<List<BtDeviceInfo>> = _btDevices.asStateFlow()

    private val _btPermissionGranted = MutableStateFlow(btClient.hasConnectPermission())
    val btPermissionGranted: StateFlow<Boolean> = _btPermissionGranted.asStateFlow()

    private val _btEnabled = MutableStateFlow(btClient.isBluetoothEnabled())
    val btEnabled: StateFlow<Boolean> = _btEnabled.asStateFlow()

    private var activeDevice: Device? = null
    private var activeChannel: ConnectionChannel = ConnectionChannel.LAN
    private var activePairing: Pairing? = null
    private var lastEndpoint: Endpoint? = null

    private var recordStartedAt = 0L
    private var tickerJob: Job? = null
    private var noticeJob: Job? = null
    private var discoveryJob: Job? = null
    private var bootstrapped = false

    private var phase = ConnectPhase.Idle
    private var lastFailure: String? = null
    private var foreground = false

    private enum class ConnectPhase {
        Idle,
        QrAttempt,
        Discovering,
        DiscoveredAttempt,
    }

    private val audioCapture = AudioCapture(
        onFrame = { pcm, rms ->
            if (_uiState.value.recording) {
                val scaled = (rms * RMS_DISPLAY_GAIN).coerceIn(0f, 1f)
                _uiState.update { state ->
                    state.copy(level = max(scaled, state.level * LEVEL_DECAY))
                }
                sendActiveAudio(pcm)
            }
        },
        onError = { message ->
            viewModelScope.launch {
                postNotice(message)
                stopCaptureOnly()
                cancelActiveSession()
            }
        },
    )

    init {
        observeClients()
        bootstrap()
    }

    // ---------------------------------------------------------------- transport dispatch

    private fun isBluetoothActive(): Boolean = activeChannel == ConnectionChannel.BLUETOOTH

    private fun isActiveConnected(): Boolean = if (isBluetoothActive()) {
        btClient.state.value is ClientState.Connected
    } else {
        networkClient.state.value is ClientState.Connected
    }

    private fun startActiveSession(): Boolean {
        val ai = _uiState.value.aiPolish
        return if (isBluetoothActive()) {
            btClient.startSession(ai)
        } else {
            networkClient.startSession(ai)
        }
    }

    fun toggleAiPolish() {
        if (_uiState.value.recording) return
        _uiState.update { it.copy(aiPolish = !it.aiPolish) }
    }

    private fun sendActiveAudio(pcm: ByteArray) {
        if (isBluetoothActive()) btClient.sendAudio(pcm) else networkClient.sendAudio(pcm)
    }

    private fun stopActiveSession() {
        if (isBluetoothActive()) btClient.stopSession() else networkClient.stopSession()
    }

    private fun cancelActiveSession() {
        if (isBluetoothActive()) btClient.cancelSession() else networkClient.cancelSession()
    }

    // ---------------------------------------------------------------- UI actions

    fun sendDirectText(text: String): Boolean {
        if (text.isEmpty()) return false
        if (!isActiveConnected()) {
            postNotice("尚未连接电脑，正在尝试重连")
            reconnect()
            return false
        }
        val ok = if (isBluetoothActive()) {
            btClient.sendText(text)
        } else {
            networkClient.sendText(text)
        }
        if (!ok) postNotice("发送失败，请稍后重试")
        return ok
    }

    fun startRecording(): Boolean {
        if (_uiState.value.recording) return true
        if (!isActiveConnected()) {
            postNotice("尚未连接电脑，正在尝试重连")
            reconnect()
            return false
        }
        if (!startActiveSession()) {
            postNotice("连接已断开，请稍后重试")
            return false
        }

        recordStartedAt = SystemClock.elapsedRealtime()
        noticeJob?.cancel()
        noticeJob = null
        _uiState.update {
            it.copy(
                recording = true,
                latched = false,
                level = 0f,
                elapsedSeconds = 0,
                notice = null,
            )
        }

        if (!audioCapture.start()) {
            stopCaptureOnly()
            stopActiveSession()
            return false
        }

        tickerJob?.cancel()
        tickerJob = viewModelScope.launch {
            while (isActive) {
                val seconds = ((SystemClock.elapsedRealtime() - recordStartedAt) / 1000L).toInt()
                _uiState.update { it.copy(elapsedSeconds = seconds) }
                delay(ELAPSED_TICK_MS)
            }
        }
        return true
    }

    fun latchRecording() {
        if (_uiState.value.recording) {
            _uiState.update { it.copy(latched = true) }
        }
    }

    fun stopRecording() {
        if (!_uiState.value.recording) {
            if (_uiState.value.latched) _uiState.update { it.copy(latched = false) }
            return
        }
        stopCaptureOnly()
        stopActiveSession()
    }

    fun cancelRecording() {
        if (!_uiState.value.recording) {
            if (_uiState.value.latched) _uiState.update { it.copy(latched = false) }
            return
        }
        stopCaptureOnly()
        cancelActiveSession()
        postNotice("已取消，不会上屏")
    }

    fun postNotice(message: String) {
        _uiState.update { it.copy(notice = message) }
        noticeJob?.cancel()
        noticeJob = viewModelScope.launch {
            delay(NOTICE_DURATION_MS)
            _uiState.update { state ->
                if (state.notice == message) state.copy(notice = null) else state
            }
        }
    }

    fun setThemeMode(mode: ThemeMode) {
        uiPrefs.themeMode = mode
        _themeMode.value = mode
    }

    fun setLanguage(lang: AppLanguage) {
        uiPrefs.language = lang
        _language.value = lang
    }

    fun onQrPayload(contents: String) {
        val pairing = PairingStore.parseQr(contents)
        if (pairing == null) {
            postNotice("二维码无效，请扫描电脑端 TapSay 显示的配对二维码")
            return
        }
        if (_uiState.value.recording) stopRecording()
        cancelDiscovery()
        deviceStore.resetDenies()
        val device = deviceStore.upsertNetworkPairing(pairing, makeCurrent = true)
        refreshDevices()
        activate(device, connect = true)
    }

    fun connectManually(host: String, port: Int, secretBase64: String): Boolean {
        val cleanHost = host.trim()
        if (cleanHost.isEmpty()) {
            postNotice("请输入电脑 IP 地址")
            return false
        }
        if (port !in 1..65535) {
            postNotice("端口无效")
            return false
        }
        val secret = Crypto.base64UrlDecode(secretBase64.trim())
        if (secret == null || secret.size != PairingStore.SECRET_SIZE) {
            postNotice("密钥无效，应为 base64url 编码的 32 字节")
            return false
        }
        if (_uiState.value.recording) stopRecording()
        cancelDiscovery()
        deviceStore.resetDenies()
        val pairing = Pairing(cleanHost, port, pairId = "", secret = secret)
        val device = deviceStore.upsertNetworkPairing(pairing, makeCurrent = true)
        refreshDevices()
        activate(device, connect = true)
        return true
    }

    fun reconnect() {
        if (_uiState.value.recording) {
            postNotice("请先结束当前录音")
            return
        }
        val device = activeDevice ?: deviceStore.current()
        if (device == null) {
            _uiState.update { it.copy(status = ConnectionStatus.UNPAIRED, channel = null) }
            postNotice("尚未配对电脑，请在设置中添加")
            return
        }
        activate(device, connect = true)
    }

    /** Short-tap on a home device button: switch to that PC on its remembered channel. */
    fun switchTo(key: String) {
        val device = deviceStore.list().firstOrNull { it.key == key } ?: return
        if (_uiState.value.recording) {
            postNotice("请先结束当前录音")
            return
        }
        if (key == _activeKey.value && isActiveConnected()) return
        activate(device, connect = true)
    }

    /** Long-press menu selection: switch this PC to the chosen channel and remember it. */
    fun switchChannel(key: String, channel: ConnectionChannel) {
        if (_uiState.value.recording) {
            postNotice("请先结束当前录音")
            return
        }
        val updated = deviceStore.setPreferredChannel(key, channel) ?: return
        refreshDevices()
        activate(updated, connect = true)
        postNotice("${updated.label} 已切换到${channel.label}")
    }

    fun setDeviceShowOnHome(key: String, show: Boolean) {
        deviceStore.setShowOnHome(key, show)
        refreshDevices()
    }

    fun renameDevice(key: String, alias: String) {
        deviceStore.setAlias(key, alias)
        refreshDevices()
        activeDevice?.let { cur ->
            if (cur.key == key) {
                _devices.value.firstOrNull { it.key == key }?.let { activeDevice = it }
            }
        }
    }

    fun removeChannel(key: String, channel: ConnectionChannel) {
        if (_uiState.value.recording) {
            postNotice("请先结束当前录音")
            return
        }
        val wasActive = key == _activeKey.value && activeChannel == channel
        deviceStore.removeChannel(key, channel)
        refreshDevices()
        if (wasActive) {
            pauseAllTransports()
            val updated = _devices.value.firstOrNull { it.key == key } ?: deviceStore.current()
            if (updated != null) {
                activate(updated, connect = true)
            } else {
                activeDevice = null
                _activeKey.value = null
                _uiState.update {
                    it.copy(
                        status = ConnectionStatus.UNPAIRED,
                        pcName = null,
                        channel = null,
                        endpoint = null,
                        error = null,
                    )
                }
            }
        }
    }

    fun bindBluetoothToDevice(key: String, bt: BtDeviceInfo) {
        deviceStore.bindBluetoothToDevice(key, bt)
        refreshDevices()
        postNotice("已绑定蓝牙：${bt.name}")
    }

    fun addBluetoothDevice(bt: BtDeviceInfo) {
        if (_uiState.value.recording) {
            postNotice("请先结束当前录音")
            return
        }
        val shouldConnect = activeDevice == null
        val device = deviceStore.addBluetoothDevice(bt, makeCurrent = shouldConnect)
        refreshDevices()
        if (shouldConnect) {
            activate(device, connect = true)
        } else {
            postNotice("已添加蓝牙电脑：${device.label}")
        }
    }

    fun removeDevice(key: String) {
        if (_uiState.value.recording) {
            postNotice("请先结束当前录音")
            return
        }
        val wasActive = key == _activeKey.value
        deviceStore.remove(key)
        if (wasActive) {
            activeDevice = null
            activePairing = null
            pauseAllTransports()
        }
        refreshDevices()
        val next = deviceStore.current()
        if (next != null) {
            activate(next, connect = true)
        } else {
            _activeKey.value = null
            _uiState.update {
                it.copy(
                    status = ConnectionStatus.UNPAIRED,
                    pcName = null,
                    channel = null,
                    endpoint = null,
                    error = null,
                )
            }
        }
    }

    fun refreshBluetoothDevices() {
        val granted = btClient.hasConnectPermission()
        val enabled = btClient.isBluetoothEnabled()
        _btPermissionGranted.value = granted
        _btEnabled.value = enabled
        val list = if (granted && enabled) btClient.listBondedDevices() else emptyList()
        _btDevices.value = list
        if (deviceStore.autoBindMatchingBluetooth(list)) {
            refreshDevices()
            activeDevice?.let { cur ->
                _devices.value.firstOrNull { it.key == cur.key }?.let { activeDevice = it }
            }
        }
    }

    // ---------------------------------------------------------------- lifecycle

    fun onForeground() {
        if (foreground) return
        foreground = true
        refreshBluetoothDevices()
        val device = activeDevice ?: deviceStore.current() ?: return
        activeDevice = device
        _activeKey.value = device.key
        val connecting = if (device.activeChannel == ConnectionChannel.BLUETOOTH) {
            btClient.state.value is ClientState.Connected || btClient.state.value is ClientState.Connecting
        } else {
            networkClient.state.value is ClientState.Connected || networkClient.state.value is ClientState.Connecting
        }
        if (!connecting) {
            activate(device, connect = true)
        }
    }

    fun onBackground() {
        foreground = false
        pauseAllTransports()
    }

    // ---------------------------------------------------------------- internals

    private fun refreshDevices() {
        val list = deviceStore.list()
        _devices.value = list
        _homeDevices.value = list.filter { it.showOnHome }
    }

    private fun pauseAllTransports() {
        cancelDiscovery()
        phase = ConnectPhase.Idle
        networkClient.pause()
        btClient.pause()
    }

    private fun activate(device: Device, connect: Boolean) {
        pauseAllTransports()
        activeDevice = device
        activeChannel = device.activeChannel
        _activeKey.value = device.key
        deviceStore.setCurrent(device.key)
        if (!connect) return

        when (activeChannel) {
            ConnectionChannel.BLUETOOTH -> {
                if (!device.hasBluetooth) {
                    _uiState.update {
                        it.copy(
                            status = ConnectionStatus.DISCONNECTED,
                            pcName = null,
                            channel = ConnectionChannel.BLUETOOTH,
                            error = "该电脑未绑定蓝牙设备",
                        )
                    }
                    return
                }
                _uiState.update {
                    it.copy(
                        status = ConnectionStatus.CONNECTING,
                        pcName = null,
                        channel = ConnectionChannel.BLUETOOTH,
                        endpoint = "蓝牙 ${device.btName.ifBlank { device.label }}",
                        error = null,
                    )
                }
                btClient.connect(device.btAddress, device.label)
            }

            ConnectionChannel.LAN, ConnectionChannel.TAILSCALE -> {
                val pairing = device.pairingFor(activeChannel)
                if (pairing == null) {
                    _uiState.update {
                        it.copy(
                            status = ConnectionStatus.DISCONNECTED,
                            pcName = null,
                            channel = activeChannel,
                            error = "该电脑未配置${activeChannel.label}地址",
                        )
                    }
                    return
                }
                beginNetworkConnect(pairing, activeChannel)
            }
        }
    }

    private fun beginNetworkConnect(pairing: Pairing, channel: ConnectionChannel) {
        cancelDiscovery()
        // Only LAN uses mDNS fallback; Tailscale cannot traverse mDNS multicast.
        phase = if (channel == ConnectionChannel.LAN) ConnectPhase.QrAttempt else ConnectPhase.Idle
        lastFailure = null
        connectNetworkTo(pairing, Endpoint(pairing.host, pairing.port), channel)
    }

    private fun connectNetworkTo(pairing: Pairing, endpoint: Endpoint, channel: ConnectionChannel) {
        activePairing = pairing
        lastEndpoint = endpoint
        _uiState.update {
            it.copy(
                status = ConnectionStatus.CONNECTING,
                pcName = null,
                channel = channel,
                endpoint = "${endpoint.host}:${endpoint.port}",
                error = null,
            )
        }
        networkClient.connect(
            endpoint = endpoint,
            pairId = pairing.pairId.takeIf { it.isNotBlank() },
            secret = pairing.secret,
        )
    }

    private fun cancelDiscovery() {
        discoveryJob?.cancel()
        discoveryJob = null
        nsdDiscovery.stop()
    }

    private fun startDiscoveryFallback(pairing: Pairing) {
        cancelDiscovery()
        discoveryJob = viewModelScope.launch {
            val found = CompletableDeferred<Endpoint?>()
            nsdDiscovery.start(pairing.pairId) { endpoint ->
                if (!found.isCompleted) found.complete(endpoint)
            }
            val endpoint = withTimeoutOrNull(DISCOVERY_TIMEOUT_MS) { found.await() }
            nsdDiscovery.stop()
            if (endpoint == null || endpoint == lastEndpoint) {
                phase = ConnectPhase.Idle
                val first = lastFailure ?: "直连失败"
                _uiState.update {
                    it.copy(
                        status = disconnectedStatus(),
                        channel = activeChannel,
                        endpoint = lastEndpoint?.let { "${it.host}:${it.port}" },
                        error = "$first；自动发现也没有找到别的地址",
                    )
                }
                return@launch
            }
            phase = ConnectPhase.DiscoveredAttempt
            connectNetworkTo(pairing, endpoint, ConnectionChannel.LAN)
        }
    }

    private fun observeClients() {
        viewModelScope.launch {
            networkClient.state.collect { state ->
                if (!isBluetoothActive()) onNetworkState(state)
            }
        }
        viewModelScope.launch {
            networkClient.events.collect { event ->
                if (!isBluetoothActive()) onClientEvent(event)
            }
        }
        viewModelScope.launch {
            btClient.state.collect { state ->
                if (isBluetoothActive()) onBtState(state)
            }
        }
        viewModelScope.launch {
            btClient.events.collect { event ->
                if (isBluetoothActive()) onClientEvent(event)
            }
        }
    }

    private fun bootstrap() {
        if (bootstrapped) return
        bootstrapped = true
        refreshBluetoothDevices()
        val device = deviceStore.current()
        if (device == null) {
            _uiState.update { it.copy(status = ConnectionStatus.UNPAIRED, channel = null) }
            return
        }
        activate(device, connect = true)
    }

    private fun hasDevices(): Boolean = _devices.value.isNotEmpty() || deviceStore.list().isNotEmpty()

    private fun disconnectedStatus(): ConnectionStatus =
        if (hasDevices()) ConnectionStatus.DISCONNECTED else ConnectionStatus.UNPAIRED

    private fun onNetworkState(state: ClientState) {
        when (state) {
            ClientState.Idle -> {
                _uiState.update {
                    it.copy(status = disconnectedStatus(), pcName = null)
                }
            }

            ClientState.Connecting -> {
                _uiState.update {
                    it.copy(status = ConnectionStatus.CONNECTING, pcName = null, channel = activeChannel)
                }
            }

            is ClientState.Connected -> {
                phase = ConnectPhase.Idle
                lastFailure = null
                cancelDiscovery()
                activeDevice?.let { device ->
                    val merged = deviceStore.touch(device.key, name = state.pcName)
                    refreshDevices()
                    if (merged != null) {
                        activeDevice = merged
                        _activeKey.value = merged.key
                    }
                    // Try auto-binding a same-name Bluetooth device once we learn the PC name.
                    if (_btDevices.value.isNotEmpty() && deviceStore.autoBindMatchingBluetooth(_btDevices.value)) {
                        refreshDevices()
                        activeDevice?.let { cur ->
                            _devices.value.firstOrNull { it.key == cur.key }?.let { activeDevice = it }
                        }
                    }
                }
                _uiState.update {
                    it.copy(
                        status = ConnectionStatus.CONNECTED,
                        pcName = state.pcName,
                        channel = activeChannel,
                        error = null,
                    )
                }
            }

            is ClientState.Disconnected -> onNetworkFailed(state.reason ?: "连接失败")
        }
    }

    private fun onBtState(state: ClientState) {
        when (state) {
            ClientState.Idle -> {
                _uiState.update { it.copy(status = disconnectedStatus(), pcName = null) }
            }

            ClientState.Connecting -> {
                _uiState.update {
                    it.copy(
                        status = ConnectionStatus.CONNECTING,
                        pcName = null,
                        channel = ConnectionChannel.BLUETOOTH,
                    )
                }
            }

            is ClientState.Connected -> {
                activeDevice?.let { device ->
                    val merged = deviceStore.touch(device.key, name = state.pcName)
                    refreshDevices()
                    if (merged != null) {
                        activeDevice = merged
                        _activeKey.value = merged.key
                    }
                }
                _uiState.update {
                    it.copy(
                        status = ConnectionStatus.CONNECTED,
                        pcName = state.pcName,
                        channel = ConnectionChannel.BLUETOOTH,
                        error = null,
                    )
                }
            }

            is ClientState.Disconnected -> {
                stopCaptureOnly()
                _uiState.update {
                    it.copy(
                        status = disconnectedStatus(),
                        pcName = null,
                        channel = ConnectionChannel.BLUETOOTH,
                        error = state.reason ?: "蓝牙连接失败",
                    )
                }
            }
        }
    }

    private fun onNetworkFailed(reason: String) {
        stopCaptureOnly()
        val pairing = activePairing
        val failed = lastEndpoint
        val failedLabel = failed?.let { "${it.host}:${it.port}" }
        when {
            phase == ConnectPhase.QrAttempt && pairing != null && pairing.pairId.isNotBlank() -> {
                phase = ConnectPhase.Discovering
                val first = "直连 $failedLabel 失败：$reason"
                lastFailure = first
                _uiState.update {
                    it.copy(
                        status = ConnectionStatus.CONNECTING,
                        pcName = null,
                        channel = activeChannel,
                        endpoint = failedLabel,
                        error = "$first（正在自动发现…）",
                    )
                }
                startDiscoveryFallback(pairing)
            }

            phase == ConnectPhase.DiscoveredAttempt -> {
                phase = ConnectPhase.Idle
                val first = lastFailure
                _uiState.update {
                    it.copy(
                        status = disconnectedStatus(),
                        pcName = null,
                        channel = activeChannel,
                        endpoint = failedLabel,
                        error = buildString {
                            if (first != null) append(first).append("；")
                            append("自动发现的地址 $failedLabel 也连不上（$reason）")
                        },
                    )
                }
            }

            else -> {
                phase = ConnectPhase.Idle
                _uiState.update {
                    it.copy(
                        status = disconnectedStatus(),
                        pcName = null,
                        channel = activeChannel,
                        endpoint = failedLabel,
                        error = reason,
                    )
                }
            }
        }
    }

    private fun onClientEvent(event: ClientEvent) {
        when (event) {
            is ClientEvent.Ready -> {
                deviceStore.resetDenies()
                if (!isBluetoothActive()) {
                    val endpoint = lastEndpoint
                    val base = activePairing
                    if (endpoint != null && base != null) {
                        val updated = Pairing(
                            host = endpoint.host,
                            port = endpoint.port,
                            pairId = event.pairId,
                            secret = base.secret,
                        )
                        activePairing = updated
                        val device = deviceStore.upsertNetworkPairing(
                            updated,
                            knownName = event.pcName,
                            makeCurrent = true,
                        )
                        activeDevice = device
                        _activeKey.value = device.key
                        refreshDevices()
                    }
                }
            }

            ClientEvent.Denied -> {
                val streak = deviceStore.recordDeny()
                if (streak >= MAX_DENY_STREAK) {
                    activeDevice?.let { deviceStore.removeChannel(it.key, activeChannel) }
                    pauseAllTransports()
                    refreshDevices()
                    activeDevice = deviceStore.current()
                    _activeKey.value = activeDevice?.key
                    _uiState.update {
                        it.copy(
                            status = disconnectedStatus(),
                            pcName = null,
                            endpoint = null,
                            error = null,
                        )
                    }
                    postNotice("配对密钥连续被拒绝，已清除该连接通道，请重新扫码")
                } else {
                    postNotice("配对被电脑拒绝（$streak/$MAX_DENY_STREAK）")
                }
            }

            ClientEvent.Busy -> {
                phase = ConnectPhase.Idle
                cancelDiscovery()
                stopCaptureOnly()
                postNotice("电脑正在别处录音")
            }

            is ClientEvent.Error -> {
                val wasRecording = _uiState.value.recording
                stopCaptureOnly()
                if (wasRecording) cancelActiveSession()
                postNotice(event.message)
            }
        }
    }

    private fun stopCaptureOnly() {
        tickerJob?.cancel()
        tickerJob = null
        val wasRecording = _uiState.value.recording
        if (wasRecording || _uiState.value.latched) {
            _uiState.update { it.copy(recording = false, latched = false, level = 0f) }
        }
        if (wasRecording) audioCapture.stop()
    }

    override fun onCleared() {
        cancelDiscovery()
        noticeJob?.cancel()
        tickerJob?.cancel()
        if (_uiState.value.recording) {
            audioCapture.stop()
            cancelActiveSession()
        }
        networkClient.shutdown()
        btClient.shutdown()
        super.onCleared()
    }

    companion object {
        private const val DISCOVERY_TIMEOUT_MS = 4_000L
        private const val ELAPSED_TICK_MS = 200L
        private const val NOTICE_DURATION_MS = 5_000L
        private const val MAX_DENY_STREAK = 3
        private const val RMS_DISPLAY_GAIN = 6f
        private const val LEVEL_DECAY = 0.65f
    }
}
