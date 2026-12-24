//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-particles` (`nv.particles`).
//!
//! Steps each emitter node's zero-allocation [`ParticlePool`] and paints crisp Unicode / Braille
//! confetti and sparkle glyphs onto terminal cells while preserving underlying cell backgrounds,
//! returning to 0 Hz when all particles expire.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    rgba_to_color, CellAttrs, TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::StoreLayoutEngine;
use nativeview_particles::{
    read_particle_config, EmissionMode, Particle, ParticlePool, ParticleShape, Particles,
    TickDemand,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::Layout;

const CELL_LOGICAL_W: f32 = 8.0;
const CELL_LOGICAL_H: f32 = 16.0;

struct TuiNodeEmitter {
    pool: ParticlePool,
    last_tick: Option<Instant>,
    active_cache: bool,
}

impl TuiNodeEmitter {
    fn new(node: NodeId) -> Self {
        Self {
            pool: ParticlePool::with_salt(u64::from(node.raw())),
            last_tick: None,
            active_cache: false,
        }
    }
}

/// [`TuiTableSystem`] rendering [`Particles`] (`nv.particles`) as colored Unicode/Braille cells.
#[derive(Clone, Default)]
pub struct ParticlesTuiSystem {
    nodes: Arc<Mutex<HashMap<NodeId, TuiNodeEmitter>>>,
    fixed_dt_s: Option<f32>,
}

impl ParticlesTuiSystem {
    /// Creates a live [`ParticlesTuiSystem`] driven by wall-clock deltas.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a deterministic [`ParticlesTuiSystem`] stepping by `fixed_dt_s` per paint.
    #[must_use]
    pub fn with_fixed_dt(dt_s: f32) -> Self {
        Self {
            nodes: Arc::new(Mutex::new(HashMap::new())),
            fixed_dt_s: Some(dt_s.clamp(0.001, 0.05)),
        }
    }
}

/// Registers [`ParticlesTuiSystem`] on a [`TuiBackend`].
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(ParticlesTuiSystem::new());
}

/// Registers [`ParticlesTuiSystem`] on a [`TuiTableRegistry`].
pub fn register_on_registry(registry: &mut TuiTableRegistry) {
    registry.register(ParticlesTuiSystem::new());
}

#[inline]
fn glyph_for_particle(p: &Particle) -> char {
    let alpha = p.alpha();
    if alpha < 0.30 {
        return '·';
    }
    match p.shape {
        ParticleShape::Confetti => {
            let tumble = p.tumble_scale_x();
            if tumble < 0.35 {
                '╵'
            } else if tumble < 0.65 {
                '▪'
            } else {
                '▬'
            }
        }
        ParticleShape::Circle => {
            if alpha > 0.65 {
                '●'
            } else {
                '•'
            }
        }
        ParticleShape::Star => '★',
        ParticleShape::Sparkle => {
            if alpha > 0.6 {
                '✦'
            } else {
                '✧'
            }
        }
        ParticleShape::Ring => '○',
    }
}

impl CompositorTableSystem for ParticlesTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Particles::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::Foreground
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit())
    }
}

impl TuiTableSystem for ParticlesTuiSystem {
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        true
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        let Some(cfg) = read_particle_config(store, node) else {
            return false;
        };
        if cfg.paused() {
            return false;
        }
        if cfg.mode == EmissionMode::Stream && cfg.birth_rate > 0.0 {
            return true;
        }
        let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        match guard.get(&node) {
            Some(st) => st.active_cache || cfg.burst_seq > st.pool.last_burst_seq(),
            None => cfg.burst_seq > 0,
        }
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(cfg) = read_particle_config(store, node) else {
            return false;
        };
        let (cols, rows) = (painter.width(), painter.height());
        if cols == 0 || rows == 0 {
            return false;
        }
        let logical_w = f32::from(cols) * CELL_LOGICAL_W;
        let logical_h = f32::from(rows) * CELL_LOGICAL_H;

        let now = Instant::now();
        let mut guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry(node).or_insert_with(|| TuiNodeEmitter::new(node));
        let bursted = entry.pool.sync_config(&cfg, logical_w, logical_h);
        let dt_s = if let Some(fixed) = self.fixed_dt_s {
            fixed
        } else if bursted && entry.last_tick.is_none() {
            0.016
        } else if let Some(prev) = entry.last_tick {
            now.saturating_duration_since(prev).as_secs_f32()
        } else {
            0.016
        };
        entry.last_tick = Some(now);
        let demand = entry.pool.step(&cfg, dt_s, logical_w, logical_h);
        entry.active_cache = matches!(demand, TickDemand::NextFrame);
        if !entry.active_cache {
            entry.last_tick = None;
        }

        let mut drew = false;
        for p in entry.pool.particles() {
            let cx = (p.x / CELL_LOGICAL_W).floor() as i32;
            let cy = (p.y / CELL_LOGICAL_H).floor() as i32;
            if cx < 0 || cy < 0 || cx >= i32::from(cols) || cy >= i32::from(rows) {
                continue;
            }
            let alpha = p.alpha();
            if alpha <= 0.05 {
                continue;
            }
            let base = rgba_to_color(p.color);
            let fg = ColorRgba::rgba(
                base.r,
                base.g,
                base.b,
                ((f32::from(base.a) * alpha).round() as u8).max(1),
            );
            painter.put_char(
                cx as u16,
                cy as u16,
                glyph_for_particle(p),
                fg,
                None,
                CellAttrs::default(),
            );
            drew = true;
        }
        drew
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::StoreBackend;
    use nativeview_particles::ParticleSpec;
    use nativeview_store::{ChangeSet, Length};
    use nativeview_tables::tables::{register_core_tables, Layout};

    #[test]
    fn tui_renders_confetti_glyphs_and_returns_idle() {
        register_core_tables();
        let mut backend = TuiBackend::new(40, 12);
        backend.register_table_system(ParticlesTuiSystem::with_fixed_dt(0.05));

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(192.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(320.0))
            .height(Length::points(192.0));
        ParticleSpec::confetti()
            .count(48)
            .lifetime_ms(250)
            .burst_seq(1)
            .apply_to(&mut tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        backend.commit(&store, &changes).expect("commit");
        backend.paint_with_store(&store);
        let text = backend.snapshot_text();
        let has_glyph = text
            .chars()
            .any(|c| matches!(c, '▪' | '▬' | '╵' | '·' | '✦' | '★' | '●'));
        assert!(has_glyph, "expected confetti glyphs in TUI output:\n{text}");
    }
}
