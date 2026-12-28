//! Collapsible nested [`SidebarSubgroup`] branches and compact [`SidebarSearchTrigger`] for
//! [`crate::Sidebar`].

use std::borrow::Cow;

use nativeview_primitives::glide::glide_target_mod_visible;
use nativeview_primitives::sidebar::{self as prim_sidebar, SidebarContext, use_sidebar};
use nativeview_reactive::{Callback, untrack};
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::tables::{AriaTriState, Display};
use nativeview_view::{
    AnyView, ChildrenFn, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View, component,
    use_style_env,
};

use crate::components::layout::sidebar::items::{SidebarItem, wrap_rail_tooltip};
use crate::components::layout::sidebar::shell::{resolve_sidebar_slots, use_sidebar_visual_config};
use crate::parts::use_instance_id;
use crate::recipes::SidebarRecipeProps;
use crate::theme::use_theme;
#[cfg(feature = "icons")]
use crate::{Icon, IconSize, IconSource};

/// Collapsible nested sidebar branch (e.g., `Projects` expanding into `SSO rollout`,
/// `Billing revamp`, `Audit export`).
///
/// - When `selectable == true` (default), renders a full-row anchored header containing a primary
///   navigation row (selects `value` without unexpectedly folding an already-open branch) paired
///   with an independent disclosure chevron button (`aria-expanded` + `aria-controls`) that
///   expands/collapses the branch without clobbering the active child — so collapsing `Projects`
///   while `Billing revamp` is active smoothly glides the selection pill up onto `Projects` and
///   glides it right back down upon re-expansion.
/// - When `selectable == false`, renders a single disclosure-only row that toggles expansion on
///   press or `Enter`/`Space`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SidebarSubgroup(
    #[prop(into)] value: String,
    label: TextProp,
    #[prop(optional, strip_option)] icon: Option<AnyView>,
    #[prop(optional, strip_option)] badge: Option<AnyView>,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = true)] selectable: bool,
    /// When `true` and `selectable == true`, pressing the primary navigation label also toggles
    /// expansion in addition to the dedicated chevron button (defaults to `false` so navigating to
    /// an open parent does not unexpectedly collapse its children).
    #[prop(default = false)]
    toggle_on_press: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = use_sidebar();
    let cfg = use_sidebar_visual_config();
    let slot_chevron = cfg.slots.chevron;
    let slot_sublist = cfg.slots.sublist;
    let is_controlled = !matches!(open, OptProp::Static(None));
    let open_copy = open.into_copy();
    let dis_copy = disabled.into_copy();
    let label_copy = label.into_copy();

    let tid_opt = untrack(|| test_id.get()).map(Cow::into_owned);
    let sublist_id = use_instance_id(
        "nv-sidebar-sublist",
        tid_opt
            .as_deref()
            .map(|t| format!("{t}-sublist"))
            .as_deref(),
    );

    let v_exp = value.clone();
    let ctx_exp = ctx.clone();
    let is_open = move || {
        if ctx_exp.as_ref().is_some_and(SidebarContext::is_rail) {
            return false;
        }
        if is_controlled {
            open_copy.get().unwrap_or(false)
        } else {
            ctx_exp.as_ref().is_some_and(|c| c.is_expanded(&v_exp))
        }
    };

    let is_open_chev = is_open.clone();
    let ctx_chev_dir = ctx.clone();
    let chevron_inner: AnyView = {
        #[cfg(feature = "icons")]
        {
            AnyView::new(
                Icon::new(IconSource::from_stroked_paths(
                    24.0,
                    24.0,
                    2.0,
                    &["M9 6l6 6-6 6"],
                ))
                .size(IconSize::Px(13.0)),
            )
        }
        #[cfg(not(feature = "icons"))]
        {
            AnyView::new(Text("›"))
        }
    };
    let chevron_glyph = Node::new()
        .data_slot("sidebar-chevron")
        .class(move || {
            let resolved = resolve_sidebar_slots(&SidebarRecipeProps::default());
            resolved.chevron.merge(slot_chevron.clone())
        })
        .style(move || {
            let env = use_style_env();
            let is_rtl = ctx_chev_dir
                .as_ref()
                .map_or(env.is_rtl, SidebarContext::is_rtl);
            let deg = if is_open_chev() {
                90.0
            } else if is_rtl {
                180.0
            } else {
                0.0
            };
            let s = TypedStyle::new().rotate(deg);
            if env.reduced_motion {
                s
            } else {
                s.transition_transform().spring_snappy()
            }
        })
        .child(chevron_inner);

    let toggle_subgroup = {
        let v_tog = value.clone();
        let ctx_tog = ctx.clone();
        Callback::new(move |()| {
            if untrack(|| dis_copy.get())
                || ctx_tog.as_ref().is_some_and(|c| untrack(|| c.is_rail()))
            {
                return;
            }
            if is_controlled {
                if let Some(cb) = on_open_change {
                    let next = !untrack(|| open_copy.get().unwrap_or(false));
                    let _ = cb.try_call(next);
                }
            } else if let Some(ref c) = ctx_tog {
                let _ = c.toggle_expanded(&v_tog);
            }
        })
    };

    let header: AnyView = if selectable {
        let header_press = Callback::new(move |()| {
            if toggle_on_press {
                let _ = toggle_subgroup.try_call(());
            }
            if let Some(cb) = on_press {
                let _ = cb.try_call(());
            }
        });

        let mut item_b = SidebarItem::builder()
            .value(value.clone())
            .label(TextProp::Derived(Box::new(move || label_copy.get())))
            .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
            .selectable(true)
            .has_children(true)
            .attach_glide_target(false)
            .class(tw!("flex-1 min-w-0"))
            .on_press(header_press);
        if let Some(ic) = icon {
            item_b = item_b.icon(ic);
        }
        if let Some(bg) = badge {
            item_b = item_b.badge(bg);
        }
        if let Some(ref tid) = tid_opt {
            item_b = item_b.test_id(format!("{tid}-header"));
        }

        let is_open_aria = is_open;
        let ctx_chev_rail = ctx.clone();
        let mut toggle_b = nativeview_primitives::Pressable::builder()
            .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
            .aria_expanded(OptProp::Derived(Box::new(move || {
                Some(if is_open_aria() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            })))
            .aria_controls(sublist_id.clone())
            .accessibility_label(OptTextProp::Derived(Box::new(move || {
                Some(Cow::Owned(format!("Toggle {}", label_copy.get())))
            })))
            .data_slot("sidebar-subgroup-toggle")
            .class(tw!("relative z-[1] shrink-0 w-6 h-6 mr-1 rounded-md flex items-center justify-center bg-transparent border-0 text-muted-foreground hover:text-foreground hover:bg-foreground/5 cursor-pointer focus-visible:ring-2 focus-visible:ring-ring"))
            .nv_style(OptProp::Derived(Box::new(move || {
                let rail = ctx_chev_rail.as_ref().is_some_and(SidebarContext::is_rail);
                rail.then(|| TypedStyle::new().display(Display::None))
            })))
            .on_press(toggle_subgroup)
            .children(AnyView::new(chevron_glyph));
        if let Some(ref tid) = tid_opt {
            toggle_b = toggle_b.test_id(format!("{tid}-toggle"));
        }

        // Single visibility-aware anchor target on the outer composite row so active & hover pills
        // span both navigation label and disclosure chevron without nesting `<button>` inside
        // `<button>`, and nested selectable subgroups cleanly unregister when an outer branch
        // collapses. Wrapped in Rail-mode tooltip so top-level subgroups remain labeled in Rail.
        let row_view = AnyView::new(
            Node::new()
                .data_slot("sidebar-subgroup-row")
                .class(tw!(
                    "relative z-[1] flex-row items-center w-full rounded-lg"
                ))
                .with(glide_target_mod_visible(
                    value.clone(),
                    Prop::Derived(Box::new(move || dis_copy.get())),
                    prim_sidebar::current_sidebar_visible(),
                ))
                .child(item_b.build())
                .child(toggle_b.build()),
        );
        wrap_rail_tooltip(ctx.clone(), &value, label_copy, row_view)
    } else {
        // Non-selectable disclosure-only group header: `prim_sidebar::Item` toggles expansion
        // exactly once on press / `Enter` / `Space`.
        let is_open_aria = is_open;
        let mut item_b = SidebarItem::builder()
            .value(value.clone())
            .label(TextProp::Derived(Box::new(move || label_copy.get())))
            .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
            .selectable(false)
            .has_children(true)
            .aria_expanded(OptProp::Derived(Box::new(move || {
                Some(if is_open_aria() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            })))
            .aria_controls(sublist_id.clone())
            .trailing(AnyView::new(chevron_glyph));
        if let Some(ic) = icon {
            item_b = item_b.icon(ic);
        }
        if let Some(bg) = badge {
            item_b = item_b.badge(bg);
        }
        if let Some(cb) = on_press {
            item_b = item_b.on_press(cb);
        }
        if let Some(ref tid) = tid_opt {
            item_b = item_b.test_id(format!("{tid}-header"));
        }
        AnyView::new(item_b.build())
    };

    let sublist_class = Prop::Derived(Box::new(move || {
        let resolved = resolve_sidebar_slots(&SidebarRecipeProps::default());
        resolved.sublist.merge(slot_sublist.clone())
    }));

    let ctx_guide = ctx;
    let mut sub_b = prim_sidebar::Subgroup::builder()
        .value(value)
        .default_open(default_open)
        .sublist_id(sublist_id)
        .test_id(test_id)
        .class(class)
        .sublist_class(sublist_class)
        .nv_style(nv_style)
        .header(header)
        .children(ChildrenFn::new(move || {
            let inner = children.call();
            let ctx_dir = ctx_guide.clone();
            AnyView::new(
                Node::new()
                    .data_slot("sidebar-sublist-inner")
                    .class(tw!("flex-col gap-0.5"))
                    .style(move || {
                        // Read `use_theme()` inside the reactive style closure so Light/Dark
                        // polarity switches update the tree guide border immediately, and mirror
                        // start-edge indentation + hairline border for RTL.
                        let theme = use_theme();
                        let env = use_style_env();
                        let is_rtl = ctx_dir.as_ref().map_or(env.is_rtl, SidebarContext::is_rtl);
                        let mut s = TypedStyle::new().border_color(theme.border.default);
                        s = if is_rtl {
                            s.margin_right(18.0)
                                .padding_right(10.0)
                                .border_right_width(1.0)
                        } else {
                            s.margin_left(18.0)
                                .padding_left(10.0)
                                .border_left_width(1.0)
                        };
                        if !env.reduced_motion {
                            s = s
                                .starting_opacity(0.0)
                                .transition_opacity()
                                .duration_ms(140)
                                .ease_out();
                        }
                        s
                    })
                    .child(inner),
            )
        }));

    if is_controlled {
        sub_b = sub_b.open(OptProp::Derived(Box::new(move || open_copy.get())));
    }
    if let Some(cb) = on_open_change {
        sub_b = sub_b.on_open_change(cb);
    }
    sub_b.build()
}

/// Compact search-bar trigger styled for [`crate::SidebarHeader`] (with placeholder label and
/// optional keyboard shortcut hint such as `"⌘K"`), automatically collapsing into a centered
/// search icon in [`nativeview_primitives::SidebarMode::Rail`] mode.
#[component]
pub fn SidebarSearchTrigger(
    #[prop(default = "Search")] placeholder: TextProp,
    #[prop(default)] shortcut_hint: OptTextProp,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctx = use_sidebar();
    let class_copy = class.into_copy();
    let ph_copy = placeholder.into_copy();
    let hint_copy = shortcut_hint.into_copy();
    let ctx_rail = ctx.clone();
    let is_rail = move || ctx_rail.as_ref().is_some_and(SidebarContext::is_rail);

    let is_rail_btn = is_rail.clone();
    let is_rail_text = is_rail;

    let search_icon: AnyView = {
        #[cfg(feature = "icons")]
        {
            AnyView::new(
                Node::new()
                    .class(tw!(
                        "shrink-0 flex items-center justify-center text-muted-foreground"
                    ))
                    .child(
                        Icon::new(IconSource::from_stroked_paths(
                            24.0,
                            24.0,
                            1.85,
                            &["M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14Z", "M21 21l-4.35-4.35"],
                        ))
                        .size(IconSize::Px(14.0)),
                    ),
            )
        }
        #[cfg(not(feature = "icons"))]
        {
            AnyView::new(Text("⌕").class(tw!("text-sm text-muted-foreground shrink-0")))
        }
    };

    let mut b = nativeview_primitives::Pressable::builder()
        .accessibility_label(OptTextProp::Derived(Box::new(move || Some(ph_copy.get()))))
        .test_id(test_id)
        .data_slot("sidebar-search-trigger")
        .class(move || {
            let base = if is_rail_btn() {
                tw!("flex-row items-center justify-center w-full h-9 rounded-lg border border-transparent bg-transparent hover:bg-foreground/5 active:bg-foreground/10 cursor-pointer focus-visible:ring-2 focus-visible:ring-ring")
            } else {
                tw!("flex-row items-center gap-2 w-full h-8 px-2.5 rounded-lg border border-border bg-card shadow-xs hover:bg-foreground/5 cursor-pointer focus-visible:ring-2 focus-visible:ring-ring")
            };
            base.merge(class_copy.get())
        })
        .nv_style(nv_style)
        .children(AnyView::new((
            search_icon,
            Show::new(
                Prop::Derived(Box::new(move || !is_rail_text())),
                move || {
                    let hc = hint_copy;
                    let has_hint = hc.is_reactive() || untrack(|| hc.get().is_some());
                    let hint_view: AnyView = if has_hint {
                        AnyView::new(
                            Text(move || hc.get().unwrap_or(Cow::Borrowed("")))
                                .data_slot("sidebar-search-kbd")
                                .class(tw!("text-xs px-1.5 py-0.5 rounded bg-subtle text-muted-foreground shrink-0 tabular-nums")),
                        )
                    } else {
                        AnyView::new(())
                    };
                    Node::new()
                        .class(tw!("flex-row items-center justify-between flex-1 min-w-0 gap-2"))
                        .child(
                            Text(move || ph_copy.get())
                                .class(tw!("text-sm text-muted-foreground")),
                        )
                        .child(hint_view)
                },
            ),
        )));

    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    wrap_rail_tooltip(ctx, "search", ph_copy, AnyView::new(b.build()))
}
