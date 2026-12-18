package io.github.nativeview.securestore.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.SecureStoreClient
import io.github.nativeview.hybrid.SecureStoreDirectConstants
import io.github.nativeview.hybrid.SecureStoreProvider

private class DemoSecureStoreProvider : SecureStoreProvider {
    private val map = LinkedHashMap<Pair<String, String>, ByteArray>()

    override fun get(surfaceToken: Long, service: String, account: String): ByteArray? =
        map[service to account]?.copyOf()

    override fun set(surfaceToken: Long, service: String, account: String, secret: ByteArray) {
        map[service to account] = secret.copyOf()
    }

    override fun delete(surfaceToken: Long, service: String, account: String): Boolean =
        map.remove(service to account) != null
}

private fun runQuickstart(): ByteArray? {
    // #region quickstart
    val store = SecureStoreClient()
    store.set("com.example.myapp", "api-token", "sk_demo".toByteArray(Charsets.UTF_8))
    val secret = store.get("com.example.myapp", "api-token")
    store.delete("com.example.myapp", "api-token")
    // #endregion quickstart
    return secret
}

fun main() {
    NvServiceRegistry.registerProvider(SecureStoreDirectConstants.SERVICE_ID, DemoSecureStoreProvider())
    try {
        val secret = runQuickstart()
        check(secret != null && secret.toString(Charsets.UTF_8) == "sk_demo") { "unexpected secret" }
        println("Kotlin SecureStoreClient example passed")
    } finally {
        NvServiceRegistry.clear()
    }
}
