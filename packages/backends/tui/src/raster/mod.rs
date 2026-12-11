//! Multi-protocol terminal pixel presenter ([`PixelPresenter`]) supporting Kitty `U=1` Unicode
//! placeholders (`t=s` POSIX shm locally, `t=d,o=z` zlib chunks over SSH), iTerm2 `OSC 1337`,
//! optional Sixel (`--features sixel`), and zero-allocation pure-Unicode block fallbacks.

pub mod blocks;
pub mod cache;
pub mod caps;
pub mod iterm2;
pub mod kitty;
pub mod sixel;

#[cfg(test)]
mod tests;

use std::io::Write;
use std::time::Duration;

use crate::cell::{CellFlags, CellGrid};
use crate::color::TermColor;
use crate::units::{CellRect, SignedCellRect};

pub use self::blocks::{
    paint_blocks, sextant_char, unpremultiply_rgba_in_place, unpremultiply_rgba_into,
    PixelBuffer, RasterFallback,
};
pub use self::cache::{
    NodeScratchPool, PoolSlotLease, RasterId, ScratchLease, UploadKey, UploadTable,
};
pub use self::caps::{RasterCaps, RasterConfig, RasterProtocol, RasterStats};
pub use self::kitty::{KittyTransport, MAX_PLACEHOLDER_DIM, PLACEHOLDER_CHAR, ROWCOL_DIACRITICS};
pub use self::sixel::sixel_supported_by_build;

use self::iterm2::{encode_iterm2_sequence, Iterm2Scratch};
#[cfg(unix)]
use self::kitty::ShmName;
use self::kitty::{
    paint_kitty_placeholders, write_kitty_delete, write_kitty_upload, KittyScratch,
};
use self::sixel::encode_sixel_sequence;

/// Maximum pixel width or height accepted for direct iTerm2 / Sixel encoding before falling back
/// to pure-Unicode sub-cell blocks.
pub const MAX_DIRECT_PIXEL_DIM: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DirectPlacement {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    id: RasterId,
    content_hash: u64,
}

/// Stateful multi-protocol terminal pixel presenter owned by [`crate::TuiBackend`].
pub struct PixelPresenter {
    protocol: RasterProtocol,
    fallback: RasterFallback,
    cell_pixels: (u16, u16),
    tmux_passthrough: bool,
    config: RasterConfig,
    uploads: UploadTable,
    pending_pre_cell: Vec<u8>,
    #[cfg(unix)]
    pending_shm_names: Vec<ShmName>,
    #[cfg(unix)]
    last_emitted_shm_names: Vec<ShmName>,
    curr_direct: Vec<DirectPlacement>,
    prev_direct: Vec<DirectPlacement>,
    frame_upload_bytes: usize,
    backpressured: bool,
    kitty_scratch: KittyScratch,
    iterm2_scratch: Iterm2Scratch,
    stats: RasterStats,
}

#[cfg(unix)]
impl Drop for PixelPresenter {
    fn drop(&mut self) {
        kitty::unlink_shm_names(&mut self.pending_shm_names);
    }
}

impl Default for PixelPresenter {
    fn default() -> Self {
        Self::new(RasterProtocol::default())
    }
}

impl PixelPresenter {
    /// Creates a new [`PixelPresenter`] configured for `protocol` with default cache/budget settings.
    pub fn new(protocol: RasterProtocol) -> Self {
        Self::with_config(protocol, RasterConfig::default())
    }

    /// Creates a new [`PixelPresenter`] with explicit `config`.
    pub fn with_config(protocol: RasterProtocol, config: RasterConfig) -> Self {
        Self {
            protocol,
            fallback: config.fallback,
            cell_pixels: (8, 16),
            tmux_passthrough: false,
            uploads: UploadTable::new(config.max_cache_entries, config.max_cache_bytes),
            pending_pre_cell: Vec::new(),
            #[cfg(unix)]
            pending_shm_names: Vec::new(),
            #[cfg(unix)]
            last_emitted_shm_names: Vec::new(),
            curr_direct: Vec::new(),
            prev_direct: Vec::new(),
            frame_upload_bytes: 0,
            backpressured: false,
            kitty_scratch: KittyScratch::default(),
            iterm2_scratch: Iterm2Scratch::default(),
            config,
            stats: RasterStats::default(),
        }
    }

    /// Creates a new [`PixelPresenter`] auto-configured from probed [`RasterCaps`].
    pub fn from_caps(caps: &RasterCaps) -> Self {
        let config = RasterConfig::default();
        let mut p = Self::with_config(caps.resolve_protocol(config.fallback), config);
        p.configure_from_caps(caps);
        p
    }

    /// Reconfigures protocol, physical cell pixels, and tmux passthrough from probed [`RasterCaps`].
    pub fn configure_from_caps(&mut self, caps: &RasterCaps) {
        let next = caps.resolve_protocol(self.fallback);
        self.set_protocol(next);
        if let Some((w, h)) = caps.cell_pixels
            && (4..=64).contains(&w)
            && (8..=128).contains(&h)
        {
            self.cell_pixels = (w, h);
        }
        self.tmux_passthrough = caps.in_tmux;
    }

    /// Active [`RasterProtocol`].
    #[inline]
    pub const fn protocol(&self) -> RasterProtocol {
        self.protocol
    }

    /// Switches the active [`RasterProtocol`], clearing incompatible cached uploads and any
    /// unflushed protocol-specific escape bytes / shm objects.
    pub fn set_protocol(&mut self, protocol: RasterProtocol) {
        if self.protocol == protocol {
            return;
        }
        let was_kitty = self.protocol.is_kitty();
        self.uploads.clear(was_kitty);
        self.pending_pre_cell.clear();
        #[cfg(unix)]
        kitty::unlink_shm_names(&mut self.pending_shm_names);
        self.prev_direct.clear();
        self.protocol = protocol;
    }

    /// Active fallback mode used when protocol is [`RasterProtocol::Unicode`] or when a direct
    /// graphic cannot be partially clipped.
    #[inline]
    pub const fn fallback(&self) -> RasterFallback {
        self.fallback
    }

    /// Sets the pure-Unicode fallback mode (`HalfBlock`, `Quadrant`, `Sextant`, `Braille`).
    #[inline]
    pub fn set_fallback(&mut self, fallback: RasterFallback) {
        self.fallback = fallback;
        if matches!(self.protocol, RasterProtocol::Unicode(_)) {
            self.protocol = RasterProtocol::Unicode(fallback);
        }
    }

    /// Active physical cell pixel size `(width, height)`.
    #[inline]
    pub const fn cell_pixels(&self) -> (u16, u16) {
        self.cell_pixels
    }

    /// Updates physical cell pixel dimensions (e.g. from `CSI 16 t` or `TIOCGWINSZ`).
    #[inline]
    pub fn set_cell_pixels(&mut self, width: u16, height: u16) {
        if width > 0 && height > 0 {
            self.cell_pixels = (width, height);
        }
    }

    /// Whether Kitty / iTerm2 / Sixel escape sequences are wrapped in tmux DCS passthrough.
    #[inline]
    pub const fn tmux_passthrough(&self) -> bool {
        self.tmux_passthrough
    }

    /// Enables or disables tmux DCS passthrough wrapping.
    #[inline]
    pub fn set_tmux_passthrough(&mut self, enabled: bool) {
        self.tmux_passthrough = enabled;
    }

    /// Recommended RGBA8 raster dimensions `(px_w, px_h)` for a `cols × rows` cell rect under the
    /// active protocol so module leaves rasterize at native terminal resolution without wasted work.
    pub fn recommended_pixel_size(&self, cols: u16, rows: u16) -> (u32, u32) {
        if cols == 0 || rows == 0 {
            return (0, 0);
        }
        match self.protocol {
            RasterProtocol::KittyShm
            | RasterProtocol::KittyDirect
            | RasterProtocol::Iterm2
            | RasterProtocol::Sixel => (
                u32::from(cols).saturating_mul(u32::from(self.cell_pixels.0)),
                u32::from(rows).saturating_mul(u32::from(self.cell_pixels.1)),
            ),
            RasterProtocol::Unicode(mode) => {
                let (sx, sy) = mode.subcell_dims();
                (
                    u32::from(cols).saturating_mul(sx),
                    u32::from(rows).saturating_mul(sy),
                )
            }
        }
    }

    /// Manually engages or releases stdout backpressure frame-dropping mode.
    #[inline]
    pub fn set_backpressure(&mut self, congested: bool) {
        self.backpressured = congested;
    }

    /// Returns `true` when stdout backpressure is currently active.
    #[inline]
    pub const fn is_backpressured(&self) -> bool {
        self.backpressured
    }

    /// Feeds measured TTY write latency back into the presenter so stalled stdout pipelines drop
    /// intermediate animated frames instead of queuing unbounded escape traffic.
    pub fn report_write_duration(&mut self, bytes_written: usize, elapsed: Duration) {
        #[cfg(unix)]
        self.last_emitted_shm_names.clear();
        if bytes_written == 0 {
            return;
        }
        let elapsed_ms = elapsed.as_millis() as u64;
        if elapsed_ms >= self.config.backpressure_threshold_ms {
            self.backpressured = true;
        } else if elapsed_ms <= self.config.backpressure_threshold_ms / 2 {
            self.backpressured = false;
        }
    }

    /// Unlinks any POSIX shm objects from the most recent flushed escape buffer when the caller
    /// failed to write those bytes to the TTY, preventing `/dev/shm` leaks on write error.
    pub fn unlink_unwritten_shm(&mut self) {
        #[cfg(unix)]
        {
            kitty::unlink_shm_names(&mut self.last_emitted_shm_names);
            kitty::unlink_shm_names(&mut self.pending_shm_names);
        }
    }

    /// Cumulative presenter statistics (uploads, cache hits, evictions, dropped frames, bytes).
    #[inline]
    pub fn stats(&self) -> RasterStats {
        RasterStats {
            evictions: self.uploads.evictions(),
            ..self.stats
        }
    }

    /// Number of retained upload entries in the content-hash cache.
    #[inline]
    pub fn cache_len(&self) -> usize {
        self.uploads.len()
    }

    /// Prepares per-frame staging buffers while retaining capacity (zero allocations once warm).
    ///
    /// Unflushed `pending_pre_cell` Kitty uploads are preserved across coalesced back-to-back
    /// paints until [`Self::emit_pre_cell_escapes`] drains them during `flush`.
    pub fn begin_frame(&mut self) {
        self.curr_direct.clear();
        self.frame_upload_bytes = 0;
    }

    /// Resets cached uploads, placements, and backpressure state.
    pub fn reset(&mut self) {
        self.uploads.clear(self.protocol.is_kitty());
        self.pending_pre_cell.clear();
        #[cfg(unix)]
        {
            kitty::unlink_shm_names(&mut self.pending_shm_names);
            self.last_emitted_shm_names.clear();
        }
        self.curr_direct.clear();
        self.prev_direct.clear();
        self.frame_upload_bytes = 0;
        self.backpressured = false;
    }

    /// Presents `pixels` into `grid` at `world` clipped to `clip` using the active protocol.
    ///
    /// Pass a non-zero `stable_key` (e.g. a node/surface id) for animated or streaming surfaces so
    /// Kitty reuses a single slot ID in place and stdout backpressure can drop intermediate frames.
    pub fn present(
        &mut self,
        grid: &mut CellGrid,
        world: impl Into<SignedCellRect>,
        clip: CellRect,
        pixels: &PixelBuffer<'_>,
        opacity: f32,
        stable_key: u64,
    ) -> bool {
        let world = world.into();
        if !pixels.is_valid() || world.is_empty() || opacity <= 0.0 {
            return false;
        }
        let vis = world.intersect(clip);
        if vis.is_empty() {
            return false;
        }

        match self.protocol {
            RasterProtocol::Unicode(mode) => paint_blocks(grid, world, clip, pixels, mode, opacity),
            RasterProtocol::KittyShm => {
                self.present_kitty(grid, world, clip, pixels, opacity, stable_key, KittyTransport::Shm)
            }
            RasterProtocol::KittyDirect => self.present_kitty(
                grid, world, clip, pixels, opacity, stable_key, KittyTransport::DirectZlib,
            ),
            RasterProtocol::Iterm2 => {
                self.present_direct(grid, world, clip, pixels, opacity, stable_key, false)
            }
            RasterProtocol::Sixel => {
                self.present_direct(grid, world, clip, pixels, opacity, stable_key, true)
            }
        }
    }

    /// Presents `pixels` directly via a specific pure-Unicode [`RasterFallback`] mode (e.g.
    /// [`RasterFallback::Braille`] for line plots), bypassing pixel protocols for that call.
    pub fn present_fallback(
        &mut self,
        grid: &mut CellGrid,
        world: impl Into<SignedCellRect>,
        clip: CellRect,
        pixels: &PixelBuffer<'_>,
        mode: RasterFallback,
        opacity: f32,
    ) -> bool {
        paint_blocks(grid, world, clip, pixels, mode, opacity)
    }

    #[inline]
    fn is_over_frame_budget(&self, est_bytes: usize) -> bool {
        self.backpressured
            || (self.frame_upload_bytes > 0
                && self.frame_upload_bytes.saturating_add(est_bytes)
                    > self.config.max_upload_bytes_per_frame)
    }

    #[allow(clippy::too_many_arguments)]
    fn present_kitty(
        &mut self,
        grid: &mut CellGrid,
        world: SignedCellRect,
        clip: CellRect,
        pixels: &PixelBuffer<'_>,
        opacity: f32,
        stable_key: u64,
        transport: KittyTransport,
    ) -> bool {
        if world.width > MAX_PLACEHOLDER_DIM
            || world.height > MAX_PLACEHOLDER_DIM
            || opacity < 0.999
        {
            return paint_blocks(grid, world, clip, pixels, self.fallback, opacity);
        }

        let key = UploadKey {
            content_hash: pixels.content_hash(),
            px_width: pixels.width,
            px_height: pixels.height,
            cols: world.width,
            rows: world.height,
            protocol: self.protocol,
        };

        if let Some(id) = self.uploads.lookup(key, stable_key) {
            self.stats.cache_hits = self.stats.cache_hits.saturating_add(1);
            return paint_kitty_placeholders(grid, world, clip, id);
        }

        let est_bytes = pixels.expected_byte_len().unwrap_or(0);
        if self.is_over_frame_budget(est_bytes)
            && let Some(prev_id) =
                self.uploads
                    .lookup_stable(stable_key, key.protocol, world.width, world.height)
        {
            self.stats.dropped_frames = self.stats.dropped_frames.saturating_add(1);
            return paint_kitty_placeholders(grid, world, clip, prev_id);
        }

        let id = self.uploads.reserve_id(stable_key, key.protocol);
        let ok = write_kitty_upload(
            pixels,
            id,
            world.width,
            world.height,
            transport,
            self.tmux_passthrough,
            &mut self.kitty_scratch,
            #[cfg(unix)]
            &mut self.pending_shm_names,
            &mut self.pending_pre_cell,
        );
        if !ok {
            return paint_blocks(grid, world, clip, pixels, self.fallback, opacity);
        }
        let committed_id = self
            .uploads
            .upsert_with_id(id, key, stable_key, Vec::new(), est_bytes);
        self.frame_upload_bytes = self.frame_upload_bytes.saturating_add(est_bytes);
        self.stats.uploads = self.stats.uploads.saturating_add(1);
        paint_kitty_placeholders(grid, world, clip, committed_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn present_direct(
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

    fn mark_direct_skip_cells(&self, grid: &mut CellGrid, world: CellRect, id: RasterId) {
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

    /// Returns `true` when pre-cell or post-cell raster escape sequences need to be flushed.
    pub fn has_pending_escapes(&self, force_full: bool) -> bool {
        if !self.pending_pre_cell.is_empty() || self.uploads.has_pending_deletes() {
            return true;
        }
        if self.curr_direct.is_empty() {
            return false;
        }
        force_full || self.curr_direct != self.prev_direct
    }

    /// Emits queued Kitty slot deletions and Kitty `a=T` uploads into `out` before cell diffs.
    pub fn emit_pre_cell_escapes(&mut self, out: &mut Vec<u8>) {
        let before = out.len();
        let tmux = self.tmux_passthrough;
        for id in self.uploads.drain_kitty_deletes() {
            write_kitty_delete(out, id, tmux);
        }
        if !self.pending_pre_cell.is_empty() {
            out.extend_from_slice(&self.pending_pre_cell);
            self.pending_pre_cell.clear();
            #[cfg(unix)]
            {
                self.last_emitted_shm_names.clear();
                self.last_emitted_shm_names
                    .append(&mut self.pending_shm_names);
            }
        }
        self.stats.bytes_emitted = self
            .stats
            .bytes_emitted
            .saturating_add((out.len().saturating_sub(before)) as u64);
    }

    /// Emits iTerm2 / Sixel direct placements into `out` after cell diffs.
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

    /// Commits current-frame placement state at the end of `flush` (zero allocations once warm).
    pub fn finish_frame(&mut self) {
        self.prev_direct.clear();
        self.prev_direct.extend_from_slice(&self.curr_direct);
        self.curr_direct.clear();
    }
}
