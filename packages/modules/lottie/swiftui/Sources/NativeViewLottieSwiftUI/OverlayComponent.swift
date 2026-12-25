import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewLottieApple
import NativeViewLottieAppleCore
import NativeViewWatchOS
import SwiftUI

/// Mounted overlay descriptor for one live visible `nv.lottie` player in surface coordinates.
public struct NvLottieOverlayDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let props: NvLottieProps
    public let assetData: Data?
    public let slotsData: Data?
    public let inheritedTextColor: Rgba?
    public let isRtl: Bool
    public let baseOpacity: Double

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        props: NvLottieProps,
        assetData: Data?,
        slotsData: Data? = nil,
        inheritedTextColor: Rgba? = nil,
        isRtl: Bool = false,
        baseOpacity: Double
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.props = props
        self.assetData = assetData
        self.slotsData = slotsData
        self.inheritedTextColor = inheritedTextColor
        self.isRtl = isRtl
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
    }
}

/// Thin SwiftUI `NvSwiftUIOverlayComponent` Scene Adapter realizing `nv.lottie`.
public final class NvLottieOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvLottieTables.Lottie.key }
    public var mountsNativeOverlays: Bool { true }
    public var rendersChildrenInOverlay: Bool { false }

    public func makeDescriptor(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        let props = NvLottieProps.decode(table: table, row: rowIndex)
        let data = props.assetId != 0
            ? tables.flatResource(props.assetId, kind: NvLottieTables.Lottie.assetResourceKind).map { Data($0) }
            : nil
        let slots = props.slotsId != 0
            ? tables.flatResource(props.slotsId, kind: NvLottieTables.Lottie.slotsResourceKind).map { Data($0) }
            : nil
        let textCol: Rgba? = (props.tint == nil && props.inheritTextColor)
            ? Rgba(packed: tables.textColor(nodeIndex)?.packed ?? 0xFF00_0000)
            : nil
        let payload = NvLottieOverlayDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            props: props,
            assetData: data,
            slotsData: slots,
            inheritedTextColor: textCol,
            isRtl: tables.effectiveIsRtl(nodeIndex),
            baseOpacity: opacity
        )
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: borderBox,
            visibleClip: visibleClip,
            opacity: 1.0,
            payload: payload
        )
    }

    public func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let props = NvLottieProps.decode(table: paintContext.table, row: paintContext.rowIndex)
        guard props.assetId != 0,
              let bytes = paintContext.store.flatResource(props.assetId, kind: NvLottieTables.Lottie.assetResourceKind, in: paintContext.tables.scene)
        else { return }
        let rect = paintContext.rect
        guard rect.width > 0, rect.height > 0 else { return }
        var inF: Float = 0, outF: Float = 0
        guard bytes.withUnsafeBytes({ raw -> Bool in
            raw.baseAddress.map {
                nv_apple_lottie_header_info($0.assumingMemoryBound(to: UInt8.self), raw.count, nil, nil, nil, &inF, &outF)
            } ?? false
        }) else { return }
        let segS = props.startFrame >= 0 ? min(max(props.startFrame, inF), outF) : inF
        let segE = props.endFrame >= 0 ? min(max(props.endFrame, inF), outF) : outF
        let frame: Float = props.isReducedMotion
            ? (props.reducedMotionFrame >= 0 ? min(max(props.reducedMotionFrame, segS), segE) : segS)
            : (props.hasScrub ? segS + min(max(props.progress, 0.0), 1.0) * max(segE - segS, 0.0) : segS)
        let slotsBytes = props.slotsId != 0
            ? paintContext.store.flatResource(props.slotsId, kind: NvLottieTables.Lottie.slotsResourceKind, in: paintContext.tables.scene)
            : nil
        let primary = props.tint ?? (props.inheritTextColor
            ? Rgba(packed: paintContext.tables.textColor(paintContext.nodeIndex)?.packed ?? 0xFF00_0000)
            : nil)
        let mirrorX = props.mirrorDirectional && paintContext.tables.effectiveIsRtl(paintContext.nodeIndex)
        context.withCGContext { cg in
            bytes.withUnsafeBytes { raw in
                guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
                let draw: (UnsafePointer<UInt8>?, Int) -> Void = { sPtr, sLen in
                    _ = nv_apple_cg_lottie_render_frame(
                        cg, rect, ptr, raw.count, sPtr, sLen, frame, props.fit.rawValue,
                        primary != nil, primary?.packed ?? 0, mirrorX
                    )
                }
                if let slotsBytes {
                    slotsBytes.withUnsafeBytes { draw($0.baseAddress?.assumingMemoryBound(to: UInt8.self), $0.count) }
                } else {
                    draw(nil, 0)
                }
            }
        }
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvLottieOverlayDescriptor.self) else {
            return AnyView(EmptyView())
        }
        let nodeId = desc.id
        let onComplete: @MainActor @Sendable () -> Void = { [weak controller] in
            controller?.dispatchTableEvent(NvLottieTables.Lottie.key, NvLottieTables.Lottie.Event.complete.rawValue, node: nodeId)
        }
        return AnyView(
            NvClippedOverlayHost(
                nodeId: desc.id,
                frame: desc.frame,
                visibleClip: desc.visibleClip,
                cornerRadius: 0,
                store: controller.store,
                hasForegroundContent: false,
                foregroundOpacity: desc.baseOpacity,
                allowsHitTesting: false
            ) {
                NvLottie(
                    assetData: desc.assetData,
                    props: desc.props,
                    slotsData: desc.slotsData,
                    inheritedTextColor: desc.inheritedTextColor,
                    isRtl: desc.isRtl,
                    baseOpacity: desc.baseOpacity,
                    onComplete: onComplete
                )
                .allowsHitTesting(false)
            }
            .allowsHitTesting(false)
        )
    }
}
