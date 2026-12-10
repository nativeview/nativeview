//! Zero-allocation, linear-time single-line inline span scanner ([`scan_inline`]) shared by
//! active-format detection and the inline toggle operations.
//!
//! Emphasis follows the CommonMark delimiter-run algorithm (left/right flanking, `_` intraword
//! rules, the rule of 3, innermost-opener matching) over a fixed-size, stack-allocated delimiter
//! stack that evicts its oldest opener when full; GFM strikethrough pairs `~` / `~~` runs of
//! equal length. Code spans bind tighter than emphasis and links, and a link label (which may
//! contain code spans and images, as in `[![badge](b.svg)](url)`) is scanned as its own bounded
//! sub-slice so delimiters never pair across the label boundary. Link destinations follow the
//! CommonMark balanced-parenthesis rule (nesting depth `<= 32`, as in `cmark`).

/// Inline construct kinds recognized by the span scanner. Images are not reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InlineKind {
    Bold,
    Italic,
    Strike,
    Code,
    Link,
}

/// One matched inline construct with absolute byte offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InlineSpan {
    pub kind: InlineKind,
    pub open_start: usize,
    pub inner_start: usize,
    pub inner_end: usize,
    pub close_end: usize,
}

impl InlineSpan {
    /// Whether `s..e` lies inside this span: inside the inner text (or the whole link), and not
    /// purely on the delimiters.
    #[inline]
    pub(crate) fn contains(self, s: usize, e: usize) -> bool {
        if self.kind == InlineKind::Link {
            return self.open_start < s && e < self.close_end
                || (self.open_start <= s && e <= self.close_end && s < e);
        }
        self.open_start <= s && e <= self.close_end && s <= self.inner_end && e >= self.inner_start
    }

    /// Total byte length including delimiters.
    #[inline]
    pub(crate) const fn width(self) -> usize {
        self.close_end - self.open_start
    }
}

/// Maximum pending emphasis openers per line; a further opener evicts the oldest one, so the
/// openers nearest the caret always pair.
const MAX_DELIMS: usize = 32;
/// Longest backtick run that can open a code span (`cmark`'s `MAXBACKTICKS`); longer runs are
/// literal, which keeps closer lookups exact and O(1).
const MAX_TICKS: usize = 1000;
/// Maximum unbalanced `(` nesting inside a link destination (`cmark`'s limit).
const MAX_DEST_PARENS: usize = 32;

/// One pending emphasis opener: unused delimiters are `pos..pos + rem` (matches consume from
/// the end of the run).
#[derive(Clone, Copy)]
struct Delim {
    ch: u8,
    pos: usize,
    rem: usize,
    orig: usize,
    both: bool,
}

const NO_DELIM: Delim = Delim {
    ch: 0,
    pos: 0,
    rem: 0,
    orig: 0,
    both: false,
};

/// Lazily built index of the last start (+1) of every backtick run length in the line, so a
/// code-span opener without a closer fails in O(1) instead of rescanning the line.
struct Ticks {
    last: [u32; MAX_TICKS + 1],
    built: bool,
}

impl Ticks {
    const fn new() -> Self {
        Self {
            last: [0; MAX_TICKS + 1],
            built: false,
        }
    }

    /// Start of the closing run of exactly `n` backticks for the opener at `at`. Backslashes are
    /// literal inside code spans, so runs are maximal backtick runs regardless of escapes.
    fn closer(&mut self, bytes: &[u8], at: usize, n: usize) -> Option<usize> {
        if n > MAX_TICKS {
            return None;
        }
        if !self.built {
            self.built = true;
            let mut j = 0;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let m = run_len(bytes, j, b'`');
                    if m <= MAX_TICKS {
                        self.last[m] = j as u32 + 1;
                    }
                    j += m;
                } else {
                    j += 1;
                }
            }
        }
        // Exact per-length index: a later run of exactly `n` exists, so the first one is found
        // below and the caller resumes after it.
        if self.last[n] as usize <= at + 1 {
            return None;
        }
        let mut j = at + n;
        while j < bytes.len() {
            if bytes[j] == b'`' {
                let m = run_len(bytes, j, b'`');
                if m == n {
                    return Some(j);
                }
                j += m;
            } else {
                j += 1;
            }
        }
        None
    }
}

/// Memoized search for the next `ch` byte: searches start at increasing offsets, so the last
/// result answers every later query up to it (keeps unclosed floods linear).
struct NextByte {
    ch: u8,
    from: usize,
    found: Option<usize>,
}

impl NextByte {
    const fn new(ch: u8) -> Self {
        Self {
            ch,
            from: usize::MAX,
            found: None,
        }
    }

    fn find(&mut self, bytes: &[u8], from: usize) -> Option<usize> {
        if self.from <= from && self.found.is_none_or(|c| c >= from) {
            return self.found;
        }
        self.from = from;
        self.found = bytes[from.min(bytes.len())..]
            .iter()
            .position(|&b| b == self.ch)
            .map(|p| from + p);
        self.found
    }
}

/// Link destination scanner: finds the `)` closing an inline link destination opened at
/// `from - 1`.
struct Dest {
    close: NextByte,
    angle: NextByte,
}

impl Dest {
    const fn new() -> Self {
        Self {
            close: NextByte::new(b')'),
            angle: NextByte::new(b'>'),
        }
    }

    /// A bare destination is balanced-paren, whitespace-free text closed by its first unmatched
    /// `)`; `<...>` destinations and anything after whitespace (a title) end at the next `)`.
    ///
    /// Linear per line: a failing bare scan stops after `MAX_DEST_PARENS` net `(` and every later
    /// link opener it crosses adds one, so each byte is crossed by at most that many failing
    /// scans; tails use the memoized searches.
    fn find(&mut self, bytes: &[u8], from: usize) -> Option<usize> {
        let len = bytes.len();
        let mut j = from;
        while j < len && matches!(bytes[j], b' ' | b'\t') {
            j += 1;
        }
        if bytes.get(j) == Some(&b'<') {
            let gt = self.angle.find(bytes, j + 1)?;
            return self.close.find(bytes, gt + 1);
        }
        let mut depth = 0usize;
        while j < len {
            match bytes[j] {
                b'\\' if bytes.get(j + 1).is_some_and(u8::is_ascii_punctuation) => j += 2,
                b'(' => {
                    depth += 1;
                    if depth > MAX_DEST_PARENS {
                        return None;
                    }
                    j += 1;
                }
                b')' if depth == 0 => return Some(j),
                b')' => {
                    depth -= 1;
                    j += 1;
                }
                b if b.is_ascii_whitespace() || b.is_ascii_control() => {
                    return self.close.find(bytes, j);
                }
                _ => j += 1,
            }
        }
        None
    }
}

/// Scans one line of inline Markdown (`line` starting at absolute offset `base`) and reports
/// every matched code span, link, and `**` / `*` / `_` / `~~` emphasis span to `on_span`
/// (nested spans included, inner spans first).
pub(crate) fn scan_inline(line: &str, base: usize, mut on_span: impl FnMut(InlineSpan)) {
    scan(line, base, &mut on_span);
}

fn scan(line: &str, base: usize, on: &mut dyn FnMut(InlineSpan)) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut stack = [NO_DELIM; MAX_DELIMS];
    let mut depth = 0usize;
    let mut ticks = Ticks::new();
    let mut dest = Dest::new();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        match b {
            b'\\' => i += 2,
            b'`' => {
                let n = run_len(bytes, i, b'`');
                match ticks.closer(bytes, i, n) {
                    Some(c) => {
                        on(span(InlineKind::Code, base, i, i + n, c, c + n));
                        i = c + n;
                    }
                    None => i += n,
                }
            }
            b'[' | b'!' if b == b'[' || bytes.get(i + 1) == Some(&b'[') => {
                let open = if b == b'!' { i + 1 } else { i };
                match find_link(bytes, open, &mut dest, &mut ticks, false) {
                    Some((cb, cp)) => {
                        // The label is its own inline scope; the destination is never scanned.
                        scan(&line[open + 1..cb], base + open + 1, on);
                        if b == b'[' {
                            on(span(InlineKind::Link, base, i, open + 1, cb, cp + 1));
                        }
                        i = cp + 1;
                    }
                    None => i = open + 1,
                }
            }
            b'*' | b'_' | b'~' => {
                let n = run_len(bytes, i, b);
                if b != b'~' || n <= 2 {
                    emphasis(line, base, i, n, &mut stack, &mut depth, on);
                }
                i += n;
            }
            _ => i += 1,
        }
    }
}

/// Processes the delimiter run `at..at + n`: closes pending openers (innermost first), then
/// pushes any remainder that can open.
fn emphasis(
    line: &str,
    base: usize,
    at: usize,
    n: usize,
    stack: &mut [Delim; MAX_DELIMS],
    depth: &mut usize,
    on: &mut dyn FnMut(InlineSpan),
) {
    let ch = line.as_bytes()[at];
    let before = line[..at].chars().next_back();
    let after = line[at + n..].chars().next();
    let (can_open, can_close) = flanking(ch, before, after);
    let both = can_open && can_close;
    let (mut cur, mut rem) = (at, n);
    while can_close && rem > 0 {
        let Some(k) = (0..*depth).rev().find(|&k| {
            let d = stack[k];
            d.ch == ch
                && if ch == b'~' {
                    d.orig == n
                } else {
                    // Rule of 3 (CommonMark §6.2, rules 9 and 10).
                    !((d.both || both)
                        && (d.orig + n).is_multiple_of(3)
                        && !(d.orig.is_multiple_of(3) && n.is_multiple_of(3)))
                }
        }) else {
            break;
        };
        let d = &mut stack[k];
        let used = if ch == b'~' {
            rem
        } else if d.rem >= 2 && rem >= 2 {
            2
        } else {
            1
        };
        let kind = match (ch, used) {
            (b'~', _) => InlineKind::Strike,
            (_, 2) => InlineKind::Bold,
            _ => InlineKind::Italic,
        };
        let open_end = d.pos + d.rem;
        on(span(kind, base, open_end - used, open_end, cur, cur + used));
        d.rem -= used;
        cur += used;
        rem -= used;
        // Delimiters between the opener and this closer can no longer match.
        *depth = if d.rem == 0 { k } else { k + 1 };
    }
    if rem > 0 && can_open {
        if *depth == MAX_DELIMS {
            stack.copy_within(1.., 0);
            *depth -= 1;
        }
        stack[*depth] = Delim {
            ch,
            pos: cur,
            rem,
            orig: n,
            both,
        };
        *depth += 1;
    }
}

/// `(can_open, can_close)` of a delimiter run of `ch` between `before` and `after` (`None` is
/// the line boundary, treated as whitespace).
fn flanking(ch: u8, before: Option<char>, after: Option<char>) -> (bool, bool) {
    let ws = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let punct = |c: Option<char>| c.is_some_and(is_punctuation);
    let left = !ws(after) && (!punct(after) || ws(before) || punct(before));
    let right = !ws(before) && (!punct(before) || ws(after) || punct(after));
    if ch == b'_' {
        (
            left && (!right || punct(before)),
            right && (!left || punct(after)),
        )
    } else {
        (left, right)
    }
}

/// CommonMark punctuation: ASCII punctuation or a non-ASCII symbol / punctuation character.
#[inline]
fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace())
}

#[inline]
fn span(kind: InlineKind, base: usize, a: usize, b: usize, c: usize, d: usize) -> InlineSpan {
    InlineSpan {
        kind,
        open_start: base + a,
        inner_start: base + b,
        inner_end: base + c,
        close_end: base + d,
    }
}

#[inline]
fn run_len(bytes: &[u8], at: usize, ch: u8) -> usize {
    bytes[at..].iter().take_while(|&&b| b == ch).count()
}

/// `(label_close, dest_close)` of an inline link whose `[` sits at `open`. Labels skip code
/// spans and (unless `nested`) whole images, and otherwise stop at the next unescaped `[`, so
/// every label byte is scanned by a bounded number of openers.
fn find_link(
    bytes: &[u8],
    open: usize,
    dest: &mut Dest,
    ticks: &mut Ticks,
    nested: bool,
) -> Option<(usize, usize)> {
    let len = bytes.len();
    let mut j = open + 1;
    while j < len && bytes[j] != b']' {
        match bytes[j] {
            b'[' => return None,
            b'\\' => j += 2,
            b'`' => {
                let n = run_len(bytes, j, b'`');
                j = ticks.closer(bytes, j, n).unwrap_or(j) + n;
            }
            b'!' if !nested && bytes.get(j + 1) == Some(&b'[') => {
                j = find_link(bytes, j + 1, dest, ticks, true)?.1 + 1;
            }
            _ => j += 1,
        }
    }
    if j + 1 >= len || bytes[j + 1] != b'(' {
        return None;
    }
    Some((j, dest.find(bytes, j + 2)?))
}
