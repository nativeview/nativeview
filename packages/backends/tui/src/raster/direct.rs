//! Post-cell direct raster placement emitters (iTerm2 / Sixel) for both AltScreen (`CUP`) and
//! Inline Mode (relative cursor moves + `DECSC`/`DECRC`, never emitting `CUP`/`VPA`), plus
//! `sixelSpareRow` bottom-row detection.

use std::io::Write;

use crate::flush::cursor::write_move_cursor;

use super::caps::RasterProtocol;
use super::PixelPresenter;

impl PixelPresenter {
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
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        payload: Vec<u8>,
        content_hash: u64,
    ) {
        let key = super::UploadKey {
            content_hash,
            px_width: u32::from(width) * 8,
            px_height: u32::from(height) * 16,
            cols: width,
            rows: height,
            protocol: self.protocol,
        };
        let footprint = payload.len();
        let id = if let Some(hit_id) = self.uploads.lookup(key, 0) {
            hit_id
        } else {
            self.uploads.upsert(key, 0, payload, footprint)
        };
        let vis = crate::units::CellRect::new(x, y, width, height);
        self.mark_direct_skip_cells(grid, vis, id);
        self.curr_direct.push(super::DirectPlacement {
            x,
            y,
            width,
            height,
            id,
            content_hash,
        });
    }
}
