//! Text shaping cache keys/entries, unified [`TextLayoutParams`] + shaping helpers,
//! width/finiteness sanitization, [`TextAlign`], CSS `font-weight` parsing, and backend-neutral
//! [`ShapedRuns`] / [`ShapedGlyph`] output.

use std::sync::Arc;

use cosmic_text::{Buffer, Family, Metrics, Shaping, Style, Wrap};
use nativeview_abi::xxh64;
use nativeview_tables::tables::{OverflowWrap, WordBreak};

use crate::fallback::FontSystemSlot;
use crate::CosmicTextEngine;

/// Default logical font size used when an invalid (non-positive / non-finite) size is passed.
pub const DEFAULT_FONT_SIZE: f32 = 16.0;
/// Default CSS font weight (`normal` / `400`).
pub const DEFAULT_FONT_WEIGHT: u16 = 400;
/// Line-height ratio matching NV's cross-platform layout conventions.
pub const LINE_HEIGHT_MULTIPLIER: f32 = 1.35;
/// Upper finite bound for text layout widths so `f32::MAX`/`INFINITY` never produce `inf` positions.
const MAX_LAYOUT_WIDTH: f32 = 1_000_000.0;

pub use nativeview_abi::num::canonical_f32;
pub use nativeview_compositor::normalize_text_align;
pub use nativeview_tables::tables::TextAlign;

/// Parses a CSS `font-weight` value (`100..=900` or keywords `thin`, `light`, `normal`,
/// `medium`, `semibold`, `bold`, `extrabold`, `black`) into a clamped `100..=900` numeric weight.
pub fn parse_font_weight(raw: &str) -> Option<u16> {
    let t = raw.trim();
    if let Ok(n) = t.parse::<f32>()
        && n.is_finite()
    {
        return Some((n.round() as i32).clamp(100, 900) as u16);
    }
    const KW: &[(&str, u16)] = &[
        ("thin", 100),
        ("hairline", 100),
        ("extralight", 200),
        ("ultralight", 200),
        ("light", 300),
        ("normal", 400),
        ("regular", 400),
        ("medium", 500),
        ("semibold", 600),
        ("demibold", 600),
        ("bold", 700),
        ("extrabold", 800),
        ("ultrabold", 800),
        ("black", 900),
        ("heavy", 900),
    ];
    KW.iter()
        .find_map(|&(k, w)| t.eq_ignore_ascii_case(k).then_some(w))
}

/// Sanitizes a logical font size (drops non-finite / `<= 0.0`, clamps at `4096.0`,
/// canonicalizes `-0.0`).
#[inline]
pub fn sanitize_font_size(font_size: f32) -> f32 {
    if font_size.is_finite() && font_size > 0.0 {
        canonical_f32(font_size.min(4096.0))
    } else {
        DEFAULT_FONT_SIZE
    }
}

/// Clamps a CSS font weight to `100..=900` (`0` = [`DEFAULT_FONT_WEIGHT`]).
#[inline]
pub fn sanitize_font_weight(weight: u16) -> u16 {
    if weight == 0 {
        DEFAULT_FONT_WEIGHT
    } else {
        weight.clamp(100, 900)
    }
}

/// Default `normal` line height for `font_size` ([`LINE_HEIGHT_MULTIPLIER`], at least `font_size + 2`).
#[inline]
pub fn line_height_for(font_size: f32) -> f32 {
    (font_size * LINE_HEIGHT_MULTIPLIER).max(font_size + 2.0)
}

/// Sanitizes an optional line-wrap width (drops non-finite / `<= 0.0`, clamps huge finite values,
/// canonicalizes `-0.0`).
#[inline]
pub fn sanitize_wrap_width(wrap_width: Option<f32>) -> Option<f32> {
    wrap_width
        .filter(|w| w.is_finite() && *w > 0.0)
        .map(|w| canonical_f32(w.min(MAX_LAYOUT_WIDTH)))
}

/// Wrap width of a min-content probe: narrower than any glyph, so `cosmic-text` breaks at every
/// soft wrap opportunity the wrap mode allows and the widest line is the min-content width.
pub(crate) const MIN_CONTENT_PROBE_WIDTH: f32 = f32::MIN_POSITIVE;

/// True when a wrapping measurement's `max_width` asks for the min-content size (`Some(w)` with
/// `w <= 0` or NaN; layout engines send `Some(0.0)` for a min-content probe).
#[inline]
pub(crate) fn is_min_content_probe(max_width: Option<f32>) -> bool {
    max_width.is_some_and(|w| w.is_nan() || w <= 0.0)
}

/// `cosmic-text` wrap mode of a min-content probe (CSS Text 3 §5.5, the same policy as the C++,
/// Apple and Compose hosts): `overflow-wrap: break-word` does not shrink min-content, so only
/// `word-break: break-all | break-word` and `overflow-wrap: anywhere` break inside words; every
/// other style's min-content width is its longest word.
#[inline]
pub(crate) fn min_content_wrap(word_break: WordBreak, overflow_wrap: OverflowWrap) -> Wrap {
    if matches!(word_break, WordBreak::BreakAll | WordBreak::BreakWord)
        || overflow_wrap == OverflowWrap::Anywhere
    {
        Wrap::Glyph
    } else {
        Wrap::Word
    }
}

/// The width at which the text of a box of `rect_width` wraps when it is painted, hit-tested, or
/// its nodes are located.
///
/// It is wider than the box on purpose. Text is measured at the exact width of its content, and
/// layout then moves the edges of every box to whole pixels, which can take almost a pixel away.
/// Wrapping at the narrower width would break more lines than the box is high for. The other way
/// round, a wider text can need a line less than measured, and the box shows a blank line.
#[inline]
pub fn wrap_width_from_rect(rect_width: f32) -> Option<f32> {
    (rect_width.is_finite() && rect_width > 0.0)
        .then(|| canonical_f32((rect_width.min(MAX_LAYOUT_WIDTH) + 0.25).ceil()))
}

/// Sanitizes and quantizes `align_width` to quarter-pixel steps, guaranteed finite & `>= 0.0`
/// (with `-0.0` canonicalized to `+0.0`).
#[inline]
pub fn sanitize_align_width(text_align: TextAlign, align_width: f32) -> f32 {
    if normalize_text_align(text_align) == TextAlign::Left
        || !align_width.is_finite()
        || align_width <= 0.0
    {
        0.0
    } else {
        canonical_f32((align_width.min(MAX_LAYOUT_WIDTH) * 4.0).round() * 0.25)
    }
}

/// Normalized text layout parameters shared by measurement and backend glyph assembly so all
/// backends share one exact `cosmic-text` shaping configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLayoutParams {
    /// Sanitized logical font size in points/pixels.
    pub font_size: f32,
    /// Clamped CSS font weight (`100..=900`).
    pub font_weight: u16,
    /// Whether to default to the monospace family when no explicit `font_family` stack is passed.
    pub monospace: bool,
    /// Normalized horizontal text alignment.
    pub text_align: TextAlign,
    /// Optional sanitized wrapping width.
    pub wrap_width: Option<f32>,
    /// Quantized alignment box width.
    pub align_width: f32,
}

impl TextLayoutParams {
    /// Constructs normalized [`TextLayoutParams`] from raw layout inputs.
    #[inline]
    pub fn new(
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        wrap_width: Option<f32>,
        align_width: f32,
    ) -> Self {
        let text_align = normalize_text_align(text_align);
        Self {
            font_size: sanitize_font_size(font_size),
            font_weight: sanitize_font_weight(font_weight),
            monospace: false,
            text_align,
            wrap_width: sanitize_wrap_width(wrap_width),
            align_width: sanitize_align_width(text_align, align_width),
        }
    }

    /// Sets the `monospace` default family flag.
    #[inline]
    pub const fn with_monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    /// Default line height for `self.font_size`.
    #[inline]
    pub fn line_height(self) -> f32 {
        line_height_for(self.font_size)
    }

    /// Canonical `f32::to_bits` of `self.font_size` for cache keys.
    #[inline]
    pub fn font_size_bits(self) -> u32 {
        canonical_f32(self.font_size).to_bits()
    }

    /// Canonical `f32::to_bits` of `self.wrap_width` (`u32::MAX` when `None`).
    #[inline]
    pub fn wrap_width_bits(self) -> u32 {
        self.wrap_width
            .map_or(u32::MAX, |w| canonical_f32(w).to_bits())
    }

    /// Canonical `f32::to_bits` of `self.align_width` for cache keys.
    #[inline]
    pub fn align_width_bits(self) -> u32 {
        canonical_f32(self.align_width).to_bits()
    }
}

/// Single canonical `cosmic-text` shaping entry point shared by measurement and backend glyph
/// construction, resolving optional CSS `font-family` fallback stacks and generic overrides.
pub(crate) fn layout_text_with_family(
    font_system: &mut FontSystemSlot,
    text: &str,
    params: TextLayoutParams,
    font_family: &str,
) -> Buffer {
    let mut buffer = Buffer::new_empty(Metrics::new(params.font_size, params.line_height()));
    buffer.set_wrap(Wrap::WordOrGlyph);
    buffer.set_size(params.wrap_width, None);
    {
        let family = if !font_family.trim().is_empty() {
            font_system.resolve_css_family(font_family)
        } else if params.monospace {
            Family::Monospace
        } else {
            Family::SansSerif
        };
        let attrs = font_system.attrs(family, params.font_weight, Style::Normal);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
    }
    buffer.shape_until_scroll(&mut font_system.fs, false);
    buffer
}

/// Computes the logical X alignment offset for a laid-out line of width `line_w`.
#[inline]
pub fn line_align_offset_logical(text_align: TextAlign, align_width: f32, line_w: f32) -> f32 {
    if !line_w.is_finite() {
        return 0.0;
    }
    match normalize_text_align(text_align) {
        TextAlign::Center => ((align_width - line_w) * 0.5).max(0.0),
        TextAlign::Right => (align_width - line_w).max(0.0),
        _ => 0.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MeasureKeyMeta {
    pub(crate) font_size_bits: u32,
    pub(crate) line_height_bits: u32,
    pub(crate) letter_spacing_bits: u32,
    pub(crate) font_weight: u16,
    pub(crate) font_style: u8,
    pub(crate) text_transform: u8,
    pub(crate) max_lines: u32,
    pub(crate) max_width_bits: u32,
    /// `cosmic-text` wrap mode ([`wrap_key`]): a min-content probe's mode depends on
    /// `word-break` / `overflow-wrap`.
    pub(crate) wrap: u8,
}

/// Stable cache-key byte of a `cosmic-text` [`Wrap`] mode.
#[inline]
pub(crate) const fn wrap_key(wrap: Wrap) -> u8 {
    match wrap {
        Wrap::None => 0,
        Wrap::Glyph => 1,
        Wrap::Word => 2,
        Wrap::WordOrGlyph => 3,
    }
}

#[inline]
pub(crate) fn hash_measure_key(text: &str, family: &str, meta: MeasureKeyMeta) -> u64 {
    let mut buf = [0u8; 25];
    buf[0..4].copy_from_slice(&meta.font_size_bits.to_le_bytes());
    buf[4..8].copy_from_slice(&meta.line_height_bits.to_le_bytes());
    buf[8..12].copy_from_slice(&meta.letter_spacing_bits.to_le_bytes());
    buf[12..16].copy_from_slice(&meta.max_lines.to_le_bytes());
    buf[16..20].copy_from_slice(&meta.max_width_bits.to_le_bytes());
    buf[20..22].copy_from_slice(&meta.font_weight.to_le_bytes());
    buf[22] = meta.font_style;
    buf[23] = meta.text_transform;
    buf[24] = meta.wrap;
    let fam_seed = if family.is_empty() {
        0
    } else {
        xxh64(family.as_bytes(), 0x9E37_79B9_7F4A_7C15)
    };
    let seed = xxh64(&buf, fam_seed);
    xxh64(text.as_bytes(), seed)
}

#[derive(Debug, Clone)]
pub(crate) struct MeasureCacheEntry {
    pub(crate) text: String,
    pub(crate) family: String,
    pub(crate) meta: MeasureKeyMeta,
    pub(crate) metrics: nativeview_layout::TextMetrics,
}

impl MeasureCacheEntry {
    #[inline]
    pub(crate) fn matches(&self, text: &str, family: &str, meta: MeasureKeyMeta) -> bool {
        self.meta == meta && self.family == family && self.text == text
    }
}

const L1_MEASURE_ENTRIES: usize = 256;
const L1_MEASURE_MASK: usize = L1_MEASURE_ENTRIES - 1;

#[derive(Clone, Copy)]
struct L1MeasureEntry {
    engine_id: u64,
    font_epoch: u64,
    trim_epoch: u64,
    key: u64,
    metrics: nativeview_layout::TextMetrics,
}

impl L1MeasureEntry {
    const EMPTY: Self = Self {
        engine_id: 0,
        font_epoch: 0,
        trim_epoch: 0,
        key: 0,
        metrics: nativeview_layout::TextMetrics {
            width: 0.0,
            height: 0.0,
            first_baseline: 0.0,
            last_baseline: 0.0,
            line_count: 0,
        },
    };
}

thread_local! {
    static L1_MEASURE_CACHE: [std::cell::Cell<L1MeasureEntry>; L1_MEASURE_ENTRIES] =
        const { [const { std::cell::Cell::new(L1MeasureEntry::EMPTY) }; L1_MEASURE_ENTRIES] };
}

#[inline]
pub(crate) fn l1_measure_get(
    engine_id: u64,
    font_epoch: u64,
    trim_epoch: u64,
    key: u64,
) -> Option<nativeview_layout::TextMetrics> {
    L1_MEASURE_CACHE.with(|slots| {
        let e = slots[(key as usize) & L1_MEASURE_MASK].get();
        (e.engine_id == engine_id
            && e.key == key
            && e.font_epoch == font_epoch
            && e.trim_epoch == trim_epoch)
            .then_some(e.metrics)
    })
}

#[inline]
pub(crate) fn l1_measure_put(
    engine_id: u64,
    font_epoch: u64,
    trim_epoch: u64,
    key: u64,
    metrics: nativeview_layout::TextMetrics,
) {
    L1_MEASURE_CACHE.with(|slots| {
        slots[(key as usize) & L1_MEASURE_MASK].set(L1MeasureEntry {
            engine_id,
            font_epoch,
            trim_epoch,
            key,
            metrics,
        });
    });
}

/// Single HarfBuzz-shaped glyph in text-box-local logical coordinates, shared across raster and
/// vector backends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    /// `fontdb` face identifier for this glyph.
    pub font_id: cosmic_text::fontdb::ID,
    /// Font-specific glyph index.
    pub glyph_id: u16,
    /// Logical font size in points/pixels.
    pub font_size: f32,
    /// Horizontal glyph baseline origin in logical box-local coordinates.
    pub x: f32,
    /// Vertical glyph baseline origin in logical box-local coordinates.
    pub y: f32,
}

/// Reusable scratch buffer of shaped logical glyphs emitted by [`CosmicTextEngine::shape_runs`].
#[derive(Debug, Default)]
pub struct ShapedRuns {
    /// Shaped glyph positions in logical box-local coordinates.
    pub glyphs: Vec<ShapedGlyph>,
    /// Widest shaped line width in logical pixels.
    pub max_line_width: f32,
    /// Total stacked height of all shaped lines in logical pixels.
    pub total_height: f32,
}

impl ShapedRuns {
    /// Resets the scratch buffer for reuse on the next shaping call without freeing capacity.
    pub fn clear(&mut self) {
        self.glyphs.clear();
        self.max_line_width = 0.0;
        self.total_height = 0.0;
    }
}

/// Backing source for a `fontdb` face resolved without holding the `FontSystem` mutex during
/// downstream typeface decoding:
/// - `Shared` wraps `fontdb`'s existing `Arc<Mmap>` (`Source::SharedFile`) or `Arc<Vec<u8>>`
///   (`Source::Binary`) zero-copy (zero double-mmap, zero heap copy, zero TOCTOU path races).
/// - `File` exposes unshared on-disk `Source::File` faces lazily by path.
pub enum FontFaceSource {
    /// Unshared on-disk font file mapped lazily by path.
    File {
        /// Path to the font file on disk.
        path: std::path::PathBuf,
        /// Zero-based face index within a TrueType collection (TTC).
        face_index: u32,
    },
    /// Shared memory-mapped or heap-owned font byte buffer.
    Shared {
        /// Shared font byte buffer owner.
        data: Arc<dyn AsRef<[u8]> + Send + Sync>,
        /// Zero-based face index within a TrueType collection (TTC).
        face_index: u32,
        /// `true` when `data` is an OS memory mapping (zero heap budget).
        is_mmap: bool,
    },
}

impl CosmicTextEngine {
    /// Resolves the backing [`FontFaceSource`] for `face_id`, releasing the `FontSystem` mutex
    /// before any downstream typeface decoding occurs.
    pub fn resolve_face_source(&self, face_id: cosmic_text::fontdb::ID) -> Option<FontFaceSource> {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            self.face_load_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self
                .fail_face_load
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                return None;
            }
            if self
                .fail_only_face_id
                .lock()
                .ok()
                .is_some_and(|g| *g == Some(face_id))
            {
                return None;
            }
        }
        let font_system = self.lock_font_system();
        let face = font_system.db().face(face_id)?;
        match &face.source {
            cosmic_text::fontdb::Source::File(path) => Some(FontFaceSource::File {
                path: path.clone(),
                face_index: face.index,
            }),
            cosmic_text::fontdb::Source::SharedFile(_, data) => Some(FontFaceSource::Shared {
                data: Arc::clone(data),
                face_index: face.index,
                is_mmap: true,
            }),
            cosmic_text::fontdb::Source::Binary(data) => Some(FontFaceSource::Shared {
                data: Arc::clone(data),
                face_index: face.index,
                is_mmap: false,
            }),
        }
    }

    /// Returns `(families, post_script_name, weight, width, slant_code)` for a TTC face
    /// (`face_index > 0`) when a platform font manager rejects non-zero indices.
    pub fn resolve_ttc_match_info(
        &self,
        face_id: cosmic_text::fontdb::ID,
    ) -> Option<(Vec<String>, String, u16, u8, u8)> {
        let fs = self.lock_font_system();
        let f = fs.db().face(face_id)?;
        let families = f.families.iter().map(|(n, _)| n.clone()).collect();
        let slant = match f.style {
            cosmic_text::fontdb::Style::Italic => 1,
            cosmic_text::fontdb::Style::Oblique => 2,
            cosmic_text::fontdb::Style::Normal => 0,
        };
        Some((
            families,
            f.post_script_name.clone(),
            f.weight.0,
            f.stretch.to_number() as u8,
            slant,
        ))
    }

    /// Fault-injection hook: forces [`Self::resolve_face_source`] and [`Self::with_face_bytes`]
    /// to return `None` when `fail` is `true` (test-hooks only).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_fail_face_load(&self, fail: bool) {
        self.fail_face_load
            .store(fail, std::sync::atomic::Ordering::Relaxed);
    }

    /// Fault-injection hook: forces [`Self::resolve_face_source`] to fail only for `id`
    /// (test-hooks only).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_fail_only_face_id(&self, id: Option<cosmic_text::fontdb::ID>) {
        if let Ok(mut g) = self.fail_only_face_id.lock() {
            *g = id;
        }
    }

    /// Returns the number of [`Self::resolve_face_source`] calls recorded on this engine
    /// (test-hooks only).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn face_load_calls(&self) -> u64 {
        self.face_load_calls
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Invokes `f(bytes, face_index)` with the raw font file bytes backing `face_id`
    /// (test-hooks only).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn with_face_bytes<R>(
        &self,
        face_id: cosmic_text::fontdb::ID,
        f: impl FnOnce(&[u8], u32) -> R,
    ) -> Option<R> {
        if self
            .fail_face_load
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let font_system = self.lock_font_system();
        font_system.db().with_face_data(face_id, f)
    }

    /// Returns all loaded `fontdb::ID`s in this engine's font database (test-hooks only).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn all_face_ids(&self) -> Vec<cosmic_text::fontdb::ID> {
        let font_system = self.lock_font_system();
        font_system.db().faces().map(|f| f.id).collect()
    }

    /// Shapes `text` into text-box-local logical glyph positions `(0..w, 0..h)` matching the
    /// exact line-breaking, alignment, and HarfBuzz `x_offset`/`y_offset` math used by
    /// measurement. Returns `false` when zero system fonts are available.
    #[allow(clippy::too_many_arguments)]
    pub fn shape_runs(
        &self,
        text: &str,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        wrap_width: Option<f32>,
        align_width: f32,
        out: &mut ShapedRuns,
    ) -> bool {
        self.shape_runs_params(
            text,
            TextLayoutParams::new(font_size, font_weight, text_align, wrap_width, align_width),
            out,
        )
    }

    /// Shapes `text` with normalized [`TextLayoutParams`] into `out`.
    pub fn shape_runs_params(
        &self,
        text: &str,
        params: TextLayoutParams,
        out: &mut ShapedRuns,
    ) -> bool {
        self.shape_runs_with_family(text, params, "", out)
    }

    /// Shapes `text` with normalized [`TextLayoutParams`] and an optional CSS `font_family`
    /// fallback stack into `out`.
    pub fn shape_runs_with_family(
        &self,
        text: &str,
        params: TextLayoutParams,
        font_family: &str,
        out: &mut ShapedRuns,
    ) -> bool {
        out.clear();
        if text.is_empty() || !self.has_system_fonts() {
            return self.has_system_fonts();
        }
        let mut font_system = self.lock_font_system();
        if font_system.ensure_fonts_for_text(text, font_family) {
            self.sync_loaded_font_count(&font_system);
        }
        let buffer = layout_text_with_family(&mut font_system, text, params, font_family);
        for run in buffer.layout_runs() {
            if run.line_w.is_finite() {
                out.max_line_width = out.max_line_width.max(run.line_w);
            }
            let bottom = run.line_top + run.line_height;
            if bottom.is_finite() {
                out.total_height = out.total_height.max(bottom);
            }
            let align_x_logical =
                line_align_offset_logical(params.text_align, params.align_width, run.line_w);
            for glyph in run.glyphs {
                // `cosmic-text` stores glyph offsets in em units with Y-up sign convention.
                let gx = align_x_logical + glyph.x + glyph.font_size * glyph.x_offset;
                let gy = run.line_y + glyph.y - glyph.font_size * glyph.y_offset;
                if gx.is_finite() && gy.is_finite() && glyph.font_size.is_finite() {
                    out.glyphs.push(ShapedGlyph {
                        font_id: glyph.font_id,
                        glyph_id: glyph.glyph_id,
                        font_size: glyph.font_size,
                        x: gx,
                        y: gy,
                    });
                }
            }
        }
        true
    }
}
