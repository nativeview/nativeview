package io.github.nativeview.network

import io.github.nativeview.hybrid.*
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build

/** Register once and close when the owning application releases its service registry. */
class AndroidNetworkHost(
    context: Context,
    private val changed: (NetworkStatus) -> Unit = {},
) : NetworkProvider, AutoCloseable {
    private val manager = requireNotNull(context.getSystemService(ConnectivityManager::class.java))
    @Volatile private var closed = false
    @Volatile private var current = read()
    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = refresh()
        override fun onLost(network: Network) = refresh(lost = network)
        override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) = refresh()
        override fun onBlockedStatusChanged(network: Network, blocked: Boolean) = refresh()
    }
    private val restrictions = object : android.content.BroadcastReceiver() {
        override fun onReceive(context: Context, intent: android.content.Intent) = refresh()
    }
    private val app = context.applicationContext

    init {
        manager.registerDefaultNetworkCallback(callback)
        val filter = android.content.IntentFilter(ConnectivityManager.ACTION_RESTRICT_BACKGROUND_CHANGED)
        if (Build.VERSION.SDK_INT >= 33) app.registerReceiver(restrictions, filter, Context.RECEIVER_NOT_EXPORTED)
        else app.registerReceiver(restrictions, filter)
        refresh(initial = true)
    }

    private fun read(lost: Network? = null): NetworkStatus {
        val caps = manager.activeNetwork?.takeUnless { it == lost }?.let(manager::getNetworkCapabilities)
        val link = when {
            caps == null -> InterfaceType.None
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> InterfaceType.Wifi
            caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> InterfaceType.Cellular
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> InterfaceType.Ethernet
            else -> InterfaceType.Other
        }
        val metered = caps != null && !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) &&
            (Build.VERSION.SDK_INT < 30 || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED))
        return NetworkStatus(
            online = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true,
            link = link, metered = metered,
            constrained = metered && manager.restrictBackgroundStatus == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED,
            expensive = metered,
        )
    }

    @Synchronized private fun refresh(lost: Network? = null, initial: Boolean = false) {
        if (closed) return
        val next = read(lost)
        if (initial || current != next) {
            current = next
            changed(next)
        }
    }

    override fun status(surfaceToken: Long): NetworkStatus = current

    @Synchronized override fun close() {
        if (closed) return
        closed = true
        manager.unregisterNetworkCallback(callback)
        app.unregisterReceiver(restrictions)
    }
}
