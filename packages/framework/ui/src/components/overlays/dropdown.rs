//! Accessible [`DropdownMenu`] with `menu` / `menuitem` ARIA roles, [`RovingFocus`]
//! vertical arrow/`Home`/`End` navigation skipping disabled items, `Enter` activation,
//! and `Escape` dismissal (a runtime close request reaching the menu's `onclose`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, LocalSignal, ReadSignal};
use nativeview_store::ValidatedEvent;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaHasPopup, AriaRole, AriaTriState, Interaction, Overflow, OverflowWrap, OverlayLayer,
    TextAlign,
};
use nativeview_view::{
    component, AriaProps, EventCx, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, TypedEventModifier, View, WhenModifier,
};

use crate::components::actions::{PressActivationKeys, Pressable};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::components::overlays::close::{use_close_latch_with, CloseLatch};
use crate::components::overlays::{
    anchored_position_data, apply_anchored_viewport_bounds, resolve_anchored_position,
};
use crate::components::roles::error_text;
use crate::focus::{FocusableEntry, Orientation, RovingFocus};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer};

/// Item entry rendered inside [`DropdownMenu`].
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
}

impl MenuItem {
    /// Creates an enabled, non-destructive menu item.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            disabled: false,
            destructive: false,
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
}

fn dispatch_menu_key(
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
    roving: LocalSignal<RovingFocus>,
    latch: CloseLatch,
    on_select: Option<Callback<String>>,
    on_open_change: Option<Callback<bool>>,
) {
    let ev = cx.event();
    if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
        return;
    }
    match ev.key() {
        k @ ("Enter" | " " | "Space")
            if !ev.repeat() && latch.is_open() && (k == "Enter" || !ev.shift()) =>
        {
            cx.stop_propagation();
            let selected = roving.with_untracked(|r| r.active_id().map(str::to_owned));
            if let Some(id) = selected {
                if let Some(handler) = on_select {
                    let _ = handler.try_call(id);
                }
                let _ = latch.close(on_open_change);
            }
        }
        key @ ("ArrowUp" | "ArrowDown" | "Home" | "End") if latch.is_open() => {
            let key = key.to_owned();
            cx.stop_propagation();
            roving.with_mut(|r| {
                let _ = r.handle_key(&key);
            });
        }
        _ => {}
    }
}

/// Shared menu-panel wiring reused by [`DropdownMenu`] and [`crate::ContextMenu`] (zero duplicated
/// `role="menu"` / `menuitem` / roving-focus / positioning / close-request code).
pub(crate) struct MenuPanelConfig {
    pub open: CopyProp<bool>,
    pub items: CopyProp<Vec<MenuItem>>,
    pub roving: LocalSignal<RovingFocus>,
    pub latch: CloseLatch,
    pub on_select: Option<Callback<String>>,
    pub on_open_change: Option<Callback<bool>>,
    pub keep_mounted: bool,
    pub anchor_rect: CopyProp<Option<Rect>>,
    pub overlay_size: CopyProp<Option<Size>>,
    pub viewport: CopyProp<Option<Viewport>>,
    pub position_options: CopyProp<Option<PositionOptions>>,
    pub base_id: String,
    pub anchor_id: String,
    pub menu_id: String,
}

pub(crate) fn build_menu_panel(cfg: MenuPanelConfig) -> impl View {
    let MenuPanelConfig {
        open: open_copy,
        items: items_copy,
        roving,
        latch,
        on_select,
        on_open_change,
        keep_mounted,
        anchor_rect,
        overlay_size,
        viewport,
        position_options,
        base_id: base_id_menu,
        anchor_id: trigger_id_menu,
        menu_id: menu_id_panel,
    } = cfg;

    Show::new(
        Prop::Derived(Box::new(move || keep_mounted || open_copy.get())),
        move || {
            let b_id = base_id_menu.clone();
            let tid_inner = trigger_id_menu.clone();
            let mid_inner = menu_id_panel.clone();

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options.get().unwrap_or_else(|| {
                    PositionOptions::new(Placement::BottomStart).with_offset(4.0)
                });
                let len = items_copy.with(|v| v.len());
                let est_height =
                    (len.max(1) as f32 * theme.scaled_control_px(36.0)) + theme.spacing.xs * 2.0;
                let est_width = 200.0 * theme.text_scale.clamp(1.0, 2.0);
                let computed = resolve_anchored_position(
                    anchor_rect.get(),
                    overlay_size.get(),
                    viewport.get(),
                    Some(opts.clone()),
                    Size::new(est_width, est_height),
                );
                (opts, computed)
            };

            let menu_mod = crate::components::html_tables::html_popover_mod(move || {
                let is_open = open_copy.get();
                let (opts, computed) = compute_pos();
                let data = anchored_position_data(opts.placement, computed);
                (
                    is_open,
                    OverlaySpec::anchored(OverlayLayer::Menu, tid_inner.clone(), is_open, opts),
                    data,
                )
            });

            let items_list = For::new(
                Prop::Derived(Box::new(move || {
                    items_copy.with(|v| v.iter().cloned().enumerate().collect::<Vec<_>>())
                })),
                |(_, item)| item.id.clone(),
                move |row: ReadSignal<(usize, MenuItem)>| {
                    let item_id = row.peek().1.id;
                    let idx_get = move || row.with(|(i, _)| *i);
                    let is_disabled = move || row.with(|(_, it)| it.disabled);
                    let is_destructive = move || row.with(|(_, it)| it.destructive);
                    let item_test_id = format!("{b_id}-item-{item_id}");

                    let item_style = move || {
                        let theme = use_theme();
                        let item_disabled = is_disabled();
                        let is_active = !item_disabled
                            && roving.with(|r| r.active_index() == Some(idx_get()));
                        let bg = if is_active {
                            theme.surface.subtle
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        let bc = if is_active {
                            theme.border.focus
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        with_pressable_states(
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .min_width_px(0.0)
                                .min_height_px(theme.scaled_control_px(36.0))
                                .padding_xy(theme.spacing.md, theme.spacing.sm)
                                .justify_content(FlexJustify::FlexStart)
                                .align_items(FlexAlign::Center)
                                .flex_row()
                                .surface(TypedSurfaceStyle {
                                    background: bg,
                                    border_width: 1.0,
                                    border_color: bc,
                                    border_radius: theme.radius.sm,
                                    opacity: if item_disabled { 0.45 } else { 1.0 },
                                    box_shadow: None,
                                }),
                            &theme,
                            bg,
                            item_disabled,
                        )
                    };

                    let mut key_mods = ModifierList::new();
                    key_mods.push(WhenModifier::new(
                        move || !is_disabled(),
                        move || TypedEventModifier::<Interaction> {
                            event: InteractionEvent::KeyDown,
                            listener: Rc::new(move |cx| {
                                dispatch_menu_key(cx, roving, latch, on_select, on_open_change);
                            }),
                        },
                    ));

                    let label_text =
                        Text(move || row.with(|(_, it)| it.label.clone())).style(move || {
                            let theme = use_theme();
                            let item_disabled = is_disabled();
                            let is_active = !item_disabled
                                && roving.with(|r| r.active_index() == Some(idx_get()));
                            let fg = if is_destructive() {
                                error_text(&theme)
                            } else {
                                theme.text.primary
                            };
                            TypedStyle::new()
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                                .line_height_ratio(theme.typography.ui.line_height)
                                .text_style(TypedTextStyle {
                                    color: fg,
                                    font_size: theme.typography.ui.size,
                                    font_weight: if is_active { 600 } else { 400 },
                                    text_align: TextAlign::Left,
                                    opacity: 1.0,
                                })
                        });

                    Pressable::builder()
                        .id(item_test_id.clone())
                        .test_id(item_test_id)
                        .aria_role(AriaRole::MenuItem)
                        .disabled(Prop::Derived(Box::new(is_disabled)))
                        .tab_index(OptProp::Derived(Box::new(move || {
                            Some(roving.with(|r| r.tab_index_for(idx_get())) as i16)
                        })))
                        .activation_keys(PressActivationKeys::None)
                        .nv_style(OptProp::Derived(Box::new(move || Some(item_style()))))
                        .on_press(move |()| {
                            let (cur_idx, item_disabled) =
                                untrack(|| row.with(|(i, it)| (*i, it.disabled)));
                            if !item_disabled && latch.is_open() {
                                roving.with_mut(|r| {
                                    let _ = r.set_active_index(cur_idx);
                                });
                                if let Some(handler) = on_select {
                                    let _ = handler.try_call(item_id.clone());
                                }
                                let _ = latch.close(on_open_change);
                            }
                        })
                        .with(key_mods)
                        .children(label_text)
                        .build()
                },
            );

            Node::new()
                .debug_id(mid_inner.clone())
                .test_id(mid_inner)
                .with(menu_mod)
                .aria(AriaProps::new().role(AriaRole::Menu))
                .with(
                    InteractionProps::new()
                        .focusable(true)
                        .tab_index(-1i16)
                        .roving_focus_group(true),
                )
                .style(move || {
                    let theme = use_theme();
                    let (_, computed) = compute_pos();
                    let menu_style = TypedStyle::new()
                        .flex_col()
                        .min_width_px(180.0)
                        .max_width_pct(100.0)
                        .max_height_pct(85.0)
                        .overflow_y(Overflow::Auto)
                        .overflow_wrap(OverflowWrap::BreakWord)
                        .padding(theme.spacing.xs)
                        .gap(2.0)
                        .z_index(Layer::Popover.z())
                        .surface(TypedSurfaceStyle {
                            background: theme.surface.overlay,
                            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                            border_color: theme.border.default,
                            border_radius: theme.radius.md,
                            opacity: 1.0,
                            box_shadow: theme.elevation.overlay,
                        });
                    apply_anchored_viewport_bounds(menu_style, computed)
                })
                .on_custom("close", move |_| {
                    let _ = latch.close(on_open_change);
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    dispatch_menu_key(cx, roving, latch, on_select, on_open_change);
                })
                .child(items_list)
        },
    )
}

/// Accessible dropdown menu supporting keyboard roving focus (`ArrowUp`/`ArrowDown`/
/// `Home`/`End`), `Enter`/`Space` item selection, `Escape` dismissal, and optional
/// collision-flipping positioning via [`crate::positioning::compute_overlay_position`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DropdownMenu(
    open: Prop<bool>,
    trigger_label: TextProp,
    items: Prop<Vec<MenuItem>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let open_copy = open.into_copy();
    let items_copy = items.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let nv_style = nv_style.into_copy();

    let roving = LocalSignal::new(untrack(|| {
        items_copy.with(|list| {
            let entries: Vec<FocusableEntry> = list
                .iter()
                .map(|it| FocusableEntry::disabled(it.id.clone(), it.disabled))
                .collect();
            RovingFocus::with_items(Orientation::Vertical, entries)
        })
    }));

    create_effect(move || {
        items_copy.with(|list| {
            let entries: Vec<FocusableEntry> = list
                .iter()
                .map(|it| FocusableEntry::disabled(it.id.clone(), it.disabled))
                .collect();
            let differs = roving.with_untracked(|rv| rv.items() != entries.as_slice());
            if differs {
                roving.with_mut(|rv| rv.set_items(entries));
            }
        });
    });

    let latch = use_close_latch_with(open_copy, move |is_open| {
        if is_open {
            roving.with_mut(|rv| {
                if let Some(idx) = rv.first_enabled() {
                    let _ = rv.set_active_index(idx);
                }
            });
        }
    });

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-dropdown", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let menu_id = format!("{base_id}-menu");

    let controlled = on_open_change.is_some();

    let menu_view = build_menu_panel(MenuPanelConfig {
        open: open_copy,
        items: items_copy,
        roving,
        latch,
        on_select,
        on_open_change,
        keep_mounted,
        anchor_rect,
        overlay_size,
        viewport,
        position_options,
        base_id: base_id.clone(),
        anchor_id: trigger_id.clone(),
        menu_id: menu_id.clone(),
    });

    let trigger_style = move || {
        let theme = use_theme();
        with_pressable_states(
            TypedStyle::new()
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(36.0))
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                }),
            &theme,
            theme.surface.base,
            false,
        )
    };

    let mut trigger_key_mods = ModifierList::new();
    trigger_key_mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            if !latch.is_open() {
                if !ev.repeat()
                    && (matches!(ev.key(), "ArrowDown" | "Enter")
                        || (!ev.shift() && matches!(ev.key(), " " | "Space")))
                    && let Some(handler) = on_open_change
                {
                    cx.stop_propagation();
                    let _ = handler.try_call(true);
                }
            } else {
                dispatch_menu_key(cx, roving, latch, on_select, on_open_change);
            }
        }),
    });

    let trigger_label_view = Text(trigger_label).style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .flex_shrink(1.0)
            .min_width_px(0.0)
            .line_height_ratio(theme.typography.body.line_height)
            .text_style(TypedTextStyle {
                color: theme.text.primary,
                font_size: theme.typography.body.size,
                font_weight: 500,
                text_align: TextAlign::Center,
                opacity: 1.0,
            })
    });

    let trigger_view = Pressable::builder()
        .id(trigger_id.clone())
        .test_id(trigger_id)
        .aria_role(AriaRole::Button)
        .aria_has_popup(AriaHasPopup::Menu)
        .aria_expanded(OptProp::Derived(Box::new(move || {
            Some(if open_copy.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        })))
        .aria_controls(menu_id.clone())
        .command(OptTextProp::Static(
            (!controlled).then_some(Cow::Borrowed("toggle-popover")),
        ))
        .commandfor(OptTextProp::Static(
            (!controlled).then(|| Cow::Owned(menu_id.clone())),
        ))
        .popovertarget(OptTextProp::Static(
            (!controlled).then_some(Cow::Owned(menu_id)),
        ))
        .popovertargetaction(OptTextProp::Static(
            (!controlled).then_some(Cow::Borrowed("toggle")),
        ))
        .activation_keys(PressActivationKeys::None)
        .nv_style(OptProp::Derived(Box::new(move || Some(trigger_style()))))
        .on_press(move |()| latch.toggle(on_open_change))
        .with(trigger_key_mods)
        .children(trigger_label_view)
        .build();

    Node::new()
        .test_id(base_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(trigger_view)
        .child(menu_view)
}
