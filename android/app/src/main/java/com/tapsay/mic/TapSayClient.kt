package com.tapsay.mic

import android.util.Log
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import org.json.JSONObject
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

data class Endpoint(val host: String, val port: Int)

sealed interface ClientState {
    data object Idle : ClientState
    data object Connecting : ClientState
    data class Connected(val pcName: String) : ClientState
    data class Disconnected(val reason: String? = null) : ClientState
}

sealed interface ClientEvent {
    /** Authentication succeeded and the PC is ready for a recording session. */
    data class Ready(val pcName: String, val pairId: String) : ClientEvent

    /** The PC rejected the pairing proof. */
    data object Denied : ClientEvent

    /** The PC is already recording from another source. */
    data object Busy : ClientEvent

    data class Error(val message: String) : ClientEvent
}

/**
 * Owns the WebSocket, the v1 handshake and the encrypted audio framing.
 *
 * Threading model:
 *  - OkHttp callbacks only parse text messages and enqueue session work.
 *  - All audio/control frames are encrypted and sent on [txExecutor], which also
 *    serialises the frame counter and preserves START -> PCM -> STOP ordering.
 *  - Audio is captured on its own thread by [AudioCapture] and passed to
 *    [sendAudio]; it is buffered until the PC answers the START frame with
 *    `{"t":"ready"}`.
 */
class TapSayClient {
    private val httpClient: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(CONNECT_TIMEOUT_SECONDS, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.MILLISECONDS)
        .writeTimeout(0, TimeUnit.MILLISECONDS)
        .pingInterval(PING_INTERVAL_SECONDS, TimeUnit.SECONDS)
        .build()

    private val _state = MutableStateFlow<ClientState>(ClientState.Idle)
    val state: StateFlow<ClientState> = _state.asStateFlow()

    private val _events = MutableSharedFlow<ClientEvent>(extraBufferCapacity = 32)
    val events: SharedFlow<ClientEvent> = _events.asSharedFlow()

    private val txExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "tapsay-tx").apply { isDaemon = true }
    }
    private val timeoutExecutor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor { runnable ->
            Thread(runnable, "tapsay-timeout").apply { isDaemon = true }
        }
    private val connectionGeneration = AtomicInteger(0)

    @Volatile
    private var webSocket: WebSocket? = null

    @Volatile
    private var authReady = false

    @Volatile
    private var sessionState = SessionState.NONE

    @Volatile
    private var frameCounter = 0L

    @Volatile
    private var timeoutFuture: ScheduledFuture<*>? = null

    @Volatile
    private var secretBytes: ByteArray? = null

    @Volatile
    private var expectedPairId: String? = null

    @Volatile
    private var resolvedPairId: String? = null

    @Volatile
    private var nonce8: ByteArray? = null

    @Volatile
    private var audioKeySpec: SecretKeySpec? = null

    @Volatile
    private var pcName: String = ""

    /** Only touched from [txExecutor]. */
    private var txCipher: Cipher? = null
    private val txNonce = ByteArray(GCM_NONCE_SIZE)
    private val txKindBuf = ByteArray(1)
    private val pendingAudio = ArrayList<ByteArray>()

    fun connect(endpoint: Endpoint, pairId: String?, secret: ByteArray) {
        closeSocket()

        if (endpoint.port !in 1..65535) {
            Log.w(TAG, "connect rejected: port ${endpoint.port} out of range")
            _state.value = ClientState.Disconnected("端口无效")
            _events.tryEmit(ClientEvent.Error("端口无效"))
            return
        }
        if (secret.size != SECRET_SIZE) {
            Log.w(TAG, "connect rejected: secret is ${secret.size} bytes, expected $SECRET_SIZE")
            _state.value = ClientState.Disconnected("配对密钥无效")
            _events.tryEmit(ClientEvent.Error("配对密钥无效"))
            return
        }
        val url = endpoint.toWebSocketUrl()
        if (url == null) {
            Log.w(
                TAG,
                "connect rejected: host='${endpoint.host}' port=${endpoint.port} " +
                    "does not form a valid ws:// URL",
            )
            _state.value = ClientState.Disconnected("地址无效")
            _events.tryEmit(ClientEvent.Error("地址无效"))
            return
        }

        secretBytes = secret.copyOf()
        expectedPairId = pairId?.trim()?.takeIf { it.isNotEmpty() }
        resolvedPairId = null
        nonce8 = null
        audioKeySpec = null
        pcName = ""
        authReady = false
        sessionState = SessionState.NONE
        frameCounter = 0L

        _state.value = ClientState.Connecting

        val generation = connectionGeneration.incrementAndGet()
        val request = Request.Builder().url(url).build()
        Log.i(TAG, "connecting to ws://${endpoint.host}:${endpoint.port}/")
        val socket = try {
            httpClient.newWebSocket(request, SocketListener(generation))
        } catch (e: Exception) {
            // A synchronous throw here (closed client, cleartext policy, ...) would otherwise
            // leave the UI spinning on "connecting" with no trace.
            Log.w(TAG, "newWebSocket threw for $url", e)
            handleDisconnected(e.message ?: e.javaClass.simpleName)
            return
        }
        webSocket = socket

        timeoutFuture?.cancel(false)
        timeoutFuture = timeoutExecutor.schedule({
            if (generation == connectionGeneration.get() && !authReady) {
                failAndClose("连接超时，请确认电脑端已启用手机麦克风")
            }
        }, HANDSHAKE_TIMEOUT_SECONDS, TimeUnit.SECONDS)
    }

    /**
     * Sends KIND_START. Returns true when the client was authenticated at the
     * time of the call; the actual acceptance is reported as [ClientEvent.Busy]
     * if the PC rejects the session.
     */
    fun startSession(aiPolish: Boolean = false): Boolean {
        if (!authReady) return false
        val body = if (aiPolish) byteArrayOf(1) else EMPTY_BODY
        postToTx {
            if (!authReady) return@postToTx
            if (sessionState != SessionState.NONE) return@postToTx
            sessionState = SessionState.STARTING
            pendingAudio.clear()
            if (!sendFrame(KIND_START, body)) {
                sessionState = SessionState.NONE
                pendingAudio.clear()
                _events.tryEmit(ClientEvent.Error("无法开始录音，连接可能已断开"))
            }
        }
        return true
    }

    /**
     * Drops the connection without treating it as a failure. Used when the app goes to the
     * background: a socket that outlives the screen only leaves stale state to recover from
     * on the next resume.
     */
    fun pause() {
        closeSocket()
        if (_state.value !is ClientState.Idle) {
            _state.value = ClientState.Idle
        }
    }

    fun sendAudio(pcm: ByteArray) {
        if (!authReady || pcm.isEmpty()) return
        val frame = pcm.copyOf()
        postToTx {
            if (!authReady) return@postToTx
            when (sessionState) {
                SessionState.STARTING -> {
                    if (pendingAudio.size < MAX_PENDING_FRAMES) {
                        pendingAudio.add(frame)
                    }
                }

                SessionState.ACTIVE -> {
                    val socket = webSocket ?: return@postToTx
                    if (socket.queueSize() > MAX_SOCKET_QUEUE_BYTES) return@postToTx
                    sendFrame(KIND_AUDIO, frame)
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
            sendFrame(KIND_STOP, EMPTY_BODY)
        }
    }

    fun cancelSession() {
        postToTx {
            if (!authReady) return@postToTx
            if (sessionState == SessionState.NONE) return@postToTx
            sessionState = SessionState.NONE
            pendingAudio.clear()
            sendFrame(KIND_CANCEL, EMPTY_BODY)
        }
    }

    /** Sends pre-composed UTF-8 text directly to the PC for verbatim typing. */
    fun sendText(text: String): Boolean {
        if (!authReady || text.isEmpty()) return false
        val body = text.toByteArray(Charsets.UTF_8)
        postToTx {
            if (!authReady) return@postToTx
            if (!sendFrame(KIND_TEXT, body)) {
                _events.tryEmit(ClientEvent.Error("发送文字失败，连接可能已断开"))
            }
        }
        return true
    }

    fun shutdown() {
        closeSocket()
        txExecutor.shutdown()
        timeoutExecutor.shutdown()
        httpClient.dispatcher.executorService.shutdown()
        httpClient.connectionPool.evictAll()
        _state.value = ClientState.Idle
    }

    // ---------------------------------------------------------------- incoming

    private fun handleText(text: String) {
        val json = JSONObject(text)
        when (json.optString("t")) {
            "hello" -> handleHello(json)
            "ready" -> handleReady()
            "deny" -> handleDeny()
            "busy" -> handleBusy()
            else -> Log.d(TAG, "Ignoring PC message: $text")
        }
    }

    private fun handleHello(json: JSONObject) {
        if (authReady) return
        if (json.optInt("v", -1) != PROTOCOL_VERSION) {
            failAndClose("协议版本不一致")
            return
        }

        val pairId = json.optString("id").trim()
        val expected = expectedPairId
        if (pairId.isEmpty() || (expected != null && pairId != expected)) {
            failAndClose("配对信息不匹配，请重新扫码")
            return
        }

        val nonce = Crypto.base64UrlDecode(json.optString("n"))
        if (nonce == null || nonce.size != NONCE_PREFIX_SIZE) {
            failAndClose("握手数据无效")
            return
        }

        val secret = secretBytes
        if (secret == null) {
            failAndClose("缺少配对密钥")
            return
        }

        val authKey = Crypto.hmacSha256(secret, AUTH_LABEL)
        val proof = Crypto.hmacSha256(authKey, nonce + pairId.toByteArray(Charsets.UTF_8))
        val derivedAudioKey = Crypto.hmacSha256(secret, AUDIO_LABEL)

        audioKeySpec = SecretKeySpec(derivedAudioKey, "AES")
        nonce8 = nonce
        resolvedPairId = pairId
        pcName = json.optString("name").trim().ifEmpty { "电脑" }

        val auth = JSONObject()
            .put("t", "auth")
            .put("proof", Crypto.base64UrlEncode(proof))
            .toString()
        val socket = webSocket
        if (socket == null || !socket.send(auth)) {
            failAndClose("发送认证信息失败")
        }
    }

    private fun handleReady() {
        if (!authReady) {
            val pairId = resolvedPairId
            if (pairId == null) {
                failAndClose("认证顺序错误")
                return
            }
            timeoutFuture?.cancel(false)
            timeoutFuture = null
            frameCounter = 0L
            authReady = true
            _state.value = ClientState.Connected(pcName)
            _events.tryEmit(ClientEvent.Ready(pcName, pairId))
            return
        }

        // Second "ready": the PC accepted our KIND_START frame. Flush the
        // pre-roll captured while the round trip was in flight.
        postToTx {
            if (!authReady) return@postToTx
            if (sessionState != SessionState.STARTING) return@postToTx
            sessionState = SessionState.ACTIVE
            val buffered = pendingAudio.toList()
            pendingAudio.clear()
            for (frame in buffered) {
                if (!authReady) break
                if (!sendFrame(KIND_AUDIO, frame)) break
            }
        }
    }

    private fun handleDeny() {
        closeSocket()
        _state.value = ClientState.Disconnected("配对被拒绝")
        _events.tryEmit(ClientEvent.Denied)
    }

    private fun handleBusy() {
        if (!authReady) {
            // The v1 PC sends busy in response to START, but the task-level
            // contract also allows busy in place of the handshake ready.
            closeSocket()
            _state.value = ClientState.Disconnected("电脑正在别处录音")
            _events.tryEmit(ClientEvent.Busy)
            return
        }
        postToTx {
            if (sessionState == SessionState.STARTING) {
                sessionState = SessionState.NONE
                pendingAudio.clear()
                _events.tryEmit(ClientEvent.Busy)
            }
        }
    }

    // ---------------------------------------------------------------- socket

    private fun failAndClose(message: String) {
        closeSocket()
        _state.value = ClientState.Disconnected(message)
        _events.tryEmit(ClientEvent.Error(message))
    }

    private fun closeSocket() {
        connectionGeneration.incrementAndGet()
        timeoutFuture?.cancel(false)
        timeoutFuture = null
        authReady = false
        sessionState = SessionState.NONE
        val socket = webSocket
        webSocket = null
        if (socket != null) {
            try {
                socket.close(CLOSE_NORMAL, null)
            } catch (e: Exception) {
                Log.w(TAG, "Closing WebSocket failed", e)
            }
        }
    }

    private fun postToTx(block: () -> Unit) {
        try {
            txExecutor.execute { block() }
        } catch (e: RejectedExecutionException) {
            Log.w(TAG, "Tx executor is already shut down", e)
        }
    }

    // ---------------------------------------------------------------- framing

    private fun sendFrame(kind: Int, body: ByteArray): Boolean {
        if (!authReady) return false
        val socket = webSocket ?: return false
        val keySpec = audioKeySpec ?: return false
        val noncePrefix = nonce8 ?: return false

        val sequence = frameCounter + 1L
        if (sequence > UINT32_MAX) {
            _events.tryEmit(ClientEvent.Error("音频序号溢出，请重新连接"))
            return false
        }

        return try {
            noncePrefix.copyInto(txNonce, 0)
            writeUInt32BigEndian(txNonce, NONCE_PREFIX_SIZE, sequence)

            val cipher = txCipher ?: Cipher.getInstance(GCM_TRANSFORMATION).also { txCipher = it }
            cipher.init(
                Cipher.ENCRYPT_MODE,
                keySpec,
                GCMParameterSpec(GCM_TAG_BITS, txNonce),
            )

            txKindBuf[0] = kind.toByte()
            val frame = ByteArray(COUNTER_SIZE + cipher.getOutputSize(1 + body.size))
            writeUInt32BigEndian(frame, 0, sequence)
            var outOff = COUNTER_SIZE
            outOff += cipher.update(txKindBuf, 0, 1, frame, outOff)
            outOff += cipher.doFinal(body, 0, body.size, frame, outOff)

            // Counters must never be reused with the same GCM nonce, even if
            // send() reports a closed socket.
            frameCounter = sequence
            val sent = socket.send(frame.toByteString(0, outOff))
            if (!sent) Log.w(TAG, "WebSocket.send returned false")
            sent
        } catch (e: Exception) {
            Log.e(TAG, "Could not encrypt/send audio frame", e)
            _events.tryEmit(ClientEvent.Error("音频加密失败"))
            false
        }
    }

    private fun writeUInt32BigEndian(target: ByteArray, offset: Int, value: Long) {
        target[offset] = ((value ushr 24) and 0xFFL).toByte()
        target[offset + 1] = ((value ushr 16) and 0xFFL).toByte()
        target[offset + 2] = ((value ushr 8) and 0xFFL).toByte()
        target[offset + 3] = (value and 0xFFL).toByte()
    }

    private fun Endpoint.toWebSocketUrl(): HttpUrl? {
        val hostPart = if (host.contains(':') && !host.startsWith("[")) "[$host]" else host
        // OkHttp's HttpUrl only accepts http/https; Request.Builder rewrites ws→http on its
        // own, but we validate here first, so the scheme has to be rewritten too.
        return "http://$hostPart:$port/".toHttpUrlOrNull()
    }

    private inner class SocketListener(private val myGeneration: Int) : WebSocketListener() {
        private fun isCurrent(): Boolean = myGeneration == connectionGeneration.get()

        override fun onOpen(webSocket: WebSocket, response: Response) {
            if (isCurrent()) Log.d(TAG, "WebSocket open")
        }

        override fun onMessage(webSocket: WebSocket, text: String) {
            if (!isCurrent()) return
            try {
                handleText(text)
            } catch (e: Exception) {
                Log.w(TAG, "Invalid message from PC: $text", e)
                failAndClose("收到无法解析的电脑消息")
            }
        }

        override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
            if (isCurrent()) {
                Log.w(TAG, "Ignoring unexpected binary frame from PC (${bytes.size} bytes)")
            }
        }

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            try {
                webSocket.close(CLOSE_NORMAL, null)
            } catch (e: Exception) {
                Log.w(TAG, "Responding to close failed", e)
            }
        }

        override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
            if (!isCurrent()) return
            Log.d(TAG, "WebSocket closed: $code $reason")
            handleDisconnected("连接已断开")
        }

        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
            if (!isCurrent()) return
            Log.w(TAG, "WebSocket failure", t)
            val message = when (t) {
                is ConnectException -> "无法连接电脑，请检查 IP 和端口"
                is SocketTimeoutException -> "连接超时"
                else -> "网络连接中断"
            }
            handleDisconnected(message)
        }
    }

    private fun handleDisconnected(message: String) {
        closeSocket()
        _state.value = ClientState.Disconnected(message)
        _events.tryEmit(ClientEvent.Error(message))
    }

    private enum class SessionState {
        NONE,
        STARTING,
        ACTIVE,
    }

    companion object {
        private const val TAG = "TapSayClient"
        private const val PROTOCOL_VERSION = 1
        private const val SECRET_SIZE = 32
        private const val NONCE_PREFIX_SIZE = 8
        private const val GCM_NONCE_SIZE = 12
        private const val GCM_TAG_BITS = 128
        private const val GCM_TRANSFORMATION = "AES/GCM/NoPadding"
        private const val COUNTER_SIZE = 4
        private const val UINT32_MAX = 0xFFFF_FFFFL

        private const val KIND_START = 1
        private const val KIND_STOP = 2
        private const val KIND_CANCEL = 3
        private const val KIND_AUDIO = 4
        private const val KIND_TEXT = 5

        private const val CONNECT_TIMEOUT_SECONDS = 8L
        private const val HANDSHAKE_TIMEOUT_SECONDS = 8L
        private const val PING_INTERVAL_SECONDS = 15L
        private const val CLOSE_NORMAL = 1000

        // About one second of pre-roll while waiting for the PC to accept START.
        private const val MAX_PENDING_FRAMES = 25
        private const val MAX_SOCKET_QUEUE_BYTES = 512L * 1024L

        private val AUTH_LABEL = "tapsay/v1/auth".toByteArray(Charsets.UTF_8)
        private val AUDIO_LABEL = "tapsay/v1/audio".toByteArray(Charsets.UTF_8)
        private val EMPTY_BODY = ByteArray(0)
    }
}
