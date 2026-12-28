//! Grapheme-cluster-safe (UAX #29) boundary snapping, word segmentation, and line stepping
//! helpers for [`super::SelectionController`] backed by `nativeview_engine::editing`.

use nativeview_engine::editing::{
    clamp_grapheme_boundary, grapheme_count, grapheme_prefix, next_grapheme_boundary,
    next_word_end, prev_grapheme_boundary, prev_word_start, word_bounds_at as uax_word_bounds_at,
};

pub(crate) fn snap_char_boundary(s: &str, byte_offset: usize) -> usize {
    clamp_grapheme_boundary(s, byte_offset)
}

pub(crate) fn word_bounds_at(s: &str, byte_offset: usize) -> (usize, usize) {
    uax_word_bounds_at(s, byte_offset)
}

pub(crate) fn step_offset_plain(
    s: &str,
    offset: usize,
    delta: isize,
    word_mod: bool,
    line_mod: bool,
) -> usize {
    let cur = snap_char_boundary(s, offset);
    if line_mod {
        return if delta < 0 {
            s[..cur].rfind('\n').map_or(0, |i| i + 1)
        } else {
            s[cur..].find('\n').map_or(s.len(), |r| cur + r)
        };
    }
    if word_mod {
        return if delta < 0 {
            prev_word_start(s, cur)
        } else {
            next_word_end(s, cur)
        };
    }
    let mut pos = cur;
    let steps = delta.unsigned_abs();
    if delta < 0 {
        for _ in 0..steps {
            pos = prev_grapheme_boundary(s, pos);
        }
    } else {
        for _ in 0..steps {
            pos = next_grapheme_boundary(s, pos);
        }
    }
    pos
}

pub(crate) fn step_line_plain(s: &str, offset: usize, delta: isize) -> Option<usize> {
    let cur = snap_char_boundary(s, offset);
    let line_start = s[..cur].rfind('\n').map_or(0, |i| i + 1);
    let col = grapheme_count(&s[line_start..cur]);
    if delta < 0 {
        if line_start == 0 {
            return None;
        }
        let prev_end = line_start - 1;
        let prev_start = s[..prev_end].rfind('\n').map_or(0, |i| i + 1);
        Some(prev_start + nth_grapheme_byte(&s[prev_start..prev_end], col))
    } else {
        let rel_nl = s[cur..].find('\n')?;
        let next_start = cur + rel_nl + 1;
        let next_end = s[next_start..]
            .find('\n')
            .map_or(s.len(), |r| next_start + r);
        Some(next_start + nth_grapheme_byte(&s[next_start..next_end], col))
    }
}

pub(crate) fn nth_grapheme_byte(s: &str, n: usize) -> usize {
    grapheme_prefix(s, n).len()
}

#[cfg(feature = "overlays")]
impl super::controller::SelectionController {
    /// Publishes combined selection and optional [`super::find_in_page::FindInPageController`]
    /// highlight spans onto registered live `NodeStore` nodes via
    /// [`nativeview_layout::TextHighlight`], clearing nodes that no longer have highlights.
    pub fn sync_highlights(
        &mut self,
        tx: &mut nativeview_store::Transaction<'_>,
        find: Option<&super::find_in_page::FindInPageController>,
        dark_mode: bool,
    ) {
        use nativeview_layout::TextHighlightSpan;
        use nativeview_tables::tables::Visual;

        let first_sel_para = self.range().and_then(|r| {
            (r.start.paragraph..=r.end.paragraph).find(|&i| self.paragraph_byte_range(i).is_some())
        });
        let last_sel_para = self.range().and_then(|r| {
            (r.start.paragraph..=r.end.paragraph)
                .rev()
                .find(|&i| self.paragraph_byte_range(i).is_some())
        });
        let active_find = find
            .filter(|f| f.is_open())
            .and_then(super::find_in_page::FindInPageController::active_match);

        let mut next_highlighted = std::mem::take(&mut self.next_highlighted_scratch);
        next_highlighted.clear();
        if next_highlighted.capacity() < self.last_highlighted_nodes.len() {
            next_highlighted.reserve(self.last_highlighted_nodes.len());
        }
        let mut spans = std::mem::take(&mut self.spans_scratch);
        for (idx, p) in self.paragraphs.iter().enumerate() {
            let Some(node_id) = p.node_id else {
                continue;
            };
            if !tx.store().is_live(node_id) {
                continue;
            }
            // Resolve per-paragraph effective polarity so a Light child inside a Dark root overrides cleanly.
            let mut para_dark = dark_mode;
            let mut cur_id = Some(node_id);
            while let Some(nid) = cur_id {
                if let Some(v) = tx.store().try_row::<nativeview_tables::tables::Visual>(nid) {
                    match v.color_scheme() {
                        nativeview_tables::tables::ColorSchemeHint::Dark => {
                            para_dark = true;
                            break;
                        }
                        nativeview_tables::tables::ColorSchemeHint::Light => {
                            para_dark = false;
                            break;
                        }
                        nativeview_tables::tables::ColorSchemeHint::Auto => {}
                    }
                }
                cur_id = tx.store().parent(nid);
            }
            spans.clear();
            if let Some(f) = find.filter(|f| f.is_open()) {
                for &m in f.matches_for_paragraph(idx) {
                    let is_active = active_find == Some(m);
                    spans.push(TextHighlightSpan::find_match(
                        m.start_byte as u32,
                        m.end_byte as u32,
                        is_active,
                        para_dark,
                    ));
                }
            }
            if let Some((s, e)) = self.paragraph_byte_range(idx) {
                let show_start = self.show_touch_handles && first_sel_para == Some(idx);
                let show_end = self.show_touch_handles && last_sel_para == Some(idx);
                spans.push(TextHighlightSpan::selection(
                    s as u32, e as u32, show_start, show_end, para_dark,
                ));
            }
            if spans.is_empty() {
                if tx
                    .store()
                    .try_row::<Visual>(node_id)
                    .is_some_and(|v| !v.text_highlights().is_none())
                {
                    tx.edit::<Visual>(node_id).text_highlights(None);
                }
            } else {
                tx.set_resource_with(node_id, Visual::TEXT_HIGHLIGHTS, |out| {
                    if spans.len() > nativeview_layout::MAX_TEXT_HIGHLIGHT_SPANS {
                        return false;
                    }
                    out.reserve(1 + spans.len() * 4);
                    out.push(spans.len() as u32);
                    for span in &spans {
                        out.push(span.start_byte);
                        out.push(span.end_byte);
                        out.push(u32::from(span.kind as u8) | (u32::from(span.flags) << 8));
                        out.push(span.color);
                    }
                    true
                });
                next_highlighted.push(node_id);
            }
        }
        self.spans_scratch = spans;
        for old_node in self.last_highlighted_nodes.drain(..) {
            if !next_highlighted.contains(&old_node)
                && tx.store().is_live(old_node)
                && tx
                    .store()
                    .try_row::<Visual>(old_node)
                    .is_some_and(|v| !v.text_highlights().is_none())
            {
                tx.edit::<Visual>(old_node).text_highlights(None);
            }
        }
        std::mem::swap(&mut self.last_highlighted_nodes, &mut next_highlighted);
        self.next_highlighted_scratch = next_highlighted;
    }

    /// Extended keyboard movement using a shaped [`nativeview_layout::TextLayout`] for wrapped
    /// visual lines.
    pub fn extend_by_key_with_layout(
        &mut self,
        key: &str,
        shift: bool,
        word_mod: bool,
        line_mod: bool,
        layout_for: impl Fn(usize) -> Option<nativeview_layout::TextLayout>,
    ) -> bool {
        if !shift {
            return false;
        }
        if matches!(key, "ArrowUp" | "ArrowDown")
            && let Some(focus) = self.focus
            && let Some(p) = self.paragraphs.get(focus.paragraph)
            && let Some(tl) = layout_for(focus.paragraph)
        {
            let cur_line = tl.line_at(focus.byte_offset);
            let delta = if key == "ArrowUp" { -1isize } else { 1isize };
            let can_step_inside =
                (delta < 0 && cur_line > 0) || (delta > 0 && cur_line + 1 < tl.lines.len());
            if can_step_inside {
                let off = nativeview_layout::step_selection_offset(
                    &p.text,
                    Some(&tl),
                    focus.byte_offset,
                    delta,
                    nativeview_layout::SelectionMoveUnit::Line,
                );
                self.anchor = Some(self.anchor.unwrap_or(focus));
                self.focus = Some(
                    self.clamp_point(super::controller::SelectionPoint::new(focus.paragraph, off)),
                );
                return true;
            }
        }
        self.extend_by_key(key, shift, word_mod, line_mod)
    }
}
