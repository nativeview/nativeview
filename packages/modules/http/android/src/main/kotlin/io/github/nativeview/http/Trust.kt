package io.github.nativeview.http

import android.annotation.SuppressLint
import android.net.http.X509TrustManagerExtensions
import androidx.annotation.VisibleForTesting
import io.github.nativeview.hybrid.HttpClientIdentity
import io.github.nativeview.hybrid.HttpHostPin
import io.github.nativeview.hybrid.HttpTlsConfig
import io.github.nativeview.hybrid.HttpTlsVersion
import okhttp3.CertificatePinner
import okhttp3.ConnectionSpec
import okhttp3.OkHttpClient
import okhttp3.TlsVersion
import okio.ByteString.Companion.decodeBase64
import okio.ByteString.Companion.toByteString
import java.io.ByteArrayInputStream
import java.net.Socket
import java.security.GeneralSecurityException
import java.security.KeyFactory
import java.security.KeyStore
import java.security.Principal
import java.security.PrivateKey
import java.security.cert.CertificateException
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.security.spec.PKCS8EncodedKeySpec
import javax.net.ssl.KeyManager
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509ExtendedKeyManager
import javax.net.ssl.X509TrustManager

/** Applies a session's TLS versions, pins, extra authorities, and client identity to OkHttp. */
internal object Trust {
    private const val PIN_BYTES = 32

    fun configure(client: OkHttpClient.Builder, tls: HttpTlsConfig, allowCleartext: Boolean) {
        val versions = versions(tls)
        val secure = ConnectionSpec.Builder(ConnectionSpec.MODERN_TLS).tlsVersions(*versions).build()
        client.connectionSpecs(if (allowCleartext) listOf(secure, ConnectionSpec.CLEARTEXT) else listOf(secure))
        client.certificatePinner(pinner(tls.spkiSha256Pins))

        val identity = tls.clientIdentity?.let(::identity)
        if (tls.extraCaPem.isEmpty() && identity == null) return
        val system = trustManager(null)
        val trust = if (tls.extraCaPem.isEmpty()) system else CombinedTrust(system, trustManager(authorities(tls.extraCaPem)))
        val context = SSLContext.getInstance("TLS")
        context.init(identity?.let { arrayOf<KeyManager>(it) }, arrayOf(trust), null)
        client.sslSocketFactory(context.socketFactory, trust)
    }

    private fun versions(tls: HttpTlsConfig): Array<TlsVersion> {
        if (tls.minVersion.rawValue > tls.maxVersion.rawValue) throw invalid("min_version is above max_version")
        val supported = SSLContext.getDefault().supportedSSLParameters.protocols
        val versions = listOf(HttpTlsVersion.Tls13 to TlsVersion.TLS_1_3, HttpTlsVersion.Tls12 to TlsVersion.TLS_1_2)
            .filter { (spec, _) -> spec.rawValue in tls.minVersion.rawValue..tls.maxVersion.rawValue }
            .map { it.second }
            .filter { it.javaName in supported }
        // TLS 1.3 needs Android 10.
        if (versions.isEmpty()) throw unsupported("this Android version lacks the requested TLS version")
        return versions.toTypedArray()
    }

    private fun pinner(pins: List<HttpHostPin>): CertificatePinner {
        val pinner = CertificatePinner.Builder()
        for (pin in pins) {
            // An empty or malformed set would otherwise leave the host unprotected.
            val host = pin.host.trim().removeSuffix(".").lowercase()
            if (host.isEmpty() || '*' in host) throw invalid("invalid pinned host '${pin.host}'")
            if (pin.spkiSha256Pins.isEmpty()) throw invalid("no pins given for '${pin.host}'")
            val pattern = if (pin.includeSubdomains) "**.$host" else host
            for (digest in pin.spkiSha256Pins) {
                if (digest.size != PIN_BYTES) throw invalid("a pin for '${pin.host}' is not a SHA-256 digest")
                pinner.add(pattern, "sha256/${digest.toByteString().base64()}")
            }
        }
        return pinner.build()
    }

    private fun authorities(pems: List<ByteArray>): KeyStore {
        val store = emptyStore()
        pems.flatMap(::certificates).forEachIndexed { index, certificate ->
            store.setCertificateEntry("authority-$index", certificate)
        }
        return store
    }

    private fun certificates(pem: ByteArray): List<X509Certificate> = try {
        CertificateFactory.getInstance("X.509").generateCertificates(ByteArrayInputStream(pem))
            .map { it as X509Certificate }
            .ifEmpty { throw invalid("no certificate found in the PEM data") }
    } catch (e: CertificateException) {
        throw invalid("invalid certificate: ${e.message}")
    }

    private fun trustManager(store: KeyStore?): X509TrustManager {
        val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
        factory.init(store)
        return factory.trustManagers.firstNotNullOf { it as? X509TrustManager }
    }

    private fun emptyStore() = KeyStore.getInstance(KeyStore.getDefaultType()).apply { load(null, null) }

    @VisibleForTesting
    internal fun identity(identity: HttpClientIdentity): X509ExtendedKeyManager = try {
        when (identity) {
            is HttpClientIdentity.OsKeystoreAlias -> {
                val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
                fromStore(store, identity.value, null) ?: throw invalid("AndroidKeyStore has no key '${identity.value}'")
            }
            is HttpClientIdentity.Pkcs12 -> {
                val passphrase = identity.passphrase.toCharArray()
                val store = KeyStore.getInstance("PKCS12").apply { load(ByteArrayInputStream(identity.data), passphrase) }
                store.aliases().asSequence().firstNotNullOfOrNull { fromStore(store, it, passphrase) }
                    ?: throw invalid("the PKCS#12 archive has no private key")
            }
            is HttpClientIdentity.Pem -> Identity(privateKey(identity.keyPem), certificates(identity.certPem).toTypedArray())
        }
    } catch (e: GeneralSecurityException) {
        throw invalid("unusable client identity: ${e.message}")
    } catch (e: java.io.IOException) {
        throw invalid("unusable client identity: ${e.message}")
    }

    private fun fromStore(store: KeyStore, alias: String, passphrase: CharArray?): Identity? {
        val key = store.getKey(alias, passphrase) as? PrivateKey ?: return null
        val chain = store.getCertificateChain(alias)?.map { it as X509Certificate } ?: return null
        return Identity(key, chain.toTypedArray())
    }

    private fun privateKey(pem: ByteArray): PrivateKey {
        val text = pem.decodeToString()
        val begin = "-----BEGIN PRIVATE KEY-----"
        if (begin !in text) throw unsupported("PEM private keys must be unencrypted PKCS#8 (BEGIN PRIVATE KEY)")
        val der = text.substringAfter(begin).substringBefore("-----END").filterNot(Char::isWhitespace).decodeBase64()
            ?: throw invalid("the private key is not valid base64")
        val spec = PKCS8EncodedKeySpec(der.toByteArray())
        return listOf("RSA", "EC").firstNotNullOfOrNull { algorithm ->
            try {
                KeyFactory.getInstance(algorithm).generatePrivate(spec)
            } catch (_: GeneralSecurityException) {
                null
            }
        } ?: throw unsupported("the private key is neither RSA nor EC")
    }

    /** Presents one fixed identity to every server that asks for a client certificate. */
    private class Identity(private val key: PrivateKey, private val chain: Array<X509Certificate>) : X509ExtendedKeyManager() {
        override fun chooseClientAlias(types: Array<String>?, issuers: Array<Principal>?, socket: Socket?) = choose(types)

        /** Asked instead by TLS providers whose sockets wrap an engine, such as an updated Conscrypt. */
        override fun chooseEngineClientAlias(types: Array<String>?, issuers: Array<Principal>?, engine: SSLEngine?) = choose(types)

        private fun choose(types: Array<String>?) =
            ALIAS.takeIf { types.orEmpty().any { it == key.algorithm || it.startsWith("${key.algorithm}_") } }

        override fun getClientAliases(type: String, issuers: Array<Principal>?) = arrayOf(ALIAS)

        override fun getPrivateKey(alias: String) = key

        override fun getCertificateChain(alias: String) = chain

        override fun chooseServerAlias(type: String, issuers: Array<Principal>?, socket: Socket?): String? = null

        override fun getServerAliases(type: String, issuers: Array<Principal>?): Array<String>? = null

        private companion object {
            const val ALIAS = "identity"
        }
    }
}

/** Trusts what the system trusts, then what the session's own authorities have signed. */
@SuppressLint("CustomX509TrustManager")
internal class CombinedTrust(private val system: X509TrustManager, private val own: X509TrustManager) : X509TrustManager {
    private val systemByHost = VerifiedPath(system)
    private val ownByHost = VerifiedPath(own)

    /** Found by reflection: apps with per-domain network security rules require the host. */
    @Suppress("unused")
    fun checkServerTrusted(chain: Array<X509Certificate>, authType: String, host: String): List<X509Certificate> = try {
        systemByHost.check(chain, authType, host)
    } catch (_: CertificateException) {
        ownByHost.check(chain, authType, host)
    }

    override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) = try {
        system.checkServerTrusted(chain, authType)
    } catch (_: CertificateException) {
        own.checkServerTrusted(chain, authType)
    }

    override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) =
        throw CertificateException("this trust manager only verifies servers")

    override fun getAcceptedIssuers(): Array<X509Certificate> = system.acceptedIssuers + own.acceptedIssuers
}

/**
 * Verifies a chain and returns the path to its trust anchor. Only certificates on that path may
 * satisfy a pin, whatever else the server sent.
 */
private class VerifiedPath(private val manager: X509TrustManager) {
    /** `null` where the platform's managers do not report the path, as on a desktop JVM. */
    private val platform = try {
        X509TrustManagerExtensions(manager)
    } catch (_: IllegalArgumentException) {
        null
    }

    fun check(chain: Array<X509Certificate>, authType: String, host: String): List<X509Certificate> {
        platform?.let { return it.checkServerTrusted(chain, authType, host) }
        manager.checkServerTrusted(chain, authType)
        val anchors = manager.acceptedIssuers
        val path = mutableListOf(chain.first())
        while (path.last() !in anchors) {
            path += (anchors + chain).firstOrNull { it !in path && signs(it, path.last()) } ?: break
        }
        return path
    }

    private fun signs(issuer: X509Certificate, certificate: X509Certificate) =
        issuer.subjectX500Principal == certificate.issuerX500Principal && try {
            certificate.verify(issuer.publicKey)
            true
        } catch (_: GeneralSecurityException) {
            false
        }
}
