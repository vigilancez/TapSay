package com.tapsay.mic

import android.content.Context
import android.content.SharedPreferences

/** Light/dark preference. Defaults to `DARK` (legacy `"system"` falls back to `DARK`). */
enum class ThemeMode(val key: String, val label: String) {
    DARK("dark", "暗色"),
    LIGHT("light", "明亮"),
    ;

    companion object {
        fun fromKey(key: String?): ThemeMode = when (key) {
            LIGHT.key -> LIGHT
            else -> DARK
        }
    }
}

/** Resolves [ThemeMode] into "is dark". */
fun ThemeMode.isDark(): Boolean = this == ThemeMode.DARK

/** Interface language preference: system default, Simplified Chinese, or English. */
enum class AppLanguage(val key: String) {
    SYSTEM("system"),
    ZH("zh"),
    EN("en"),
    ;

    companion object {
        fun fromKey(key: String?): AppLanguage = when (key) {
            ZH.key -> ZH
            EN.key -> EN
            else -> SYSTEM
        }
    }
}

fun AppLanguage.isEnglish(): Boolean = when (this) {
    AppLanguage.EN -> true
    AppLanguage.ZH -> false
    AppLanguage.SYSTEM -> !java.util.Locale.getDefault().language.equals("zh", ignoreCase = true)
}

/** How the phone streams audio to the PC. */
enum class TransportMode(val key: String, val label: String) {
    NETWORK("network", "网络"),
    BLUETOOTH("bluetooth", "蓝牙"),
    ;

    companion object {
        fun fromKey(key: String?): TransportMode = when (key) {
            BLUETOOTH.key -> BLUETOOTH
            else -> NETWORK
        }
    }
}

/** Small SharedPreferences wrapper for look-and-feel and device visibility preferences ("ui" file). */
class UiPrefs(context: Context) {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    var themeMode: ThemeMode
        get() = ThemeMode.fromKey(prefs.getString(KEY_THEME, null))
        set(value) {
            prefs.edit().putString(KEY_THEME, value.key).apply()
        }

    var language: AppLanguage
        get() = AppLanguage.fromKey(prefs.getString(KEY_LANGUAGE, null))
        set(value) {
            prefs.edit().putString(KEY_LANGUAGE, value.key).apply()
        }

    var transportMode: TransportMode
        get() = TransportMode.fromKey(prefs.getString(KEY_TRANSPORT, null))
        set(value) {
            prefs.edit().putString(KEY_TRANSPORT, value.key).apply()
        }

    var lastBtAddress: String?
        get() = prefs.getString(KEY_BT_ADDRESS, null)?.takeIf { it.isNotBlank() }
        set(value) {
            prefs.edit().putString(KEY_BT_ADDRESS, value.orEmpty()).apply()
        }

    var lastBtName: String?
        get() = prefs.getString(KEY_BT_NAME, null)?.takeIf { it.isNotBlank() }
        set(value) {
            prefs.edit().putString(KEY_BT_NAME, value.orEmpty()).apply()
        }

    /** Network device keys explicitly hidden from the main screen (empty = all shown). */
    var hiddenNetworkKeys: Set<String>
        get() = prefs.getStringSet(KEY_HIDDEN_NET, emptySet()).orEmpty().toSet()
        set(value) {
            prefs.edit().putStringSet(KEY_HIDDEN_NET, value).apply()
        }

    /** Bonded Bluetooth MAC addresses explicitly pinned to the main screen (empty = none shown). */
    var pinnedBtAddresses: Set<String>
        get() = prefs.getStringSet(KEY_PINNED_BT, emptySet()).orEmpty().toSet()
        set(value) {
            prefs.edit().putStringSet(KEY_PINNED_BT, value).apply()
        }

    companion object {
        private const val PREFS_NAME = "ui"
        private const val KEY_THEME = "theme"
        private const val KEY_LANGUAGE = "language"
        private const val KEY_TRANSPORT = "transport"
        private const val KEY_BT_ADDRESS = "bt_address"
        private const val KEY_BT_NAME = "bt_name"
        private const val KEY_HIDDEN_NET = "hidden_net_keys"
        private const val KEY_PINNED_BT = "pinned_bt_addrs"
    }
}
