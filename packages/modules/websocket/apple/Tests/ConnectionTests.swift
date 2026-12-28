import XCTest
@testable import NativeViewWebSocket

final class ConnectionTests: XCTestCase {
    @MainActor
    func testCloseWithoutOpeningAndInvalidInput() async throws {
        for url in ["https://example.test", "ws://user@example.test", "ws://example.test/#fragment"] {
            XCTAssertThrowsError(try Connection(options: SocketOptions(url: url)) { _ in })
        }
        for host in ["127.0.0.1", "localhost", "169.254.169.254", "10.0.0.1", "172.20.1.1",
                     "192.168.0.1", "[fc00::1]", "[fe80::1]", "[::ffff:10.0.0.1]"] {
            XCTAssertThrowsError(try Connection(options: SocketOptions(url: "wss://\(host)/")) { _ in })
        }
        XCTAssertEqual(guideOptions().retry?.attempts, 5)
        var codes: [Int] = []
        let socket = try Connection(options: SocketOptions(url: "wss://example.test/")) { event in
            if case .closed(let code, _) = event { codes.append(code) }
        }
        XCTAssertThrowsError(try socket.close(code: 1006))
        XCTAssertThrowsError(try socket.close(code: 3001, reason: String(repeating: "€", count: 42)))
        try socket.close(code: 3001, reason: String(repeating: "€", count: 41))
        try socket.close()
        XCTAssertEqual(codes, [3001])
    }
}

private func guideOptions() -> SocketOptions {
    // #region connect
    let options = SocketOptions(url: "wss://chat.example.test/room")
    // #endregion connect
    var configured = options
    // #region retry
    configured.retry = SocketRetry(initialMs: 250, limitMs: 4000, attempts: 5)
    // #endregion retry
    return configured
}
