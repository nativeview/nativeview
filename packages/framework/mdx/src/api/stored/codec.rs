//! Compact binary form of stored analysis, sharing the `*.nv-page` primitives.

use std::collections::{BTreeMap, HashSet};

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};

use super::{CrateKeys, StoredCodeRefs, StoredCrate, StoredSpan, StoredTarget};
use crate::api::ApiLanguage;
#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
use crate::ast::CompiledPage;
use crate::ast::{Block, TocHeading};
use crate::highlight::HighlightedCode;
use crate::page_codec::{
    PageCodecError, read_blocks, read_compact_string, read_count, read_highlighted,
    read_opt_compact_string, read_toc, write_compact_str, write_count, write_opt_compact_str,
};
#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
use crate::page_codec::{write_blocks, write_highlighted, write_toc};

impl StoredCodeRefs {
    /// Writes the links, with those of the snippets `known` to the reader first and in order.
    pub(crate) fn encode(&self, w: &mut ByteWriter, known: &[u64]) -> Result<(), PageCodecError> {
        write_count(w, self.targets.len())?;
        for target in &self.targets {
            match target {
                StoredTarget::Api(language, route, anchor) => {
                    w.write_u8(0);
                    language.encode(w)?;
                    write_compact_str(w, route)?;
                    write_opt_compact_str(w, anchor.as_deref())?;
                }
                StoredTarget::Crate(name) => {
                    w.write_u8(1);
                    write_compact_str(w, name)?;
                }
                StoredTarget::Std(url) => {
                    w.write_u8(2);
                    write_compact_str(w, url)?;
                }
            }
        }
        for key in known {
            write_spans(w, self.snippets.get(key).map_or(&[], Vec::as_slice))?;
        }
        let known: HashSet<u64> = known.iter().copied().collect();
        let keyed = self.snippets.iter().filter(|(key, _)| !known.contains(key));
        write_count(w, keyed.clone().count())?;
        for (&key, spans) in keyed {
            w.write_u64(key);
            write_spans(w, spans)?;
        }
        write_count(w, self.inline.len())?;
        for (&key, &target) in &self.inline {
            w.write_u64(key);
            w.write_var_u32(target.map_or(0, |t| t + 1));
        }
        Ok(())
    }

    /// Reads links written by [`Self::encode`] with the same `known` snippets.
    pub(crate) fn decode(r: &mut ByteReader<'_>, known: &[u64]) -> Result<Self, PageCodecError> {
        let count = read_count(r, 2)?;
        let mut targets = Vec::with_capacity(count);
        for _ in 0..count {
            targets.push(match r.read_u8()? {
                0 => StoredTarget::Api(
                    ApiLanguage::decode(r)?,
                    read_compact_string(r)?,
                    read_opt_compact_string(r)?,
                ),
                1 => StoredTarget::Crate(read_compact_string(r)?),
                2 => StoredTarget::Std(read_compact_string(r)?),
                raw => {
                    return Err(PageCodecError::InvalidTag {
                        kind: "StoredTarget",
                        raw,
                    });
                }
            });
        }
        let mut snippets = BTreeMap::new();
        for &key in known {
            let spans = read_spans(r)?;
            if !spans.is_empty() {
                snippets.insert(key, spans);
            }
        }
        for _ in 0..read_count(r, 9)? {
            let key = r.read_u64()?;
            snippets.insert(key, read_spans(r)?);
        }
        let mut inline = BTreeMap::new();
        for _ in 0..read_count(r, 9)? {
            let key = r.read_u64()?;
            inline.insert(key, r.read_var_u32()?.checked_sub(1));
        }
        Ok(Self {
            targets,
            snippets,
            inline,
        })
    }
}

fn write_spans(w: &mut ByteWriter, spans: &[StoredSpan]) -> Result<(), PageCodecError> {
    write_count(w, spans.len())?;
    let mut pos = 0;
    for span in spans {
        let gap = |from: u32, to: u32| to.checked_sub(from).ok_or(PageCodecError::LenOverflow);
        w.write_var_u32(gap(pos, span.start)?);
        w.write_var_u32(gap(span.start, span.end)?);
        w.write_var_u32(span.target);
        pos = span.end;
    }
    Ok(())
}

fn read_spans(r: &mut ByteReader<'_>) -> Result<Vec<StoredSpan>, PageCodecError> {
    let advance = |pos: u32, by: u32| pos.checked_add(by).ok_or(PageCodecError::LenOverflow);
    let count = read_count(r, 3)?;
    let mut spans = Vec::with_capacity(count);
    let mut pos = 0u32;
    for _ in 0..count {
        let start = advance(pos, r.read_var_u32()?)?;
        let end = advance(start, r.read_var_u32()?)?;
        let target = r.read_var_u32()?;
        spans.push(StoredSpan { start, end, target });
        pos = end;
    }
    Ok(spans)
}

impl StoredCrate {
    pub(crate) fn encode(
        &self,
        w: &mut ByteWriter,
        keys: &CrateKeys,
    ) -> Result<(), PageCodecError> {
        self.refs.encode(w, &keys.signatures)?;
        for (blobs, keys) in [(&self.highlights, &keys.signatures), (&self.docs, &keys.docs)] {
            for key in keys {
                let bytes = blobs.get(key).map_or(&[][..], Vec::as_slice);
                write_count(w, bytes.len())?;
                w.write_raw(bytes);
            }
        }
        Ok(())
    }

    pub(crate) fn decode(
        r: &mut ByteReader<'_>,
        keys: &CrateKeys,
    ) -> Result<Self, PageCodecError> {
        let refs = StoredCodeRefs::decode(r, &keys.signatures)?;
        let mut blobs = |keys: &[u64]| {
            let mut out = BTreeMap::new();
            for &key in keys {
                let len = read_count(r, 1)?;
                if len > 0 {
                    out.insert(key, r.read_exact(len)?.to_vec());
                }
            }
            Ok::<_, PageCodecError>(out)
        };
        Ok(Self {
            refs,
            highlights: blobs(&keys.signatures)?,
            docs: blobs(&keys.docs)?,
        })
    }
}

#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
pub(super) fn encode_highlight(highlighted: &HighlightedCode) -> Result<Vec<u8>, PageCodecError> {
    let mut w = ByteWriter::with_capacity(32);
    write_highlighted(&mut w, highlighted)?;
    Ok(w.into_bytes())
}

pub(super) fn decode_highlight(
    bytes: &[u8],
    code: &str,
) -> Result<HighlightedCode, PageCodecError> {
    let mut r = ByteReader::new(bytes);
    let highlighted = read_highlighted(&mut r, code)?;
    r.finish()?;
    Ok(highlighted)
}

#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
pub(super) fn encode_docs(page: &CompiledPage) -> Result<Vec<u8>, PageCodecError> {
    let mut w = ByteWriter::with_capacity(128);
    write_toc(&mut w, &page.toc)?;
    write_blocks(&mut w, &page.blocks)?;
    Ok(w.into_bytes())
}

#[cfg_attr(feature = "compile", allow(dead_code))]
pub(super) fn decode_docs(bytes: &[u8]) -> Result<(Vec<TocHeading>, Vec<Block>), PageCodecError> {
    let mut r = ByteReader::new(bytes);
    let docs = (read_toc(&mut r)?, read_blocks(&mut r, 0)?);
    r.finish()?;
    Ok(docs)
}
