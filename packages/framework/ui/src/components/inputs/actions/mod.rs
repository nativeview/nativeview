//! Action and display components: `Pressable`, `NativeButton`, `Button`, `IconButton`,
//! [`Badge`], [`ControlAction`], [`PressAction`], and [`ToggleAction`].

pub mod badge;
#[cfg(feature = "button")]
mod busy;
#[cfg(feature = "button")]
pub mod button;
#[cfg(feature = "button")]
pub mod icon_button;
#[cfg(feature = "button")]
mod native_button;
#[cfg(feature = "button")]
mod pressable;
mod types;

pub use badge::Badge;
#[cfg(feature = "button")]
pub use busy::{busy_content_class, busy_indicator};
#[cfg(feature = "button")]
pub use button::Button;
#[cfg(feature = "button")]
pub use icon_button::IconButton;
#[cfg(feature = "button")]
pub use native_button::NativeButton;
#[cfg(feature = "button")]
pub use pressable::{fire_press, resolve_button_role, Pressable};
pub use types::is_activation_key;
#[cfg(feature = "checkbox")]
pub use types::is_space_key;
#[cfg(feature = "button")]
pub use types::{
    ButtonRole, ButtonSize, ButtonValue, ButtonVariant, PressHapticProp, PressableValue,
};
pub use types::{
    BadgeVariant, ControlAction, PressAction, PressActivationKeys, ToggleAction,
};
