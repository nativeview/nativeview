//! Composable, trait-driven presentation policies ([`PresentationMode`], [`PresentationPolicy`])
//! controlling whether interactive controls render custom design-system chrome, a custom trigger
//! paired with an OS-native popup/picker, or a full OS-native leaf control.
//!
//! Policies evaluate against live [`nativeview_interop::traits`] (`PlatformOs`, `HostToolkit`,
//! `SizeClass`, `PointerKind`, `DeviceFormFactor`) using last-matching-rule-wins semantics (just
//! like CSS media queries), with zero heap allocations.

use nativeview_interop::traits::{
    use_trait, DeviceFormFactor, HostToolkit, PlatformOs, PointerKind, RealizedTables, SizeClass,
    TraitEnvironment,
};
use nativeview_abi::{Key64, NV_HOST_CAP_NATIVE_OVERLAY};
use nativeview_reactive::{create_effect, provide_context, try_use_context, untrack, LocalSignal};
use nativeview_tables::tables::OverlayPresentation;
use nativeview_view::{component, AnyView, Prop, View};

/// How a control renders its trigger and popup/picker chrome.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PresentationMode {
    /// Custom trigger and custom popup rendered identically by the design system on every host.
    #[default]
    Custom = 0,
    /// Custom styled trigger that opens the OS-native popup, menu, or picker on activation
    /// (falls back to [`Self::Custom`] on hosts without a native popup presenter).
    NativePopup = 1,
    /// Full OS-native leaf widget for both trigger and popup (falls back to [`Self::NativePopup`]
    /// or [`Self::Custom`] when the active host or control has no native leaf).
    Native = 2,
}

/// Capabilities supported by a given control on the active host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PresentationCaps {
    /// Whether the control has a full OS-native leaf widget on the current host.
    pub native_leaf: bool,
    /// Whether the control can present an OS-native popup/picker from a custom trigger.
    pub native_popup: bool,
}

impl PresentationCaps {
    /// Custom-only control (no native leaf or native popup presenter).
    pub const CUSTOM_ONLY: Self = Self {
        native_leaf: false,
        native_popup: false,
    };

    /// Control supporting all three modes (`Custom`, `NativePopup`, `Native`).
    pub const ALL: Self = Self {
        native_leaf: true,
        native_popup: true,
    };

    /// What the active host presents natively for a control whose OS-native leaf is the host key
    /// `leaf` and whose OS-native popup is the host key `popup` (`None`: the control has none).
    ///
    /// Each counts only when the host listed its key in `NV_EVENT_WINDOW_HOST_ENVIRONMENT`
    /// ([`RealizedTables`]): a host without it, or one that reported nothing (headless, SSR, not
    /// yet attached), gets the control's own drawing. Reactive: subscribes to [`RealizedTables`].
    pub fn declared_by_host(leaf: Option<Key64>, popup: Option<Key64>) -> Self {
        if leaf.is_none() && popup.is_none() {
            return Self::CUSTOM_ONLY;
        }
        let realized = use_trait::<RealizedTables>();
        let declared = |key: Option<Key64>| key.is_some_and(|k| realized.realizes(k.0) == Some(true));
        Self {
            native_leaf: declared(leaf),
            native_popup: declared(popup),
        }
    }
}

impl PresentationMode {
    /// Degrades `self` gracefully when the control or host lacks native support:
    /// `Native` -> `NativePopup` -> `Custom`.
    #[inline]
    pub const fn with_capabilities(self, caps: PresentationCaps) -> Self {
        match self {
            Self::Custom => Self::Custom,
            Self::NativePopup => {
                if caps.native_popup {
                    Self::NativePopup
                } else {
                    Self::Custom
                }
            }
            Self::Native => {
                if caps.native_leaf {
                    Self::Native
                } else if caps.native_popup {
                    Self::NativePopup
                } else {
                    Self::Custom
                }
            }
        }
    }
}

/// Predicate matching one or more ambient environment traits (all specified fields must match).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PresentationMatch {
    /// Optional operating system match.
    pub platform: Option<PlatformOs>,
    /// Optional rendering/host toolkit match.
    pub toolkit: Option<HostToolkit>,
    /// Optional horizontal viewport size-class match.
    pub size_class: Option<SizeClass>,
    /// Optional primary pointer-kind match.
    pub pointer: Option<PointerKind>,
    /// Optional device form-factor match.
    pub form_factor: Option<DeviceFormFactor>,
}

impl PresentationMatch {
    /// Empty predicate matching every environment.
    pub const ANY: Self = Self {
        platform: None,
        toolkit: None,
        size_class: None,
        pointer: None,
        form_factor: None,
    };

    /// Constrains this predicate to `platform`.
    #[inline]
    pub const fn platform(mut self, platform: PlatformOs) -> Self {
        self.platform = Some(platform);
        self
    }

    /// Constrains this predicate to `toolkit`.
    #[inline]
    pub const fn toolkit(mut self, toolkit: HostToolkit) -> Self {
        self.toolkit = Some(toolkit);
        self
    }

    /// Constrains this predicate to `size_class`.
    #[inline]
    pub const fn size_class(mut self, size_class: SizeClass) -> Self {
        self.size_class = Some(size_class);
        self
    }

    /// Constrains this predicate to `pointer`.
    #[inline]
    pub const fn pointer(mut self, pointer: PointerKind) -> Self {
        self.pointer = Some(pointer);
        self
    }

    /// Constrains this predicate to `form_factor`.
    #[inline]
    pub const fn form_factor(mut self, form_factor: DeviceFormFactor) -> Self {
        self.form_factor = Some(form_factor);
        self
    }

    /// Returns `true` when every constrained field matches `env`.
    #[inline]
    pub fn matches_env(&self, env: &TraitEnvironment) -> bool {
        if let Some(p) = self.platform
            && env.get::<PlatformOs>() != p
        {
            return false;
        }
        if let Some(t) = self.toolkit
            && env.get::<HostToolkit>() != t
        {
            return false;
        }
        if let Some(sc) = self.size_class
            && env.get::<SizeClass>() != sc
        {
            return false;
        }
        if let Some(ptr) = self.pointer
            && env.get::<PointerKind>() != ptr
        {
            return false;
        }
        if let Some(ff) = self.form_factor
            && env.get::<DeviceFormFactor>() != ff
        {
            return false;
        }
        true
    }
}

/// One conditional rule in a [`PresentationPolicy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PresentationRule {
    /// Environment predicate to test.
    pub when: PresentationMatch,
    /// Resulting presentation mode when [`Self::when`] matches.
    pub mode: PresentationMode,
}

/// Maximum inline rules stored in a zero-allocation [`PresentationPolicy`].
pub const MAX_PRESENTATION_RULES: usize = 12;

/// Zero-allocation, `Copy`, media-query-style presentation policy resolving to a
/// [`PresentationMode`] for the current platform, toolkit, size class, pointer kind, and form
/// factor.
///
/// Rules evaluate in declaration order with **last-matching-rule-wins** semantics (matching CSS
/// media queries).
///
/// # Examples
///
/// ```
/// use nativeview_primitives::{PresentationMode, PresentationPolicy};
///
/// let policy = PresentationPolicy::custom()
///     .on_ios(PresentationMode::Native)
///     .on_macos(PresentationMode::NativePopup)
///     .on_compact(PresentationMode::NativePopup);
/// assert_eq!(policy.default_mode(), PresentationMode::Custom);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PresentationPolicy {
    default: PresentationMode,
    rules: [Option<PresentationRule>; MAX_PRESENTATION_RULES],
    len: u8,
}

impl Default for PresentationPolicy {
    #[inline]
    fn default() -> Self {
        Self::ADAPTIVE
    }
}

impl PresentationPolicy {
    /// Always use [`PresentationMode::Custom`].
    pub const CUSTOM: Self = Self::fixed(PresentationMode::Custom);

    /// Always use [`PresentationMode::NativePopup`] (falling back to `Custom` where unsupported).
    pub const NATIVE_POPUP: Self = Self::fixed(PresentationMode::NativePopup);

    /// Always use [`PresentationMode::Native`] (falling back to `NativePopup` -> `Custom`).
    pub const NATIVE: Self = Self::fixed(PresentationMode::Native);

    /// Platform-adaptive preset (native-by-default on OS hosts):
    /// - Apple (iOS / iPadOS / macOS), Android, Windows, Linux -> `Native`
    /// - Web DOM / Skia toolkits, Headless -> `Custom`
    pub const ADAPTIVE: Self = Self::custom()
        .on_ios(PresentationMode::Native)
        .on_macos(PresentationMode::Native)
        .on_android(PresentationMode::Native)
        .on_windows(PresentationMode::Native)
        .on_linux(PresentationMode::Native)
        .on_web(PresentationMode::Custom)
        .on_skia(PresentationMode::Custom);

    /// Constructs a fixed policy with no conditional rules.
    #[inline]
    pub const fn fixed(default: PresentationMode) -> Self {
        Self {
            default,
            rules: [None; MAX_PRESENTATION_RULES],
            len: 0,
        }
    }

    /// Starts a policy defaulting to [`PresentationMode::Custom`].
    #[inline]
    pub const fn custom() -> Self {
        Self::CUSTOM
    }

    /// Starts a policy defaulting to [`PresentationMode::NativePopup`].
    #[inline]
    pub const fn native_popup() -> Self {
        Self::NATIVE_POPUP
    }

    /// Starts a policy defaulting to [`PresentationMode::Native`].
    #[inline]
    pub const fn native() -> Self {
        Self::NATIVE
    }

    /// Returns the fallback [`PresentationMode`] when no rule matches.
    #[inline]
    pub const fn default_mode(&self) -> PresentationMode {
        self.default
    }

    /// Returns the number of configured conditional rules.
    #[inline]
    pub const fn rule_count(&self) -> usize {
        self.len as usize
    }

    /// Appends a conditional rule (last matching rule wins). Silently ignores rules beyond
    /// [`MAX_PRESENTATION_RULES`].
    #[inline]
    pub const fn when(mut self, predicate: PresentationMatch, mode: PresentationMode) -> Self {
        let idx = self.len as usize;
        if idx < MAX_PRESENTATION_RULES {
            self.rules[idx] = Some(PresentationRule {
                when: predicate,
                mode,
            });
            self.len += 1;
        }
        self
    }

    /// Applies `mode` on iOS (`PlatformOs::Ios`).
    #[inline]
    pub const fn on_ios(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.platform(PlatformOs::Ios), mode)
    }

    /// Applies `mode` on macOS (`PlatformOs::MacOs`).
    #[inline]
    pub const fn on_macos(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.platform(PlatformOs::MacOs), mode)
    }

    /// Applies `mode` on Android (`PlatformOs::Android`).
    #[inline]
    pub const fn on_android(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.platform(PlatformOs::Android), mode)
    }

    /// Applies `mode` on Windows (`PlatformOs::Windows`).
    #[inline]
    pub const fn on_windows(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.platform(PlatformOs::Windows), mode)
    }

    /// Applies `mode` on Linux (`PlatformOs::Linux`).
    #[inline]
    pub const fn on_linux(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.platform(PlatformOs::Linux), mode)
    }

    /// Applies `mode` where the browser DOM renders (`HostToolkit::WebDom`), whatever OS the
    /// process runs on (a browser, or a server rendering HTML).
    #[inline]
    pub const fn on_web(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.toolkit(HostToolkit::WebDom), mode)
    }

    /// Applies `mode` on Skia (`HostToolkit::Skia`).
    #[inline]
    pub const fn on_skia(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.toolkit(HostToolkit::Skia), mode)
    }

    /// Applies `mode` on compact viewports (`SizeClass::Compact`).
    #[inline]
    pub const fn on_compact(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.size_class(SizeClass::Compact), mode)
    }

    /// Applies `mode` on medium viewports (`SizeClass::Medium`).
    #[inline]
    pub const fn on_medium(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.size_class(SizeClass::Medium), mode)
    }

    /// Applies `mode` on expanded viewports (`SizeClass::Expanded`).
    #[inline]
    pub const fn on_expanded(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.size_class(SizeClass::Expanded), mode)
    }

    /// Applies `mode` on touch/coarse-pointer devices (`PointerKind::Coarse`).
    #[inline]
    pub const fn on_touch(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.pointer(PointerKind::Coarse), mode)
    }

    /// Applies `mode` on mouse/fine-pointer devices (`PointerKind::Fine`).
    #[inline]
    pub const fn on_mouse(self, mode: PresentationMode) -> Self {
        self.when(PresentationMatch::ANY.pointer(PointerKind::Fine), mode)
    }

    /// Applies `mode` on phone form-factor devices (`DeviceFormFactor::Phone`).
    #[inline]
    pub const fn on_phone(self, mode: PresentationMode) -> Self {
        self.when(
            PresentationMatch::ANY.form_factor(DeviceFormFactor::Phone),
            mode,
        )
    }

    /// Applies `mode` on desktop form-factor devices (`DeviceFormFactor::Desktop`).
    #[inline]
    pub const fn on_desktop(self, mode: PresentationMode) -> Self {
        self.when(
            PresentationMatch::ANY.form_factor(DeviceFormFactor::Desktop),
            mode,
        )
    }

    /// Evaluates this policy against an explicit [`TraitEnvironment`].
    #[inline]
    pub fn resolve_in(&self, env: &TraitEnvironment) -> PresentationMode {
        let mut resolved = self.default;
        for rule in self.rules.iter().take(self.len as usize).flatten() {
            if rule.when.matches_env(env) {
                resolved = rule.mode;
            }
        }
        resolved
    }

    /// Evaluates this policy reactively against ambient traits, subscribing only to the trait
    /// dimensions actually referenced by configured rules (zero subscriptions for fixed policies).
    pub fn resolve_live(&self) -> PresentationMode {
        if self.len == 0 {
            return self.default;
        }
        let mut need_platform = false;
        let mut need_toolkit = false;
        let mut need_size_class = false;
        let mut need_pointer = false;
        let mut need_form_factor = false;
        for rule in self.rules.iter().take(self.len as usize).flatten() {
            need_platform |= rule.when.platform.is_some();
            need_toolkit |= rule.when.toolkit.is_some();
            need_size_class |= rule.when.size_class.is_some();
            need_pointer |= rule.when.pointer.is_some();
            need_form_factor |= rule.when.form_factor.is_some();
        }
        let platform = need_platform.then(use_trait::<PlatformOs>);
        let toolkit = need_toolkit.then(use_trait::<HostToolkit>);
        let size_class = need_size_class.then(use_trait::<SizeClass>);
        let pointer = need_pointer.then(use_trait::<PointerKind>);
        let form_factor = need_form_factor.then(use_trait::<DeviceFormFactor>);

        let mut resolved = self.default;
        for rule in self.rules.iter().take(self.len as usize).flatten() {
            let m = &rule.when;
            if m.platform.is_some() && m.platform != platform {
                continue;
            }
            if m.toolkit.is_some() && m.toolkit != toolkit {
                continue;
            }
            if m.size_class.is_some() && m.size_class != size_class {
                continue;
            }
            if m.pointer.is_some() && m.pointer != pointer {
                continue;
            }
            if m.form_factor.is_some() && m.form_factor != form_factor {
                continue;
            }
            resolved = rule.mode;
        }
        resolved
    }
}

impl From<PresentationMode> for PresentationPolicy {
    #[inline]
    fn from(mode: PresentationMode) -> Self {
        Self::fixed(mode)
    }
}

/// Provides a reactive [`PresentationPolicy`] to descendant controls.
#[component]
pub fn PresentationPolicyProvider(
    #[prop(default)] policy: Prop<PresentationPolicy>,
    children: AnyView,
) -> impl View {
    let reactive = policy.is_reactive();
    let initial = untrack(|| policy.get());
    let sig = LocalSignal::new(initial);
    provide_context(sig);
    if reactive {
        create_effect(move || {
            sig.set_if_changed(policy.get());
        });
    }
    children
}

/// Reads the nearest enclosing [`PresentationPolicy`] (or [`PresentationPolicy::ADAPTIVE`] if none).
#[inline]
pub fn use_presentation_policy() -> PresentationPolicy {
    try_use_context::<LocalSignal<PresentationPolicy>>()
        .map_or(PresentationPolicy::ADAPTIVE, |sig| sig.get())
}

/// Resolves the effective [`PresentationMode`] for a control given an optional per-component
/// `override_policy` and the control's supported [`PresentationCaps`].
#[inline]
pub fn use_presentation_mode(
    override_policy: Option<PresentationPolicy>,
    caps: PresentationCaps,
) -> PresentationMode {
    let policy = override_policy.unwrap_or_else(use_presentation_policy);
    policy.resolve_live().with_capabilities(caps)
}

/// [`use_presentation_mode`] for a control whose OS-native leaf is the node table `T` and that has
/// no separate native popup: `Native` only when the host declared `T`
/// ([`PresentationCaps::declared_by_host`]), otherwise the control's own drawing.
#[inline]
pub fn use_leaf_presentation_mode<T: nativeview_store::NvTable>(
    override_policy: Option<PresentationPolicy>,
) -> PresentationMode {
    use_presentation_mode(
        override_policy,
        PresentationCaps::declared_by_host(Some(T::DESC.key), None),
    )
}

/// How an anchored overlay (popover, panel) with presentation policy `override_policy` is hosted:
/// [`OverlayPresentation::Native`] (an OS popover window that draws the background and border)
/// when the policy resolves to `NativePopup` / `Native` and the host declared
/// [`NV_HOST_CAP_NATIVE_OVERLAY`]; otherwise [`OverlayPresentation::Inline`], where the overlay
/// draws its own chrome.
#[inline]
pub fn use_overlay_presentation(override_policy: Option<PresentationPolicy>) -> OverlayPresentation {
    let caps = PresentationCaps::declared_by_host(None, Some(NV_HOST_CAP_NATIVE_OVERLAY));
    match use_presentation_mode(override_policy, caps) {
        PresentationMode::Custom => OverlayPresentation::Inline,
        PresentationMode::NativePopup | PresentationMode::Native => OverlayPresentation::Native,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_policy_resolves_per_platform_and_toolkit() {
        let base = TraitEnvironment::default();

        let env = base
            .with::<PlatformOs>(PlatformOs::Ios)
            .with::<HostToolkit>(HostToolkit::UiKit);
        assert_eq!(
            PresentationPolicy::ADAPTIVE.resolve_in(&env),
            PresentationMode::Native
        );

        let env = base
            .with::<PlatformOs>(PlatformOs::MacOs)
            .with::<HostToolkit>(HostToolkit::AppKit);
        assert_eq!(
            PresentationPolicy::ADAPTIVE.resolve_in(&env),
            PresentationMode::Native
        );

        for (os, tk) in [
            (PlatformOs::Android, HostToolkit::AndroidCompose),
            (PlatformOs::Windows, HostToolkit::WinUiFabric),
            (PlatformOs::Linux, HostToolkit::Gtk),
        ] {
            let env = base.with::<PlatformOs>(os).with::<HostToolkit>(tk);
            assert_eq!(
                PresentationPolicy::ADAPTIVE.resolve_in(&env),
                PresentationMode::Native,
                "expected Native for {os:?}/{tk:?}"
            );
        }

        // Skia desktop on macOS matches the later `.on_skia(Custom)` rule.
        let env = env.with::<HostToolkit>(HostToolkit::Skia);
        assert_eq!(
            PresentationPolicy::ADAPTIVE.resolve_in(&env),
            PresentationMode::Custom
        );

        let env = base
            .with::<PlatformOs>(PlatformOs::Web)
            .with::<HostToolkit>(HostToolkit::WebDom);
        assert_eq!(
            PresentationPolicy::ADAPTIVE.resolve_in(&env),
            PresentationMode::Custom
        );
        // The DOM decides, not the OS: a web backend in a native process (SSR, tests) stays drawn.
        let env = env.with::<PlatformOs>(PlatformOs::MacOs);
        assert_eq!(
            PresentationPolicy::ADAPTIVE.resolve_in(&env),
            PresentationMode::Custom
        );

        // Default headless environment (PlatformOs::Unknown + HostToolkit::Headless) stays Custom.
        assert_eq!(
            PresentationPolicy::default(),
            PresentationPolicy::ADAPTIVE
        );
        assert_eq!(
            PresentationPolicy::ADAPTIVE.resolve_in(&base),
            PresentationMode::Custom
        );
    }

    #[test]
    fn media_query_rules_use_last_match_wins() {
        let policy = PresentationPolicy::custom()
            .on_ios(PresentationMode::Native)
            .on_compact(PresentationMode::NativePopup);

        let env = TraitEnvironment::default()
            .with::<PlatformOs>(PlatformOs::Ios)
            .with::<SizeClass>(SizeClass::Expanded);
        assert_eq!(policy.resolve_in(&env), PresentationMode::Native);

        let env = env.with::<SizeClass>(SizeClass::Compact);
        assert_eq!(policy.resolve_in(&env), PresentationMode::NativePopup);
    }

    #[test]
    fn capabilities_fallback_degrades_cleanly() {
        assert_eq!(
            PresentationMode::Native.with_capabilities(PresentationCaps::ALL),
            PresentationMode::Native
        );
        assert_eq!(
            PresentationMode::Native.with_capabilities(PresentationCaps {
                native_leaf: false,
                native_popup: true,
            }),
            PresentationMode::NativePopup
        );
        assert_eq!(
            PresentationMode::Native.with_capabilities(PresentationCaps::CUSTOM_ONLY),
            PresentationMode::Custom
        );
        assert_eq!(
            PresentationMode::NativePopup.with_capabilities(PresentationCaps::CUSTOM_ONLY),
            PresentationMode::Custom
        );
    }
}
