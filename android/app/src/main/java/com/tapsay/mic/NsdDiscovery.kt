package com.tapsay.mic

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.util.Log
import java.util.ArrayDeque

/**
 * Browses `_tapsay._tcp.` and resolves services whose TXT `id` matches the
 * saved pair id. NsdManager only allows one resolve at a time, so found
 * services are queued and resolved one after another.
 */
class NsdDiscovery(context: Context) {
    private val appContext = context.applicationContext
    private val nsdManager: NsdManager? =
        appContext.getSystemService(Context.NSD_SERVICE) as? NsdManager

    private var discoveryListener: NsdManager.DiscoveryListener? = null

    @Volatile
    private var expectedPairId: String? = null

    @Volatile
    private var onFound: ((Endpoint) -> Unit)? = null

    @Volatile
    private var running = false

    private var multicastLock: WifiManager.MulticastLock? = null
    private val pending = ArrayDeque<NsdServiceInfo>()
    private var resolving = false

    fun start(pairId: String, onFound: (Endpoint) -> Unit) {
        val manager = nsdManager
        if (manager == null) {
            Log.w(TAG, "NsdManager is not available on this device")
            return
        }
        if (pairId.isBlank()) return

        stop()

        expectedPairId = pairId
        this.onFound = onFound
        acquireMulticastLock()

        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {
                Log.d(TAG, "Discovery started: $serviceType")
            }

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                if (!running) return
                synchronized(this@NsdDiscovery) {
                    pending.addLast(serviceInfo)
                }
                resolveNext()
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                Log.d(TAG, "Service lost: ${serviceInfo.serviceName}")
            }

            override fun onDiscoveryStopped(serviceType: String) {
                Log.d(TAG, "Discovery stopped: $serviceType")
            }

            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                Log.w(TAG, "Discovery failed to start: $errorCode")
                running = false
                releaseMulticastLock()
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                Log.w(TAG, "Discovery failed to stop: $errorCode")
            }
        }

        discoveryListener = listener
        running = true
        try {
            manager.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
        } catch (e: IllegalArgumentException) {
            Log.w(TAG, "discoverServices rejected", e)
            running = false
            releaseMulticastLock()
        }
    }

    fun stop() {
        val manager = nsdManager
        val listener = discoveryListener
        discoveryListener = null
        running = false
        synchronized(this) {
            pending.clear()
            resolving = false
        }
        onFound = null
        expectedPairId = null

        if (manager != null && listener != null) {
            try {
                manager.stopServiceDiscovery(listener)
            } catch (e: IllegalArgumentException) {
                Log.w(TAG, "stopServiceDiscovery rejected", e)
            }
        }
        releaseMulticastLock()
    }

    private fun resolveNext() {
        val manager = nsdManager ?: return
        val info = takeNextPending() ?: return

        val listener = object : NsdManager.ResolveListener {
            override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                Log.w(TAG, "Resolve failed for ${serviceInfo.serviceName}: $errorCode")
                synchronized(this@NsdDiscovery) {
                    resolving = false
                }
                resolveNext()
            }

            override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                val pairId = expectedPairId
                val id = serviceInfo.attributes?.get(TXT_ID)?.toString(Charsets.UTF_8)
                val host = serviceInfo.host?.hostAddress
                val port = serviceInfo.port

                synchronized(this@NsdDiscovery) {
                    resolving = false
                }

                if (running && id != null && id == pairId && host != null && host.isNotBlank() && port in 1..65535) {
                    if (isPrivateIpv4(host)) {
                        Log.d(TAG, "Resolved TapSay at $host:$port")
                        onFound?.invoke(Endpoint(host, port))
                    } else {
                        // A PC can also own VPN/link-local addresses; a phone cannot route
                        // to those, so never let them replace the address from the QR code.
                        Log.w(TAG, "Ignoring non-LAN address $host for ${serviceInfo.serviceName}")
                    }
                }
                resolveNext()
            }
        }

        try {
            manager.resolveService(info, listener)
        } catch (e: IllegalArgumentException) {
            Log.w(TAG, "resolveService rejected", e)
            synchronized(this) {
                resolving = false
            }
            resolveNext()
        }
    }

    private fun takeNextPending(): NsdServiceInfo? = synchronized(this) {
        if (!running || resolving || pending.isEmpty()) {
            null
        } else {
            resolving = true
            pending.removeFirst()
        }
    }

    private fun acquireMulticastLock() {
        synchronized(this) {
            if (multicastLock != null) return
            val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager ?: return
            val lock = wifi.createMulticastLock(MULTICAST_LOCK_TAG)
            lock.setReferenceCounted(false)
            try {
                lock.acquire()
                multicastLock = lock
            } catch (e: SecurityException) {
                Log.w(TAG, "MulticastLock was denied", e)
            }
        }
    }

    private fun releaseMulticastLock() {
        val lock = synchronized(this) {
            val current = multicastLock
            multicastLock = null
            current
        }
        if (lock == null) return
        try {
            if (lock.isHeld) lock.release()
        } catch (e: RuntimeException) {
            Log.w(TAG, "MulticastLock release failed", e)
        }
    }

    /**
     * True for addresses a phone can plausibly reach on a private network: RFC1918 plus the
     * 100.64/10 CGNAT range Tailscale hands out (the PC may advertise its tailnet address).
     * Link-local, public addresses and IPv6 literals are still rejected.
     */
    private fun isPrivateIpv4(host: String): Boolean {
        val parts = host.split('.')
        if (parts.size != 4) return false
        val octets = parts.map { it.toIntOrNull() ?: return false }
        if (octets.any { it < 0 || it > 255 }) return false
        val (a, b) = octets
        return a == 10 ||
            (a == 100 && b in 64..127) ||
            (a == 192 && b == 168) ||
            (a == 172 && b in 16..31)
    }

    companion object {
        private const val TAG = "NsdDiscovery"
        private const val SERVICE_TYPE = "_tapsay._tcp."
        private const val TXT_ID = "id"
        private const val MULTICAST_LOCK_TAG = "tapsay-mdns"
    }
}
