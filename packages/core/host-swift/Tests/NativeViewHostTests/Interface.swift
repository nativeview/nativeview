import CNvAbi
import NativeViewHostAbi
import XCTest

private func appA(_ id: UInt32) -> UnsafeRawPointer? { UnsafeRawPointer(bitPattern: UInt(id) + 0x1000) }
private func appB(_ id: UInt32) -> UnsafeRawPointer? { nil }

final class InterfaceResolverTests: XCTestCase {
    func testPrecedenceIsExplicitThenTableThenProcessImage() throws {
        let table = NvStaticInterfaceTable()
        table.register(symbol: "nv_static_app", getInterface: appA)
        let fromTable = try XCTUnwrap(NvInterfaceResolver.resolve(symbol: "nv_static_app", staticTable: table))
        XCTAssertEqual(fromTable.source, .staticTable)
        XCTAssertNotNil(fromTable.getInterface(3), "the entry point is handed on as it is")

        let explicit = try XCTUnwrap(
            NvInterfaceResolver.resolve(symbol: "nv_static_app", getInterface: appB, staticTable: table))
        XCTAssertEqual(explicit.source, .explicit)
        XCTAssertNil(explicit.getInterface(3))

        // `strlen` stands in for a symbol linked into the process; only the lookup is under test.
        XCTAssertEqual(NvInterfaceResolver.resolve(symbol: "strlen", staticTable: table)?.source, .processSymbol)
        table.register(symbol: "strlen", getInterface: appA)
        XCTAssertEqual(NvInterfaceResolver.resolve(symbol: "strlen", staticTable: table)?.source, .staticTable)
        XCTAssertNil(NvInterfaceResolver.resolve(symbol: "nv_symbol_that_does_not_exist", staticTable: table))
        XCTAssertNil(NvInterfaceResolver.resolve(symbol: "", staticTable: table))
        XCTAssertEqual(NvInterfaceResolver.resolve(symbol: " strcmp\n", staticTable: table)?.source, .processSymbol)
    }

    func testTableNamesIgnoreSurroundingWhitespaceEverywhere() {
        let table = NvStaticInterfaceTable()
        table.register(symbol: "  ", getInterface: appA)
        XCTAssertEqual(table.registeredSymbols, [])
        table.register(symbol: " nv_b\n", getInterface: appB)
        table.register(symbol: "nv_a", getInterface: appA)
        XCTAssertEqual(table.registeredSymbols, ["nv_a", "nv_b"])
        XCTAssertNotNil(table.resolve(symbol: "nv_b"))
        XCTAssertNotNil(table.resolve(symbol: " nv_b\n"), "the name it was registered under")
        XCTAssertTrue(table.unregister(symbol: " nv_b"))
        XCTAssertFalse(table.unregister(symbol: "nv_b"))
        table.clear()
        XCTAssertEqual(table.registeredSymbols, [])
    }
}
