//! Interactive `"module-context-menu"` playground exercising `nv.context_menu` (`ContextMenuSpec`)
//! composed through `nativeview_primitives::context_menu` and live `PresentationPolicy` switching.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::primitives::context_menu::{
    CheckboxItem, Content, ContextMenuItem, ContextMenuSpec, Item, Label, MenuAction,
    MenuActionAttributes, MenuItemState, MenuSubmenu, Root, Separator, Trigger,
    use_context_menu_presentation,
};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, PresentationMode, PresentationPolicy,
    use_theme,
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
    const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Custom, "custom", "Custom"),
        (Self::Adaptive, "adaptive", "Adaptive"),
        (Self::NativePopup, "native-popup", "NativePopup"),
        (Self::Native, "native", "Native"),
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Custom => "Custom",
            Self::Adaptive => "Adaptive",
            Self::NativePopup => "NativePopup",
            Self::Native => "Native",
        }
    }

    const fn to_policy(self) -> PresentationPolicy {
        match self {
            Self::Custom => PresentationPolicy::CUSTOM,
            Self::Adaptive => PresentationPolicy::ADAPTIVE,
            Self::NativePopup => PresentationPolicy::NATIVE_POPUP,
            Self::Native => PresentationPolicy::NATIVE,
        }
    }
}

fn mode_label(mode: PresentationMode) -> &'static str {
    match mode {
        PresentationMode::Custom => "Resolved: Custom overlay",
        PresentationMode::NativePopup => "Resolved: NativePopup (nv.context_menu)",
        PresentationMode::Native => "Resolved: Native (nv.context_menu)",
    }
}

#[component]
fn ResolvedModeReadout() -> impl View {
    Badge::new(move || mode_label(use_context_menu_presentation()))
        .test_id("pg-cm-mode-badge")
        .variant(BadgeVariant::Neutral)
}

#[component]
pub fn ModuleContextMenuDemo() -> impl View {
    let policy_choice = LocalSignal::new(PolicyChoice::Custom);
    let open = LocalSignal::new(false);
    let pinned = LocalSignal::new(true);
    let last_action = LocalSignal::new("None".to_owned());

    let policy_bar = {
        let mut row = Node::new().style(
            TypedStyle::row()
                .width_pct(100.0)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(6.0),
        );
        for (choice, slug, label) in PolicyChoice::ALL {
            row = row.child(
                Button::builder()
                    .test_id(format!("pg-cm-policy-{slug}"))
                    .variant(move || {
                        if policy_choice.get() == choice {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    })
                    .size(ButtonSize::Sm)
                    .on_press(Callback::new(move |()| {
                        open.set(false);
                        policy_choice.set(choice);
                    }))
                    .children(AnyView::new(Text(label)))
                    .build(),
            );
        }
        row
    };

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

    Node::new()
        .test_id("pg-cm-root")
        .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(12.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(
                            Badge::new(move || format!("Policy: {}", policy_choice.get().label()))
                                .test_id("pg-cm-policy-badge")
                                .variant(BadgeVariant::Accent),
                        )
                        .child(
                            Badge::new(move || {
                                if pinned.get() {
                                    "Pinned: On"
                                } else {
                                    "Pinned: Off"
                                }
                            })
                            .test_id("pg-cm-pin-badge")
                            .variant(move || {
                                if pinned.get() {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Neutral
                                }
                            }),
                        ),
                )
                .child(
                    Badge::new(move || format!("Last action: {}", last_action.get()))
                        .test_id("pg-cm-action-badge")
                        .variant(BadgeVariant::Neutral),
                ),
        )
        .child(policy_bar)
        .child(
            Root::builder()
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
                        .style(TypedStyle::col().width_pct(100.0).gap(10.0))
                        .child(ResolvedModeReadout::new())
                        .child(
                            Trigger::builder()
                                .test_id("pg-cm-trigger")
                                .nv_style(move || {
                                    let theme = use_theme();
                                    TypedStyle::col()
                                        .width_pct(100.0)
                                        .gap(8.0)
                                        .padding(14.0)
                                        .radius(10.0)
                                        .bg(theme.surface.base)
                                        .border(1.0, theme.border.default)
                                })
                                .children(AnyView::new(
                                    Node::new()
                                        .style(
                                            TypedStyle::row()
                                                .width_pct(100.0)
                                                .flex_wrap(FlexWrap::Wrap)
                                                .justify_content(FlexJustify::SpaceBetween)
                                                .align_items(FlexAlign::Center)
                                                .gap(8.0),
                                        )
                                        .child(
                                            Node::new()
                                                .style(TypedStyle::col().gap(2.0))
                                                .child(
                                                    Text("Release Artifact Card").style(move || {
                                                        TypedStyle::new()
                                                            .font_size(14.0)
                                                            .font_weight(600)
                                                            .color(use_theme().text.primary)
                                                    }),
                                                )
                                                .child(
                                                    Text(
                                                        "Right-click, long-press, or toggle the custom overlay menu below.",
                                                    )
                                                    .style(move || {
                                                        TypedStyle::new()
                                                            .font_size(12.0)
                                                            .color(use_theme().text.secondary)
                                                    }),
                                                ),
                                        )
                                        .child(
                                            Button::builder()
                                                .test_id("pg-cm-open-btn")
                                                .variant(ButtonVariant::Secondary)
                                                .size(ButtonSize::Sm)
                                                .on_press(Callback::new(move |()| {
                                                    open.set(!open.get());
                                                }))
                                                .children(AnyView::new(Text(move || {
                                                    if open.get() {
                                                        "Close Menu"
                                                    } else {
                                                        "Open Menu"
                                                    }
                                                })))
                                                .build(),
                                        ),
                                ))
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
                .build(),
        )
}
