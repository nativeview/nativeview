//! `module-desktop-menu`: build and patch a validated `MenuTree`, format `Accelerator` hints for
//! macOS vs Windows/Linux, and update live item enabled state via `MemoryDesktopMenu`.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_desktop_menu::{
    Accelerator, AcceleratorPlatform, DesktopMenuBackend, MemoryDesktopMenu, MenuBuilder,
    MenuItemPatch, PredefinedMenuRole,
};
use nativeview_reactive::{LocalSignal, create_effect};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AnyView, AriaProps, View, component, view};

const COMMANDS: [(u32, &str, &str); 3] = [
    (10, "Save", "CmdOrCtrl+S"),
    (11, "Export PDF", "CmdOrCtrl+Shift+E"),
    (12, "Find in Notes", "CmdOrCtrl+F"),
];

fn format_accel(spec: &str, platform: AcceleratorPlatform) -> String {
    Accelerator::parse(spec)
        .map_or_else(|| spec.to_owned(), |acc| acc.format_for_platform(platform))
}

#[component]
pub fn CommandMenuPreview(platform: LocalSignal<AcceleratorPlatform>) -> impl View {
    let backend = Arc::new({
        let b = MemoryDesktopMenu::new();
        if let Ok(tree) = MenuBuilder::new()
            .submenu(1, "File", |m| {
                m.action(10, "Save Changes", "CmdOrCtrl+S")
                    .action(11, "Export PDF", "CmdOrCtrl+Shift+E")
                    .action(12, "Find in Notes", "CmdOrCtrl+F")
                    .separator(13)
                    .predefined(14, PredefinedMenuRole::Quit)
            })
            .build()
        {
            let _ = b.set_app_menu(tree.into_items());
        }
        b
    });
    let dirty = LocalSignal::new(true);
    let revision = LocalSignal::new(0_u32);
    let last_action = LocalSignal::new("Click a menu item or toggle Save state.".to_owned());

    let backend_sync = Arc::clone(&backend);
    create_effect(move || {
        let is_dirty = dirty.get();
        let _ = backend_sync.update_item(MenuItemPatch {
            item_id: 10,
            label: Some(if is_dirty { "Save Changes".to_owned() } else { "Saved".to_owned() }),
            enabled: Some(is_dirty),
            checked: None,
        });
        revision.set(revision.peek().wrapping_add(1));
    });

    let rows: Vec<AnyView> = COMMANDS
        .iter()
        .map(|&(id, fallback, spec)| {
            let b_label = Arc::clone(&backend);
            let b_disabled = Arc::clone(&backend);
            let b_press = Arc::clone(&backend);
            AnyView::new(view! {
                Node(
                    style: TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0)
                        .padding_xy(6.0, 4.0),
                ) {
                    Button(
                        label: move || {
                            let _ = revision.get();
                            b_label
                                .app_menu()
                                .into_iter()
                                .find(|i| i.id == id)
                                .map_or_else(|| fallback.to_owned(), |i| i.label)
                        },
                        test_id: format!("menu-cmd-{id}"),
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Ghost,
                        disabled: move || {
                            let _ = revision.get();
                            !b_disabled
                                .app_menu()
                                .into_iter()
                                .find(|i| i.id == id)
                                .is_none_or(|i| i.enabled)
                        },
                        on_press: move |()| {
                            let action_label = b_press
                                .app_menu()
                                .into_iter()
                                .find(|i| i.id == id)
                                .map_or_else(|| fallback.to_owned(), |i| i.label);
                            if id == 10 {
                                dirty.set(false);
                            }
                            let shortcut = format_accel(spec, platform.peek());
                            last_action.set(format!("Invoked \"{action_label}\" ({shortcut})"));
                        },
                    )
                    Text(
                        move || format_accel(spec, platform.get()),
                        test_id: format!("menu-accel-{id}"),
                        style: move || {
                            let t = use_theme();
                            let dimmed = id == 10 && !dirty.get();
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(12.0)
                                .tabular_nums()
                                .color(if dimmed { t.text.tertiary } else { t.text.secondary })
                        },
                    )
                }
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "menu-list",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .gap(4.0)
                        .padding(8.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                {rows}
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: move || if dirty.get() { "Mark saved" } else { "Mark dirty" },
                    test_id: "menu-toggle-dirty",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| {
                        let next_dirty = !dirty.peek();
                        dirty.set(next_dirty);
                        last_action.set(if next_dirty {
                            "Marked document dirty — Save Changes enabled.".to_owned()
                        } else {
                            "Marked document saved — Save item disabled.".to_owned()
                        });
                    },
                )
            }
            Text(
                move || last_action.get(),
                test_id: "menu-status",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const PLATFORMS: [(AcceleratorPlatform, &str, &str); 2] = [
    (AcceleratorPlatform::MacOs, "macos", "macOS"),
    (AcceleratorPlatform::Linux, "desktop", "Windows / Linux"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("desktop_menu.rs"), "demo")
}

#[component]
pub fn ModuleDesktopMenuDemo() -> impl View {
    let platform = LocalSignal::new(AcceleratorPlatform::MacOs);
    DemoPanel::new("pg-mod-desktop-menu-root")
        .control(demo_choice(
            "pg-mod-desktop-menu-platform",
            "Shortcuts",
            &PLATFORMS,
            move || platform.get(),
            move |p| platform.set(p),
        ))
        .demo(CommandMenuPreview::new(platform))
        .build()
}
