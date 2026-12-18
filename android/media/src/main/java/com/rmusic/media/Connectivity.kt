package com.rmusic.media

import android.content.Context
import android.net.*
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged

class Connectivity(context: Context) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)

    fun onLan() = manager.getNetworkCapabilities(manager.activeNetwork)?.let {
        it.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
            it.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
    } == true

    fun unmeteredWifi(): Boolean =
        manager.getNetworkCapabilities(manager.activeNetwork)?.let {
            it.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                it.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        } == true

    fun online() =
        manager
            .getNetworkCapabilities(manager.activeNetwork)
            ?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true

    data class State(val network: String, val available: Boolean, val unmeteredWifi: Boolean)

    fun changes() = callbackFlow {
        val initial = manager.activeNetwork
        trySend(State(initial?.toString().orEmpty(), online(), unmeteredWifi()))
        val callback =
            object : ConnectivityManager.NetworkCallback() {
                private var current = initial

                override fun onAvailable(network: Network) {
                    current = network
                }

                override fun onCapabilitiesChanged(
                    network: Network,
                    capabilities: NetworkCapabilities,
                ) {
                    if (network != current) return
                    trySend(State(
                        network.toString(),
                        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET),
                        capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                            capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED),
                    ))
                }

                override fun onLost(network: Network) {
                    if (network == current) {
                        current = null
                        trySend(State("", false, false))
                    }
                }
            }
        manager.registerDefaultNetworkCallback(callback)
        awaitClose { manager.unregisterNetworkCallback(callback) }
    }
        .distinctUntilChanged()
}
