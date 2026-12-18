package io.github.nativeview.webview.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.WebViewCapabilities
import io.github.nativeview.hybrid.WebViewClient
import io.github.nativeview.hybrid.WebViewConfig
import io.github.nativeview.hybrid.WebViewDirectConstants
import io.github.nativeview.hybrid.WebViewNavigationState
import io.github.nativeview.hybrid.WebViewProvider
import kotlinx.coroutines.runBlocking

private class ExampleWebViewProvider : WebViewProvider {
    var url = "about:blank"

    override fun capabilities(surfaceToken: Long) = WebViewCapabilities(
        supported = true,
        supportsEvaluateScript = true,
        supportsPostMessage = true,
        supportsHistoryQuery = true,
        supportsLoadHtml = true,
    )
    override fun createSession(surfaceToken: Long, config: WebViewConfig): Int {
        url = config.initialUrl.ifEmpty { "about:blank" }
        return 1
    }
    override fun closeSession(surfaceToken: Long, sessionId: Int) {}
    override fun navigate(surfaceToken: Long, sessionId: Int, url: String) { this.url = url }
    override fun loadHtml(surfaceToken: Long, sessionId: Int, html: String, baseUrl: String?) {}
    override fun reload(surfaceToken: Long, sessionId: Int) {}
    override fun stopLoading(surfaceToken: Long, sessionId: Int) {}
    override fun goBack(surfaceToken: Long, sessionId: Int) {}
    override fun goForward(surfaceToken: Long, sessionId: Int) {}
    override fun setAllowsBackForward(surfaceToken: Long, sessionId: Int, enabled: Boolean) {}
    override fun navigationState(surfaceToken: Long, sessionId: Int) = WebViewNavigationState(progressBps = 10_000, attached = true)
    override fun currentUrl(surfaceToken: Long, sessionId: Int) = url
    override fun postMessage(surfaceToken: Long, sessionId: Int, message: String) {}
    override fun evaluateScript(surfaceToken: Long, requestId: Long, sessionId: Int, script: String, onDone: (Int, String?) -> Unit) {
        onDone(0, "eval:$script")
    }
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(WebViewDirectConstants.SERVICE_ID, ExampleWebViewProvider())

    // #region quickstart
    val webview = WebViewClient()
    val sid = webview.createSession(
        WebViewConfig(initialUrl = "https://example.com/", allowsBackForward = true, javascriptEnabled = true),
    )
    webview.navigate(sid, "https://example.com/docs")
    val url = webview.currentUrl(sid)
    val result = webview.evaluateScript(sid, "document.title")
    webview.closeSession(sid)
    // #endregion quickstart

    check(url == "https://example.com/docs" && result == "eval:document.title")
    println("Kotlin WebViewClient example passed: url=$url")
}
