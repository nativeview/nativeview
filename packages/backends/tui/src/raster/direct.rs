//! Post-cell direct raster placement emitters (iTerm2 / Sixel) for both AltScreen (`CUP`) and
//! Inline Mode (relative cursor moves + `DECSC`/`DECRC`, never emitting `CUP`/`VPA`), plus
//! `sixelSpareRow` bottom-row detection.

use std::io::Write;

use crate::cell::{CellFlags, CellGrid};
use crate::color::TermColor;
use crate::flush::cursor::write_move_cursor;
use crate::units::{CellRect, SignedCellRect};

use super::blocks::{paint_blocks, PixelBuffer};
use super::cache::{RasterId, UploadKey};
use super::caps::RasterProtocol;
use super::iterm2::encode_iterm2_sequence;
use super::sixel::{encode_sixel_sequence, sixel_supported_by_build};
use super::{DirectPlacement, PixelPresenter, MAX_DIRECT_PIXEL_DIM};

impl PixelPresenter {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn present_direct(
        &mut self,
        grid: &mut CellGrid,
        world: SignedCellRect,
        clip: CellRect,
        pixels: &PixelBuffer<'_>,
        opacity: f32,
        stable_key: u64,
        is_sixel: bool,
    ) -> bool {
        let vis = world.intersect(clip);
        if !world.matches_visible(vis)
            || opacity < 0.999
            || pixels.width > MAX_DIRECT_PIXEL_DIM
            || pixels.height > MAX_DIRECT_PIXEL_DIM
            || (is_sixel && !sixel_supported_by_build())
        {
            return paint_blocks(grid, world, clip, pixels, self.fallback, opacity);
        }

        let key = UploadKey {
            content_hash: pixels.content_hash(),
            px_width: pixels.width,
            px_height: pixels.height,
            cols: vis.width,
            rows: vis.height,
            protocol: self.protocol,
        };

        let id = if let Some(hit_id) = self.uploads.lookup(key, stable_key) {
            self.stats.cache_hits = self.stats.cache_hits.saturating_add(1);
            hit_id
        } else {
            let est_bytes = pixels.expected_byte_len().unwrap_or(0);
            if self.is_over_frame_budget(est_bytes)
                && let Some(prev_id) =
                    self.uploads
                        .lookup_stable(stable_key, key.protocol, vis.width, vis.height)
            {
                self.stats.dropped_frames = self.stats.dropped_frames.saturating_add(1);
                let prev_hash = self
                    .uploads
                    .get_by_id(prev_id)
                    .map_or(key.content_hash, |e| e.key.content_hash);
                self.mark_direct_skip_cells(grid, vis, prev_id);
                self.curr_direct.push(DirectPlacement {
                    x: vis.x,
                    y: vis.y,
                    width: vis.width,
                    height: vis.height,
                    id: prev_id,
                    content_hash: prev_hash,
                });
                return true;
            }

            let mut encoded = Vec::new();
            let ok = if is_sixel {
                encode_sixel_sequence(pixels, self.tmux_passthrough, &mut encoded)
            } else {
                encode_iterm2_sequence(
                    pixels,
                    vis.width,
                    vis.height,
                    self.tmux_passthrough,
                    &mut self.iterm2_scratch,
                    &mut encoded,
                )
            };
            if !ok || encoded.is_empty() {
                return paint_blocks(grid, world, clip, pixels, self.fallback, opacity);
            }
            let footprint = encoded.len();
            self.frame_upload_bytes = self.frame_upload_bytes.saturating_add(footprint);
            self.stats.uploads = self.stats.uploads.saturating_add(1);
            self.uploads.upsert(key, stable_key, encoded, footprint)
        };

        self.mark_direct_skip_cells(grid, vis, id);
        self.curr_direct.push(DirectPlacement {
            x: vis.x,
            y: vis.y,
            width: vis.width,
            height: vis.height,
            id,
            content_hash: key.content_hash,
        });
        true
    }

    pub(super) fn mark_direct_skip_cells(&self, grid: &mut CellGrid, world: CellRect, id: RasterId) {
        let tag = id.cell_tag();
        for cy in world.y..world.bottom() {
            for cx in world.x..world.right() {
                grid.set_raster_cell(
                    cx,
                    cy,
                    " ",
                    TermColor::Reset,
                    TermColor::Reset,
                    tag,
                    CellFlags::SKIP,
                );
            }
        }
    }

    /// Drops any iTerm2 / Sixel direct placements whose cell rectangle was partially or fully
    /// overwritten by a later paint phase (overlays, modals, borders) so direct graphics never
    /// paint over z-ordered foreground UI, and clears `CellFlags::SKIP` on the remaining uncovered
    /// cells of each dropped placement so stale terminal graphics are erased cleanly.
    pub fn filter_occluded_direct(&mut self, grid: &mut CellGrid) {
        if self.curr_direct.is_empty() {
            return;
        }
        self.curr_direct.retain(|p| {
            let tag = p.id.cell_tag();
            let (x1, y1) = (p.x.saturating_add(p.width), p.y.saturating_add(p.height));
            let occluded = (p.y..y1).any(|cy| {
                (p.x..x1).any(|cx| {
                    grid.get(cx, cy)
                        .is_none_or(|c| !c.flags.contains(CellFlags::SKIP) || c.raster_id != tag)
                })
            });
            if occluded {
                for cy in p.y..y1 {
                    for cx in p.x..x1 {
                        if let Some(c) = grid.get_mut(cx, cy)
                            && c.flags.contains(CellFlags::SKIP)
                            && c.raster_id == tag
                        {
                            c.flags = CellFlags(c.flags.0 & !CellFlags::SKIP.0);
                            c.raster_id = 0;
                        }
                    }
                }
            }
            !occluded
        });
    }
    /// Returns `true` when the active protocol is [`RasterProtocol::Sixel`] and at least one
    /// active (or pending, when `pending_only == true`) Sixel placement reaches the last row
    /// (`last_row_exclusive - 1`) of the view.
    ///
    /// Used in Inline Mode to emit a 1-row `sixelSpareRow` buffer (`\r\n` + `CUU(1)`) before
    /// Sixel output when `view_rows < term_rows` so Sixel never scrolls the terminal viewport.
    pub(crate) fn has_sixel_reaching_row(
        &self,
        last_row_exclusive: u16,
        pending_only: bool,
        force_full: bool,
    ) -> bool {
        if self.protocol != RasterProtocol::Sixel || last_row_exclusive == 0 {
            return false;
        }
        self.curr_direct.iter().any(|p| {
            let reaches_bottom = p.y.saturating_add(p.height) >= last_row_exclusive;
            if !reaches_bottom {
                return false;
            }
            !pending_only || force_full || !self.prev_direct.contains(p)
        })
    }

    /// Emits iTerm2 / Sixel direct placements into `out` after cell diffs using absolute `CUP`
    /// positioning (for AltScreen mode).
    pub fn emit_post_cell_escapes(&mut self, out: &mut Vec<u8>, force_full: bool) {
        if self.curr_direct.is_empty() {
            return;
        }
        let before = out.len();
        for placement in &self.curr_direct {
            let unchanged = !force_full && self.prev_direct.contains(placement);
            if unchanged {
                continue;
            }
            if let Some(entry) = self.uploads.get_by_id(placement.id) {
                let _ = write!(
                    out,
                    "\x1b[{};{}H",
                    placement.y.saturating_add(1),
                    placement.x.saturating_add(1)
                );
                out.extend_from_slice(&entry.payload);
            }
        }
        self.stats.bytes_emitted = self
            .stats
            .bytes_emitted
            .saturating_add((out.len().saturating_sub(before)) as u64);
    }

    /// Emits iTerm2 / Sixel direct placements into `out` in Inline Mode using relative cursor
    /// moves from `(cur_x, cur_y)` (never emitting `CUP` or `VPA`), bracketed with `DECSC`/`DECRC`
    /// (`\x1b7` / `\x1b8`) so the tracked cursor position remains exact after each payload.
    pub(crate) fn emit_post_cell_escapes_inline(
        &mut self,
        out: &mut Vec<u8>,
        force_full: bool,
        cur_x: &mut Option<u16>,
        cur_y: &mut Option<u16>,
        width: u16,
    ) {
        if self.curr_direct.is_empty() {
            return;
        }
        let before = out.len();
        for placement in &self.curr_direct {
            let unchanged = !force_full && self.prev_direct.contains(placement);
            if unchanged {
                continue;
            }
            if let Some(entry) = self.uploads.get_by_id(placement.id) {
                write_move_cursor(out, *cur_x, *cur_y, placement.x, placement.y, width, false);
                out.extend_from_slice(b"\x1b7");
                out.extend_from_slice(&entry.payload);
                out.extend_from_slice(b"\x1b8");
                *cur_x = Some(placement.x);
                *cur_y = Some(placement.y);
            }
        }
        self.stats.bytes_emitted = self
            .stats
            .bytes_emitted
            .saturating_add((out.len().saturating_sub(before)) as u64);
    }

    #[cfg(test)]
    pub(crate) fn push_direct_placement_for_test(
        &mut self,
        grid: &mut crate::cell::CellGrid,
        vis: crate::units::CellRect,
        payload: Vec<u8>,
        content_hash: u64,
    ) {
        let key = super::UploadKey {
            content_hash,
            px_width: u32::from(vis.width) * 8,
            px_height: u32::from(vis.height) * 16,
            cols: vis.width,
            rows: vis.height,
            protocol: self.protocol,
        };
        let footprint = payload.len();
        let id = if let Some(hit_id) = self.uploads.lookup(key, 0) {
            hit_id
        } else {
            self.uploads.upsert(key, 0, payload, footprint)
        };
        self.mark_direct_skip_cells(grid, vis, id);
        self.curr_direct.push(super::DirectPlacement {
            x: vis.x,
            y: vis.y,
            width: vis.width,
            height: vis.height,
            id,
            content_hash,
        });
    }
}
