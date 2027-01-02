import Foundation
import NativeViewHost

/// Action attributes bitflags (`UIMenuElementAttributes` parity).
public struct NvMenuActionAttributes: OptionSet, Hashable, Sendable {
    public let rawValue: UInt32
    public init(rawValue: UInt32) { self.rawValue = rawValue }

    public static let destructive = Self(rawValue: 1 << 0)
    public static let disabled = Self(rawValue: 1 << 1)
    public static let hidden = Self(rawValue: 1 << 2)
    public static let keepsMenuPresented = Self(rawValue: 1 << 3)
    public static let allBits: UInt32 = 0b1111
}

/// Submenu options bitflags (`UIMenuOptions` parity).
public struct NvMenuSubmenuOptions: OptionSet, Hashable, Sendable {
    public let rawValue: UInt32
    public init(rawValue: UInt32) { self.rawValue = rawValue }

    public static let displayInline = Self(rawValue: 1 << 0)
    public static let destructive = Self(rawValue: 1 << 1)
    public static let singleSelection = Self(rawValue: 1 << 2)
    public static let allBits: UInt32 = 0b111
}

/// Tri-state checkmark state (`UIMenuElementState` / `NSControlStateValue`).
public enum NvMenuItemState: Hashable, Sendable {
    case off
    case on
    case mixed

    /// Decodes the `CONTEXT_MENU_ITEM_STATE_*` state word, or `nil` when out of range.
    public init?(wire: UInt32) {
        switch Int(wire) {
        case NvContextMenuWirePolicy.contextMenuItemStateOff: self = .off
        case NvContextMenuWirePolicy.contextMenuItemStateOn: self = .on
        case NvContextMenuWirePolicy.contextMenuItemStateMixed: self = .mixed
        default: return nil
        }
    }

    /// The `CONTEXT_MENU_ITEM_STATE_*` state word.
    public var wire: UInt32 {
        switch self {
        case .off: UInt32(NvContextMenuWirePolicy.contextMenuItemStateOff)
        case .on: UInt32(NvContextMenuWirePolicy.contextMenuItemStateOn)
        case .mixed: UInt32(NvContextMenuWirePolicy.contextMenuItemStateMixed)
        }
    }
}

/// One element inside a decoded `ContextMenuSpec` or `ContextMenuDeferred` tree.
public indirect enum NvContextMenuItem: Hashable, Sendable {
    case action(
        id: UInt32,
        title: String,
        subtitle: String?,
        icon: String?,
        iconColor: UInt32? = nil,
        iconRendering: NvMenuIconRenderingMode = .automatic,
        attributes: NvMenuActionAttributes,
        state: NvMenuItemState
    )
    case submenu(
        id: UInt32,
        title: String,
        subtitle: String?,
        icon: String?,
        iconColor: UInt32? = nil,
        iconRendering: NvMenuIconRenderingMode = .automatic,
        options: NvMenuSubmenuOptions,
        preferredElementSize: NvMenuElementSize = .default,
        children: [NvContextMenuItem]
    )
    case separator
    case deferred(deferredId: UInt32)
}

/// Decoded `nv.res.context_menu_spec` flat-word resource (wire v3).
public struct NvContextMenuSpec: Hashable, Sendable {
    public let title: String
    public let items: [NvContextMenuItem]
    public let preview: NvContextMenuPreviewConfig?
    public let accessories: [NvContextMenuAccessory]
    public let preferredElementSize: NvMenuElementSize

    public init(
        title: String = "",
        items: [NvContextMenuItem] = [],
        preview: NvContextMenuPreviewConfig? = nil,
        accessories: [NvContextMenuAccessory] = [],
        preferredElementSize: NvMenuElementSize = .default
    ) {
        self.title = title
        self.items = items
        self.preview = preview
        self.accessories = accessories
        self.preferredElementSize = preferredElementSize
    }
}

/// Decoded `nv.res.context_menu_deferred` flat-word resource.
public struct NvContextMenuDeferred: Hashable, Sendable {
    public let revision: UInt32
    public let entries: [UInt32: [NvContextMenuItem]]

    public init(revision: UInt32 = 0, entries: [UInt32: [NvContextMenuItem]] = [:]) {
        self.revision = revision
        self.entries = entries
    }
}

/// Strict little-endian flat-word codec for `nv.res.context_menu_spec` and
/// `nv.res.context_menu_deferred` (wire v3).
public enum NvContextMenuCodec {
    public static let specResourceKind: Key64 = NvContextMenuTables.ContextMenu.specResourceKind
    public static let deferredResourceKind: Key64 = NvContextMenuTables.ContextMenu.deferredResolutionResourceKind
    public static let wireVersion = UInt32(NvContextMenuWirePolicy.contextMenuWireVersion)
    public static let maxItems = NvContextMenuWirePolicy.contextMenuMaxItems
    public static let maxDepth = NvContextMenuWirePolicy.contextMenuMaxDepth
    public static let maxStrBytes = NvContextMenuWirePolicy.contextMenuMaxStrBytes
    public static let maxDeferredEntries = NvContextMenuWirePolicy.contextMenuMaxDeferredEntries
    public static let maxAccessories = NvContextMenuWirePolicy.contextMenuMaxAccessories
    public static let maxTransitionDelayMs = UInt32(NvContextMenuWirePolicy.contextMenuMaxTransitionDelayMs)
    public static let accessoryWords = NvContextMenuWirePolicy.contextMenuAccessoryWords
    public static let specHeaderWords = NvContextMenuWirePolicy.contextMenuSpecHeaderWords
    public static let specFlagHasPreview = UInt32(NvContextMenuWirePolicy.contextMenuSpecFlagHasPreview)
    public static let specFlagHasAccessories = UInt32(NvContextMenuWirePolicy.contextMenuSpecFlagHasAccessories)
    public static let specFlagHasPreviewBgColor = UInt32(NvContextMenuWirePolicy.contextMenuSpecFlagHasPreviewBgColor)
    static let elementAction = UInt32(NvContextMenuWirePolicy.contextMenuElementAction)
    static let elementSubmenu = UInt32(NvContextMenuWirePolicy.contextMenuElementSubmenu)
    static let elementSeparator = UInt32(NvContextMenuWirePolicy.contextMenuElementSeparator)
    static let elementDeferred = UInt32(NvContextMenuWirePolicy.contextMenuElementDeferred)

    public static func decodeSpec(bytes: [UInt8]) -> NvContextMenuSpec? {
        guard bytes.count >= (specHeaderWords + 2) * 4, bytes.count % 4 == 0 else { return nil }
        let wc = bytes.count / 4
        guard readU32(bytes, 0) == wireVersion else { return nil }
        let flags = readU32(bytes, 1)
        let allFlags = specFlagHasPreview | specFlagHasAccessories | specFlagHasPreviewBgColor
        guard (flags & ~allFlags) == 0 else { return nil }
        let hasPreview = (flags & specFlagHasPreview) != 0
        let hasAcc = (flags & specFlagHasAccessories) != 0
        let hasPvBg = (flags & specFlagHasPreviewBgColor) != 0
        guard !hasPvBg || hasPreview else { return nil }
        let accCount = Int(readU32(bytes, 2))
        guard accCount <= maxAccessories,
              (!hasAcc && accCount == 0) || (hasAcc && accCount > 0)
        else { return nil }
        let preferredSizeWord = readU32(bytes, 3)
        guard let preferredSize = NvMenuElementSize(wire: preferredSizeWord) else { return nil }

        let pvNode = readU32(bytes, 4)
        let pvTarget = readU32(bytes, 5)
        let pvW = Float(bitPattern: readU32(bytes, 6))
        let pvH = Float(bitPattern: readU32(bytes, 7))
        let pvR = Float(bitPattern: readU32(bytes, 8))
        let pvBg = readU32(bytes, 9)
        let pvMeta = readU32(bytes, 10)
        guard pvW.isFinite, pvW >= 0, pvH.isFinite, pvH >= 0, pvR.isFinite,
              (pvMeta >> 16) == 0,
              let commit = NvContextMenuPreviewCommitStyle(wire: pvMeta & 0xFF),
              let sizeMode = NvContextMenuPreviewSize(wire: (pvMeta >> 8) & 0xFF)
        else { return nil }

        let preview: NvContextMenuPreviewConfig? = hasPreview
            ? NvContextMenuPreviewConfig(
                customNodeId: pvNode,
                targetNodeId: pvTarget,
                width: pvW,
                height: pvH,
                borderRadius: pvR,
                backgroundColor: hasPvBg ? pvBg : nil,
                commitStyle: commit,
                sizeMode: sizeMode
            )
            : nil

        var pos = specHeaderWords
        let accWords = accCount * accessoryWords
        guard pos + accWords + 2 <= wc else { return nil }
        var accessories: [NvContextMenuAccessory] = []
        accessories.reserveCapacity(accCount)
        for _ in 0..<accCount {
            let nodeId = readU32(bytes, pos)
            let packed = readU32(bytes, pos + 1)
            let ox = Float(bitPattern: readU32(bytes, pos + 2))
            let oy = Float(bitPattern: readU32(bytes, pos + 3))
            let packedTr = readU32(bytes, pos + 4)
            pos += accessoryWords
            let interactiveRaw = (packed >> 24) & 0xFF
            let trReserved = (packedTr >> 8) & 0xFF
            let delayMs = (packedTr >> 16) & 0xFFFF
            guard nodeId != 0,
                  interactiveRaw <= 1,
                  ox.isFinite, oy.isFinite,
                  trReserved == 0,
                  delayMs <= maxTransitionDelayMs,
                  let loc = NvContextMenuAccessoryLocation(wire: packed & 0xFF),
                  let edge = NvContextMenuAccessoryEdge(wire: (packed >> 8) & 0xFF),
                  let align = NvContextMenuAccessoryAlignment(wire: (packed >> 16) & 0xFF),
                  let transition = NvContextMenuAccessoryTransition(wire: packedTr & 0xFF)
            else { return nil }
            accessories.append(NvContextMenuAccessory(
                nodeId: nodeId,
                location: loc,
                edge: edge,
                alignment: align,
                offsetX: ox,
                offsetY: oy,
                interactive: interactiveRaw != 0,
                transition: transition,
                transitionDelayMs: UInt16(delayMs)
            ))
        }

        guard let title = readStr(bytes, wc, &pos), pos < wc else { return nil }
        let count = Int(readU32(bytes, pos))
        pos += 1
        var total = 0
        guard let items = decodeItems(bytes, wc, &pos, count: count, depth: 0, total: &total, allowDeferred: true), pos == wc else {
            return nil
        }
        return NvContextMenuSpec(
            title: title,
            items: items,
            preview: preview,
            accessories: accessories,
            preferredElementSize: preferredSize
        )
    }

    public static func decodeDeferred(bytes: [UInt8]) -> NvContextMenuDeferred? {
        guard bytes.count >= 12, bytes.count % 4 == 0 else { return nil }
        let wc = bytes.count / 4
        guard readU32(bytes, 0) == wireVersion else { return nil }
        let revision = readU32(bytes, 1)
        let entryCount = Int(readU32(bytes, 2))
        guard entryCount <= maxDeferredEntries else { return nil }
        var pos = 3
        var total = 0
        var entries: [UInt32: [NvContextMenuItem]] = [:]
        for _ in 0..<entryCount {
            guard pos + 2 <= wc else { return nil }
            let defId = readU32(bytes, pos)
            let count = Int(readU32(bytes, pos + 1))
            pos += 2
            guard let items = decodeItems(bytes, wc, &pos, count: count, depth: 0, total: &total, allowDeferred: false) else {
                return nil
            }
            if entries[defId] == nil {
                entries[defId] = items
            }
        }
        guard pos == wc else { return nil }
        return NvContextMenuDeferred(revision: revision, entries: entries)
    }

    public static func encodeSpec(_ spec: NvContextMenuSpec) -> [UInt8]? {
        var out: [UInt8] = []
        var flags: UInt32 = 0
        let pv = spec.preview ?? NvContextMenuPreviewConfig()
        if spec.preview != nil {
            guard pv.width.isFinite, pv.width >= 0, pv.height.isFinite, pv.height >= 0, pv.borderRadius.isFinite else {
                return nil
            }
            flags |= specFlagHasPreview
            if pv.backgroundColor != nil { flags |= specFlagHasPreviewBgColor }
        }
        guard spec.accessories.count <= maxAccessories else { return nil }
        for acc in spec.accessories {
            guard acc.nodeId != 0,
                  acc.offsetX.isFinite,
                  acc.offsetY.isFinite,
                  UInt32(acc.transitionDelayMs) <= maxTransitionDelayMs
            else { return nil }
        }
        if !spec.accessories.isEmpty { flags |= specFlagHasAccessories }

        let pvMeta = pv.commitStyle.wire | (pv.sizeMode.wire << 8)
        pushU32(&out, wireVersion)
        pushU32(&out, flags)
        pushU32(&out, UInt32(spec.accessories.count))
        pushU32(&out, spec.preferredElementSize.wire)
        pushU32(&out, pv.customNodeId)
        pushU32(&out, pv.targetNodeId)
        pushU32(&out, pv.width.bitPattern)
        pushU32(&out, pv.height.bitPattern)
        pushU32(&out, pv.borderRadius.bitPattern)
        pushU32(&out, pv.backgroundColor ?? 0)
        pushU32(&out, pvMeta)
        for acc in spec.accessories {
            let packed = acc.location.wire
                | (acc.edge.wire << 8)
                | (acc.alignment.wire << 16)
                | ((acc.interactive ? UInt32(1) : UInt32(0)) << 24)
            let packedTr = acc.transition.wire | (UInt32(acc.transitionDelayMs) << 16)
            pushU32(&out, acc.nodeId)
            pushU32(&out, packed)
            pushU32(&out, acc.offsetX.bitPattern)
            pushU32(&out, acc.offsetY.bitPattern)
            pushU32(&out, packedTr)
        }
        guard pushStr(&out, spec.title) else { return nil }
        pushU32(&out, UInt32(spec.items.count))
        var total = 0
        guard encodeItems(spec.items, depth: 0, total: &total, out: &out) else { return nil }
        return out
    }

    private static func readU32(_ bytes: [UInt8], _ wordIdx: Int) -> UInt32 {
        let off = wordIdx * 4
        return UInt32(bytes[off])
            | (UInt32(bytes[off + 1]) << 8)
            | (UInt32(bytes[off + 2]) << 16)
            | (UInt32(bytes[off + 3]) << 24)
    }

    private static func pushU32(_ out: inout [UInt8], _ v: UInt32) {
        out.append(UInt8(truncatingIfNeeded: v))
        out.append(UInt8(truncatingIfNeeded: v >> 8))
        out.append(UInt8(truncatingIfNeeded: v >> 16))
        out.append(UInt8(truncatingIfNeeded: v >> 24))
    }

    private static func pushStr(_ out: inout [UInt8], _ s: String) -> Bool {
        let utf8 = Array(s.utf8)
        guard utf8.count <= maxStrBytes else { return false }
        pushU32(&out, UInt32(utf8.count))
        out.append(contentsOf: utf8)
        let rem = utf8.count % 4
        if rem != 0 { for _ in 0..<(4 - rem) { out.append(0) } }
        return true
    }

    private static func readStr(_ bytes: [UInt8], _ wc: Int, _ pos: inout Int) -> String? {
        guard pos < wc else { return nil }
        let rawLen = readU32(bytes, pos)
        guard rawLen <= UInt32(maxStrBytes) else { return nil }
        let len = Int(rawLen)
        pos += 1
        let words = (len + 3) / 4
        guard words <= wc - pos else { return nil }
        let start = pos * 4
        let end = start + len
        let padded = start + words * 4
        for i in end..<padded where bytes[i] != 0 { return nil }
        guard let str = String(bytes: bytes[start..<end], encoding: .utf8) else { return nil }
        pos += words
        return str
    }

    private static func decodeItems(
        _ bytes: [UInt8],
        _ wc: Int,
        _ pos: inout Int,
        count: Int,
        depth: Int,
        total: inout Int,
        allowDeferred: Bool
    ) -> [NvContextMenuItem]? {
        guard depth <= maxDepth else { return nil }
        var out: [NvContextMenuItem] = []
        out.reserveCapacity(min(count, maxItems))
        for _ in 0..<count {
            total += 1
            guard total <= maxItems, pos < wc else { return nil }
            let kind = readU32(bytes, pos)
            pos += 1
            switch kind {
            case elementAction:
                guard pos + 4 <= wc else { return nil }
                let id = readU32(bytes, pos)
                let attrsRaw = readU32(bytes, pos + 1)
                let packed = readU32(bytes, pos + 2)
                let rawColor = readU32(bytes, pos + 3)
                let hasColor = (packed >> 16) & 0xFF
                let reserved = (packed >> 24) & 0xFF
                guard (attrsRaw & ~NvMenuActionAttributes.allBits) == 0,
                      hasColor <= 1, reserved == 0, (hasColor != 0 || rawColor == 0),
                      let st = NvMenuItemState(wire: packed & 0xFF),
                      let rendering = NvMenuIconRenderingMode(wire: (packed >> 8) & 0xFF)
                else { return nil }
                pos += 4
                guard let title = readStr(bytes, wc, &pos),
                      let sub = readStr(bytes, wc, &pos),
                      let icon = readStr(bytes, wc, &pos)
                else { return nil }
                out.append(.action(
                    id: id,
                    title: title,
                    subtitle: sub.isEmpty ? nil : sub,
                    icon: icon.isEmpty ? nil : icon,
                    iconColor: hasColor != 0 ? rawColor : nil,
                    iconRendering: rendering,
                    attributes: NvMenuActionAttributes(rawValue: attrsRaw),
                    state: st
                ))
            case elementSubmenu:
                guard pos + 5 <= wc, depth + 1 <= maxDepth else { return nil }
                let id = readU32(bytes, pos)
                let optsRaw = readU32(bytes, pos + 1)
                let childCount = Int(readU32(bytes, pos + 2))
                let packed = readU32(bytes, pos + 3)
                let rawColor = readU32(bytes, pos + 4)
                let hasColor = (packed >> 16) & 0xFF
                let reserved = (packed >> 24) & 0xFF
                guard (optsRaw & ~NvMenuSubmenuOptions.allBits) == 0,
                      hasColor <= 1, reserved == 0, (hasColor != 0 || rawColor == 0),
                      let elemSize = NvMenuElementSize(wire: packed & 0xFF),
                      let rendering = NvMenuIconRenderingMode(wire: (packed >> 8) & 0xFF)
                else { return nil }
                pos += 5
                guard let title = readStr(bytes, wc, &pos),
                      let sub = readStr(bytes, wc, &pos),
                      let icon = readStr(bytes, wc, &pos),
                      let kids = decodeItems(bytes, wc, &pos, count: childCount, depth: depth + 1, total: &total, allowDeferred: allowDeferred)
                else { return nil }
                out.append(.submenu(
                    id: id,
                    title: title,
                    subtitle: sub.isEmpty ? nil : sub,
                    icon: icon.isEmpty ? nil : icon,
                    iconColor: hasColor != 0 ? rawColor : nil,
                    iconRendering: rendering,
                    options: NvMenuSubmenuOptions(rawValue: optsRaw),
                    preferredElementSize: elemSize,
                    children: kids
                ))
            case elementSeparator:
                out.append(.separator)
            case elementDeferred:
                guard allowDeferred, pos < wc else { return nil }
                let defId = readU32(bytes, pos)
                pos += 1
                out.append(.deferred(deferredId: defId))
            default:
                return nil
            }
        }
        return out
    }

    private static func encodeItems(
        _ items: [NvContextMenuItem],
        depth: Int,
        total: inout Int,
        out: inout [UInt8]
    ) -> Bool {
        guard depth <= maxDepth else { return false }
        for item in items {
            total += 1
            guard total <= maxItems else { return false }
            switch item {
            case let .action(id, title, sub, icon, iconColor, iconRendering, attrs, state):
                guard (attrs.rawValue & ~NvMenuActionAttributes.allBits) == 0 else { return false }
                let packed = state.wire
                    | (iconRendering.wire << 8)
                    | ((iconColor != nil ? UInt32(1) : UInt32(0)) << 16)
                pushU32(&out, elementAction)
                pushU32(&out, id)
                pushU32(&out, attrs.rawValue)
                pushU32(&out, packed)
                pushU32(&out, iconColor ?? 0)
                guard pushStr(&out, title), pushStr(&out, sub ?? ""), pushStr(&out, icon ?? "") else { return false }
            case let .submenu(id, title, sub, icon, iconColor, iconRendering, opts, elemSize, kids):
                guard (opts.rawValue & ~NvMenuSubmenuOptions.allBits) == 0, depth + 1 <= maxDepth else { return false }
                let packed = elemSize.wire
                    | (iconRendering.wire << 8)
                    | ((iconColor != nil ? UInt32(1) : UInt32(0)) << 16)
                pushU32(&out, elementSubmenu)
                pushU32(&out, id)
                pushU32(&out, opts.rawValue)
                pushU32(&out, UInt32(kids.count))
                pushU32(&out, packed)
                pushU32(&out, iconColor ?? 0)
                guard pushStr(&out, title), pushStr(&out, sub ?? ""), pushStr(&out, icon ?? "") else { return false }
                guard encodeItems(kids, depth: depth + 1, total: &total, out: &out) else { return false }
            case .separator:
                pushU32(&out, elementSeparator)
            case let .deferred(deferredId):
                pushU32(&out, elementDeferred)
                pushU32(&out, deferredId)
            }
        }
        return true
    }
}

/// Decoded `nv.context_menu` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvContextMenuModel: Hashable, Sendable {
    public let spec: NvContextMenuSpec
    public let deferred: NvContextMenuDeferred
    public let disabled: Bool
    public let label: String
    public let dismissRevision: UInt32

    public init(
        spec: NvContextMenuSpec = NvContextMenuSpec(),
        deferred: NvContextMenuDeferred = NvContextMenuDeferred(),
        disabled: Bool = false,
        label: String = "",
        dismissRevision: UInt32 = 0
    ) {
        self.spec = spec
        self.deferred = deferred
        self.disabled = disabled
        self.label = label
        self.dismissRevision = dismissRevision
    }

    public static var minWidthPx: Double { Double(NvContextMenuPolicy.contextMenuMinWidthPx) }
    public static var maxWidthPx: Double { Double(NvContextMenuPolicy.contextMenuMaxWidthPx) }
    public static var cornerRadiusPx: Double { Double(NvContextMenuPanelPolicy.contextMenuCornerRadiusPx) }
    public static var previewDefaultRadiusPx: Double { Double(NvContextMenuPanelPolicy.contextMenuPreviewDefaultRadiusPx) }
    public static var longPressMs: Int { Int(NvContextMenuPanelPolicy.contextMenuLongPressMs) }

    /// Resolves `spec.items`, splicing any resolved deferred entries in place.
    public func resolvedItems() -> [NvContextMenuItem] {
        var visited: Set<UInt32> = []
        return Self.resolve(spec.items, deferred: deferred, depth: 0, visited: &visited)
    }

    private static func resolve(
        _ items: [NvContextMenuItem],
        deferred: NvContextMenuDeferred,
        depth: Int,
        visited: inout Set<UInt32>
    ) -> [NvContextMenuItem] {
        guard depth <= NvContextMenuCodec.maxDepth else { return [] }
        var out: [NvContextMenuItem] = []
        for item in items {
            switch item {
            case let .action(_, _, _, _, _, _, attrs, _):
                if !attrs.contains(.hidden) { out.append(item) }
            case let .submenu(id, title, sub, icon, iconColor, iconRendering, opts, elemSize, kids):
                out.append(.submenu(
                    id: id, title: title, subtitle: sub, icon: icon,
                    iconColor: iconColor, iconRendering: iconRendering,
                    options: opts, preferredElementSize: elemSize,
                    children: resolve(kids, deferred: deferred, depth: depth + 1, visited: &visited)
                ))
            case .separator:
                out.append(.separator)
            case let .deferred(deferredId):
                guard !visited.contains(deferredId) else { continue }
                if let resolved = deferred.entries[deferredId] {
                    visited.insert(deferredId)
                    out.append(contentsOf: resolve(resolved, deferred: deferred, depth: depth + 1, visited: &visited))
                    visited.remove(deferredId)
                } else {
                    out.append(.deferred(deferredId: deferredId))
                }
            }
        }
        return out
    }

    /// Decodes one `nv.context_menu` row from `table` and `resolveResource`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?,
        resolveResource: (UInt32, Key64) -> [UInt8]? = { _, _ in nil }
    ) -> Self? {
        guard table.key == NvContextMenuTables.ContextMenu.key,
              table.words >= NvContextMenuTables.ContextMenu.words,
              let disabled = table.bool(row, NvContextMenuTables.ContextMenu.disabled)
        else { return nil }
        let specId = table.resource(row, NvContextMenuTables.ContextMenu.spec) ?? 0
        let defId = table.resource(row, NvContextMenuTables.ContextMenu.deferredResolution) ?? 0
        let spec: NvContextMenuSpec
        if specId != 0, let bytes = resolveResource(specId, NvContextMenuCodec.specResourceKind),
           let decoded = NvContextMenuCodec.decodeSpec(bytes: bytes) {
            spec = decoded
        } else {
            spec = NvContextMenuSpec()
        }
        let deferred: NvContextMenuDeferred
        if defId != 0, let bytes = resolveResource(defId, NvContextMenuCodec.deferredResourceKind),
           let decoded = NvContextMenuCodec.decodeDeferred(bytes: bytes) {
            deferred = decoded
        } else {
            deferred = NvContextMenuDeferred()
        }
        let label = table.str(row, NvContextMenuTables.ContextMenu.label).flatMap(resolveText) ?? ""
        let dismissRevision = table.u32(row, NvContextMenuTables.ContextMenu.dismissRevision) ?? 0
        return Self(
            spec: spec,
            deferred: deferred,
            disabled: disabled,
            label: label,
            dismissRevision: dismissRevision
        )
    }
}
