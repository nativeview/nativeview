//! Section 5: Layout & Virtualization — resizable `SplitPane`, `TabsRoot`/`TabList`/`TabTrigger`/
//! `TabPanel`, `nativeview-virtual-list` showcase, and `KeyboardAvoidingView` preview.

pub mod dock;
pub mod observer;
pub mod scroll_snap;
pub mod sidebar_glide;

use nativeview_abi::{FlexAlign, FlexJustify, KeyboardInsetFlags};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_tables::{ContainerQuery, FlexWrap, StylePatchExt};
use nativeview_ui::{
    effective_bottom_inset, use_keyboard_insets, use_theme, Accordion, AccordionItem, Badge,
    BadgeVariant, Button, ButtonSize, ButtonVariant, Collapsible, GlideFit, Input,
    KeyboardAvoidingView, KeyboardInsets, Orientation, ScaledRow, SplitBound, SplitPane, TabList,
    TabPanel, TabTrigger, TabsRoot,
};
use nativeview_view::{component, use_node_rect, use_node_ref, view, AnyView, ChildrenFn, View};

use crate::i18n_copy::copy;
use crate::sections::drag_drop::DragDropShowcase;
use dock::DockShowcase;
use observer::LayoutObserverShowcase;
use scroll_snap::ScrollSnapShowcase;
use sidebar_glide::SidebarGlideShowcase;
use crate::sections::virtualization::VirtualizationShowcase;
use crate::sections::{
    caption_muted_style, ui_bold_style, ui_muted_style, ui_secondary_style, ui_text_style,
    DemoStage, SectionHeader,
};
use crate::shell::AppHandle;

#[component]
pub fn LayoutSection(handle: AppHandle) -> impl View {
    let split_ratio = LocalSignal::new(0.42f32);
    let split_host_ref = use_node_ref();
    let split_host_rect = use_node_rect(split_host_ref);
    let simulated_kb_px = LocalSignal::new(0.0f32);
    let chat_draft = LocalSignal::new(String::new());
    let chat_last_sent = LocalSignal::new(Option::<String>::None);
    let collapsible_open = LocalSignal::new(true);
    let accordion_items = vec![
        AccordionItem::new(
            "store",
            "Word-Table NodeStore",
            "Frontends commit typed rows directly into flat u32 tables with zero intermediate VDOM diffing.",
        ),
        AccordionItem::new(
            "layout",
            "Shared Flexbox & Grid Layout",
            "Taffy (default) or opt-in Yoga resolves layout once per frame and publishes flat NvLayoutRect slices.",
        ),
        AccordionItem::new(
            "a11y",
            "Unified Accessibility Tree",
            "WAI-ARIA roles, expanded/controls relations, and roving focus map identically to Web, Skia, and native OS hosts.",
        ),
    ];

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
                    .gap(8.0)
                    .bg(theme.surface.base)
                    .radius(8.0)
                    .container_inline_size()
            },
        ) {
            Text(
                "Primary Pane",
                style: ui_bold_style,
            )
            // `display: contents` keeps the helpful subtitle participating in the pane's layout
            // while verifying that container `display` rules on `contents` are safely ignored.
            Node(
                test_id: "ks-cq-contents",
                style: TypedStyle::new()
                    .display(Display::Contents)
                    .at_container_with(ContainerQuery::min_width(1), |p| p.display(Display::None)),
            ) {
                Text(
                    "Drag the divider or press Left / Right arrows to resize panes.",
                    test_id: "ks-cq-contents-label",
                    style: caption_muted_style,
                )
            }
            // Container-adaptive accent card (>= 320px pane content width).
            Node(
                test_id: "ks-cq-badge",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .padding(8.0)
                        .radius(6.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default)
                        .at_container_with(ContainerQuery::min_width(320), |p| {
                            p.border(2.0, theme.status.accent.text)
                        })
                },
            ) {
                Text(
                    "Wide pane (>= 320px) accents this card",
                    style: caption_muted_style,
                )
            }
            // Direct child of `ks-cq-pane`: queries the pane's content width (stacks below 300px).
            ScaledRow(test_id: "ks-cq-row", stack_below_width: 299u16) {
                Text(
                    "Container Layout",
                    test_id: "ks-cq-row-label",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .font_weight(600)
                            .color(theme.text.primary)
                    },
                )
                Text(
                    "Adapts to pane width",
                    test_id: "ks-cq-row-value",
                    style: caption_muted_style,
                )
            }
            // Compact size-container indicator bar (zero vertical padding so height queries match exact bounds).
            Node(
                test_id: "ks-cq-size",
                style: TypedStyle::new()
                    .width_px(160.0)
                    .max_width_pct(100.0)
                    .height_px(64.0)
                    .flex_col()
                    .justify_content(FlexJustify::Center)
                    .gap(4.0)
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
                                .width_pct(100.0)
                                .height_px(8.0)
                                .radius(4.0)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default)
                                .at_container_with(ContainerQuery::min_height(48), |p| {
                                    p.border(2.0, theme.status.accent.text)
                                })
                        },
                    )
                }
            }
            // Only the meter has a fixed query height. Let its caption grow with the text scale.
            Text("Size-adaptive meter", style: caption_muted_style)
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
                .bg(theme.surface.base)
                .radius(8.0)
        }) {
            Text(
                "Secondary Pane",
                style: ui_bold_style,
            )
            Text(
                "Collapsible inspector pane with proportional min/max bounds.",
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
                    "Resizable SplitPane, WAI-ARIA Tabs, nativeview-virtual-list showcase (FenwickSizeTree, Masonry, Slivers, Streaming Chat, Recycled 100k), and KeyboardAvoidingView.",
                    pseudo(),
                ),
                tag: "4 Layout Engines",
            )

            // Scroll Snapping Showcase (carousel + wheel picker with native platform scroll physics)
            ScrollSnapShowcase(pseudo: pseudo)

            // Tabs Showcase (persisted active_tab)
            DemoStage(
                test_id: "ks-tabs-card",
                title: move || Some(copy("TabsRoot / TabList / TabTrigger / TabPanel", pseudo())),
            ) {
                TabsRoot(
                    value: move || Some(handle.read_state().active_tab),
                    id_prefix: "ks-tabs",
                    on_change: move |next: String| {
                        handle.update(|st| st.active_tab = next);
                    },
                ) {
                    TabList(
                        gliding: true,
                        hover_glide: true,
                        indicator_fit: GlideFit::Fill,
                    ) {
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

            // Gliding Sidebar & Hover Indicator Showcase
            SidebarGlideShowcase(pseudo: pseudo)

            // Accordion & Collapsible Disclosure Showcase
            DemoStage(
                test_id: "ks-disclosure-card",
                title: move || Some(copy("Accordion & Collapsible", pseudo())),
            ) {
                Accordion(
                    test_id: "ks-accordion",
                    items: accordion_items,
                    default_open_id: "store",
                )
                Collapsible(
                    test_id: "ks-collapsible",
                    open: collapsible_open,
                    on_open_change: move |next: bool| collapsible_open.set(next),
                    trigger: AnyView::new(view! {
                        Text(
                            move || {
                                if collapsible_open.get() {
                                    copy("Hide Collapsible Diagnostics", pseudo())
                                } else {
                                    copy("Show Collapsible Diagnostics", pseudo())
                                }
                            },
                            style: ui_bold_style,
                        )
                    }),
                    children: ChildrenFn::new(|| {
                        AnyView::new(view! {
                            Text(
                                "Collapsible mounts arbitrary custom trigger and panel content with aria-expanded and aria-controls wiring.",
                                test_id: "ks-collapsible-body",
                                style: ui_secondary_style,
                            )
                        })
                    }),
                )
            }

            // Interactive SplitPane (measured responsive width)
            DemoStage(
                test_id: "ks-split-pane-card",
                title: move || Some(copy("Resizable SplitPane", pseudo())),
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
                        move || {
                            match split_host_rect.get() {
                                Some(r) if r.width > 0.0 => format!("Measured container: {:.0}px", r.width),
                                _ => "Responsive proportional split container".to_owned(),
                            }
                        },
                        style: caption_muted_style,
                    )
                    Badge(
                        label: move || {
                            let r = split_ratio.get();
                            format!("Split Ratio: {:.0}% / {:.0}%", r * 100.0, (1.0 - r) * 100.0)
                        },
                        variant: BadgeVariant::Accent,
                    )
                }
                Node(
                    node_ref: split_host_ref,
                    style: move || {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .min_height_px(use_theme().scaled_control_px(164.0))
                    },
                ) {
                    SplitPane(
                        test_id: "ks-split-pane",
                        orientation: Orientation::Horizontal,
                        initial_ratio: 0.42f32,
                        container_size: move || {
                            split_host_rect
                                .get()
                                .filter(|r| r.width > 0.0)
                                .map_or(800.0, |r| r.width.max(240.0))
                        },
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

            DockShowcase(pseudo: pseudo)

            // Virtualization Showcase (`nativeview-virtual-list`)
            VirtualizationShowcase(pseudo: pseudo)

            // KeyboardAvoidingView Preview (flattened single stage)
            DemoStage(
                test_id: "ks-keyboard-avoiding-card",
                title: move || Some(copy("KeyboardAvoidingView Preview", pseudo())),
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
                        "Consumes bottom safe area and pads above the on-screen keyboard.",
                        style: caption_muted_style,
                    )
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
                KeyboardAvoidingView(
                    test_id: "ks-keyboard-avoiding",
                    extra_bottom_padding: simulated_kb_px,
                ) {
                    Node(style: move || {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(8.0)
                            .padding(12.0)
                            .radius(8.0)
                            .bg(use_theme().surface.base)
                    }) {
                        Text(
                            move || {
                                let live_kb = use_keyboard_insets();
                                let live_safe_area = nativeview_view::use_window_safe_area_insets();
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
                                with: || nativeview_ui::parts::InteractionProps::new().keep_focus_on_press(true),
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

            // Layout Observer Showcase (`use_node_rect` + `on_layout` via lazy `ResizeObserver`)
            LayoutObserverShowcase(pseudo: pseudo)

            // Drag & Drop Showcase (internal reorder + multi-file OS drop)
            DragDropShowcase(pseudo: pseudo)
        }
    }
}
