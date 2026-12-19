import Foundation
import NativeViewHost
import NativeViewMdxDirect

private final class LocalMdxTransport: NvServiceTransport, @unchecked Sendable {
    private let state = NvLockedState<(UInt64, [UInt64: String])>((1, [:]))

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == MdxDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case MdxDirectConstants.methodCompileDocument:
            var r = WireReader(request)
            let route = try r.readStr()
            let sourcePath = try r.readStr()
            _ = try r.readStr()
            try r.requireEnd()
            let doc = CompiledDocument(
                route: route,
                sourcePath: sourcePath,
                title: "Intro",
                description: "Build native docs.",
                frontmatter: [KeyValue(key: "title", value: "Intro")],
                toc: [TocHeading(level: 1, id: "welcome", text: "Welcome", line: 5)],
                blocks: [.heading(level: 1, id: "welcome", content: [.text("Welcome")], text: "Welcome", line: 5)],
                plainText: "Welcome Build native docs."
            )
            try doc.encodeWire(into: &w)
            return w.bytes
        case MdxDirectConstants.methodHighlightCode:
            var r = WireReader(request)
            _ = try r.readStr()
            let code = try r.readStr()
            try r.requireEnd()
            w.putU32(1)
            try HighlightLine(lineNo: 1, highlighted: false, tokens: [HighlightSpan(kind: .keyword, text: code)]).encodeWire(into: &w)
            return w.bytes
        case MdxDirectConstants.methodSearchBuild:
            var r = WireReader(request)
            let n = try r.readU32()
            var firstRoute = "/intro"
            for i in 0..<n {
                let d = try SearchDocInput.decodeWire(from: &r)
                if i == 0 { firstRoute = d.route }
            }
            try r.requireEnd()
            let id = state.withLock { s -> UInt64 in
                let next = s.0
                s.0 += 1
                s.1[next] = firstRoute
                return next
            }
            w.putU64(id)
            return w.bytes
        case MdxDirectConstants.methodSearchQuery:
            var r = WireReader(request)
            let id = try r.readU64()
            _ = try r.readStr()
            _ = try r.readU32()
            try r.requireEnd()
            guard let route = state.withLock({ $0.1[id] }) else {
                throw DirectError.status(ModStatus.nullHandle.rawValue)
            }
            w.putU32(1)
            try SearchHit(route: route, title: "Intro", section: "Intro", anchor: "", excerpt: "Build native docs.", score: 4.0).encodeWire(into: &w)
            return w.bytes
        case MdxDirectConstants.methodSearchDestroy:
            var r = WireReader(request)
            let id = try r.readU64()
            try r.requireEnd()
            let removed = state.withLock { $0.1.removeValue(forKey: id) != nil }
            if !removed { throw DirectError.status(ModStatus.nullHandle.rawValue) }
            return []
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

@main
struct MdxSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalMdxTransport())

        // #region quickstart
        let mdx = MdxClient()

        let src = "---\ntitle: Intro\n---\n\n# Welcome\n\nBuild **native** docs."
        let doc = try mdx.compileDocument(route: "/intro", sourcePath: "intro.mdx", source: src)
        precondition(doc.title == "Intro")
        if case .heading(let level, _, _, _, _) = doc.blocks.first {
            precondition(level == 1)
        }

        let lines = try mdx.highlightCode(language: "rust", code: "fn main() {}")
        precondition(lines.count == 1)

        let index = try mdx.searchBuild([
            SearchDocInput(route: "/intro", sourcePath: "intro.mdx", source: src),
        ])
        let hits = try mdx.searchQuery(handle: index, text: "native", limit: 5)
        precondition(hits.first?.route == "/intro")
        // #endregion quickstart

        print("Swift MdxClient example passed: \(doc.title)")
    }
}
