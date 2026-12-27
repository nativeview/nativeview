//! `SharedTransition` sparse table (`nv.shared_transition`) shared across SSR, live Web DOM,
//! router `Hero`, and native iOS 18+ / Android zoom transitions.

use nativeview_store::{NvTable, Str, WordEnum};

/// Shared-element transition presentation mode (`nv.shared_transition.mode`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum HeroTransitionMode {
    /// Use platform-native shared-element / zoom transitions when supported by the host
    /// (Web CSS View Transitions, iOS 18+ UIKit/SwiftUI zoom, Android Views/Compose shared-element
    /// + predictive back), falling back automatically to the cross-platform spring solver elsewhere.
    #[default]
    Native = 0,
    /// Always use the engine's cross-platform spring shared-element solver; disable native OS zoom
    /// presentation and CSS `view-transition-name` emission.
    CrossPlatform = 1,
}

/// Role of a node participating in a shared-element transition (`nv.shared_transition.role`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SharedTransitionRole {
    /// Shared-element participant (thumbnail or detail hero element; emits `view-transition-name`
    /// on Web and marks the source/target geometry on native hosts).
    #[default]
    Element = 0,
    /// Presented destination container whose entry/dismiss zooms from the matching `tag` source
    /// element on native hosts (iOS 18+ `UIViewController.preferredTransition = .zoom` / SwiftUI
    /// `.navigationTransition(.zoom)` and Android Views/Compose shared-element + predictive back).
    ZoomDestination = 1,
    /// Presented modal sheet container whose entry/dismiss morphs from/to the matching `tag`
    /// docked source element on native hosts advertising `NV_HOST_CAP_NATIVE_DOCKED_SHEET`
    /// (iOS UIKit/SwiftUI `UISheetPresentationController` + runtime-probed
    /// `_UISheetAnimationController`).
    SheetDestination = 2,
}

/// Cross-platform shared-element transition descriptor (`nv.shared_transition`).
///
/// Sparse: only nodes participating in a shared-element or native zoom transition allocate a row.
#[derive(NvTable)]
#[nv_table(name = "nv.shared_transition", storage = "sparse", flags = "publish")]
pub struct SharedTransition {
    /// Author shared-element identifier matching source and destination nodes across routes or documents.
    #[effect(paint)]
    pub tag: Str,
    /// Native-by-default vs cross-platform opt-out transition presentation mode.
    #[effect(paint)]
    pub mode: HeroTransitionMode,
    /// Whether this node is an individual shared element or a zoom-presented destination container.
    #[effect(paint)]
    pub role: SharedTransitionRole,
    /// Keep a destination presented until the app has approved a request to leave.
    #[effect(paint)]
    pub prevent_dismiss: bool,
}

const _: () = assert!(SharedTransition::DESC.words() == 3);
