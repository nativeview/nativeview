import Foundation
import NativeViewDesktopMenuApple

/// Canonical item and tray IDs shared between presets, O(1) patches, and tests.
public enum ShowcaseMenuIDs {
    public static let appSubmenu: UInt32 = 1
    public static let aboutItem: UInt32 = 10
    public static let appSeparator: UInt32 = 11
    public static let hideItem: UInt32 = 12
    public static let quitItem: UInt32 = 13

    public static let fileSubmenu: UInt32 = 2
    public static let newItem: UInt32 = 20
    public static let saveItem: UInt32 = 21
    public static let exportItem: UInt32 = 22
    public static let fileSeparator: UInt32 = 23
    public static let autoSaveItem: UInt32 = 24

    public static let editSubmenu: UInt32 = 3
    public static let undoItem: UInt32 = 30
    public static let redoItem: UInt32 = 31
    public static let copyItem: UInt32 = 32
    public static let pasteItem: UInt32 = 33

    public static let viewSubmenu: UInt32 = 4
    public static let reloadItem: UInt32 = 40
    public static let zoom100Item: UInt32 = 41
    public static let zoom125Item: UInt32 = 42
    public static let zoom150Item: UInt32 = 43

    public static let contextCopyItem: UInt32 = 100
    public static let contextPinItem: UInt32 = 101
    public static let contextSeparator: UInt32 = 102
    public static let contextResetItem: UInt32 = 103

    public static let trayId: UInt32 = 500
    public static let trayShowItem: UInt32 = 501
    public static let trayPingItem: UInt32 = 502
    public static let traySeparator: UInt32 = 503
    public static let trayQuitItem: UInt32 = 504
}

public enum ShowcasePresets {
    public static func appMenuItems(
        autoSaveChecked: Bool,
        exportEnabled: Bool,
        dirtySaveLabel: Bool,
        selectedZoomId: UInt32
    ) -> [MenuItemSpec] {
        [
            MenuItemSpec(id: ShowcaseMenuIDs.appSubmenu, parentId: 0, kind: .submenu, label: "Showcase", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.aboutItem, parentId: ShowcaseMenuIDs.appSubmenu, kind: .predefined, role: .about, label: "About Showcase", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.appSeparator, parentId: ShowcaseMenuIDs.appSubmenu, kind: .separator, enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.hideItem, parentId: ShowcaseMenuIDs.appSubmenu, kind: .predefined, role: .hide, label: "Hide", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.quitItem, parentId: ShowcaseMenuIDs.appSubmenu, kind: .predefined, role: .quit, label: "Quit", enabled: true),

            MenuItemSpec(id: ShowcaseMenuIDs.fileSubmenu, parentId: 0, kind: .submenu, label: "File", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.newItem, parentId: ShowcaseMenuIDs.fileSubmenu, kind: .action, label: "New Document", accelerator: "CmdOrCtrl+KeyN", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.saveItem, parentId: ShowcaseMenuIDs.fileSubmenu, kind: .action, label: dirtySaveLabel ? "Save*" : "Save", accelerator: "CmdOrCtrl+KeyS", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.exportItem, parentId: ShowcaseMenuIDs.fileSubmenu, kind: .action, label: "Export Bundle", accelerator: "Shift+CmdOrCtrl+KeyE", enabled: exportEnabled),
            MenuItemSpec(id: ShowcaseMenuIDs.fileSeparator, parentId: ShowcaseMenuIDs.fileSubmenu, kind: .separator, enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.autoSaveItem, parentId: ShowcaseMenuIDs.fileSubmenu, kind: .checkbox, label: "Auto Save", enabled: true, checked: autoSaveChecked),

            MenuItemSpec(id: ShowcaseMenuIDs.editSubmenu, parentId: 0, kind: .submenu, label: "Edit", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.undoItem, parentId: ShowcaseMenuIDs.editSubmenu, kind: .predefined, role: .undo, label: "Undo", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.redoItem, parentId: ShowcaseMenuIDs.editSubmenu, kind: .predefined, role: .redo, label: "Redo", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.copyItem, parentId: ShowcaseMenuIDs.editSubmenu, kind: .predefined, role: .copy, label: "Copy", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.pasteItem, parentId: ShowcaseMenuIDs.editSubmenu, kind: .predefined, role: .paste, label: "Paste", enabled: true),

            MenuItemSpec(id: ShowcaseMenuIDs.viewSubmenu, parentId: 0, kind: .submenu, label: "View", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.reloadItem, parentId: ShowcaseMenuIDs.viewSubmenu, kind: .action, label: "Reload", accelerator: "F5", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.zoom100Item, parentId: ShowcaseMenuIDs.viewSubmenu, kind: .radio, label: "Zoom 100%", enabled: true, checked: selectedZoomId == ShowcaseMenuIDs.zoom100Item, radioGroup: 1),
            MenuItemSpec(id: ShowcaseMenuIDs.zoom125Item, parentId: ShowcaseMenuIDs.viewSubmenu, kind: .radio, label: "Zoom 125%", enabled: true, checked: selectedZoomId == ShowcaseMenuIDs.zoom125Item, radioGroup: 1),
            MenuItemSpec(id: ShowcaseMenuIDs.zoom150Item, parentId: ShowcaseMenuIDs.viewSubmenu, kind: .radio, label: "Zoom 150%", enabled: true, checked: selectedZoomId == ShowcaseMenuIDs.zoom150Item, radioGroup: 1),
        ]
    }

    public static func contextMenuItems(pinned: Bool) -> [MenuItemSpec] {
        [
            MenuItemSpec(id: ShowcaseMenuIDs.contextCopyItem, parentId: 0, kind: .action, label: "Copy Selection", accelerator: "CmdOrCtrl+KeyC", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.contextPinItem, parentId: 0, kind: .checkbox, label: "Pin Inspector", enabled: true, checked: pinned),
            MenuItemSpec(id: ShowcaseMenuIDs.contextSeparator, parentId: 0, kind: .separator, enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.contextResetItem, parentId: 0, kind: .action, label: "Reset Demo State", enabled: true),
        ]
    }

    public static func trayMenuItems() -> [MenuItemSpec] {
        [
            MenuItemSpec(id: ShowcaseMenuIDs.trayShowItem, parentId: 0, kind: .action, label: "Bring Showcase Front", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.trayPingItem, parentId: 0, kind: .action, label: "Record Tray Ping", enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.traySeparator, parentId: 0, kind: .separator, enabled: true),
            MenuItemSpec(id: ShowcaseMenuIDs.trayQuitItem, parentId: 0, kind: .action, label: "Remove Tray Icon", enabled: true),
        ]
    }

    /// Builds a 1x (18x18) + 2x (36x36) Retina template diamond icon pair.
    public static func retinaTrayFrames() -> [TrayIconFrame] {
        [
            makeDiamondFrame(side: 18, scaleX100: 100),
            makeDiamondFrame(side: 36, scaleX100: 200),
        ]
    }

    private static func makeDiamondFrame(side: Int, scaleX100: UInt16) -> TrayIconFrame {
        var rgba = [UInt8](repeating: 0, count: side * side * 4)
        let center = Double(side - 1) / 2.0
        let radius = Double(side) * 0.38
        for y in 0..<side {
            for x in 0..<side {
                let manhattan = abs(Double(x) - center) + abs(Double(y) - center)
                if manhattan <= radius {
                    let idx = (y * side + x) * 4
                    rgba[idx] = 0
                    rgba[idx + 1] = 0
                    rgba[idx + 2] = 0
                    rgba[idx + 3] = 255
                }
            }
        }
        return TrayIconFrame(
            width: UInt32(side),
            height: UInt32(side),
            scaleX100: scaleX100,
            rgba: rgba
        )
    }

    public static func itemName(for id: UInt32) -> String {
        switch id {
        case ShowcaseMenuIDs.newItem: return "New Document"
        case ShowcaseMenuIDs.saveItem: return "Save"
        case ShowcaseMenuIDs.exportItem: return "Export Bundle"
        case ShowcaseMenuIDs.autoSaveItem: return "Auto Save"
        case ShowcaseMenuIDs.reloadItem: return "Reload"
        case ShowcaseMenuIDs.zoom100Item: return "Zoom 100%"
        case ShowcaseMenuIDs.zoom125Item: return "Zoom 125%"
        case ShowcaseMenuIDs.zoom150Item: return "Zoom 150%"
        case ShowcaseMenuIDs.contextCopyItem: return "Copy Selection"
        case ShowcaseMenuIDs.contextPinItem: return "Pin Inspector"
        case ShowcaseMenuIDs.contextResetItem: return "Reset Demo State"
        case ShowcaseMenuIDs.trayShowItem: return "Bring Showcase Front"
        case ShowcaseMenuIDs.trayPingItem: return "Record Tray Ping"
        case ShowcaseMenuIDs.trayQuitItem: return "Remove Tray Icon"
        default: return "Item #\(id)"
        }
    }
}
