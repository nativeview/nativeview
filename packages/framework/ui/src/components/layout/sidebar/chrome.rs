//! Pinned chrome and content landmarks for [`crate::SidebarLayout`]: [`SidebarHeader`],
//! [`SidebarFooter`], [`SidebarContent`], and [`SidebarTrigger`].

use std::borrow::Cow;

use nativeview_primitives::sidebar::{self as prim_sidebar, SidebarContext, use_sidebar};
use nativeview_reactive::{
    CopyProp, LocalSignal, StoredValue, Task, create_effect, on_cleanup, spawn, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle, tw};
#[cfg(not(feature = "icons"))]
use nativeview_view::Text;
use nativeview_view::{
    AnyView, ModifierList, OptProp, OptTextProp, Prop, View, component, use_style_env,
};

use crate::components::layout::sidebar::items::wrap_rail_tooltip_inline;
use crate::components::layout::sidebar::shell::{resolve_sidebar_slots, use_sidebar_visual_config};
use crate::recipes::{SidebarRecipeProps, merge_slot_and_class};
use crate::theme::use_theme;
#[cfg(feature = "icons")]
use crate::{Icon, IconSize, IconSource};

/// Latches `Visibility::Visible` for `exit_ms` when `visible` transitions `true -> false` so
/// opacity/slide/collapse exit transitions play to completion instead of vanishing at Frame 0,
/// while snapping immediately under `prefers-reduced-motion`.
pub fn use_exit_visibility_latch(
    visible: impl Fn() -> bool + 'static,
    exit_ms: u32,
) -> LocalSignal<bool> {
    let shown = LocalSignal::new(untrack(&visible));
    let hide_task: StoredValue<Option<Task>> = StoredValue::new(None);
    on_cleanup(move || {
        let _ = hide_task.try_write(|slot| {
            if let Some(t) = slot.take() {
                t.cancel();
            }
        });
    });
    create_effect(move || {
        let cur = visible();
        let _ = hide_task.try_write(|slot| {
            if let Some(t) = slot.take() {
                t.cancel();
            }
        });
        if cur {
            if !untrack(|| shown.get()) {
                let _ = shown.try_set(true);
            }
        } else if untrack(|| shown.get()) {
            if exit_ms == 0 || untrack(|| use_style_env().reduced_motion) {
                let _ = shown.try_set(false);
            } else {
                let task = spawn(async move {
                    nativeview_timer::sleep_ms(exit_ms).await;
                    let _ = shown.try_set(false);
                });
                let _ = hide_task.try_set(task);
            }
        }
    });
    shown
}

fn render_sidebar_edge(
    is_header: bool,
    test_id: OptTextProp,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: AnyView,
) -> AnyView {
    let ctx = use_sidebar();
    let cfg = use_sidebar_visual_config();
    let class_copy = class.into_copy();
    let slot_override = if is_header {
        cfg.slots.header
    } else {
        cfg.slots.footer
    };
    let cls = move || {
        let is_rail = ctx.as_ref().is_some_and(SidebarContext::is_rail);
        let resolved = resolve_sidebar_slots(&SidebarRecipeProps {
            indicator: cfg.indicator_style,
            rail: is_rail,
            active: false,
            disabled: false,
        });
        let base = if is_header {
            resolved.header
        } else {
            resolved.footer
        };
        merge_slot_and_class(base, slot_override.clone(), class_copy.get())
    };
    if is_header {
        AnyView::new(
            prim_sidebar::Header::builder()
                .test_id(test_id)
                .class(cls)
                .nv_style(nv_style)
                .with(with)
                .children(children)
                .build(),
        )
    } else {
        AnyView::new(
            prim_sidebar::Footer::builder()
                .test_id(test_id)
                .class(cls)
                .nv_style(nv_style)
                .with(with)
                .children(children)
                .build(),
        )
    }
}

/// Pinned non-scrolling header region at the top of a [`crate::Sidebar`].
#[component]
pub fn SidebarHeader(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    render_sidebar_edge(true, test_id, class, nv_style, with, children)
}

/// Pinned non-scrolling footer region at the bottom of a [`crate::Sidebar`].
#[component]
pub fn SidebarFooter(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    render_sidebar_edge(false, test_id, class, nv_style, with, children)
}

/// Main workspace content landmark adjacent to [`crate::Sidebar`].
#[component]
pub fn SidebarContent(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let cfg = use_sidebar_visual_config();
    let class_copy = class.into_copy();
    let slot_content = cfg.slots.content;

    prim_sidebar::Content::builder()
        .accessibility_label(accessibility_label)
        .test_id(test_id)
        .class(move || {
            let resolved = resolve_sidebar_slots(&SidebarRecipeProps::default());
            merge_slot_and_class(resolved.content, slot_content.clone(), class_copy.get())
        })
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Accessible icon button toggling the enclosing [`crate::SidebarLayout`]'s collapse state or
/// mobile drawer (`aria-expanded`, `aria-controls`).
#[component]
pub fn SidebarTrigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option)] children: Option<AnyView>,
) -> impl View {
    let ctx = use_sidebar();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let label_copy = match accessibility_label {
        OptTextProp::Static(None) => OptTextProp::Static(Some(Cow::Borrowed("Toggle sidebar"))),
        other => other,
    }
    .into_copy();
    let tip_label =
        CopyProp::from_derived(move || label_copy.get().unwrap_or(Cow::Borrowed("Toggle sidebar")));
    let content = children.unwrap_or_else(|| {
        #[cfg(feature = "icons")]
        {
            let _ = &ctx;
            AnyView::new(
                Icon::new(IconSource::from_stroked_paths(
                    24.0,
                    24.0,
                    1.75,
                    &[
                        "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z",
                        "M9 3v18",
                    ],
                ))
                .size(IconSize::Px(15.0)),
            )
        }
        #[cfg(not(feature = "icons"))]
        {
            let ctx_icon = ctx.clone();
            AnyView::new(
                Text(move || {
                    let open = ctx_icon.as_ref().is_none_or(SidebarContext::is_open);
                    if open { "◧" } else { "☰" }
                })
                .class(tw!("text-sm text-muted-foreground")),
            )
        }
    });

    let btn_view = AnyView::new(
        prim_sidebar::Trigger::builder()
            .disabled(disabled)
            .accessibility_label(OptTextProp::Derived(Box::new(move || label_copy.get())))
            .test_id(test_id)
            .class(move || {
                tw!("inline-flex items-center justify-center w-8 h-8 rounded-md border border-transparent bg-transparent hover:bg-foreground/5 active:bg-foreground/10 cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1")
                    .merge(class_copy.get())
            })
            .nv_style(OptProp::Derived(Box::new(move || {
                let theme = use_theme();
                let mut s = TypedStyle::new().color(theme.text.secondary);
                if let Some(ref extra) = nv_copy.get() {
                    s.merge(extra);
                }
                Some(s)
            })))
            .with(with)
            .children(content)
            .build(),
    );

    wrap_rail_tooltip_inline(ctx, "toggle", tip_label, btn_view)
}
