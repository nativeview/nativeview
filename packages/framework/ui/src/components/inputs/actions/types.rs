//! Shared action handles and visual variant/size enums for [`super::Pressable`],
//! [`super::NativeButton`], [`super::Button`], [`super::IconButton`], and [`super::Badge`].

use nativeview_reactive::Callback;
use nativeview_view::{AnyModifier, Modifier};

#[cfg(feature = "button")]
pub use nativeview_button::{ButtonRole, ButtonSize, ButtonValue, ButtonVariant, PressableValue};
pub use nativeview_primitives::{is_activation_key, PressActivationKeys};
#[cfg(feature = "checkbox")]
pub use nativeview_primitives::is_space_key;
#[cfg(feature = "button")]
pub use nativeview_primitives::matches_activation_keys;

#[cfg(all(feature = "button", feature = "haptics"))]
pub(crate) type PressHapticProp = nativeview_haptics::PressHaptic;

#[cfg(all(feature = "button", not(feature = "haptics")))]
pub(crate) type PressHapticProp = nativeview_primitives::pressable::DisabledPressHaptic;

/// Declarative action bound to an interactive control (`Pressable`, `NativeButton`, `Button`,
/// `IconButton`, `Checkbox`, `Switch`), pairing a node [`AnyModifier`] with an optional in-process
/// [`Callback<Arg>`].
///
/// - [`Self::from_modifier`] attaches declarative node table rows (for example `nv.widget.action`
///   for host-dispatched WidgetKit/AppIntent actions) without subscribing to in-process press/key
///   events, keeping `Interaction::LISTENERS` free of `InteractionEvent::Press`.
/// - `invoke` handles gated in-process interactive callbacks (invoked only when the control is not
///   `disabled`/`loading`).
pub struct ControlAction<Arg: 'static = ()> {
    /// Declarative node modifier attached when the control mounts.
    pub modifier: AnyModifier,
    /// Optional in-process callback invoked on enabled user activation.
    pub invoke: Option<Callback<Arg>>,
}

/// Press action bound to [`super::Pressable`] / [`super::NativeButton`] / [`super::Button`] /
/// [`super::IconButton`].
pub type PressAction = ControlAction<()>;

/// Toggle action bound to [`crate::Checkbox`] / [`crate::Switch`].
pub type ToggleAction = ControlAction<bool>;

impl<Arg: 'static> ControlAction<Arg> {
    /// Creates a table-only / host-dispatched action with no in-process callback.
    #[inline]
    pub fn from_modifier(modifier: impl Modifier + 'static) -> Self {
        Self {
            modifier: AnyModifier::new(modifier),
            invoke: None,
        }
    }

    /// Creates a dual-mode action pairing a node modifier with an in-process callback.
    #[inline]
    pub fn new(modifier: impl Modifier + 'static, invoke: impl Into<Callback<Arg>>) -> Self {
        Self {
            modifier: AnyModifier::new(modifier),
            invoke: Some(invoke.into()),
        }
    }

    /// Creates an in-process callback action with a no-op modifier.
    #[inline]
    pub fn on_invoke(invoke: impl Into<Callback<Arg>>) -> Self {
        Self {
            modifier: AnyModifier::new(()),
            invoke: Some(invoke.into()),
        }
    }

    /// Splits this action into its `(modifier, invoke)` components on mount.
    #[inline]
    pub fn into_parts(self) -> (AnyModifier, Option<Callback<Arg>>) {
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
}
