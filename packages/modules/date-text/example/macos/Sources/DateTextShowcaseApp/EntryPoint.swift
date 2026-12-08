import AppKit
import Foundation
import ShowcaseKit
import SwiftUI

@main
struct DateTextShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView DateText Showcase") {
            DateTextShowcaseView(
                initialConfig: DateTextShowcaseConfig(
                    anchorEpochS: Int64(Date().timeIntervalSince1970)
                ),
                fixedNowEpochS: nil
            )
            .frame(minWidth: 760, minHeight: 620)
        }
        .defaultSize(width: 820, height: 680)
    }
}
