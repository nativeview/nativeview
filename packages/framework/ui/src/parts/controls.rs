//! Feature-encapsulating control presentation, glass chrome, haptic, card-slot, and AI helpers
//! published via `nativeview_ui::parts`.

#[cfg(feature = "toggle")]
use std::borrow::Cow;
use std::rc::Rc;

#[cfg(feature = "toggle")]
use nativeview_abi::ColorRgba;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
#[cfg(feature = "toggle")]
use nativeview_store::Rgba;
#[cfg(feature = "checkbox")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(not(feature = "glass"))]
use nativeview_view::Modifier;
#[cfg(feature = "toggle")]
use nativeview_view::{table_value, ModifierList, OptProp, Prop};
use nativeview_view::{AnyModifier, AnyView, View};

#[cfg(feature = "checkbox")]
use crate::components::inputs::field_text::{field_base_id, field_root, FieldText};
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use crate::components::inputs::field_text::OptText;
#[cfg(feature = "overlays")]
use crate::components::html_tables::OverlaySpec;
#[cfg(feature = "toggle")]
use crate::components::inputs::actions::PressHapticProp;
#[cfg(feature = "checkbox")]
use crate::recipes::{merge_slot_and_class, CheckboxSlots};
use crate::recipes::CardSlots;

#[cfg(feature = "checkbox")]
pub use nativeview_checkbox::CheckboxState;

/// Tri-state checkbox value (`Unchecked`, `Checked`, `Indeterminate`).
///
/// Re-exported from `nativeview-checkbox` when `feature = "checkbox"` is enabled, and provided
/// directly here otherwise so copied `Checkbox` components compile under default `nativeview-ui`
/// features.
#[cfg(not(feature = "checkbox"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CheckboxState {
    /// Unchecked state (`aria-checked="false"`).
    #[default]
    Unchecked,
    /// Checked state (`aria-checked="true"`).
    Checked,
    /// Mixed / indeterminate state (`aria-checked="mixed"`).
    Indeterminate,
}

#[cfg(not(feature = "checkbox"))]
impl CheckboxState {
    /// Returns `true` when in the [`Self::Checked`] state.
    #[inline]
    pub const fn is_checked(self) -> bool {
        matches!(self, Self::Checked)
    }

    /// Returns the next boolean checked state when toggled by the user.
    #[inline]
    pub const fn toggled_bool(self) -> bool {
        !matches!(self, Self::Checked)
    }
}

#[cfg(not(feature = "checkbox"))]
impl From<bool> for CheckboxState {
    #[inline]
    fn from(checked: bool) -> Self {
        if checked { Self::Checked } else { Self::Unchecked }
    }
}

/// Provides [`CardSlots`] from [`crate::Card`] down to [`crate::CardHeader`], [`crate::CardTitle`],
/// [`crate::CardDescription`], [`crate::CardContent`], and [`crate::CardFooter`].
#[derive(Clone, Default)]
pub struct CardSlotsContext {
    slots: CardSlots,
}

impl CardSlotsContext {
    /// Provides `slots` into the current reactive scope when any sub-slot is non-empty.
    pub fn provide(slots: CardSlots) {
        provide_context(Self { slots });
    }

    /// Reads the enclosing [`CardSlots`] from the current reactive scope, if any.
    #[inline]
    pub fn try_use() -> Option<CardSlots> {
        try_use_context::<Self>().map(|c| c.slots)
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

/// Props forwarded from [`crate::Checkbox`] when mounting an OS-native `nv.checkbox` leaf.
pub struct NativeCheckboxMount<R> {
    /// Current tri-state checked value.
    pub checked: CopyProp<CheckboxState>,
    /// Disabled flag.
    pub disabled: CopyProp<bool>,
    /// Visible label.
    pub label: crate::components::inputs::field_text::OptText,
    /// Submitted form value.
    pub value: crate::components::inputs::field_text::OptText,
    /// Optional DOM/a11y id.
    pub id: crate::components::inputs::field_text::OptText,
    /// Optional `aria-describedby`.
    pub aria_describedby: crate::components::inputs::field_text::OptText,
    /// Optional accessibility label.
    pub accessibility_label: crate::components::inputs::field_text::OptText,
    /// Optional test id.
    pub test_id: crate::components::inputs::field_text::OptText,
    /// Optional form field name.
    pub name: Option<String>,
    /// Change callback.
    pub on_change: Option<Callback<bool>>,
    /// Declarative toggle action.
    pub action: Option<crate::ToggleAction>,
    /// Extra root class.
    pub class: CopyProp<nativeview_style::StyleSpec>,
    /// Slot overrides.
    pub slots: crate::recipes::CheckboxSlots,
    /// Inline style override.
    pub nv_style: CopyProp<Option<nativeview_style::TypedStyle>>,
    /// Caller modifier factory.
    pub with: nativeview_view::ModifierFn,
    /// Slot resolver closure.
    pub resolve_slots: R,
}

/// Switches between OS-native `NativeCheckbox` (`nv.checkbox`) and `drawn()` according to
/// `presentation`, compiling cleanly whether or not `feature = "checkbox"` is enabled.
pub fn checkbox_native_or_drawn<R, D>(
    presentation: CopyProp<Option<crate::presentation::PresentationPolicy>>,
    native_props: NativeCheckboxMount<R>,
    drawn: impl Fn() -> D + 'static,
) -> AnyView
where
    R: Fn() -> crate::recipes::CheckboxRecipeSlots + Clone + 'static,
    D: View + 'static,
{
    #[cfg(feature = "checkbox")]
    {
        let native = move || {
            let field = FieldText::new(
                &field_base_id("nv-checkbox", native_props.id, native_props.test_id),
                native_props.label,
                native_props.accessibility_label,
            );
            let mut mods = native_props.with.call();
            mods.push(field.labelled_by_aria());
            let mut leaf = crate::components::native_checkbox::NativeCheckbox::builder()
                .checked(native_props.checked)
                .disabled(native_props.disabled)
                .label(native_props.label)
                .value(native_props.value)
                .id(native_props.id)
                .aria_describedby(native_props.aria_describedby)
                .accessibility_label(native_props.accessibility_label)
                .test_id(native_props.test_id)
                .with(mods);
            if let Some(n) = native_props.name.clone() {
                leaf = leaf.name(n);
            }
            if let Some(cb) = native_props.on_change {
                leaf = leaf.on_change(cb);
            }
            if let Some(act) = native_props.action.clone() {
                leaf = leaf.action(act);
            }
            let checked = native_props.checked;
            let toggle = toggle_on_label_press(
                native_props.disabled,
                move || untrack(|| checked.get()).toggled_bool(),
                native_props.on_change,
                native_props.action.clone(),
            );
            let CheckboxSlots { root: slot_root, label: slot_label, .. } =
                native_props.slots.clone();
            let resolve_root = native_props.resolve_slots.clone();
            let resolve_label = native_props.resolve_slots.clone();
            let class: CopyProp<StyleSpec> = native_props.class;
            let nv_style: CopyProp<Option<TypedStyle>> = native_props.nv_style;
            field_root(
                "checkbox-root",
                move || merge_slot_and_class(resolve_root().root, slot_root.clone(), class.get()),
                nv_style,
            )
            .child(leaf.build())
            .child(field.label_view(
                "checkbox-label",
                move || resolve_label().label.merge(slot_label.clone()),
                Some(toggle),
            ))
        };
        AnyView::new(crate::presentation::leaf_presentation::<
            nativeview_checkbox::Checkbox,
            _,
            _,
        >(presentation, native, drawn))
    }
    #[cfg(not(feature = "checkbox"))]
    {
        let _ = (presentation, native_props);
        AnyView::new(drawn())
    }
}

/// Switches between native `nv.toggle` leaf and drawn `Switch` according to `presentation`.
#[cfg(feature = "toggle")]
pub fn switch_leaf_presentation<N, D>(
    presentation: CopyProp<Option<crate::presentation::PresentationPolicy>>,
    native: impl Fn() -> N + 'static,
    drawn: impl Fn() -> D + 'static,
) -> AnyView
where
    N: View + 'static,
    D: View + 'static,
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
        AnyView::new(
            crate::components::inputs::form_view::HiddenInput::builder()
                .name(name)
                .value(value)
                .build(),
        )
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
    N: View + 'static,
    D: View + 'static,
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
                if !untrack(|| disabled.get()) && !untrack(|| read_only.get()) {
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
