package com.tapsay.mic

import android.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * Small cryptography helpers shared by pairing and the WebSocket client.
 *
 * The wire format uses unpadded base64url everywhere. Android's [Base64] decoder
 * tolerates missing padding when [Base64.NO_PADDING] is set, so in practice both
 * padded and unpadded input from the PC is accepted.
 */
internal object Crypto {
    private const val HMAC_ALGORITHM = "HmacSHA256"
    private val BASE64_FLAGS = Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING

    fun hmacSha256(key: ByteArray, message: ByteArray): ByteArray {
        val mac = Mac.getInstance(HMAC_ALGORITHM)
        mac.init(SecretKeySpec(key, HMAC_ALGORITHM))
        return mac.doFinal(message)
    }

    fun base64UrlEncode(bytes: ByteArray): String =
        Base64.encodeToString(bytes, BASE64_FLAGS)

    fun base64UrlDecode(text: String): ByteArray? {
        val normalized = text.trim().trimEnd('=')
        if (normalized.isEmpty()) return null
        return try {
            Base64.decode(normalized, BASE64_FLAGS)
        } catch (e: IllegalArgumentException) {
            null
        }
    }
}
