package com.tapsay.mic

import android.content.Context
import android.content.SharedPreferences
import android.net.Uri

/**
 * A saved pairing. [pairId] may be empty when the user typed the address by
 * hand: in that case the id is adopted from the PC's hello message and saved
 * after a successful authentication.
 */
class Pairing(
    val host: String,
    val port: Int,
    val pairId: String,
    val secret: ByteArray,
)

/**
 * Persists the pairing in SharedPreferences named "pairing". The 32-byte secret
 * is stored base64url-encoded; the denials counter makes "clear after repeated
 * denies" work across app restarts too.
 */
class PairingStore(context: Context) {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun load(): Pairing? {
        val host = prefs.getString(KEY_HOST, null)?.trim().orEmpty()
        if (host.isEmpty()) return null
        val port = prefs.getInt(KEY_PORT, -1)
        if (port !in 1..65535) return null
        val pairId = prefs.getString(KEY_PAIR_ID, "").orEmpty()
        val encodedSecret = prefs.getString(KEY_SECRET, null) ?: return null
        val secret = Crypto.base64UrlDecode(encodedSecret) ?: return null
        if (secret.size != SECRET_SIZE) return null
        return Pairing(host, port, pairId, secret)
    }

    fun save(pairing: Pairing) {
        prefs.edit()
            .putString(KEY_HOST, pairing.host)
            .putInt(KEY_PORT, pairing.port)
            .putString(KEY_PAIR_ID, pairing.pairId)
            .putString(KEY_SECRET, Crypto.base64UrlEncode(pairing.secret))
            .apply()
    }

    fun clear() {
        prefs.edit().clear().apply()
    }

    /** Returns how many consecutive authentication denials have been recorded. */
    fun recordDeny(): Int {
        val next = prefs.getInt(KEY_DENY_COUNT, 0) + 1
        prefs.edit().putInt(KEY_DENY_COUNT, next).apply()
        return next
    }

    fun resetDenies() {
        prefs.edit().putInt(KEY_DENY_COUNT, 0).apply()
    }

    companion object {
        const val PREFS_NAME = "pairing"
        const val SECRET_SIZE = 32

        // Shared with DeviceStore: the multi-device list lives in the same prefs file and
        // reuses the denial counter.
        const val KEY_HOST = "host"
        const val KEY_PORT = "port"
        const val KEY_PAIR_ID = "pairId"
        const val KEY_SECRET = "secret"
        const val KEY_DENY_COUNT = "denyCount"

        /**
         * Parses `tapsay://pair?v=1&id=<pairId>&h=<ip>&p=<port>&k=<base64url secret>`.
         * Returns null for anything that is not a valid v1 pairing URI.
         */
        fun parseQr(contents: String): Pairing? {
            val uri = Uri.parse(contents.trim())
            if (!"tapsay".equals(uri.scheme, ignoreCase = true)) return null
            if (!"pair".equals(uri.host, ignoreCase = true)) return null
            if (uri.getQueryParameter("v")?.toIntOrNull() != 1) return null

            val pairId = uri.getQueryParameter("id")?.trim().orEmpty()
            val host = uri.getQueryParameter("h")?.trim().orEmpty()
            val port = uri.getQueryParameter("p")?.toIntOrNull() ?: return null
            val encodedSecret = uri.getQueryParameter("k")?.trim().orEmpty()
            if (pairId.isEmpty() || host.isEmpty()) return null
            if (port !in 1..65535 || encodedSecret.isEmpty()) return null

            val secret = Crypto.base64UrlDecode(encodedSecret) ?: return null
            if (secret.size != SECRET_SIZE) return null
            return Pairing(host = host, port = port, pairId = pairId, secret = secret)
        }
    }
}
