//! Accessible styled [`EmojiPicker`] composed directly over
//! [`nativeview_primitives::emoji_picker`]: category `tablist`, IME-safe fuzzy search input,
//! Fitzpatrick skin-tone `radiogroup`, bounded MRU recents strip, 2D roving keyboard ARIA `grid`
//! with RTL arrow flipping, live hover/focus preview bar, theme tokens, and reduced-motion support.

pub use nativeview_primitives::emoji_picker::{
    DEFAULT_EMOJI_COLUMNS, DEFAULT_MAX_RECENT_EMOJIS, EMOJI_CATALOG, EmojiCategory, EmojiEntry,
    EmojiPickerAction, EmojiPickerHandle, EmojiPickerState, SkinTone, apply_skin_tone,
    find_emoji_by_glyph, find_emoji_by_shortcode, find_emoji_index_by_shortcode, use_emoji_picker,
};

#[cfg(feature = "text-input")]
use std::borrow::Cow;
#[cfg(feature = "text-input")]
use std::rc::Rc;

#[cfg(feature = "text-input")]
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
#[cfg(feature = "text-input")]
use nativeview_interop::traits::{ReducedMotion, use_trait};
#[cfg(feature = "text-input")]
use nativeview_primitives::is_ime_composition_event;
#[cfg(feature = "text-input")]
use nativeview_reactive::{Callback, LocalSignal, Memo, ReadSignal, untrack};
#[cfg(feature = "text-input")]
use nativeview_style::{StyleSpec, TypedStyle, tw};
#[cfg(feature = "text-input")]
use nativeview_tables::LayoutDirection;
#[cfg(feature = "text-input")]
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, Interaction, TextAlign};
#[cfg(feature = "text-input")]
use nativeview_view::{
    AnyView, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp,
    TypedEventModifier, View, component,
};

#[cfg(feature = "text-input")]
use crate::components::inputs::text::NativeTextInput;
#[cfg(feature = "text-input")]
use crate::components::layout::Separator;
#[cfg(feature = "text-input")]
use crate::parts::emoji_picker::{
    build_emoji_grid, build_skin_tone_radiogroup, has_shortcut_modifier,
};
#[cfg(feature = "text-input")]
use crate::parts::{InteractionProps, RovingFocusRequest, use_instance_id, use_is_rtl};
#[cfg(feature = "text-input")]
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
#[cfg(feature = "text-input")]
use crate::theme::use_theme;

/// Accessible styled Emoji Picker with category `tablist`, IME-safe fuzzy search, Fitzpatrick
/// skin-tone selector, bounded MRU recents strip, 2D roving keyboard ARIA `grid` with RTL arrow
/// flipping, hover/focus preview bar, and light/dark/high-contrast theme tokens.
#[cfg(feature = "text-input")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn EmojiPicker(
    #[prop(optional)] handle: Option<EmojiPickerHandle>,
    #[prop(default = DEFAULT_EMOJI_COLUMNS)] columns: usize,
    #[prop(default = DEFAULT_MAX_RECENT_EMOJIS)] max_recents: usize,
    #[prop(default)] default_skin_tone: SkinTone,
    #[prop(default)] initial_recents: Vec<String>,
    #[prop(default = true)] show_search: bool,
    #[prop(default = true)] show_recents_strip: bool,
    #[prop(default = true)] show_skin_tone: bool,
    #[prop(default = true)] show_preview: bool,
    #[prop(default = "Search emoji...")] search_placeholder: TextProp,
    #[prop(default = "No matching emoji")] empty_message: TextProp,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_select_entry: Option<
        Callback<(&'static EmojiEntry, String)>,
    >,
    #[prop(optional, strip_option, into)] on_skin_tone_change: Option<Callback<SkinTone>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Emoji picker")] accessibility_label: TextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let picker = handle.unwrap_or_else(|| {
        let refs: Vec<&str> = initial_recents.iter().map(String::as_str).collect();
        EmojiPickerHandle::new(
            EmojiPickerState::new()
                .with_columns(columns)
                .with_max_recents(max_recents)
                .with_skin_tone(default_skin_tone)
                .with_initial_recents(&refs),
        )
    });

    let dir_copy = direction.into_copy();
    let placeholder_copy = search_placeholder.into_copy();
    let empty_copy = empty_message.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-emoji-picker", tid_init.as_deref());
    let search_id = format!("{base_id}-search");
    let grid_id = format!("{base_id}-grid");
    let preview_id = format!("{base_id}-preview");

    let hovered_catalog = LocalSignal::new(Option::<usize>::None);
    let grid_focus = RovingFocusRequest::new();
    let tab_focus = RovingFocusRequest::new();

    let commit_selection = Callback::new(move |catalog_idx: usize| {
        if let Some((entry, glyph)) = picker.select_catalog(catalog_idx) {
            let owned = glyph.into_owned();
            if let Some(cb) = on_select {
                let _ = cb.try_call(owned.clone());
            }
            if let Some(cb) = on_select_entry {
                let _ = cb.try_call((entry, owned));
            }
        }
    });

    // Category tablist: keep `s.category() == cat` as `tab_index = 0` even while searching so the
    // tablist remains reachable in Tab order.
    let tab_nodes: Vec<Node> = EmojiCategory::ALL
        .iter()
        .copied()
        .map(|cat| {
            let tab_tid = format!("{base_id}-tab-{}", cat.id());
            let is_tab_stop = Memo::new(move || picker.category() == cat);
            let is_active = Memo::new(move || {
                picker
                    .with(|s| !s.is_searching() && s.category() == cat)
                    .unwrap_or(false)
            });
            Node::new()
                .test_id(tab_tid)
                .data_slot("emoji-category-tab")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Tab)
                        .label(cat.label())
                        .selected(move || {
                            Some(if is_active.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(
                    InteractionProps::new()
                        .focusable(true)
                        .tab_index(move || if is_tab_stop.get() { 0i16 } else { -1i16 }),
                )
                .with(tab_focus.follow(move || is_tab_stop.get()))
                .style(move || {
                    let theme = use_theme();
                    let active = is_active.get();
                    let reduced = use_trait::<ReducedMotion>();
                    let mut st = TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .min_width_px(theme.scaled_control_px(32.0))
                        .min_height_px(theme.scaled_control_px(32.0))
                        .padding_xy(theme.spacing.xs, theme.spacing.xs)
                        .cursor(CursorKind::Pointer)
                        .surface(TypedSurfaceStyle {
                            background: if active {
                                theme.status.accent.subtle
                            } else {
                                ColorRgba::TRANSPARENT
                            },
                            border_width: 1.0,
                            border_color: if active {
                                theme.border.focus
                            } else {
                                ColorRgba::TRANSPARENT
                            },
                            border_radius: theme.radius.sm,
                            opacity: 1.0,
                            box_shadow: None,
                        });
                    if !reduced {
                        st = st.transition_opacity();
                    }
                    st
                })
                .on_press(move |_| {
                    let _ = hovered_catalog.try_set(None);
                    picker.set_category(cat);
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    if is_ime_composition_event(ev) || has_shortcut_modifier(ev) {
                        return;
                    }
                    let rtl = untrack(|| use_is_rtl(dir_copy.get()));
                    match ev.key() {
                        "ArrowRight" | "ArrowLeft" | "Home" | "End" => {
                            let key = ev.key();
                            let _ = picker.write(|s| match key {
                                "Home" => s.set_category(EmojiCategory::Recent),
                                "End" => s.set_category(EmojiCategory::Symbols),
                                _ => s.step_category(if key == "ArrowRight" { 1 } else { -1 }, rtl),
                            });
                            let _ = hovered_catalog.try_set(None);
                            tab_focus.request();
                            cx.prevent_default();
                            cx.stop_propagation();
                        }
                        "Enter" | " " => {
                            cx.stop_propagation();
                            picker.set_category(cat);
                        }
                        _ => {}
                    }
                })
                .child(Text(cat.icon()).style(move || {
                    let theme = use_theme();
                    TypedStyle::new().text_style(TypedTextStyle {
                        color: theme.text.primary,
                        font_size: theme.typography.ui.size,
                        font_weight: 500,
                        text_align: TextAlign::Center,
                        opacity: 1.0,
                    })
                }))
        })
        .collect();

    let mut tablist = Node::new()
        .test_id(format!("{base_id}-tablist"))
        .data_slot("emoji-tablist")
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label("Emoji categories"),
        )
        .class(tw!("flex flex-row items-center gap-1 overflow-x-auto pb-1"));
    for t in tab_nodes {
        tablist = tablist.child(t);
    }

    // Search field (IME-safe; derives value directly from `picker.query()` without a second signal).
    let search_bar = show_search.then(|| {
        let sid = search_id.clone();
        NativeTextInput::builder()
            .id(sid.clone())
            .test_id(sid)
            .data_slot("emoji-search")
            .with(ModifierList::new().with(grid_focus.follow(move || {
                picker.with(|s| s.visible_len() == 0).unwrap_or(false)
            })))
            .value(TextProp::Derived(Box::new(move || Cow::Owned(picker.query()))))
            .placeholder(OptTextProp::Derived(Box::new(move || {
                Some(placeholder_copy.get())
            })))
            .accessibility_label("Search emoji")
            .class(tw!("w-full min-w-0 min-h-9 px-3 py-1.5 rounded-md border hc:border-2 border-input bg-surface text-foreground text-sm focus:ring-2 focus:ring-ring"))
            .on_composition_start(move |_: String| {
                let _ = picker.write(|s| s.set_composing(true));
            })
            .on_composition_end(move |_: String| {
                // CompositionEnd carries only the composing/committed slice (or "" on cancel);
                // re-filter the existing full buffer here while paired `Change` updates text.
                picker.finish_composition();
            })
            .on_change(move |next: String| {
                picker.set_query(&next);
            })
            .on_key_down(Rc::new(move |cx| {
                let ev = cx.event();
                if is_ime_composition_event(ev) || has_shortcut_modifier(ev) {
                    return;
                }
                match ev.key() {
                    "Escape" if !picker.with_untracked(|s| s.query().is_empty()).unwrap_or(true) => {
                        cx.prevent_default();
                        cx.stop_propagation();
                        picker.clear_query();
                    }
                    "ArrowDown"
                        if picker
                            .with_untracked(|s| s.visible_len() > 0)
                            .unwrap_or(false) =>
                    {
                        cx.prevent_default();
                        cx.stop_propagation();
                        let _ = picker.write(|s| s.set_focused(0));
                        grid_focus.request();
                    }
                    "Enter" => {
                        if let Some((entry, glyph)) =
                            untrack(|| picker.write(EmojiPickerState::select_focused)).flatten()
                        {
                            cx.prevent_default();
                            cx.stop_propagation();
                            let owned = glyph.into_owned();
                            if let Some(cb) = on_select {
                                let _ = cb.try_call(owned.clone());
                            }
                            if let Some(cb) = on_select_entry {
                                let _ = cb.try_call((entry, owned));
                            }
                        }
                    }
                    _ => {}
                }
            }))
            .build()
    });

    // Optional bounded MRU recents strip reading `s.columns()` dynamically from the handle.
    let recents_strip = show_recents_strip.then(|| {
        let strip_tid = format!("{base_id}-recents");
        let recent_base = base_id.clone();
        Show::new(
            move || {
                picker
                    .with(|s| {
                        !s.is_searching()
                            && s.category() != EmojiCategory::Recent
                            && !s.recents().is_empty()
                    })
                    .unwrap_or(false)
            },
            move || {
                let tid = strip_tid.clone();
                let recent_id = recent_base.clone();
                let recent_ids = Prop::Derived(Box::new(move || {
                    picker
                        .with(|s| {
                            let cap = s.columns().max(1);
                            s.recents().iter().take(cap).copied().collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                }));
                Node::new()
                    .test_id(tid)
                    .data_slot("emoji-recents")
                    .class(tw!("flex flex-col gap-1"))
                    .child(Text("Recent").class(tw!("text-xs font-medium text-muted-foreground")))
                    .child(
                        Node::new()
                            .class(tw!("flex flex-row flex-wrap items-center gap-1"))
                            .child(For::new(
                                recent_ids,
                                |&cat_idx| cat_idx,
                                move |cat_sig: ReadSignal<usize>| {
                                    let cat_idx =
                                        untrack(|| cat_sig.try_with(|v| *v)).unwrap_or(0);
                                    let entry = EMOJI_CATALOG.get(cat_idx);
                                    let mut mods = ModifierList::new();
                                    mods.push(TypedEventModifier::<Interaction> {
                                        event: InteractionEvent::PointerEnter,
                                        listener: Rc::new(move |_| {
                                            let _ = hovered_catalog.try_set(Some(cat_idx));
                                        }),
                                    });
                                    mods.push(TypedEventModifier::<Interaction> {
                                        event: InteractionEvent::PointerLeave,
                                        listener: Rc::new(move |_| {
                                            if hovered_catalog.peek() == Some(cat_idx) {
                                                let _ = hovered_catalog.try_set(None);
                                            }
                                        }),
                                    });
                                    crate::parts::standard::action_button(
                                        format!("{recent_id}-recent-{cat_idx}"),
                                        "emoji-recent-cell",
                                        OptTextProp::Static(Some(Cow::Borrowed(entry.map_or("Emoji", |e| e.name)))),
                                        Prop::Static(false),
                                        tw!("min-w-8 min-h-8 flex items-center justify-center rounded-sm border border-transparent cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"),
                                        mods,
                                        move || { let _ = commit_selection.try_call(cat_idx); },
                                        AnyView::new(Text(move || {
                                            let tone = picker.skin_tone();
                                            EMOJI_CATALOG
                                                .get(cat_idx)
                                                .map_or(Cow::Borrowed(""), |e| apply_skin_tone(e, tone))
                                        })),
                                    )
                                },
                            )),
                    )
            },
        )
    });

    let grid_view = build_emoji_grid(
        picker,
        &base_id,
        grid_id,
        empty_copy,
        dir_copy,
        hovered_catalog,
        grid_focus,
        commit_selection,
    );

    let tone_radiogroup = show_skin_tone
        .then(|| build_skin_tone_radiogroup(picker, &base_id, dir_copy, on_skin_tone_change));

    let footer = (show_preview || show_skin_tone).then(|| {
        let preview_info = show_preview.then(|| {
            let pid = preview_id.clone();
            let active_entry = move || {
                hovered_catalog
                    .try_with(|v| *v)
                    .ok()
                    .flatten()
                    .and_then(|idx| EMOJI_CATALOG.get(idx))
                    .or_else(|| picker.with(EmojiPickerState::focused_entry).flatten())
            };
            Node::new()
                .test_id(pid)
                .data_slot("emoji-preview")
                .class(tw!("flex flex-row items-center gap-2 flex-1 min-w-0"))
                .child(Text(move || {
                    let tone = picker.skin_tone();
                    active_entry().map_or(Cow::Borrowed(""), |e| apply_skin_tone(e, tone))
                }))
                .child(
                    Node::new()
                        .class(tw!("flex flex-col min-w-0"))
                        .child(
                            Text(move || active_entry().map_or("Pick an emoji", |e| e.name))
                                .class(tw!("text-xs font-semibold text-foreground truncate")),
                        )
                        .child(
                            Text(move || {
                                active_entry()
                                    .map(|e| Cow::Owned(format!(":{}:", e.shortcode)))
                                    .unwrap_or(Cow::Borrowed(""))
                            })
                            .class(tw!("text-xs text-muted-foreground truncate")),
                        ),
                )
        });
        (
            Separator::builder().build(),
            Node::new()
                .data_slot("emoji-footer")
                .class(tw!(
                    "flex flex-row flex-wrap items-center justify-between gap-2 pt-1"
                ))
                .child(preview_info)
                .child(tone_radiogroup),
        )
    });

    Node::new()
        .test_id(base_id)
        .data_slot("emoji-picker")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(OptTextProp::Derived(Box::new(move || Some(a11y_copy.get())))),
        )
        .class(move || {
            tw!("flex flex-col gap-2 w-full max-w-[340px] min-w-0 p-3 rounded-lg bg-popover text-popover-foreground border hc:border-2 border-border shadow-md")
                .merge(class_copy.get())
        })
        .style(move || {
            let mut st = TypedStyle::new();
            if let Some(d) = dir_copy.get() {
                st = st.direction(d);
            }
            st.merge_opt(nv_style_copy.get().as_ref())
        })
        .with(with)
        .child(search_bar)
        .child(tablist)
        .child(recents_strip)
        .child(grid_view)
        .child(footer)
}
