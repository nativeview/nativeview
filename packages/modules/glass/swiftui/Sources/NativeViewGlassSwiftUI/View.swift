import CoreGraphics
import Foundation
import NativeViewGlassApple
import NativeViewGlassAppleCore
import NativeViewHost
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Standalone SwiftUI Liquid Glass container (`NvGlass`) backed by native SwiftUI `.glassEffect` /
/// `GlassEffectContainer` on OS 26+ and `NvAppleGlassSurfaceView` (`NSVisualEffectView` /
/// `UIVisualEffectView` + tint + specular rim) on earlier OS releases.
///
/// Requires zero `NvSurfaceController` or Rust scene host.
public struct NvGlass<Content: View>: View {
    public let props: NvGlassProps
    public let cornerRadius: CGFloat
    public let continuousCorners: Bool
    public let baseOpacity: Double
    private let content: Content

    /// Creates a glass surface or container from a prebuilt `NvGlassProps`.
    public init(
        props: NvGlassProps,
        cornerRadius: CGFloat = 16,
        continuousCorners: Bool = false,
        baseOpacity: Double = 1.0,
        @ViewBuilder content: () -> Content
    ) {
        self.props = props
        let resolvedRadius: CGFloat = (props.cornerRadiusOverride.isFinite && props.cornerRadiusOverride >= 0)
            ? CGFloat(props.cornerRadiusOverride)
            : (cornerRadius.isFinite && cornerRadius > 0 ? cornerRadius : 0)
        self.cornerRadius = resolvedRadius
        self.continuousCorners = continuousCorners || props.forcesContinuousCorners
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
        self.content = content()
    }

    /// Creates a glass surface or container with ergonomic typed glass parameters.
    public init(
        variant: NvGlassVariant = .regular,
        tint: Rgba? = nil,
        cornerRadius: CGFloat = 16,
        continuousCorners: Bool = true,
        refraction: Float = -1.0,
        specular: Float = -1.0,
        interactive: Bool = false,
        mergeGroup: UInt32 = 0,
        mergeSpacing: CGFloat = CGFloat(NvGlassPolicy.glassDefaultMergeSpacingPx),
        baseOpacity: Double = 1.0,
        @ViewBuilder content: () -> Content
    ) {
        var flags: UInt32 = 0
        if interactive { flags |= UInt32(NvGlassPolicy.glassFlagInteractive) }
        if continuousCorners { flags |= UInt32(NvGlassPolicy.glassFlagContinuousCorners) }
        self.init(
            props: NvGlassProps(
                variant: variant,
                flags: flags,
                tint: tint,
                refraction: refraction,
                specular: specular,
                cornerRadiusOverride: Float(cornerRadius),
                mergeGroup: mergeGroup,
                mergeSpacing: NvGlassVariant.sanitizeSpacing(Float(mergeSpacing))
            ),
            cornerRadius: cornerRadius,
            continuousCorners: continuousCorners,
            baseOpacity: baseOpacity,
            content: content
        )
    }

    public var body: some View {
        #if !os(visionOS) && compiler(>=6.2)
        if #available(macOS 26.0, iOS 26.0, tvOS 26.0, watchOS 26.0, *) {
            NvNativeSwiftUIGlassBody(
                props: props,
                cornerRadius: cornerRadius,
                continuousCorners: continuousCorners,
                baseOpacity: baseOpacity,
                content: content
            )
        } else {
            fallbackBody
        }
        #else
        fallbackBody
        #endif
    }

    @ViewBuilder
    private var fallbackBody: some View {
        if props.variant == .container {
            content.opacity(baseOpacity)
        } else {
            content
                .background(
                    NvGlassFallbackBackdrop(
                        props: props,
                        cornerRadius: cornerRadius,
                        continuousCorners: continuousCorners,
                        baseOpacity: baseOpacity
                    )
                )
        }
    }
}

public extension NvGlass where Content == EmptyView {
    /// Creates a standalone glass surface with no child content (used for backdrop plates and scene overlays).
    init(
        props: NvGlassProps,
        cornerRadius: CGFloat = 16,
        continuousCorners: Bool = false,
        baseOpacity: Double = 1.0
    ) {
        self.init(
            props: props,
            cornerRadius: cornerRadius,
            continuousCorners: continuousCorners,
            baseOpacity: baseOpacity
        ) {
            EmptyView()
        }
    }

    /// Creates a standalone glass surface with ergonomic typed parameters and no child content.
    init(
        variant: NvGlassVariant = .regular,
        tint: Rgba? = nil,
        cornerRadius: CGFloat = 16,
        continuousCorners: Bool = true,
        refraction: Float = -1.0,
        specular: Float = -1.0,
        interactive: Bool = false,
        mergeGroup: UInt32 = 0,
        mergeSpacing: CGFloat = CGFloat(NvGlassPolicy.glassDefaultMergeSpacingPx),
        baseOpacity: Double = 1.0
    ) {
        self.init(
            variant: variant,
            tint: tint,
            cornerRadius: cornerRadius,
            continuousCorners: continuousCorners,
            refraction: refraction,
            specular: specular,
            interactive: interactive,
            mergeGroup: mergeGroup,
            mergeSpacing: mergeSpacing,
            baseOpacity: baseOpacity
        ) {
            EmptyView()
        }
    }
}

/// SwiftUI `ViewModifier` applying standalone `NvGlass` styling to any view.
public struct NvGlassModifier: ViewModifier {
    public let props: NvGlassProps
    public let cornerRadius: CGFloat
    public let continuousCorners: Bool
    public let baseOpacity: Double

    public init(
        props: NvGlassProps,
        cornerRadius: CGFloat = 16,
        continuousCorners: Bool = false,
        baseOpacity: Double = 1.0
    ) {
        self.props = props
        self.cornerRadius = cornerRadius
        self.continuousCorners = continuousCorners
        self.baseOpacity = baseOpacity
    }

    public func body(content: Content) -> some View {
        NvGlass(
            props: props,
            cornerRadius: cornerRadius,
            continuousCorners: continuousCorners,
            baseOpacity: baseOpacity
        ) {
            content
        }
    }
}

public extension View {
    /// Applies a standalone Liquid Glass material behind this view without requiring `NvSurfaceController`.
    func nvGlass(
        variant: NvGlassVariant = .regular,
        tint: Rgba? = nil,
        cornerRadius: CGFloat = 16,
        continuousCorners: Bool = true,
        refraction: Float = -1.0,
        specular: Float = -1.0,
        interactive: Bool = false,
        mergeGroup: UInt32 = 0,
        mergeSpacing: CGFloat = CGFloat(NvGlassPolicy.glassDefaultMergeSpacingPx),
        baseOpacity: Double = 1.0
    ) -> some View {
        var flags: UInt32 = 0
        if interactive { flags |= UInt32(NvGlassPolicy.glassFlagInteractive) }
        if continuousCorners { flags |= UInt32(NvGlassPolicy.glassFlagContinuousCorners) }
        let props = NvGlassProps(
            variant: variant,
            flags: flags,
            tint: tint,
            refraction: refraction,
            specular: specular,
            cornerRadiusOverride: Float(cornerRadius),
            mergeGroup: mergeGroup,
            mergeSpacing: NvGlassVariant.sanitizeSpacing(Float(mergeSpacing))
        )
        return modifier(
            NvGlassModifier(
                props: props,
                cornerRadius: cornerRadius,
                continuousCorners: continuousCorners,
                baseOpacity: baseOpacity
            )
        )
    }

    /// Applies a standalone Liquid Glass material using prebuilt `NvGlassProps`.
    func nvGlass(
        props: NvGlassProps,
        cornerRadius: CGFloat = 16,
        continuousCorners: Bool = false,
        baseOpacity: Double = 1.0
    ) -> some View {
        modifier(
            NvGlassModifier(
                props: props,
                cornerRadius: cornerRadius,
                continuousCorners: continuousCorners,
                baseOpacity: baseOpacity
            )
        )
    }
}

private func nvGlassSwiftUIColor(_ tint: Rgba) -> Color? {
    guard tint.a > 0 else { return nil }
    return Color(
        .sRGB,
        red: Double(tint.r) / 255.0,
        green: Double(tint.g) / 255.0,
        blue: Double(tint.b) / 255.0,
        opacity: Double(tint.a) / 255.0
    )
}

#if !os(visionOS) && compiler(>=6.2)
@available(macOS 26.0, iOS 26.0, tvOS 26.0, watchOS 26.0, *)
private struct NvNativeSwiftUIGlassBody<Content: View>: View {
    let props: NvGlassProps
    let cornerRadius: CGFloat
    let continuousCorners: Bool
    let baseOpacity: Double
    let content: Content

    private var resolvedGlass: SwiftUI.Glass {
        var g: SwiftUI.Glass = (props.variant == .clear) ? .clear : .regular
        if let tint = props.tint, let c = nvGlassSwiftUIColor(tint) {
            g = g.tint(c)
        } else if props.variant == .tinted {
            g = g.tint(Color(.sRGB, red: 0.945, green: 0.961, blue: 0.976, opacity: 0.25))
        }
        if props.isInteractive {
            g = g.interactive()
        }
        return g
    }

    var body: some View {
        let style: RoundedCornerStyle = continuousCorners ? .continuous : .circular
        if props.variant == .container {
            GlassEffectContainer(spacing: props.mergeSpacing) {
                content
            }
            .opacity(baseOpacity)
        } else {
            content
                .glassEffect(
                    resolvedGlass,
                    in: RoundedRectangle(cornerRadius: cornerRadius, style: style)
                )
                .opacity(baseOpacity)
        }
    }
}
#endif

#if os(macOS)
private struct NvGlassFallbackBackdrop: NSViewRepresentable {
    let props: NvGlassProps
    let cornerRadius: CGFloat
    let continuousCorners: Bool
    let baseOpacity: Double

    func makeNSView(context: Context) -> NvAppleGlassSurfaceView {
        let view = NvAppleGlassSurfaceView(frame: .zero, isContainer: props.variant == .container)
        apply(to: view)
        return view
    }

    func updateNSView(_ view: NvAppleGlassSurfaceView, context: Context) {
        apply(to: view)
    }

    private func apply(to view: NvAppleGlassSurfaceView) {
        view.applyGlassVariantRaw(
            props.variant.rawValue,
            flags: props.flags,
            hasTint: props.tint != nil,
            tintRgba: props.tint?.packed ?? 0,
            refraction: props.refraction,
            specular: props.specular,
            mergeSpacing: props.mergeSpacing,
            baseOpacity: Float(baseOpacity),
            visible: baseOpacity > 0.001,
            cornerRadius: cornerRadius,
            continuousCorners: continuousCorners
        )
    }
}
#elseif canImport(UIKit) && !os(watchOS)
private struct NvGlassFallbackBackdrop: UIViewRepresentable {
    let props: NvGlassProps
    let cornerRadius: CGFloat
    let continuousCorners: Bool
    let baseOpacity: Double

    func makeUIView(context: Context) -> NvAppleGlassSurfaceView {
        let view = NvAppleGlassSurfaceView(frame: .zero, isContainer: props.variant == .container)
        apply(to: view)
        return view
    }

    func updateUIView(_ view: NvAppleGlassSurfaceView, context: Context) {
        apply(to: view)
    }

    private func apply(to view: NvAppleGlassSurfaceView) {
        view.applyGlassVariantRaw(
            props.variant.rawValue,
            flags: props.flags,
            hasTint: props.tint != nil,
            tintRgba: props.tint?.packed ?? 0,
            refraction: props.refraction,
            specular: props.specular,
            mergeSpacing: props.mergeSpacing,
            baseOpacity: Float(baseOpacity),
            visible: baseOpacity > 0.001,
            cornerRadius: cornerRadius,
            continuousCorners: continuousCorners
        )
    }
}
#else
private struct NvGlassFallbackBackdrop: View {
    let props: NvGlassProps
    let cornerRadius: CGFloat
    let continuousCorners: Bool
    let baseOpacity: Double

    var body: some View {
        let style: RoundedCornerStyle = continuousCorners ? .continuous : .circular
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: style)
        let washAlpha: Double = switch props.variant {
        case .clear: 0.10
        case .regular: 0.22
        case .tinted: 0.34
        case .container: 0.0
        }
        ZStack {
            shape.fill(Color(.sRGB, red: 0.96, green: 0.98, blue: 1.0, opacity: washAlpha))
            if let tint = props.tint, let c = nvGlassSwiftUIColor(tint) {
                shape.fill(c)
            }
            shape.stroke(
                LinearGradient(
                    stops: [
                        .init(color: Color.white.opacity(0.68), location: 0.0),
                        .init(color: Color.white.opacity(0.14), location: 0.48),
                        .init(color: Color.white.opacity(0.42), location: 1.0),
                    ],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                ),
                lineWidth: 1.25
            )
        }
        .opacity(baseOpacity)
    }
}
#endif
