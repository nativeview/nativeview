import CNvAbi
import CoreGraphics
import Foundation
import NativeViewBlurApple
import NativeViewBlurSwiftUI
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewSwiftUI

/// In-memory scene backing `NvSceneCanvasView` + `NvBlurOverlayComponent` without requiring an
/// external `libnv_runtime` dynamic library.
final class SceneState: SceneSurface, @unchecked Sendable {
    func rebuild(config: BlurShowcaseConfig, stageSize: CGSize) {
        withLock {
            clearNodes()
            nextFrame()

            let width = max(240, stageSize.width)
            let height = max(200, stageSize.height)
            let sx = width / ShowcaseBackdrop.stageSize.width
            let sy = height / ShowcaseBackdrop.stageSize.height

            let root = addNode(parent: .null, rect: CGRect(x: 0, y: 0, width: width, height: height))
            visual(root) { w in
                Self.put(&w, NvTables.Visual.background, ShowcaseBackdrop.stageBackgroundRgba)
                Self.put(&w, NvTables.Visual.overflowX, UInt32(NV_OVERFLOW_HIDDEN))
                Self.put(&w, NvTables.Visual.overflowY, UInt32(NV_OVERFLOW_HIDDEN))
            }

            var rootChildren: [NodeId] = []
            for shape in ShowcaseBackdrop.shapes {
                let scaled = CGRect(
                    x: shape.frame.minX * sx,
                    y: shape.frame.minY * sy,
                    width: shape.frame.width * sx,
                    height: shape.frame.height * sy
                )
                let node = addNode(parent: root, rect: scaled)
                let scaledRadius = Float(shape.radius * min(sx, sy))
                visual(node) { w in
                    Self.put(&w, NvTables.Visual.background, shape.color)
                    Self.put(&w, NvTables.Visual.borderRadius, scaledRadius.bitPattern)
                }
                rootChildren.append(node)
            }

            let cardW = width < 460 ? min(max(220, width - 24), 340) : min(max(260, width * 0.62), 420)
            let cardH = min(max(148, height * 0.74), 184)
            let cardRect = CGRect(
                x: (width - cardW) * 0.5,
                y: (height - cardH) * 0.5,
                width: cardW,
                height: cardH
            )
            let blurNode = addNode(parent: root, rect: cardRect)
            let props = config.sanitizedProps
            visual(blurNode) { w in
                Self.put(&w, NvTables.Visual.borderRadius, Float(config.clampedCornerRadius(in: cardRect.size)).bitPattern)
                Self.put(&w, NvTables.Visual.cornerCurve, config.cornerCurve.wireValue.rawValue)
                Self.put(&w, NvTables.Visual.borderWidth, Float(1.25).bitPattern)
                Self.put(&w, NvTables.Visual.borderColor, Rgba.pack(255, 255, 255, 110))
            }
            edit(
                NvBlurTables.BlurSurface.key,
                words: NvBlurTables.BlurSurface.words,
                sparse: true,
                defaults: NvBlurTables.BlurSurface.defaults,
                blurNode,
                primary: true
            ) { w in
                Self.put(&w, NvBlurTables.BlurSurface.material, props.material.rawValue)
                Self.put(&w, NvBlurTables.BlurSurface.intensity, props.intensity.bitPattern)
                if let tint = props.tint {
                    Self.put(&w, NvBlurTables.BlurSurface.tint, tint.packed)
                } else {
                    let f = NvBlurTables.BlurSurface.tint
                    w[Int(f.word)] &= ~(UInt32(1) << f.shift)
                    w[Int(f.valWord)] = 0
                }
            }

            let titleText = "\(ShowcaseMaterials.label(for: props.material)) Material"
            let pct = Int((props.intensity * 100.0).rounded())
            let pxStr = String(format: "%.1f", config.effectiveBlurPx)
            let readoutText = "Blur ~\(pxStr)px  •  Intensity \(pct)%  •  Tint: \(config.tint.label)  •  \(config.cornerCurve.label)"
            #if canImport(AppKit)
            let noteText = "Foreground typography renders crisp above NSVisualEffectView."
            #elseif canImport(UIKit)
            let noteText = "Foreground typography renders crisp above UIVisualEffectView."
            #else
            let noteText = "Foreground typography renders crisp above native blur."
            #endif

            let titleNode = addTextNode(
                parent: blurNode,
                rect: CGRect(x: cardRect.minX + 20, y: cardRect.minY + 18, width: cardW - 40, height: 28),
                text: titleText,
                fontSize: 18,
                weight: 600,
                color: Rgba.pack(248, 250, 252, 255)
            )
            let readoutNode = addTextNode(
                parent: blurNode,
                rect: CGRect(x: cardRect.minX + 20, y: cardRect.minY + 52, width: cardW - 40, height: 44),
                text: readoutText,
                fontSize: 12.5,
                weight: 500,
                color: Rgba.pack(226, 232, 240, 240)
            )
            let noteNode = addTextNode(
                parent: blurNode,
                rect: CGRect(x: cardRect.minX + 20, y: cardRect.minY + 102, width: cardW - 40, height: 42),
                text: noteText,
                fontSize: 12,
                weight: 400,
                color: Rgba.pack(241, 245, 249, 220)
            )
            setChildren(blurNode, [titleNode, readoutNode, noteNode])

            rootChildren.append(blurNode)
            setChildren(root, rootChildren)
        }
    }

    private func addTextNode(
        parent: NodeId,
        rect: CGRect,
        text: String,
        fontSize: Float,
        weight: UInt32,
        color: UInt32
    ) -> NodeId {
        let node = addNode(parent: parent, rect: rect)
        let span = intern(text)
        edit(
            NvTables.Text.key,
            words: NvTables.Text.words,
            sparse: !NvTables.Text.dense,
            defaults: NvTables.Text.defaults,
            node
        ) { w in
            Self.putStr(&w, NvTables.Text.text, span)
        }
        edit(
            NvTables.Typography.key,
            words: NvTables.Typography.words,
            sparse: !NvTables.Typography.dense,
            defaults: NvTables.Typography.defaults,
            node
        ) { w in
            Self.put(&w, NvTables.Typography.fontSize, fontSize.bitPattern)
            Self.put(&w, NvTables.Typography.fontWeight, weight)
            Self.put(&w, NvTables.Typography.color, color)
            var explicitMask: UInt32 = 0
            for f in [NvTables.Typography.fontSize, NvTables.Typography.fontWeight, NvTables.Typography.color] {
                explicitMask |= UInt32(1) << UInt32(f.explicitBit)
            }
            w[0] |= explicitMask
        }
        return node
    }
}

/// Bridges `BlurShowcaseConfig` updates directly into a live `NvSurfaceController` registered with
/// `NvBlurOverlayComponent`, so `NvSceneCanvasView` mounts real `NSVisualEffectView` (macOS) or
/// `UIVisualEffectView` (iOS) surfaces.
@MainActor
public final class BlurShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let overlayComponent: NvBlurOverlayComponent
    internal let state: SceneState
    private var lastSize: CGSize = ShowcaseBackdrop.stageSize

    public init(initialConfig: BlurShowcaseConfig = BlurShowcaseConfig()) throws {
        let state = SceneState()
        self.state = state
        self.overlayComponent = NvBlurOverlayComponent()
        self.state.rebuild(config: initialConfig, stageSize: ShowcaseBackdrop.stageSize)
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry(overlays: [overlayComponent]))
        self.controller.store.sync()
    }

    public func update(config: BlurShowcaseConfig, stageSize: CGSize? = nil) {
        lastSize.adopt(stageSize)
        state.rebuild(config: config, stageSize: lastSize)
        controller.store.sync()
    }

    /// Current live `NvBlurSurfaceDescriptor` emitted by `NvBlurOverlayComponent`.
    public var currentDescriptor: NvBlurSurfaceDescriptor? {
        controller.store.blurSurfaces().first
    }
}
