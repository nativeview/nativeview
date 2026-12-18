import Foundation
import NativeViewClipboardApple
import NativeViewHost

/// Demonstrates calling `ClipboardClient` from Swift against an in-process `AppleClipboardHost`
/// (zero FFI hop) using sync + `async throws` methods and rich payloads.
@main
struct ClipboardSwiftExample {
    static func main() async throws {
        // Register a dedicated pasteboard provider so the example never overwrites the user's
        // general pasteboard. In a Native View app this happens at startup.
        let pbName = "io.github.nativeview.example.clipboard.\(ProcessInfo.processInfo.processIdentifier)"
        NvServiceRegistry.shared.registerProvider(
            AppleClipboardHost(pasteboardName: pbName),
            for: ClipboardDirectConstants.serviceId
        )

        // #region quickstart
        let clipboard = ClipboardClient()

        try clipboard.writeText("Hello from Swift")
        let text = try clipboard.readText()

        try await clipboard.writeTextAsync("Hello async")
        let asyncText = try await clipboard.readTextAsync()

        let rich = RichClipboardPayload(
            plainText: "Native View",
            html: "<strong>Native View</strong>",
            rtf: nil
        )
        try clipboard.writeRich(rich)
        let hasHtml = try clipboard.hasFormat(.html)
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
