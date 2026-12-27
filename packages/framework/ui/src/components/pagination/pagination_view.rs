//! Accessible server-backed [`Pagination`] navigation strip (`<nav aria-label="Pagination">`)
//! with smart ellipsis windows, `aria-current="page"`, compact mobile summary, and zero-JS SSR
//! `href` link fallbacks.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_reactive::{create_effect, untrack, Callback, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaCurrent, AriaRole, Display};
use nativeview_tables::LayoutDirection;
use nativeview_tables::StylePatchExt;
use nativeview_view::{
    component, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::pagination::state::{
    use_pagination, PageSlot, PaginationHandle, PaginationState,
};
use crate::components::roles::ControlColors;
use crate::parts::{is_activation_key, use_is_rtl};
use crate::theme::use_theme;

/// Accessible `<nav aria-label="Pagination">` control with bounded smart-ellipsis page slots,
/// `aria-current="page"`, compact mobile `"Page X of Y"` summary, and optional zero-JS SSR link
/// generation via `page_href`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Pagination(
    /// Optional external [`PaginationHandle`] from [`use_pagination`].
    #[prop(optional, strip_option)]
    handle: Option<PaginationHandle>,
    /// Pagination state used when `handle` is omitted (reactively synced when reactive).
    #[prop(default)]
    state: OptProp<PaginationState>,
    /// Number of sibling pages shown on each side of the current page (default `1`, clamped `<= 4`).
    #[prop(default = 1u8)]
    sibling_count: Prop<u8>,
    /// Show First and Last edge jump buttons alongside Previous and Next (default `false`).
    #[prop(default = false)]
    show_edges: Prop<bool>,
    /// Optional URL builder generating an SSR `href` for any 1-based page number when the `linking`
    /// feature is enabled, allowing plain links to work with zero JavaScript.
    #[prop(optional, strip_option, into)]
    page_href: Option<Callback<u64, String>>,
    /// Accessible label for the `<nav>` landmark (defaults to `"Pagination"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional explicit text/layout direction overriding ambient locale RTL.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Invoked whenever the user selects a new 1-based page number.
    #[prop(optional, strip_option, into)]
    on_page_change: Option<Callback<u64>>,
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
    let state_copy = state.into_copy();
    let sibling_copy = sibling_count.into_copy();
    let show_edges_copy = show_edges.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let direction_copy = direction.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let owns_handle = handle.is_none();
    let pager = handle.unwrap_or_else(|| {
        untrack(|| use_pagination(state_copy.get().unwrap_or_default()))
    });

    if owns_handle && state_copy.is_reactive() {
        create_effect(move || {
            if let Some(next) = state_copy.get() {
                pager.set_state(next);
            }
        });
    }

    let select_page = move |page: u64| {
        if pager.go_to(page)
            && let Some(cb) = on_page_change
        {
            let _ = cb.try_call(pager.state().current_page);
        }
    };

    let prev_href = reactive_page_href_mod(page_href, move || {
        let s = pager.state();
        s.has_prev
            .then(|| s.current_page.saturating_sub(1).max(1))
    });
    let next_href = reactive_page_href_mod(page_href, move || {
        let s = pager.state();
        s.has_next.then(|| s.current_page.saturating_add(1))
    });

    let first_btn = Show::new(show_edges_copy, move || {
        let first_href = reactive_page_href_mod(page_href, move || {
            pager.state().has_prev.then_some(1u64)
        });
        nav_step_button(
            "pagination-first",
            "First page",
            move || {
                if use_is_rtl(direction_copy.get()) {
                    "First »"
                } else {
                    "« First"
                }
            },
            move || !pager.state().has_prev,
            first_href,
            move || select_page(1),
        )
    });

    let last_btn = Show::new(
        move || show_edges_copy.get() && pager.state().total_pages().is_some_and(|n| n > 0),
        move || {
            let last_href = reactive_page_href_mod(page_href, move || {
                let s = pager.state();
                s.has_next.then(|| s.total_pages()).flatten()
            });
            nav_step_button(
                "pagination-last",
                "Last page",
                move || {
                    if use_is_rtl(direction_copy.get()) {
                        "« Last"
                    } else {
                        "Last »"
                    }
                },
                move || !pager.state().has_next,
                last_href,
                move || {
                    if let Some(last) = pager.state().total_pages() {
                        select_page(last);
                    }
                },
            )
        },
    );

    let prev_btn = nav_step_button(
        "pagination-prev",
        "Previous page",
        move || {
            if use_is_rtl(direction_copy.get()) {
                "Previous ›"
            } else {
                "‹ Previous"
            }
        },
        move || !pager.state().has_prev,
        prev_href,
        move || {
            if pager.prev_page()
                && let Some(cb) = on_page_change
            {
                let _ = cb.try_call(pager.state().current_page);
            }
        },
    );

    let next_btn = nav_step_button(
        "pagination-next",
        "Next page",
        move || {
            if use_is_rtl(direction_copy.get()) {
                "‹ Next"
            } else {
                "Next ›"
            }
        },
        move || !pager.state().has_next,
        next_href,
        move || {
            if pager.next_page()
                && let Some(cb) = on_page_change
            {
                let _ = cb.try_call(pager.state().current_page);
            }
        },
    );

    let page_slots_strip = Show::new(
        move || use_trait::<SizeClass>() != SizeClass::Compact,
        move || {
            let slots = For::new(
                move || {
                    pager
                        .state()
                        .page_slots(sibling_copy.get())
                        .into_iter()
                        .enumerate()
                        .collect::<Vec<(usize, PageSlot)>>()
                },
                |(idx, slot): &(usize, PageSlot)| match slot {
                    PageSlot::Page(p) => (0u8, *p),
                    PageSlot::Ellipsis => (1u8, *idx as u64),
                },
                move |entry_sig: ReadSignal<(usize, PageSlot)>| {
                    let (_, slot) = entry_sig.get();
                    render_page_slot(pager, slot, page_href, select_page)
                },
            );
            Node::new()
                .test_id("pagination-pages")
                .data_slot("pagination-pages")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                        .at_with(MediaQuery::compact(), |p| p.display(Display::None))
                })
                .child(slots)
        },
    );

    let compact_summary = Text(move || pager.state().summary_text())
        .test_id("pagination-summary")
        .data_slot("pagination-summary")
        .aria(AriaProps::new().role(AriaRole::Status))
        .style(move || {
            let t = use_theme();
            let compact = use_trait::<SizeClass>() == SizeClass::Compact;
            let show_summary = compact || pager.state().total_pages() == Some(0);
            let mut s = TypedStyle::new()
                .padding_xy(t.spacing.sm, 0.0)
                .color(t.text.secondary)
                .font_size(t.typography.label.size)
                .font_weight(500);
            if !show_summary {
                s = s
                    .display(Display::None)
                    .at_with(MediaQuery::compact(), |p| p.display(Display::Flex));
            }
            s
        });

    let nav_aria = OptTextProp::Derived(Box::new(move || {
        Some(aria_label_copy.get().unwrap_or(Cow::Borrowed("Pagination")))
    }));

    Node::new()
        .test_id(test_id)
        .data_slot("pagination")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Navigation).label(nav_aria))
        .style(move || {
            let t = use_theme();
            let mut s = TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.sm)
                .padding_xy(t.spacing.xs, t.spacing.xs);
            if let Some(dir) = direction_copy.get() {
                s = s.direction(dir);
            }
            s.merge_opt(nv_style_copy.get().as_ref())
        })
        .child(first_btn)
        .child(prev_btn)
        .child(page_slots_strip)
        .child(compact_summary)
        .child(next_btn)
        .child(last_btn)
}

fn render_page_slot(
    pager: PaginationHandle,
    slot: PageSlot,
    page_href: Option<Callback<u64, String>>,
    select_page: impl Fn(u64) + Copy + 'static,
) -> impl View {
    match slot {
        PageSlot::Ellipsis => Node::new()
            .data_slot("pagination-ellipsis")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .padding_xy(t.spacing.xs, 0.0)
                    .color(t.text.tertiary)
                    .font_size(t.typography.label.size)
            })
            .child(Text("…")),
        PageSlot::Page(page) => {
            let mods = {
                #[cfg(feature = "linking")]
                {
                    if let Some(cb) = page_href
                        && let Some(url) = cb.try_call(page).filter(|u| !u.is_empty())
                    {
                        ModifierList::new()
                            .with(crate::components::primitives::link_href_modifier(url))
                    } else {
                        ModifierList::new()
                    }
                }
                #[cfg(not(feature = "linking"))]
                {
                    ModifierList::new()
                }
            };

            let role = if page_href.is_some() {
                AriaRole::Link
            } else {
                AriaRole::Button
            };

            Node::new()
                .test_id(format!("pagination-page-{page}"))
                .data_slot("pagination-page")
                .with(mods)
                .aria(
                    AriaProps::new()
                        .role(role)
                        .label(format!("Page {page}"))
                        .current(move || {
                            (pager.state().current_page == page).then_some(AriaCurrent::Page)
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| select_page(page))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        select_page(page);
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let active = pager.state().current_page == page;
                    let (bg, fg, border) = if active {
                        let c = ControlColors::solid(&t, t.status.accent);
                        (c.bg, c.fg, c.border)
                    } else {
                        (ColorRgba::TRANSPARENT, t.text.primary, t.border.default)
                    };
                    let min_dim = t.scaled_control_px(32.0);
                    let base = TypedStyle::new()
                        .min_width_px(min_dim)
                        .min_height_px(min_dim)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .padding_xy(t.spacing.sm, 4.0)
                        .radius(t.radius.sm)
                        .bg(bg)
                        .border(1.0, border)
                        .color(fg)
                        .font_size(t.typography.label.size)
                        .font_weight(if active { 600 } else { 500 });
                    with_pressable_states(base, &t, bg, false)
                })
                .child(Text(format!("{page}")))
        }
    }
}

fn nav_step_button(
    tid: &'static str,
    aria_label: &'static str,
    label: impl Fn() -> &'static str + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    href_mod: ModifierList,
    on_activate: impl Fn() + Copy + 'static,
) -> impl View {
    Node::new()
        .test_id(tid)
        .data_slot(tid)
        .with(href_mod)
        .aria(AriaProps::new().role(AriaRole::Button).label(aria_label))
        .with(
            InteractionProps::new()
                .disabled(disabled)
                .focusable(move || !disabled())
                .tab_index(move || Some(if disabled() { -1i16 } else { 0i16 })),
        )
        .on_press(move |_| {
            if !disabled() {
                on_activate();
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if !disabled() && is_activation_key(cx.event()) {
                cx.stop_propagation();
                on_activate();
            }
        })
        .style(move || {
            let t = use_theme();
            let is_dis = disabled();
            let bg = t.surface.base;
            let base = TypedStyle::new()
                .min_height_px(t.scaled_control_px(32.0))
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_xy(t.spacing.sm, 4.0)
                .radius(t.radius.sm)
                .bg(bg)
                .border(1.0, t.border.default)
                .color(if is_dis {
                    t.text.tertiary
                } else {
                    t.text.primary
                })
                .font_size(t.typography.label.size)
                .font_weight(500);
            with_pressable_states(base, &t, bg, is_dis)
        })
        .child(Text(label))
}

#[cfg(feature = "linking")]
fn reactive_page_href_mod(
    page_href: Option<Callback<u64, String>>,
    target_page: impl Fn() -> Option<u64> + 'static,
) -> ModifierList {
    let Some(cb) = page_href else {
        return ModifierList::new();
    };
    let derived = Prop::Derived(Box::new(move || {
        target_page().and_then(|p| cb.try_call(p).filter(|u| !u.is_empty()))
    }));
    ModifierList::new().with(nativeview_view::table_effect(
        derived,
        |tx, node, href: &Option<String>| {
            if let Some(url) = href {
                let row = nativeview_linking::LinkValue {
                    href: url.clone(),
                    target: nativeview_linking::LinkTarget::Default,
                    rel: nativeview_linking::LinkRel::EMPTY,
                };
                row.write(tx, node);
            } else if tx.store().has::<nativeview_linking::Link>(node) {
                tx.detach::<nativeview_linking::Link>(node);
            }
        },
    ))
}

#[cfg(not(feature = "linking"))]
fn reactive_page_href_mod(
    _page_href: Option<Callback<u64, String>>,
    _target_page: impl Fn() -> Option<u64> + 'static,
) -> ModifierList {
    ModifierList::new()
}
