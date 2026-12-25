//! Public building blocks and shared reactive contexts used by `nativeview-ui` components.
//!
//! Publishing these primitives ensures that a component copied directly from `nativeview-ui` into
//! application source (via `nv add` or Studio) compiles without accessing private internals AND
//! shares the exact same reactive context [`core::any::TypeId`]s as the library components (for
//! example, a copied `TabTrigger` still resolves a library `TabsRoot` via [`TabsContext`]).

#[cfg(feature = "toggle")]
use std::borrow::Cow;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use std::rc::Rc;

#[cfg(feature = "toggle")]
use nativeview_abi::ColorRgba;
#[cfg(any(feature = "checkbox", feature = "toggle", feature = "text-input"))]
use nativeview_reactive::Callback;
#[cfg(any(feature = "button", feature = "checkbox", feature = "toggle", feature = "overlays"))]
use nativeview_reactive::CopyProp;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use nativeview_reactive::untrack;
#[cfg(feature = "text-input")]
use nativeview_view::TextProp;
#[cfg(feature = "toggle")]
use nativeview_view::{table_value, ModifierList, OptProp, Prop};
#[cfg(not(feature = "glass"))]
use nativeview_view::Modifier;
use nativeview_view::{AnyModifier, AnyView};

pub use nativeview_engine::is_subtree_disabled;
pub use nativeview_engine::semantics::{resolve_effective_visibility_hidden, StaticSemanticOracle};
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
#[cfg(any(feature = "checkbox", feature = "toggle"))]
pub use crate::components::inputs::form_view::CheckedFormField;
#[cfg(feature = "text-input")]
pub use crate::components::inputs::form_view::HiddenInput;
pub use crate::components::inputs::form_view::{
    use_form_value, use_form_value_pair, FormSubmitContext,
};
pub use crate::components::interactive::{custom_event_f64, InteractionProps};
#[cfg(feature = "button")]
pub use crate::components::layout::tabs::TabsContext;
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
#[cfg(feature = "checkbox")]
pub use nativeview_checkbox::CheckboxState;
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

/// No-op modifier used when an optional visual feature (such as `glass`) is disabled.
#[cfg(not(feature = "glass"))]
struct NoopModifier;

#[cfg(not(feature = "glass"))]
impl Modifier for NoopModifier {
    #[inline]
    fn apply(self, _cx: &mut nativeview_view::MountCx<'_>, _node: nativeview_store::NodeId) {}
}

/// Interactive regular Liquid Glass modifier (`nv.glass`) when `feature = "glass"` is enabled,
/// or a zero-cost no-op modifier when disabled.
pub fn glass_interactive_mod(active: impl Fn() -> bool + 'static) -> AnyModifier {
    #[cfg(feature = "glass")]
    {
        AnyModifier::new(nativeview_glass::glass_modifier(move || {
            active().then(|| nativeview_glass::GlassSpec::regular().interactive(true))
        }))
    }
    #[cfg(not(feature = "glass"))]
    {
        let _ = active;
        AnyModifier::new(NoopModifier)
    }
}

/// Continuous-corner regular Liquid Glass modifier (`nv.glass`) when `feature = "glass"` is
/// enabled, or a zero-cost no-op modifier when disabled.
pub fn glass_continuous_mod(active: impl Fn() -> bool + 'static) -> AnyModifier {
    #[cfg(feature = "glass")]
    {
        AnyModifier::new(nativeview_glass::glass_modifier(move || {
            active().then(|| nativeview_glass::GlassSpec::regular().continuous_corners(true))
        }))
    }
    #[cfg(not(feature = "glass"))]
    {
        let _ = active;
        AnyModifier::new(NoopModifier)
    }
}

/// Returns whether [`crate::Button`] should mount its OS-native `nv.button` leaf for
/// `presentation`.
#[cfg(feature = "button")]
pub fn native_button_leaf(
    presentation: CopyProp<Option<crate::presentation::PresentationPolicy>>,
) -> impl Fn() -> bool + Copy + 'static {
    crate::presentation::native_leaf_when::<nativeview_button::Button>(presentation)
}

/// Switches between native `nv.checkbox` leaf and drawn `Checkbox` according to `presentation`.
#[cfg(feature = "checkbox")]
pub fn checkbox_leaf_presentation<N, D>(
    presentation: CopyProp<Option<crate::presentation::PresentationPolicy>>,
    native: impl Fn() -> N + 'static,
    drawn: impl Fn() -> D + 'static,
) -> AnyView
where
    N: nativeview_view::View + 'static,
    D: nativeview_view::View + 'static,
{
    AnyView::new(crate::presentation::leaf_presentation::<
        nativeview_checkbox::Checkbox,
        _,
        _,
    >(presentation, native, drawn))
}

/// Switches between native `nv.toggle` leaf and drawn `Switch` according to `presentation`.
#[cfg(feature = "toggle")]
pub fn switch_leaf_presentation<N, D>(
    presentation: CopyProp<Option<crate::presentation::PresentationPolicy>>,
    native: impl Fn() -> N + 'static,
    drawn: impl Fn() -> D + 'static,
) -> AnyView
where
    N: nativeview_view::View + 'static,
    D: nativeview_view::View + 'static,
{
    AnyView::new(crate::presentation::leaf_presentation::<
        nativeview_toggle::Toggle,
        _,
        _,
    >(presentation, native, drawn))
}

/// Attaches the standalone `nv.toggle` table value modifier for a drawn [`crate::Switch`].
#[cfg(feature = "toggle")]
pub fn switch_toggle_table_mod(
    checked: CopyProp<bool>,
    disabled: CopyProp<bool>,
    label: OptText,
    tint: CopyProp<Option<ColorRgba>>,
) -> ModifierList {
    let toggle_row = Prop::Derived(Box::new(move || nativeview_toggle::ToggleValue {
        checked: checked.get(),
        disabled: disabled.get(),
        label: label.get().map(Cow::into_owned).unwrap_or_default(),
        tint: tint.get().map(Rgba::from),
    }));
    let mut mods = ModifierList::new();
    mods.push(table_value::<nativeview_toggle::ToggleValue, _>(toggle_row));
    mods
}

/// Resolves default `ToggleOn`/`ToggleOff` declarative haptics for [`crate::Switch`] when
/// `feature = "haptics"` is enabled.
#[cfg(feature = "toggle")]
pub fn switch_haptic_prop(
    haptic: CopyProp<Option<PressHapticProp>>,
    checked: CopyProp<bool>,
    has_toggle_handler: bool,
) -> OptProp<PressHapticProp> {
    #[cfg(feature = "haptics")]
    {
        if has_toggle_handler {
            OptProp::Derived(Box::new(move || {
                haptic.get().or_else(|| {
                    Some(if checked.get() {
                        nativeview_haptics::PressHaptic::ToggleOff
                    } else {
                        nativeview_haptics::PressHaptic::ToggleOn
                    })
                })
            }))
        } else if haptic.is_reactive() || untrack(|| haptic.get().is_some()) {
            OptProp::Derived(Box::new(move || haptic.get()))
        } else {
            OptProp::Static(None)
        }
    }
    #[cfg(not(feature = "haptics"))]
    {
        let _ = (haptic, checked, has_toggle_handler);
        OptProp::Static(None)
    }
}

/// The callback a checkable control's visible label fires on press: toggles it to `next()`
/// through `on_change` and `action`, like pressing the control itself.
#[cfg(any(feature = "checkbox", feature = "toggle"))]
pub fn toggle_on_label_press(
    disabled: CopyProp<bool>,
    next: impl Fn() -> bool + 'static,
    on_change: Option<Callback<bool>>,
    action: Option<crate::ToggleAction>,
) -> Rc<dyn Fn()> {
    Rc::new(move || {
        if untrack(|| disabled.get()) {
            return;
        }
        let next = next();
        if let Some(handler) = on_change {
            let _ = handler.try_call(next);
        }
        if let Some(act) = &action {
            act.call(next);
        }
    })
}

/// Renders a hidden `<input type="hidden">` form field when `feature = "text-input"` is enabled,
/// or an empty view otherwise.
pub fn hidden_input_view(name: String, value: nativeview_view::TextProp) -> AnyView {
    #[cfg(feature = "text-input")]
    {
        AnyView::new(HiddenInput::builder().name(name).value(value).build())
    }
    #[cfg(not(feature = "text-input"))]
    {
        let _ = (name, value);
        AnyView::empty()
    }
}

/// Switches between native `nv.select` leaf and drawn `Select` when `feature = "select"` is
/// enabled, or renders `drawn()` directly otherwise.
#[cfg(feature = "overlays")]
pub fn select_leaf_presentation<N, D>(
    presentation: CopyProp<Option<crate::presentation::PresentationPolicy>>,
    native: impl Fn() -> N + 'static,
    drawn: impl Fn() -> D + 'static,
) -> AnyView
where
    N: nativeview_view::View + 'static,
    D: nativeview_view::View + 'static,
{
    #[cfg(feature = "select")]
    {
        AnyView::new(crate::presentation::leaf_presentation::<
            nativeview_select::Select,
            _,
            _,
        >(presentation, native, drawn))
    }
    #[cfg(not(feature = "select"))]
    {
        let _ = (presentation, native);
        AnyView::new(drawn())
    }
}

/// Renders the AI smart-reply suggestions bar for [`crate::Input`] when `feature = "ai"` is
/// enabled, or an empty view when disabled.
#[cfg(feature = "text-input")]
#[allow(clippy::too_many_arguments)]
pub fn input_ai_suggestions_view(
    conversation_context: CopyProp<Option<crate::ConversationContext>>,
    secure: CopyProp<bool>,
    disabled: CopyProp<bool>,
    read_only: CopyProp<bool>,
    display_mode: crate::SuggestionDisplayMode,
    on_suggestion_select: Option<Callback<crate::SuggestionItem>>,
    on_change: Option<Callback<String>>,
    render_suggestion: Option<Callback<crate::SuggestionRenderContext, AnyView>>,
) -> AnyView {
    #[cfg(feature = "ai")]
    {
        let gated_ctx = nativeview_view::OptProp::Derived(Box::new(move || {
            if secure.get() || disabled.get() || read_only.get() {
                None
            } else {
                conversation_context.get()
            }
        }));
        let mut bar = crate::ReplySuggestions::builder()
            .context(gated_ctx)
            .display_mode(display_mode);
        if let Some(cb) = on_suggestion_select {
            bar = bar.on_select(cb);
        } else if let Some(change_cb) = on_change {
            bar = bar.on_select(move |item: crate::SuggestionItem| {
                if !nativeview_reactive::untrack(|| disabled.get())
                    && !nativeview_reactive::untrack(|| read_only.get())
                {
                    let _ = change_cb.try_call(item.value);
                }
            });
        }
        if let Some(renderer) = render_suggestion {
            bar = bar.render_item(renderer);
        }
        AnyView::new(bar.build())
    }
    #[cfg(not(feature = "ai"))]
    {
        let _ = (
            conversation_context,
            secure,
            disabled,
            read_only,
            display_mode,
            on_suggestion_select,
            on_change,
            render_suggestion,
        );
        AnyView::empty()
    }
}

/// Ensures `TextProp` stays referenced when `text-input` is enabled without unused-import lints.
#[cfg(feature = "text-input")]
#[allow(dead_code)]
fn _text_prop_anchor(_: TextProp) {}

/// Attaches or detaches manual-popover overlay + HTML semantics for a floating [`crate::SheetDock`].
#[cfg(feature = "overlays")]
pub fn apply_floating_dock_overlay(
    tx: &mut nativeview_store::Transaction<'_>,
    node: nativeview_store::NodeId,
    is_floating: bool,
) {
    if is_floating {
        let spec = OverlaySpec::manual_popover(true);
        #[cfg(feature = "web-html")]
        {
            tx.edit::<nativeview_web_html::HtmlSemantics>(node)
                .popover(Some(spec.html_popover_mode()))
                .data_nv_open(true);
        }
        spec.apply(tx, node);
    } else {
        #[cfg(feature = "web-html")]
        if tx.store().has::<nativeview_web_html::HtmlSemantics>(node) {
            tx.edit::<nativeview_web_html::HtmlSemantics>(node)
                .popover(None)
                .data_nv_open(false);
        }
        if tx.store().has::<nativeview_tables::tables::Overlay>(node) {
            tx.detach::<nativeview_tables::tables::Overlay>(node);
        }
    }
}
