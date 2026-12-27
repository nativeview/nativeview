//! Accessible collapsible [`FacetRail`] view with live right-aligned item counts, active filter
//! chip strip with one-click removal and `"Clear all"`, zero-count suppression, mobile disclosure
//! toggle, and optional zero-JS SSR `href` links.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, FlexWrap};
use nativeview_tables::LayoutDirection;
use nativeview_tables::StylePatchExt;
use nativeview_view::{
    component, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::pagination::facet_group::render_facet_group;
use crate::components::pagination::facet_state::{
    use_facet_rail, ActiveFilterChip, FacetGroup, FacetRailHandle,
};
use crate::parts::is_activation_key;
use crate::theme::use_theme;

/// Accessible collapsible facet filter rail with right-aligned item counts, derived active filter
/// chips, per-group and global clear actions, zero-count option suppression, mobile drawer toggle,
/// and optional zero-JS SSR link fallback.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn FacetRail(
    /// Optional external [`FacetRailHandle`] from [`use_facet_rail`].
    #[prop(optional, strip_option)]
    handle: Option<FacetRailHandle>,
    /// Facet groups used when `handle` is omitted (reactively synced when reactive).
    #[prop(default)]
    groups: OptProp<Vec<FacetGroup>>,
    /// When `true` (default), options with `count == 0` are hidden unless currently selected.
    #[prop(default = true)]
    hide_zero_counts: Prop<bool>,
    /// Optional heading label for the facet rail / mobile toggle (defaults to `"Filters"`).
    #[prop(default)]
    title: OptTextProp,
    /// Accessible label for the `<aside>` landmark (defaults to `"Filter facets"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional SSR navigation URL for the `"Clear all"` control.
    #[prop(default)]
    clear_all_href: OptTextProp,
    /// Optional SSR URL builder `(group_id, option_value, currently_selected) -> href` used when an
    /// option does not set an explicit [`super::FacetOption::href`].
    #[prop(optional, strip_option, into)]
    facet_href: Option<Callback<(String, String, bool), String>>,
    /// Optional explicit text/layout direction overriding ambient locale RTL.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Invoked whenever a facet option toggles: `(group_id, value, now_selected)`.
    #[prop(optional, strip_option, into)]
    on_toggle: Option<Callback<(String, String, bool)>>,
    /// Invoked whenever a single facet group is cleared with its `group_id`.
    #[prop(optional, strip_option, into)]
    on_clear_group: Option<Callback<String>>,
    /// Invoked whenever all active facet selections are cleared.
    #[prop(optional, strip_option, into)]
    on_clear_all: Option<Callback<()>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let groups_copy = groups.into_copy();
    let hide_zero_copy = hide_zero_counts.into_copy();
    let title_copy = title.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let clear_href_copy = clear_all_href.into_copy();
    let direction_copy = direction.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let owns_handle = handle.is_none();
    let rail = handle.unwrap_or_else(|| {
        untrack(|| {
            let h = use_facet_rail(groups_copy.get().unwrap_or_default());
            h.set_hide_zero_counts(hide_zero_copy.get());
            h
        })
    });

    if owns_handle && groups_copy.is_reactive() {
        create_effect(move || {
            if let Some(next) = groups_copy.get() {
                rail.set_groups(next);
            }
        });
    }
    if hide_zero_copy.is_reactive() {
        create_effect(move || {
            rail.set_hide_zero_counts(hide_zero_copy.get());
        });
    }

    let toggle_opt = move |group_id: String, value: String| {
        if let Some(selected) = rail.toggle(&group_id, &value)
            && let Some(cb) = on_toggle
        {
            let _ = cb.try_call((group_id, value, selected));
        }
    };

    let clear_group = move |group_id: String| {
        if rail.clear_group(&group_id)
            && let Some(cb) = on_clear_group
        {
            let _ = cb.try_call(group_id);
        }
    };

    let clear_all = move || {
        if rail.clear_all()
            && let Some(cb) = on_clear_all
        {
            let _ = cb.try_call(());
        }
    };

    let mobile_toggle = Show::new(
        move || use_trait::<SizeClass>() == SizeClass::Compact,
        move || {
            Node::new()
                .test_id("facet-rail-mobile-toggle")
                .data_slot("facet-rail-mobile-toggle")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .expanded(move || {
                            Some(if rail.with_state(|s| s.mobile_drawer_open()) {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| {
                    let _ = rail.toggle_mobile_drawer();
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        let _ = rail.toggle_mobile_drawer();
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let bg = t.surface.subtle;
                    let base = TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .width_pct(100.0)
                        .padding_xy(t.spacing.md, t.spacing.sm)
                        .radius(t.radius.md)
                        .bg(bg)
                        .border(1.0, t.border.default)
                        .color(t.text.primary)
                        .font_size(t.typography.label.size)
                        .font_weight(600);
                    with_pressable_states(base, &t, bg, false)
                })
                .child(Text(move || {
                    let heading = title_copy.get().unwrap_or(Cow::Borrowed("Filters"));
                    let active = rail.active_count();
                    if active > 0 {
                        format!("{heading} ({active})")
                    } else {
                        heading.into_owned()
                    }
                }))
                .child(Text(move || {
                    if rail.with_state(|s| s.mobile_drawer_open()) {
                        "▾"
                    } else {
                        "▸"
                    }
                }))
        },
    );

    let active_strip = Show::new(
        move || rail.active_count() > 0,
        move || render_active_chip_strip(rail, clear_href_copy, facet_href, toggle_opt, clear_all),
    );

    let groups_panel = Show::new(
        move || {
            use_trait::<SizeClass>() != SizeClass::Compact
                || rail.with_state(|s| s.mobile_drawer_open())
        },
        move || {
            let empty = Show::new(
                move || rail.with_state(|s| s.groups().is_empty()),
                move || {
                    Node::new()
                        .test_id("facet-rail-empty")
                        .aria(AriaProps::new().role(AriaRole::Status))
                        .style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .padding(t.spacing.sm)
                                .color(t.text.tertiary)
                                .font_size(t.typography.caption.size)
                        })
                        .child(Text("No filters available"))
                },
            );
            let group_list = For::new(
                move || rail.with_state(|s| s.groups().to_vec()),
                |g: &FacetGroup| g.id.clone(),
                move |group_sig: ReadSignal<FacetGroup>| {
                    render_facet_group(rail, group_sig, facet_href, toggle_opt, clear_group)
                },
            );
            Node::new()
                .test_id("facet-rail-groups")
                .data_slot("facet-rail-groups")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Column)
                        .gap(t.spacing.sm)
                        .width_pct(100.0)
                })
                .child(empty)
                .child(group_list)
        },
    );

    let aside_aria = OptTextProp::Derived(Box::new(move || {
        Some(
            aria_label_copy
                .get()
                .unwrap_or(Cow::Borrowed("Filter facets")),
        )
    }));

    Node::new()
        .test_id(test_id)
        .data_slot("facet-rail")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Complementary)
                .label(aside_aria),
        )
        .style(move || {
            let t = use_theme();
            let mut s = TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.sm)
                .padding(t.spacing.sm)
                .bg(t.surface.base)
                .border(1.0, t.border.default)
                .radius(t.radius.lg);
            if let Some(dir) = direction_copy.get() {
                s = s.direction(dir);
            }
            s.merge_opt(nv_style_copy.get().as_ref())
        })
        .child(mobile_toggle)
        .child(active_strip)
        .child(groups_panel)
}

fn render_active_chip_strip(
    rail: FacetRailHandle,
    clear_href: CopyProp<Option<Cow<'static, str>>>,
    facet_href: Option<Callback<(String, String, bool), String>>,
    toggle_opt: impl Fn(String, String) + Copy + 'static,
    clear_all: impl Fn() + Copy + 'static,
) -> impl View {
    let chips = For::new(
        move || rail.active_chips(),
        |c: &ActiveFilterChip| (c.group_id.clone(), c.value.clone()),
        move |chip_sig: ReadSignal<ActiveFilterChip>| {
            let chip = chip_sig.get();
            let gid = chip.group_id.clone();
            let val = chip.value.clone();
            let label = chip.label.clone();
            let remove_url = chip.remove_href.clone().or_else(|| {
                facet_href.and_then(|cb| {
                    cb.try_call((gid.clone(), val.clone(), true))
                        .filter(|u| !u.is_empty())
                })
            });
            let remove_mods = {
                #[cfg(feature = "linking")]
                {
                    if let Some(url) = remove_url.filter(|u| !u.is_empty()) {
                        ModifierList::new()
                            .with(crate::components::primitives::link_href_modifier(url))
                    } else {
                        ModifierList::new()
                    }
                }
                #[cfg(not(feature = "linking"))]
                {
                    let _ = remove_url;
                    ModifierList::new()
                }
            };

            let gid_press = gid.clone();
            let val_press = val.clone();
            let gid_key = gid.clone();
            let val_key = val.clone();
            let tid_chip = format!("facet-chip-{gid}-{val}");
            let tid_rm = format!("facet-chip-remove-{gid}-{val}");

            Node::new()
                .test_id(tid_chip)
                .data_slot("facet-rail-chip")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(4.0)
                        .padding_xy(8.0, 3.0)
                        .radius(t.radius.full)
                        .bg(t.status.accent.subtle)
                        .border(1.0, t.status.accent.border)
                        .color(t.status.accent.text)
                        .font_size(t.typography.caption.size)
                        .font_weight(500)
                })
                .child(Text(label.clone()))
                .child(
                    Node::new()
                        .test_id(tid_rm)
                        .with(remove_mods)
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label(format!("Remove {label}")),
                        )
                        .with(InteractionProps::new().focusable(true).tab_index(0i16))
                        .on_press(move |_| toggle_opt(gid_press.clone(), val_press.clone()))
                        .on_key(InteractionEvent::KeyDown, move |cx| {
                            if is_activation_key(cx.event()) {
                                cx.stop_propagation();
                                toggle_opt(gid_key.clone(), val_key.clone());
                            }
                        })
                        .style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .padding_xy(3.0, 0.0)
                                .radius(t.radius.full)
                                .cursor(CursorKind::Pointer)
                                .on_focus_visible_with(|p| {
                                    p.outline(2.0, t.border.focus).outline_offset(2.0)
                                })
                        })
                        .child(Text("×")),
                )
        },
    );

    let clear_mods = {
        #[cfg(feature = "linking")]
        {
            if let Some(url) = untrack(|| clear_href.get()).filter(|u| !u.is_empty()) {
                ModifierList::new().with(crate::components::primitives::link_href_modifier(
                    url.into_owned(),
                ))
            } else {
                ModifierList::new()
            }
        }
        #[cfg(not(feature = "linking"))]
        {
            let _ = clear_href;
            ModifierList::new()
        }
    };

    let clear_btn = Node::new()
        .test_id("facet-rail-clear-all")
        .data_slot("facet-rail-clear-all")
        .with(clear_mods)
        .aria(AriaProps::new().role(AriaRole::Button).label("Clear all filters"))
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_press(move |_| clear_all())
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.stop_propagation();
                clear_all();
            }
        })
        .style(move || {
            let t = use_theme();
            let bg = t.surface.subtle;
            let base = TypedStyle::new()
                .padding_xy(8.0, 3.0)
                .radius(t.radius.sm)
                .bg(bg)
                .border(1.0, t.border.default)
                .color(t.text.secondary)
                .font_size(t.typography.caption.size)
                .font_weight(500);
            with_pressable_states(base, &t, bg, false)
        })
        .child(Text("Clear all"));

    Node::new()
        .test_id("facet-rail-active-chips")
        .data_slot("facet-rail-active-chips")
        .aria(AriaProps::new().role(AriaRole::Group).label("Active filters"))
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(t.spacing.xs)
                .padding_bottom(t.spacing.xs)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
        })
        .child(chips)
        .child(clear_btn)
}
