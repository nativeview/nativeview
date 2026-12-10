//! Web DOM & SSR Studio preview leaf for `packages/modules/widgets`.
//!
//! Compiles identically on native targets and `wasm32-unknown-unknown` with zero native OS
//! dependencies.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod preview;
pub mod system;

pub use preview::{
    dimensions_for_family, family_attr_value, WidgetPreviewAppearance, WidgetPreviewConfig,
    WidgetPreviewDimensions, WidgetPreviewSsr, WidgetPreviewSurface, WIDGET_PREVIEW_CSS,
};
pub use system::{
    format_hex_u64_stack, WidgetWebSystem, ATTR_ACCENTABLE, ATTR_ACTION_ID, ATTR_ACTION_OPENS_APP,
    ATTR_ACTION_ROUTE, ATTR_ACTION_TOGGLE, ATTR_ANIM_CURVE, ATTR_ANIM_DURATION_MS,
    ATTR_CONTAINER_SHAPE, ATTR_CONTENT_TRANSITION, ATTR_IMAGE_ACCENT, ATTR_MONOSPACED_DIGIT,
    ATTR_NODE_KEY, ATTR_PRESENCE_TRANSITION, ATTR_PRIVACY_SENSITIVE, CSS_VAR_ANIM_DURATION,
};
