//! Self-contained [`SceneParagraph`] snapshot and deterministic paint-hash computation.

use nativeview_abi::{
    ArenaOffset, ByteLen, ColorRgba, NodeId, NvFontSetting, NvParagraphSpan, NvStrSlice,
    NvTextParagraphView, NvTextRun, Xxh64Hasher,
};
use nativeview_layout::{
    TextHighlightSpan, TextHighlights, paragraph_run_features,
    paragraph_run_variations, paragraph_runs, paragraph_text_str, resolve_inherited_text,
    run_font_family,
};
use nativeview_store::{NodeStore, ResourceId};
use nativeview_tables::font_settings::{Axes, Features, FontSettingKind, FontSettings};
use nativeview_tables::tables::TextAlign;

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
    /// Flat OpenType axis + feature slab referenced by each run's `font_{var,feat}_{off,len}`
    /// (stays empty / zero-capacity when no run sets font settings).
    pub font_settings: Vec<NvFontSetting>,
    /// Active selection and find-in-page highlight spans (`nv.text_highlight`), empty on untouched
    /// paragraphs.
    pub highlights: Vec<TextHighlightSpan>,
    /// Whether this paragraph is painted under a dark color scheme (for default highlight/handle tints).
    pub dark_scheme: bool,
    /// Immutable glyph/layout hash (excluding `highlights` and `dark_scheme`) for `TextBlob` caching.
    pub layout_hash: u64,
    /// Content + styling + focus + highlight hash used as a chunk damage & repaint key.
    pub paint_hash: u64,
}

impl SceneParagraph {
    /// Updates this snapshot in-place from `view`, `span`, and focused node state, reusing existing
    /// `Vec`/`String` capacities so steady-state inline `:hover`/`:focus` updates allocate zero bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn update_from_view(
        &mut self,
        store: &NodeStore,
        owner_para: NodeId,
        view: &NvTextParagraphView,
        span: NvParagraphSpan,
        focused_node: Option<NodeId>,
        root_color_override: Option<(NodeId, ColorRgba)>,
        highlights_res: Option<ResourceId>,
        dark_scheme: bool,
    ) {
        let text = paragraph_text_str(view);
        if self.text.as_str() != text {
            self.text.clear();
            self.text.push_str(text);
        }
        let runs = paragraph_runs(view);
        self.runs.clear();
        self.families.clear();
        self.font_settings.clear();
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
            (run.font_var_off, run.font_var_len) = copy_settings::<Axes>(
                store,
                paragraph_run_variations(view, &src_run),
                run.font_variations,
                &mut self.font_settings,
            );
            (run.font_feat_off, run.font_feat_len) = copy_settings::<Features>(
                store,
                paragraph_run_features(view, &src_run),
                run.font_features,
                &mut self.font_settings,
            );
            self.runs.push(run);
        }
        self.span = span;
        self.focused_run_bits =
            compute_focused_runs(store, owner_para, &self.runs, focused_node, &mut self.focused_run_extra);
        self.highlights.clear();
        self.dark_scheme = dark_scheme;
        copy_highlights(store, highlights_res, &mut self.highlights);
        self.rehash();
    }

    /// Populates a single-run snapshot directly from plain `TextContent` style + `TextHighlight`
    /// rows when a node carries highlights without a compiled `ParagraphStore` entry.
    #[allow(clippy::too_many_arguments)]
    pub fn update_from_plain_text(
        &mut self,
        store: &NodeStore,
        owner_para: NodeId,
        text: &str,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        color: ColorRgba,
        dark_scheme: bool,
        highlights_res: Option<ResourceId>,
    ) {
        if self.text.as_str() != text {
            self.text.clear();
            self.text.push_str(text);
        }
        self.families.clear();
        self.font_settings.clear();
        self.runs.clear();
        let run = NvTextRun {
            text_off: ArenaOffset::ZERO,
            text_len: ByteLen(text.len() as u32),
            node_id: owner_para,
            color: color.to_u32(),
            font_size,
            font_weight,
            line_height_unit: nativeview_abi::NV_LINE_HEIGHT_AUTO,
            ..NvTextRun::default()
        };
        self.runs.push(run);
        let inherited = resolve_inherited_text(store, owner_para, Default::default());
        self.span = NvParagraphSpan {
            owner_node_id: owner_para,
            text_off: ArenaOffset::ZERO,
            text_len: ByteLen(text.len() as u32),
            full_text_off: ArenaOffset::ZERO,
            full_text_len: ByteLen(text.len() as u32),
            run_off: nativeview_abi::ParagraphRunIndex::ZERO,
            run_len: nativeview_abi::ParagraphRunCount(1),
            max_lines: inherited.max_lines,
            text_align: text_align as u8,
            white_space: inherited.white_space as u8,
            word_break: inherited.word_break as u8,
            overflow_wrap: inherited.overflow_wrap as u8,
            base_direction: nativeview_abi::NV_BASE_DIR_AUTO,
            flags: nativeview_abi::NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
            text_wrap: inherited.text_wrap as u8,
            _reserved: 0,
        };
        self.focused_run_bits = 0;
        self.focused_run_extra.clear();
        self.highlights.clear();
        self.dark_scheme = dark_scheme;
        copy_highlights(store, highlights_res, &mut self.highlights);
        self.rehash();
    }

    #[inline]
    fn rehash(&mut self) {
        (self.layout_hash, self.paint_hash) = compute_scene_paragraph_hashes(
            &self.text,
            &self.families,
            &self.runs,
            &self.span,
            self.focused_run_bits,
            &self.focused_run_extra,
            &self.font_settings,
            &self.highlights,
            self.dark_scheme,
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
            text_wrap: self.span.text_wrap,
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
            font_settings: nativeview_abi::slab_ptr(&self.font_settings),
            font_setting_count: self.font_settings.len() as u32,
            _pad: 0,
        }
    }

    /// The OpenType variation axes of run `run_idx` (empty slice when none).
    #[inline]
    pub fn run_variations(&self, run_idx: usize) -> &[NvFontSetting] {
        self.runs.get(run_idx).map_or(&[], |r| self.settings(r.font_var_off, r.font_var_len))
    }

    /// The OpenType features of run `run_idx` (empty slice when none).
    #[inline]
    pub fn run_features(&self, run_idx: usize) -> &[NvFontSetting] {
        self.runs.get(run_idx).map_or(&[], |r| self.settings(r.font_feat_off, r.font_feat_len))
    }

    #[inline]
    fn settings(&self, off: u16, len: u16) -> &[NvFontSetting] {
        let start = usize::from(off);
        self.font_settings.get(start..start + usize::from(len)).unwrap_or(&[])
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
pub(crate) fn compute_scene_paragraph_hashes(
    text: &str,
    families: &str,
    runs: &[NvTextRun],
    span: &NvParagraphSpan,
    focused_run_bits: u128,
    focused_run_extra: &[u32],
    font_settings: &[NvFontSetting],
    highlights: &[TextHighlightSpan],
    dark_scheme: bool,
) -> (u64, u64) {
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
        span.text_wrap,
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
            r.text_decoration_style,
            r.text_decoration_set,
            r.run_flags.raw(),
        ]);
        h.update_u32(r.text_decoration_color);
        h.update_u32(r.text_decoration_thickness.to_bits());
        h.update_u32(r.text_underline_offset.to_bits());
        h.update_u32(r.baseline_shift.to_bits());
        h.update(&r.font_var_off.to_le_bytes());
        h.update(&r.font_var_len.to_le_bytes());
        h.update(&r.font_feat_off.to_le_bytes());
        h.update(&r.font_feat_len.to_le_bytes());
    }
    for st in font_settings {
        h.update_u32(st.tag);
        h.update_u32(st.value.to_bits());
    }
    let layout_hash = h.digest();
    h.update(&[u8::from(dark_scheme)]);
    h.update_u32(highlights.len() as u32);
    for hl in highlights {
        h.update_u32(hl.start_byte);
        h.update_u32(hl.end_byte);
        h.update(&[hl.kind as u8, hl.flags]);
        h.update_u32(hl.color);
    }
    (layout_hash, h.digest())
}

fn copy_highlights(
    store: &NodeStore,
    highlights_res: Option<ResourceId>,
    out: &mut Vec<TextHighlightSpan>,
) {
    let Some(res) = highlights_res.filter(|r| !r.is_none()) else {
        return;
    };
    if let Some(view) = store.resource::<TextHighlights>(res) {
        out.extend(view.iter());
    }
}

/// Appends `run`'s settings to `slab`: the paragraph view's slice when it has one, else the
/// resource `id` from `store` (views built without a settings slab). Returns `(off, len)`.
fn copy_settings<K: FontSettingKind>(
    store: &NodeStore,
    from_view: &[NvFontSetting],
    id: u32,
    slab: &mut Vec<NvFontSetting>,
) -> (u16, u16) {
    let start = slab.len();
    if !from_view.is_empty() {
        slab.extend_from_slice(from_view);
    } else if let Some(view) = store.resource::<FontSettings<K>>(ResourceId(id)).filter(|_| id != 0) {
        slab.extend(view.iter().map(|s| NvFontSetting {
            tag: s.tag.to_be_u32(),
            value: f32::from_bits(K::to_word(s.value)),
        }));
    }
    let len = slab.len() - start;
    match (u16::try_from(start), u16::try_from(len)) {
        (Ok(off), Ok(len)) if len > 0 => (off, len),
        _ => {
            slab.truncate(start);
            (0, 0)
        }
    }
}
