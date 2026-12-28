//! Shape input builder for [`super::flat_record_vectors`].

use nativeview_codec::{FlatRecordDesc, FlatRecordShape, FlatRecordTail, flat_record_words};

use super::super::probes::{probes, texts, typical};

/// Builds the inputs of one shape.
pub(super) struct Builder<'a> {
    pub(super) desc: &'a FlatRecordDesc,
    pub(super) shape: &'a FlatRecordShape,
}

impl Builder<'_> {
    fn start(&self) -> usize {
        usize::from(self.desc.header.is_some())
    }

    /// Word index of fixed field `name`.
    pub(super) fn word(&self, name: &str) -> usize {
        let at = self
            .shape
            .fields
            .iter()
            .position(|f| f.name == name)
            .unwrap_or(0);
        self.start() + flat_record_words(&self.shape.fields[..at])
    }

    /// Header and fixed fields; the list's count and offset are set for `items` items.
    fn fixed(&self, items: u32) -> Vec<u32> {
        let mut out = Vec::new();
        if self.desc.header.is_some() {
            out.push(self.shape.tag);
        }
        for (i, f) in self.shape.fields.iter().enumerate() {
            out.extend((0..f.words).map(|_| typical(f, i as u32)));
        }
        if let FlatRecordTail::List(l) = &self.shape.tail {
            let after = out.len() as u32;
            let count = self.word(l.count);
            out[count] = items;
            if let Some(offset) = l.offset {
                let offset = self.word(offset);
                out[offset] = after;
            }
        }
        out
    }

    fn with_items(&self, items: u32) -> Vec<u32> {
        let mut out = self.fixed(items);
        if let FlatRecordTail::List(l) = &self.shape.tail {
            for i in 0..items {
                // A long list repeats one item, so its vector stays short.
                let i = if items > 64 { 0 } else { i };
                for (k, f) in l.fields.iter().enumerate() {
                    let seed = if f.non_decreasing {
                        i
                    } else {
                        i * 7 + k as u32
                    };
                    out.extend((0..f.words).map(|w| typical(f, seed + w)));
                }
            }
        }
        out
    }

    fn with_text(&self, text: &[u8]) -> Vec<u32> {
        let mut out = self.fixed(0);
        nativeview_codec::write_flat_op_bytes_words(&mut out, text, usize::MAX);
        out
    }

    fn with_slices(&self, slices: &[&[u32]]) -> Vec<u32> {
        let mut out = self.fixed(0);
        if let FlatRecordTail::WordSlices(ws) = &self.shape.tail {
            let count_at = self.word(ws.count);
            out[count_at] = slices.len() as u32;
            let mut end = out.len() + slices.len();
            for slice in slices {
                end += slice.len();
                out.push(end as u32);
            }
            for slice in slices {
                out.extend_from_slice(slice);
            }
        }
        out
    }

    /// A valid record of this shape.
    pub(super) fn valid(&self) -> Vec<u32> {
        match &self.shape.tail {
            FlatRecordTail::None => self.fixed(0),
            FlatRecordTail::List(l) => {
                self.with_items(4.clamp(self.count_bounds(l.count).0, self.count_bounds(l.count).1))
            }
            FlatRecordTail::Str(_) => self.with_text(b"a.png"),
            FlatRecordTail::WordSlices(ws) => {
                let (min, max) = self.count_bounds(ws.count);
                let n = 2.clamp(min, max) as usize;
                let data: Vec<Vec<u32>> = (0..n)
                    .map(|i| vec![0x0102_0300 + i as u32, 0x0405_0600 + i as u32])
                    .collect();
                let refs: Vec<&[u32]> = data.iter().map(Vec::as_slice).collect();
                self.with_slices(&refs)
            }
        }
    }

    fn count_bounds(&self, count: &str) -> (u32, u32) {
        let range = self
            .shape
            .fields
            .iter()
            .find(|f| f.name == count)
            .and_then(|f| f.range);
        range.map_or((0, 0), |r| (r.min as u32, r.max as u32))
    }

    /// `(name, words)` of every input.
    pub(super) fn inputs(&self) -> Vec<(String, Vec<u32>)> {
        let shape = self.shape.name;
        let valid = self.valid();
        let mut out = vec![(format!("{shape}: valid"), valid.clone())];
        let set = |out: &mut Vec<(String, Vec<u32>)>, name: String, at: usize, word: u32| {
            let mut words = valid.clone();
            words[at] = word;
            out.push((name, words));
        };
        if let Some(h) = &self.desc.header {
            let reserved = h.reserved_mask();
            if reserved != 0 {
                for bit in [reserved.trailing_zeros(), 31 - reserved.leading_zeros()] {
                    set(
                        &mut out,
                        format!("{shape}: reserved bit {bit}"),
                        0,
                        valid[0] | 1 << bit,
                    );
                }
            }
            for f in h.fields {
                for v in 1..=f.max {
                    set(
                        &mut out,
                        format!("{shape}: {} {v}", f.name),
                        0,
                        valid[0] | v << f.shift,
                    );
                }
                if f.max + 1 < 1 << f.bits {
                    set(
                        &mut out,
                        format!("{shape}: {} over max", f.name),
                        0,
                        valid[0] | (f.max + 1) << f.shift,
                    );
                }
            }
        }
        for f in self.shape.fields {
            for (probe, word) in probes(f) {
                set(
                    &mut out,
                    format!("{shape}: {} {probe}", f.name),
                    self.word(f.name),
                    word,
                );
            }
        }
        if let FlatRecordTail::List(l) = &self.shape.tail {
            let stride = flat_record_words(l.fields);
            let count = valid[self.word(l.count)] as usize;
            let items = valid.len() - count * stride;
            for item in 0..count {
                for (i, f) in l.fields.iter().enumerate() {
                    let at = items + item * stride + flat_record_words(&l.fields[..i]);
                    let name = format!("{shape}: {} {item} {}", l.name, f.name);
                    let last = f.words as usize - 1;
                    for (probe, word) in probes(f) {
                        set(&mut out, format!("{name} {probe}"), at, word);
                        if last > 0 {
                            set(&mut out, format!("{name}[{last}] {probe}"), at + last, word);
                        }
                    }
                    for k in 1..last {
                        set(&mut out, format!("{name}[{k}] all bits"), at + k, u32::MAX);
                    }
                    if f.non_decreasing && item > 0 {
                        let before = valid[at - stride];
                        set(&mut out, format!("{name} repeats"), at, before);
                        set(
                            &mut out,
                            format!("{name} falls"),
                            at,
                            f32::from_bits(before).next_down().to_bits(),
                        );
                    }
                }
            }
            if let Some(offset) = l.offset {
                let (at, after) = (self.word(offset), valid[self.word(offset)]);
                set(
                    &mut out,
                    format!("{shape}: {offset} inside the fixed fields"),
                    at,
                    after - 1,
                );
                set(
                    &mut out,
                    format!("{shape}: {offset} one word late"),
                    at,
                    after + 1,
                );
                // Times 4 this is the right byte position modulo 2^32.
                set(
                    &mut out,
                    format!("{shape}: {offset} wraps"),
                    at,
                    after | 1 << 30,
                );
                let mut gap = valid.clone();
                gap[at] += 3;
                gap.splice(after as usize..after as usize, [7, 8, 9]);
                out.push((format!("{shape}: {offset} after other data"), gap));
            }
            let (min, max) = self.count_bounds(l.count);
            out.push((format!("{shape}: fewest {}s", l.name), self.with_items(min)));
            out.push((format!("{shape}: most {}s", l.name), self.with_items(max)));
            out.push((
                format!("{shape}: too many {}s", l.name),
                self.with_items(max + 1),
            ));
            if min > 0 {
                out.push((
                    format!("{shape}: too few {}s", l.name),
                    self.with_items(min - 1),
                ));
            }
        }
        if let FlatRecordTail::Str(s) = &self.shape.tail {
            for (name, text) in texts(s.max_bytes as usize, s.policy) {
                out.push((format!("{shape}: {name}"), self.with_text(&text)));
            }
            let len = self.start() + flat_record_words(self.shape.fields);
            for text in ["a", "ab", "abc"] {
                for byte in text.len()..4 {
                    let mut words = self.with_text(text.as_bytes());
                    words[len + 1] |= 1 << (byte * 8);
                    out.push((
                        format!("{shape}: padding byte {byte} of `{text}` set"),
                        words,
                    ));
                }
            }
            // A wrong length within the same word: the rest is no padding.
            for short in 0..4 {
                let mut words = self.with_text(b"abcd");
                words[len] = short;
                out.push((format!("{shape}: 4 bytes said to be {short}"), words));
            }
            for (name, word) in [
                ("one word short", 9),
                ("2^31", 1 << 31),
                ("2^32-1", u32::MAX),
            ] {
                let mut words = self.with_text(b"abcd");
                words[len] = word;
                out.push((format!("{shape}: length {name}"), words));
            }
        }
        if let FlatRecordTail::WordSlices(ws) = &self.shape.tail {
            let after = self.start() + flat_record_words(self.shape.fields);
            let count = valid[self.word(ws.count)] as usize;
            let data_start = after + count;
            let total = valid.len();
            if count > 0 {
                // Zero-length first slice (end[0] == data_start) and end inside end table.
                set(
                    &mut out,
                    format!("{shape}: {} 0 empty", ws.name),
                    after,
                    data_start as u32,
                );
                set(
                    &mut out,
                    format!("{shape}: {} 0 inside table", ws.name),
                    after,
                    (data_start - 1) as u32,
                );
                set(
                    &mut out,
                    format!("{shape}: {} 0 past end", ws.name),
                    after,
                    (total + 1) as u32,
                );
                set(
                    &mut out,
                    format!("{shape}: {} 0 2^31", ws.name),
                    after,
                    1 << 31,
                );
                set(
                    &mut out,
                    format!("{shape}: {} 0 2^32-1", ws.name),
                    after,
                    u32::MAX,
                );
                // Last end short of record length (trailing words).
                set(
                    &mut out,
                    format!("{shape}: {} last end short", ws.name),
                    after + count - 1,
                    (total - 1) as u32,
                );
            }
            if count >= 2 {
                let end0 = valid[after];
                set(
                    &mut out,
                    format!("{shape}: {} 1 empty", ws.name),
                    after + 1,
                    end0,
                );
                set(
                    &mut out,
                    format!("{shape}: {} 1 backwards", ws.name),
                    after + 1,
                    end0 - 1,
                );
            }
            let (min, max) = self.count_bounds(ws.count);
            let one = [3u32];
            let few: Vec<&[u32]> = vec![&one; min as usize];
            let most: Vec<&[u32]> = vec![&one; max as usize];
            let too_many: Vec<&[u32]> = vec![&one; (max + 1) as usize];
            out.push((
                format!("{shape}: fewest {}s", ws.name),
                self.with_slices(&few),
            ));
            out.push((
                format!("{shape}: most {}s", ws.name),
                self.with_slices(&most),
            ));
            out.push((
                format!("{shape}: too many {}s", ws.name),
                self.with_slices(&too_many),
            ));
            if min > 0 {
                let too_few: Vec<&[u32]> = vec![&one; (min - 1) as usize];
                out.push((
                    format!("{shape}: too few {}s", ws.name),
                    self.with_slices(&too_few),
                ));
            }
            // Exact max_slice_words and one word over max_slice_words (repeated word compresses tightly).
            if max >= 1 {
                let max_slice = vec![3u32; ws.max_slice_words as usize];
                let over_slice = vec![3u32; ws.max_slice_words as usize + 1];
                let pad = min.saturating_sub(1) as usize;
                let mut at_max: Vec<&[u32]> = vec![&one; pad];
                at_max.push(&max_slice);
                let mut over_max: Vec<&[u32]> = vec![&one; pad];
                over_max.push(&over_slice);
                out.push((
                    format!("{shape}: {} at max words", ws.name),
                    self.with_slices(&at_max),
                ));
                out.push((
                    format!("{shape}: {} over max words", ws.name),
                    self.with_slices(&over_max),
                ));
            }
        }
        for words in 0..valid.len() {
            out.push((
                format!("{shape}: first {words} words"),
                valid[..words].to_vec(),
            ));
        }
        let mut long = valid;
        long.push(0);
        out.push((format!("{shape}: trailing word"), long));
        out
    }
}
