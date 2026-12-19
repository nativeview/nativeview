import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewMdxDirect
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot(from file: String = #filePath) -> URL? {
    var cur = URL(fileURLWithPath: file).deletingLastPathComponent()
    while cur.path != "/" {
        if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
            return cur
        }
        cur.deleteLastPathComponent()
    }
    return nil
}

private let sampleMdx = """
---
title: Guide
order: 2
---

# Hello **World**

See [NativeView](https://nativeview.org) and `code`.

:::callout{kind="tip" title="Note"}
Nested **tip**.
:::

<Badge label="Beta" count={3} active={true} />

```rust
fn main() {}
```
"""

private func runScopedStream(_ client: MdxClient) throws {
    let stream = try client.streamCreate(StreamOptions(closeUnclosedInlines: true, highlightStreamingCode: true))
    XCTAssertEqual(try client.liveStreamCount(), 1)
    let upd = try client.streamPushChunk(handle: stream, chunk: "# Title\n\nHello **wor")
    XCTAssertFalse(upd.finished)
    let fin = try client.streamFinish(stream)
    XCTAssertTrue(fin.finished)
}

final class MdxClientTests: XCTestCase {
    func testMdxClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_MDX_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_mdx.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build mdx` to run live libnv_runtime MdxClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed")
            return
        }
        let mod = try MdxModule.load(path: modulePath)

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("nv_runtime_get_interface missing")
            return
        }
        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create failed")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            mod.unregister()
        }
        let client = MdxClient(transport: router)

        // 1. Recursive indirect enum AST
        let doc = try client.compileDocument(route: "/guide", sourcePath: "guide.mdx", source: sampleMdx)
        XCTAssertEqual(doc.route, "/guide")
        XCTAssertEqual(doc.title, "Guide")
        XCTAssertEqual(doc.toc.count, 1)

        if case let .heading(level, _, content, _, _) = doc.blocks.first {
            XCTAssertEqual(level, 1)
            XCTAssertTrue(content.contains { if case .strong = $0 { return true }; return false })
        } else {
            XCTFail("expected leading Heading block")
        }

        XCTAssertTrue(doc.blocks.contains {
            if case let .directive(.callout(kind, _, _, _)) = $0 { return kind == .tip }
            return false
        })
        XCTAssertTrue(doc.blocks.contains {
            if case let .component(node) = $0, node.name == "Badge" {
                return node.props.contains { $0.name == "count" && $0.value == .integer(3) }
            }
            return false
        })

        // 2. Frontmatter, URL safety, slugify, highlight
        let fm = try client.parseFrontmatter(sampleMdx)
        XCTAssertTrue(fm.contains(KeyValue(key: "title", value: "Guide")))
        XCTAssertTrue(try client.isSafeUrl("https://nativeview.org"))
        XCTAssertFalse(try client.isSafeUrl("javascript:alert(1)"))
        XCTAssertEqual(try client.slugify("Hello, World!"), "hello-world")

        let lines = try client.highlightCode(language: "rust", code: "fn main() {}")
        XCTAssertEqual(lines.count, 1)
        XCTAssertTrue(lines[0].tokens.contains { $0.kind == .keyword && $0.text == "fn" })

        // 3. RAII stream handle
        try runScopedStream(client)
        XCTAssertEqual(try client.liveStreamCount(), 0)

        // 4. Search index round-trip
        let idx = try client.searchBuild([
            SearchDocInput(route: "/routing", sourcePath: "routing.mdx", source: "# Routing\n\nNested stack navigation."),
        ])
        let encoded = try client.searchEncode(idx)
        let decoded = try client.searchDecode(encoded)
        let hits = try client.searchQuery(handle: decoded, text: "navigation", limit: 5)
        XCTAssertEqual(hits.count, 1)
        XCTAssertEqual(hits[0].route, "/routing")
        try client.searchDestroy(idx)
        try client.searchDestroy(decoded)
        XCTAssertEqual(try client.liveSearchCount(), 0)

        // 5. Malformed search payload rejected
        XCTAssertThrowsError(try client.searchDecode([1, 2, 3]))
    }
}
