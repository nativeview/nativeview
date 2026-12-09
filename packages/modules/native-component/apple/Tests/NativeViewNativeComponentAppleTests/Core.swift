import Foundation
import NativeViewHost
import NativeViewNativeComponentApple
import XCTest

#if !os(watchOS)
@MainActor
private final class DummyFactory: NvNativeComponentFactory {
    var created = 0
    func createView(props: Data, emit: @escaping NvNativeComponentEmit) -> NvNativeComponentPlatformView {
        created += 1
        return NvNativeComponentPlatformView(frame: .zero)
    }
    func updateView(_ view: NvNativeComponentPlatformView, props: Data) {}
}
#endif

final class NativeComponentAppleTests: XCTestCase {
    func testGeneratedSchemaAndPolicyConstantsMatchSpec() {
        XCTAssertEqual(NvNativeComponentTables.all.count, 1)
        XCTAssertEqual(NvNativeComponentTables.all[0].name, "nv.native_component")
        XCTAssertEqual(NvNativeComponentTables.NativeComponent.key, Key64.of("nv.native_component"))
        XCTAssertEqual(NvNativeComponentPolicy.nativeComponentMaxNameBytes, 256)
        XCTAssertEqual(NvNativeComponentPolicy.nativeComponentMaxPropsBytes, 1 << 20)
        XCTAssertEqual(NvNativeComponentPlaceholderStyle.fillRgba, 0x26EF_46D9)
        XCTAssertEqual(NvNativeComponentPlaceholderStyle.strokeRgba, 0xFFAF_1CA2)
        XCTAssertEqual(
            NvNativeComponentPlaceholderStyle.label(for: "RatingCard"),
            "Unregistered native component: RatingCard"
        )
    }

    func testPropsWordsCodecRoundtripsAndRejectsMalformedBlobs() throws {
        for raw in [Data(), Data([0x01]), Data([1, 2, 3, 4]), Data(repeating: 0xAB, count: 13)] {
            let encoded = try XCTUnwrap(NvNativeComponentPropsCodec.encodeWords(raw))
            XCTAssertEqual(encoded.count & 3, 0)
            let decoded = try XCTUnwrap(NvNativeComponentPropsCodec.decodeWords(encoded))
            XCTAssertEqual(decoded, raw)
            // Trailing extra word must fail.
            var extra = encoded
            extra.append(contentsOf: [0, 0, 0, 0])
            XCTAssertNil(NvNativeComponentPropsCodec.decodeWords(extra))
        }
        // Empty, short, misaligned, length-past-end, non-zero padding, and oversized blobs fail.
        XCTAssertNil(NvNativeComponentPropsCodec.decodeWords([]))
        XCTAssertNil(NvNativeComponentPropsCodec.decodeWords([1, 0, 0]))
        XCTAssertNil(NvNativeComponentPropsCodec.decodeWords([5, 0, 0, 0, 0, 0, 0, 0]))
        XCTAssertNil(NvNativeComponentPropsCodec.decodeWords([1, 0, 0, 0, 0x2A, 0xFF, 0, 0]))
        let tooBig = Data(count: NvNativeComponentPropsCodec.maxPropsBytes + 1)
        XCTAssertNil(NvNativeComponentPropsCodec.encodeWords(tooBig))
    }

    #if !os(watchOS)
    @MainActor
    func testRegistryRegisterLookupReplaceAndBounds() {
        let reg = NvNativeComponentRegistry()
        let f1 = DummyFactory()
        let f2 = DummyFactory()
        reg.register(f1, forName: "MapView")
        XCTAssertTrue(reg.factory(forName: "MapView") === f1)
        reg.register(f2, forName: "MapView")
        XCTAssertTrue(reg.factory(forName: "MapView") === f2)

        // Empty and oversized names are ignored.
        reg.register(f1, forName: "")
        XCTAssertNil(reg.factory(forName: ""))
        let oversized = String(repeating: "x", count: NvNativeComponentPlaceholderStyle.maxNameBytes + 1)
        reg.register(f1, forName: oversized)
        XCTAssertNil(reg.factory(forName: oversized))

        // Warned-once deduplicates per name, including empty and oversized invalid names (bounded).
        XCTAssertTrue(reg.markWarnedOnce(name: "Missing"))
        XCTAssertFalse(reg.markWarnedOnce(name: "Missing"))
        XCTAssertTrue(reg.markWarnedOnce(name: ""))
        XCTAssertFalse(reg.markWarnedOnce(name: ""))
        let oversizedA = String(repeating: "a", count: NvNativeComponentPlaceholderStyle.maxNameBytes) + "-tailA"
        let oversizedB = String(repeating: "a", count: NvNativeComponentPlaceholderStyle.maxNameBytes) + "-tailB"
        XCTAssertEqual(NvNativeComponentPlaceholderStyle.warningKey(for: oversizedA), NvNativeComponentPlaceholderStyle.warningKey(for: oversizedB))
        XCTAssertTrue(reg.markWarnedOnce(name: oversizedA))
        XCTAssertFalse(reg.markWarnedOnce(name: oversizedB))
        XCTAssertLessThanOrEqual(
            NvNativeComponentPlaceholderStyle.boundedName(for: oversizedA).utf8.count,
            NvNativeComponentPlaceholderStyle.maxNameBytes + "…".utf8.count
        )

        reg.unregister(name: "MapView")
        XCTAssertNil(reg.factory(forName: "MapView"))
    }
    #endif
}
