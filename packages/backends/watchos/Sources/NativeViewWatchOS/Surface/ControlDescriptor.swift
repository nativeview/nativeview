import CNvAbi
import CoreGraphics
import NativeViewHost
import SwiftUI

/// Decoded row of a form-control table (`nv.select`, `nv.stepper`, `nv.color_picker`, ...) that
/// a SwiftUI overlay mounts natively.
public protocol NvControlModel: Equatable, Sendable {
    /// The control's own `disabled` field.
    var disabled: Bool { get }
    /// The control's visible label, the fallback accessibility label.
    var label: String { get }
    /// `true` when the decoded row cannot be operated (for example an empty value range).
    var blocksInteraction: Bool { get }
}

public extension NvControlModel {
    var blocksInteraction: Bool { false }
}

/// Mounted overlay descriptor for one standalone visible form-control node in surface
/// coordinates: the decoded `model` plus the inherited interaction, box chrome, direction, and
/// accessibility every native control reads the same way.
public struct NvControlDescriptor<Model: NvControlModel>: Identifiable, Equatable, Sendable {
    public let meta: NvOverlayNodeMeta
    public let model: Model
    public let coreDisabled: Bool
    public let isDisabled: Bool
    public let isRtl: Bool
    public let background: NvColor?
    public let resolvedBackground: Color?
    public let borderColor: NvColor?
    public let borderWidth: CGFloat
    public let borderRadius: CGFloat

    public var id: NodeId { meta.id }
    public var frame: CGRect { meta.frame }
    public var visibleClip: CGRect? { meta.visibleClip }
    public var opacity: Double { meta.opacity }
    public var accessibilityLabel: String { meta.accessibilityLabel }
    public var accessibilityHint: String? { meta.accessibilityHint }
    public var accessibilityValue: String? { meta.accessibilityValue }
    public var accessibilityHidden: Bool { meta.accessibilityHidden }

    public init(
        id: NodeId, frame: CGRect, visibleClip: CGRect?, model: Model, coreDisabled: Bool,
        isRtl: Bool = false, background: NvColor? = nil, resolvedBackground: Color? = nil,
        borderColor: NvColor? = nil, borderWidth: CGFloat = 0, borderRadius: CGFloat = 0,
        opacity: Double = 1.0, accessibilityLabel: String = "", accessibilityHint: String? = nil,
        accessibilityValue: String? = nil, accessibilityHidden: Bool = false
    ) {
        self.init(
            meta: NvOverlayNodeMeta(
                id: id, frame: frame, visibleClip: visibleClip, opacity: opacity,
                accessibilityLabel: accessibilityLabel, accessibilityHint: accessibilityHint,
                accessibilityValue: accessibilityValue, accessibilityHidden: accessibilityHidden
            ),
            model: model, coreDisabled: coreDisabled, isRtl: isRtl,
            background: background, resolvedBackground: resolvedBackground,
            borderColor: borderColor, borderWidth: borderWidth, borderRadius: borderRadius
        )
    }

    public init(
        meta: NvOverlayNodeMeta, model: Model, coreDisabled: Bool, isRtl: Bool = false,
        background: NvColor? = nil, resolvedBackground: Color? = nil, borderColor: NvColor? = nil,
        borderWidth: CGFloat = 0, borderRadius: CGFloat = 0
    ) {
        self.meta = meta
        self.model = model
        self.coreDisabled = coreDisabled
        self.isDisabled = model.disabled || coreDisabled || model.blocksInteraction
        self.isRtl = isRtl
        self.background = background
        self.resolvedBackground = resolvedBackground ?? NvSceneRenderer.color(background)
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.borderRadius = borderRadius
    }

    /// Reads the inherited `Interaction.disabled`, `Visual` chrome, direction, and `Accessibility` for `model`.
    public init(
        tables: NvRuntimeTables, nodeIndex: Int, nodeId: NodeId,
        borderBox: CGRect, visibleClip: CGRect?, opacity: Double, model: Model
    ) {
        self.init(
            meta: NvOverlayNodeMeta.read(
                tables: tables, nodeIndex: nodeIndex, nodeId: nodeId, borderBox: borderBox,
                visibleClip: visibleClip, opacity: opacity, fallbackLabel: model.label
            ),
            model: model, coreDisabled: tables.isSubtreeDisabled(nodeIndex),
            isRtl: tables.effectiveIsRtl(nodeIndex), background: tables.background(nodeIndex),
            resolvedBackground: NvSceneRenderer.resolveBackgroundColor(tables, nodeIndex),
            borderColor: tables.borderColor(nodeIndex), borderWidth: tables.borderWidth(nodeIndex),
            borderRadius: tables.borderRadius(nodeIndex)
        )
    }

    /// The type-erased overlay descriptor mounting `model` on node `nodeIndex`.
    public static func overlay(
        tableKey: Key64, tables: NvRuntimeTables, nodeIndex: Int, nodeId: NodeId,
        borderBox: CGRect, visibleClip: CGRect?, opacity: Double, model: Model
    ) -> NvAnyOverlayDescriptor {
        let payload = Self(
            tables: tables, nodeIndex: nodeIndex, nodeId: nodeId,
            borderBox: borderBox, visibleClip: visibleClip, opacity: opacity, model: model
        )
        return NvAnyOverlayDescriptor(
            id: nodeId, tableKey: tableKey, frame: borderBox, visibleClip: visibleClip,
            opacity: opacity, payload: payload
        )
    }
}

public extension NvOverlayNodeMeta {
    /// Reads geometry, opacity, and accessibility metadata for a mounted overlay node.
    static func read(
        tables: NvRuntimeTables, nodeIndex: Int, nodeId: NodeId, borderBox: CGRect,
        visibleClip: CGRect?, opacity: Double, fallbackLabel: String = "", defaultValue: String? = nil
    ) -> NvOverlayNodeMeta {
        let a11y = tables.accessibility(nodeIndex)
        return NvOverlayNodeMeta(
            id: nodeId, frame: borderBox, visibleClip: visibleClip, opacity: opacity,
            accessibilityLabel: a11y?.label.flatMap { $0.isEmpty ? nil : $0 } ?? fallbackLabel,
            accessibilityHint: a11y?.hint?.isEmpty == true ? nil : a11y?.hint,
            accessibilityValue: a11y?.value.flatMap { $0.isEmpty ? nil : $0 } ?? defaultValue,
            accessibilityHidden: a11y?.hidden == true
        )
    }
}

public extension NvSwiftUIOverlayComponent {
    /// Guards standalone visibility and non-empty clipped bounds, then wraps `build()` in an overlay descriptor.
    func standaloneOverlay<Payload: Equatable & Sendable>(
        tables: NvRuntimeTables, nodeIndex: Int, nodeId: NodeId,
        borderBox: CGRect, visibleClip: CGRect?, opacity: Double,
        build: () -> Payload?
    ) -> NvAnyOverlayDescriptor? {
        guard !tables.hasVisualChildren(nodeIndex) else { return nil }
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0, let payload = build() else { return nil }
        return NvAnyOverlayDescriptor(
            id: nodeId, tableKey: tableKey, frame: borderBox, visibleClip: visibleClip,
            opacity: opacity, payload: payload
        )
    }
}

/// Resolved fallback paint state shared by form-control passive canvas fallbacks.
public struct NvControlFallbackStyle {
    public let contentBox: CGRect
    public let cornerRadius: CGFloat
    public let isRtl: Bool
    public let isDark: Bool
    public let effectiveDisabled: Bool
    public let hasExplicitBackground: Bool
    public let hasExplicitBorder: Bool
    public let textColorOverride: NvColor?
    public let fontSize: CGFloat
}

/// Form-control overlay component backed by `NvControlDescriptor<ControlModel>`, providing canonical
/// `makeDescriptor`, `accessibilityInfo`, and optional `paintFallback` chrome once for all controls.
public protocol NvControlOverlayComponent: NvSwiftUIOverlayComponent {
    associatedtype ControlModel: NvControlModel
    func decodeControl(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int,
        resolveResource: (UInt32, Key64) -> [UInt8]?
    ) -> ControlModel?
    var controlAccessibilityRole: NvAccessibilityRole { get }
    func controlAccessibilityValue(for model: ControlModel) -> String?
    var controlFallbackMetrics: NvControlFallbackMetrics? { get }
    func drawControlFallback(
        _ model: ControlModel, in rect: CGRect, style: NvControlFallbackStyle,
        into context: inout GraphicsContext
    )
}

public extension NvControlOverlayComponent {
    var controlAccessibilityRole: NvAccessibilityRole { .button }
    var controlFallbackMetrics: NvControlFallbackMetrics? { nil }

    func decodeControl(tables: NvRuntimeTables, table: TableReader, rowIndex: Int) -> ControlModel? {
        decodeControl(
            tables: tables, table: table, rowIndex: rowIndex,
            resolveResource: { tables.flatResource($0, kind: $1) }
        )
    }

    func drawControlFallback(
        _ model: ControlModel, in rect: CGRect, style: NvControlFallbackStyle,
        into context: inout GraphicsContext
    ) {}

    func makeDescriptor(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        standaloneOverlay(
            tables: tables, nodeIndex: nodeIndex, nodeId: nodeId,
            borderBox: borderBox, visibleClip: visibleClip, opacity: opacity
        ) {
            decodeControl(tables: tables, table: table, rowIndex: rowIndex).map {
                NvControlDescriptor<ControlModel>(
                    tables: tables, nodeIndex: nodeIndex, nodeId: nodeId,
                    borderBox: borderBox, visibleClip: visibleClip, opacity: opacity, model: $0
                )
            }
        }
    }

    func accessibilityInfo(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo? {
        guard !tables.hasVisualChildren(nodeIndex),
              let model = decodeControl(tables: tables, table: table, rowIndex: rowIndex) else { return nil }
        let raw = controlAccessibilityValue(for: model)
        return NvOverlayAccessibilityInfo(
            role: controlAccessibilityRole, label: model.label, value: raw?.isEmpty == true ? nil : raw
        )
    }

    func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let m = controlFallbackMetrics else { return }
        let tables = paintContext.tables
        let idx = paintContext.nodeIndex
        let rect = paintContext.rect
        guard !tables.hasVisualChildren(idx),
              let model = decodeControl(
                  tables: tables, table: paintContext.table, rowIndex: paintContext.rowIndex,
                  resolveResource: { tables.flatResource($0, kind: $1) ?? paintContext.store.flatResource($0, kind: $1, in: tables.scene) }
              ) else { return }
        let disabled = model.disabled || tables.isSubtreeDisabled(idx)
        let inner = tables.contentRect(idx, borderBox: rect)
        let bgFill = NvSceneRenderer.resolveBackgroundColor(tables, idx, store: paintContext.store)
        let bw = tables.borderWidth(idx)
        let br = tables.borderRadius(idx)
        func inherited<T>(_ field: FieldSpec, _ read: (TableReader, Int) -> T?) -> T? {
            tables.typography.flatMap { t in
                tables.scene.inheritedRow(t, forNode: idx, field: field).flatMap { read(t, $0) }
            }
        }
        let textColor = inherited(NvTables.Typography.color) { NvColor($0.color($1, NvTables.Typography.color)) }
        let fontSize = inherited(NvTables.Typography.fontSize) {
            $0.f32($1, NvTables.Typography.fontSize).flatMap { ($0.isFinite && $0 > 0) ? CGFloat($0) : nil }
        } ?? m.fontSize
        var ctx = context
        if disabled && tables.opacity(idx) >= 1.0 { ctx.opacity *= m.disabledAlpha }
        let radius = NvOverlayGeometry.clampedCornerRadius(
            br > 0 ? br : (tables.hasExplicitZeroBorderRadius(idx) ? 0 : m.cornerRadius), in: rect.size
        )
        if let bg = bgFill {
            ctx.fill(radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect), with: .color(bg))
        }
        let padL = inner.minX > rect.minX + bw ? inner.minX - rect.minX : min(m.padX + bw, rect.width * 0.5)
        let padR = rect.maxX - inner.maxX > bw ? rect.maxX - inner.maxX : min(m.padX + bw, rect.width * 0.5)
        let box = CGRect(x: rect.minX + padL, y: inner.minY, width: max(0, rect.width - padL - padR), height: inner.height)
        drawControlFallback(
            model, in: rect,
            style: NvControlFallbackStyle(
                contentBox: box, cornerRadius: radius, isRtl: tables.effectiveIsRtl(idx),
                isDark: NvSystemAppearance.isDark(), effectiveDisabled: disabled,
                hasExplicitBackground: bgFill != nil || tables.backgroundFillResourceId(idx) != 0,
                hasExplicitBorder: bw > 0, textColorOverride: textColor, fontSize: fontSize
            ),
            into: &ctx
        )
        if bw > 0, let stroke = NvSceneRenderer.color(tables.borderColor(idx)) {
            let inset = bw * 0.5
            let sr = rect.width > bw && rect.height > bw ? rect.insetBy(dx: inset, dy: inset) : rect
            ctx.stroke(radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - inset)) : Path(sr), with: .color(stroke), lineWidth: bw)
        }
    }
}

/// The platform's current appearance, for canvas fallbacks painted outside a SwiftUI
/// `colorScheme` environment.
public enum NvSystemAppearance {
    /// watchOS surfaces use dark appearance; macOS test host returns `false` without AppKit.
    public static func isDark() -> Bool {
        #if os(watchOS)
        return true
        #else
        return false
        #endif
    }
}
