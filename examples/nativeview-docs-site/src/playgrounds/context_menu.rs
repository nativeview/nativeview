//! Interactive `"module-context-menu"` playground exercising `nv.context_menu` (`ContextMenuSpec`)
//! composed through `nativeview_primitives::context_menu` and live `PresentationPolicy` switching.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{DemoPanel, DemoStat, demo_choice};
use nativeview_reactive::{Callback, LocalSignal, create_effect};
use nativeview_style::{TypedStyle, tw};
use nativeview_ui::primitives::context_menu::{
    CheckboxItem, Content, ContextMenuItem, ContextMenuSpec, Item, Label, MenuAction,
    MenuActionAttributes, MenuItemState, MenuSubmenu, Root, Separator, Trigger,
    use_context_menu_presentation,
};
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, PresentationMode, PresentationPolicy, use_theme,
};
use nativeview_view::{AnyView, ChildrenFn, Node, Text, View, component};

pub const MODULE_CONTEXT_MENU_SOURCE: &str = r#"use nativeview_reactive::{Callback, LocalSignal};
use nativeview_ui::primitives::context_menu::{
    CheckboxItem, Content, ContextMenuItem, ContextMenuSpec, Item, MenuAction,
    MenuActionAttributes, MenuItemState, Root, Separator, Trigger,
};
use nativeview_ui::PresentationPolicy;
use nativeview_view::{AnyView, ChildrenFn, Node, Text, View, component};

#[component]
pub fn ContextMenuDemo() -> impl View {
    let pinned = LocalSignal::new(true);
    let last_action = LocalSignal::new("None".to_owned());

    Root::builder()
        .presentation(PresentationPolicy::ADAPTIVE)
        .spec(move || {
            ContextMenuSpec::new(vec![
                MenuAction::new(1, "Pin Card")
                    .state(if pinned.get() { MenuItemState::On } else { MenuItemState::Off })
                    .keeps_menu_presented()
                    .into(),
                ContextMenuItem::Separator,
                MenuAction::new(2, "Delete").destructive().into(),
            ])
            .title("Card Actions")
        })
        .on_action(Callback::new(move |id: u32| match id {
            1 => pinned.set(!pinned.get()),
            2 => last_action.set("Delete".to_owned()),
            _ => {}
        }))
        .children(AnyView::new((
            Trigger::builder()
                .children(AnyView::new(Node::new().child(Text("Right-click this card"))))
                .build(),
            Content::builder()
                .children(ChildrenFn::new(move || {
                    AnyView::new((
                        CheckboxItem::builder()
                            .state(move || {
                                if pinned.get() { MenuItemState::On } else { MenuItemState::Off }
                            })
                            .attributes(MenuActionAttributes::KEEPS_MENU_PRESENTED)
                            .on_select(Callback::new(move |()| pinned.set(!pinned.get())))
                            .children(AnyView::new(Text("Pin Card")))
                            .build(),
                        Separator::builder().build(),
                        Item::builder()
                            .attributes(MenuActionAttributes::DESTRUCTIVE)
                            .on_select(Callback::new(move |()| last_action.set("Delete".to_owned())))
                            .children(AnyView::new(Text("Delete")))
                            .build(),
                    ))
                }))
                .build(),
        )))
        .build()
}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PolicyChoice {
    Custom,
    Adaptive,
    NativePopup,
    Native,
}

impl PolicyChoice {
    const OPTIONS: [(Self, &'static str, &'static str); 4] = [
        (Self::Custom, "custom", "Custom"),
        (Self::Adaptive, "adaptive", "Adaptive"),
        (Self::NativePopup, "native-popup", "Native popup"),
        (Self::Native, "native", "Native"),
    ];

    const fn to_policy(self) -> PresentationPolicy {
        match self {
            Self::Custom => PresentationPolicy::CUSTOM,
            Self::Adaptive => PresentationPolicy::ADAPTIVE,
            Self::NativePopup => PresentationPolicy::NATIVE_POPUP,
            Self::Native => PresentationPolicy::NATIVE,
        }
    }
}

/// What the chosen policy resolved to on this host (the toolbar shows the request).
const fn mode_label(mode: PresentationMode) -> &'static str {
    match mode {
        PresentationMode::Custom => "Custom overlay",
        PresentationMode::NativePopup => "Native popup",
        PresentationMode::Native => "Native menu",
    }
}

/// Mirrors the resolved presentation mode (only readable inside the menu `Root`) into `out`.
#[component]
fn ResolvedModeProbe(out: LocalSignal<&'static str>) -> impl View {
    create_effect(move || out.set(mode_label(use_context_menu_presentation())));
}

#[component]
pub fn ModuleContextMenuDemo() -> impl View {
    let policy_choice = LocalSignal::new(PolicyChoice::Custom);
    let resolved = LocalSignal::new(mode_label(PresentationMode::Custom));
    let open = LocalSignal::new(false);
    let pinned = LocalSignal::new(true);
    let last_action = LocalSignal::new("None".to_owned());

    let native_spec = move || {
        ContextMenuSpec::new(vec![
            MenuAction::new(1, "Pin Card")
                .subtitle("Keep menu open while toggling")
                .icon("pin")
                .state(if pinned.get() {
                    MenuItemState::On
                } else {
                    MenuItemState::Off
                })
                .keeps_menu_presented()
                .into(),
            MenuAction::new(2, "Duplicate").icon("doc.on.doc").into(),
            MenuSubmenu::new(
                3,
                "Share",
                vec![MenuAction::new(4, "Copy Link").icon("link").into()],
            )
            .into(),
            ContextMenuItem::Separator,
            MenuAction::new(5, "Delete")
                .icon("trash")
                .destructive()
                .into(),
        ])
        .title("Card Actions")
    };

    let item_style = move |destructive: bool| {
        let theme = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .flex_row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::SpaceBetween)
            .gap(8.0)
            .padding_xy(10.0, 6.0)
            .radius(6.0)
            .color(if destructive {
                theme.status.danger.text
            } else {
                theme.text.primary
            })
    };

    let card = Node::new()
        .style(TypedStyle::row().width_pct(100.0).align_items(FlexAlign::Center).gap(12.0))
        .child(
            Node::new()
                .style(TypedStyle::col().flex_grow(1.0).min_width_px(0.0).gap(3.0))
                .child(Text("Release artifact").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .font_weight(600)
                        .color(theme.text.primary)
                }))
                .child(Text("Right-click or long-press this card.").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .color(theme.text.secondary)
                })),
        )
        .child(
            Button::builder()
                .test_id("pg-cm-open-btn")
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .on_press(Callback::new(move |()| open.set(!open.get())))
                .children(AnyView::new(Text(move || if open.get() { "Close menu" } else { "Open menu" })))
                .build(),
        );

    let menu = Root::builder()
        .open(move || Some(open.get()))
        .on_open_change(Callback::new(move |next: bool| open.set(next)))
        .presentation(move || Some(policy_choice.get().to_policy()))
        .spec(native_spec)
        .accessibility_label("Card context menu")
        .on_action(Callback::new(move |id: u32| match id {
            1 => {
                pinned.set(!pinned.get());
                last_action.set("Pin Card".to_owned());
            }
            2 => last_action.set("Duplicate".to_owned()),
            4 => last_action.set("Copy Link".to_owned()),
            5 => last_action.set("Delete".to_owned()),
            _ => {}
        }))
        .children(AnyView::new(
            Node::new()
                .style(TypedStyle::col().width_pct(100.0))
                .child(ResolvedModeProbe::new(resolved))
                .child(
                    Trigger::builder()
                        .test_id("pg-cm-trigger")
                        .nv_style(move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .width_pct(100.0)
                                .padding_xy(16.0, 14.0)
                                .radius(10.0)
                                .bg(theme.surface.base)
                                .border(1.0, theme.border.default)
                        })
                        .children(AnyView::new(card))
                        .build(),
                )
                .child(
                    Content::builder()
                        .test_id("pg-cm-content")
                        .nv_style(move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .min_width_px(210.0)
                                .gap(4.0)
                                .padding(6.0)
                                .radius(10.0)
                                .bg(theme.surface.overlay)
                                .border(1.0, theme.border.default)
                        })
                        .children(ChildrenFn::new(move || {
                            AnyView::new((
                                Label::builder()
                                    .class(tw!("px-2 py-1 text-xs font-semibold text-muted-foreground"))
                                    .children(AnyView::new(Text("Card Actions")))
                                    .build(),
                                CheckboxItem::builder()
                                    .test_id("pg-cm-item-pin")
                                    .state(move || {
                                        if pinned.get() {
                                            MenuItemState::On
                                        } else {
                                            MenuItemState::Off
                                        }
                                    })
                                    .attributes(MenuActionAttributes::KEEPS_MENU_PRESENTED)
                                    .nv_style(move || Some(item_style(false)))
                                    .on_select(Callback::new(move |()| {
                                        pinned.set(!pinned.get());
                                        last_action.set("Pin Card".to_owned());
                                    }))
                                    .children(AnyView::new(Text(move || {
                                        if pinned.get() {
                                            "✓ Pin Card (keeps open)"
                                        } else {
                                            "  Pin Card (keeps open)"
                                        }
                                    })))
                                    .build(),
                                Item::builder()
                                    .test_id("pg-cm-item-duplicate")
                                    .nv_style(move || Some(item_style(false)))
                                    .on_select(Callback::new(move |()| {
                                        last_action.set("Duplicate".to_owned());
                                    }))
                                    .children(AnyView::new(Text("Duplicate")))
                                    .build(),
                                Item::builder()
                                    .test_id("pg-cm-item-copy")
                                    .nv_style(move || Some(item_style(false)))
                                    .on_select(Callback::new(move |()| {
                                        last_action.set("Copy Link".to_owned());
                                    }))
                                    .children(AnyView::new(Text("Copy Link")))
                                    .build(),
                                Separator::builder()
                                    .class(tw!("h-px bg-border my-1"))
                                    .build(),
                                Item::builder()
                                    .test_id("pg-cm-item-delete")
                                    .attributes(MenuActionAttributes::DESTRUCTIVE)
                                    .nv_style(move || Some(item_style(true)))
                                    .on_select(Callback::new(move |()| {
                                        last_action.set("Delete".to_owned());
                                    }))
                                    .children(AnyView::new(Text("Delete")))
                                    .build(),
                            ))
                        }))
                        .build(),
                ),
        ))
        .build();

    DemoPanel::new("pg-cm-root")
        .control(demo_choice(
            "pg-cm-policy",
            "Presentation policy",
            &PolicyChoice::OPTIONS,
            move || policy_choice.get(),
            move |choice| {
                open.set(false);
                policy_choice.set(choice);
            },
        ))
        .demo(menu)
        .fill()
        .stat(DemoStat::new("pg-cm-mode", "Resolved", move || resolved.get().to_owned()))
        .stat(DemoStat::new("pg-cm-pinned", "Pinned", move || if pinned.get() { "On".to_owned() } else { "Off".to_owned() }))
        .stat(DemoStat::new("pg-cm-last-action", "Last action", move || last_action.get()))
        .build()
}
