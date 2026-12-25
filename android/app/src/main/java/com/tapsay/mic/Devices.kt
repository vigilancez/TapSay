package com.tapsay.mic

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONObject

/** Connection transport channel available for a computer. */
enum class ConnectionChannel(val key: String, val label: String) {
    LAN("lan", "局域网"),
    TAILSCALE("tailscale", "Tailscale"),
    BLUETOOTH("bluetooth", "蓝牙"),
    ;

    companion object {
        fun fromKey(key: String?): ConnectionChannel? = entries.firstOrNull { it.key == key }
    }
}

/** Returns true for Tailscale / CGNAT IPv4 addresses (`100.64.0.0/10`). */
fun isTailscaleHost(host: String): Boolean {
    val parts = host.trim().split('.')
    if (parts.size != 4) return false
    val a = parts[0].toIntOrNull() ?: return false
    val b = parts[1].toIntOrNull() ?: return false
    return a == 100 && b in 64..127
}

/**
 * A computer remembered by the phone. One logical PC can simultaneously hold a LAN endpoint,
 * a Tailscale endpoint, and a bonded Bluetooth MAC address so the main screen shows a single
 * button per PC and long-pressing switches between its configured channels.
 */
class Device(
    val key: String,
    val name: String,
    /** Optional user-defined display name shown on the main screen instead of [name]. */
    val alias: String = "",
    val pairId: String,
    val secret: ByteArray,
    val lanHost: String = "",
    val lanPort: Int = 0,
    val tailscaleHost: String = "",
    val tailscalePort: Int = 0,
    val btAddress: String = "",
    val btName: String = "",
    val preferredChannel: ConnectionChannel = ConnectionChannel.LAN,
    val showOnHome: Boolean = true,
    val lastUsedAt: Long = 0L,
) {
    val hasLan: Boolean get() = lanHost.isNotBlank() && lanPort in 1..65535 && secret.size == PairingStore.SECRET_SIZE
    val hasTailscale: Boolean get() = tailscaleHost.isNotBlank() && tailscalePort in 1..65535 && secret.size == PairingStore.SECRET_SIZE
    val hasBluetooth: Boolean get() = btAddress.isNotBlank()

    val availableChannels: List<ConnectionChannel>
        get() = buildList {
            if (hasLan) add(ConnectionChannel.LAN)
            if (hasTailscale) add(ConnectionChannel.TAILSCALE)
            if (hasBluetooth) add(ConnectionChannel.BLUETOOTH)
        }

    /** Effective channel to connect on: preferred if configured, else first available. */
    val activeChannel: ConnectionChannel
        get() = if (preferredChannel in availableChannels) {
            preferredChannel
        } else {
            availableChannels.firstOrNull() ?: preferredChannel
        }

    /** System/default name reported by the PC or Bluetooth device. */
    val defaultLabel: String
        get() = name.ifBlank {
            btName.ifBlank {
                when {
                    lanHost.isNotBlank() -> "$lanHost:$lanPort"
                    tailscaleHost.isNotBlank() -> "$tailscaleHost:$tailscalePort"
                    btAddress.isNotBlank() -> btAddress
                    else -> key
                }
            }
        }

    /** Display name shown on the main screen: custom alias if set, otherwise [defaultLabel]. */
    val label: String
        get() = alias.trim().ifBlank { defaultLabel }

    fun endpointFor(channel: ConnectionChannel): Endpoint? = when (channel) {
        ConnectionChannel.LAN -> if (hasLan) Endpoint(lanHost, lanPort) else null
        ConnectionChannel.TAILSCALE -> if (hasTailscale) Endpoint(tailscaleHost, tailscalePort) else null
        ConnectionChannel.BLUETOOTH -> null
    }

    fun pairingFor(channel: ConnectionChannel): Pairing? {
        val ep = endpointFor(channel) ?: return null
        if (secret.size != PairingStore.SECRET_SIZE) return null
        return Pairing(ep.host, ep.port, pairId, secret)
    }

    fun channelDetail(channel: ConnectionChannel): String = when (channel) {
        ConnectionChannel.LAN -> if (hasLan) "$lanHost:$lanPort" else "未配置"
        ConnectionChannel.TAILSCALE -> if (hasTailscale) "$tailscaleHost:$tailscalePort" else "未配置"
        ConnectionChannel.BLUETOOTH -> if (hasBluetooth) btName.ifBlank { btAddress } else "未绑定"
    }

    fun copy(
        key: String = this.key,
        name: String = this.name,
        alias: String = this.alias,
        pairId: String = this.pairId,
        secret: ByteArray = this.secret,
        lanHost: String = this.lanHost,
        lanPort: Int = this.lanPort,
        tailscaleHost: String = this.tailscaleHost,
        tailscalePort: Int = this.tailscalePort,
        btAddress: String = this.btAddress,
        btName: String = this.btName,
        preferredChannel: ConnectionChannel = this.preferredChannel,
        showOnHome: Boolean = this.showOnHome,
        lastUsedAt: Long = this.lastUsedAt,
    ): Device = Device(
        key = key,
        name = name,
        alias = alias,
        pairId = pairId,
        secret = secret,
        lanHost = lanHost,
        lanPort = lanPort,
        tailscaleHost = tailscaleHost,
        tailscalePort = tailscalePort,
        btAddress = btAddress,
        btName = btName,
        preferredChannel = preferredChannel,
        showOnHome = showOnHome,
        lastUsedAt = lastUsedAt,
    )
}

/**
 * Remembers every configured computer in the "pairing" SharedPreferences.
 * Transparently migrates older single-endpoint device entries into the multi-channel schema.
 */
class DeviceStore(context: Context) {
    private val prefs: SharedPreferences = context.applicationContext
        .getSharedPreferences(PairingStore.PREFS_NAME, Context.MODE_PRIVATE)

    fun list(): List<Device> {
        val raw = prefs.getString(KEY_DEVICES, null)
        val devices = if (raw.isNullOrBlank()) migrateLegacy() else parse(raw)
        return devices.sortedByDescending { it.lastUsedAt }
    }

    fun current(): Device? {
        val all = list()
        val key = prefs.getString(KEY_CURRENT, null)
        return all.firstOrNull { it.key == key } ?: all.firstOrNull()
    }

    /**
     * Merges a newly scanned/manual network [pairing] into an existing matching computer
     * (by `pairId`, matching endpoint, or same name) without erasing its other channel
     * (LAN vs Tailscale) or its bound Bluetooth device.
     */
    fun upsertNetworkPairing(
        pairing: Pairing,
        knownName: String = "",
        makeCurrent: Boolean = true,
    ): Device {
        val all = list().toMutableList()
        val isTs = isTailscaleHost(pairing.host)
        val targetChannel = if (isTs) ConnectionChannel.TAILSCALE else ConnectionChannel.LAN
        val now = System.currentTimeMillis()

        val idx = all.indexOfFirst { d ->
            (pairing.pairId.isNotBlank() && d.pairId == pairing.pairId) ||
                (knownName.isNotBlank() && d.name.equals(knownName, ignoreCase = true)) ||
                (d.lanHost == pairing.host && d.lanPort == pairing.port) ||
                (d.tailscaleHost == pairing.host && d.tailscalePort == pairing.port)
        }

        val updated = if (idx >= 0) {
            val old = all.removeAt(idx)
            val newKey = if (old.key.startsWith("bt:") && pairing.pairId.isNotBlank()) {
                pairing.pairId
            } else {
                old.key
            }
            old.copy(
                key = newKey,
                name = knownName.ifBlank { old.name },
                pairId = pairing.pairId.ifBlank { old.pairId },
                secret = pairing.secret,
                lanHost = if (isTs) old.lanHost else pairing.host,
                lanPort = if (isTs) old.lanPort else pairing.port,
                tailscaleHost = if (isTs) pairing.host else old.tailscaleHost,
                tailscalePort = if (isTs) pairing.port else old.tailscalePort,
                preferredChannel = targetChannel,
                showOnHome = true,
                lastUsedAt = now,
            )
        } else {
            val key = pairing.pairId.ifBlank { "${pairing.host}:${pairing.port}" }
            Device(
                key = key,
                name = knownName,
                pairId = pairing.pairId,
                secret = pairing.secret,
                lanHost = if (isTs) "" else pairing.host,
                lanPort = if (isTs) 0 else pairing.port,
                tailscaleHost = if (isTs) pairing.host else "",
                tailscalePort = if (isTs) pairing.port else 0,
                preferredChannel = targetChannel,
                showOnHome = true,
                lastUsedAt = now,
            )
        }

        all.add(updated)
        persist(all)
        if (makeCurrent) setCurrent(updated.key)
        return updated
    }

    /**
     * Auto-links any bonded Bluetooth device whose name matches an existing computer that
     * does not yet have a Bluetooth address bound. Returns true if any device changed.
     */
    fun autoBindMatchingBluetooth(bonded: List<BtDeviceInfo>): Boolean {
        if (bonded.isEmpty()) return false
        val all = list().toMutableList()
        var changed = false
        for (i in all.indices) {
            val d = all[i]
            if (d.hasBluetooth || d.name.isBlank()) continue
            val match = bonded.firstOrNull { it.name.equals(d.name, ignoreCase = true) }
            if (match != null) {
                all[i] = d.copy(btAddress = match.address, btName = match.name)
                changed = true
            }
        }
        if (changed) persist(all)
        return changed
    }

    /** Binds a Bluetooth device to an existing computer (by key). */
    fun bindBluetoothToDevice(key: String, bt: BtDeviceInfo): Device? {
        val all = list().toMutableList()
        val idx = all.indexOfFirst { it.key == key }
        if (idx < 0) return null
        val updated = all[idx].copy(btAddress = bt.address, btName = bt.name)
        all[idx] = updated
        persist(all)
        return updated
    }

    /** Adds a Bluetooth-only computer (or links it to a same-name computer if one exists). */
    fun addBluetoothDevice(bt: BtDeviceInfo, makeCurrent: Boolean = false): Device {
        val all = list().toMutableList()
        val now = System.currentTimeMillis()
        val existingIdx = all.indexOfFirst {
            it.btAddress.equals(bt.address, ignoreCase = true) ||
                (it.name.isNotBlank() && it.name.equals(bt.name, ignoreCase = true))
        }
        val updated = if (existingIdx >= 0) {
            val old = all.removeAt(existingIdx)
            old.copy(
                btAddress = bt.address,
                btName = bt.name,
                showOnHome = true,
                lastUsedAt = now,
            )
        } else {
            Device(
                key = "bt:${bt.address}",
                name = bt.name,
                pairId = "",
                secret = ByteArray(0),
                btAddress = bt.address,
                btName = bt.name,
                preferredChannel = ConnectionChannel.BLUETOOTH,
                showOnHome = true,
                lastUsedAt = now,
            )
        }
        all.add(updated)
        persist(all)
        if (makeCurrent) setCurrent(updated.key)
        return updated
    }

    /** Clears one channel from a device; deletes the device if no channels remain. */
    fun removeChannel(key: String, channel: ConnectionChannel) {
        val all = list().toMutableList()
        val idx = all.indexOfFirst { it.key == key }
        if (idx < 0) return
        val old = all[idx]
        val updated = when (channel) {
            ConnectionChannel.LAN -> old.copy(lanHost = "", lanPort = 0)
            ConnectionChannel.TAILSCALE -> old.copy(tailscaleHost = "", tailscalePort = 0)
            ConnectionChannel.BLUETOOTH -> old.copy(btAddress = "", btName = "")
        }
        if (updated.availableChannels.isEmpty()) {
            all.removeAt(idx)
            persist(all)
            if (prefs.getString(KEY_CURRENT, null) == key) {
                val next = all.maxByOrNull { it.lastUsedAt }
                if (next != null) setCurrent(next.key) else prefs.edit().remove(KEY_CURRENT).apply()
            }
        } else {
            all[idx] = updated.copy(preferredChannel = updated.activeChannel)
            persist(all)
        }
    }

    fun setPreferredChannel(key: String, channel: ConnectionChannel): Device? {
        val all = list().toMutableList()
        val idx = all.indexOfFirst { it.key == key }
        if (idx < 0) return null
        val updated = all[idx].copy(preferredChannel = channel, lastUsedAt = System.currentTimeMillis())
        all[idx] = updated
        persist(all)
        return updated
    }

    fun setShowOnHome(key: String, show: Boolean) {
        val all = list().toMutableList()
        val idx = all.indexOfFirst { it.key == key }
        if (idx < 0) return
        all[idx] = all[idx].copy(showOnHome = show)
        persist(all)
    }

    fun setAlias(key: String, alias: String) {
        val all = list().toMutableList()
        val idx = all.indexOfFirst { it.key == key }
        if (idx < 0) return
        all[idx] = all[idx].copy(alias = alias.trim())
        persist(all)
    }

    /**
     * Records a successful connection, updates the PC display name (and merges with any
     * other entry that turns out to have the same PC name or pairId!).
     */
    fun touch(key: String, name: String? = null, pairId: String? = null): Device? {
        val all = list().toMutableList()
        val idx = all.indexOfFirst { it.key == key }
        if (idx < 0) return null
        var cur = all.removeAt(idx)
        val cleanName = name?.trim()?.takeIf { it.isNotEmpty() } ?: cur.name
        val cleanPairId = pairId?.trim()?.takeIf { it.isNotEmpty() } ?: cur.pairId
        cur = cur.copy(name = cleanName, pairId = cleanPairId, lastUsedAt = System.currentTimeMillis())

        // If another device entry has the same PC name or pairId, merge them into one!
        val dupIdx = all.indexOfFirst { other ->
            (cleanPairId.isNotBlank() && other.pairId == cleanPairId) ||
                (cleanName.isNotBlank() && other.name.equals(cleanName, ignoreCase = true))
        }
        if (dupIdx >= 0) {
            val other = all.removeAt(dupIdx)
            cur = cur.copy(
                alias = cur.alias.ifBlank { other.alias },
                pairId = cur.pairId.ifBlank { other.pairId },
                secret = if (cur.secret.size == PairingStore.SECRET_SIZE) cur.secret else other.secret,
                lanHost = cur.lanHost.ifBlank { other.lanHost },
                lanPort = if (cur.lanPort > 0) cur.lanPort else other.lanPort,
                tailscaleHost = cur.tailscaleHost.ifBlank { other.tailscaleHost },
                tailscalePort = if (cur.tailscalePort > 0) cur.tailscalePort else other.tailscalePort,
                btAddress = cur.btAddress.ifBlank { other.btAddress },
                btName = cur.btName.ifBlank { other.btName },
                showOnHome = cur.showOnHome || other.showOnHome,
            )
        }

        all.add(cur)
        persist(all)
        setCurrent(cur.key)
        return cur
    }

    fun remove(key: String) {
        val all = list().filterNot { it.key == key }
        persist(all)
        if (prefs.getString(KEY_CURRENT, null) == key) {
            val next = all.maxByOrNull { it.lastUsedAt }
            if (next != null) setCurrent(next.key) else prefs.edit().remove(KEY_CURRENT).apply()
        }
    }

    fun setCurrent(key: String) {
        prefs.edit().putString(KEY_CURRENT, key).apply()
    }

    fun recordDeny(): Int {
        val next = prefs.getInt(PairingStore.KEY_DENY_COUNT, 0) + 1
        prefs.edit().putInt(PairingStore.KEY_DENY_COUNT, next).apply()
        return next
    }

    fun resetDenies() {
        prefs.edit().putInt(PairingStore.KEY_DENY_COUNT, 0).apply()
    }

    // ---------------------------------------------------------------- storage

    private fun persist(devices: List<Device>) {
        val array = JSONArray()
        devices.forEach { d ->
            array.put(
                JSONObject()
                    .put("key", d.key)
                    .put("name", d.name)
                    .put("alias", d.alias)
                    .put("pairId", d.pairId)
                    .put("secret", if (d.secret.isNotEmpty()) Crypto.base64UrlEncode(d.secret) else "")
                    .put("lanHost", d.lanHost)
                    .put("lanPort", d.lanPort)
                    .put("tailscaleHost", d.tailscaleHost)
                    .put("tailscalePort", d.tailscalePort)
                    .put("btAddress", d.btAddress)
                    .put("btName", d.btName)
                    .put("preferredChannel", d.preferredChannel.key)
                    .put("showOnHome", d.showOnHome)
                    .put("lastUsedAt", d.lastUsedAt),
            )
        }
        prefs.edit().putString(KEY_DEVICES, array.toString()).apply()
    }

    private fun parse(raw: String): List<Device> = runCatching {
        val array = JSONArray(raw)
        (0 until array.length()).mapNotNull { index ->
            val item = array.optJSONObject(index) ?: return@mapNotNull null
            val secretStr = item.optString("secret")
            val secret = if (secretStr.isNotBlank()) {
                Crypto.base64UrlDecode(secretStr) ?: ByteArray(0)
            } else {
                ByteArray(0)
            }

            var lanHost = item.optString("lanHost")
            var lanPort = item.optInt("lanPort", 0)
            var tsHost = item.optString("tailscaleHost")
            var tsPort = item.optInt("tailscalePort", 0)
            val btAddress = item.optString("btAddress")
            val btName = item.optString("btName")

            // Migrate previous schema (`host` + `port`).
            if (lanHost.isBlank() && tsHost.isBlank()) {
                val legacyHost = item.optString("host")
                val legacyPort = item.optInt("port", 0)
                if (legacyHost.isNotBlank() && legacyPort in 1..65535) {
                    if (isTailscaleHost(legacyHost)) {
                        tsHost = legacyHost
                        tsPort = legacyPort
                    } else {
                        lanHost = legacyHost
                        lanPort = legacyPort
                    }
                }
            }

            val defaultChannel = when {
                lanHost.isNotBlank() -> ConnectionChannel.LAN
                tsHost.isNotBlank() -> ConnectionChannel.TAILSCALE
                btAddress.isNotBlank() -> ConnectionChannel.BLUETOOTH
                else -> return@mapNotNull null
            }
            val prefChannel = ConnectionChannel.fromKey(item.optString("preferredChannel"))
                ?: defaultChannel

            val key = item.optString("key").ifBlank {
                item.optString("pairId").ifBlank {
                    lanHost.ifBlank { tsHost.ifBlank { "bt:$btAddress" } }
                }
            }

            Device(
                key = key,
                name = item.optString("name"),
                alias = item.optString("alias"),
                pairId = item.optString("pairId"),
                secret = secret,
                lanHost = lanHost,
                lanPort = lanPort,
                tailscaleHost = tsHost,
                tailscalePort = tsPort,
                btAddress = btAddress,
                btName = btName,
                preferredChannel = prefChannel,
                showOnHome = item.optBoolean("showOnHome", true),
                lastUsedAt = item.optLong("lastUsedAt"),
            )
        }
    }.getOrDefault(emptyList())

    private fun migrateLegacy(): List<Device> {
        val host = prefs.getString(PairingStore.KEY_HOST, null)?.trim().orEmpty()
        if (host.isEmpty()) return emptyList()
        val port = prefs.getInt(PairingStore.KEY_PORT, -1)
        val secret = prefs.getString(PairingStore.KEY_SECRET, null)
            ?.let { Crypto.base64UrlDecode(it) } ?: return emptyList()
        if (port !in 1..65535 || secret.size != PairingStore.SECRET_SIZE) return emptyList()
        val isTs = isTailscaleHost(host)
        val device = Device(
            key = "legacy",
            name = "",
            pairId = prefs.getString(PairingStore.KEY_PAIR_ID, "").orEmpty(),
            secret = secret,
            lanHost = if (isTs) "" else host,
            lanPort = if (isTs) 0 else port,
            tailscaleHost = if (isTs) host else "",
            tailscalePort = if (isTs) port else 0,
            preferredChannel = if (isTs) ConnectionChannel.TAILSCALE else ConnectionChannel.LAN,
            showOnHome = true,
            lastUsedAt = System.currentTimeMillis(),
        )
        persist(listOf(device))
        setCurrent(device.key)
        return listOf(device)
    }

    private companion object {
        const val KEY_DEVICES = "devices"
        const val KEY_CURRENT = "currentKey"
    }
}
