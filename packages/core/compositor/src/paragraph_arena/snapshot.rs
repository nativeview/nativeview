//! Self-contained [`SceneParagraph`] snapshot and deterministic paint-hash computation.

use nativeview_abi::{
    ArenaOffset, ByteLen, ColorRgba, NodeId, NvParagraphSpan, NvStrSlice, NvTextParagraphView,
    NvTextRun, Xxh64Hasher,
};
use nativeview_layout::{
    paragraph_run_variations, paragraph_runs, paragraph_text_str, run_font_family,
};
use nativeview_store::{NodeStore, ResourceId};
use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};

use super::compute_focused_runs;

/// Self-contained snapshot of a compiled multi-run (or richly styled) paragraph owned by
/// [`crate::chunks::ChunkArenas`] so `CompositorScene` replays without borrowing `&NodeStore`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SceneParagraph {
    /// Styled inline text runs referencing slices of `self.text` and `self.families`.
    pub runs: Vec<NvTextRun>,
    /// Concatenated UTF-8 paragraph text shared by all runs.
    pub text: String,
    /// Concatenated font-family names referenced by `NvTextRun::font_family_off/len`.
    pub families: String,
    /// Paragraph-level layout and wrapping span metadata.
    pub span: NvParagraphSpan,
    /// Bitmask of runs (`bit i = run i` for `i < 128`) belonging to the currently focused inline
    /// node (e.g. a keyboard-focused inline `Link`).
    pub focused_run_bits: u128,
    /// Sorted run indices `>= 128` belonging to the currently focused inline node (stays empty /
    /// zero-capacity for normal `< 128`-run paragraphs).
    pub focused_run_extra: Vec<u32>,
    /// Flat OpenType variable-font axis payload referenced by `run_variations` (stays empty /
    /// zero-capacity when no run sets `Typography::font_variations`).
    pub variations: Vec<FontVariationAxis>,
    /// Per-run `(start, len)` slices into `variations` (empty when no run has variations).
    pub run_variations: Vec<(u32, u16)>,
    /// Content + styling + focus hash used as a fast Skia `TextBlob` / software-paint cache key.
    pub paint_hash: u64,
}

impl SceneParagraph {
    /// Updates this snapshot in-place from `view`, `span`, and focused node state, reusing existing
    /// `Vec`/`String` capacities so steady-state inline `:hover`/`:focus` updates allocate zero bytes.
    pub fn update_from_view(
        &mut self,
        store: &NodeStore,
        owner_para: NodeId,
        view: &NvTextParagraphView,
        span: NvParagraphSpan,
        focused_node: Option<NodeId>,
        root_color_override: Option<(NodeId, ColorRgba)>,
    ) {
        let text = paragraph_text_str(view);
        if self.text.as_str() != text {
            self.text.clear();
            self.text.push_str(text);
        }
        let runs = paragraph_runs(view);
        self.runs.clear();
        self.families.clear();
        self.variations.clear();
        self.run_variations.clear();
        for &src_run in runs {
            let mut run = src_run;
            if let Some((root_id, color)) = root_color_override
                && run.node_id == root_id
            {
                run.color = color.to_u32();
            }
            if run.font_family_len.raw() > 0 {
                let fam = run_font_family(view, &src_run);
                if fam.is_empty() {
                    run.font_family_off = ArenaOffset::ZERO;
                    run.font_family_len = ByteLen::ZERO;
                } else {
                    let off = self.families.len() as u32;
                    self.families.push_str(fam);
                    run.font_family_off = ArenaOffset(off);
                    run.font_family_len = ByteLen(fam.len() as u32);
                }
            } else {
                run.font_family_off = ArenaOffset::ZERO;
                run.font_family_len = ByteLen::ZERO;
            }
            let view_axes = paragraph_run_variations(view, &src_run);
            if !view_axes.is_empty() {
                if self.run_variations.is_empty() {
                    self.run_variations.resize(self.runs.len(), (0, 0));
                }
                let start = u32::try_from(self.variations.len()).unwrap_or(u32::MAX);
                let mut len = 0u16;
                for ax in view_axes.iter().take(usize::from(u16::MAX)) {
                    if let Some(tag) = FontAxisTag::from_be_u32(ax.tag)
                        && let Some(axis) = FontVariationAxis::new(tag, ax.value)
                    {
                        self.variations.push(axis);
                        len = len.saturating_add(1);
                    }
                }
                self.run_variations.push((start, len));
            } else {
                let fv_id = ResourceId(run.font_variations);
                if !fv_id.is_none()
                    && let Some(fv) = store.resource::<FontVariations>(fv_id)
                    && !fv.is_empty()
                {
                    if self.run_variations.is_empty() {
                        self.run_variations.resize(self.runs.len(), (0, 0));
                    }
                    let start = u32::try_from(self.variations.len()).unwrap_or(u32::MAX);
                    let len = fv.len().min(usize::from(u16::MAX)) as u16;
                    self.variations.extend(fv.iter().take(usize::from(len)));
                    self.run_variations.push((start, len));
                } else if !self.run_variations.is_empty() {
                    self.run_variations.push((0, 0));
                }
            }
            self.runs.push(run);
        }
        self.span = span;
        self.focused_run_bits =
            compute_focused_runs(store, owner_para, &self.runs, focused_node, &mut self.focused_run_extra);
        self.paint_hash = compute_scene_paragraph_hash(
            &self.text,
            &self.families,
            &self.runs,
            &self.span,
            self.focused_run_bits,
            &self.focused_run_extra,
            &self.variations,
            &self.run_variations,
        );
    }

    /// Borrows a zero-copy [`NvTextParagraphView`] backed by this snapshot's buffers.
    #[inline]
    pub fn as_view(&self) -> NvTextParagraphView {
        NvTextParagraphView {
            max_lines: self.span.max_lines,
            run_count: self.runs.len() as u32,
            text_align: self.span.text_align,
            white_space: self.span.white_space,
            word_break: self.span.word_break,
            overflow_wrap: self.span.overflow_wrap,
            base_direction: self.span.base_direction,
            flags: self.span.flags,
            _reserved: 0,
            text: NvStrSlice {
                ptr: nativeview_abi::slab_ptr(self.text.as_bytes()),
                len: self.text.len(),
            },
            font_families_slab: NvStrSlice {
                ptr: nativeview_abi::slab_ptr(self.families.as_bytes()),
                len: self.families.len(),
            },
            runs: nativeview_abi::slab_ptr(&self.runs),
            variations: core::ptr::null(),
            variation_count: 0,
            _var_pad: 0,
        }
    }

    /// Returns the resolved OpenType variation axes for `run_idx` (empty slice when none).
    #[inline]
    pub fn run_variations(&self, run_idx: usize) -> &[FontVariationAxis] {
        let Some(&(start, len)) = self.run_variations.get(run_idx) else {
            return &[];
        };
        let s = start as usize;
        let e = s.saturating_add(len as usize);
        self.variations.get(s..e).unwrap_or(&[])
    }

    /// Returns `true` if the inline text run at `run_idx` currently has keyboard focus.
    #[inline]
    pub fn is_run_focused(&self, run_idx: usize) -> bool {
        if run_idx < 128 {
            ((self.focused_run_bits >> run_idx) & 1) != 0
        } else {
            self.focused_run_extra.binary_search(&(run_idx as u32)).is_ok()
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_scene_paragraph_hash(
    text: &str,
    families: &str,
    runs: &[NvTextRun],
    span: &NvParagraphSpan,
    focused_run_bits: u128,
    focused_run_extra: &[u32],
    variations: &[FontVariationAxis],
    run_variations: &[(u32, u16)],
) -> u64 {
    let mut h = Xxh64Hasher::new(0x5041_5241);
    h.update(text.as_bytes());
    h.update(&[0xFF]);
    h.update(families.as_bytes());
    h.update(&[0xFE]);
    h.update_u32(span.max_lines);
    h.update(&[
        span.text_align,
        span.white_space,
        span.word_break,
        span.overflow_wrap,
        span.base_direction,
        span.flags,
    ]);
    h.update(&focused_run_bits.to_le_bytes());
    h.update_u32(focused_run_extra.len() as u32);
    for &extra in focused_run_extra {
        h.update_u32(extra);
    }
    for r in runs {
        h.update_u32(r.text_off.raw());
        h.update_u32(r.text_len.raw());
        h.update_u32(r.color);
        h.update_u32(r.background);
        h.update_u32(r.font_size.to_bits());
        h.update_u32(r.letter_spacing.to_bits());
        h.update_u32(r.line_height.to_bits());
        h.update_u32(r.font_family_off.raw());
        h.update_u32(r.font_family_len.raw());
        h.update(&r.font_weight.to_le_bytes());
        h.update(&[
            r.line_height_unit,
            r.font_style,
            r.text_decoration,
            r.vertical_align,
            r.run_flags.raw(),
        ]);
    }
    if !variations.is_empty() {
        h.update_u32(run_variations.len() as u32);
        for &(s, l) in run_variations {
            h.update_u32(s);
            h.update(&l.to_le_bytes());
        }
        for ax in variations {
            h.update_u32(ax.tag.to_be_u32());
            h.update_u32(ax.value.to_bits());
        }
    }
    h.digest()
}
