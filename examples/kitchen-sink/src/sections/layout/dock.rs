//! Docking workspace (Layout section): panels that people move, resize, fold to a spine, and maximize, with the header
//! modes and both reading directions.

use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::components::dock::{DockCenterDrop, DockHeaderMode, DockSizeConstraints};
use nativeview_ui::{
    use_dock_state, use_theme, Button, ButtonSize, ButtonVariant, DockLayout, DockPanel, DockTreeState, Input,
    Orientation,
};
use nativeview_view::{component, view, AnyView, Node, Prop, ScrollProps, Text, View};

use crate::i18n_copy::copy;
use crate::sections::{caption_muted_style, ui_text_style, DemoStage};

const MODES: [(DockHeaderMode, &str); 3] = [
    (DockHeaderMode::Tabs, "Tabs"),
    (DockHeaderMode::SingleTitle, "Titles"),
    (DockHeaderMode::Hidden, "No headers"),
];

fn workspace() -> DockTreeState<&'static str> {
    let list = DockTreeState::single(vec![DockPanel::new("inbox", "Inbox").min_width_px(140.0).closable(false)]);
    let mail = DockTreeState::single(vec![
        DockPanel::new("message", "Message").min_width_px(160.0),
        DockPanel::new("draft", "Draft"),
        DockPanel::new("files", "Attachments"),
    ]);
    let notes = DockTreeState::single(vec![DockPanel::new("notes", "Notes"), DockPanel::new("contact", "Contact")]);
    let right = DockTreeState::split(Orientation::Vertical, 0.6, mail, notes);
    let mut tree = DockTreeState::split(Orientation::Horizontal, 0.3, list, right);
    for (panel, threshold) in [("inbox", 90.0), ("notes", 70.0)] {
        if let Some((group, _)) = tree.find_panel(&panel) {
            tree.set_group_constraints(group, DockSizeConstraints::NONE.with_collapse_threshold_px(threshold));
        }
    }
    tree
}

fn content(panel: &'static str) -> AnyView {
    if panel == "draft" {
        let draft = Signal::new(String::from("Dear Ines,"));
        return AnyView::new(view! {
            Node(style: TypedStyle::new().padding(12.0)) {
                Input(test_id: "ks-dock-draft", label: "Reply", value: move || draft.get(), on_change: move |next: String| draft.set(next))
            }
        });
    }
    let lines: Vec<String> = match panel {
        "inbox" => (1..=40).map(|n| format!("Order {} is ready", 2400 + n)).collect(),
        "message" => (1..=20).map(|n| format!("Line {n}: the parts arrive on Tuesday.")).collect(),
        "files" => vec!["invoice-2417.pdf".into(), "floor-plan.png".into()],
        "notes" => vec!["Ask about the second delivery.".into(), "Invoice goes to the office.".into()],
        _ => vec!["Ines Moreau".into(), "+33 1 23 45 67 89".into()],
    };
    let mut text = Node::new().style(TypedStyle::col().padding(12.0).gap(8.0));
    for line in lines {
        text = text.child(Text(line).style(ui_text_style));
    }
    AnyView::new(
        Node::new()
            .test_id(format!("ks-dock-{panel}"))
            .with(ScrollProps::new())
            .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
            .child(text),
    )
}

#[component]
pub fn DockShowcase(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let mode = LocalSignal::new(DockHeaderMode::Tabs);
    let is_rtl = LocalSignal::new(false);
    let is_swap = LocalSignal::new(false);
    let dock = use_dock_state(workspace());
    let mut controls = Node::new().style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0));
    for (at, (choice, label)) in MODES.into_iter().enumerate() {
        controls = controls.child(view! {
            Button(
                test_id: format!("ks-dock-mode-{at}"),
                label: label,
                size: ButtonSize::Sm,
                variant: move || if mode.get() == choice { ButtonVariant::Primary } else { ButtonVariant::Outline },
                on_press: move |()| mode.set(choice),
            )
        });
    }
    let controls = controls
        .child(view! {
            Button(
                test_id: "ks-dock-rtl",
                label: "Right to left",
                size: ButtonSize::Sm,
                variant: move || if is_rtl.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                on_press: move |()| is_rtl.set(!is_rtl.peek()),
            )
        })
        .child(view! {
            Button(
                test_id: "ks-dock-swap",
                label: "Swap only",
                size: ButtonSize::Sm,
                variant: move || if is_swap.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                on_press: move |()| is_swap.set(!is_swap.peek()),
            )
        })
        .child(view! {
            Button(
                test_id: "ks-dock-reset",
                label: "Start again",
                size: ButtonSize::Sm,
                variant: ButtonVariant::Ghost,
                on_press: move |()| dock.replace_layout(workspace()),
            )
        });
    view! {
        DemoStage(
            test_id: "ks-dock-card",
            title: move || Some(copy("Docking workspace", pseudo.get())),
        ) {
            Text(
                "Drag a tab to a side or the middle of a group, or to the edge of the whole dock. From the keyboard, press Space on it and use the arrow keys.",
                style: caption_muted_style,
            )
            Node(style: TypedStyle::new().width_pct(100.0)) {
                {controls}
            }
            Node(style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(420.0)
                    .overflow_clip()
                    .radius(theme.radius.md)
                    .border(1.0, theme.border.default)
            }) {
                DockLayout(
                    dock: dock,
                    test_id: "ks-dock",
                    header_mode: move || mode.get(),
                    center_drop: move || if is_swap.get() { DockCenterDrop::Swap } else { DockCenterDrop::TabAndSwap },
                    direction: move || Some(if is_rtl.get() { LayoutDirection::Rtl } else { LayoutDirection::Ltr }),
                    render_panel: content,
                )
            }
        }
    }
}
