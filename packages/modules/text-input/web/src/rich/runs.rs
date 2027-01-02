//! The text of a rich field as runs of one style each, and what an edit does to its spans.

use core::fmt::Write as _;
use core::ops::Range;

use nativeview_abi::ColorRgba;
use nativeview_backend_web::html::push_text_escaped;
use nativeview_text_input::{TextInputSpan, clamp_span_to_text};

/// Font stack of monospace spans.
pub(super) const MONOSPACE: &str = "ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,monospace";

/// Attribute of the line break that keeps an empty last line visible. It is not part of the text.
pub(crate) const FILLER: &str = "data-nv-filler";

/// Visual properties of one styled run; defaults inherit from the field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RunStyle {
    pub(crate) color: Option<ColorRgba>,
    pub(crate) background: Option<ColorRgba>,
    pub(crate) font_weight: u16,
    pub(crate) italic: bool,
    pub(crate) monospace: bool,
    pub(crate) underline: bool,
    pub(crate) strikethrough: bool,
}

impl RunStyle {
    pub(crate) const EMPTY: Self = Self {
        color: None,
        background: None,
        font_weight: 0,
        italic: false,
        monospace: false,
        underline: false,
        strikethrough: false,
    };

    pub(crate) fn from_span(span: TextInputSpan) -> Self {
        Self {
            color: span.color(),
            background: span.background(),
            font_weight: span.font_weight,
            italic: span.flags.italic(),
            monospace: span.flags.monospace(),
            underline: span.flags.underline(),
            strikethrough: span.flags.strikethrough(),
        }
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.color.is_none()
            && self.background.is_none()
            && self.font_weight == 0
            && !self.italic
            && !self.monospace
            && !self.underline
            && !self.strikethrough
    }

    pub(super) const fn text_decoration(self) -> Option<&'static str> {
        match (self.underline, self.strikethrough) {
            (true, true) => Some("underline line-through"),
            (true, false) => Some("underline"),
            (false, true) => Some("line-through"),
            (false, false) => None,
        }
    }

    fn write_css(self, out: &mut String) {
        if let Some(color) = self.color {
            out.push_str("color:");
            write_color(color, out);
            out.push(';');
        }
        if let Some(background) = self.background {
            out.push_str("background-color:");
            write_color(background, out);
            out.push_str(";border-radius:3px;");
        }
        if self.font_weight > 0 {
            let _ = write!(out, "font-weight:{};", self.font_weight);
        }
        if self.italic {
            out.push_str("font-style:italic;");
        }
        if self.monospace {
            let _ = write!(out, "font-family:{MONOSPACE};");
        }
        if let Some(dec) = self.text_decoration() {
            let _ = write!(out, "text-decoration:{dec};");
        }
    }
}

/// A stretch of text in one style; `style` is [`RunStyle::EMPTY`] where nothing differs from the
/// field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) text: Range<usize>,
    pub(crate) style: RunStyle,
}

pub(super) fn write_color(c: ColorRgba, out: &mut String) {
    let alpha = f32::from(c.a) / 255.0;
    let _ = match c.a {
        255 => write!(out, "rgb({},{},{})", c.r, c.g, c.b),
        _ => write!(out, "rgba({},{},{},{alpha:.3})", c.r, c.g, c.b),
    };
}

/// Cuts `text` into runs. Spans that overlap an earlier one or reach past the text are cut to what
/// is left; neighbors of one style are one run.
pub(crate) fn runs(text: &str, spans: &[TextInputSpan]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::with_capacity(spans.len() * 2 + 1);
    let mut push = |text: Range<usize>, style: RunStyle| match out.last_mut() {
        _ if text.is_empty() => {}
        Some(last) if last.style == style => last.text.end = text.end,
        _ => out.push(Run { text, style }),
    };
    let mut at = 0;
    for &span in spans {
        let Some((start, end)) = clamp_span_to_text(span, text) else {
            continue;
        };
        let start = start.max(at);
        if start >= end {
            continue;
        }
        push(at..start, RunStyle::EMPTY);
        push(start..end, RunStyle::from_span(span));
        at = end;
    }
    push(at..text.len(), RunStyle::EMPTY);
    out
}

/// Whether the text needs a line break behind it to show its last line.
pub(crate) fn needs_filler(text: &str) -> bool {
    text.is_empty() || text.ends_with('\n')
}

/// Matches the next live run element against `prev` in a single forward pass (`O(N + M)` across a
/// full repaint; exactly `N` comparisons and zero parent checks when runs are unchanged).
///
/// Advances past entries whose element was detached from the field; stops without advancing
/// `cursor` when the current entry is still attached (a foreign or displaced element appeared
/// ahead of it).
#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn match_painted_run<'a, T>(
    prev: &'a [T],
    cursor: &mut usize,
    mut matches: impl FnMut(&T) -> bool,
    mut is_in_parent: impl FnMut(&T) -> bool,
) -> Option<&'a T> {
    while let Some(candidate) = prev.get(*cursor) {
        if matches(candidate) {
            *cursor += 1;
            return Some(candidate);
        }
        if is_in_parent(candidate) {
            return None;
        }
        *cursor += 1;
    }
    None
}

/// The markup the browser shows for `text`: what [`super::dom`] keeps up to date once it is live.
pub fn write_rich_html(text: &str, spans: &[TextInputSpan], out: &mut String) {
    let mut css = String::new();
    for run in runs(text, spans) {
        out.push_str("<span");
        if !run.style.is_empty() {
            css.clear();
            run.style.write_css(&mut css);
            let _ = write!(out, " style=\"{css}\"");
        }
        out.push('>');
        push_text_escaped(&text[run.text], out);
        out.push_str("</span>");
    }
    if needs_filler(text) {
        let _ = write!(out, "<br {FILLER}=\"1\">");
    }
}

/// What differs between two texts: the bytes `at..old_end` of `old` became `at..new_end` of `new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) at: usize,
    pub(crate) old_end: usize,
    pub(crate) new_end: usize,
}

impl Change {
    /// Where a place in the old text is in the new one. A place inside the change moves behind it.
    pub(crate) fn follow(self, offset: u32) -> u32 {
        let at = offset as usize;
        let moved = if at <= self.at {
            at
        } else if at >= self.old_end {
            at - self.old_end + self.new_end
        } else {
            self.new_end
        };
        moved as u32
    }
}

/// `theirs` with the user's change from `base` to `mine` made in it as well. Where both changed the
/// same stretch, both texts stay, theirs first.
pub(crate) fn merge(base: &str, mine: &str, theirs: &str) -> String {
    let Some(own) = change(base, mine, None) else {
        return theirs.to_owned();
    };
    let Some(other) = change(base, theirs, Some(own.at)) else {
        return mine.to_owned();
    };
    let (their_text, my_text) = (&theirs[other.at..other.new_end], &mine[own.at..own.new_end]);
    if own.at < other.old_end && other.at < own.old_end {
        let (start, end) = (own.at.min(other.at), own.old_end.max(other.old_end));
        return [&base[..start], their_text, my_text, &base[end..]].concat();
    }
    let start = other.follow(own.at as u32) as usize;
    let end = other.follow(own.old_end as u32) as usize;
    [&theirs[..start], my_text, &theirs[end..]].concat()
}

/// The one stretch in which `new` differs from `old`. Where several fit ("aa" with an "a" typed),
/// it ends at `caret`, where the edit was made.
pub(crate) fn change(old: &str, new: &str, caret: Option<usize>) -> Option<Change> {
    if old == new {
        return None;
    }
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b)
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>()
    };
    let mut tail = same(&mut old.chars().rev(), &mut new.chars().rev());
    if let Some(caret) = caret.filter(|&at| new.is_char_boundary(at)) {
        tail = tail.min(new.len() - caret.min(new.len()));
    }
    let head = same(
        &mut old[..old.len() - tail].chars(),
        &mut new[..new.len() - tail].chars(),
    );
    Some(Change {
        at: head,
        old_end: old.len() - tail,
        new_end: new.len() - tail,
    })
}

/// Moves `spans` along with an edit, until the app sends its own. Text typed inside a span or right
/// behind it looks like the span; replaced text looks like what it replaces.
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn shift(spans: &mut Vec<TextInputSpan>, change: Change) {
    let Change {
        at,
        old_end,
        new_end,
    } = change;
    let owner = spans.iter().position(|span| {
        let (start, end) = (span.start_byte as usize, span.end_byte as usize);
        if old_end > at || at == 0 {
            start <= at && at < end
        } else {
            start < at && at <= end
        }
    });
    let behind = |offset: usize| offset - old_end + new_end;
    let mut ix = 0;
    spans.retain_mut(|span| {
        let (start, end) = (span.start_byte as usize, span.end_byte as usize);
        let (start, end) = if owner == Some(ix) {
            (start, if end >= old_end { behind(end) } else { new_end })
        } else {
            let start = match start {
                _ if start >= old_end => behind(start),
                _ if start > at => new_end,
                _ => start,
            };
            let end = match end {
                _ if end <= at => end,
                _ if end >= old_end => behind(end),
                _ => at,
            };
            (start, end)
        };
        ix += 1;
        span.start_byte = start as u32;
        span.end_byte = end as u32;
        start < end
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_text_input::TextInputSpanFlags;

    fn bold(start: u32, end: u32) -> TextInputSpan {
        TextInputSpan {
            start_byte: start,
            end_byte: end,
            color_rgba: 0,
            background_rgba: 0,
            font_weight: 700,
            flags: TextInputSpanFlags::EMPTY,
        }
    }

    fn after(old: &str, new: &str, caret: usize, spans: &[TextInputSpan]) -> Vec<(u32, u32)> {
        let mut spans = spans.to_vec();
        if let Some(change) = change(old, new, Some(caret)) {
            shift(&mut spans, change);
        }
        assert!(spans.windows(2).all(|s| s[0].end_byte <= s[1].start_byte));
        spans.iter().map(|s| (s.start_byte, s.end_byte)).collect()
    }

    #[test]
    fn a_change_is_found_where_the_caret_was() {
        assert_eq!(
            change("aa", "aaa", Some(1)),
            Some(Change {
                at: 0,
                old_end: 0,
                new_end: 1
            })
        );
        assert_eq!(
            change("aa", "aaa", None),
            Some(Change {
                at: 0,
                old_end: 0,
                new_end: 1
            })
        );
        assert_eq!(
            change("aa", "aaa", Some(3)),
            Some(Change {
                at: 2,
                old_end: 2,
                new_end: 3
            })
        );
        assert_eq!(
            change("hallo welt", "hallo", Some(5)),
            Some(Change {
                at: 5,
                old_end: 10,
                new_end: 5
            })
        );
        assert_eq!(change("gleich", "gleich", Some(2)), None);
        // Letters that share bytes ("ä" and "å") are never cut in half.
        assert_eq!(
            change("xäy", "xåy", Some(3)),
            Some(Change {
                at: 1,
                old_end: 3,
                new_end: 3
            })
        );
        assert_eq!(
            change("", "neu", Some(3)),
            Some(Change {
                at: 0,
                old_end: 0,
                new_end: 3
            })
        );
    }

    #[test]
    fn two_changes_of_one_text_both_stay() {
        for (base, mine, theirs, both) in [
            ("one two", "one twoX", "NEW one two", "NEW one twoX"),
            ("one two", "Xone two", "one two NEW", "Xone two NEW"),
            (
                "one two three",
                "one three",
                "one two three four",
                "one three four",
            ),
            ("one two three", "one 2 three", "one two 3", "one 2 3"),
            ("same", "same", "theirs", "theirs"),
            ("same", "mine", "same", "mine"),
            // The same stretch: nothing anybody wrote is dropped.
            ("a 14 b", "a 30 b", "a 7 b", "a 730 b"),
            ("one two three", "one X three", "one three", "one Xthree"),
            ("abcdef", "aXf", "abYef", "aYXf"),
            ("a", "aä", "a🌍", "aä🌍"),
            ("", "x", "y", "xy"),
        ] {
            assert_eq!(
                merge(base, mine, theirs),
                both,
                "{base:?} {mine:?} {theirs:?}"
            );
        }
    }

    #[test]
    fn typed_text_looks_like_the_span_it_continues() {
        // "ab[cd]ef"
        assert_eq!(after("abcdef", "abcXdef", 4, &[bold(2, 4)]), [(2, 5)]);
        assert_eq!(after("abcdef", "abcdXef", 5, &[bold(2, 4)]), [(2, 5)]);
        assert_eq!(after("abcdef", "abXcdef", 3, &[bold(2, 4)]), [(3, 5)]);
        assert_eq!(after("abcdef", "Xabcdef", 1, &[bold(2, 4)]), [(3, 5)]);
        assert_eq!(after("abcdef", "abcdefX", 7, &[bold(2, 4)]), [(2, 4)]);
        // At the start of the text there is nothing to continue but what follows.
        assert_eq!(after("abcdef", "Xabcdef", 1, &[bold(0, 4)]), [(0, 5)]);
        // Between two spans the front one goes on.
        assert_eq!(
            after("abcdef", "abcXdef", 4, &[bold(0, 3), bold(3, 6)]),
            [(0, 4), (4, 7)]
        );
    }

    #[test]
    fn deleting_and_replacing_keep_what_is_left() {
        assert_eq!(after("abcdef", "abef", 2, &[bold(2, 4)]), []);
        assert_eq!(after("abcdef", "abcef", 3, &[bold(2, 4)]), [(2, 3)]);
        assert_eq!(after("abcdef", "af", 1, &[bold(2, 4)]), []);
        assert_eq!(after("abcdef", "aXf", 2, &[bold(2, 4)]), []);
        assert_eq!(after("abcdef", "abXYef", 4, &[bold(2, 4)]), [(2, 4)]);
        assert_eq!(after("abcdef", "abcXf", 4, &[bold(2, 4)]), [(2, 4)]);
        assert_eq!(after("abcdef", "", 0, &[bold(0, 2), bold(4, 6)]), []);
    }

    #[test]
    fn markup_escapes_text_and_shows_the_last_empty_line() {
        let mut out = String::new();
        write_rich_html("a<b>&c", &[bold(1, 4)], &mut out);
        assert_eq!(
            out,
            "<span>a</span><span style=\"font-weight:700;\">&lt;b&gt;</span><span>&amp;c</span>"
        );
        for (text, filler) in [("", true), ("a\n", true), ("a\nb", false)] {
            let mut out = String::new();
            write_rich_html(text, &[], &mut out);
            assert_eq!(
                out.ends_with("<br data-nv-filler=\"1\">"),
                filler,
                "{text:?}"
            );
        }
    }

    #[test]
    fn runs_tile_the_text_whatever_the_spans() {
        let text = "aé🌍b\nc";
        let wild = [bold(0, 2), bold(1, 4), bold(4, 900), bold(5, 6)];
        let runs = runs(text, &wild);
        assert_eq!(runs.first().map(|r| r.text.start), Some(0));
        assert_eq!(runs.last().map(|r| r.text.end), Some(text.len()));
        assert!(
            runs.windows(2)
                .all(|r| r[0].text.end == r[1].text.start && r[0].style != r[1].style)
        );
        assert!(runs.iter().all(|r| text.get(r.text.clone()).is_some()));
    }

    #[test]
    fn match_painted_run_stays_linear_across_large_repaints() {
        let n = 4_097usize;
        let prev: Vec<usize> = (0..n).collect();

        let run_pass = |live: &[usize]| -> (usize, usize, usize) {
            let live_set: std::collections::HashSet<usize> = live.iter().copied().collect();
            let mut cursor = 0usize;
            let mut comparisons = 0usize;
            let mut parent_checks = 0usize;
            let mut matched = 0usize;
            for &id in live {
                let hit = match_painted_run(
                    &prev,
                    &mut cursor,
                    |&cand| {
                        comparisons += 1;
                        cand == id
                    },
                    |&cand| {
                        parent_checks += 1;
                        live_set.contains(&cand)
                    },
                );
                if hit.is_some() {
                    matched += 1;
                }
            }
            (comparisons, parent_checks, matched)
        };

        // Unchanged 4,097 runs: exactly N comparisons, 0 parent checks, all N matched.
        assert_eq!(run_pass(&prev), (n, 0, n));

        // Front deletion: skips detached run 0 once and matches remaining N - 1 runs.
        assert_eq!(run_pass(&prev[1..]), (n, 1, n - 1));

        // Front foreign insertion: 1 miss on foreign element, then N matches.
        let mut with_foreign = Vec::with_capacity(n + 1);
        with_foreign.push(usize::MAX);
        with_foreign.extend_from_slice(&prev);
        assert_eq!(run_pass(&with_foreign), (n + 1, 1, n));

        // Displaced last run moved to front: stays strictly linear and matches remaining N - 1.
        let mut moved_last = Vec::with_capacity(n);
        moved_last.push(n - 1);
        moved_last.extend_from_slice(&prev[..n - 1]);
        assert_eq!(run_pass(&moved_last), (n, 1, n - 1));

        // Displaced first run moved to end: stays strictly linear without advancing past it.
        let mut moved_first = Vec::with_capacity(n);
        moved_first.extend_from_slice(&prev[1..]);
        moved_first.push(0);
        assert_eq!(run_pass(&moved_first), (n, n - 1, 1));

        // Full replacement (all old runs detached): linear skip of old runs.
        let fresh: Vec<usize> = (n..2 * n).collect();
        let (cmp, _, matched) = run_pass(&fresh);
        assert_eq!((cmp, matched), (n, 0));
    }
}
