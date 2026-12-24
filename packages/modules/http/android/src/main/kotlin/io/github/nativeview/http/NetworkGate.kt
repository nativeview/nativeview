package io.github.nativeview.http

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import io.github.nativeview.hybrid.HttpNetworkConstraints
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import javax.net.SocketFactory

/** No current network satisfies the constraints. */
internal class NotAdmitted : IOException("no network satisfies the session's constraints")

/** Admits traffic only on networks that satisfy [constraints]. */
internal class NetworkGate(context: Context, val constraints: HttpNetworkConstraints) {
    private val connectivity = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    val restricts = !constraints.allowsCellular || !constraints.allowsExpensive || !constraints.allowsConstrained

    /** Binds every connection to an admitted network, so traffic cannot move to another one later. */
    val sockets: SocketFactory = if (restricts) BoundSockets() else SocketFactory.getDefault()

    /** Returns once traffic is admitted; fails instead of waiting unless the constraints say to wait. */
    fun enter(signal: StopSignal, onWaiting: () -> Unit) {
        if (!restricts && !constraints.waitsForConnectivity) return
        var announced = false
        while (admitted() == null) {
            if (!constraints.waitsForConnectivity) throw refused()
            if (!announced) onWaiting()
            announced = true
            signal.sleep(RECHECK_MILLIS)
        }
    }

    /**
     * Fails without a network, so that a background transfer waits for one instead of using up its
     * retries. Android 15 also hides the network from an app in the background until the system
     * itself starts the job, which `WorkManager` may be ahead of.
     */
    fun requireNetwork() {
        if (!constraints.waitsForConnectivity && connectivity.activeNetwork == null) throw refused()
    }

    private fun admitted(): Network? {
        val network = connectivity.activeNetwork ?: return null
        val capabilities = connectivity.getNetworkCapabilities(network) ?: return null
        return network.takeIf { capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) && admits(capabilities) }
    }

    private fun admits(capabilities: NetworkCapabilities): Boolean {
        val metered = !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) &&
            !(Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED))
        val dataSaver = connectivity.restrictBackgroundStatus == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED
        return when {
            !constraints.allowsCellular && capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> false
            !constraints.allowsExpensive && metered -> false
            !constraints.allowsConstrained && metered && dataSaver -> false
            else -> true
        }
    }

    private fun refused() = NotAdmitted()

    private inner class BoundSockets : SocketFactory() {
        override fun createSocket(): Socket {
            val network = admitted() ?: throw refused()
            return Socket().also(network::bindSocket)
        }

        override fun createSocket(host: String, port: Int) = connected(InetSocketAddress(host, port))

        override fun createSocket(host: InetAddress, port: Int) = connected(InetSocketAddress(host, port))

        override fun createSocket(host: String, port: Int, localHost: InetAddress, localPort: Int) =
            connected(InetSocketAddress(host, port), InetSocketAddress(localHost, localPort))

        override fun createSocket(host: InetAddress, port: Int, localHost: InetAddress, localPort: Int) =
            connected(InetSocketAddress(host, port), InetSocketAddress(localHost, localPort))

        private fun connected(remote: InetSocketAddress, local: InetSocketAddress? = null) = createSocket().apply {
            local?.let(::bind)
            connect(remote)
        }
    }

    private companion object {
        const val RECHECK_MILLIS = 250L
    }
}
