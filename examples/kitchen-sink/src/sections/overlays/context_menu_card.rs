//! Interactive `nv.context_menu` showcase (`nativeview_ui::primitives::context_menu`) for Kitchen
//! Sink (`OverlaysSection`): exercises submenus, `CheckboxItem`, `MenuActionAttributes::DESTRUCTIVE`,
//! `Deferred` async items, `Preview` + interactive `Accessory` (with `use_context_menu_dismiss()`),
//! and live `PresentationPolicy` switching (`Adaptive` / `Native` / `Custom`).

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_ui::primitives::context_menu::{
    self, AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    ContextMenuDeferred, ContextMenuItem, ContextMenuSpec, DeferredResolution, DeferredState,
    MenuAction, MenuActionAttributes, MenuElementSize, MenuIconRenderingMode, MenuItemState,
    MenuSubmenu, PreviewCommitStyle, PreviewConfig, PreviewSize,
};
use nativeview_ui::{
    use_toast, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, PresentationMode,
    PresentationPolicy, ScaledRow, ToastOptions, ToastVariant,
};
use nativeview_view::{component, view, AnyView, ChildrenFn, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextPolicyChoice {
    Adaptive,
    Native,
    Custom,
}

impl ContextPolicyChoice {
    const ALL: [Self; 3] = [Self::Adaptive, Self::Native, Self::Custom];

    const fn id(self) -> &'static str {
        match self {
            Self::Adaptive => "adaptive",
            Self::Native => "native",
            Self::Custom => "custom",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Adaptive => "Adaptive",
            Self::Native => "Native",
            Self::Custom => "Custom",
        }
    }

    const fn policy(self) -> PresentationPolicy {
        match self {
            Self::Adaptive => PresentationPolicy::ADAPTIVE,
            Self::Native => PresentationPolicy::NATIVE,
            Self::Custom => PresentationPolicy::CUSTOM,
        }
    }
}

/// Packed engine `Rgba` word (`r | g << 8 | b << 16 | a << 24`) for SF Symbol tinting.
const fn pack_rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}

fn build_context_menu_spec(pinned: bool, compact: MenuItemState) -> ContextMenuSpec {
    let pin_state = if pinned { MenuItemState::On } else { MenuItemState::Off };
    let accent_blue = pack_rgba(0x25, 0x63, 0xEB, 0xFF);
    let accent_indigo = pack_rgba(0x63, 0x66, 0xF1, 0xFF);
    let accent_teal = pack_rgba(0x0D, 0x94, 0x88, 0xFF);

    ContextMenuSpec::new(vec![
        MenuSubmenu::new(
            100,
            "Quick Actions",
            vec![
                MenuAction::new(1, "Pin")
                    .icon("pin.fill")
                    .icon_color(accent_blue)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical)
                    .state(pin_state)
                    .attributes(MenuActionAttributes::KEEPS_MENU_PRESENTED)
                    .into(),
                MenuAction::new(11, "Copy")
                    .icon("doc.on.doc")
                    .icon_color(accent_indigo)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical)
                    .into(),
                MenuAction::new(13, "Share")
                    .icon("square.and.arrow.up")
                    .icon_color(accent_teal)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical)
                    .into(),
            ],
        )
        .display_inline()
        .preferred_element_size(MenuElementSize::Small)
        .into(),
        MenuAction::new(2, "Compact Rows")
            .icon("list.bullet")
            .icon_color(accent_blue)
            .icon_rendering(MenuIconRenderingMode::Hierarchical)
            .state(compact)
            .attributes(MenuActionAttributes::KEEPS_MENU_PRESENTED)
            .into(),
        MenuSubmenu::new(
            10,
            "Share & Export",
            vec![
                MenuAction::new(11, "Copy Link")
                    .icon("link")
                    .icon_color(accent_indigo)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical)
                    .into(),
                MenuAction::new(12, "Export JSON")
                    .icon("doc.text")
                    .icon_color(accent_teal)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical)
                    .into(),
            ],
        )
        .icon("square.and.arrow.up")
        .icon_color(accent_blue)
        .icon_rendering(MenuIconRenderingMode::Hierarchical)
        .into(),
        ContextMenuItem::Deferred { deferred_id: 1 },
        ContextMenuItem::Separator,
        MenuAction::new(99, "Delete Item")
            .icon("trash")
            .destructive()
            .into(),
    ])
    .title("Design Asset Actions")
}

fn sample_deferred_items() -> Vec<ContextMenuItem> {
    vec![
        MenuAction::new(21, "Recent: Design Tokens").icon("clock").into(),
        MenuAction::new(22, "Recent: Release Notes").icon("clock").into(),
    ]
}

const fn next_tri_state(cur: MenuItemState) -> MenuItemState {
    match cur {
        MenuItemState::Off => MenuItemState::Mixed,
        MenuItemState::Mixed => MenuItemState::On,
        MenuItemState::On => MenuItemState::Off,
    }
}

const fn tri_state_glyph(state: MenuItemState) -> &'static str {
    match state {
        MenuItemState::Off => "○",
        MenuItemState::Mixed => "◐",
        MenuItemState::On => "✓",
    }
}

/// Interactive `nv.context_menu` showcase exercising submenus, `CheckboxItem`,
/// `MenuActionAttributes::DESTRUCTIVE`, `Deferred` async items, `Preview` + `Accessory`,
/// and live `PresentationPolicy` switching (`Adaptive` / `Native` / `Custom`).
#[component]
pub(super) fn ContextMenuShowcaseStage(handle: AppHandle) -> impl View {
    let toast = use_toast();
    let pseudo = move || handle.read_state().pseudo_locale;

    let policy_choice = LocalSignal::new(ContextPolicyChoice::Adaptive);
    let cm_open = LocalSignal::new(false);
    let pinned = LocalSignal::new(true);
    let compact_state = LocalSignal::new(MenuItemState::Mixed);
    let deferred_state = LocalSignal::new(DeferredState::Idle);
    let deferred_items = LocalSignal::new(Option::<Vec<ContextMenuItem>>::None);
    let deferred_rev = LocalSignal::new(0u32);
    let last_event = LocalSignal::new(
        "Right-click the card (or open Custom menu) to test nv.context_menu.".to_owned(),
    );
    let reaction_count = LocalSignal::new(0u32);

    let trigger_action = move |action_id: u32, label: &str| match action_id {
        1 => {
            let next = !pinned.peek();
            pinned.set(next);
            last_event.set(format!(
                "Pin to Top -> {}",
                if next { "On" } else { "Off" }
            ));
        }
        2 => {
            let next = next_tri_state(compact_state.peek());
            compact_state.set(next);
            last_event.set(format!("Compact Rows -> {next:?}"));
        }
        99 => {
            last_event.set("Destructive action invoked: Delete Item".to_owned());
            toast.push(
                ToastOptions::new("Destructive Action")
                    .with_description("Delete Item fired via MenuActionAttributes::DESTRUCTIVE.")
                    .with_variant(ToastVariant::Danger),
            );
        }
        _ => {
            last_event.set(format!("Action #{action_id}: {label}"));
            toast.push(
                ToastOptions::new(label)
                    .with_description(format!("ContextMenu action #{action_id}"))
                    .with_variant(ToastVariant::Info),
            );
        }
    };

    view! {
        DemoStage(
            test_id: "ks-context-menu-card",
            title: move || Some(copy("Context Menu (nv.context_menu)", pseudo())),
            description: move || Some(copy(
                "Adaptive native/custom ContextMenu with submenus, CheckboxItem, MenuActionAttributes::DESTRUCTIVE, Deferred async items, Preview + interactive Accessory, and PresentationPolicy switcher.",
                pseudo(),
            )),
        ) {
            ScaledRow(justify: "space-between", align: "center") {
                Node(class: "flex-row flex-wrap items-center gap-1.5") {
                    for choice in ContextPolicyChoice::ALL {
                        Button(
                            test_id: format!("ks-cm-policy-{}", choice.id()),
                            variant: move || {
                                if policy_choice.get() == choice {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                cm_open.set(false);
                                policy_choice.set(choice);
                            },
                        ) {
                            Text(choice.label())
                        }
                    }
                }
                Node(class: "flex-row flex-wrap items-center gap-1.5") {
                    Button(
                        test_id: "ks-cm-open-custom",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            policy_choice.set(ContextPolicyChoice::Custom);
                            cm_open.set(!cm_open.peek());
                        },
                    ) {
                        Text(move || if cm_open.get() { "Close Menu" } else { "Open Custom Menu" })
                    }
                    Button(
                        test_id: "ks-cm-reset-deferred",
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            deferred_state.set(DeferredState::Idle);
                            deferred_items.set(None);
                            deferred_rev.set(deferred_rev.peek().wrapping_add(1).max(1));
                            last_event.set("Deferred items reset to Idle.".to_owned());
                        },
                    ) {
                        Text("Reset Deferred")
                    }
                }
            }

            context_menu::Root(
                id: "ks-context-menu",
                open: cm_open,
                presentation: move || Some(policy_choice.get().policy()),
                spec: move || Some(build_context_menu_spec(pinned.get(), compact_state.get())),
                deferred: move || {
                    let rev = deferred_rev.get();
                    deferred_items.get().map(|items| {
                        ContextMenuDeferred::new(rev.max(1), vec![DeferredResolution::new(1, items)])
                    })
                },
                preview: Some(
                    PreviewConfig::default()
                        .size(280.0, 116.0)
                        .border_radius(12.0)
                        .commit_style(PreviewCommitStyle::Pop)
                        .size_mode(PreviewSize::Inherit),
                ),
                accessibility_label: "Design asset context menu",
                on_open_change: Callback::new(move |next: bool| cm_open.set(next)),
                on_action: Callback::new(move |id: u32| {
                    let lbl = match id {
                        1 => "Pin to Top",
                        2 => "Compact Rows",
                        11 => "Copy Link",
                        12 => "Export JSON",
                        13 => "Share Asset",
                        21 => "Recent: Design Tokens",
                        22 => "Recent: Release Notes",
                        99 => "Delete Item",
                        _ => "Custom Action",
                    };
                    trigger_action(id, lbl);
                }),
                on_deferred_request: Callback::new(move |_deferred_id: u32| {
                    deferred_state.set(DeferredState::Ready);
                    deferred_items.set(Some(sample_deferred_items()));
                    deferred_rev.set(deferred_rev.peek().wrapping_add(1).max(1));
                    last_event.set("Resolved Deferred async menu items.".to_owned());
                }),
                on_preview_press: Callback::new(move |()| {
                    last_event.set("Committed lifted Preview (PreviewCommitStyle::Pop).".to_owned());
                }),
            ) {
                ContextMenuResolvedRow(
                    pinned: pinned,
                    compact_state: compact_state,
                    deferred_state: deferred_state,
                    reaction_count: reaction_count,
                )

                context_menu::Trigger(
                    test_id: "ks-cm-trigger",
                    class: "w-full p-4 rounded-lg bg-surface border border-border flex-col gap-1.5 cursor-pointer",
                ) {
                    Text(
                        "Right-click / Long-press this Asset Card",
                        class: "text-sm font-semibold text-foreground",
                    )
                    Text(
                        "In Native/Adaptive mode binds nv.context_menu + PreviewConfig + Deferred resolution; in Custom mode mounts OverlayLayer::Menu with roving focus.",
                        class: "text-xs text-muted-foreground",
                    )
                }

                context_menu::Preview(
                    class: "p-3 rounded-lg bg-background border border-border shadow-md flex-col gap-1",
                    children: ChildrenFn::new(move || {
                        AnyView::new(view! {
                            Node(test_id: "ks-cm-preview", class: "flex-col gap-1") {
                                Text("Lifted Asset Preview", class: "text-xs font-bold text-foreground")
                                Text(
                                    move || {
                                        format!(
                                            "Pinned: {} · Reactions: {}",
                                            pinned.get(),
                                            reaction_count.get()
                                        )
                                    },
                                    class: "text-xs text-muted-foreground",
                                )
                            }
                        })
                    }),
                )

                context_menu::Accessory(
                    location: AccessoryLocation::Preview,
                    edge: AccessoryEdge::Top,
                    alignment: AccessoryAlignment::Center,
                    offset_x: 0.0,
                    offset_y: -12.0,
                    interactive: true,
                    transition: AccessoryTransition::Slide,
                    transition_delay_ms: 40,
                    class: "px-2 py-1 rounded-full bg-background border border-border shadow-md flex-row items-center gap-1.5",
                    children: ChildrenFn::new(move || {
                        let dismiss = context_menu::use_context_menu_dismiss();
                        AnyView::new(view! {
                            Node(test_id: "ks-cm-accessory", class: "flex-row items-center gap-1.5") {
                                Button(
                                    test_id: "ks-cm-react-like",
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        reaction_count.set(reaction_count.peek() + 1);
                                        last_event.set("Reaction added via Accessory.".to_owned());
                                    },
                                ) {
                                    Text("👍")
                                }
                                Button(
                                    test_id: "ks-cm-react-heart",
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        reaction_count.set(reaction_count.peek() + 1);
                                        last_event.set("Heart reaction added & menu dismissed via Accessory.".to_owned());
                                        dismiss.call(());
                                    },
                                ) {
                                    Text("❤️")
                                }
                            }
                        })
                    }),
                )

                context_menu::Content(
                    test_id: "ks-cm-content",
                    class: "min-w-[220px] flex-col gap-0.5 p-1.5 rounded-lg bg-background border border-border shadow-lg",
                    children: ChildrenFn::new(move || {
                        AnyView::new(view! {
                            context_menu::Group(class: "flex-col gap-0.5") {
                                context_menu::Label(class: "px-2 py-1 text-xs font-semibold text-muted-foreground") {
                                    Text("View Options")
                                }
                                context_menu::CheckboxItem(
                                    test_id: "ks-cm-item-pin",
                                    state: move || {
                                        if pinned.get() {
                                            MenuItemState::On
                                        } else {
                                            MenuItemState::Off
                                        }
                                    },
                                    attributes: MenuActionAttributes::KEEPS_MENU_PRESENTED,
                                    class: "flex-row items-center justify-between px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                    on_select: Callback::new(move |()| trigger_action(1, "Pin to Top")),
                                ) {
                                    Text("Pin to Top", class: "text-xs text-foreground")
                                    Text(
                                        move || if pinned.get() { "✓" } else { "○" },
                                        class: "text-xs font-mono text-muted-foreground",
                                    )
                                }
                                context_menu::CheckboxItem(
                                    test_id: "ks-cm-item-compact",
                                    state: compact_state,
                                    attributes: MenuActionAttributes::KEEPS_MENU_PRESENTED,
                                    class: "flex-row items-center justify-between px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                    on_select: Callback::new(move |()| trigger_action(2, "Compact Rows")),
                                ) {
                                    Text("Compact Rows (Tri-State)", class: "text-xs text-foreground")
                                    Text(
                                        move || tri_state_glyph(compact_state.get()),
                                        class: "text-xs font-mono text-muted-foreground",
                                    )
                                }
                            }

                            context_menu::Separator(class: "h-px my-1 bg-border")

                            context_menu::Sub(id: "ks-cm-sub-share") {
                                context_menu::SubTrigger(
                                    test_id: "ks-cm-sub-trigger",
                                    class: "flex-row items-center justify-between px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                ) {
                                    Text("Share & Export", class: "text-xs text-foreground")
                                    Text("▸", class: "text-xs text-muted-foreground")
                                }
                                context_menu::SubContent(
                                    test_id: "ks-cm-sub-content",
                                    class: "min-w-[160px] flex-col gap-0.5 p-1.5 rounded-lg bg-background border border-border shadow-lg",
                                    children: ChildrenFn::new(move || {
                                        AnyView::new(view! {
                                            context_menu::Item(
                                                test_id: "ks-cm-item-copy-link",
                                                class: "px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                                on_select: Callback::new(move |()| trigger_action(11, "Copy Link")),
                                            ) {
                                                Text("Copy Link", class: "text-xs text-foreground")
                                            }
                                            context_menu::Item(
                                                test_id: "ks-cm-item-export-json",
                                                class: "px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                                on_select: Callback::new(move |()| trigger_action(12, "Export JSON")),
                                            ) {
                                                Text("Export JSON", class: "text-xs text-foreground")
                                            }
                                        })
                                    }),
                                )
                            }

                            context_menu::Separator(class: "h-px my-1 bg-border")

                            context_menu::Deferred(
                                deferred_id: 1u32,
                                state: deferred_state,
                                resolved_items: deferred_items,
                                on_request: Callback::new(move |()| {
                                    deferred_state.set(DeferredState::Ready);
                                    deferred_items.set(Some(sample_deferred_items()));
                                }),
                                loading: ChildrenFn::new(|| {
                                    AnyView::new(view! {
                                        Text(
                                            "Loading recent items...",
                                            test_id: "ks-cm-deferred-loading",
                                            class: "px-2.5 py-1.5 text-xs text-muted-foreground",
                                        )
                                    })
                                }),
                                children: ChildrenFn::new(move || {
                                    AnyView::new(view! {
                                        context_menu::Item(
                                            test_id: "ks-cm-deferred-tokens",
                                            class: "px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                            on_select: Callback::new(move |()| {
                                                trigger_action(21, "Recent: Design Tokens");
                                            }),
                                        ) {
                                            Text("Recent: Design Tokens", class: "text-xs text-foreground")
                                        }
                                        context_menu::Item(
                                            test_id: "ks-cm-deferred-notes",
                                            class: "px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                            on_select: Callback::new(move |()| {
                                                trigger_action(22, "Recent: Release Notes");
                                            }),
                                        ) {
                                            Text("Recent: Release Notes", class: "text-xs text-foreground")
                                        }
                                    })
                                }),
                            )

                            context_menu::Separator(class: "h-px my-1 bg-border")

                            context_menu::Item(
                                test_id: "ks-cm-item-delete",
                                attributes: MenuActionAttributes::DESTRUCTIVE,
                                class: "px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                on_select: Callback::new(move |()| trigger_action(99, "Delete Item")),
                            ) {
                                Text("Delete Item", class: "text-xs font-semibold text-destructive")
                            }
                        })
                    }),
                )
            }

            Text(
                move || last_event.get(),
                test_id: "ks-cm-feedback",
                class: "text-xs text-muted-foreground",
            )
        }
    }
}

#[component]
fn ContextMenuResolvedRow(
    pinned: LocalSignal<bool>,
    compact_state: LocalSignal<MenuItemState>,
    deferred_state: LocalSignal<DeferredState>,
    reaction_count: LocalSignal<u32>,
) -> impl View {
    view! {
        Node(class: "flex-row flex-wrap items-center gap-2") {
            Badge(
                test_id: "ks-cm-resolved-mode",
                label: move || {
                    let mode = match context_menu::use_context_menu_presentation() {
                        PresentationMode::Custom => "Custom",
                        PresentationMode::NativePopup => "NativePopup",
                        PresentationMode::Native => "Native",
                    };
                    format!("Resolved: {mode}")
                },
                variant: BadgeVariant::Accent,
            )
            Badge(
                test_id: "ks-cm-pin-badge",
                label: move || format!("Pinned: {}", if pinned.get() { "On" } else { "Off" }),
                variant: BadgeVariant::Neutral,
            )
            Badge(
                test_id: "ks-cm-compact-badge",
                label: move || format!("Compact: {:?}", compact_state.get()),
                variant: BadgeVariant::Neutral,
            )
            Badge(
                test_id: "ks-cm-deferred-badge",
                label: move || format!("Deferred: {:?}", deferred_state.get()),
                variant: BadgeVariant::Neutral,
            )
            Badge(
                test_id: "ks-cm-reactions-badge",
                label: move || format!("Reactions: {}", reaction_count.get()),
                variant: BadgeVariant::Neutral,
            )
        }
    }
}
