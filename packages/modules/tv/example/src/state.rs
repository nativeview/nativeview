//! Reactive state driving a real `nativeview_tv::SpatialFocusEngine`, overscan metrics,
//! modal focus trap, and TV/Gamepad key normalization.

use std::cell::RefCell;

use nativeview_store::NodeId;
use nativeview_tv::{
    map_web_tv_key, FocusDirection, GamepadFrame, GamepadRepeater, RemoteAction,
    SpatialFocusEngine, SpatialFocusGroupId, SpatialFocusNode, SpatialRect, TvOverscanInsets,
    WebKeyInput, WebTvPlatform,
};

/// Logical shelf group IDs for per-group LRU focus restoration.
pub const GROUP_FEATURED: SpatialFocusGroupId = SpatialFocusGroupId(1);
pub const GROUP_CONTINUE: SpatialFocusGroupId = SpatialFocusGroupId(2);
pub const GROUP_MODAL: SpatialFocusGroupId = SpatialFocusGroupId(9);

/// One selectable 10-foot tile in the TV showcase grid.
#[derive(Debug, Clone, Copy)]
pub struct TvTileSpec {
    pub raw_id: u32,
    pub test_id: &'static str,
    pub title: &'static str,
    pub shelf: &'static str,
    pub group: SpatialFocusGroupId,
    pub rect: SpatialRect,
}

/// 6 tiles across 2 horizontal shelves (`Featured` + `Continue Watching`).
pub const SHELF_TILES: [TvTileSpec; 6] = [
    TvTileSpec { raw_id: 101, test_id: "tile-101", title: "Alpine 4K", shelf: "Featured", group: GROUP_FEATURED, rect: SpatialRect::new(0.0, 0.0, 200.0, 100.0) },
    TvTileSpec { raw_id: 102, test_id: "tile-102", title: "Oceanic HDR", shelf: "Featured", group: GROUP_FEATURED, rect: SpatialRect::new(220.0, 0.0, 200.0, 100.0) },
    TvTileSpec { raw_id: 103, test_id: "tile-103", title: "Orbital Live", shelf: "Featured", group: GROUP_FEATURED, rect: SpatialRect::new(440.0, 0.0, 200.0, 100.0) },
    TvTileSpec { raw_id: 201, test_id: "tile-201", title: "Rust Conf", shelf: "Continue", group: GROUP_CONTINUE, rect: SpatialRect::new(0.0, 130.0, 200.0, 100.0) },
    TvTileSpec { raw_id: 202, test_id: "tile-202", title: "Skia Deep Dive", shelf: "Continue", group: GROUP_CONTINUE, rect: SpatialRect::new(220.0, 130.0, 200.0, 100.0) },
    TvTileSpec { raw_id: 203, test_id: "tile-203", title: "Spatial Audio", shelf: "Continue", group: GROUP_CONTINUE, rect: SpatialRect::new(440.0, 130.0, 200.0, 100.0) },
];

/// Modal trap buttons (registered with `traps_focus = true` while modal is open).
pub const MODAL_TILES: [TvTileSpec; 2] = [
    TvTileSpec { raw_id: 901, test_id: "modal-confirm", title: "Play Now", shelf: "Modal", group: GROUP_MODAL, rect: SpatialRect::new(140.0, 280.0, 160.0, 48.0) },
    TvTileSpec { raw_id: 902, test_id: "modal-dismiss", title: "Close", shelf: "Modal", group: GROUP_MODAL, rect: SpatialRect::new(320.0, 280.0, 160.0, 48.0) },
];

/// Immutable snapshot projected into the reactive `view!` tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvUiSnapshot {
    pub focused_raw_id: u32,
    pub focused_title: &'static str,
    pub focused_shelf: &'static str,
    pub modal_open: bool,
    pub moves_count: u32,
    pub last_event: String,
    pub overscan_summary: String,
    pub key_probe_summary: String,
}

/// Interior-mutable controller owning the live [`SpatialFocusEngine`] and [`GamepadRepeater`].
pub struct TvController {
    engine: RefCell<SpatialFocusEngine>,
    gamepad: RefCell<GamepadRepeater>,
    modal_open: RefCell<bool>,
    moves_count: RefCell<u32>,
    last_event: RefCell<String>,
    key_probe_summary: RefCell<String>,
    gamepad_tick_us: RefCell<u64>,
}

impl Default for TvController {
    fn default() -> Self {
        Self::new()
    }
}

impl TvController {
    /// Builds a live controller with 2 shelves registered and initial focus on tile `101`.
    #[must_use]
    pub fn new() -> Self {
        let controller = Self {
            engine: RefCell::new(SpatialFocusEngine::new()),
            gamepad: RefCell::new(GamepadRepeater::new()),
            modal_open: RefCell::new(false),
            moves_count: RefCell::new(0),
            last_event: RefCell::new("Ready — use D-Pad or TV Remote probes".to_owned()),
            key_probe_summary: RefCell::new("No TV browser / gamepad probe dispatched yet".to_owned()),
            gamepad_tick_us: RefCell::new(100_000),
        };
        controller.sync_nodes(false);
        if let Some(first) = NodeId::from_raw(SHELF_TILES[0].raw_id) {
            let _ = controller.engine.borrow_mut().set_focus(first);
        }
        controller
    }

    fn sync_nodes(&self, modal_open: bool) {
        let mut engine = self.engine.borrow_mut();
        engine.clear();
        let mut nodes: Vec<SpatialFocusNode> = SHELF_TILES
            .iter()
            .filter_map(|t| {
                NodeId::from_raw(t.raw_id)
                    .map(|id| SpatialFocusNode::new(id, t.rect).with_group(t.group))
            })
            .collect();
        if modal_open {
            for t in MODAL_TILES {
                if let Some(id) = NodeId::from_raw(t.raw_id) {
                    nodes.push(
                        SpatialFocusNode::new(id, t.rect)
                            .with_group(t.group)
                            .with_traps_focus(true),
                    );
                }
            }
        }
        engine.register_all(nodes);
    }

    /// Moves focus through [`SpatialFocusEngine::move_focus`].
    pub fn move_direction(&self, dir: FocusDirection, source: &str) -> TvUiSnapshot {
        let moved = self.engine.borrow_mut().move_focus(dir);
        match moved {
            Some(next) => {
                *self.moves_count.borrow_mut() += 1;
                let title = title_of(next.raw());
                *self.last_event.borrow_mut() = format!("{source}: {dir:?} -> {title} (#{})", next.raw());
            }
            None => {
                *self.last_event.borrow_mut() = format!("{source}: {dir:?} clamped at boundary");
            }
        }
        self.snapshot()
    }

    /// Toggles the modal focus trap on/off, confining or restoring spatial navigation.
    pub fn toggle_modal(&self) -> TvUiSnapshot {
        let next_open = !*self.modal_open.borrow();
        *self.modal_open.borrow_mut() = next_open;
        self.sync_nodes(next_open);
        if next_open {
            if let Some(confirm) = NodeId::from_raw(MODAL_TILES[0].raw_id) {
                let _ = self.engine.borrow_mut().set_focus(confirm);
            }
            *self.last_event.borrow_mut() =
                "Modal trap OPEN — D-Pad confined to Play Now / Close".to_owned();
        } else {
            if let Some(first) = NodeId::from_raw(SHELF_TILES[0].raw_id) {
                let _ = self.engine.borrow_mut().set_focus(first);
            }
            *self.last_event.borrow_mut() = "Modal trap CLOSED — shelves unlocked".to_owned();
        }
        self.snapshot()
    }

    /// Syncs controller state when a tile receives direct DOM or pointer focus.
    pub fn focus_tile(&self, raw_id: u32, source: &str) -> TvUiSnapshot {
        let prev = self.engine.borrow().focused().map(NodeId::raw);
        if let Some(id) = NodeId::from_raw(raw_id) {
            let _ = self.engine.borrow_mut().set_focus(id);
        }
        if prev != Some(raw_id) {
            *self.moves_count.borrow_mut() += 1;
        }
        *self.last_event.borrow_mut() = format!("{source}: -> {} (#{raw_id})", title_of(raw_id));
        self.snapshot()
    }

    /// Activates the tile identified by `raw_id` (Select / Enter / Click).
    pub fn activate_tile(&self, raw_id: u32) -> TvUiSnapshot {
        if raw_id == MODAL_TILES[1].raw_id && *self.modal_open.borrow() {
            return self.toggle_modal();
        }
        if let Some(id) = NodeId::from_raw(raw_id) {
            let _ = self.engine.borrow_mut().set_focus(id);
        }
        *self.last_event.borrow_mut() =
            format!("Activated: {} (#{raw_id})", title_of(raw_id));
        self.snapshot()
    }

    /// Routes a live non-directional [`RemoteAction`] delivered by `WebTvController`.
    /// Returns `Some(snapshot)` when the showcase handled and consumed the action.
    pub fn handle_remote_action(
        &self,
        action: RemoteAction,
        platform: WebTvPlatform,
    ) -> Option<TvUiSnapshot> {
        match action {
            RemoteAction::Back => {
                *self.key_probe_summary.borrow_mut() =
                    format!("WebTvController ({platform:?}) -> Some(Back)");
                if *self.modal_open.borrow() {
                    return Some(self.toggle_modal());
                }
                *self.last_event.borrow_mut() =
                    format!("WebTvController ({platform:?}): Back at root");
                Some(self.snapshot())
            }
            RemoteAction::Select => None,
            other => {
                *self.key_probe_summary.borrow_mut() =
                    format!("WebTvController ({platform:?}) -> Some({other:?})");
                *self.last_event.borrow_mut() =
                    format!("WebTvController ({platform:?}): {other:?}");
                Some(self.snapshot())
            }
        }
    }

    /// Exercises `map_web_tv_key` for a Tizen / webOS hardware remote key and routes `Back`.
    pub fn probe_tv_key(&self, platform: WebTvPlatform, key_code: u32) -> TvUiSnapshot {
        let ev = WebKeyInput {
            key: "Unidentified",
            key_code,
            ..WebKeyInput::default()
        };
        let mapped = map_web_tv_key(platform, &ev);
        *self.key_probe_summary.borrow_mut() =
            format!("{platform:?} keyCode={key_code} -> {mapped:?}");
        if mapped == Some(RemoteAction::Back) && *self.modal_open.borrow() {
            return self.toggle_modal();
        }
        *self.last_event.borrow_mut() = format!("Remote probe {platform:?} -> {mapped:?}");
        self.snapshot()
    }

    /// Polls a synthetic W3C standard-gamepad D-Pad Right edge through [`GamepadRepeater`].
    pub fn probe_gamepad_right(&self) -> TvUiSnapshot {
        let mut tick = self.gamepad_tick_us.borrow_mut();
        let t_press = *tick;
        *tick += 500_000;
        let t_release = *tick;
        *tick += 500_000;
        drop(tick);

        let frame = GamepadFrame {
            pressed: 1 << 15, // W3C Standard Gamepad D-Pad Right
            ..GamepadFrame::default()
        };
        let mut emitted = Vec::new();
        self.gamepad
            .borrow_mut()
            .update(frame, t_press, |input| emitted.push(input.action));
        self.gamepad
            .borrow_mut()
            .update(GamepadFrame::default(), t_release, |_| {});
        *self.key_probe_summary.borrow_mut() = format!("Gamepad btn[15] -> {emitted:?}");
        if emitted.contains(&RemoteAction::Move(FocusDirection::Right)) {
            return self.move_direction(FocusDirection::Right, "Gamepad");
        }
        self.snapshot()
    }

    /// Captures the current immutable UI projection.
    #[must_use]
    pub fn snapshot(&self) -> TvUiSnapshot {
        let focused_raw_id = self
            .engine
            .borrow()
            .focused()
            .map_or(SHELF_TILES[0].raw_id, NodeId::raw);
        let safe = TvOverscanInsets::STANDARD_1080P_DP.safe_rect(960.0, 540.0);
        TvUiSnapshot {
            focused_raw_id,
            focused_title: title_of(focused_raw_id),
            focused_shelf: shelf_of(focused_raw_id),
            modal_open: *self.modal_open.borrow(),
            moves_count: *self.moves_count.borrow(),
            last_event: self.last_event.borrow().clone(),
            overscan_summary: format!(
                "1080p dp title-safe: {:.0}x{:.0} @ ({:.0},{:.0})",
                safe.width, safe.height, safe.x, safe.y
            ),
            key_probe_summary: self.key_probe_summary.borrow().clone(),
        }
    }
}

fn title_of(raw_id: u32) -> &'static str {
    SHELF_TILES
        .iter()
        .chain(MODAL_TILES.iter())
        .find(|t| t.raw_id == raw_id)
        .map_or("Unknown", |t| t.title)
}

fn shelf_of(raw_id: u32) -> &'static str {
    SHELF_TILES
        .iter()
        .chain(MODAL_TILES.iter())
        .find(|t| t.raw_id == raw_id)
        .map_or("None", |t| t.shelf)
}
