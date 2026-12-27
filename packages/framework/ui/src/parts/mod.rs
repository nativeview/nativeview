//! Public building blocks, shared reactive contexts, and canonical prop types used by
//! `nativeview-ui` components.
//!
//! Publishing these primitives ensures that a component copied directly from `nativeview-ui` into
//! application source (via `nv add` or Studio) compiles without accessing private internals AND
//! shares the exact same reactive context [`core::any::TypeId`]s and enum types as library
//! components (for example, a copied `TabTrigger` resolves a library `TabsRoot` via
//! [`TabsContext`], and a copied `Card` shares [`CardVariant`] with `CardRecipeProps`).

pub mod controls;
pub mod pin_input;
pub mod slider;
#[cfg(feature = "button")]
pub mod tabs;

pub use self::controls::*;
pub use self::pin_input::*;
pub use self::slider::*;
#[cfg(feature = "button")]
pub use self::tabs::{TabListVariant, TabsContext};

pub use nativeview_engine::is_subtree_disabled;
pub use nativeview_engine::semantics::{resolve_effective_visibility_hidden, StaticSemanticOracle};
pub use nativeview_interop::traits::{use_trait, ReducedMotion, SizeClass};
#[cfg(feature = "overlays")]
pub use nativeview_layout::LayoutRect;
pub use nativeview_primitives::id::use_instance_id;
pub use nativeview_primitives::overlay::{use_close_latch, use_close_latch_with, CloseLatch};
pub use nativeview_primitives::pressable::{
    is_activation_key, is_space_key, matches_activation_keys, PressActivationKeys,
};
pub use nativeview_store::{NodeId, NodeStore, Rgba, ValidatedEvent, MAX_TREE_DEPTH};
pub use nativeview_timer::{now_ms, sleep_ms};

pub use crate::components::control_chrome::{
    compact_toggle_chip, compact_toolbar_button, slider_fill_style, slider_rail_style,
    slider_thumb_style, slider_track_style, use_is_rtl, SliderMetrics,
};
pub use crate::components::feedback::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
#[cfg(feature = "overlays")]
pub use crate::components::html_tables::{html_dialog_mod, html_popover_mod, OverlaySpec};
#[cfg(feature = "motion")]
pub use crate::components::html_tables::{html_details_mod, html_summary_mod};
pub use crate::components::html_tables::{
    html_data_attrs_mod, html_form_control_name_mod, html_form_mod, html_invoker_mod,
};
#[cfg(feature = "button")]
pub use crate::components::inputs::actions::{
    busy_content_class, busy_indicator, fire_press, resolve_button_role, PressHapticProp,
};
pub use crate::components::inputs::field_text::{field_base_id, field_root, FieldText, OptText};
#[cfg(any(feature = "button", feature = "overlays"))]
pub use crate::components::inputs::form_view::use_choice_form_value;
pub use crate::components::inputs::form_view::CheckedFormField;
#[cfg(feature = "text-input")]
pub use crate::components::inputs::form_view::HiddenInput;
pub use crate::components::inputs::form_view::{
    use_form_value, use_form_value_pair, FormSubmitContext,
};
pub use crate::components::interactive::{custom_event_f64, InteractionProps};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::close::{use_modal_close_latch_with, ModalCloseLatch};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::dropdown_sub::render_dropdown_sub_items;
#[cfg(feature = "overlays")]
pub use crate::components::overlays::{
    anchored_position_data, apply_anchored_viewport_bounds, register_trap_cleanup,
    resolve_anchored_position, TrapCleanupState,
};
pub use crate::components::table::{
    resolve_table_recipe, use_table_context, use_table_slots, TableContext, TableSectionKind,
};
#[cfg(feature = "virtual-list")]
pub use crate::components::virtual_window::{
    clamp_scroll, next_nonzero_seq, sanitize_extent, UniformVirtualWindow, UniformWindow,
};

#[cfg(feature = "ai")]
pub use crate::ai::AiProviderContext;
#[cfg(feature = "gauge")]
pub use nativeview_gauge::GaugeValue;
#[cfg(feature = "progress")]
pub use nativeview_progress::ProgressValue;
#[cfg(feature = "shortcuts")]
pub use crate::shortcuts::{ActiveShortcutScope, ShortcutContext};
#[cfg(all(feature = "shortcuts", feature = "overlays"))]
pub use crate::shortcuts::{use_modal_shortcut_barrier, ModalShortcutBarrier};
pub use crate::theme::style_cache::cursor_pointer_spec;

/// Visual elevation and border style for [`crate::Card`].
///
/// Defined in [`crate::parts`] so copied `Card` components and library `CardRecipeProps` always
/// share the exact same Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardVariant {
    /// Raised surface with border and subtle light-mode drop shadow.
    #[default]
    Elevated,
    /// Base surface framed with a crisp 1px border and no shadow.
    Outlined,
    /// Soft tinted surface without drop shadow.
    Subtle,
}

nativeview_abi::impl_variant_cases!(CardVariant => Elevated, Outlined, Subtle);

/// Placement of a [`crate::Collapsible`] trigger relative to its expandable content region.
///
/// Defined in [`crate::parts`] so copied `Collapsible` components share the exact same type as
/// `nativeview-ui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollapsibleTriggerPlacement {
    /// Trigger renders above the expandable content region (default disclosure / accordion header).
    #[default]
    Start,
    /// Trigger renders below the expandable content region (progressive "See all / Show fewer"
    /// disclosure at the bottom of a list).
    End,
}

/// Visual surface style for [`crate::Toolbar`].
///
/// Defined in [`crate::parts`] so copied `Toolbar` components and library `ToolbarRecipeProps`
/// always share the exact same Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarVariant {
    /// Raised/base bar surface with subtle border (default; automatically upgrades to Liquid Glass
    /// when `Theme::prefers_glass_chrome()` is `true`).
    #[default]
    Surface,
    /// Recessed subtle surface well for secondary/inline toolbars.
    Subtle,
    /// Chrome-free transparent container.
    Transparent,
    /// Translucent Liquid Glass bar (`nv.glass`) over backdrop content.
    Glass,
}

nativeview_abi::impl_variant_cases!(ToolbarVariant => Surface, Subtle, Transparent, Glass);

/// Item entry rendered inside [`crate::DropdownMenu`] and [`crate::ContextMenu`].
///
/// Defined in [`crate::parts`] so copied menu components share the exact same item type with
/// [`render_dropdown_sub_items`] and library menus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    /// Stable identifier passed to `on_select` when activated.
    pub id: String,
    /// Visible menu item text label.
    pub label: String,
    /// When `true`, keyboard and pointer activation skip this item.
    pub disabled: bool,
    /// When `true`, renders the label using the danger/error text color.
    pub destructive: bool,
    /// Optional nested submenu items (empty for leaf actions).
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    /// Creates an enabled, non-destructive leaf menu item.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            disabled: false,
            destructive: false,
            children: Vec::new(),
        }
    }

    /// Sets whether this menu item is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets whether this menu item represents a destructive action.
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Attaches nested submenu items, turning this entry into a cascading submenu trigger.
    pub fn children(mut self, children: impl Into<Vec<MenuItem>>) -> Self {
        self.children = children.into();
        self
    }

    /// Returns `true` when this entry hosts a nested submenu.
    #[inline]
    pub fn is_submenu(&self) -> bool {
        !self.children.is_empty()
    }
}
