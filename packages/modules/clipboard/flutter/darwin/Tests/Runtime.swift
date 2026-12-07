import AppKit
import FlutterMacOS
import Foundation

private var failureCount = 0

private func expect(
    _ condition: @autoclosure () -> Bool,
    _ message: String,
    file: StaticString = #file,
    line: UInt = #line
) {
    if !condition() {
        fputs("FAIL [\(file):\(line)] \(message)\n", stderr)
        failureCount += 1
    }
}

private func spinUntil(timeout: TimeInterval = 2.0, predicate: () -> Bool) -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if predicate() { return true }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
    }
    return predicate()
}

private func invokeSync(_ plugin: NvClipboardFlutterPlugin, _ method: String, _ args: [String: Any]? = nil) -> Any? {
    var output: Any?
    var done = false
    plugin.handle(FlutterMethodCall(methodName: method, arguments: args)) { res in
        output = res
        done = true
    }
    _ = spinUntil(timeout: 2.0) { done }
    return output
}

private func samplePngData() -> Data {
    // Minimal 1x1 RGB PNG.
    var bytes: [UInt8] = NvClipboardPolicy.clipboardPngSignature.map { UInt8($0) }
    bytes.append(contentsOf: [
        0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
        0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xDE,
        0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54,
        0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00,
        0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0,
        0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
        0xAE, 0x42, 0x60, 0x82,
    ])
    return Data(bytes)
}

private func oversizedPngData() -> Data {
    var data = Data(count: NvClipboardPolicy.clipboardMaxImagePngBytes + 1)
    let sig: [UInt8] = NvClipboardPolicy.clipboardPngSignature.map { UInt8($0) }
    data.replaceSubrange(0..<sig.count, with: sig)
    return data
}

private func makeIsolatedPasteboard() -> NSPasteboard {
    NSPasteboard(name: NSPasteboard.Name("io.github.nativeview.clipboard.test.\(UUID().uuidString)"))
}

private func testPlainTextAndValidation() {
    expect(
        NvClipboardFlutterPlugin.channelName == "io.github.nativeview.clipboard/flutter",
        "channelName matches repo convention"
    )
    let pb = makeIsolatedPasteboard()
    defer { pb.releaseGlobally() }
    let plugin = NvClipboardFlutterPlugin(channel: nil, pasteboard: pb)

    _ = invokeSync(plugin, "clear")
    expect(invokeSync(plugin, "hasText") as? Bool == false, "empty pasteboard hasText == false")
    expect(invokeSync(plugin, "readText") == nil, "empty pasteboard readText == nil")

    let utf8Sample = "café-🚀-日本語-" + String(repeating: "NV", count: 12_000)
    expect(invokeSync(plugin, "writeText", ["text": utf8Sample]) == nil, "writeText UTF-8 > 24 KiB succeeds")
    expect(invokeSync(plugin, "hasText") as? Bool == true, "hasText == true after writeText")
    expect(invokeSync(plugin, "readText") as? String == utf8Sample, "readText round-trips exact UTF-8 payload")
    expect(invokeSync(plugin, "hasFormat", ["format": "plainText"]) as? Bool == true, "hasFormat(plainText) == true")
    expect(invokeSync(plugin, "hasFormat", ["format": "html"]) as? Bool == false, "hasFormat(html) == false")

    // Empty string accepted, reports hasText == false.
    expect(invokeSync(plugin, "writeText", ["text": ""]) == nil, "empty string writeText succeeds")
    expect(invokeSync(plugin, "hasText") as? Bool == false, "empty string hasText == false")
    expect(invokeSync(plugin, "readText") as? String == "", "empty string readText == \"\"")

    // Embedded NUL & malformed arg types rejected with NV_-4.
    let nulErr = invokeSync(plugin, "writeText", ["text": "bad\u{0}nul"]) as? FlutterError
    expect(nulErr?.code == "NV_-4", "NUL text rejected with NV_-4, got \(String(describing: nulErr?.code))")
    let badTypeErr = invokeSync(plugin, "writeText", ["text": 123]) as? FlutterError
    expect(badTypeErr?.code == "NV_-4", "non-string writeText rejected with NV_-4")

    _ = invokeSync(plugin, "clear")
    expect(invokeSync(plugin, "readText") == nil, "clear empties pasteboard")
}

private func testRichHtmlAndRtf() {
    let pb = makeIsolatedPasteboard()
    defer { pb.releaseGlobally() }
    let plugin = NvClipboardFlutterPlugin(channel: nil, pasteboard: pb)

    let rtf = #"{\rtf1\ansi Hello \b Bold\b0}"#
    let writeRes = invokeSync(
        plugin,
        "writeRich",
        [
            "plainText": "Hello Bold",
            "html": "<strong>Hello Bold</strong>",
            "rtf": rtf,
        ]
    )
    expect(writeRes == nil, "writeRich multi-format succeeds")
    expect(invokeSync(plugin, "hasFormat", ["format": "plainText"]) as? Bool == true, "hasFormat(plainText)")
    expect(invokeSync(plugin, "hasFormat", ["format": "html"]) as? Bool == true, "hasFormat(html)")
    expect(invokeSync(plugin, "hasFormat", ["format": "rtf"]) as? Bool == true, "hasFormat(rtf)")
    expect(invokeSync(plugin, "hasFormat", ["format": "imagePng"]) as? Bool == false, "hasFormat(imagePng) == false")

    let rich = invokeSync(plugin, "readRich") as? [String: Any]
    expect(rich?["plainText"] as? String == "Hello Bold", "readRich plainText matches")
    expect(rich?["html"] as? String == "<strong>Hello Bold</strong>", "readRich html matches")
    expect(rich?["rtf"] as? String == rtf, "readRich rtf matches")

    // Empty rich payload, embedded NUL, and malformed argument types rejected with NV_-4.
    let emptyErr = invokeSync(plugin, "writeRich", [:]) as? FlutterError
    expect(emptyErr?.code == "NV_-4", "empty writeRich rejected with NV_-4")
    let nulRichErr = invokeSync(plugin, "writeRich", ["html": "<b>bad\u{0}</b>"]) as? FlutterError
    expect(nulRichErr?.code == "NV_-4", "NUL in html rejected with NV_-4")
    let badPlainErr = invokeSync(plugin, "writeRich", ["plainText": 123]) as? FlutterError
    expect(badPlainErr?.code == "NV_-4", "non-string plainText rejected with NV_-4")
    let badHtmlErr = invokeSync(plugin, "writeRich", ["html": true]) as? FlutterError
    expect(badHtmlErr?.code == "NV_-4", "non-string html rejected with NV_-4")
    let badRtfErr = invokeSync(plugin, "writeRich", ["rtf": [1, 2]]) as? FlutterError
    expect(badRtfErr?.code == "NV_-4", "non-string rtf rejected with NV_-4")

    _ = invokeSync(plugin, "clear")
    expect(invokeSync(plugin, "readRich") == nil, "clear resets rich clipboard")
}

private func testImagePngAndTiffFallback() {
    let pb = makeIsolatedPasteboard()
    defer { pb.releaseGlobally() }
    let plugin = NvClipboardFlutterPlugin(channel: nil, pasteboard: pb)

    let png = samplePngData()
    expect(
        invokeSync(plugin, "writeImagePng", ["png": FlutterStandardTypedData(bytes: png)]) == nil,
        "writeImagePng valid PNG succeeds"
    )
    expect(invokeSync(plugin, "hasFormat", ["format": "imagePng"]) as? Bool == true, "hasFormat(imagePng) == true")
    expect(invokeSync(plugin, "hasFormat", ["format": "fileList"]) as? Bool == false, "hasFormat(fileList) == false")

    let readBack = invokeSync(plugin, "readImagePng") as? FlutterStandardTypedData
    expect(readBack?.data == png, "readImagePng returns exact PNG bytes")

    // TIFF -> PNG fallback on macOS.
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: 2,
        pixelsHigh: 2,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    )!
    let tiff = rep.tiffRepresentation!
    pb.clearContents()
    pb.setData(tiff, forType: .tiff)
    expect(invokeSync(plugin, "hasFormat", ["format": "imagePng"]) as? Bool == true, "TIFF clip advertises imagePng")
    let converted = invokeSync(plugin, "readImagePng") as? FlutterStandardTypedData
    expect(
        converted != nil && NvClipboardFlutterPlugin.isValidPngData(converted!.data),
        "TIFF fallback yields valid PNG bytes"
    )

    // Invalid signature & malformed argument types rejected with NV_-4.
    let badSig = invokeSync(
        plugin,
        "writeImagePng",
        ["png": FlutterStandardTypedData(bytes: Data("GIF89a1234".utf8))]
    ) as? FlutterError
    expect(badSig?.code == "NV_-4", "non-PNG signature rejected with NV_-4")
    let badPngArg = invokeSync(plugin, "writeImagePng", ["png": "not-bytes"]) as? FlutterError
    expect(badPngArg?.code == "NV_-4", "non-bytes writeImagePng rejected with NV_-4")

    // Oversized PNG (> 64 MiB) rejected on write (NV_-4) and read (NV_-11).
    expect(NvClipboardPolicy.clipboardMaxImagePngBytes == 64 * 1024 * 1024, "policy PNG cap is 64 MiB")
    let bigPng = oversizedPngData()
    let bigWriteErr = invokeSync(
        plugin,
        "writeImagePng",
        ["png": FlutterStandardTypedData(bytes: bigPng)]
    ) as? FlutterError
    expect(bigWriteErr?.code == "NV_-4", "oversized writeImagePng rejected with NV_-4")

    pb.clearContents()
    pb.setData(bigPng, forType: .png)
    let bigReadErr = invokeSync(plugin, "readImagePng") as? FlutterError
    expect(bigReadErr?.code == "NV_-11", "oversized readImagePng rejected with NV_-11")

    // Corrupt PNG and corrupt / oversized TIFF on pasteboard return NV_-11 (never silent nil).
    pb.clearContents()
    pb.setData(Data("NOT_A_PNG_STREAM".utf8), forType: .png)
    let corruptPngErr = invokeSync(plugin, "readImagePng") as? FlutterError
    expect(corruptPngErr?.code == "NV_-11", "corrupt PNG read returns NV_-11")

    pb.clearContents()
    pb.setData(Data("NOT_A_TIFF_STREAM".utf8), forType: .tiff)
    let corruptTiffErr = invokeSync(plugin, "readImagePng") as? FlutterError
    expect(corruptTiffErr?.code == "NV_-11", "corrupt TIFF read returns NV_-11")

    pb.clearContents()
    pb.setData(Data(count: NvClipboardPolicy.clipboardMaxImagePngBytes + 1), forType: .tiff)
    let bigTiffErr = invokeSync(plugin, "readImagePng") as? FlutterError
    expect(bigTiffErr?.code == "NV_-11", "oversized TIFF read returns NV_-11 before decode")
}

private func testFileListsAndErrors() {
    let pb = makeIsolatedPasteboard()
    defer { pb.releaseGlobally() }
    let plugin = NvClipboardFlutterPlugin(channel: nil, pasteboard: pb)

    let inputs = ["/tmp/nv_clip_a.txt", "file:///tmp/caf%C3%A9%20doc.pdf", "file://localhost/tmp/local_ok.txt"]
    expect(invokeSync(plugin, "writeFiles", ["paths": inputs]) == nil, "writeFiles succeeds including file://localhost")
    expect(invokeSync(plugin, "hasFormat", ["format": "fileList"]) as? Bool == true, "hasFormat(fileList) == true")
    expect(invokeSync(plugin, "hasFormat", ["format": "imagePng"]) as? Bool == false, "hasFormat(imagePng) == false")

    let got = invokeSync(plugin, "readFiles") as? [String]
    expect(
        got == ["/tmp/nv_clip_a.txt", "/tmp/caf\u{e9} doc.pdf", "/tmp/local_ok.txt"],
        "readFiles decodes paths accurately, got \(String(describing: got))"
    )

    // Write validation rejections (NV_-4).
    let emptyErr = invokeSync(plugin, "writeFiles", ["paths": [String]()]) as? FlutterError
    expect(emptyErr?.code == "NV_-4", "empty file list rejected with NV_-4")

    let nulErr = invokeSync(plugin, "writeFiles", ["paths": ["/tmp/bad\u{0}file"]]) as? FlutterError
    expect(nulErr?.code == "NV_-4", "NUL file path rejected with NV_-4")

    let pctNulErr = invokeSync(plugin, "writeFiles", ["paths": ["file:///tmp/bad%00file"]]) as? FlutterError
    expect(pctNulErr?.code == "NV_-4", "%00 file:// URI rejected with NV_-4")

    let remoteErr = invokeSync(plugin, "writeFiles", ["paths": ["file://evil.host/etc/passwd"]]) as? FlutterError
    expect(remoteErr?.code == "NV_-4", "remote file:// host rejected with NV_-4")

    let badFilesType = invokeSync(plugin, "writeFiles", ["paths": [1, 2]]) as? FlutterError
    expect(badFilesType?.code == "NV_-4", "non-string writeFiles entries rejected with NV_-4")

    let badFilesArg = invokeSync(plugin, "writeFiles", ["paths": "not-a-list"]) as? FlutterError
    expect(badFilesArg?.code == "NV_-4", "non-list writeFiles rejected with NV_-4")

    let overCap = (0...NvClipboardPolicy.clipboardMaxFileListCount).map { "/tmp/f\($0)" }
    let overCapErr = invokeSync(plugin, "writeFiles", ["paths": overCap]) as? FlutterError
    expect(overCapErr?.code == "NV_-4", "file list > policy cap rejected with NV_-4")

    // Read-side codec errors (NV_-11): remote file:// host, %00 URI, and > 4096 files on pasteboard.
    pb.clearContents()
    _ = pb.writeObjects([URL(string: "file://evil.host/etc/passwd")! as NSURL])
    let readRemoteErr = invokeSync(plugin, "readFiles") as? FlutterError
    expect(readRemoteErr?.code == "NV_-11", "readFiles rejects remote file:// host with NV_-11")

    pb.clearContents()
    _ = pb.writeObjects([URL(string: "file:///tmp/bad%00file")! as NSURL])
    let readPctNulErr = invokeSync(plugin, "readFiles") as? FlutterError
    expect(readPctNulErr?.code == "NV_-11", "readFiles rejects %00 file:// URI with NV_-11")

    pb.clearContents()
    let tooManyUrls = (0...NvClipboardPolicy.clipboardMaxFileListCount).map {
        URL(fileURLWithPath: "/tmp/nv_read_\($0)") as NSURL
    }
    _ = pb.writeObjects(tooManyUrls)
    let readOverCapErr = invokeSync(plugin, "readFiles") as? FlutterError
    expect(readOverCapErr?.code == "NV_-11", "readFiles > 4096 entries rejected with NV_-11")

    // Malformed & unknown format / unknown method.
    let badFmt = invokeSync(plugin, "hasFormat", ["format": "bogus"]) as? FlutterError
    expect(badFmt?.code == "NV_-4", "unknown format rejected with NV_-4")
    let badFmtType = invokeSync(plugin, "hasFormat", ["format": 42]) as? FlutterError
    expect(badFmtType?.code == "NV_-4", "non-string format rejected with NV_-4")

    let unimpl = invokeSync(plugin, "nonExistentMethod") as AnyObject?
    expect(unimpl === FlutterMethodNotImplemented, "unknown method returns FlutterMethodNotImplemented")

    // Off-main-thread plugin.handle(...) hops onto the main thread safely.
    expect(invokeSync(plugin, "writeText", ["text": "from-bg-read"]) == nil, "seed text for off-main-thread read")
    var bgReadResult: Any?
    var bgCallbackOnMain = false
    var bgCallFinished = false
    DispatchQueue.global(qos: .userInitiated).async {
        plugin.handle(FlutterMethodCall(methodName: "readText", arguments: nil)) { res in
            bgReadResult = res
            bgCallbackOnMain = Thread.isMainThread
            bgCallFinished = true
        }
    }
    expect(spinUntil(timeout: 2.0) { bgCallFinished }, "off-main-thread plugin.handle completed")
    expect(bgCallbackOnMain, "off-main-thread plugin.handle delivered result on main thread")
    expect(bgReadResult as? String == "from-bg-read", "off-main-thread readText returned expected value")

    // Detach returns NV_-10, and background-thread deinit releases instance before signaling.
    plugin.detach()
    let detachedErr = invokeSync(plugin, "readText") as? FlutterError
    expect(detachedErr?.code == "NV_-10", "detached plugin returns NV_-10")

    weak var weakBgPlugin: NvClipboardFlutterPlugin?
    let bgDone = DispatchSemaphore(value: 0)
    do {
        var moved: NvClipboardFlutterPlugin? = NvClipboardFlutterPlugin(channel: nil, pasteboard: pb)
        weakBgPlugin = moved
        DispatchQueue.global(qos: .userInitiated).async {
            moved = nil
            bgDone.signal()
        }
    }
    expect(bgDone.wait(timeout: .now() + 2.0) == .success, "background deinit completed cleanly")
    expect(spinUntil(timeout: 2.0) { weakBgPlugin == nil }, "background plugin actually deallocated")
}

@main
struct ClipboardDarwinRuntimeTests {
    static func main() {
        _ = NSApplication.shared
        testPlainTextAndValidation()
        testRichHtmlAndRtf()
        testImagePngAndTiffFallback()
        testFileListsAndErrors()
        if failureCount > 0 {
            fputs("ClipboardDarwinRuntimeTests: \(failureCount) failure(s)\n", stderr)
            exit(1)
        }
        print("ClipboardDarwinRuntimeTests: ALL PASSED")
    }
}
