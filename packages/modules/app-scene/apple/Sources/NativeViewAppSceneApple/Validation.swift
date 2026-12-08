import AppSceneHybridAbi
import NativeViewHost

/// Single-source ingress validation for `NvAppSceneAppleHost` using generated
/// `APP_SCENE_SURFACE_POLICY` caps from `AppSceneHybridAbi` (`nv/app_scene/policy.h`).
internal enum AppSceneValidation {
    private static let validWindowFlagsMask: UInt32 = 0x1FF

    static func containsControlChar(_ text: String) -> Bool {
        text.utf8.contains { $0 < 0x20 || $0 == 0x7F }
    }

    static func validateTitle(_ title: String) throws {
        let maxTitle = Int(nv_app_scene_max_window_title_bytes())
        if title.utf8.count > maxTitle || title.contains("\0") {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    static func validateBadge(_ label: String?) throws {
        guard let label else { return }
        let maxBadge = Int(nv_app_scene_max_app_badge_bytes())
        if label.utf8.count > maxBadge || containsControlChar(label) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    static func validateSize(_ size: Size2f) throws {
        if !size.width.isFinite || !size.height.isFinite || size.width <= 0 || size.height <= 0 {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    static func validateRect(_ rect: ScreenRect, requirePositive: Bool) throws {
        if !rect.x.isFinite || !rect.y.isFinite || !rect.width.isFinite || !rect.height.isFinite {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if requirePositive {
            if rect.width <= 0 || rect.height <= 0 {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        } else if rect.width < 0 || rect.height < 0 {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    static func validateFlyoutAnchor(
        kind: FlyoutAnchorKind,
        anchorId: UInt32,
        parentSurfaceId: UInt32,
        anchorRect: ScreenRect?,
        isReanchor: Bool
    ) throws {
        if let anchorRect {
            try validateRect(anchorRect, requirePositive: false)
        }
        switch kind {
        case .none:
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        case .statusItem:
            if anchorId == 0 {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        case .surfaceRect:
            let refId = isReanchor ? anchorId : parentSurfaceId
            if refId == 0 || anchorRect == nil {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        case .screenRect:
            if anchorRect == nil {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        }
    }

    static func validateOpenSpec(_ spec: SurfaceOpenSpec) throws {
        let maxKey = Int(nv_app_scene_max_surface_key_bytes())
        if spec.surfaceKey.isEmpty || spec.surfaceKey.utf8.count > maxKey || containsControlChar(spec.surfaceKey) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try validateTitle(spec.title)
        if (spec.flags & ~validWindowFlagsMask) != 0 {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if spec.initialProps.count > Int(nv_app_scene_max_initial_props_bytes()) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try validateRect(spec.initialBounds, requirePositive: true)
        if let minSize = spec.minSize {
            try validateSize(minSize)
        }
        if let maxSize = spec.maxSize {
            try validateSize(maxSize)
        }
        if let minSize = spec.minSize, let maxSize = spec.maxSize,
           minSize.width > maxSize.width || minSize.height > maxSize.height {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let anchorRect = spec.anchorRect {
            try validateRect(anchorRect, requirePositive: false)
        }
        if spec.role == .sheet && spec.parentSurfaceId == 0 {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if spec.role == .anchoredFlyout {
            try validateFlyoutAnchor(
                kind: spec.anchorKind,
                anchorId: spec.anchorId,
                parentSurfaceId: spec.parentSurfaceId,
                anchorRect: spec.anchorRect,
                isReanchor: false
            )
        }
    }

    static func validateReanchorSpec(_ spec: FlyoutReanchorSpec) throws {
        guard spec.surfaceId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try validateFlyoutAnchor(
            kind: spec.anchorKind,
            anchorId: spec.anchorId,
            parentSurfaceId: 0,
            anchorRect: spec.anchorRect,
            isReanchor: true
        )
    }
}
