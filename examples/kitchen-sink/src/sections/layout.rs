//! Section 5: Layout & Virtualization — resizable `SplitPane`, `TabsRoot`/`TabList`/`TabTrigger`/
//! `TabPanel`, 1,000 variable-height rows `VirtualList` (`FenwickHeightTree`) with live jump
//! controls, and `KeyboardAvoidingView` preview.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, SafeAreaInsets};
use nativeview_reactive::{LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_tables::{
    ContainerQuery, FlexWrap, KeyboardInsetFlags, OverscrollBehavior, StylePatchExt,
};
use nativeview_ui::{
    effective_bottom_inset, use_keyboard_insets, use_theme, Badge, BadgeVariant, Button,
    ButtonSize, ButtonVariant, Card, CardVariant, Input, KeyboardAvoidingView, KeyboardInsets,
    Orientation, RowHeights, ScaledRow, SplitBound, SplitPane, TabList, TabPanel, TabTrigger,
    TabsRoot, VirtualList,
};
use nativeview_view::{component, view, AnyView, View};

use crate::i18n_copy::copy;
use crate::sections::drag_drop::DragDropShowcase;
use crate::sections::layout_observer::LayoutObserverShowcase;
use crate::sections::{
    caption_muted_style, title_text_style, ui_bold_style, ui_muted_style, ui_secondary_style,
    ui_text_style, SectionHeader,
};
use crate::shell::AppHandle;

const VIRTUAL_ROW_COUNT: usize = 1_000;
const JUMP_INDICES: [usize; 4] = [0, 250, 500, 999];

#[component]
pub fn LayoutSection(handle: AppHandle) -> impl View {
    let split_ratio = LocalSignal::new(0.42f32);
    let jump_epoch = LocalSignal::new(0u32);
    let target_offset = LocalSignal::new(0.0f32);
    let prepend_epoch = LocalSignal::new(0u64);
    let prepend_delta = LocalSignal::new(0i64);
    let selected_row = LocalSignal::new(Some(0usize));
    let simulated_kb_px = LocalSignal::new(0.0f32);
    let chat_draft = LocalSignal::new(String::new());
    let chat_last_sent = LocalSignal::new(Option::<String>::None);

    let row_heights = LocalSignal::new(RowHeights::variable_from_fn(VIRTUAL_ROW_COUNT, |i| {
        match i % 4 {
            0 => 38,
            1 => 48,
            2 => 58,
            _ => 44,
        }
    }));

    let pseudo = move || handle.read_state().pseudo_locale;

    let primary_pane = AnyView::new(view! {
        Node(
            test_id: "ks-cq-pane",
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .padding(12.0)
                    .gap(6.0)
                    .bg(theme.surface.subtle)
                    .radius(8.0)
                    .container_inline_size()
            },
        ) {
            Text(
                "Primary Pane",
                style: ui_bold_style,
            )
            Text(
                "Drag or use Left/Right arrows on the divider.",
                style: caption_muted_style,
            )
            // `@container`: restyles from the pane's own width, not the viewport.
            Node(
                test_id: "ks-cq-badge",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .padding(6.0)
                        .radius(6.0)
                        .border(1.0, theme.border.default)
                        .at_container_with(ContainerQuery::min_width(320), |p| {
                            p.border(2.0, theme.status.accent.text)
                        })
                },
            ) {
                Text(
                    "Wide pane (>= 320px) accents this card",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                    },
                )
            }
            ScaledRow(test_id: "ks-cq-row", stack_below_width: 299u16) {
                Text(
                    "Label",
                    test_id: "ks-cq-row-label",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.primary)
                    },
                )
                Text(
                    "Stacks below 300px",
                    test_id: "ks-cq-row-value",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                    },
                )
            }
            // `display: contents` never takes an `@container` display: the
            // rule is dropped on every backend, so the label stays visible.
            Node(
                test_id: "ks-cq-contents",
                style: TypedStyle::new()
                    .display(Display::Contents)
                    .at_container_with(ContainerQuery::min_width(1), |p| p.display(Display::None)),
            ) {
                Text(
                    "Contents wrapper keeps its children",
                    test_id: "ks-cq-contents-label",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                    },
                )
            }
            // A height query skips the inner `inline-size` container and
            // answers from the outer `size` container (CSS Containment 3 §5.4).
            Node(
                test_id: "ks-cq-size",
                style: TypedStyle::new()
                    .width_px(160.0)
                    .max_width_pct(100.0)
                    .height_px(64.0)
                    .container_size(),
            ) {
                Node(
                    test_id: "ks-cq-size-inner",
                    style: TypedStyle::new().width_pct(100.0).container_inline_size(),
                ) {
                    Node(
                        test_id: "ks-cq-size-probe",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .height_px(8.0)
                                .border(1.0, theme.border.default)
                                .at_container_with(ContainerQuery::min_height(48), |p| {
                                    p.border(2.0, theme.status.accent.text)
                                })
                        },
                    )
                }
            }
        }
    });

    let secondary_pane = AnyView::new(view! {
        Node(style: move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .padding(12.0)
                .gap(6.0)
                .bg(theme.surface.subtle)
                .radius(8.0)
        }) {
            Text(
                "Secondary Pane",
                style: ui_bold_style,
            )
            Text(
                "Collapsible inspector pane with min/max bounds.",
                style: caption_muted_style,
            )
        }
    });

    view! {
        Node(
            test_id: "section-layout",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Layout & Virtualization", pseudo()),
                subtitle: move || copy(
                    "Resizable SplitPane, WAI-ARIA Tabs, 1,000 variable-height row VirtualList powered by FenwickHeightTree, and KeyboardAvoidingView.",
                    pseudo(),
                ),
                tag: "4 Layout Engines",
            )

            // Tabs Showcase (persisted active_tab)
            Card(
                test_id: "ks-tabs-card",
                variant: CardVariant::Outlined,
                padding: 16.0,
                gap: 10.0,
            ) {
                Text(
                    move || copy("TabsRoot / TabList / TabTrigger / TabPanel", pseudo()),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.title.size)
                            .line_height_ratio(theme.typography.title.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                    },
                )
                TabsRoot(
                    value: move || Some(handle.read_state().active_tab),
                    id_prefix: "ks-tabs",
                    on_change: move |next: String| {
                        handle.update(|st| st.active_tab = next);
                    },
                ) {
                    TabList {
                        TabTrigger(value: "architecture") {
                            Text(move || copy("Architecture", pseudo()))
                        }
                        TabTrigger(value: "binary") {
                            Text(move || copy("Binary IR", pseudo()))
                        }
                        TabTrigger(value: "a11y") {
                            Text(move || copy("Accessibility", pseudo()))
                        }
                    }
                    TabPanel(value: "architecture") {
                        Text(
                            "One nativeview-view tree compiles directly into flat NodeStore tables targeting Web DOM, Skia GPU, SwiftUI/AppKit, Jetpack Compose, and Win32.",
                            style: ui_secondary_style,
                        )
                    }
                    TabPanel(value: "binary") {
                        Text(
                            "Direct binary encoding on hot paths: direct #[repr(C)] slabs, borrowed NvSceneView slices, and compact versioned state snapshots.",
                            style: ui_secondary_style,
                        )
                    }
                    TabPanel(value: "a11y") {
                        Text(
                            "Roving tabindex, FocusTrap, ARIA roles/expanded/selected attributes, and ReducedMotion preferences are first-class.",
                            style: ui_secondary_style,
                        )
                    }
                }
            }

            // Interactive SplitPane
            Card(
                test_id: "ks-split-pane-card",
                variant: CardVariant::Outlined,
                padding: 16.0,
                gap: 10.0,
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Text(
                        move || copy("Resizable SplitPane", pseudo()),
                        style: title_text_style,
                    )
                    Badge(
                        label: move || {
                            let r = split_ratio.get();
                            format!("Split Ratio: {:.0}% / {:.0}%", r * 100.0, (1.0 - r) * 100.0)
                        },
                        variant: BadgeVariant::Accent,
                    )
                }
                Node(style: move || {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_height_px(use_theme().scaled_control_px(164.0))
                }) {
                    SplitPane(
                        test_id: "ks-split-pane",
                        orientation: Orientation::Horizontal,
                        initial_ratio: 0.42f32,
                        container_size: 800.0,
                        min_primary: SplitBound::Ratio(0.2),
                        min_secondary: SplitBound::Ratio(0.2),
                        nv_style: move || {
                            Some(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .height_auto()
                                    .min_height_px(use_theme().scaled_control_px(164.0)),
                            )
                        },
                        on_change: move |r: f32| split_ratio.set(r),
                        primary: primary_pane,
                        secondary: secondary_pane,
                    )
                }
            }

            // 1,000 Variable-Height Rows VirtualList (FenwickHeightTree)
            Card(
                test_id: "ks-virtual-list-card",
                variant: CardVariant::Elevated,
                padding: 16.0,
                gap: 12.0,
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Text(
                        move || copy("VirtualList — 1,000 Variable-Height Rows", pseudo()),
                        style: title_text_style,
                    )
                    Badge(
                        label: move || {
                            row_heights
                                .with(|h| format!("FenwickHeightTree · {}px total", h.total_height()))
                        },
                        variant: BadgeVariant::Success,
                    )
                }
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0)
                        .align_items(FlexAlign::Center),
                ) {
                    for idx_sig in JUMP_INDICES key |&idx| idx {
                        Button(
                            test_id: format!("ks-vl-jump-{}", idx_sig.peek()),
                            variant: move || {
                                if selected_row.get() == Some(idx_sig.peek()) {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                let target_idx = idx_sig.peek();
                                let off = row_heights.with(|h| h.offset_of(target_idx) as f32);
                                target_offset.set(off);
                                selected_row.set(Some(target_idx));
                                let next_seq = jump_epoch.peek().wrapping_add(1);
                                jump_epoch.set(if next_seq == 0 { 1 } else { next_seq });
                            },
                        ) {
                            Text(format!("Jump #{}", idx_sig.peek()))
                        }
                    }
                    Button(
                        test_id: "ks-vl-prepend-3",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            let added = row_heights.with_mut(|h| h.prepend(&[40, 56, 64]));
                            prepend_delta.set(added as i64);
                            prepend_epoch.set(prepend_epoch.peek() + 1);
                        },
                    ) {
                        Text("Prepend +3")
                    }
                    Text(
                        move || {
                            let lbl = selected_row
                                .get()
                                .map_or_else(|| "None".to_owned(), |i| format!("#{i}"));
                            format!("Selected row: {lbl}")
                        },
                        test_id: "ks-vl-selected",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .line_height_ratio(theme.typography.ui.line_height)
                                .color(theme.text.tertiary)
                        },
                    )
                }

                VirtualList(
                    test_id: "ks-virtual-list",
                    heights: row_heights,
                    viewport_height: 240.0,
                    overscan: 3usize,
                    initial_selected: move || selected_row.get(),
                    scroll_to_offset: move || Some(target_offset.get()),
                    scroll_seq: jump_epoch,
                    prepend_anchor: move || {
                        let ep = prepend_epoch.get();
                        (ep != 0).then(|| (ep, prepend_delta.get()))
                    },
                    nv_style: TypedStyle::new().overscroll_behavior_y(OverscrollBehavior::Contain),
                    on_select: move |idx: usize| selected_row.set(Some(idx)),
                    render_row: move |(idx, is_sel): (usize, ReadSignal<bool>)| {
                        let row_h = row_heights.with(|h| h.row_height(idx));
                        AnyView::new(view! {
                            Node(
                                style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .padding_x(12.0)
                                    .gap(8.0),
                            ) {
                                Text(
                                    format!("Row #{idx} — Variable Height Telemetry Entry"),
                                    style: move || {
                                        let theme = use_theme();
                                        let label_col = if is_sel.get() {
                                            theme.status.accent.text
                                        } else {
                                            theme.text.primary
                                        };
                                        TypedStyle::new()
                                            .font_size(13.0)
                                            .font_weight(600)
                                            .color(label_col)
                                    },
                                )
                                Text(
                                    format!("{row_h}px"),
                                    style: move || {
                                        TypedStyle::new()
                                            .font_size(11.0)
                                            .color(use_theme().text.tertiary)
                                    },
                                )
                            }
                        })
                    },
                )
            }

            // KeyboardAvoidingView Preview
            Card(
                test_id: "ks-keyboard-avoiding-card",
                variant: CardVariant::Subtle,
                padding: 16.0,
                gap: 10.0,
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Text(
                        move || copy("KeyboardAvoidingView Preview", pseudo()),
                        style: title_text_style,
                    )
                    Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            test_id: "ks-kb-toggle",
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                let next = if simulated_kb_px.peek() > 0.0 { 0.0 } else { 72.0 };
                                simulated_kb_px.set(next);
                            },
                        ) {
                            Text(move || {
                                if simulated_kb_px.get() > 0.0 {
                                    "Dismiss Soft Keyboard"
                                } else {
                                    "Simulate Soft Keyboard (+72px)"
                                }
                            })
                        }
                    }
                }
                Node(style: move || {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .border(1.0, use_theme().border.default)
                        .radius(8.0)
                        .padding(10.0)
                }) {
                    KeyboardAvoidingView(
                        test_id: "ks-keyboard-avoiding",
                        extra_bottom_padding: simulated_kb_px,
                    ) {
                        Node(style: move || {
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .gap(8.0)
                                .padding(10.0)
                                .radius(6.0)
                                .bg(use_theme().surface.subtle)
                        }) {
                            Text(
                                move || {
                                    let live_kb = use_keyboard_insets();
                                    let live_safe_area = use_trait::<SafeAreaInsets>();
                                    let sim_px = simulated_kb_px.get();
                                    let sim_kb_insets = KeyboardInsets::new(
                                        sim_px,
                                        0,
                                        if sim_px > 0.0 {
                                            KeyboardInsetFlags::VISIBLE
                                        } else {
                                            KeyboardInsetFlags::NONE
                                        },
                                    );
                                    let live_effective_kb =
                                        effective_bottom_inset(live_safe_area.bottom, live_kb);
                                    let effective_kb = live_effective_kb
                                        + effective_bottom_inset(0.0, sim_kb_insets);
                                    let live_os_resize = live_kb.os_adjusts_resize();
                                    let live_interactive = live_kb.interactive_dismiss();
                                    format!(
                                        "Live host insets — KB: {:.0}dp (os_resize={live_os_resize}, interactive={live_interactive}) · SafeArea: T={:.0} R={:.0} B={:.0} L={:.0} · Effective bottom: {effective_kb:.0}dp",
                                        live_kb.height,
                                        live_safe_area.top,
                                        live_safe_area.right,
                                        live_safe_area.bottom,
                                        live_safe_area.left,
                                    )
                                },
                                test_id: "ks-kb-live-readout",
                                style: ui_text_style,
                            )
                            ScaledRow(gap: 8.0, align: "flex-end") {
                                Node(
                                    style: TypedStyle::new()
                                        .flex_basis_px(180.0)
                                        .flex_grow(1.0)
                                        .min_width_px(0.0),
                                ) {
                                    Input(
                                        test_id: "ks-chat-composer",
                                        accessibility_label: "Message composer",
                                        placeholder: "Message composer above mobile keyboard...",
                                        value: chat_draft,
                                        on_change: move |v: String| chat_draft.set(v),
                                        on_submit: move |v: String| {
                                            if !v.trim().is_empty() {
                                                chat_last_sent.set(Some(v));
                                                chat_draft.set(String::new());
                                            }
                                        },
                                    )
                                }
                                Button(
                                    test_id: "ks-chat-send",
                                    variant: ButtonVariant::Primary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        let v = chat_draft.peek();
                                        if !v.trim().is_empty() {
                                            chat_last_sent.set(Some(v));
                                            chat_draft.set(String::new());
                                        }
                                    },
                                ) {
                                    Text("Send")
                                }
                            }
                            if let Some(sent) = chat_last_sent.get() {
                                Text(
                                    format!("Sent: {sent}"),
                                    test_id: "ks-chat-sent",
                                    style: ui_muted_style,
                                )
                            }
                        }
                    }
                }
            }

            // Layout Observer Showcase (`use_node_rect` + `on_layout` via lazy `ResizeObserver`)
            LayoutObserverShowcase(pseudo: pseudo)

            // Drag & Drop Showcase (internal reorder + multi-file OS drop)
            DragDropShowcase(pseudo: pseudo)
        }
    }
}
