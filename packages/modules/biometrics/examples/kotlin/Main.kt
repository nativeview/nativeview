package io.github.nativeview.biometrics.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import kotlinx.coroutines.runBlocking

// Synthetic request and response for the desktop example. No authenticator is involved.
private const val DEMO_OPTIONS = """{"challenge":"ZGVtby1jaGFsbGVuZ2U","rpId":"example.com","userVerification":"required"}"""
private const val DEMO_ASSERTION = """{"id":"ZGVtbw","rawId":"ZGVtbw","type":"public-key",
    "response":{"authenticatorData":"ZGVtbw","clientDataJSON":"e30","signature":"ZGVtbw"}}"""

private class DemoBiometricsProvider : BiometricsProvider {
    override fun probe(
        surfaceToken: Long,
        requestId: Long,
        authenticator: Authenticator,
        onDone: (Int, Availability?) -> Unit,
    ) {
        val state = if (authenticator == Authenticator.Passkey) Availability.Available else Availability.Unavailable
        onDone(ModStatus.OK.code, state)
    }

    override fun authenticatePasskey(
        surfaceToken: Long,
        requestId: Long,
        options: PasskeyAssertion,
        onDone: (Int, String?) -> Unit,
    ) {
        if (options.rpId == "example.com" && options.optionsJson == DEMO_OPTIONS &&
            options.userVerification == Verification.Required && !options.conditional
        ) {
            onDone(ModStatus.OK.code, DEMO_ASSERTION)
        } else {
            onDone(ModStatus.INVALID_ARG.code, null)
        }
    }

    override fun authenticate(
        surfaceToken: Long,
        requestId: Long,
        reason: String,
        allowDeviceCredential: Boolean,
        onDone: (Int, Boolean?) -> Unit,
    ) = onDone(ModStatus.UNSUPPORTED.code, null)

    override fun createPasskey(
        surfaceToken: Long,
        requestId: Long,
        options: PasskeyRegistration,
        onDone: (Int, String?) -> Unit,
    ) = onDone(ModStatus.UNSUPPORTED.code, null)

    override fun isConditionalMediationAvailable(surfaceToken: Long, requestId: Long, onDone: (Int, Boolean?) -> Unit) =
        onDone(ModStatus.OK.code, false)

    override fun abort(surfaceToken: Long) {}
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(BiometricsDirectConstants.SERVICE_ID, DemoBiometricsProvider())
    try {
        val optionsJson = DEMO_OPTIONS
        // #region check
        val options = PasskeyAssertion(optionsJson, "example.com", Verification.Required, false)
        val response = BiometricsClient().authenticatePasskey(options)
        // #endregion check

        check(response == DEMO_ASSERTION)
        println("Kotlin BiometricsClient example passed: ${response.length} characters")
    } finally {
        NvServiceRegistry.clear()
    }
}
