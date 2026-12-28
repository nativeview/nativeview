package io.github.nativeview.network.example

import io.github.nativeview.hybrid.*

suspend fun main() {
    // #region check
    val route = NetworkClient().status()
    val download = route.online && !route.constrained && !route.metered && !route.expensive
    // #endregion check
    println(download)
}
