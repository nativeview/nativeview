//! Validate selected outlines, close over components, then rewrite their glyph references.
use super::{BTreeMap, HashMap, glyph_range, read_be_i16, read_be_u16};

// OpenType maxp limits composite nesting to 16. Bound recursion independently of input maxp.
const MAX_DEPTH: u16 = 16;

#[derive(Default)]
pub(super) struct Outline<'a> {
    bytes: &'a [u8],
    components: Vec<(usize, u16)>,
    depth: u16,
    invalid: bool,
}

impl Outline<'_> {
    pub(super) fn write(&self, out: &mut Vec<u8>, ids: &HashMap<u16, u16>) -> Option<()> {
        if self.invalid {
            return Some(());
        }
        let base = out.len();
        out.extend_from_slice(self.bytes);
        for &(offset, gid) in &self.components {
            out.get_mut(base + offset..base + offset + 2)?
                .copy_from_slice(&ids.get(&gid)?.to_be_bytes());
        }
        out.resize(out.len().next_multiple_of(4), 0);
        Some(())
    }
}

pub(super) struct Outlines<'a> {
    glyf: &'a [u8],
    loca: &'a [u8],
    format: i16,
    pub(super) count: u16,
}

impl<'a> Outlines<'a> {
    /// Validates the entire offset sequence before references are followed or bytes are copied.
    pub(super) fn new(glyf: &'a [u8], loca: &'a [u8], format: i16, count: u16) -> Option<Self> {
        for gid in 0..count {
            let (start, end) = glyph_range(loca, format, gid)?;
            if (gid == 0 && start != 0) || end > glyf.len() {
                return None;
            }
        }
        Some(Self {
            glyf,
            loca,
            format,
            count,
        })
    }

    pub(super) fn collect(
        &self,
        ids: impl Iterator<Item = u16>,
    ) -> Option<BTreeMap<u16, Outline<'a>>> {
        let mut selected = BTreeMap::new();
        for gid in std::iter::once(0).chain(ids) {
            self.visit(gid, &mut selected, 0)?;
        }
        Some(selected)
    }

    fn visit(&self, gid: u16, selected: &mut BTreeMap<u16, Outline<'a>>, depth: u16) -> Option<()> {
        if gid >= self.count || depth > MAX_DEPTH {
            return None;
        }
        if selected.contains_key(&gid) {
            return Some(());
        }
        let (start, end) = glyph_range(self.loca, self.format, gid)?;
        let bytes = self.glyf.get(start..end)?;
        let mut outline = Outline {
            bytes,
            ..Outline::default()
        };
        if !bytes.is_empty() {
            bytes.get(..10)?;
            match read_be_i16(bytes, 0)? {
                0 => {}
                n if n > 0 => validate_simple(bytes, n as usize)?,
                _ => {
                    outline.components = components(bytes)?;
                    // A back edge finds this unresolved entry. Keep the affected metrics but
                    // substitute empty outlines all the way up the cycle's dependency chain.
                    selected.insert(
                        gid,
                        Outline {
                            invalid: true,
                            ..Outline::default()
                        },
                    );
                    for &(_, child) in &outline.components {
                        self.visit(child, selected, depth + 1)?;
                        let nested = selected.get(&child)?;
                        outline.invalid |= nested.invalid;
                        outline.depth = outline.depth.max(nested.depth + 1);
                    }
                    if outline.depth > MAX_DEPTH {
                        return None;
                    }
                }
            }
        }
        selected.insert(gid, outline);
        Some(())
    }
}

fn instructions(bytes: &[u8], pos: usize) -> Option<usize> {
    let end = pos + 2 + usize::from(read_be_u16(bytes, pos)?);
    (end <= bytes.len()).then_some(end)
}

fn validate_simple(bytes: &[u8], contours: usize) -> Option<()> {
    let mut points = 0;
    for i in 0..contours {
        let end = usize::from(read_be_u16(bytes, 10 + 2 * i)?);
        if end < points {
            return None;
        }
        points = end + 1;
    }
    let mut pos = instructions(bytes, 10 + 2 * contours)?;
    let mut coords = 0;
    while points > 0 {
        let flags = *bytes.get(pos)?;
        pos += 1;
        let mut run = 1;
        if flags & 8 != 0 {
            run += usize::from(*bytes.get(pos)?);
            pos += 1;
        }
        points = points.checked_sub(run)?;
        for (short, same) in [(2, 16), (4, 32)] {
            coords += run
                * if flags & short != 0 {
                    1
                } else if flags & same == 0 {
                    2
                } else {
                    0
                };
        }
    }
    (pos + coords <= bytes.len()).then_some(())
}

fn components(bytes: &[u8]) -> Option<Vec<(usize, u16)>> {
    let mut refs = Vec::new();
    let mut pos = 10;
    let mut hints = false;
    loop {
        let flags = read_be_u16(bytes, pos)?;
        let gid = read_be_u16(bytes, pos + 2)?;
        refs.push((pos + 2, gid));
        if refs.len() > usize::from(u16::MAX) {
            return None;
        }
        pos += 4 + if flags & 1 != 0 { 4 } else { 2 };
        pos += match flags & (0x08 | 0x40 | 0x80) {
            0 => 0,
            0x08 => 2,
            0x40 => 4,
            0x80 => 8,
            _ => return None,
        };
        if pos > bytes.len() {
            return None;
        }
        hints |= flags & 0x100 != 0;
        if flags & 0x20 == 0 {
            break;
        }
    }
    if hints {
        instructions(bytes, pos)?;
    }
    Some(refs)
}
