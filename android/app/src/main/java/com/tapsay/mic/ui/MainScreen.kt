package com.tapsay.mic.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.BackHandler
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import com.tapsay.mic.AppLanguage
import com.tapsay.mic.BtDeviceInfo
import com.tapsay.mic.ConnectionChannel
import com.tapsay.mic.ConnectionStatus
import com.tapsay.mic.Device
import com.tapsay.mic.MainUiState
import com.tapsay.mic.MainViewModel
import com.tapsay.mic.ThemeMode
import kotlinx.coroutines.launch

private const val TAP_LATCH_THRESHOLD_MS = 300L
/** How far the finger must travel upwards before releasing cancels the recording. */
private const val CANCEL_SWIPE_DP = 72

@Composable
fun MainScreen(viewModel: MainViewModel = viewModel()) {
    val ui by viewModel.uiState.collectAsStateWithLifecycle()
    val devices by viewModel.devices.collectAsStateWithLifecycle()
    val homeDevices by viewModel.homeDevices.collectAsStateWithLifecycle()
    val activeKey by viewModel.activeKey.collectAsStateWithLifecycle()
    val themeMode by viewModel.themeMode.collectAsStateWithLifecycle()
    val language by viewModel.language.collectAsStateWithLifecycle()
    val s = LocalStrings.current
    val btDevices by viewModel.btDevices.collectAsStateWithLifecycle()
    val btPermissionGranted by viewModel.btPermissionGranted.collectAsStateWithLifecycle()
    val btEnabled by viewModel.btEnabled.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var showManualDialog by remember { mutableStateOf(false) }
    var showSettings by remember { mutableStateOf(false) }
    var channelDialogDeviceKey by remember { mutableStateOf<String?>(null) }
    var directDraft by remember { mutableStateOf("") }
    val pagerState = rememberPagerState(initialPage = 0, pageCount = { 2 })
    val scope = rememberCoroutineScope()
    val focusManager = LocalFocusManager.current
    val keyboardController = LocalSoftwareKeyboardController.current
    val textInputFocusRequester = remember { FocusRequester() }

    BackHandler(enabled = showSettings) { showSettings = false }
    BackHandler(enabled = !showSettings && pagerState.currentPage == 1) {
        focusManager.clearFocus()
        keyboardController?.hide()
        scope.launch { pagerState.animateScrollToPage(0) }
    }

    LaunchedEffect(pagerState.currentPage, showSettings) {
        if (showSettings || pagerState.currentPage == 0) {
            focusManager.clearFocus()
            keyboardController?.hide()
        } else if (pagerState.currentPage == 1) {
            try {
                textInputFocusRequester.requestFocus()
                keyboardController?.show()
            } catch (_: Exception) {
            }
        }
    }

    val scanContract = remember { ScanContract() }
    val permissionContract = remember { ActivityResultContracts.RequestPermission() }

    val scanLauncher = rememberLauncherForActivityResult(scanContract) { result ->
        val contents = result.contents
        if (contents.isNullOrBlank()) {
            viewModel.postNotice(s.noticeNoQr)
        } else {
            viewModel.onQrPayload(contents)
        }
    }

    val permissionLauncher = rememberLauncherForActivityResult(
        permissionContract,
    ) { granted ->
        if (granted) {
            viewModel.postNotice(s.noticeMicGranted)
        } else {
            viewModel.postNotice(s.noticeMicDenied)
        }
    }

    val btPermissionLauncher = rememberLauncherForActivityResult(
        permissionContract,
    ) { granted ->
        if (granted) {
            viewModel.refreshBluetoothDevices()
        } else {
            viewModel.postNotice(s.noticeBtDenied)
        }
    }

    val requestBtPermission: () -> Unit = {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            btPermissionLauncher.launch(Manifest.permission.BLUETOOTH_CONNECT)
        } else {
            viewModel.refreshBluetoothDevices()
        }
    }

    val scanOptions = remember(s.scanPrompt) {
        ScanOptions()
            .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
            .setPrompt(s.scanPrompt)
            .setBeepEnabled(false)
            .setOrientationLocked(true)
    }

    // Returns true only if a session actually started, so the gesture knows
    // whether it should latch or stop on release.
    val startRecording: () -> Boolean = {
        val granted = ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.RECORD_AUDIO,
        ) == PackageManager.PERMISSION_GRANTED
        if (!granted) {
            permissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
            viewModel.postNotice(s.noticeMicNeeded)
            false
        } else {
            viewModel.startRecording()
        }
    }

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                // Come back from the lock screen / another app: reconnect by ourselves.
                Lifecycle.Event.ON_START -> viewModel.onForeground()
                // Nothing is visible: stop retrying and drop the socket.
                Lifecycle.Event.ON_STOP -> {
                    viewModel.stopRecording()
                    viewModel.onBackground()
                }
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
        }
    }

    if (showSettings) {
        // A Scaffold, not a bare Column: without its container the window's white
        // background shows through and dark-scheme text ends up on white.
        Scaffold { innerPadding ->
            SettingsScreen(
                ui = ui,
                devices = devices,
                activeKey = activeKey,
                btDevices = btDevices,
                btPermissionGranted = btPermissionGranted,
                btEnabled = btEnabled,
                themeMode = themeMode,
                onThemeChange = viewModel::setThemeMode,
                language = language,
                onLanguageChange = viewModel::setLanguage,
                onScan = { scanLauncher.launch(scanOptions) },
                onManual = { showManualDialog = true },
                onToggleShowOnHome = viewModel::setDeviceShowOnHome,
                onRenameDevice = viewModel::renameDevice,
                onSwitchChannel = viewModel::switchChannel,
                onRemoveChannel = viewModel::removeChannel,
                onBindBluetooth = viewModel::bindBluetoothToDevice,
                onAddBluetoothDevice = viewModel::addBluetoothDevice,
                onRemoveDevice = viewModel::removeDevice,
                onRequestBtPermission = requestBtPermission,
                onRefreshBt = viewModel::refreshBluetoothDevices,
                onBack = { showSettings = false },
                modifier = Modifier.padding(innerPadding),
            )
        }
    } else {
    Scaffold { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .imePadding()
                .padding(horizontal = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                HomeDeviceTabs(
                    devices = homeDevices,
                    activeKey = activeKey,
                    connected = ui.status == ConnectionStatus.CONNECTED,
                    onSelect = { viewModel.switchTo(it.key) },
                    onLongPress = { dev ->
                        if (dev.availableChannels.size >= 2) {
                            channelDialogDeviceKey = dev.key
                        } else {
                            viewModel.postNotice("${dev.label} 暂只配置了${dev.activeChannel.label}，可在设置中添加其他连接方式")
                        }
                    },
                    modifier = Modifier.weight(1f),
                )
                IconButton(onClick = {
                    viewModel.refreshBluetoothDevices()
                    showSettings = true
                }) {
                    Icon(
                        imageVector = Icons.Default.Settings,
                        contentDescription = "设置",
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Spacer(Modifier.height(10.dp))
            StatusSection(ui)
            if (ui.notice != null) {
                Spacer(Modifier.height(8.dp))
                Text(
                    text = ui.notice.orEmpty(),
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodyMedium,
                    textAlign = TextAlign.Center,
                )
            }

            Spacer(Modifier.height(8.dp))

            HorizontalPager(
                state = pagerState,
                userScrollEnabled = !ui.recording,
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) { page ->
                if (page == 0) {
                    // Page 0: Dedicated voice push-to-talk / tap-to-latch screen.
                    Column(
                        modifier = Modifier.fillMaxSize(),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Spacer(Modifier.weight(1f))

                        SessionMeter(ui)
                        Spacer(Modifier.height(16.dp))
                        AiPolishToggleChip(
                            enabled = ui.aiPolish,
                            locked = ui.recording,
                            onToggle = viewModel::toggleAiPolish,
                        )
                        Spacer(Modifier.height(20.dp))
                        RecordButton(
                            ui = ui,
                            onStart = startRecording,
                            onStop = viewModel::stopRecording,
                            onLatch = viewModel::latchRecording,
                            onCancel = viewModel::cancelRecording,
                        )
                        if (ui.recording && !ui.latched) {
                            Spacer(Modifier.height(12.dp))
                            Text(
                                text = "上滑取消",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                textAlign = TextAlign.Center,
                            )
                        }

                        Spacer(Modifier.weight(1f))

                        if (ui.status == ConnectionStatus.UNPAIRED) {
                            Text(
                                "还没有配对电脑",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            TextButton(onClick = {
                                viewModel.refreshBluetoothDevices()
                                showSettings = true
                            }) { Text("去设置里添加电脑") }
                        }

                        TextButton(
                            onClick = { scope.launch { pagerState.animateScrollToPage(1) } },
                            enabled = !ui.recording,
                        ) {
                            Text(
                                text = s.swipeForIme,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                } else {
                    // Page 1: Full-height text composition page for phone IME / voice typing.
                    DirectTextPage(
                        value = directDraft,
                        onValueChange = { directDraft = it },
                        connected = ui.status == ConnectionStatus.CONNECTED,
                        focusRequester = textInputFocusRequester,
                        onClear = { directDraft = "" },
                        onSend = {
                            val toSend = directDraft
                            if (toSend.isNotEmpty() && viewModel.sendDirectText(toSend)) {
                                directDraft = ""
                            }
                        },
                        onBackToVoice = { scope.launch { pagerState.animateScrollToPage(0) } },
                    )
                }
            }

            // Subtle page indicator dots at the very bottom.
            Row(
                modifier = Modifier.padding(top = 4.dp, bottom = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                repeat(2) { idx ->
                    val selected = pagerState.currentPage == idx
                    Box(
                        modifier = Modifier
                            .size(width = if (selected) 18.dp else 6.dp, height = 6.dp)
                            .clip(CircleShape)
                            .background(
                                if (selected) {
                                    MaterialTheme.colorScheme.primary
                                } else {
                                    MaterialTheme.colorScheme.outlineVariant
                                },
                            )
                            .clickable(enabled = !ui.recording) {
                                scope.launch { pagerState.animateScrollToPage(idx) }
                            },
                    )
                }
            }
        }
    }
    }

    channelDialogDeviceKey?.let { key ->
        val targetDevice = devices.firstOrNull { it.key == key }
        if (targetDevice != null) {
            ChannelPickerDialog(
                device = targetDevice,
                onDismiss = { channelDialogDeviceKey = null },
                onSelect = { ch ->
                    channelDialogDeviceKey = null
                    viewModel.switchChannel(targetDevice.key, ch)
                },
            )
        } else {
            channelDialogDeviceKey = null
        }
    }

    if (showManualDialog) {
        ManualPairingDialog(
            onDismiss = { showManualDialog = false },
            onConfirm = { host, portText, key ->
                val port = portText.toIntOrNull()
                if (host.isBlank()) {
                    s.errEnterIp
                } else if (port == null) {
                    s.errInvalidPort
                } else if (key.isBlank()) {
                    s.errEnterKey
                } else if (viewModel.connectManually(host, port, key)) {
                    null
                } else {
                    s.errInvalidManual
                }
            },
        )
    }
}

@Composable
private fun StatusSection(ui: MainUiState) {
    val s = LocalStrings.current
    val dark = isSystemInDarkTheme()
    val label = when (ui.status) {
        ConnectionStatus.UNPAIRED -> s.statusUnpaired
        ConnectionStatus.CONNECTING -> s.statusConnecting
        ConnectionStatus.CONNECTED -> s.statusConnected
        ConnectionStatus.DISCONNECTED -> s.statusFailed
    }
    val color = when (ui.status) {
        ConnectionStatus.UNPAIRED -> MaterialTheme.colorScheme.outline
        ConnectionStatus.CONNECTING -> if (dark) Color(0xFFFFD54F) else Color(0xFFB26A00)
        ConnectionStatus.CONNECTED -> if (dark) Color(0xFF81C784) else Color(0xFF2E7D32)
        ConnectionStatus.DISCONNECTED -> MaterialTheme.colorScheme.error
    }

    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Surface(
            shape = RoundedCornerShape(12.dp),
            color = color.copy(alpha = 0.12f),
            border = BorderStroke(1.dp, color.copy(alpha = 0.35f)),
        ) {
            Row(
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    modifier = Modifier
                        .size(8.dp)
                        .clip(CircleShape)
                        .background(color),
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    text = label,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = color,
                )
            }
        }

        if (ui.recording) {
            Spacer(Modifier.height(4.dp))
            Text(
                text = if (ui.latched) s.statusLatched else s.statusRecording,
                style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.Bold,
                color = if (ui.latched) Color(0xFFB26A00) else MaterialTheme.colorScheme.error,
            )
        }
    }
}

@Composable
private fun DirectTextPage(
    value: String,
    onValueChange: (String) -> Unit,
    connected: Boolean,
    focusRequester: FocusRequester,
    onClear: () -> Unit,
    onSend: () -> Unit,
    onBackToVoice: () -> Unit,
) {
    val s = LocalStrings.current
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(top = 6.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        OutlinedTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .focusRequester(focusRequester),
            placeholder = {
                Text(
                    text = s.imePlaceholder,
                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.35f),
                )
            },
            shape = RoundedCornerShape(16.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = onBackToVoice) {
                Text(s.imeBackVoice)
            }
            Spacer(Modifier.weight(1f))
            OutlinedButton(
                onClick = onClear,
                enabled = value.isNotEmpty(),
                shape = RoundedCornerShape(12.dp),
            ) {
                Text(s.imeClear)
            }
            Button(
                onClick = onSend,
                enabled = connected && value.isNotEmpty(),
                shape = RoundedCornerShape(12.dp),
            ) {
                Text(s.imeSend)
            }
        }
    }
}

@Composable
private fun BluetoothDeviceTabs(
    devices: List<BtDeviceInfo>,
    activeAddress: String?,
    connected: Boolean,
    onSelect: (BtDeviceInfo) -> Unit,
) {
    if (devices.isEmpty()) return
    val scroll = rememberScrollState()
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(scroll)
            .padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        devices.forEach { dev ->
            val selected = dev.address == activeAddress
            FilterChip(
                selected = selected,
                onClick = { onSelect(dev) },
                label = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (selected && connected) {
                            Box(
                                modifier = Modifier
                                    .size(7.dp)
                                    .clip(CircleShape)
                                    .background(Color(0xFF4CAF50)),
                            )
                            Spacer(Modifier.width(6.dp))
                        }
                        Text(
                            text = dev.name,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.widthIn(max = 160.dp),
                        )
                    }
                },
            )
        }
    }
}

@Composable
private fun AiPolishToggleChip(
    enabled: Boolean,
    locked: Boolean,
    onToggle: () -> Unit,
) {
    val dark = isSystemInDarkTheme()
    val activeAccent = if (dark) Color(0xFFC084FC) else Color(0xFF7E22CE)
    val fg = if (enabled) activeAccent else MaterialTheme.colorScheme.onSurfaceVariant
    val bg = if (enabled) {
        activeAccent.copy(alpha = 0.14f)
    } else {
        MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.45f)
    }
    val borderColor = if (enabled) {
        activeAccent.copy(alpha = 0.5f)
    } else {
        MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.6f)
    }

    Surface(
        shape = RoundedCornerShape(10.dp),
        color = bg,
        border = BorderStroke(1.dp, borderColor),
        modifier = Modifier
            .clip(RoundedCornerShape(10.dp))
            .clickable(enabled = !locked, onClick = onToggle),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 13.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = "✦",
                style = MaterialTheme.typography.labelMedium,
                color = fg,
            )
            val s = LocalStrings.current
            Text(
                text = if (enabled) s.aiPolishOn else s.aiPolishOff,
                style = MaterialTheme.typography.labelMedium,
                fontWeight = if (enabled) FontWeight.SemiBold else FontWeight.Medium,
                color = fg,
            )
        }
    }
}

@Composable
private fun SessionMeter(ui: MainUiState) {
    val s = LocalStrings.current
    Column(Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = if (ui.recording) s.meterInput else s.meterIdle,
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                text = if (ui.recording) formatElapsed(ui.elapsedSeconds) else "--:--",
                style = MaterialTheme.typography.labelLarge,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(Modifier.height(6.dp))
        LinearProgressIndicator(
            progress = { if (ui.recording) ui.level else 0f },
            modifier = Modifier
                .fillMaxWidth()
                .height(10.dp)
                .clip(RoundedCornerShape(5.dp)),
            color = if (ui.latched) Color(0xFFF9A825) else MaterialTheme.colorScheme.primary,
            trackColor = MaterialTheme.colorScheme.surfaceVariant,
        )
    }
}

@Composable
private fun RecordButton(
    ui: MainUiState,
    onStart: () -> Boolean,
    onStop: () -> Unit,
    onLatch: () -> Unit,
    onCancel: () -> Unit,
) {
    val latestUi = rememberUpdatedState(ui)
    val latestOnStart = rememberUpdatedState(onStart)
    val latestOnStop = rememberUpdatedState(onStop)
    val latestOnLatch = rememberUpdatedState(onLatch)
    val latestOnCancel = rememberUpdatedState(onCancel)

    var pressed by remember { mutableStateOf(false) }
    // True while the finger is far enough above the button that releasing would discard the
    // recording instead of typing it.
    var cancelArmed by remember { mutableStateOf(false) }
    val cancelThresholdPx = with(LocalDensity.current) { CANCEL_SWIPE_DP.dp.toPx() }
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.96f else 1f,
        label = "record-button-scale",
    )

    val backgroundColor = when {
        cancelArmed -> MaterialTheme.colorScheme.errorContainer
        ui.latched -> Color(0xFFF9A825)
        ui.recording -> MaterialTheme.colorScheme.error
        ui.status == ConnectionStatus.CONNECTED -> MaterialTheme.colorScheme.primary
        else -> MaterialTheme.colorScheme.surfaceVariant
    }
    val contentColor = when {
        cancelArmed -> MaterialTheme.colorScheme.onErrorContainer
        ui.latched -> Color(0xFF1B1B1B)
        ui.recording -> MaterialTheme.colorScheme.onError
        ui.status == ConnectionStatus.CONNECTED -> MaterialTheme.colorScheme.onPrimary
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }

    Box(
        modifier = Modifier
            .size(220.dp)
            .scale(scale)
            .shadow(12.dp, CircleShape)
            .clip(CircleShape)
            .background(backgroundColor)
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val state = latestUi.value
                    val latchedAtStart = state.latched
                    val pressedAt = SystemClock.elapsedRealtime()
                    var startedHere = false

                    // Latched sessions are ended on release, not on press, so that a swipe
                    // that starts on the button can still cancel them.
                    if (!latchedAtStart && !state.recording) {
                        startedHere = latestOnStart.value()
                    }

                    pressed = true
                    var armed = false
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            armed = (change.position.y - down.position.y) < -cancelThresholdPx
                            cancelArmed = armed
                            if (!change.pressed) break
                        }
                    } finally {
                        pressed = false
                        cancelArmed = false
                    }

                    when {
                        latchedAtStart -> if (armed) {
                            latestOnCancel.value()
                        } else {
                            latestOnStop.value()
                        }

                        !startedHere -> Unit

                        armed -> latestOnCancel.value()

                        SystemClock.elapsedRealtime() - pressedAt >= TAP_LATCH_THRESHOLD_MS ->
                            latestOnStop.value()

                        else -> latestOnLatch.value()
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            val s = LocalStrings.current
            val primaryText = when {
                cancelArmed -> s.btnReleaseCancel
                ui.latched -> s.btnLocked
                ui.recording -> s.btnRecording
                ui.status == ConnectionStatus.CONNECTED -> s.btnHoldSpeak
                else -> s.btnTapConnect
            }
            val secondaryText = when {
                cancelArmed -> s.subWontInsert
                ui.latched -> s.subTapStop
                ui.recording -> s.subReleaseSend
                ui.status == ConnectionStatus.CONNECTED -> s.subTapLock
                else -> null
            }
            Text(
                text = primaryText,
                color = contentColor,
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.Bold,
            )
            if (secondaryText != null) {
                Spacer(Modifier.height(6.dp))
                Text(
                    text = secondaryText,
                    color = contentColor.copy(alpha = 0.85f),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun HomeDeviceTabs(
    devices: List<Device>,
    activeKey: String?,
    connected: Boolean,
    onSelect: (Device) -> Unit,
    onLongPress: (Device) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (devices.isEmpty()) {
        Spacer(modifier)
        return
    }
    val haptic = LocalHapticFeedback.current
    Row(
        modifier = modifier
            .horizontalScroll(rememberScrollState())
            .padding(end = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        devices.forEach { device ->
            val selected = device.key == activeKey
            val fg = if (selected) {
                MaterialTheme.colorScheme.onPrimaryContainer
            } else {
                MaterialTheme.colorScheme.onSurfaceVariant
            }
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(
                        if (selected) {
                            MaterialTheme.colorScheme.primaryContainer
                        } else {
                            MaterialTheme.colorScheme.surfaceVariant
                        },
                    )
                    .combinedClickable(
                        onClick = { onSelect(device) },
                        onLongClick = {
                            haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                            onLongPress(device)
                        },
                    )
                    .padding(horizontal = 13.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = device.label,
                    style = MaterialTheme.typography.bodyMedium,
                    color = fg,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.widthIn(max = 160.dp),
                )
                Spacer(Modifier.width(6.dp))
                ChannelIcon(
                    channel = device.activeChannel,
                    tint = fg.copy(alpha = 0.85f),
                )
            }
        }
    }
}

/** Crisp 14dp vector glyph for LAN (Wi-Fi), Tailscale (3x3 dot matrix), or Bluetooth. */
@Composable
private fun ChannelIcon(
    channel: ConnectionChannel,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    Canvas(modifier = modifier.size(14.dp)) {
        val w = size.width
        val h = size.height
        val stroke = Stroke(
            width = w * 0.12f,
            cap = StrokeCap.Round,
            join = StrokeJoin.Round,
        )
        when (channel) {
            ConnectionChannel.BLUETOOTH -> {
                val path = Path().apply {
                    moveTo(w * 0.28f, h * 0.28f)
                    lineTo(w * 0.74f, h * 0.72f)
                    lineTo(w * 0.50f, h * 0.92f)
                    lineTo(w * 0.50f, h * 0.08f)
                    lineTo(w * 0.74f, h * 0.28f)
                    lineTo(w * 0.28f, h * 0.72f)
                }
                drawPath(path, color = tint, style = stroke)
            }

            ConnectionChannel.LAN -> {
                // Two Wi-Fi arcs + center dot.
                drawArc(
                    color = tint,
                    startAngle = -140f,
                    sweepAngle = 100f,
                    useCenter = false,
                    topLeft = Offset(w * 0.06f, h * 0.18f),
                    size = Size(w * 0.88f, h * 0.88f),
                    style = stroke,
                )
                drawArc(
                    color = tint,
                    startAngle = -135f,
                    sweepAngle = 90f,
                    useCenter = false,
                    topLeft = Offset(w * 0.24f, h * 0.40f),
                    size = Size(w * 0.52f, h * 0.52f),
                    style = stroke,
                )
                drawCircle(
                    color = tint,
                    radius = w * 0.09f,
                    center = Offset(w * 0.50f, h * 0.82f),
                )
            }

            ConnectionChannel.TAILSCALE -> {
                // Iconic Tailscale 3x3 dot grid (middle row bright, top/bottom rows subtle).
                val xs = floatArrayOf(0.20f, 0.50f, 0.80f)
                val ys = floatArrayOf(0.20f, 0.50f, 0.80f)
                val r = w * 0.105f
                for (row in 0..2) {
                    val alpha = if (row == 1) 1.0f else 0.32f
                    val colColor = tint.copy(alpha = tint.alpha * alpha)
                    for (col in 0..2) {
                        val bright = (row == 1) || (row == 2 && col == 1)
                        drawCircle(
                            color = if (bright) tint else colColor,
                            radius = r,
                            center = Offset(w * xs[col], h * ys[row]),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ChannelPickerDialog(
    device: Device,
    onDismiss: () -> Unit,
    onSelect: (ConnectionChannel) -> Unit,
) {
    val s = LocalStrings.current
    val active = device.activeChannel
    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(
                if (s.isEn) "Switch channel for ${device.label}"
                else "切换 ${device.label} 连接方式",
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                device.availableChannels.forEach { ch ->
                    val selected = ch == active
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = if (selected) {
                            MaterialTheme.colorScheme.primaryContainer
                        } else {
                            MaterialTheme.colorScheme.surfaceVariant
                        },
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .clickable { onSelect(ch) },
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(
                                    text = s.channelLabel(ch),
                                    style = MaterialTheme.typography.bodyLarge,
                                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                                    color = if (selected) {
                                        MaterialTheme.colorScheme.onPrimaryContainer
                                    } else {
                                        MaterialTheme.colorScheme.onSurface
                                    },
                                )
                                Text(
                                    text = device.channelDetail(ch),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            if (selected) {
                                Text(
                                    text = if (s.isEn) "Active" else "当前",
                                    style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.primary,
                                )
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(if (s.isEn) "Close" else "关闭") }
        },
    )
}

@Composable
private fun SettingsScreen(
    ui: MainUiState,
    devices: List<Device>,
    activeKey: String?,
    btDevices: List<BtDeviceInfo>,
    btPermissionGranted: Boolean,
    btEnabled: Boolean,
    themeMode: ThemeMode,
    onThemeChange: (ThemeMode) -> Unit,
    language: AppLanguage,
    onLanguageChange: (AppLanguage) -> Unit,
    onScan: () -> Unit,
    onManual: () -> Unit,
    onToggleShowOnHome: (String, Boolean) -> Unit,
    onRenameDevice: (String, String) -> Unit,
    onSwitchChannel: (String, ConnectionChannel) -> Unit,
    onRemoveChannel: (String, ConnectionChannel) -> Unit,
    onBindBluetooth: (String, BtDeviceInfo) -> Unit,
    onAddBluetoothDevice: (BtDeviceInfo) -> Unit,
    onRemoveDevice: (String) -> Unit,
    onRequestBtPermission: () -> Unit,
    onRefreshBt: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val s = LocalStrings.current
    val context = LocalContext.current
    val version = remember {
        runCatching {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull().orEmpty().ifBlank { "—" }
    }
    var bindTargetKey by remember { mutableStateOf<String?>(null) }
    var renameTargetKey by remember { mutableStateOf<String?>(null) }

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = onBack) {
                Icon(
                    imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                    contentDescription = s.back,
                    tint = MaterialTheme.colorScheme.onSurface,
                )
            }
            Spacer(Modifier.weight(1f))
            Text(
                s.settingsTitle,
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
            )
        }
        Spacer(Modifier.height(12.dp))

        SettingsSectionHeader(s.secDevices)
        Spacer(Modifier.height(6.dp))
        Text(
            s.secDevicesHint,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(12.dp))

        if (devices.isEmpty()) {
            Surface(
                color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.35f),
                shape = RoundedCornerShape(16.dp),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f)),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(
                    text = s.noDevicesYet,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(16.dp),
                )
            }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                devices.forEach { device ->
                    Surface(
                        shape = RoundedCornerShape(16.dp),
                        color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.35f),
                        border = BorderStroke(
                            1.dp,
                            MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.55f),
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(16.dp)) {
                            // 1. 设备头部：名称 + 主屏开关
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        text = device.label,
                                        style = MaterialTheme.typography.titleMedium,
                                        fontWeight = FontWeight.SemiBold,
                                    )
                                    if (device.alias.isNotBlank() && device.alias != device.defaultLabel) {
                                        Spacer(Modifier.height(2.dp))
                                        Text(
                                            text = "${s.defaultNamePrefix}${device.defaultLabel}",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                }
                                Text(
                                    text = s.homeSwitch,
                                    style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                Spacer(Modifier.width(8.dp))
                                Switch(
                                    checked = device.showOnHome,
                                    onCheckedChange = { onToggleShowOnHome(device.key, it) },
                                )
                            }

                            HorizontalDivider(
                                modifier = Modifier.padding(vertical = 10.dp),
                                color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.45f),
                            )

                            // 2. 通道列表
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                device.availableChannels.forEach { ch ->
                                    val isCur = device.key == activeKey && device.activeChannel == ch
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        FilterChip(
                                            selected = isCur,
                                            onClick = { onSwitchChannel(device.key, ch) },
                                            label = { Text(s.channelLabel(ch)) },
                                        )
                                        Spacer(Modifier.width(10.dp))
                                        Text(
                                            text = device.channelDetail(ch),
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.weight(1f),
                                        )
                                        if (device.availableChannels.size > 1) {
                                            Spacer(Modifier.width(8.dp))
                                            SettingsActionBoxButton(
                                                text = s.remove,
                                                destructive = true,
                                                onClick = { onRemoveChannel(device.key, ch) },
                                            )
                                        }
                                    }
                                }
                            }

                            HorizontalDivider(
                                modifier = Modifier.padding(vertical = 10.dp),
                                color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.45f),
                            )

                            // 3. 设备操作栏
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                SettingsActionBoxButton(
                                    text = s.rename,
                                    onClick = { renameTargetKey = device.key },
                                )
                                if (!device.hasBluetooth && btPermissionGranted && btEnabled && btDevices.isNotEmpty()) {
                                    SettingsActionBoxButton(
                                        text = s.bindBt,
                                        onClick = { bindTargetKey = device.key },
                                    )
                                }
                                Spacer(Modifier.weight(1f))
                                SettingsActionBoxButton(
                                    text = s.deletePc,
                                    destructive = true,
                                    onClick = { onRemoveDevice(device.key) },
                                )
                            }
                        }
                    }
                }
            }
        }

        Spacer(Modifier.height(12.dp))

        // 扫码添加 / 手动输入地址（带图标圆角方框按钮）
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            AddDeviceBoxButton(
                text = s.scanAdd,
                onClick = onScan,
                modifier = Modifier.weight(1f),
                icon = { tint -> QrScanIcon(tint = tint) },
            )
            AddDeviceBoxButton(
                text = s.manualAdd,
                onClick = onManual,
                modifier = Modifier.weight(1f),
                icon = { tint -> KeyboardInputIcon(tint = tint) },
            )
        }

        Spacer(Modifier.height(22.dp))

        SettingsSectionHeader(s.secBt)
        Spacer(Modifier.height(8.dp))
        SettingsCard {
            Text(
                s.secBtHint,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(10.dp))
            if (!btPermissionGranted && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                SettingsActionBoxButton(
                    text = s.grantBtPerm,
                    onClick = onRequestBtPermission,
                )
            } else if (!btEnabled) {
                Text(
                    s.btDisabled,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
                Spacer(Modifier.height(8.dp))
                SettingsActionBoxButton(text = s.refresh, onClick = onRefreshBt)
            } else if (btDevices.isEmpty()) {
                Text(
                    s.noPairedBt,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(8.dp))
                SettingsActionBoxButton(text = s.refreshList, onClick = onRefreshBt)
            } else {
                btDevices.forEachIndexed { idx, bt ->
                    val boundTo = devices.firstOrNull {
                        it.btAddress.equals(bt.address, ignoreCase = true)
                    }
                    if (idx > 0) {
                        HorizontalDivider(
                            modifier = Modifier.padding(vertical = 8.dp),
                            color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.35f),
                        )
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(bt.name, style = MaterialTheme.typography.bodyMedium)
                            Text(
                                text = if (boundTo != null) "${s.boundPrefix}${boundTo.label}" else bt.address,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        if (boundTo == null) {
                            Spacer(Modifier.width(8.dp))
                            SettingsActionBoxButton(
                                text = s.add,
                                onClick = { onAddBluetoothDevice(bt) },
                            )
                        }
                    }
                }
                Spacer(Modifier.height(12.dp))
                SettingsActionBoxButton(text = s.refreshBtList, onClick = onRefreshBt)
            }
        }

        bindTargetKey?.let { key ->
            val dev = devices.firstOrNull { it.key == key }
            if (dev != null) {
                AlertDialog(
                    onDismissRequest = { bindTargetKey = null },
                    title = { Text(s.bindBtDialogTitle(dev.label)) },
                    text = {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            btDevices.forEach { bt ->
                                Surface(
                                    shape = RoundedCornerShape(10.dp),
                                    color = MaterialTheme.colorScheme.surfaceVariant,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clip(RoundedCornerShape(10.dp))
                                        .clickable {
                                            onBindBluetooth(dev.key, bt)
                                            bindTargetKey = null
                                        },
                                ) {
                                    Column(Modifier.padding(12.dp)) {
                                        Text(bt.name, style = MaterialTheme.typography.bodyMedium)
                                        Text(
                                            bt.address,
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                }
                            }
                        }
                    },
                    confirmButton = {
                        TextButton(onClick = { bindTargetKey = null }) { Text(s.cancel) }
                    },
                )
            } else {
                bindTargetKey = null
            }
        }

        renameTargetKey?.let { key ->
            val dev = devices.firstOrNull { it.key == key }
            if (dev != null) {
                var draft by remember(key) { mutableStateOf(dev.alias) }
                AlertDialog(
                    onDismissRequest = { renameTargetKey = null },
                    title = { Text(s.renameTitle) },
                    text = {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(
                                text = "${s.defaultDeviceNamePrefix}${dev.defaultLabel}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            OutlinedTextField(
                                value = draft,
                                onValueChange = { draft = it },
                                singleLine = true,
                                placeholder = {
                                    Text(
                                        text = s.renamePlaceholder,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.4f),
                                    )
                                },
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    },
                    confirmButton = {
                        TextButton(onClick = {
                            onRenameDevice(dev.key, draft)
                            renameTargetKey = null
                        }) { Text(s.save) }
                    },
                    dismissButton = {
                        TextButton(onClick = { renameTargetKey = null }) { Text(s.cancel) }
                    },
                )
            } else {
                renameTargetKey = null
            }
        }

        Spacer(Modifier.height(22.dp))

        SettingsSectionHeader(s.secAppearance)
        Spacer(Modifier.height(8.dp))
        SettingsCard {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ThemeMode.entries.forEach { mode ->
                    FilterChip(
                        selected = themeMode == mode,
                        onClick = { onThemeChange(mode) },
                        label = { Text(s.themeLabel(mode)) },
                    )
                }
            }
        }

        Spacer(Modifier.height(22.dp))

        SettingsSectionHeader(s.secLanguage)
        Spacer(Modifier.height(8.dp))
        SettingsCard {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AppLanguage.entries.forEach { langOption ->
                    FilterChip(
                        selected = language == langOption,
                        onClick = { onLanguageChange(langOption) },
                        label = { Text(s.languageLabel(langOption)) },
                    )
                }
            }
        }

        Spacer(Modifier.height(22.dp))

        SettingsSectionHeader(s.secAbout)
        Spacer(Modifier.height(8.dp))
        SettingsCard {
            Text("TapSay $version", style = MaterialTheme.typography.bodyMedium)
            Spacer(Modifier.height(4.dp))
            Text(
                s.aboutDesc,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
private fun SettingsSectionHeader(title: String) {
    Text(
        text = title,
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(horizontal = 4.dp),
    )
}

@Composable
private fun SettingsCard(content: @Composable ColumnScope.() -> Unit) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.35f),
        shape = RoundedCornerShape(16.dp),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.55f)),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(16.dp)) {
            content()
        }
    }
}

@Composable
private fun SettingsActionBoxButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    destructive: Boolean = false,
) {
    val accent = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary
    Surface(
        shape = RoundedCornerShape(8.dp),
        color = accent.copy(alpha = 0.08f),
        border = BorderStroke(1.dp, accent.copy(alpha = 0.38f)),
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClick = onClick),
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.Medium,
            color = accent,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
        )
    }
}

@Composable
private fun AddDeviceBoxButton(
    text: String,
    onClick: () -> Unit,
    icon: @Composable (Color) -> Unit,
    modifier: Modifier = Modifier,
) {
    val accent = MaterialTheme.colorScheme.primary
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = accent.copy(alpha = 0.10f),
        border = BorderStroke(1.dp, accent.copy(alpha = 0.42f)),
        modifier = modifier
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            icon(accent)
            Spacer(Modifier.width(7.dp))
            Text(
                text = text,
                style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.Medium,
                color = accent,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** 16dp viewfinder + scan-line vector glyph for QR scanning. */
@Composable
private fun QrScanIcon(tint: Color, modifier: Modifier = Modifier) {
    Canvas(modifier = modifier.size(16.dp)) {
        val w = size.width
        val h = size.height
        val stroke = Stroke(width = w * 0.11f, cap = StrokeCap.Round, join = StrokeJoin.Round)
        val p = w * 0.12f
        val arm = w * 0.24f
        // Four corner brackets
        val corners = Path().apply {
            // Top-left
            moveTo(p, p + arm); lineTo(p, p); lineTo(p + arm, p)
            // Top-right
            moveTo(w - p - arm, p); lineTo(w - p, p); lineTo(w - p, p + arm)
            // Bottom-left
            moveTo(p, h - p - arm); lineTo(p, h - p); lineTo(p + arm, h - p)
            // Bottom-right
            moveTo(w - p - arm, h - p); lineTo(w - p, h - p); lineTo(w - p, h - p - arm)
        }
        drawPath(corners, color = tint, style = stroke)
        // Center scan line
        drawLine(
            color = tint,
            start = Offset(p + w * 0.06f, h * 0.5f),
            end = Offset(w - p - w * 0.06f, h * 0.5f),
            strokeWidth = w * 0.11f,
            cap = StrokeCap.Round,
        )
    }
}

/** 16dp keyboard vector glyph for manual address entry. */
@Composable
private fun KeyboardInputIcon(tint: Color, modifier: Modifier = Modifier) {
    Canvas(modifier = modifier.size(16.dp)) {
        val w = size.width
        val h = size.height
        val stroke = Stroke(width = w * 0.10f, cap = StrokeCap.Round, join = StrokeJoin.Round)
        // Outer rounded keyboard frame
        drawRoundRect(
            color = tint,
            topLeft = Offset(w * 0.08f, h * 0.20f),
            size = Size(w * 0.84f, h * 0.60f),
            cornerRadius = CornerRadius(w * 0.12f, w * 0.12f),
            style = stroke,
        )
        // Key dots (2 rows x 4 cols)
        val r = w * 0.05f
        val xs = floatArrayOf(0.26f, 0.42f, 0.58f, 0.74f)
        val ys = floatArrayOf(0.39f, 0.53f)
        for (y in ys) {
            for (x in xs) {
                drawCircle(color = tint, radius = r, center = Offset(w * x, h * y))
            }
        }
        // Spacebar
        drawLine(
            color = tint,
            start = Offset(w * 0.34f, h * 0.67f),
            end = Offset(w * 0.66f, h * 0.67f),
            strokeWidth = w * 0.09f,
            cap = StrokeCap.Round,
        )
    }
}

@Composable
private fun ManualPairingDialog(
    onDismiss: () -> Unit,
    onConfirm: (host: String, port: String, key: String) -> String?,
) {
    val s = LocalStrings.current
    var host by remember { mutableStateOf("") }
    var port by remember { mutableStateOf("") }
    var key by remember { mutableStateOf("") }
    var errorText by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(s.manualDialogTitle) },
        text = {
            Column {
                OutlinedTextField(
                    value = host,
                    onValueChange = { host = it },
                    label = { Text(s.pcIpLabel) },
                    placeholder = { Text(s.pcIpPlaceholder) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = port,
                    onValueChange = { value -> port = value.filter { it.isDigit() } },
                    label = { Text(s.portLabel) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = key,
                    onValueChange = { key = it },
                    label = { Text(s.keyLabel) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    text = s.manualHint,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                val currentError = errorText
                if (currentError != null) {
                    Spacer(Modifier.height(8.dp))
                    Text(
                        text = currentError,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = host.isNotBlank() && port.isNotBlank() && key.isNotBlank(),
                onClick = {
                    val error = onConfirm(host.trim(), port, key.trim())
                    if (error == null) {
                        onDismiss()
                    } else {
                        errorText = error
                    }
                },
            ) {
                Text(s.connect)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(s.cancel)
            }
        },
    )
}

private fun formatElapsed(totalSeconds: Int): String {
    val safe = totalSeconds.coerceAtLeast(0)
    return "%02d:%02d".format(safe / 60, safe % 60)
}
