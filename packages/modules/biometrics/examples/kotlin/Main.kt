package io.github.nativeview.biometrics.example

import io.github.nativeview.hybrid.*

suspend fun main() {
    val optionsJson = readln()
    // #region check
    val options = PasskeyAssertion(optionsJson, "example.com", Verification.Required, false)
    val response = BiometricsClient().authenticatePasskey(options)
    // #endregion check
    println("Return the assertion to your relying party (${response.length} characters).")
}
