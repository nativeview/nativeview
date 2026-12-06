//! Feature-independent accessible [`Collapsible`] container supporting arbitrary custom trigger
//! views, controlled or uncontrolled state, lazy or mounted panel content, and keyboard
//! (`Enter` / `Space`) toggling.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{untrack, Callback};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Display, Overflow};
use nativeview_view::{
    component, use_controlled_signal, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, Text, View,
};

use crate::components::actions::is_activation_key;
use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Accessible collapsible section with an arbitrary `trigger` view and expandable `children`
/// content (`aria-expanded`, `aria-controls`, `role="region"`).
///
/// Unlike [`crate::Disclosure`] (which targets native `<details>`/`<summary>` with plain text
/// summaries and requires the `motion` feature), `Collapsible` works unconditionally across every
/// platform and accepts any custom header/trigger view.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Collapsible(
    trigger: AnyView,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default = true)] show_chevron: Prop<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_ctrl = use_controlled_signal(open, default_open, on_open_change);
    let disabled_copy = disabled.into_copy();
    let show_chevron_copy = show_chevron.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-collapsible", tid_str.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

    let toggle = Callback::new(move |()| {
        if untrack(|| disabled_copy.get()) {
            return;
        }
        let next = !untrack(|| open_ctrl.get());
        open_ctrl.set(next);
    });

    let trigger_id_panel = trigger_id.clone();
    let content_id_panel = content_id.clone();
    let content_view = Show::new(
        Prop::Derived(Box::new(move || keep_mounted || open_ctrl.get())),
        move || {
            let children = children.clone();
            let cid = content_id_panel.clone();
            let tid = trigger_id_panel.clone();
            Node::new()
                .debug_id(cid.clone())
                .test_id(cid)
                .aria(AriaProps::new().role(AriaRole::Region).labelled_by(tid))
                .style(move || {
                    let theme = use_theme();
                    let is_open = open_ctrl.get();
                    if is_open {
                        TypedStyle::new()
                            .flex_col()
                            .padding(theme.spacing.sm)
                            .gap(theme.spacing.xs)
                    } else {
                        TypedStyle::new()
                            .display(Display::None)
                            .overflow_mode(Overflow::Hidden)
                    }
                })
                .child(children.call())
        },
    );

    let data_mod = crate::components::html_tables::html_data_attrs_mod(move || {
        vec![(
            "state".to_owned(),
            if open_ctrl.get() { "open" } else { "closed" }.to_owned(),
        )]
    });

    let mut header = Node::new()
        .debug_id(trigger_id.clone())
        .test_id(trigger_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(accessibility_label)
                .expanded(move || {
                    Some(if open_ctrl.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                })
                .controls(content_id),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(move || !disabled_copy.get())
                .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
        )
        .style(move || {
            let theme = use_theme();
            let is_disabled = disabled_copy.get();
            with_pressable_states(
                TypedStyle::new()
                    .flex_row()
                    .width_pct(100.0)
                    .min_height_px(theme.scaled_control_px(36.0))
                    .padding_xy(theme.spacing.sm, theme.spacing.xs)
                    .gap(theme.spacing.sm)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .surface(TypedSurfaceStyle {
                        background: theme.surface.base,
                        border_width: 0.0,
                        border_color: theme.border.subtle,
                        border_radius: theme.radius.sm,
                        opacity: if is_disabled { 0.5 } else { 1.0 },
                        box_shadow: None,
                    }),
                &theme,
                theme.surface.base,
                is_disabled,
            )
        })
        .on_press(move |_| {
            let _ = toggle.try_call(());
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.stop_propagation();
                let _ = toggle.try_call(());
            }
        })
        .child(
            Node::new()
                .style(|| {
                    TypedStyle::new()
                        .flex_row()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .align_items(FlexAlign::Center)
                })
                .child(trigger),
        );

    let chevron_view = Show::new(show_chevron_copy, move || {
        Text(move || if open_ctrl.get() { "▾" } else { "▸" }).style(move || {
            let theme = use_theme();
            TypedStyle::new().text_style(TypedTextStyle {
                color: theme.text.secondary,
                font_size: theme.typography.caption.size,
                font_weight: 600,
                text_align: nativeview_tables::tables::TextAlign::Center,
                opacity: 1.0,
            })
        })
    });
    header = header.child(chevron_view);

    Node::new()
        .test_id(base_id)
        .with(data_mod)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.subtle,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child(header)
        .child(content_view)
}
