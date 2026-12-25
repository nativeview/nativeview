//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-lottie` (`nv.lottie`).
//!
//! Evaluates each frame with zero steady-state heap allocations, rasterizes vector vertices onto
//! terminal cells with color fidelity (supporting slots, inherited text color, RTL mirroring,
//! gradients, and mattes), and idles at 0 Hz when paused, scrubbed, finished, or under reduced
//! motion.

#![warn(missing_docs)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{CellAttrs, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::StoreLayoutEngine;
use nativeview_lottie::{
    compute_fit_transform, read_lottie_node, read_lottie_node_with_slots, DrawPaint, Lottie,
    LottieEvalOptions, LottieEvalScratch, LottiePlaybackState, PathCmd, TickDemand,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{is_node_rtl, Layout, Typography};

struct TuiNodeLottie {
    playback: LottiePlaybackState,
    scratch: LottieEvalScratch,
    last_tick: Option<Instant>,
}

impl Default for TuiNodeLottie {
    fn default() -> Self {
        Self {
            playback: LottiePlaybackState::new(),
            scratch: LottieEvalScratch::with_capacity(32, 256),
            last_tick: None,
        }
    }
}

#[inline]
fn resolve_inherited_text_color(store: &NodeStore, node: NodeId) -> ColorRgba {
    let mut cur = Some(node);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else {
            break;
        };
        if let Some(row) = store.try_row::<Typography>(n)
            && row.is_color_explicit()
        {
            return ColorRgba::from(row.color());
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    ColorRgba::from(Rgba::BLACK)
}

/// [`TuiTableSystem`] rendering [`Lottie`] (`nv.lottie`) onto terminal cell grids.
#[derive(Clone, Default)]
pub struct LottieTuiSystem {
    nodes: Arc<Mutex<HashMap<NodeId, TuiNodeLottie>>>,
    fixed_dt_s: Option<f32>,
}

impl LottieTuiSystem {
    /// Creates a live [`LottieTuiSystem`] driven by wall-clock deltas.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a deterministic [`LottieTuiSystem`] stepping by `fixed_dt_s` per paint.
    #[must_use]
    pub fn with_fixed_dt(dt_s: f32) -> Self {
        Self {
            nodes: Arc::new(Mutex::new(HashMap::new())),
            fixed_dt_s: Some(dt_s.clamp(0.001, 0.1)),
        }
    }
}

/// Registers [`LottieTuiSystem`] on a [`TuiBackend`].
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(LottieTuiSystem::new());
}

/// Registers [`LottieTuiSystem`] on a [`TuiTableRegistry`].
pub fn register_on_registry(registry: &mut TuiTableRegistry) {
    registry.register(LottieTuiSystem::new());
}

impl CompositorTableSystem for LottieTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Lottie::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::Foreground
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Typography::slot().bit())
    }
}

impl TuiTableSystem for LottieTuiSystem {
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        true
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        let Some((cfg, asset)) = read_lottie_node(store, node) else {
            return false;
        };
        let h = asset.header();
        let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        match guard.get(&node) {
            Some(st) => st
                .playback
                .wants_tick(&cfg, h.in_frame, h.out_frame, h.content_hash),
            None => LottiePlaybackState::new().wants_tick(
                &cfg,
                h.in_frame,
                h.out_frame,
                h.content_hash,
            ),
        }
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some((cfg, asset, slots)) = read_lottie_node_with_slots(store, node) else {
            return false;
        };
        let (cols, rows) = (painter.width(), painter.height());
        if cols == 0 || rows == 0 {
            return false;
        }
        let h = asset.header();
        let now = Instant::now();
        let primary_color = cfg.tint_color().or_else(|| {
            if cfg.inherit_text_color() {
                Some(resolve_inherited_text_color(store, node))
            } else {
                None
            }
        });
        let mirror_x = cfg.mirror_directional() && is_node_rtl(store, node);
        let opts = LottieEvalOptions {
            slots,
            primary_color,
            mirror_x,
        };

        let mut guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry(node).or_default();
        let dt_s = if let Some(fixed) = self.fixed_dt_s {
            fixed
        } else if let Some(prev) = entry.last_tick {
            now.saturating_duration_since(prev).as_secs_f32()
        } else {
            0.0
        };
        let step = entry
            .playback
            .step(&cfg, h.fps, h.in_frame, h.out_frame, h.content_hash, dt_s);
        let active = matches!(step.demand, TickDemand::NextFrame);
        entry.last_tick = if active { Some(now) } else { None };
        entry
            .scratch
            .evaluate_frame_with_options(asset, step.frame, opts);

        let xf = compute_fit_transform(
            h.width,
            h.height,
            f32::from(cols),
            f32::from(rows),
            cfg.fit,
        );
        let mut drew = false;
        let plot = |painter: &mut TuiPainter<'_>,
                    x: f32,
                    y: f32,
                    glyph: char,
                    color: ColorRgba,
                    drew: &mut bool| {
            let p = xf.transform_point(x, y);
            let cx = p[0].floor() as i32;
            let cy = p[1].floor() as i32;
            if cx >= 0 && cy >= 0 && cx < i32::from(cols) && cy < i32::from(rows) {
                painter.put_char(cx as u16, cy as u16, glyph, color, None, CellAttrs::default());
                *drew = true;
            }
        };

        let mut in_matte_mask: usize = 0;
        for cmd in entry.scratch.commands() {
            let (color, glyph) = match cmd.paint {
                DrawPaint::BeginMatteLayer => continue,
                DrawPaint::BeginMatteMask { .. } => {
                    in_matte_mask += 1;
                    continue;
                }
                DrawPaint::EndMatteLayer => {
                    in_matte_mask = in_matte_mask.saturating_sub(1);
                    continue;
                }
                DrawPaint::Fill { color, .. } => (color, '●'),
                DrawPaint::Stroke { color, .. } => (color, '•'),
                DrawPaint::GradientFill {
                    stop_start,
                    stop_end,
                    ..
                } => {
                    let c = entry
                        .scratch
                        .gradient_stops_for(stop_start, stop_end)
                        .first()
                        .map_or(ColorRgba::WHITE, |s| s.color);
                    (c, '●')
                }
                DrawPaint::GradientStroke {
                    stop_start,
                    stop_end,
                    ..
                } => {
                    let c = entry
                        .scratch
                        .gradient_stops_for(stop_start, stop_end)
                        .first()
                        .map_or(ColorRgba::WHITE, |s| s.color);
                    (c, '•')
                }
            };
            if in_matte_mask > 0 || color.a < 16 {
                continue;
            }
            let mut cur = [0.0f32; 2];
            for &pc in entry.scratch.path_cmds_for(cmd) {
                match pc {
                    PathCmd::MoveTo(x, y) => {
                        cur = [x, y];
                        plot(painter, x, y, glyph, color, &mut drew);
                    }
                    PathCmd::LineTo(x, y) => {
                        for s in 1..=4 {
                            let t = (s as f32) * 0.25;
                            plot(
                                painter,
                                cur[0] + (x - cur[0]) * t,
                                cur[1] + (y - cur[1]) * t,
                                glyph,
                                color,
                                &mut drew,
                            );
                        }
                        cur = [x, y];
                    }
                    PathCmd::CubicTo(x1, y1, x2, y2, x3, y3) => {
                        for s in 1..=6 {
                            let t = (s as f32) / 6.0;
                            let mt = 1.0 - t;
                            let px = mt * mt * mt * cur[0]
                                + 3.0 * mt * mt * t * x1
                                + 3.0 * mt * t * t * x2
                                + t * t * t * x3;
                            let py = mt * mt * mt * cur[1]
                                + 3.0 * mt * mt * t * y1
                                + 3.0 * mt * t * t * y2
                                + t * t * t * y3;
                            plot(painter, px, py, glyph, color, &mut drew);
                        }
                        cur = [x3, y3];
                    }
                    PathCmd::Close => {}
                }
            }
        }
        drew
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::StoreBackend;
    use nativeview_lottie::{LottieAsset, LottieLoopMode, LottieSpec};
    use nativeview_store::{ChangeSet, Length};
    use nativeview_tables::tables::{register_core_tables, Layout};

    #[test]
    fn tui_paints_lottie_and_returns_idle_on_once() {
        register_core_tables();
        let json = r#"{"v":"5.9","fr":60,"ip":0,"op":10,"w":40,"h":20,"layers":[{"ty":4,"ind":1,"ip":0,"op":10,"st":0,"ks":{"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[20,10]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},"shapes":[{"ty":"gr","it":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[24,14]}},{"ty":"fl","c":{"a":0,"k":[0.2,0.8,0.4,1]},"o":{"a":0,"k":100},"r":1},{"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}]}]}]}"#;
        let asset = LottieAsset::from_json(json).expect("parse");
        let sys = LottieTuiSystem::with_fixed_dt(0.05);
        let mut backend = TuiBackend::new(40, 12);
        backend.register_table_system(sys.clone());

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(192.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(320.0))
            .height(Length::points(192.0));
        LottieSpec::new(asset)
            .loop_mode(LottieLoopMode::Once)
            .apply_to(&mut tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit");

        for _ in 0..8 {
            backend.paint_with_store(&store);
        }
        let text = backend.snapshot_text();
        assert!(
            text.contains('●') || text.contains('•'),
            "expected vector glyphs:\n{text}"
        );
        assert!(!sys.is_time_varying(&store, n));
    }
}
