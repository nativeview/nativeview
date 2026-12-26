//! Anchored `Popover` placement switcher, live-wired `DropdownMenu` actions (layout inspector,
//! binary snapshot capture, session reset), and `Tooltip` demo stage.

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, use_toast, Alignment, Button, ButtonSize, ButtonVariant, DropdownMenu, HoverCard,
    MenuItem, Placement, Popover, PositionOptions, Separator, Side, ToastOptions, ToastVariant,
    Tooltip, TooltipGroup, TooltipTrigger,
};
use nativeview_view::{component, view, AnyView, ChildrenFn, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;
use crate::state::{
    encode_kitchen_sink_state, KitchenSinkState, KITCHEN_SINK_STATE_VERSION,
};

const PLACEMENTS: [(&str, Placement); 6] = [
    ("Top", Placement::from_side_align(Side::Top, Alignment::Center)),
    ("Bottom", Placement::from_side_align(Side::Bottom, Alignment::Center)),
    ("Left", Placement::from_side_align(Side::Left, Alignment::Center)),
    ("Right", Placement::from_side_align(Side::Right, Alignment::Center)),
    ("BottomStart", Placement::from_side_align(Side::Bottom, Alignment::Start)),
    ("TopEnd", Placement::from_side_align(Side::Top, Alignment::End)),
];

#[component]
pub(super) fn PopoverMenuStage(handle: AppHandle) -> impl View {
    let toast = use_toast();
    let popover_open = LocalSignal::new(false);
    let placement_idx = LocalSignal::new(4usize);
    let menu_open = LocalSignal::new(false);
    let menu_selected = LocalSignal::new("None".to_owned());
    let active_tool = LocalSignal::new(0usize);
    let menu_feedback = LocalSignal::new("Choose an action from DropdownMenu to run it live.".to_owned());

    let pseudo = move || handle.read_state().pseudo_locale;

    let menu_items = vec![
        MenuItem::new("inspect", "Inspect Scene Graph"),
        MenuItem::new("snapshot", "Capture Binary Snapshot"),
        MenuItem::new("locked", "Disabled Action").disabled(true),
        MenuItem::new("clear", "Reset Session").destructive(true),
    ];

    let placement_entries: Vec<(usize, &'static str)> = PLACEMENTS
        .iter()
        .enumerate()
        .map(|(i, (lbl, _))| (i, *lbl))
        .collect();

    view! {
        DemoStage(
            test_id: "ks-popover-dropdown-card",
            title: move || Some(copy("Popover, DropdownMenu, Tooltip & HoverCard", pseudo())),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(6.0)
                    .align_items(FlexAlign::Center),
            ) {
                for entry in placement_entries key |&(i, _)| i {
                    Button(
                        test_id: format!("ks-placement-{}", entry.peek().1),
                        variant: move || {
                            if placement_idx.get() == entry.peek().0 {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Ghost
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| placement_idx.set(entry.peek().0),
                    ) {
                        Text(entry.peek().1)
                    }
                }
            }
            Text(
                move || {
                    let lbl = PLACEMENTS[placement_idx.get() % PLACEMENTS.len()].0;
                    format!(
                        "Live anchored placement: {lbl} (top-layer CSS Anchor Positioning / Skia overlay with flip & shift)"
                    )
                },
                test_id: "ks-positioning-readout",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .color(theme.text.tertiary)
                },
            )
            Separator(margin: 0.0)
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(12.0)
                    .align_items(FlexAlign::FlexStart),
            ) {
                Popover(
                    test_id: "ks-popover",
                    open: popover_open,
                    trigger_label: move || copy("Toggle Popover", pseudo()),
                    position_options: move || {
                        let active = PLACEMENTS[placement_idx.get() % PLACEMENTS.len()];
                        Some(PositionOptions {
                            placement: active.1,
                            offset: 8.0,
                            flip: true,
                            shift: true,
                            viewport_padding: 8.0,
                            ..Default::default()
                        })
                    },
                    on_open_change: move |next: bool| popover_open.set(next),
                ) {
                    Node(style: TypedStyle::new().flex_col().gap(6.0)) {
                        Text(
                            move || {
                                let lbl = PLACEMENTS[placement_idx.get() % PLACEMENTS.len()].0;
                                format!("Anchored Popover ({lbl})")
                            },
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            "Anchored live to the trigger with collision flip & shift.",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
                        )
                    }
                }

                DropdownMenu(
                    test_id: "ks-dropdown",
                    open: menu_open,
                    trigger_label: move || format!("Actions ({})", menu_selected.get()),
                    items: menu_items,
                    on_open_change: move |next: bool| menu_open.set(next),
                    on_select: move |id: String| {
                        menu_selected.set(id.clone());
                        menu_open.set(false);
                        match id.as_str() {
                            "inspect" => {
                                match handle.toggle_inspector() {
                                    Ok(open) => {
                                        let msg = if open {
                                            "Layout inspector enabled"
                                        } else {
                                            "Layout inspector disabled"
                                        };
                                        menu_feedback.set(msg.to_owned());
                                        toast.push(
                                            ToastOptions::new(msg)
                                                .with_description("Synced with the Workbench Layout Inspector toggle.")
                                                .with_variant(ToastVariant::Info),
                                        );
                                    }
                                    Err(nativeview_host_services::ServiceError::Unsupported) => {
                                        let msg = "Layout inspector unavailable in this bundle";
                                        menu_feedback.set(msg.to_owned());
                                        toast.push(
                                            ToastOptions::new(msg)
                                                .with_description("Run the dev bundle or a host with the layout inspector enabled.")
                                                .with_variant(ToastVariant::Warning),
                                        );
                                    }
                                    Err(err) => {
                                        let msg = format!("Layout inspector failed: {err}");
                                        menu_feedback.set(msg.clone());
                                        toast.push(
                                            ToastOptions::new("Layout inspector failed")
                                                .with_description(msg)
                                                .with_variant(ToastVariant::Danger),
                                        );
                                    }
                                }
                            }
                            "snapshot" => {
                                let bytes = encode_kitchen_sink_state(&handle.peek_state());
                                let summary = format!(
                                    "Captured binary snapshot ({} bytes, v{KITCHEN_SINK_STATE_VERSION})",
                                    bytes.len()
                                );
                                menu_feedback.set(summary.clone());
                                toast.push(
                                    ToastOptions::new("Binary Snapshot Captured")
                                        .with_description(summary)
                                        .with_variant(ToastVariant::Success),
                                );
                            }
                            "clear" => {
                                handle.update(|st| {
                                    let active_section = st.active_section;
                                    let os = st.os;
                                    let chrome_mode = st.chrome_mode;
                                    let desktop_menu_caps = st.desktop_menu_caps;
                                    let desktop_menu_installed = st.desktop_menu_installed;
                                    let desktop_tray_active = st.desktop_tray_active;
                                    *st = KitchenSinkState {
                                        active_section,
                                        os,
                                        chrome_mode,
                                        desktop_menu_caps,
                                        desktop_menu_installed,
                                        desktop_tray_active,
                                        ..KitchenSinkState::default()
                                    };
                                });
                                if handle.inspector_open.peek() {
                                    let _ = handle.toggle_inspector();
                                }
                                placement_idx.set(4);
                                menu_feedback.set("Session reset to default demo state.".to_owned());
                                toast.push(
                                    ToastOptions::new("Session Reset")
                                        .with_description("Restored counter, toggles, locale, and theme defaults.")
                                        .with_variant(ToastVariant::Warning),
                                );
                            }
                            _ => {
                                menu_feedback.set(format!("Selected action: {id}"));
                            }
                        }
                    },
                )

                Tooltip(
                    test_id: "ks-tooltip",
                    content: "Hover or focus accessible tooltip overlay",
                    trigger: TooltipTrigger::Wrapper,
                ) {
                    Node(style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .padding_xy(theme.spacing.md, theme.spacing.sm)
                            .radius(theme.radius.md)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default)
                    }) {
                        Text(
                            move || copy("Hover / Focus Tooltip", pseudo()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .font_weight(500)
                                    .color(theme.text.primary)
                            },
                        )
                    }
                }

                TooltipGroup(open_delay_ms: 500u32, warm_window_ms: 400u32) {
                    Node(
                        test_id: "ks-tooltip-toolbar",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(4.0)
                                .padding(4.0)
                                .radius(theme.radius.lg)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        },
                    ) {
                        Tooltip(test_id: "ks-tool-select", content: "Select") {
                            Button(
                                test_id: "ks-tool-select-btn",
                                accessibility_label: "Select",
                                variant: move || if active_tool.get() == 0 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    active_tool.set(0);
                                    menu_feedback.set("Tool: Select".to_owned());
                                },
                            ) {
                                "↖"
                            }
                        }
                        Tooltip(test_id: "ks-tool-frame", content: "Frame") {
                            Button(
                                test_id: "ks-tool-frame-btn",
                                accessibility_label: "Frame",
                                variant: move || if active_tool.get() == 1 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    active_tool.set(1);
                                    menu_feedback.set("Tool: Frame".to_owned());
                                },
                            ) {
                                "#"
                            }
                        }
                        Tooltip(test_id: "ks-tool-rect", content: "Rectangle") {
                            Button(
                                test_id: "ks-tool-rect-btn",
                                accessibility_label: "Rectangle",
                                variant: move || if active_tool.get() == 2 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    active_tool.set(2);
                                    menu_feedback.set("Tool: Rectangle".to_owned());
                                },
                            ) {
                                "□"
                            }
                        }
                        Tooltip(test_id: "ks-tool-ellipse", content: "Ellipse") {
                            Button(
                                test_id: "ks-tool-ellipse-btn",
                                accessibility_label: "Ellipse",
                                variant: move || if active_tool.get() == 3 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    active_tool.set(3);
                                    menu_feedback.set("Tool: Ellipse".to_owned());
                                },
                            ) {
                                "○"
                            }
                        }
                        Tooltip(test_id: "ks-tool-text", content: "Text") {
                            Button(
                                test_id: "ks-tool-text-btn",
                                accessibility_label: "Text",
                                variant: move || if active_tool.get() == 4 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    active_tool.set(4);
                                    menu_feedback.set("Tool: Text".to_owned());
                                },
                            ) {
                                "T"
                            }
                        }
                        Tooltip(test_id: "ks-tool-pencil", content: "Pencil") {
                            Button(
                                test_id: "ks-tool-pencil-btn",
                                accessibility_label: "Pencil",
                                variant: move || if active_tool.get() == 5 { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    active_tool.set(5);
                                    menu_feedback.set("Tool: Pencil".to_owned());
                                },
                            ) {
                                "✎"
                            }
                        }
                    }
                }

                HoverCard(
                    test_id: "ks-hover-card",
                    open_on_click: true,
                    trigger: AnyView::new(view! {
                        Node(style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding_xy(theme.spacing.md, theme.spacing.sm)
                                .radius(theme.radius.md)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        }) {
                            Text(
                                move || copy("Hover / Click HoverCard", pseudo()),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.body.size)
                                        .font_weight(500)
                                        .color(theme.text.primary)
                                },
                            )
                        }
                    }),
                    children: ChildrenFn::new(|| {
                        AnyView::new(view! {
                            Node(style: TypedStyle::new().flex_col().gap(4.0)) {
                                Text(
                                    "Rich HoverCard Preview",
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.ui.size)
                                            .line_height_ratio(theme.typography.ui.line_height)
                                            .font_weight(700)
                                            .color(theme.text.primary)
                                    },
                                )
                                Text(
                                    "Supports delayed hover open, hover-grace bridging, focus, click toggle, and Escape dismissal.",
                                    style: move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.caption.size)
                                            .line_height_ratio(theme.typography.caption.line_height)
                                            .color(theme.text.tertiary)
                                    },
                                )
                            }
                        })
                    }),
                )
            }
            Text(
                move || menu_feedback.get(),
                test_id: "ks-dropdown-feedback",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.tertiary)
                },
            )
        }
    }
}
