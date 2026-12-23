import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewLottieApple
import NativeViewLottieAppleCore
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one live visible `nv.lottie` player in surface coordinates.
public struct NvLottieOverlayDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let props: NvLottieProps
    public let assetData: Data?
    public let baseOpacity: Double

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        props: NvLottieProps,
        assetData: Data?,
        baseOpacity: Double
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.props = props
        self.assetData = assetData
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
    }
}

/// Thin SwiftUI `NvSwiftUIOverlayComponent` Scene Adapter realizing `nv.lottie`
/// (`NvLottieTables.Lottie.key`) by decoding `(props, assetData)` from runtime tables and
/// delegating rendering directly to `NvLottie` (routing `onComplete` back to `NvSurfaceController`).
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
        let data: Data? = props.assetId != 0
            ? tables.flatResource(props.assetId, kind: NvLottieTables.Lottie.assetResourceKind).map { Data($0) }
            : nil
        let payload = NvLottieOverlayDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            props: props,
            assetData: data,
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
        let ok = bytes.withUnsafeBytes { raw -> Bool in
            guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
            return nv_apple_lottie_header_info(ptr, raw.count, nil, nil, nil, &inF, &outF)
        }
        guard ok else { return }
        let segStart = props.startFrame >= 0 ? min(max(props.startFrame, inF), outF) : inF
        let segEnd = props.endFrame >= 0 ? min(max(props.endFrame, inF), outF) : outF
        let frame: Float
        if props.isReducedMotion {
            frame = props.reducedMotionFrame >= 0 ? min(max(props.reducedMotionFrame, segStart), segEnd) : segStart
        } else if props.hasScrub {
            frame = segStart + min(max(props.progress, 0.0), 1.0) * max(segEnd - segStart, 0.0)
        } else {
            frame = segStart
        }
        context.withCGContext { cg in
            bytes.withUnsafeBytes { raw in
                guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return }
                _ = nv_apple_cg_lottie_render_frame(cg, rect, ptr, raw.count, frame, props.fit.rawValue)
            }
        }
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvLottieOverlayDescriptor.self) else {
            return AnyView(EmptyView())
        }
        let nodeId = desc.id.raw
        let onComplete: @MainActor @Sendable () -> Void = { [weak controller] in
            guard let controller else { return }
            controller.dispatchEvent(NvEvent(
                surfaceId: controller.surfaceId,
                nodeId: nodeId,
                timestampUs: NvEvent.nowUs(),
                kind: .tableEvent,
                payload: .tableWords(
                    table: NvLottieTables.Lottie.key,
                    event: NvLottieTables.Lottie.Event.complete.rawValue
                )
            ))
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
                    baseOpacity: desc.baseOpacity,
                    onComplete: onComplete
                )
                .allowsHitTesting(false)
            }
            .allowsHitTesting(false)
        )
    }
}
