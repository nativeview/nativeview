package io.github.nativeview.webauth.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.WebAuthClient
import io.github.nativeview.hybrid.WebAuthDirectConstants
import io.github.nativeview.hybrid.WebAuthOutcome
import io.github.nativeview.hybrid.WebAuthProvider
import io.github.nativeview.hybrid.WebAuthRequest
import io.github.nativeview.hybrid.WebAuthResult
import kotlinx.coroutines.runBlocking

private class DemoWebAuthProvider : WebAuthProvider {
    override fun canAuthenticate(surfaceToken: Long): Boolean = true
    override fun authenticate(
        surfaceToken: Long,
        requestId: Long,
        request: WebAuthRequest,
        onDone: (Int, WebAuthResult?) -> Unit,
    ) {
        onDone(
            WireCodec.ModStatus.OK.code,
            WebAuthResult(
                outcome = WebAuthOutcome.Completed,
                callbackUrl = "${request.callbackScheme}://callback?code=demo-code&state=s1",
            ),
        )
    }
    override fun cancelSession(surfaceToken: Long) {}
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(WebAuthDirectConstants.SERVICE_ID, DemoWebAuthProvider())
    try {
        // #region quickstart
        val auth = WebAuthClient()
        val available = auth.canAuthenticate()
        val result = auth.authenticate(
            WebAuthRequest(
                url = "https://idp.example.com/authorize?state=s1",
                callbackScheme = "myapp",
                ephemeralSession = true,
            ),
        )
        // #endregion quickstart

        check(available)
        check(result.outcome == WebAuthOutcome.Completed)
        check(result.callbackUrl == "myapp://callback?code=demo-code&state=s1")
        println("Kotlin WebAuthClient example passed: ${result.callbackUrl}")
    } finally {
        NvServiceRegistry.clear()
    }
}
