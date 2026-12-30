//! Balanced AVL piece-tree for sub-quadratic batched LSP `didChange` edits.
//!
//! Pieces borrow `&str` slices directly from the base document and incoming `contentChanges`
//! payloads, avoiding `O(M * N)` copies and full-buffer line rescans while preserving exact
//! sequential LSP line-break (`\r\n`, `\n`, lone `\r`) and UTF-16 semantics.

use serde_json::Value;
use std::ops::Range;

const MAX_CHUNK_BYTES: usize = 512;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Summary {
    bytes: usize,
    utf16: usize,
    breaks: usize,
    starts_lf: bool,
    ends_cr: bool,
}

impl Summary {
    fn of(s: &str) -> Self {
        let bytes = s.as_bytes();
        let mut breaks = 0;
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\n' || (b == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                breaks += 1;
            }
        }
        let utf16 = if s.is_ascii() {
            s.len()
        } else {
            s.encode_utf16().count()
        };
        Self {
            bytes: s.len(),
            utf16,
            breaks,
            starts_lf: bytes.first() == Some(&b'\n'),
            ends_cr: bytes.last() == Some(&b'\r'),
        }
    }

    fn add(self, rhs: Self) -> Self {
        if self.bytes == 0 {
            return rhs;
        }
        if rhs.bytes == 0 {
            return self;
        }
        Self {
            bytes: self.bytes + rhs.bytes,
            utf16: self.utf16 + rhs.utf16,
            breaks: self.breaks + rhs.breaks - usize::from(self.ends_cr && rhs.starts_lf),
            starts_lf: self.starts_lf,
            ends_cr: rhs.ends_cr,
        }
    }
}

type Link<'a> = Option<Box<Piece<'a>>>;

struct Piece<'a> {
    text: &'a str,
    own: Summary,
    total: Summary,
    height: u8,
    left: Link<'a>,
    right: Link<'a>,
}

impl<'a> Piece<'a> {
    fn new(text: &'a str) -> Box<Self> {
        let own = Summary::of(text);
        Box::new(Self {
            text,
            own,
            total: own,
            height: 1,
            left: None,
            right: None,
        })
    }

    fn update(&mut self) {
        let left_sum = self.left.as_ref().map_or(Summary::default(), |n| n.total);
        let right_sum = self.right.as_ref().map_or(Summary::default(), |n| n.total);
        self.total = left_sum.add(self.own).add(right_sum);
        self.height = 1 + height(&self.left).max(height(&self.right));
    }
}

fn height(link: &Link<'_>) -> u8 {
    link.as_ref().map_or(0, |n| n.height)
}

fn rotate_right<'a>(mut node: Box<Piece<'a>>) -> Box<Piece<'a>> {
    let Some(mut left) = node.left.take() else {
        return node;
    };
    node.left = left.right.take();
    node.update();
    left.right = Some(node);
    left.update();
    left
}

fn rotate_left<'a>(mut node: Box<Piece<'a>>) -> Box<Piece<'a>> {
    let Some(mut right) = node.right.take() else {
        return node;
    };
    node.right = right.left.take();
    node.update();
    right.left = Some(node);
    right.update();
    right
}

fn balance<'a>(mut node: Box<Piece<'a>>) -> Box<Piece<'a>> {
    node.update();
    let lh = height(&node.left);
    let rh = height(&node.right);
    if lh > rh + 1
        && let Some(left) = node.left.take()
    {
        node.left = Some(if height(&left.right) > height(&left.left) {
            rotate_left(left)
        } else {
            left
        });
        return rotate_right(node);
    }
    if rh > lh + 1
        && let Some(right) = node.right.take()
    {
        node.right = Some(if height(&right.left) > height(&right.right) {
            rotate_right(right)
        } else {
            right
        });
        return rotate_left(node);
    }
    node
}

fn join<'a>(left: Link<'a>, mut mid: Box<Piece<'a>>, right: Link<'a>) -> Box<Piece<'a>> {
    mid.left = None;
    mid.right = None;
    let lh = height(&left);
    let rh = height(&right);
    if lh > rh + 1
        && let Some(mut l) = left
    {
        l.right = Some(join(l.right.take(), mid, right));
        return balance(l);
    }
    if rh > lh + 1
        && let Some(mut r) = right
    {
        r.left = Some(join(left, mid, r.left.take()));
        return balance(r);
    }
    mid.left = left;
    mid.right = right;
    mid.update();
    mid
}

fn pop_max<'a>(mut node: Box<Piece<'a>>) -> (Link<'a>, Box<Piece<'a>>) {
    if let Some(right) = node.right.take() {
        let (new_right, max) = pop_max(right);
        node.right = new_right;
        (Some(balance(node)), max)
    } else {
        let left = node.left.take();
        node.update();
        (left, node)
    }
}

fn concat<'a>(left: Link<'a>, right: Link<'a>) -> Link<'a> {
    match (left, right) {
        (None, r) => r,
        (l, None) => l,
        (Some(l), Some(r)) => {
            let (l_rest, mid) = pop_max(l);
            Some(join(l_rest, mid, Some(r)))
        }
    }
}

fn split_at_byte<'a>(link: Link<'a>, byte: usize) -> (Link<'a>, Link<'a>) {
    let Some(mut node) = link else {
        return (None, None);
    };
    if byte == 0 {
        return (None, Some(node));
    }
    if byte >= node.total.bytes {
        return (Some(node), None);
    }
    let left = node.left.take();
    let right = node.right.take();
    let lb = left.as_ref().map_or(0, |n| n.total.bytes);
    let mb = node.own.bytes;
    if byte < lb {
        let (ll, lr) = split_at_byte(left, byte);
        (ll, Some(join(lr, node, right)))
    } else if byte == lb {
        (left, Some(join(None, node, right)))
    } else if byte < lb + mb {
        let cut = byte - lb;
        let (head, tail) = node.text.split_at(cut);
        (
            Some(join(left, Piece::new(head), None)),
            Some(join(None, Piece::new(tail), right)),
        )
    } else if byte == lb + mb {
        (Some(join(left, node, None)), right)
    } else {
        let (rl, rr) = split_at_byte(right, byte - lb - mb);
        (Some(join(left, node, rl)), rr)
    }
}

fn build_balanced<'a>(chunks: &[&'a str]) -> Link<'a> {
    if chunks.is_empty() {
        return None;
    }
    let mid = chunks.len() / 2;
    let mut node = Piece::new(chunks[mid]);
    node.left = build_balanced(&chunks[..mid]);
    node.right = build_balanced(&chunks[mid + 1..]);
    node.update();
    Some(node)
}

pub(crate) struct Rope<'a> {
    root: Link<'a>,
}

impl<'a> Rope<'a> {
    pub(crate) fn new(mut s: &'a str) -> Self {
        if s.is_empty() {
            return Self { root: None };
        }
        if s.len() <= MAX_CHUNK_BYTES {
            return Self {
                root: Some(Piece::new(s)),
            };
        }
        let mut chunks = Vec::with_capacity(s.len() / MAX_CHUNK_BYTES + 1);
        while !s.is_empty() {
            let cut = if s.len() <= MAX_CHUNK_BYTES {
                s.len()
            } else {
                let mut i = s.floor_char_boundary(MAX_CHUNK_BYTES);
                if i == 0 {
                    i = s.chars().next().map_or(s.len(), char::len_utf8);
                }
                i
            };
            let (head, tail) = s.split_at(cut);
            chunks.push(head);
            s = tail;
        }
        Self {
            root: build_balanced(&chunks),
        }
    }

    fn summary(&self) -> Summary {
        self.root.as_ref().map_or(Summary::default(), |n| n.total)
    }

    pub(crate) fn byte_len(&self) -> usize {
        self.summary().bytes
    }

    fn line_start(&self, row: usize) -> Option<(usize, usize, usize)> {
        if row == 0 {
            return Some((0, 0, 0));
        }
        if row > self.summary().breaks {
            return None;
        }
        let mut cur = self.root.as_deref();
        let mut prefix = Summary::default();
        let mut after_starts_lf = false;
        while let Some(node) = cur {
            let left_sum = prefix.add(node.left.as_ref().map_or(Summary::default(), |n| n.total));
            let left_done = left_sum.breaks - usize::from(left_sum.ends_cr && node.own.starts_lf);
            if row <= left_done {
                after_starts_lf = node.own.starts_lf;
                cur = node.left.as_deref();
                continue;
            }
            let mid_sum = left_sum.add(node.own);
            let right_starts_lf = node
                .right
                .as_ref()
                .map_or(after_starts_lf, |r| r.total.starts_lf);
            let mid_done = mid_sum.breaks - usize::from(mid_sum.ends_cr && right_starts_lf);
            if row <= mid_done {
                let bytes = node.text.as_bytes();
                let mut done = left_done;
                for (idx, &b) in bytes.iter().enumerate() {
                    let term_len = if b == b'\n' {
                        let prev_cr = if idx > 0 {
                            bytes[idx - 1] == b'\r'
                        } else {
                            left_sum.ends_cr
                        };
                        if prev_cr { 2 } else { 1 }
                    } else if b == b'\r' {
                        let next_lf = if idx + 1 < bytes.len() {
                            bytes[idx + 1] == b'\n'
                        } else {
                            right_starts_lf
                        };
                        if next_lf {
                            continue;
                        }
                        1
                    } else {
                        continue;
                    };
                    done += 1;
                    if done == row {
                        let prefix_slice = &node.text[..idx + 1];
                        let extra_utf16 = if prefix_slice.is_ascii() {
                            prefix_slice.len()
                        } else {
                            prefix_slice.encode_utf16().count()
                        };
                        return Some((
                            left_sum.bytes + idx + 1,
                            left_sum.utf16 + extra_utf16,
                            term_len,
                        ));
                    }
                }
                return None;
            }
            prefix = mid_sum;
            cur = node.right.as_deref();
        }
        None
    }

    fn byte_at_utf16(&self, target: usize) -> Option<usize> {
        let total = self.summary();
        if target == 0 {
            return Some(0);
        }
        if target == total.utf16 {
            return Some(total.bytes);
        }
        if target > total.utf16 {
            return None;
        }
        let mut cur = self.root.as_deref();
        let mut bytes_before = 0;
        let mut rem = target;
        while let Some(node) = cur {
            let (lb, lu) = node
                .left
                .as_ref()
                .map_or((0, 0), |n| (n.total.bytes, n.total.utf16));
            if rem < lu {
                cur = node.left.as_deref();
            } else if rem < lu + node.own.utf16 {
                rem -= lu;
                bytes_before += lb;
                if node.text.is_ascii() {
                    return Some(bytes_before + rem);
                }
                for (byte, ch) in node.text.char_indices() {
                    if rem == 0 {
                        return Some(bytes_before + byte);
                    }
                    rem = rem.checked_sub(ch.len_utf16())?;
                }
                return (rem == 0).then_some(bytes_before + node.own.bytes);
            } else {
                rem -= lu + node.own.utf16;
                bytes_before += lb + node.own.bytes;
                cur = node.right.as_deref();
            }
        }
        None
    }

    fn offset(&self, pos: &Value) -> Option<(usize, usize)> {
        let row = usize::try_from(pos["line"].as_u64()?).ok()?;
        let col = usize::try_from(pos["character"].as_u64()?).ok()?;
        let (start_byte, start_utf16, _) = self.line_start(row)?;
        let (end_byte, end_utf16) = if let Some((next_b, next_u, term)) = self.line_start(row + 1) {
            (next_b - term, next_u - term)
        } else {
            let total = self.summary();
            (total.bytes, total.utf16)
        };
        if col == 0 {
            return Some((start_byte, start_utf16));
        }
        let target_utf16 = start_utf16.saturating_add(col);
        if target_utf16 >= end_utf16 {
            return Some((end_byte, end_utf16));
        }
        let byte = self.byte_at_utf16(target_utf16)?;
        Some((byte, target_utf16))
    }

    pub(crate) fn offsets(&self, range: &Value) -> Option<(Range<usize>, usize)> {
        let (start_b, start_u) = self.offset(&range["start"])?;
        let (end_b, end_u) = self.offset(&range["end"])?;
        (start_b <= end_b).then(|| (start_b..end_b, end_u - start_u))
    }

    pub(crate) fn replace(&mut self, span: Range<usize>, replacement: &'a str) {
        let root = self.root.take();
        let (left, rest) = split_at_byte(root, span.start);
        let (_deleted, right) = split_at_byte(rest, span.len());
        let mid = Self::new(replacement).root;
        self.root = concat(concat(left, mid), right);
    }

    pub(crate) fn into_string(self) -> String {
        fn collect(link: &Link<'_>, out: &mut String) {
            if let Some(node) = link {
                collect(&node.left, out);
                out.push_str(node.text);
                collect(&node.right, out);
            }
        }
        let mut out = String::with_capacity(self.byte_len());
        collect(&self.root, &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Text;
    use serde_json::json;

    fn assert_avl(link: &Link<'_>) -> (u8, Summary) {
        let Some(node) = link else {
            return (0, Summary::default());
        };
        assert!(!node.text.is_empty());
        let (lh, ls) = assert_avl(&node.left);
        let (rh, rs) = assert_avl(&node.right);
        assert!(lh.abs_diff(rh) <= 1, "unbalanced AVL: {lh} vs {rh}");
        assert_eq!(node.height, 1 + lh.max(rh));
        let expected = ls.add(Summary::of(node.text)).add(rs);
        assert_eq!(node.total, expected);
        (node.height, expected)
    }

    fn apply_reference(initial: &str, changes: &[Value]) -> Option<String> {
        let mut cur = Text::new(initial.to_owned());
        for change in changes {
            let replacement = change["text"].as_str()?;
            let Some(range) = change.get("range") else {
                if change.get("rangeLength").is_some() {
                    return None;
                }
                cur = Text::new(replacement.to_owned());
                continue;
            };
            let span = cur.offsets(range)?;
            let mut s = cur.source.clone();
            s.replace_range(span, replacement);
            cur = Text::new(s);
        }
        Some(cur.source)
    }

    #[test]
    fn rope_matches_reference_across_randomized_crlf_and_multibyte_batches() {
        let mut seed = 0x1234_5678_9abc_def0_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let pieces = ["", "a", "\r", "\n", "\r\n", "😀", "界", "x\r\ny", "e\u{301}\r"];
        for _ in 0..80 {
            let mut initial = String::new();
            for _ in 0..12 {
                initial.push_str(pieces[(next() as usize) % pieces.len()]);
            }
            let mut rope = Rope::new(&initial);
            let mut ref_text = Text::new(initial.clone());
            let mut batch = Vec::new();
            for _ in 0..40 {
                let lines = ref_text.source.split('\n').count().max(1);
                let l1 = (next() as usize) % (lines + 2);
                let c1 = (next() as usize) % 10;
                let l2 = l1 + ((next() as usize) % 3);
                let c2 = (next() as usize) % 10;
                let rep = pieces[(next() as usize) % pieces.len()];
                let range = json!({"start":{"line":l1,"character":c1},"end":{"line":l2,"character":c2}});
                let ref_span = ref_text.offsets(&range);
                let rope_span = rope.offsets(&range);
                assert_eq!(
                    rope_span.as_ref().map(|(r, _)| r.clone()),
                    ref_span,
                    "offset mismatch on {:?} range={range}",
                    ref_text.source
                );
                if let (Some(rs), Some((bs, u16_len))) = (ref_span, rope_span) {
                    let expected_u16 = ref_text.source[rs.clone()].encode_utf16().count();
                    assert_eq!(u16_len, expected_u16);
                    rope.replace(bs, rep);
                    assert_avl(&rope.root);
                    let mut next_src = ref_text.source.clone();
                    next_src.replace_range(rs, rep);
                    ref_text = Text::new(next_src);
                    batch.push(json!({"range": range, "rangeLength": expected_u16, "text": rep}));
                }
            }
            assert_eq!(rope.into_string(), ref_text.source);
            if !batch.is_empty() {
                let via_text = Text::new(initial.clone())
                    .changed(&batch)
                    .expect("valid batch");
                assert_eq!(Some(via_text.source), apply_reference(&initial, &batch));
            }
        }
    }
}
