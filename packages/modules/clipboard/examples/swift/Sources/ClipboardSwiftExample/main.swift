import Foundation
import NativeViewClipboardApple
import NativeViewHost

/// Demonstrates calling `ClipboardClient` from Swift against an in-process `AppleClipboardHost`
/// (zero FFI hop) using sync + `async throws` methods and rich payloads.
@main
struct ClipboardSwiftExample {
    static func main() async throws {
        // #region quickstart
        // Use a dedicated pasteboard name here so the example never overwrites the user's clipboard;
        // omit `pasteboardName` (or pass `nil`) to target the system general pasteboard.
        let pbName = "io.github.nativeview.example.clipboard.\(ProcessInfo.processInfo.processIdentifier)"
        let host = AppleClipboardHost(pasteboardName: pbName)
        let clipboard = ClipboardClient(inProcess: host)

        try clipboard.clear()
        try clipboard.writeText(text: "Hello from Swift ClipboardClient")
        let text = try clipboard.readText()
        precondition(text == "Hello from Swift ClipboardClient", "expected round-tripped text")

        try await clipboard.writeTextAsync(text: "Hello async from Swift")
        let asyncText = try await clipboard.readTextAsync()
        precondition(asyncText == "Hello async from Swift", "expected async text")

        let rich = RichClipboardPayload(
            plainText: "Native View",
            html: "<strong>Native View</strong>",
            rtf: nil
        )
        try clipboard.writeRich(payload: rich)
        let hasHtml = try clipboard.hasFormat(format: .html)
        precondition(hasHtml)
        let readRich = try clipboard.readRich()
        precondition(readRich == rich, "expected rich payload")

        try clipboard.clear()
        // #endregion quickstart
        print("Swift ClipboardClient example passed: \(asyncText ?? "")")
    }
}
