package com.tapsay.mic

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothSocket
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONObject
import java.io.DataInputStream
import java.io.IOException
import java.io.OutputStream
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicInteger

data class BtDeviceInfo(
    val name: String,
    val address: String,
)

/**
 * Classic Bluetooth RFCOMM (SPP) transport to the Windows TapSay Bluetooth bridge.
 *
 * Uses the exact same state/event contract as [TapSayClient] so [MainViewModel] can
 * switch cleanly between network and Bluetooth modes.
 */
class BluetoothTapSayClient(private val context: Context) {
    private val _state = MutableStateFlow<ClientState>(ClientState.Idle)
    val state: StateFlow<ClientState> = _state.asStateFlow()

    private val _events = MutableSharedFlow<ClientEvent>(extraBufferCapacity = 32)
    val events: SharedFlow<ClientEvent> = _events.asSharedFlow()

    private val ioExecutor = Executors.newCachedThreadPool { r ->
        Thread(r, "tapsay-bt-rx").apply { isDaemon = true }
    }
    private val txExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "tapsay-bt-tx").apply { isDaemon = true }
    }

    private val generation = AtomicInteger(0)

    @Volatile
    private var socket: BluetoothSocket? = null

    @Volatile
    private var outputStream: OutputStream? = null

    @Volatile
    private var authReady = false

    @Volatile
    private var sessionState = SessionState.NONE

    private val pendingAudio = ArrayList<ByteArray>()

    private fun adapter(): BluetoothAdapter? {
        val mgr = context.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager
        return mgr?.adapter
    }

    fun hasConnectPermission(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.BLUETOOTH_CONNECT,
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }
    }

    fun isBluetoothEnabled(): Boolean = adapter()?.isEnabled == true

    @SuppressLint("MissingPermission")
    fun listBondedDevices(): List<BtDeviceInfo> {
        if (!hasConnectPermission()) return emptyList()
        val bt = adapter() ?: return emptyList()
        if (!bt.isEnabled) return emptyList()
        return try {
            bt.bondedDevices
                .orEmpty()
                .map { dev ->
                    val label = dev.name?.trim().takeIf { !it.isNullOrEmpty() } ?: dev.address
                    BtDeviceInfo(name = label, address = dev.address)
                }
                .sortedBy { it.name.lowercase() }
        } catch (e: SecurityException) {
            Log.w(TAG, "bondedDevices permission denied", e)
            emptyList()
        }
    }

    @SuppressLint("MissingPermission")
    fun connect(address: String, fallbackName: String) {
        closeSocket()

        if (!hasConnectPermission()) {
            _state.value = ClientState.Disconnected("未授予蓝牙连接权限")
            return
        }
        val bt = adapter()
        if (bt == null) {
            _state.value = ClientState.Disconnected("设备不支持蓝牙")
            return
        }
        if (!bt.isEnabled) {
            _state.value = ClientState.Disconnected("手机蓝牙未开启")
            return
        }

        val remote = try {
            bt.getRemoteDevice(address)
        } catch (e: IllegalArgumentException) {
            _state.value = ClientState.Disconnected("蓝牙地址无效")
            return
        }

        _state.value = ClientState.Connecting
        val myGen = generation.incrementAndGet()

        ioExecutor.execute {
            var btSocket: BluetoothSocket? = null
            try {
                btSocket = remote.createRfcommSocketToServiceRecord(TAPSAY_BT_UUID)
                btSocket.connect()

                if (myGen != generation.get()) {
                    btSocket.close()
                    return@execute
                }

                socket = btSocket
                outputStream = btSocket.outputStream

                val input = DataInputStream(btSocket.inputStream)
                while (myGen == generation.get()) {
                    val len = input.readInt()
                    if (len <= 0 || len > MAX_FRAME_LEN) {
                        throw IOException("invalid frame len $len")
                    }
                    val payload = ByteArray(len)
                    input.readFully(payload)
                    val kind = payload[0].toInt() and 0xFF
                    if (kind == KIND_JSON && len > 1) {
                        val text = String(payload, 1, len - 1, Charsets.UTF_8)
                        handleJson(myGen, text, fallbackName)
                    }
                }
            } catch (e: Exception) {
                if (myGen == generation.get()) {
                    Log.w(TAG, "Bluetooth connection ended for $address", e)
                    closeSocket()
                    val reason = if (!authReady) {
                        "蓝牙连接失败，请确认电脑端已开启蓝牙且 TapSay 已启用蓝牙连接"
                    } else {
                        "蓝牙连接已断开"
                    }
                    _state.value = ClientState.Disconnected(reason)
                    _events.tryEmit(ClientEvent.Error(reason))
                }
            } finally {
                try {
                    btSocket?.close()
                } catch (_: Exception) {
                }
            }
        }
    }

    private fun handleJson(myGen: Int, text: String, fallbackName: String) {
        if (myGen != generation.get()) return
        val json = try {
            JSONObject(text)
        } catch (_: Exception) {
            return
        }
        when (json.optString("t")) {
            "ready" -> {
                if (!authReady) {
                    val pcName = json.optString("name").trim().ifEmpty { fallbackName }
                    authReady = true
                    _state.value = ClientState.Connected(pcName)
                    _events.tryEmit(ClientEvent.Ready(pcName, ""))
                    return
                }
                postToTx {
                    if (!authReady) return@postToTx
                    if (sessionState != SessionState.STARTING) return@postToTx
                    sessionState = SessionState.ACTIVE
                    val buffered = pendingAudio.toList()
                    pendingAudio.clear()
                    for (frame in buffered) {
                        if (!authReady) break
                        if (!writeFrame(KIND_PCM, frame)) break
                    }
                }
            }

            "busy" -> {
                postToTx {
                    if (sessionState == SessionState.STARTING) {
                        sessionState = SessionState.NONE
                        pendingAudio.clear()
                        _events.tryEmit(ClientEvent.Busy)
                    }
                }
            }
        }
    }

    fun startSession(aiPolish: Boolean = false): Boolean {
        if (!authReady) return false
        val body = if (aiPolish) byteArrayOf(1) else EMPTY
        postToTx {
            if (!authReady) return@postToTx
            if (sessionState != SessionState.NONE) return@postToTx
            sessionState = SessionState.STARTING
            pendingAudio.clear()
            if (!writeFrame(KIND_START, body)) {
                sessionState = SessionState.NONE
                pendingAudio.clear()
                _events.tryEmit(ClientEvent.Error("无法开始录音，蓝牙连接可能已断开"))
            }
        }
        return true
    }

    fun sendAudio(pcm: ByteArray) {
        if (!authReady || pcm.isEmpty()) return
        val copy = pcm.copyOf()
        postToTx {
            if (!authReady) return@postToTx
            when (sessionState) {
                SessionState.STARTING -> {
                    if (pendingAudio.size < MAX_PENDING_FRAMES) {
                        pendingAudio.add(copy)
                    }
                }

                SessionState.ACTIVE -> {
                    writeFrame(KIND_PCM, copy)
                }

                SessionState.NONE -> Unit
            }
        }
    }

    fun stopSession() {
        postToTx {
            if (!authReady) return@postToTx
            if (sessionState == SessionState.NONE) return@postToTx
            sessionState = SessionState.NONE
            pendingAudio.clear()
            writeFrame(KIND_STOP, EMPTY)
        }
    }

    fun cancelSession() {
        postToTx {
            if (!authReady) return@postToTx
            if (sessionState == SessionState.NONE) return@postToTx
            sessionState = SessionState.NONE
            pendingAudio.clear()
            writeFrame(KIND_CANCEL, EMPTY)
        }
    }

    /** Sends pre-composed UTF-8 text directly to the PC for verbatim typing. */
    fun sendText(text: String): Boolean {
        if (!authReady || text.isEmpty()) return false
        val body = text.toByteArray(Charsets.UTF_8)
        postToTx {
            if (!authReady) return@postToTx
            if (!writeFrame(KIND_TEXT, body)) {
                _events.tryEmit(ClientEvent.Error("发送文字失败，蓝牙连接可能已断开"))
            }
        }
        return true
    }

    fun pause() {
        closeSocket()
        if (_state.value !is ClientState.Idle) {
            _state.value = ClientState.Idle
        }
    }

    fun shutdown() {
        closeSocket()
        txExecutor.shutdown()
        ioExecutor.shutdown()
        _state.value = ClientState.Idle
    }

    private fun closeSocket() {
        generation.incrementAndGet()
        authReady = false
        sessionState = SessionState.NONE
        val s = socket
        socket = null
        outputStream = null
        if (s != null) {
            try {
                s.close()
            } catch (_: Exception) {
            }
        }
    }

    private fun postToTx(block: () -> Unit) {
        try {
            txExecutor.execute(block)
        } catch (_: RejectedExecutionException) {
        }
    }

    private fun writeFrame(kind: Int, body: ByteArray): Boolean {
        val out = outputStream ?: return false
        val len = 1 + body.size
        val header = byteArrayOf(
            ((len ushr 24) and 0xFF).toByte(),
            ((len ushr 16) and 0xFF).toByte(),
            ((len ushr 8) and 0xFF).toByte(),
            (len and 0xFF).toByte(),
            kind.toByte(),
        )
        return try {
            out.write(header)
            if (body.isNotEmpty()) {
                out.write(body)
            }
            out.flush()
            true
        } catch (e: Exception) {
            Log.w(TAG, "Bluetooth write failed", e)
            false
        }
    }

    private enum class SessionState {
        NONE,
        STARTING,
        ACTIVE,
    }

    companion object {
        private const val TAG = "TapSayBT"
        val TAPSAY_BT_UUID: UUID = UUID.fromString("9b4e7f21-3c8a-4d15-9e62-7a1b5c3d8e10")

        private const val KIND_JSON = 0
        private const val KIND_START = 1
        private const val KIND_STOP = 2
        private const val KIND_CANCEL = 3
        private const val KIND_PCM = 4
        private const val KIND_TEXT = 5

        private const val MAX_FRAME_LEN = 64 * 1024
        private const val MAX_PENDING_FRAMES = 25
        private val EMPTY = ByteArray(0)
    }
}
