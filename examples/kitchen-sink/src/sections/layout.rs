//! Section 5: Layout & Virtualization — resizable `SplitPane`, `TabsRoot`/`TabList`/`TabTrigger`/
//! `TabPanel`, 1,000 variable-height rows `VirtualList` (`FenwickHeightTree`) with live jump
//! controls, and `KeyboardAvoidingView` preview.

use dioxus_core::Callback;
use nve_abi::{FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;
use nve_ui::{
    effective_bottom_inset, use_keyboard_insets, use_theme, Badge, BadgeVariant, Button,
    ButtonSize, ButtonVariant, Card, CardVariant, Input, KeyboardAvoidingView, KeyboardInsets,
    Orientation, RowHeights, ScaledRow, SplitBound, SplitPane, TabList, TabPanel, TabTrigger,
    TabsRoot, VirtualList,
};

use crate::i18n_copy::copy;
use crate::sections::drag_drop::DragDropShowcase;
use crate::sections::SectionHeader;
use crate::shell::AppHandle;

const VIRTUAL_ROW_COUNT: usize = 1_000;

#[component]
pub fn LayoutSection(handle: AppHandle) -> Element {
    let theme = use_theme();
    let snap = handle.read_state();
    let pseudo = snap.pseudo_locale;

    let mut split_ratio = use_signal(|| 0.42f32);
    let mut jump_epoch = use_signal(|| 0u32);
    let mut target_offset = use_signal(|| 0.0f32);
    let mut prepend_epoch = use_signal(|| 0u64);
    let mut prepend_delta = use_signal(|| 0i64);
    let mut selected_row = use_signal(|| Some(0usize));
    let mut simulated_kb_px = use_signal(|| 0.0f32);
    let mut chat_draft = use_signal(String::new);
    let mut chat_last_sent = use_signal(|| Option::<String>::None);

    let live_kb = use_keyboard_insets();
    let live_safe_area = use_trait::<SafeAreaInsets>();

    let mut row_heights = use_signal(|| {
        RowHeights::variable_from_fn(VIRTUAL_ROW_COUNT, |i| match i % 4 {
            0 => 38,
            1 => 48,
            2 => 58,
            _ => 44,
        })
    });
    let (total_height_px, jump_targets) = {
        let h = row_heights.read();
        (
            h.total_height(),
            [0usize, 250, 500, 999].map(|idx| (idx, h.offset_of(idx) as f32)),
        )
    };

    let text_primary = theme.text.primary;
    let text_secondary = theme.text.secondary;
    let text_muted = theme.text.tertiary;
    let surface_subtle = theme.surface.subtle;
    let border = theme.border.default;
    let accent = theme.status.accent.text;
    let cap_sz = theme.typography.caption.size;
    let cap_lh = theme.typography.caption.line_height;
    let ui_sz = theme.typography.ui.size;
    let ui_lh = theme.typography.ui.line_height;
    let title_sz = theme.typography.title.size;
    let title_lh = theme.typography.title.line_height;

    let sim_kb_insets = KeyboardInsets::new(
        simulated_kb_px(),
        0,
        if simulated_kb_px() > 0.0 {
            KeyboardInsetFlags::VISIBLE
        } else {
            KeyboardInsetFlags::NONE
        },
    );
    let live_effective_kb = effective_bottom_inset(live_safe_area.bottom, live_kb);
    let effective_kb = live_effective_kb + effective_bottom_inset(0.0, sim_kb_insets);
    let live_os_resize = live_kb.os_adjusts_resize();
    let live_interactive = live_kb.interactive_dismiss();

    let selected_label = selected_row().map_or_else(|| "None".to_owned(), |i| format!("#{i}"));

    rsx! {
        view {
            test_id: "section-layout",
            nve_style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),

            SectionHeader {
                title: copy("Layout & Virtualization", pseudo),
                subtitle: copy("Resizable SplitPane, WAI-ARIA Tabs, 1,000 variable-height row VirtualList powered by FenwickHeightTree, and KeyboardAvoidingView.", pseudo),
                tag: "4 Layout Engines".to_owned(),
            }

            // Tabs Showcase (persisted active_tab)
            Card {
                test_id: Some("ks-tabs-card".to_owned()),
                variant: CardVariant::Outlined,
                padding: Some(16.0),
                gap: Some(10.0),
                text {
                    nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                    "{copy(\"TabsRoot / TabList / TabTrigger / TabPanel\", pseudo)}"
                }
                TabsRoot {
                    value: Some(snap.active_tab.clone()),
                    id_prefix: Some("ks-tabs".to_owned()),
                    on_change: move |next: String| {
                        handle.update(|st| st.active_tab = next);
                    },
                    TabList {
                        TabTrigger {
                            value: "architecture".to_owned(),
                            text { "{copy(\"Architecture\", pseudo)}" }
                        }
                        TabTrigger {
                            value: "binary".to_owned(),
                            text { "{copy(\"Binary IR\", pseudo)}" }
                        }
                        TabTrigger {
                            value: "a11y".to_owned(),
                            text { "{copy(\"Accessibility\", pseudo)}" }
                        }
                    }
                    TabPanel {
                        value: "architecture".to_owned(),
                        text {
                            nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_secondary),
                            "One Dioxus rsx! tree compiles to flat binary CommandBuffers targeting Web DOM, Skia GPU, SwiftUI/AppKit, Jetpack Compose, and Win32."
                        }
                    }
                    TabPanel {
                        value: "binary".to_owned(),
                        text {
                            nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_secondary),
                            "Direct binary encoding on hot paths: direct #[repr(C)] slabs, borrowed NveSceneView slices, and compact versioned state snapshots."
                        }
                    }
                    TabPanel {
                        value: "a11y".to_owned(),
                        text {
                            nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_secondary),
                            "Roving tabindex, FocusTrap, ARIA roles/expanded/selected attributes, and ReducedMotion preferences are first-class."
                        }
                    }
                }
            }

            // Interactive SplitPane
            Card {
                test_id: Some("ks-split-pane-card".to_owned()),
                variant: CardVariant::Outlined,
                padding: Some(16.0),
                gap: Some(10.0),
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                    text {
                        nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                        "{copy(\"Resizable SplitPane\", pseudo)}"
                    }
                    Badge {
                        label: format!("Split Ratio: {:.0}% / {:.0}%", split_ratio() * 100.0, (1.0 - split_ratio()) * 100.0),
                        variant: BadgeVariant::Accent,
                    }
                }
                view {
                    nve_style: TypedStyle::new()
                        .width_pct(100.0)
                        .min_height_px(theme.scaled_control_px(164.0)),
                    SplitPane {
                        test_id: Some("ks-split-pane".to_owned()),
                        orientation: Orientation::Horizontal,
                        initial_ratio: split_ratio(),
                        container_size: 800.0,
                        min_primary: SplitBound::Ratio(0.2),
                        min_secondary: SplitBound::Ratio(0.2),
                        nve_style: Some(TypedStyle::new().width_pct(100.0).min_height_px(theme.scaled_control_px(164.0))),
                        on_change: move |r: f32| split_ratio.set(r),
                        primary: rsx! {
                            view {
                                test_id: "ks-cq-pane",
                                nve_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .min_width_px(0.0)
                                    .padding(12.0)
                                    .gap(6.0)
                                    .bg(surface_subtle)
                                    .radius(8.0)
                                    .container_inline_size(),
                                text { nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(700).color(text_primary), "Primary Pane" }
                                text { nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted), "Drag or use Left/Right arrows on the divider." }
                                // `@container`: restyles from the pane's own width, not the viewport.
                                view {
                                    test_id: "ks-cq-badge",
                                    nve_style: TypedStyle::new()
                                        .padding(6.0)
                                        .radius(6.0)
                                        .border(1.0, border)
                                        .at_container_with(ContainerQuery::min_width(320), |p| p.border(2.0, accent)),
                                    text { nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted), "Wide pane (>= 320px) accents this card" }
                                }
                                ScaledRow {
                                    test_id: Some("ks-cq-row".to_owned()),
                                    stack_below_width: Some(299),
                                    text { test_id: "ks-cq-row-label", nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_primary), "Label" }
                                    text { test_id: "ks-cq-row-value", nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted), "Stacks below 300px" }
                                }
                                // `display: contents` never takes an `@container` display: the
                                // rule is dropped on every backend, so the label stays visible.
                                view {
                                    test_id: "ks-cq-contents",
                                    nve_style: TypedStyle::new()
                                        .display(Display::Contents)
                                        .at_container_with(ContainerQuery::min_width(1), |p| p.display(Display::None)),
                                    text { test_id: "ks-cq-contents-label", nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted), "Contents wrapper keeps its children" }
                                }
                                // A height query skips the inner `inline-size` container and
                                // answers from the outer `size` container (CSS Containment 3 §5.4).
                                view {
                                    test_id: "ks-cq-size",
                                    nve_style: TypedStyle::new()
                                        .width_px(160.0)
                                        .height_px(64.0)
                                        .container_size(),
                                    view {
                                        test_id: "ks-cq-size-inner",
                                        nve_style: TypedStyle::new().width_pct(100.0).container_inline_size(),
                                        view {
                                            test_id: "ks-cq-size-probe",
                                            nve_style: TypedStyle::new()
                                                .height_px(8.0)
                                                .border(1.0, border)
                                                .at_container_with(ContainerQuery::min_height(48), |p| p.border(2.0, accent)),
                                        }
                                    }
                                }
                            }
                        },
                        secondary: rsx! {
                            view {
                                nve_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .min_width_px(0.0)
                                    .padding(12.0)
                                    .gap(6.0)
                                    .bg(surface_subtle)
                                    .radius(8.0),
                                text { nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(700).color(text_primary), "Secondary Pane" }
                                text { nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted), "Collapsible inspector pane with min/max bounds." }
                            }
                        },
                    }
                }
            }

            // 1,000 Variable-Height Rows VirtualList (FenwickHeightTree)
            Card {
                test_id: Some("ks-virtual-list-card".to_owned()),
                variant: CardVariant::Elevated,
                padding: Some(16.0),
                gap: Some(12.0),
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                    text {
                        nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                        "{copy(\"VirtualList — 1,000 Variable-Height Rows\", pseudo)}"
                    }
                    Badge {
                        label: format!("FenwickHeightTree · {total_height_px}px total"),
                        variant: BadgeVariant::Success,
                    }
                }
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0)
                        .align_items(FlexAlign::Center),
                    for (target_idx, target_off) in jump_targets {
                        Button {
                            key: "{target_idx}",
                            test_id: Some(format!("ks-vl-jump-{target_idx}")),
                            variant: if selected_row() == Some(target_idx) {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            },
                            size: ButtonSize::Sm,
                            on_press: move |_| {
                                target_offset.set(target_off);
                                selected_row.set(Some(target_idx));
                                let next_seq = jump_epoch().wrapping_add(1);
                                jump_epoch.set(if next_seq == 0 { 1 } else { next_seq });
                            },
                            text { "Jump #{target_idx}" }
                        }
                    }
                    Button {
                        test_id: Some("ks-vl-prepend-3".to_owned()),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            let added = row_heights.write().prepend(&[40, 56, 64]);
                            prepend_delta.set(added as i64);
                            prepend_epoch.set(prepend_epoch() + 1);
                        },
                        text { "Prepend +3" }
                    }
                    text {
                        test_id: "ks-vl-selected",
                        nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                        "Selected row: {selected_label}"
                    }
                }

                VirtualList {
                    test_id: Some("ks-virtual-list".to_owned()),
                    heights: row_heights,
                    viewport_height: 240.0,
                    overscan: 3,
                    initial_selected: selected_row(),
                    scroll_to_offset: Some(target_offset()),
                    scroll_seq: jump_epoch(),
                    prepend_anchor: (prepend_epoch() != 0).then(|| (prepend_epoch(), prepend_delta())),
                    nve_style: Some(TypedStyle::new().overscroll_behavior_y(OverscrollBehavior::Contain)),
                    on_select: move |idx: usize| selected_row.set(Some(idx)),
                    render_row: Callback::new(move |(idx, is_sel): (usize, bool)| {
                        let row_h = row_heights.peek().row_height(idx);
                        let label_col = if is_sel { accent } else { text_primary };
                        rsx! {
                            view {
                                nve_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .padding_x(12.0)
                                    .gap(8.0),
                                text {
                                    nve_style: TypedStyle::new().font_size(13.0).font_weight(600).color(label_col),
                                    "Row #{idx} — Variable Height Telemetry Entry"
                                }
                                text {
                                    nve_style: TypedStyle::new().font_size(11.0).color(text_muted),
                                    "{row_h}px"
                                }
                            }
                        }
                    }),
                }
            }

            // KeyboardAvoidingView Preview
            Card {
                test_id: Some("ks-keyboard-avoiding-card".to_owned()),
                variant: CardVariant::Subtle,
                padding: Some(16.0),
                gap: Some(10.0),
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                    text {
                        nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                        "{copy(\"KeyboardAvoidingView Preview\", pseudo)}"
                    }
                    view {
                        nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                        Button {
                            test_id: Some("ks-kb-toggle".to_owned()),
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |_| {
                                let next = if simulated_kb_px() > 0.0 { 0.0 } else { 72.0 };
                                simulated_kb_px.set(next);
                            },
                            text {
                                if simulated_kb_px() > 0.0 {
                                    "Dismiss Soft Keyboard"
                                } else {
                                    "Simulate Soft Keyboard (+72px)"
                                }
                            }
                        }
                    }
                }
                view {
                    nve_style: TypedStyle::new()
                        .width_pct(100.0)
                        .border(1.0, border)
                        .radius(8.0)
                        .padding(10.0),
                    KeyboardAvoidingView {
                        test_id: Some("ks-keyboard-avoiding".to_owned()),
                        extra_bottom_padding: simulated_kb_px(),
                        view {
                            nve_style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .gap(8.0)
                                .padding(10.0)
                                .radius(6.0)
                                .bg(surface_subtle),
                            text {
                                test_id: "ks-kb-live-readout",
                                nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_primary),
                                "Live host insets — KB: {live_kb.height:.0}dp (os_resize={live_os_resize}, interactive={live_interactive}) · SafeArea: T={live_safe_area.top:.0} R={live_safe_area.right:.0} B={live_safe_area.bottom:.0} L={live_safe_area.left:.0} · Effective bottom: {effective_kb:.0}dp"
                            }
                            ScaledRow {
                                gap: Some(8.0),
                                align: Some("flex-end".to_owned()),
                                view {
                                    nve_style: TypedStyle::new().flex_basis_px(180.0).flex_grow(1.0).min_width_px(0.0),
                                    Input {
                                        test_id: Some("ks-chat-composer".to_owned()),
                                        placeholder: Some("Message composer above mobile keyboard...".to_owned()),
                                        value: chat_draft(),
                                        on_change: move |v: String| chat_draft.set(v),
                                        on_submit: move |v: String| {
                                            if !v.trim().is_empty() {
                                                chat_last_sent.set(Some(v));
                                                chat_draft.set(String::new());
                                            }
                                        },
                                    }
                                }
                                Button {
                                    test_id: Some("ks-chat-send".to_owned()),
                                    variant: ButtonVariant::Primary,
                                    size: ButtonSize::Sm,
                                    on_press: move |_| {
                                        let v = chat_draft();
                                        if !v.trim().is_empty() {
                                            chat_last_sent.set(Some(v));
                                            chat_draft.set(String::new());
                                        }
                                    },
                                    text { "Send" }
                                }
                            }
                            if let Some(sent) = chat_last_sent() {
                                text {
                                    test_id: "ks-chat-sent",
                                    nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                                    "Sent: {sent}"
                                }
                            }
                        }
                    }
                }
            }

            // Drag & Drop Showcase (internal reorder + multi-file OS drop)
            DragDropShowcase { pseudo }
        }
    }
}
