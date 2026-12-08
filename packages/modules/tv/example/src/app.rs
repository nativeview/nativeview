//! Interactive 10-foot `view!` UI exercising `nativeview-tv` (`SpatialFocusEngine`, group LRU
//! memory, modal focus trap, `TvOverscanInsets`, `map_web_tv_key`, and `GamepadRepeater`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{
    current_scope_id, current_surface_waker, on_cleanup, register_drain_hook, LocalSignal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, Interaction};
use nativeview_tv::{FocusDirection, RemoteAction, WebTvPlatform};
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, table_fn, view, AnyView, AriaProps, View};

use crate::state::{TvController, TvTileSpec, TvUiSnapshot, MODAL_TILES, SHELF_TILES};

type RemoteActionCallback = Box<dyn FnMut(RemoteAction, WebTvPlatform) -> bool>;

/// Shared bridge allowing host controllers (such as `WebTvController` on `wasm32`) to deliver
/// non-directional remote actions directly into the live mounted [`TvShowcaseApp`].
#[derive(Default)]
pub struct TvRemoteBridge {
    handler: RefCell<Option<RemoteActionCallback>>,
    generation: Cell<u64>,
}

impl TvRemoteBridge {
    /// Creates an unbound remote bridge.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Installs the active reactive showcase handler; cleared automatically on unmount.
    pub fn bind(&self, handler: impl FnMut(RemoteAction, WebTvPlatform) -> bool + 'static) {
        self.generation.set(self.generation.get().wrapping_add(1));
        *self.handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Detaches any active handler so dropped surfaces are never invoked.
    pub fn clear(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        let prev = self.handler.borrow_mut().take();
        drop(prev);
    }

    /// Delivers `action` from `platform` to the live showcase; returns `true` if handled.
    pub fn dispatch(&self, action: RemoteAction, platform: WebTvPlatform) -> bool {
        let gen_before = self.generation.get();
        let taken = self.handler.try_borrow_mut().ok().and_then(|mut slot| slot.take());
        let Some(mut handler) = taken else {
            return false;
        };
        let handled = handler(action, platform);
        if self.generation.get() == gen_before
            && let Ok(mut slot) = self.handler.try_borrow_mut()
            && slot.is_none()
        {
            *slot = Some(handler);
        }
        handled
    }
}

fn tile_card_view(
    tile: TvTileSpec,
    controller: Rc<TvController>,
    snap: LocalSignal<TvUiSnapshot>,
) -> AnyView {
    let c_focus = Rc::clone(&controller);
    let c_press = controller;
    AnyView::new(view! {
        Node(
            test_id: tile.test_id,
            aria: AriaProps::new().label(tile.title),
            with: table_fn(|tx, id| {
                tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0));
            }),
            on_focus: move |_| snap.set(c_focus.focus_tile(tile.raw_id, "SpatialNav")),
            on_press: move |_| snap.set(c_press.activate_tile(tile.raw_id)),
            style: move || {
                let t = use_theme();
                let is_focused = snap.get().focused_raw_id == tile.raw_id;
                TypedStyle::col()
                    .padding(12.0)
                    .gap(4.0)
                    .min_width_px(180.0)
                    .radius(8.0)
                    .bg(if is_focused { t.surface.overlay } else { t.surface.raised })
                    .border(
                        if is_focused { 2.0 } else { 1.0 },
                        if is_focused { t.text.link } else { t.border.default },
                    )
            },
        ) {
            Text(
                tile.title,
                style: move || {
                    let t = use_theme();
                    TypedStyle::new().font_size(14.0).color(t.text.primary)
                },
            )
            Text(
                move || {
                    if snap.get().focused_raw_id == tile.raw_id {
                        format!("FOCUSED #{}", tile.raw_id)
                    } else {
                        format!("{} #{}", tile.shelf, tile.raw_id)
                    }
                },
                style: move || {
                    let t = use_theme();
                    let is_focused = snap.get().focused_raw_id == tile.raw_id;
                    TypedStyle::new()
                        .font_size(11.0)
                        .color(if is_focused { t.text.link } else { t.text.tertiary })
                },
            )
        }
    })
}

/// Root `view!` showcase exercising `SpatialFocusEngine`, per-group LRU memory, modal traps,
/// title-safe overscan geometry, TV browser key normalization, and gamepad edge repeat.
#[component]
pub fn TvShowcaseApp(
    #[prop(optional)] remote_bridge: Option<Rc<TvRemoteBridge>>,
) -> impl View {
    let controller = Rc::new(TvController::new());
    let snap = LocalSignal::new(controller.snapshot());

    if let Some(bridge) = remote_bridge {
        let pending_snap: Rc<RefCell<Option<TvUiSnapshot>>> = Rc::new(RefCell::new(None));
        let pending_push = Rc::clone(&pending_snap);
        let pending_drain = Rc::clone(&pending_snap);
        let c_remote = Rc::clone(&controller);
        let waker = current_surface_waker();

        let _ = register_drain_hook(current_scope_id(), move || {
            if let Some(next) = pending_drain.borrow_mut().take() {
                snap.set(next);
            }
        });

        bridge.bind(move |action, platform| {
            if let Some(next) = c_remote.handle_remote_action(action, platform) {
                *pending_push.borrow_mut() = Some(next);
                waker.wake();
                true
            } else {
                false
            }
        });
        let bridge_cleanup = Rc::clone(&bridge);
        on_cleanup(move || bridge_cleanup.clear());
    }

    let featured_nodes: Vec<AnyView> = SHELF_TILES[0..3]
        .iter()
        .map(|&tile| tile_card_view(tile, Rc::clone(&controller), snap))
        .collect();
    let continue_nodes: Vec<AnyView> = SHELF_TILES[3..6]
        .iter()
        .map(|&tile| tile_card_view(tile, Rc::clone(&controller), snap))
        .collect();
    let modal_nodes: Vec<AnyView> = MODAL_TILES
        .iter()
        .map(|&tile| tile_card_view(tile, Rc::clone(&controller), snap))
        .collect();

    let c_up = Rc::clone(&controller);
    let c_down = Rc::clone(&controller);
    let c_left = Rc::clone(&controller);
    let c_right = Rc::clone(&controller);
    let c_modal = Rc::clone(&controller);
    let c_tizen = Rc::clone(&controller);
    let c_webos = Rc::clone(&controller);
    let c_pad = controller;
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "tv-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(760.0)
                        .padding(18.0)
                        .gap(14.0)
                        .bg(t.surface.base)
                        .radius(14.0)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "TV Spatial Focus & Remote Showcase",
                        test_id: "tv-title",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(18.0).color(t.text.primary)
                        },
                    )
                    Badge(
                        label: move || {
                            if snap.get().modal_open { "Trap Active" } else { "10-Foot Ready" }
                        },
                        variant: move || {
                            if snap.get().modal_open {
                                BadgeVariant::Warning
                            } else {
                                BadgeVariant::Success
                            }
                        },
                    )
                }

                Node(
                    test_id: "tv-inspector",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .bg(t.surface.raised)
                            .radius(10.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        move || {
                            let s = snap.get();
                            format!(
                                "Focused: {} (#{}) | Shelf: {} | Moves: {} | Trap: {}",
                                s.focused_title,
                                s.focused_raw_id,
                                s.focused_shelf,
                                s.moves_count,
                                if s.modal_open { "ACTIVE" } else { "OFF" }
                            )
                        },
                        test_id: "tv-focus-summary",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || snap.get().last_event,
                        test_id: "tv-last-event",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || snap.get().overscan_summary,
                        test_id: "tv-overscan",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.tertiary)
                        },
                    )
                    Text(
                        move || snap.get().key_probe_summary,
                        test_id: "tv-key-probe",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.tertiary)
                        },
                    )
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(8.0)
                            .bg(t.surface.raised)
                            .radius(10.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Node(
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "dpad-up",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| snap.set(c_up.move_direction(FocusDirection::Up, "D-Pad")),
                        ) { Text("Up") }
                        Button(
                            test_id: "dpad-down",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| snap.set(c_down.move_direction(FocusDirection::Down, "D-Pad")),
                        ) { Text("Down") }
                        Button(
                            test_id: "dpad-left",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| snap.set(c_left.move_direction(FocusDirection::Left, "D-Pad")),
                        ) { Text("Left") }
                        Button(
                            test_id: "dpad-right",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| snap.set(c_right.move_direction(FocusDirection::Right, "D-Pad")),
                        ) { Text("Right") }
                        Button(
                            test_id: "action-toggle-modal",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| snap.set(c_modal.toggle_modal()),
                        ) {
                            Text(move || if snap.get().modal_open { "Close Modal Trap" } else { "Open Modal Trap" })
                        }
                    }
                    Node(
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "probe-tizen-back",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| snap.set(c_tizen.probe_tv_key(WebTvPlatform::Tizen, 10009)),
                        ) { Text("Tizen Back (10009)") }
                        Button(
                            test_id: "probe-webos-back",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| snap.set(c_webos.probe_tv_key(WebTvPlatform::WebOs, 461)),
                        ) { Text("webOS Back (461)") }
                        Button(
                            test_id: "probe-gamepad-right",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| snap.set(c_pad.probe_gamepad_right()),
                        ) { Text("Gamepad Right") }
                    }
                }

                Node(
                    test_id: "tv-shelves",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(10.0)
                            .bg(t.surface.raised)
                            .radius(10.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        "Shelf 1: Featured (LRU Group 1)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(
                        test_id: "tv-shelf-featured",
                        style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(10.0),
                    ) {
                        {featured_nodes}
                    }
                    Text(
                        "Shelf 2: Continue Watching (LRU Group 2)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(
                        test_id: "tv-shelf-continue",
                        style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(10.0),
                    ) {
                        {continue_nodes}
                    }
                    Text(
                        "Modal Trap Group (Group 9)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(
                        test_id: "tv-modal-group",
                        aria: AriaProps::new()
                            .role(move || snap.get().modal_open.then_some(AriaRole::AlertDialog))
                            .modal(move || snap.get().modal_open)
                            .label("Modal Trap Group"),
                        style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(10.0),
                    ) {
                        {modal_nodes}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reentrant_clear_inside_dispatch_stays_cleared() {
        let bridge = Rc::new(TvRemoteBridge::new());
        let calls = Rc::new(Cell::new(0u32));

        let bridge_in_cb = Rc::clone(&bridge);
        let calls_in_cb = Rc::clone(&calls);
        bridge.bind(move |_action, _platform| {
            calls_in_cb.set(calls_in_cb.get() + 1);
            bridge_in_cb.clear();
            true
        });

        assert!(bridge.dispatch(RemoteAction::Back, WebTvPlatform::WebOs));
        assert_eq!(calls.get(), 1);
        assert!(
            !bridge.dispatch(RemoteAction::Back, WebTvPlatform::WebOs),
            "re-entrant clear() must prevent dispatch() from resurrecting the cleared handler"
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn reentrant_rebind_inside_dispatch_keeps_new_handler() {
        let bridge = Rc::new(TvRemoteBridge::new());
        let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));

        let bridge_in_cb = Rc::clone(&bridge);
        let log_first = Rc::clone(&log);
        let log_second = Rc::clone(&log);
        bridge.bind(move |_action, _platform| {
            log_first.borrow_mut().push("first");
            let log_inner = Rc::clone(&log_second);
            bridge_in_cb.bind(move |_action, _platform| {
                log_inner.borrow_mut().push("second");
                true
            });
            true
        });

        assert!(bridge.dispatch(RemoteAction::Back, WebTvPlatform::Tizen));
        assert!(bridge.dispatch(RemoteAction::Back, WebTvPlatform::Tizen));
        assert_eq!(&*log.borrow(), &["first", "second"]);
    }
}
