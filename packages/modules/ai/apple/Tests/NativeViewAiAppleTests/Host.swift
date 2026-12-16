import CNvAbi
import NativeViewAiApple
import NativeViewHost
import XCTest

final class AppleAiHostTests: XCTestCase {
    func testAvailabilityAndCapabilitiesReturnCleanValues() throws {
        let host = AppleAiHost()
        let surface = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let avail = try host.availability(surface: surface)
        let caps = try host.capabilities(surface: surface)
        XCTAssertEqual(caps.backendName, "apple-foundation-models")
        XCTAssertTrue(caps.onDevice)
        XCTAssertEqual(caps.supportsTextGeneration, avail == .available)
        XCTAssertEqual(caps.supportsSmartReply, avail == .available)
    }

    func testEmptySmartReplyReturnsEmptyWithoutError() {
        let host = AppleAiHost()
        let surface = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let exp = expectation(description: "empty smart replies")
        host.suggestReplies(
            surface: surface,
            requestId: 1,
            request: SmartReplyRequest(entries: [], maxSuggestions: 3, toneHint: nil, locality: .localOnly)
        ) { result in
            if case .success(let list) = result {
                XCTAssertTrue(list.isEmpty)
            } else {
                XCTFail("Expected empty success for empty conversation")
            }
            exp.fulfill()
        }
        wait(for: [exp], timeout: 2.0)
    }
}
