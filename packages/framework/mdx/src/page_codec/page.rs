//! Binary encoding/decoding for [`CompiledPage`] and [`Frontmatter`].

use std::collections::BTreeMap;

use nativeview_codec::{ByteReader, ByteWriter};

use crate::api::StoredCodeRefs;
use crate::ast::{CompiledPage, Frontmatter, LiveBlock, TocHeading};

use super::blocks::{read_blocks, write_blocks};
use super::{
    PAGE_MAGIC, PAGE_VERSION, PageCodecError, begin_envelope, finish_envelope, open_envelope,
    read_compact_string, read_count, read_opt_compact_string, read_usize, write_compact_str,
    write_count, write_opt_compact_str, write_usize,
};

pub(crate) fn encode_page(page: &CompiledPage) -> Result<Vec<u8>, PageCodecError> {
    let mut w = begin_envelope(PAGE_MAGIC, PAGE_VERSION, 512 + page.plain_text.len());
    write_compact_str(&mut w, &page.route)?;
    write_compact_str(&mut w, &page.source_path)?;
    write_frontmatter(&mut w, &page.frontmatter)?;
    write_compact_str(&mut w, &page.title)?;
    write_compact_str(&mut w, &page.description)?;

    write_toc(&mut w, &page.toc)?;

    write_blocks(&mut w, &page.blocks)?;

    write_count(&mut w, page.live_blocks.len())?;
    for lb in &page.live_blocks {
        write_compact_str(&mut w, &lb.id)?;
        write_compact_str(&mut w, &lb.lang)?;
        write_opt_compact_str(&mut w, lb.title.as_deref())?;
        write_compact_str(&mut w, &lb.code)?;
        write_usize(&mut w, lb.line)?;
    }

    write_compact_str(&mut w, &page.plain_text)?;
    w.write_bool(page.code_refs.is_some());
    if let Some(refs) = &page.code_refs {
        refs.encode(&mut w, &[])?;
    }
    Ok(finish_envelope(w))
}

pub(crate) fn decode_page(bytes: &[u8]) -> Result<CompiledPage, PageCodecError> {
    let mut r = open_envelope(bytes, PAGE_MAGIC, PAGE_VERSION)?;
    let route = read_compact_string(&mut r)?;
    let source_path = read_compact_string(&mut r)?;
    let frontmatter = read_frontmatter(&mut r)?;
    let title = read_compact_string(&mut r)?;
    let description = read_compact_string(&mut r)?;

    let toc = read_toc(&mut r)?;
    let blocks = read_blocks(&mut r, 0)?;

    let live_count = read_count(&mut r, 5)?;
    let mut live_blocks = Vec::with_capacity(live_count);
    for _ in 0..live_count {
        live_blocks.push(LiveBlock {
            id: read_compact_string(&mut r)?,
            lang: read_compact_string(&mut r)?,
            title: read_opt_compact_string(&mut r)?,
            code: read_compact_string(&mut r)?,
            line: read_usize(&mut r)?,
        });
    }

    let plain_text = read_compact_string(&mut r)?;
    let code_refs = if r.read_bool()? {
        Some(StoredCodeRefs::decode(&mut r, &[])?)
    } else {
        None
    };
    r.finish()?;

    Ok(CompiledPage {
        route,
        source_path,
        frontmatter,
        title,
        description,
        toc,
        blocks,
        live_blocks,
        plain_text,
        code_refs,
    })
}

pub(crate) fn write_toc(w: &mut ByteWriter, toc: &[TocHeading]) -> Result<(), PageCodecError> {
    write_count(w, toc.len())?;
    for h in toc {
        w.write_u8(h.level);
        write_compact_str(w, &h.id)?;
        write_compact_str(w, &h.text)?;
        write_usize(w, h.line)?;
    }
    Ok(())
}

pub(crate) fn read_toc(r: &mut ByteReader<'_>) -> Result<Vec<TocHeading>, PageCodecError> {
    let count = read_count(r, 4)?;
    let mut toc = Vec::with_capacity(count);
    for _ in 0..count {
        toc.push(TocHeading {
            level: r.read_u8()?,
            id: read_compact_string(r)?,
            text: read_compact_string(r)?,
            line: read_usize(r)?,
        });
    }
    Ok(toc)
}

pub(crate) fn write_frontmatter(
    w: &mut ByteWriter,
    fm: &Frontmatter,
) -> Result<(), PageCodecError> {
    write_opt_compact_str(w, fm.title.as_deref())?;
    write_opt_compact_str(w, fm.description.as_deref())?;
    match fm.order {
        Some(v) => {
            w.write_bool(true);
            w.write_i64(v);
        }
        None => w.write_bool(false),
    }
    write_opt_compact_str(w, fm.badge.as_deref())?;
    write_opt_compact_str(w, fm.icon.as_deref())?;
    w.write_bool(fm.toc);
    w.write_bool(fm.draft);
    write_opt_compact_str(w, fm.canonical.as_deref())?;

    write_count(w, fm.tags.len())?;
    for tag in &fm.tags {
        write_compact_str(w, tag)?;
    }

    write_count(w, fm.meta.len())?;
    for (k, v) in &fm.meta {
        write_compact_str(w, k)?;
        write_compact_str(w, v)?;
    }

    write_count(w, fm.arrays.len())?;
    for (k, arr) in &fm.arrays {
        write_compact_str(w, k)?;
        write_count(w, arr.len())?;
        for item in arr {
            write_compact_str(w, item)?;
        }
    }
    Ok(())
}

pub(crate) fn read_frontmatter(r: &mut ByteReader<'_>) -> Result<Frontmatter, PageCodecError> {
    let title = read_opt_compact_string(r)?;
    let description = read_opt_compact_string(r)?;
    let order = if r.read_bool()? {
        Some(r.read_i64()?)
    } else {
        None
    };
    let badge = read_opt_compact_string(r)?;
    let icon = read_opt_compact_string(r)?;
    let toc = r.read_bool()?;
    let draft = r.read_bool()?;
    let canonical = read_opt_compact_string(r)?;

    let tag_count = read_count(r, 1)?;
    let mut tags = Vec::with_capacity(tag_count);
    for _ in 0..tag_count {
        tags.push(read_compact_string(r)?);
    }

    let meta_count = read_count(r, 2)?;
    let mut meta = BTreeMap::new();
    for _ in 0..meta_count {
        let k = read_compact_string(r)?;
        let v = read_compact_string(r)?;
        meta.insert(k, v);
    }

    let arr_count = read_count(r, 2)?;
    let mut arrays = BTreeMap::new();
    for _ in 0..arr_count {
        let k = read_compact_string(r)?;
        let item_count = read_count(r, 1)?;
        let mut items = Vec::with_capacity(item_count);
        for _ in 0..item_count {
            items.push(read_compact_string(r)?);
        }
        arrays.insert(k, items);
    }

    Ok(Frontmatter {
        title,
        description,
        order,
        badge,
        icon,
        toc,
        draft,
        canonical,
        tags,
        meta,
        arrays,
    })
}
