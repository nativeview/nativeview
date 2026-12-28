package io.github.nativeview.app_lifecycle.example

import io.github.nativeview.hybrid.*

fun main() {
    // #region state
    val client = AppLifecycleClient()
    val snapshot = client.state()
    snapshot.state
    // #endregion state
}
