package io.github.nativeview.websocket

import io.github.nativeview.hybrid.SocketOptions
import io.github.nativeview.hybrid.SocketRetry
import okhttp3.OkHttpClient
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.ByteString.Companion.encodeUtf8
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class ConnectionTest {
    @Test fun guideOptions() {
        // #region connect
        val options = SocketOptions(url = "wss://chat.example.test/room")
        // #endregion connect
        // #region retry
        val configured = options.copy(retry = SocketRetry(initialMs = 250, limitMs = 4000, attempts = 5))
        // #endregion retry
        assertEquals(5, configured.retry?.attempts)
    }

    @Test fun loopback() {
        MockWebServer().use { server ->
            server.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
                override fun onOpen(webSocket: WebSocket, response: Response) {
                    webSocket.send("hello")
                    webSocket.send("data".encodeUtf8())
                }
                override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                    webSocket.close(code, reason)
                }
            }))
            val options = SocketOptions(allowLoopback = true, url = server.url("/").toString().replaceFirst("http", "ws"), origin = "https://example.test")
            val events = LinkedBlockingQueue<Connection.Event>()
            Connection(OkHttpClient(), options) { events.add(it) }.use { socket ->
                socket.start()
                assertEquals(Connection.Event.Opened, events.poll(5, TimeUnit.SECONDS))
                assertEquals("https://example.test", server.takeRequest().getHeader("Origin"))
                assertEquals(Connection.Event.Text("hello"), events.poll(5, TimeUnit.SECONDS))
                assertEquals(Connection.Event.Binary("data".encodeUtf8()), events.poll(5, TimeUnit.SECONDS))
                assertThrows(IllegalArgumentException::class.java) { socket.close(1006, "") }
                socket.close(4001, "done")
                assertEquals(Connection.Event.Closed(4001, "done"), events.poll(5, TimeUnit.SECONDS))
            }
        }
    }
}
