package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.AuthChallenge
import io.github.nativeview.hybrid.AuthChallengeDecision
import io.github.nativeview.hybrid.HttpAuthChallengeKind
import io.github.nativeview.hybrid.HttpAuthDecisionKind
import okhttp3.Challenge
import okhttp3.Credentials
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.atomic.AtomicLong

internal data class Credential(val username: String, val password: String)

/** Asks the app for credentials through `auth_challenge` events. */
internal class Challenges(private val isObserved: () -> Boolean, private val emit: (AuthChallenge) -> Unit) {
    private val lock = Monitor()
    private val nextId = AtomicLong(1)

    /** Open challenges; the value is set once the app has answered. */
    private val open = HashMap<Long, AuthChallengeDecision?>()

    /**
     * Returns the credential to use, or `null` to hand the caller the server's `401` or `407`.
     * That is also the answer when nobody listens or answers within [waitMillis].
     */
    fun ask(challenge: AuthChallenge, waitMillis: Long, signal: StopSignal): Credential? {
        if (!isObserved()) return null
        val id = nextId.getAndIncrement()
        lock.hold { open[id] = null }
        val wake = { lock.hold { lock.wakeAll() } }
        signal.onStop(wake)
        try {
            emit(challenge.copy(challengeId = id))
            val decision = await(id, waitMillis, signal) ?: return null
            return when (decision.decision) {
                HttpAuthDecisionKind.UseCredential -> decision.username?.let { Credential(it, decision.password.orEmpty()) }
                HttpAuthDecisionKind.CancelProtectionSpace -> throw Stopped(StopCause.Cancelled)
                HttpAuthDecisionKind.PerformDefaultHandling, HttpAuthDecisionKind.Reject -> null
            }
        } finally {
            signal.removeHook(wake)
            lock.hold { open.remove(id) }
        }
    }

    private fun await(id: Long, waitMillis: Long, signal: StopSignal): AuthChallengeDecision? {
        val until = System.nanoTime() + waitMillis * 1_000_000
        lock.hold {
            while (true) {
                signal.check()
                open[id]?.let { return it }
                val left = (until - System.nanoTime()) / 1_000_000
                if (left <= 0) return null
                lock.await(left)
            }
        }
    }

    fun respond(id: Long, decision: AuthChallengeDecision) {
        if (decision.clientIdentity != null) throw unsupported("set client identities in the session's TLS configuration")
        lock.hold {
            if (id !in open || open[id] != null) throw failure(ModStatus.NOT_FOUND, "no open challenge $id")
            open[id] = decision
            lock.wakeAll()
        }
    }
}

/** Computes `Authorization` values for the challenges Android can answer. */
internal sealed class AuthScheme(val kind: HttpAuthChallengeKind, val realm: String?) {
    abstract fun authorize(credential: Credential, method: String, target: String): String

    private class Basic(realm: String?, private val challenge: Challenge) : AuthScheme(HttpAuthChallengeKind.Basic, realm) {
        // RFC 7617: servers that say so take UTF-8. OkHttp reads that parameter for us.
        override fun authorize(credential: Credential, method: String, target: String) =
            Credentials.basic(credential.username, credential.password, challenge.charset)
    }

    /** RFC 7616 with `qop=auth` or, for old servers, without `qop`. */
    private class Digest(
        realm: String,
        private val nonce: String,
        private val opaque: String?,
        private val algorithm: String?,
        private val hash: String,
        private val hasQop: Boolean,
    ) : AuthScheme(HttpAuthChallengeKind.Digest, realm) {
        override fun authorize(credential: Credential, method: String, target: String): String {
            val clientNonce = ByteArray(16).also(random::nextBytes).joinToString("") { "%02x".format(it) }
            var secret = digest("${credential.username}:$realm:${credential.password}")
            if (algorithm?.endsWith("-sess", ignoreCase = true) == true) secret = digest("$secret:$nonce:$clientNonce")
            val request = digest("$method:$target")
            val answer = digest(if (hasQop) "$secret:$nonce:$COUNT:$clientNonce:auth:$request" else "$secret:$nonce:$request")
            return buildString {
                append("Digest username=\"").append(quoted(credential.username))
                append("\", realm=\"").append(quoted(realm.orEmpty()))
                append("\", nonce=\"").append(nonce).append("\", uri=\"").append(target)
                append("\", response=\"").append(answer).append('"')
                algorithm?.let { append(", algorithm=").append(it) }
                opaque?.let { append(", opaque=\"").append(it).append('"') }
                if (hasQop) append(", qop=auth, nc=").append(COUNT).append(", cnonce=\"").append(clientNonce).append('"')
            }
        }

        private fun digest(text: String) =
            MessageDigest.getInstance(hash).digest(text.toByteArray()).joinToString("") { "%02x".format(it) }

        private fun quoted(text: String) = text.replace("\\", "\\\\").replace("\"", "\\\"")
    }

    companion object {
        /** Every answer uses a fresh client nonce, so its use count is always one. */
        private const val COUNT = "00000001"
        private val random = SecureRandom()

        /** The strongest challenge that can be answered, or `null` when there is none. */
        fun strongest(challenges: List<Challenge>): AuthScheme? =
            challenges.filter { it.scheme.equals("Digest", true) }.mapNotNull(::digest).firstOrNull()
                ?: challenges.firstOrNull { it.scheme.equals("Basic", true) }?.let { Basic(it.authParams["realm"], it) }

        private fun digest(challenge: Challenge): AuthScheme? {
            val params = challenge.authParams
            val algorithm = params["algorithm"]
            val hash = when (algorithm?.lowercase()?.removeSuffix("-sess")) {
                null, "md5" -> "MD5"
                "sha-256" -> "SHA-256"
                else -> return null
            }
            val qop = params["qop"]?.split(',')?.map { it.trim().lowercase() }
            if (qop != null && "auth" !in qop) return null
            return Digest(params["realm"] ?: return null, params["nonce"] ?: return null, params["opaque"], algorithm, hash, qop != null)
        }
    }
}
