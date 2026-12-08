package io.github.nativeview.webview.example

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvWebviewPolicy

data class UrlPreset(
    val tagKey: String,
    val label: String,
    val url: String,
)

enum class PolicyProbe(val tagKey: String, val label: String) {
    JavascriptScheme("JavascriptScheme", "Probe: javascript:"),
    FileScheme("FileScheme", "Probe: file:///"),
    DataScheme("DataScheme", "Probe: data:text/html"),
    EmbeddedNulUrl("EmbeddedNulUrl", "Probe: Embedded NUL"),
    ControlCharsUrl("ControlCharsUrl", "Probe: CRLF URL"),
    MissingAuthorityUrl("MissingAuthorityUrl", "Probe: Empty Host"),
    OversizedUrl("OversizedUrl", "Probe: Oversized URL"),
    UnsafeHtmlBaseUrl("UnsafeHtmlBaseUrl", "Probe: Unsafe HTML Base"),
    OversizedHtmlBaseUrl("OversizedHtmlBaseUrl", "Probe: Oversized HTML Base"),
    OversizedMessage("OversizedMessage", "Probe: Oversized Message"),
    UnsafeInitialUrl("UnsafeInitialUrl", "Probe: Unsafe Initial URL"),
}

object Presets {
    const val DEFAULT_BASE_URL: String = "https://nativeview.org/sandbox"
    const val DEFAULT_MESSAGE: String = "ping:android-views"
    const val DEFAULT_SCRIPT: String = "document.title"
    const val CUSTOM_USER_AGENT: String = "NativeViewShowcase/1.0 (Android)"

    val safeUrls: List<UrlPreset> = listOf(
        UrlPreset("about_blank", "about:blank", "about:blank"),
        UrlPreset("nativeview_docs", "nativeview.org", "https://nativeview.org/docs"),
        UrlPreset("example_com", "example.com", "https://example.com"),
    )

    val interactiveHtml: String = """
        <!doctype html>
        <html lang="en">
        <head>
          <meta charset="utf-8" />
          <meta name="viewport" content="width=device-width, initial-scale=1" />
          <title>NativeView Android Showcase</title>
          <style>
            body {
              margin: 0; padding: 16px; font-family: sans-serif;
              background: #0f172a; color: #e2e8f0; line-height: 1.5;
            }
            .card {
              background: #1e293b; border: 1px solid #334155; border-radius: 8px;
              padding: 12px; margin-bottom: 12px;
            }
            h1 { font-size: 16px; margin: 0 0 6px; color: #f8fafc; }
            p { margin: 0 0 10px; color: #94a3b8; font-size: 13px; }
            button {
              background: #2563eb; color: #ffffff; border: 0; border-radius: 6px;
              padding: 8px 12px; font-size: 13px; font-weight: 600; margin-right: 8px;
            }
            pre {
              background: #020617; color: #38bdf8; padding: 8px; border-radius: 6px;
              font-size: 12px; overflow-x: auto; margin: 6px 0 0;
            }
          </style>
        </head>
        <body>
          <div class="card">
            <h1>NativeView Android WebView</h1>
            <p>Loaded offline via <code>loadHtml</code> without network access.</p>
            <button id="send-btn" onclick="sendNativePing()">JS &rarr; Native Ping</button>
          </div>
          <div class="card">
            <strong>Last Native &rarr; JS Message</strong>
            <pre id="inbox">(waiting for postMessage)</pre>
          </div>
          <script>
            window.__nvSeq = 0;
            function sendNativePing() {
              window.__nvSeq += 1;
              const payload = 'js-ping #' + window.__nvSeq + ' from ' + document.title;
              if (window.nvWebView && window.nvWebView.postMessage) {
                window.nvWebView.postMessage(payload);
              }
            }
            window.addEventListener('message', function(ev) {
              const el = document.getElementById('inbox');
              if (el) el.textContent = String(ev.data);
            });
          </script>
        </body>
        </html>
    """.trimIndent()

    val secondaryHtml: String = """
        <!doctype html>
        <html lang="en">
        <head>
          <meta charset="utf-8" />
          <title>NativeView Secondary Page</title>
          <style>
            body { margin: 0; padding: 16px; font-family: sans-serif; background: #111827; color: #f1f5f9; }
            h1 { font-size: 16px; margin: 0 0 8px; }
            p { color: #94a3b8; font-size: 13px; }
          </style>
        </head>
        <body>
          <h1>Secondary Local Document</h1>
          <p>Use Back / Forward controls to exercise WebView history navigation.</p>
        </body>
        </html>
    """.trimIndent()

    fun policySummary(): String {
        val maxUrlKib = NvWebviewPolicy.WEBVIEW_MAX_URL_BYTES / 1024
        val maxMsgKib = NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES / 1024
        return "Policy (NvWebviewPolicy): maxUrl=${maxUrlKib} KiB (${NvWebviewPolicy.WEBVIEW_MAX_URL_BYTES} B) | maxMsg=${maxMsgKib} KiB (${NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES} B)"
    }

    fun oversizedUrl(fillChar: Char = 'a'): String =
        "https://example.com/" + fillChar.toString().repeat(NvWebviewPolicy.WEBVIEW_MAX_URL_BYTES)

    fun oversizedMessage(fillChar: Char = 'm'): String =
        fillChar.toString().repeat(NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES + 1)

    fun statusName(code: Int): String =
        WireCodec.ModStatus.entries.firstOrNull { it.code == code }?.name ?: "STATUS_$code"

    fun formatDirectError(error: Throwable): String {
        if (error is WireCodec.DirectException) {
            val status = statusName(error.statusCode())
            val detail = error.message?.takeIf { it.isNotBlank() }
            return if (detail != null) "$status: $detail" else status
        }
        return error.message ?: error.javaClass.simpleName
    }
}
