import CNveAbi
import Foundation
import NveHost
import NveHostAbi

#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#elseif os(watchOS)
import WatchKit
#endif

#if os(iOS)
@MainActor
private final class IosHapticGenerators {
    private let light = UIImpactFeedbackGenerator(style: .light)
    private let medium = UIImpactFeedbackGenerator(style: .medium)
    private let heavy = UIImpactFeedbackGenerator(style: .heavy)
    private let soft = UIImpactFeedbackGenerator(style: .soft)
    private let rigid = UIImpactFeedbackGenerator(style: .rigid)
    private let notification = UINotificationFeedbackGenerator()
    private let selection = UISelectionFeedbackGenerator()

    init() {
        light.prepare()
        medium.prepare()
        heavy.prepare()
        soft.prepare()
        rigid.prepare()
        notification.prepare()
        selection.prepare()
    }

    func impact(_ style: ImpactStyle) {
        let gen: UIImpactFeedbackGenerator
        switch style {
        case .light: gen = light
        case .medium: gen = medium
        case .heavy: gen = heavy
        case .soft: gen = soft
        case .rigid: gen = rigid
        }
        gen.impactOccurred()
        gen.prepare()
    }

    func notify(_ kind: NotificationHaptic) {
        let uiKind: UINotificationFeedbackGenerator.FeedbackType
        switch kind {
        case .success: uiKind = .success
        case .warning: uiKind = .warning
        case .error: uiKind = .error
        }
        notification.notificationOccurred(uiKind)
        notification.prepare()
    }

    func select() {
        selection.selectionChanged()
        selection.prepare()
    }
}
#endif

/// Native Apple Direct-FFI haptics leaf (`NSHapticFeedbackManager` / `UIFeedbackGenerator`).
public final class AppleHapticsHost: HybridHapticsHost, @unchecked Sendable {
    #if os(iOS)
    @MainActor
    private var generators: IosHapticGenerators?

    @MainActor
    private func ensureGenerators() -> IosHapticGenerators {
        if let existing = generators { return existing }
        let created = IosHapticGenerators()
        generators = created
        return created
    }
    #endif

    public init() {}

    public func impact(surface _: NveSurfaceToken, style: ImpactStyle) throws {
        #if os(macOS)
        let pattern: NSHapticFeedbackManager.FeedbackPattern
        switch style {
        case .light, .soft: pattern = .alignment
        case .medium: pattern = .generic
        case .heavy, .rigid: pattern = .levelChange
        }
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                NSHapticFeedbackManager.defaultPerformer.perform(pattern, performanceTime: .now)
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    NSHapticFeedbackManager.defaultPerformer.perform(pattern, performanceTime: .now)
                }
            }
        }
        #elseif os(iOS)
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                ensureGenerators().impact(style)
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.ensureGenerators().impact(style)
                }
            }
        }
        #elseif os(watchOS)
        let wk: WKHapticType = (style == .heavy || style == .rigid) ? .directionUp : .click
        WKInterfaceDevice.current().play(wk)
        #else
        _ = style
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func notification(surface _: NveSurfaceToken, kind: NotificationHaptic) throws {
        #if os(macOS)
        let pattern: NSHapticFeedbackManager.FeedbackPattern = (kind == .error) ? .levelChange : .generic
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                NSHapticFeedbackManager.defaultPerformer.perform(pattern, performanceTime: .now)
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    NSHapticFeedbackManager.defaultPerformer.perform(pattern, performanceTime: .now)
                }
            }
        }
        #elseif os(iOS)
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                ensureGenerators().notify(kind)
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.ensureGenerators().notify(kind)
                }
            }
        }
        #elseif os(watchOS)
        let wk: WKHapticType
        switch kind {
        case .success: wk = .success
        case .warning: wk = .notification
        case .error: wk = .failure
        }
        WKInterfaceDevice.current().play(wk)
        #else
        _ = kind
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func selection(surface _: NveSurfaceToken) throws {
        #if os(macOS)
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .now)
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .now)
                }
            }
        }
        #elseif os(iOS)
        if Thread.isMainThread {
            MainActor.assumeIsolated {
                ensureGenerators().select()
            }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.ensureGenerators().select()
                }
            }
        }
        #elseif os(watchOS)
        WKInterfaceDevice.current().play(.click)
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }
}
