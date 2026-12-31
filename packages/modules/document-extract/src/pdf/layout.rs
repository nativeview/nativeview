//! Visual line assembly, multi-column reading order, inter-word spacing, and line-end
//! de-hyphenation for positioned PDF glyphs.

use super::interpreter::PlacedGlyph;

#[derive(Debug, Clone)]
struct WordBox {
    x0: f64,
    x1: f64,
    y: f64,
    font_size: f64,
    text: String,
    first_order: usize,
}

#[derive(Debug, Clone)]
struct Row {
    y: f64,
    x0: f64,
    x1: f64,
    font_size: f64,
    first_order: usize,
    words: Vec<WordBox>,
}

impl Row {
    fn from_words(words: Vec<WordBox>) -> Option<Self> {
        if words.is_empty() {
            return None;
        }
        let mut x0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y_sum = 0.0;
        let mut fs_max = 1.0f64;
        let mut first_order = usize::MAX;
        for w in &words {
            x0 = x0.min(w.x0);
            x1 = x1.max(w.x1);
            y_sum += w.y;
            fs_max = fs_max.max(w.font_size);
            first_order = first_order.min(w.first_order);
        }
        Some(Self {
            y: y_sum / (words.len() as f64),
            x0,
            x1,
            font_size: fs_max,
            first_order,
            words,
        })
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for (i, w) in self.words.iter().enumerate() {
            if i > 0 && !out.ends_with([' ', '\t', '\n']) && !w.text.starts_with([' ', '\t', '\n']) {
                out.push(' ');
            }
            out.push_str(&w.text);
        }
        out
    }

    /// Splits this row at vertical cut `split_x` when no word box crosses `[split_x - half_gap,
    /// split_x + half_gap]` and at least one word sits on each side.
    fn split_at(&self, split_x: f64, half_gap: f64) -> Option<(Self, Self)> {
        let mut left = Vec::new();
        let mut right = Vec::new();
        for w in &self.words {
            if w.x1 <= split_x - half_gap {
                left.push(w.clone());
            } else if w.x0 >= split_x + half_gap {
                right.push(w.clone());
            } else {
                return None;
            }
        }
        if left.is_empty() || right.is_empty() {
            return None;
        }
        Some((Self::from_words(left)?, Self::from_words(right)?))
    }
}

/// Converts positioned glyphs from a single page into readable UTF-8 text in reading order.
pub(crate) fn assemble_page_text(mut glyphs: Vec<PlacedGlyph>) -> String {
    if glyphs.is_empty() {
        return String::new();
    }

    // 1. Sort glyphs roughly top-to-bottom, preserving run and stream order on identical baselines
    //    so two runs emitted at the exact same `(x, y)` (e.g. `T*` with `TL = 0`) never interleave.
    glyphs.sort_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then_with(|| a.run_id.cmp(&b.run_id))
            .then_with(|| a.x0.total_cmp(&b.x0))
            .then_with(|| a.order.cmp(&b.order))
    });

    // 2. Group into horizontal visual rows (tolerating superscripts/subscripts like footnote
    //    markers while splitting distinct runs whose x-extents overlap on the same baseline).
    let mut glyph_rows: Vec<Vec<PlacedGlyph>> = Vec::new();
    for g in glyphs {
        let same_row = glyph_rows.last().is_some_and(|last_row| {
            let (row_y, row_fs) = row_baseline(last_row);
            let tol = row_fs.max(g.font_size) * 0.55;
            if (g.y - row_y).abs() > tol {
                return false;
            }
            let overlaps_other_run = last_row.iter().any(|prev| {
                prev.run_id != g.run_id
                    && prev.text != g.text
                    && (prev.y - g.y).abs() < 0.5
                    && g.x0 < prev.x1 - prev.font_size * 0.25
                    && g.x1 > prev.x0 + prev.font_size * 0.25
            });
            !overlaps_other_run
        });
        if same_row {
            if let Some(last_row) = glyph_rows.last_mut() {
                last_row.push(g);
            }
        } else {
            glyph_rows.push(vec![g]);
        }
    }

    // 3. Build word-level boxes per visual row so column gutters can be detected accurately even
    //    when left and right columns sit only 1.0–1.8× font-size apart.
    let mut rows: Vec<Row> = Vec::with_capacity(glyph_rows.len());
    for mut g_row in glyph_rows {
        g_row.sort_by(|a, b| {
            a.x0.total_cmp(&b.x0)
                .then_with(|| a.order.cmp(&b.order))
        });
        let deduped = deduplicate_overprints(g_row);
        let words = build_row_words(&deduped);
        if let Some(row) = Row::from_words(words) {
            rows.push(row);
        }
    }

    if rows.is_empty() {
        return String::new();
    }

    // 4. Detect multi-column bands directly from aligned vertical whitespace gutters across rows,
    //    splitting two-column rows at the gutter while keeping full-width titles/headers/footers
    //    in natural top-to-bottom band order.
    let ordered = order_columns(rows, 0);

    // 5. Join lines within each visual block, preserving paragraph breaks and rejoining line-end
    //    hyphenated words cleanly.
    join_rows(&ordered)
}

fn row_baseline(row: &[PlacedGlyph]) -> (f64, f64) {
    let mut best_y = row[0].y;
    let mut best_fs = row[0].font_size;
    for g in row {
        if g.font_size > best_fs + 0.5 {
            best_fs = g.font_size;
            best_y = g.y;
        }
    }
    (best_y, best_fs.max(4.0))
}

fn deduplicate_overprints(row: Vec<PlacedGlyph>) -> Vec<PlacedGlyph> {
    let mut out: Vec<PlacedGlyph> = Vec::with_capacity(row.len());
    for g in row {
        let is_dup = out.last().is_some_and(|prev| {
            prev.text == g.text
                && (g.x0 - prev.x0).abs() < prev.font_size * 0.15
                && (g.y - prev.y).abs() < prev.font_size * 0.15
        });
        if !is_dup {
            out.push(g);
        }
    }
    out
}

fn build_row_words(row: &[PlacedGlyph]) -> Vec<WordBox> {
    let mut words: Vec<WordBox> = Vec::new();
    let mut cur_text = String::new();
    let mut cur_x0 = f64::INFINITY;
    let mut cur_x1 = f64::NEG_INFINITY;
    let mut cur_y_sum = 0.0;
    let mut cur_count = 0usize;
    let mut cur_fs = 1.0f64;
    let mut cur_order = usize::MAX;
    let mut prev: Option<&PlacedGlyph> = None;

    let flush = |words: &mut Vec<WordBox>,
                 text: &mut String,
                 x0: &mut f64,
                 x1: &mut f64,
                 y_sum: &mut f64,
                 count: &mut usize,
                 fs: &mut f64,
                 order: &mut usize| {
        let trimmed = text.trim();
        if !trimmed.is_empty() && *count > 0 {
            words.push(WordBox {
                x0: *x0,
                x1: *x1,
                y: *y_sum / (*count as f64),
                font_size: *fs,
                text: trimmed.to_owned(),
                first_order: *order,
            });
        }
        text.clear();
        *x0 = f64::INFINITY;
        *x1 = f64::NEG_INFINITY;
        *y_sum = 0.0;
        *count = 0;
        *fs = 1.0;
        *order = usize::MAX;
    };

    for g in row {
        // Explicit whitespace glyph closes the current word.
        if g.text.trim().is_empty() {
            flush(
                &mut words,
                &mut cur_text,
                &mut cur_x0,
                &mut cur_x1,
                &mut cur_y_sum,
                &mut cur_count,
                &mut cur_fs,
                &mut cur_order,
            );
            prev = Some(g);
            continue;
        }

        if let Some(p) = prev {
            let ref_fs = p.font_size.min(g.font_size).max(4.0);
            let gap = g.x0 - p.x1;
            if gap > ref_fs * 0.16 {
                flush(
                    &mut words,
                    &mut cur_text,
                    &mut cur_x0,
                    &mut cur_x1,
                    &mut cur_y_sum,
                    &mut cur_count,
                    &mut cur_fs,
                    &mut cur_order,
                );
            }
        }

        // Split leading/trailing whitespace attached to multi-character glyph runs.
        let starts_ws = g.text.starts_with(char::is_whitespace);
        let ends_ws = g.text.ends_with(char::is_whitespace);
        if starts_ws {
            flush(
                &mut words,
                &mut cur_text,
                &mut cur_x0,
                &mut cur_x1,
                &mut cur_y_sum,
                &mut cur_count,
                &mut cur_fs,
                &mut cur_order,
            );
        }

        cur_x0 = cur_x0.min(g.x0);
        cur_x1 = cur_x1.max(g.x1);
        cur_y_sum += g.y;
        cur_count += 1;
        cur_fs = cur_fs.max(g.font_size);
        cur_order = cur_order.min(g.order);
        cur_text.push_str(g.text.trim());

        if ends_ws {
            flush(
                &mut words,
                &mut cur_text,
                &mut cur_x0,
                &mut cur_x1,
                &mut cur_y_sum,
                &mut cur_count,
                &mut cur_fs,
                &mut cur_order,
            );
        }
        prev = Some(g);
    }

    flush(
        &mut words,
        &mut cur_text,
        &mut cur_x0,
        &mut cur_x1,
        &mut cur_y_sum,
        &mut cur_count,
        &mut cur_fs,
        &mut cur_order,
    );
    words
}

/// Detects a vertical column gutter splitting the page into left and right columns (while keeping
/// full-width headers, titles, and footers in vertical band order) and recursively orders each
/// side top-to-bottom.
fn order_columns(mut rows: Vec<Row>, depth: u32) -> Vec<Row> {
    if rows.len() < 4 || depth >= 2 {
        return sort_rows(rows);
    }

    let min_x = rows.iter().map(|r| r.x0).fold(f64::INFINITY, f64::min);
    let max_x = rows.iter().map(|r| r.x1).fold(f64::NEG_INFINITY, f64::max);
    let span_w = max_x - min_x;
    if !span_w.is_finite() || span_w < 140.0 {
        return sort_rows(rows);
    }

    let Some((split_x, half_gap)) = find_column_gutter(&rows, min_x, max_x) else {
        return sort_rows(rows);
    };

    rows.sort_by(|a, b| a.y.total_cmp(&b.y).then_with(|| a.x0.total_cmp(&b.x0)));

    let mut result = Vec::with_capacity(rows.len());
    let mut band_left: Vec<Row> = Vec::new();
    let mut band_right: Vec<Row> = Vec::new();

    let flush_band = |left: &mut Vec<Row>,
                      right: &mut Vec<Row>,
                      out: &mut Vec<Row>,
                      next_depth: u32| {
        if left.is_empty() && right.is_empty() {
            return;
        }
        if !left.is_empty() && !right.is_empty() {
            out.extend(order_columns(std::mem::take(left), next_depth));
            out.extend(order_columns(std::mem::take(right), next_depth));
        } else {
            out.extend(sort_rows(std::mem::take(left)));
            out.extend(sort_rows(std::mem::take(right)));
        }
    };

    for row in rows {
        if row.x1 <= split_x - half_gap {
            band_left.push(row);
        } else if row.x0 >= split_x + half_gap {
            band_right.push(row);
        } else if let Some((left_part, right_part)) = row.split_at(split_x, half_gap) {
            band_left.push(left_part);
            band_right.push(right_part);
        } else {
            // Row genuinely spans across the column gutter (title, header, wide rule, footer).
            flush_band(&mut band_left, &mut band_right, &mut result, depth + 1);
            result.push(row);
        }
    }
    flush_band(&mut band_left, &mut band_right, &mut result, depth + 1);

    result
}

fn sort_rows(mut rows: Vec<Row>) -> Vec<Row> {
    rows.sort_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then_with(|| a.x0.total_cmp(&b.x0))
            .then_with(|| a.first_order.cmp(&b.first_order))
    });
    rows
}

/// Scans candidate vertical cut positions across the middle 25%..75% of the page width looking for
/// a consistent multi-row whitespace channel separating left and right columns.
fn find_column_gutter(rows: &[Row], min_x: f64, max_x: f64) -> Option<(f64, f64)> {
    let span_w = max_x - min_x;
    let lo = min_x + span_w * 0.25;
    let hi = min_x + span_w * 0.75;
    let median_fs = median_font_size(rows);
    // Require at least a 0.9× font-size clear channel (half-gap on each side of `split_x`),
    // wider than normal inter-word spacing (~0.25–0.5× font-size) yet narrow enough to catch
    // tight academic/journal two-column gutters (~10–15 pt on 9–10 pt body text).
    let half_gap = (median_fs * 0.48).max(4.5);
    let steps = 80usize;

    let mut best: Option<(f64, usize)> = None;
    for i in 0..=steps {
        let candidate = lo + (hi - lo) * (i as f64 / steps as f64);
        let mut split_rows = 0usize;
        let mut left_only = 0usize;
        let mut right_only = 0usize;
        let mut cross_rows = 0usize;
        let mut max_run_split = 0usize;
        let mut cur_run_split = 0usize;

        for r in rows {
            let mut has_left = false;
            let mut has_right = false;
            let mut crosses = false;
            for w in &r.words {
                if w.x1 <= candidate - half_gap {
                    has_left = true;
                } else if w.x0 >= candidate + half_gap {
                    has_right = true;
                } else {
                    crosses = true;
                    break;
                }
            }
            if crosses {
                cross_rows += 1;
                cur_run_split = 0;
            } else if has_left && has_right {
                split_rows += 1;
                cur_run_split += 1;
                max_run_split = max_run_split.max(cur_run_split);
            } else if has_left {
                left_only += 1;
                cur_run_split += 1;
            } else if has_right {
                right_only += 1;
                cur_run_split += 1;
            }
        }

        // Also allow pages where left and right columns are slightly vertically staggered
        // (separate rows with left_only / right_only overlapping vertically).
        let side_rows = split_rows + left_only.min(right_only);
        let col_rows = split_rows + left_only + right_only;
        let strong_column = (split_rows >= 3 && max_run_split >= 3)
            || (side_rows >= 3 && cross_rows <= 4 && col_rows >= cross_rows * 2)
            || (split_rows >= 2 && cross_rows <= 2 && rows.len() <= 12);

        if !strong_column || col_rows <= cross_rows {
            continue;
        }

        let score = split_rows * 1000 + side_rows * 200 + max_run_split * 50
            + col_rows.saturating_sub(cross_rows * 5);
        if best.is_none_or(|(_, best_score)| score > best_score) {
            best = Some((candidate, score));
        }
    }

    best.map(|(x, _)| (x, half_gap))
}

fn median_font_size(rows: &[Row]) -> f64 {
    let mut sizes: Vec<f64> = rows.iter().map(|r| r.font_size).collect();
    sizes.sort_by(f64::total_cmp);
    sizes[sizes.len() / 2].max(6.0)
}

fn join_rows(rows: &[Row]) -> String {
    let mut out = String::new();
    let mut prev: Option<&Row> = None;

    for row in rows {
        let text = row.text();
        if text.is_empty() {
            continue;
        }
        if let Some(p) = prev {
            let dy = row.y - p.y;
            let ref_fs = p.font_size.max(row.font_size).max(6.0);
            let same_row = dy.abs() <= ref_fs * 0.45 && row.x0 >= p.x1 - ref_fs * 0.5;

            if same_row {
                if !out.ends_with([' ', '\n']) && !text.starts_with(' ') {
                    out.push(' ');
                }
                out.push_str(&text);
            } else if dy > 0.0 && dy <= ref_fs * 2.2 && should_dehyphenate(&out, &text) {
                strip_trailing_hyphen(&mut out);
                out.push_str(&text);
            } else {
                if dy < -ref_fs * 0.5 || dy > ref_fs * 1.9 {
                    if !out.ends_with("\n\n") {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push('\n');
                    }
                } else if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&text);
            }
        } else {
            out.push_str(&text);
        }
        prev = Some(row);
    }

    out
}

fn should_dehyphenate(prev: &str, next: &str) -> bool {
    let trimmed = prev.trim_end();
    if trimmed.ends_with('\u{00AD}') {
        return next.chars().next().is_some_and(char::is_alphabetic);
    }
    let Some(last_ch) = trimmed.chars().last() else {
        return false;
    };
    if last_ch != '-' && last_ch != '\u{2010}' {
        return false;
    }
    let before_hyphen = trimmed[..trimmed.len() - last_ch.len_utf8()].chars().last();
    if !before_hyphen.is_some_and(char::is_alphabetic) {
        return false;
    }

    let Some(first_next) = next.chars().next() else {
        return false;
    };
    if !first_next.is_lowercase() {
        return false;
    }

    // Preserve German/English suspended compounds such as "Kauf-\nund Werkvertrag".
    let first_word = next
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("");
    !matches!(
        first_word,
        "und" | "oder" | "bzw" | "sowie" | "bis" | "zu" | "and" | "or"
    )
}

fn strip_trailing_hyphen(s: &mut String) {
    while s.ends_with(' ') {
        s.pop();
    }
    if s.ends_with(['-', '\u{2010}', '\u{00AD}']) {
        s.pop();
    }
}
