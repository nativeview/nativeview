//! Shared action handles and visual variant/size enums for [`super::Pressable`],
//! [`super::NativeButton`], [`super::Button`], [`super::IconButton`], and [`super::Badge`].

use nativeview_reactive::Callback;
use nativeview_view::{Modifier, ModifierFn};

#[cfg(feature = "button")]
pub use nativeview_button::{ButtonRole, ButtonSize, ButtonValue, ButtonVariant, PressableValue};
#[cfg(feature = "checkbox")]
pub use nativeview_primitives::is_space_key;
pub use nativeview_primitives::{PressActivationKeys, is_activation_key};

/// Press haptic prop type re-exported directly from `nativeview-primitives` so `nativeview-ui`
/// and `nativeview-primitives` always share the exact same type under Cargo feature unification.
#[cfg(feature = "button")]
pub use nativeview_primitives::pressable::PressHapticProp;

/// Declarative action bound to an interactive control (`Pressable`, `NativeButton`, `Button`,
/// `IconButton`, `Checkbox`, `Switch`), pairing a node [`ModifierFn`] with an optional in-process
/// [`Callback<Arg>`].
///
/// The modifier is a factory: a control that switches between its OS-native leaf and its own
/// drawing re-applies the action to every root it mounts.
///
/// - [`Self::from_modifier`] attaches declarative node table rows (for example `nv.widget.action`
///   for host-dispatched WidgetKit/AppIntent actions) without subscribing to in-process press/key
///   events, keeping `Interaction::LISTENERS` free of `InteractionEvent::Press`.
/// - `invoke` handles gated in-process interactive callbacks (invoked only when the control is not
///   `disabled`/`loading`).
pub struct ControlAction<Arg: 'static = ()> {
    /// Declarative node modifier factory applied to the control's root on every mount.
    pub modifier: ModifierFn,
    /// Optional in-process callback invoked on enabled user activation.
    pub invoke: Option<Callback<Arg>>,
}

impl<Arg: 'static> Clone for ControlAction<Arg> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            modifier: self.modifier.clone(),
            invoke: self.invoke,
        }
    }
}

/// Press action bound to `Pressable` / `NativeButton` / `Button` / `IconButton`.
pub type PressAction = ControlAction<()>;

/// Toggle action bound to `Checkbox` / `Switch`.
pub type ToggleAction = ControlAction<bool>;

impl<Arg: 'static> ControlAction<Arg> {
    /// Creates a table-only / host-dispatched action with no in-process callback from a node
    /// modifier factory.
    #[inline]
    pub fn from_modifier<M: Modifier + 'static>(modifier: impl Fn() -> M + 'static) -> Self {
        Self {
            modifier: ModifierFn::new(modifier),
            invoke: None,
        }
    }

    /// Creates a dual-mode action pairing a node modifier factory with an in-process callback.
    #[inline]
    pub fn new<M: Modifier + 'static>(
        modifier: impl Fn() -> M + 'static,
        invoke: impl Into<Callback<Arg>>,
    ) -> Self {
        Self {
            modifier: ModifierFn::new(modifier),
            invoke: Some(invoke.into()),
        }
    }

    /// Creates an in-process callback action with no node modifier.
    #[inline]
    pub fn on_invoke(invoke: impl Into<Callback<Arg>>) -> Self {
        Self {
            modifier: ModifierFn::default(),
            invoke: Some(invoke.into()),
        }
    }

    /// Splits this action into its `(modifier, invoke)` components on mount.
    #[inline]
    pub fn into_parts(self) -> (ModifierFn, Option<Callback<Arg>>) {
        (self.modifier, self.invoke)
    }

    /// Invokes the optional callback, if present.
    #[inline]
    pub fn call(&self, arg: Arg) {
        if let Some(cb) = self.invoke {
            let _ = cb.try_call(arg);
        }
    }
}

/// Semantic status tone for [`super::Badge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BadgeVariant {
    /// Neutral subtle surface badge.
    #[default]
    Neutral,
    /// Brand accent badge.
    Accent,
    /// Positive / success status badge.
    Success,
    /// Caution / warning status badge.
    Warning,
    /// Error / destructive status badge.
    Danger,
    /// Whisper-quiet editorial hairline badge (1px hairline border, ultra-subtle surface tint,
    /// muted ink text, and clean tracking).
    Hairline,
    /// Translucent frosted/tinted glass badge for dark hero, image, or shader surfaces.
    Glass,
}

nativeview_abi::impl_variant_cases!(
    BadgeVariant => Neutral, Accent, Success, Warning, Danger, Hairline, Glass
);
