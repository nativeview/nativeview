import Foundation
import NativeViewClipboardApple
import NativeViewHost

/// Demonstrates calling `ClipboardClient` from Swift against an in-process `AppleClipboardHost`
/// (zero FFI hop) using sync + `async throws` methods and rich payloads.
@main
struct ClipboardSwiftExample {
    static func main() async throws {
        // Use a dedicated pasteboard name here so the example never overwrites the user's clipboard;
        // omit `pasteboardName` (or pass `nil`) to target the system general pasteboard.
        let pbName = "io.github.nativeview.example.clipboard.\(ProcessInfo.processInfo.processIdentifier)"
        let host = AppleClipboardHost(pasteboardName: pbName)

        // #region quickstart
        let clipboard = ClipboardClient(inProcess: host)

        try clipboard.writeText(text: "Hello from Swift")
        let text = try clipboard.readText()

        try await clipboard.writeTextAsync(text: "Hello async")
        let asyncText = try await clipboard.readTextAsync()

        let rich = RichClipboardPayload(
            plainText: "Native View",
            html: "<strong>Native View</strong>",
            rtf: nil
        )
        try clipboard.writeRich(payload: rich)
        let hasHtml = try clipboard.hasFormat(format: .html)
        let readRich = try clipboard.readRich()
        // #endregion quickstart

        precondition(text == "Hello from Swift", "expected round-tripped text")
        precondition(asyncText == "Hello async", "expected async text")
        precondition(hasHtml)
        precondition(readRich == rich, "expected rich payload")
        try clipboard.clear()
        print("Swift ClipboardClient example passed: \(asyncText ?? "")")
    }
}
