#if canImport(CoreGraphics)
import CoreGraphics
#endif
import Foundation
import NativeViewHost
import XCTest
#if canImport(SwiftUI)
import SwiftUI
#endif

final class ModuleHandleTests: XCTestCase {
    func testLinkedHandleMissingSymbolsAndKnownSymbol() {
        let handle = NvDirectModuleHandle.linked()
        XCTAssertNotNil(handle.symbol("strlen"))
        XCTAssertNil(handle.symbol("nv_mod_definitely_nonexistent_symbol_q9"))

        XCTAssertThrowsError(try handle.reregister(symbol: "nv_mod_definitely_nonexistent_reregister_q9")) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.unsupported.rawValue))
        }

        // Unregister on a missing symbol must be a safe no-op.
        handle.unregister(symbol: "nv_mod_definitely_nonexistent_unregister_q9")
    }

    func testLoadInvalidPathThrowsIoError() {
        XCTAssertThrowsError(
            try NvDirectModuleHandle.load(path: "/nonexistent/nativeview/libnv_missing_q9.dylib")
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.ioError.rawValue))
        }
        XCTAssertThrowsError(
            try NvDirectModuleHandle.load(path: "/tmp/bad\0lib.dylib")
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
    }

    func testTableReaderBitsSignedAndBoolSharing() throws {
        let fBits = try FieldSpec(word: 0, shift: 0, bits: 8, kind: .u32)
        let fSigned = try FieldSpec(word: 0, shift: 8, bits: 8, kind: .i32)
        let fBool = try FieldSpec(word: 0, shift: 16, bits: 1, kind: .bool)
        let fWide = try FieldSpec(word: 0, shift: 17, bits: 1, kind: .i32, opt: .wideBit, valWord: 1)
        let fOutOfBounds = try FieldSpec(word: 2, shift: 0, bits: 32, kind: .u32)

        // Row 0: bits=42, signed=-5 (0xFB), bool=true, wide present (-123456)
        // Row 1: bits=0, signed=7, bool=false, wide absent
        let rawSignedNeg5 = UInt32(bitPattern: Int32(-5)) & 0xFF
        let row0w0: UInt32 = 42 | (rawSignedNeg5 << 8) | (1 << 16) | (1 << 17)
        let row0w1: UInt32 = UInt32(bitPattern: Int32(-123_456))
        let row1w0: UInt32 = 0 | (7 << 8)
        let row1w1: UInt32 = 999
        let words: [UInt32] = [row0w0, row0w1, row1w0, row1w1]

        words.withUnsafeBufferPointer { buf in
            let reader = TableReader(key: Key64(1), slot: 0, words: 2, rowCount: 2, rows: buf)!
            XCTAssertEqual(reader.bits(0, fBits), 42)
            XCTAssertEqual(reader.i32(0, fSigned), -5)
            XCTAssertEqual(reader.bool(0, fBool), true)
            XCTAssertEqual(reader.i32(0, fWide), -123_456)
            XCTAssertEqual(reader.bits(0, fWide), row0w1)

            XCTAssertEqual(reader.bits(1, fBits), 0)
            XCTAssertEqual(reader.i32(1, fSigned), 7)
            XCTAssertEqual(reader.bool(1, fBool), false)
            XCTAssertNil(reader.i32(1, fWide))
            XCTAssertNil(reader.bits(1, fWide))

            XCTAssertNil(reader.bits(0, fOutOfBounds))
            XCTAssertNil(reader.i32(0, fOutOfBounds))
            XCTAssertNil(reader.bool(0, fOutOfBounds))
            XCTAssertNil(reader.bits(2, fBits))
        }
    }

    func testRgbaBigEndianUnpack() {
        let c = Rgba(bigEndianRgba: 0x22C5_5EFF)
        XCTAssertEqual(c.r, 0x22)
        XCTAssertEqual(c.g, 0xC5)
        XCTAssertEqual(c.b, 0x5E)
        XCTAssertEqual(c.a, 0xFF)
        XCTAssertEqual(c.packed, Rgba.pack(0x22, 0xC5, 0x5E, 0xFF))
    }

    func testDirectErrorFormatStatusMessage() {
        XCTAssertEqual(
            DirectError.formatStatusMessage(DirectError.status(ModStatus.invalidArg.rawValue)),
            "Invalid Argument (status -4)"
        )
        XCTAssertEqual(
            DirectError.formatStatusMessage(DirectError.status(ModStatus.notFound.rawValue)),
            "Not Found (status -5)"
        )
        XCTAssertEqual(
            DirectError.formatStatusMessage(DirectError.status(ModStatus.ioError.rawValue)),
            "I/O Error (status -7)"
        )
        XCTAssertEqual(
            DirectError.formatStatusMessage(DirectError.status(ModStatus.internalError.rawValue)),
            "Internal Error (status -8)"
        )
        XCTAssertEqual(
            DirectError.formatStatusMessage(DirectError.status(ModStatus.schemaMismatch.rawValue)),
            "Schema Mismatch (status -9)"
        )
        XCTAssertEqual(
            DirectError.formatStatusMessage(DirectError.status(ModStatus.nullHandle.rawValue)),
            "Null Handle (status -10)"
        )
        XCTAssertEqual(
            DirectError.formatStatusMessage(DirectError.status(-999)),
            "Direct Error (status -999)"
        )
        let custom = NSError(domain: "NvTest", code: 1, userInfo: [NSLocalizedDescriptionKey: "boom"])
        XCTAssertEqual(DirectError.formatStatusMessage(custom), "boom")
    }

    #if canImport(CoreGraphics)
    func testOverlayNodeMetaOpacityClamping() {
        let frame = CGRect(x: 1, y: 2, width: 30, height: 40)
        XCTAssertEqual(NvOverlayNodeMeta(id: NodeId(raw: 1), frame: frame, visibleClip: nil, opacity: 0.4).opacity, 0.4)
        XCTAssertEqual(NvOverlayNodeMeta(id: NodeId(raw: 1), frame: frame, visibleClip: nil, opacity: -2).opacity, 0.0)
        XCTAssertEqual(NvOverlayNodeMeta(id: NodeId(raw: 1), frame: frame, visibleClip: nil, opacity: 3.5).opacity, 1.0)
        XCTAssertEqual(NvOverlayNodeMeta(id: NodeId(raw: 1), frame: frame, visibleClip: nil, opacity: .nan).opacity, 1.0)
        XCTAssertEqual(NvOverlayNodeMeta(id: NodeId(raw: 1), frame: frame, visibleClip: nil, opacity: .infinity).opacity, 1.0)
    }
    #endif

    #if canImport(SwiftUI)
    func testProposedViewSizeClampedNativeControlSize() {
        let natural = CGSize(width: 94.2, height: 27.1)
        XCTAssertEqual(
            ProposedViewSize.unspecified.clampedNativeControlSize(fitting: natural, defaultWidth: 80, defaultHeight: 24),
            CGSize(width: 95, height: 28)
        )
        XCTAssertEqual(
            ProposedViewSize(width: 60, height: 40).clampedNativeControlSize(fitting: natural, defaultWidth: 80, defaultHeight: 24),
            CGSize(width: 60, height: 28)
        )
        XCTAssertEqual(
            ProposedViewSize.zero.clampedNativeControlSize(fitting: .zero, defaultWidth: 80, defaultHeight: 24),
            CGSize(width: 0, height: 0)
        )
        XCTAssertEqual(
            ProposedViewSize.unspecified.clampedNativeControlSize(fitting: CGSize(width: CGFloat.nan, height: -5), defaultWidth: 80, defaultHeight: 24),
            CGSize(width: 80, height: 24)
        )
    }
    #endif
}
