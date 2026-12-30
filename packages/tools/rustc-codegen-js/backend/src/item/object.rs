//! The object file: how a codegen unit's items are written into the JavaScript it emits, and read
//! back at link time.

use super::*;

/// An item read back out of an object file: the same shape as a [`JsItem`], with the declaration
/// as already-printed text and the zombie spans flattened to strings.
#[derive(Clone, Debug)]
pub(crate) struct LinkItem {
    pub(crate) name: JsName,
    pub(crate) kind: ItemKind,
    /// The printed declaration, spliced verbatim into the output. Never re-parsed.
    pub(crate) js: String,
    pub(crate) refs: BTreeSet<JsName>,
    pub(crate) zombies: Vec<FlatZombie>,
    pub(crate) seeds: Vec<crate::ir::ByteSeed>,
    pub(crate) ir: Option<crate::ir::IrItem>,
    pub(crate) linkage: Linkage,
    pub(crate) debug_path: String,
    /// The source map entries for `js`, relative to its first line. Empty unless source maps were
    /// on when the object was written.
    pub(crate) map: ItemMap,
    /// The item's TypeScript signature, or `None` for one that has none.
    pub(crate) dts: Option<crate::dts::Dts>,
}

impl LinkItem {
    #[cfg(test)]
    pub(crate) fn for_test(
        name: &str,
        kind: ItemKind,
        js: &str,
        refs: &[&str],
        linkage: Linkage,
    ) -> LinkItem {
        LinkItem {
            name: JsName::new(name.to_owned()),
            kind,
            js: js.to_owned(),
            refs: refs.iter().map(|name| JsName::new((*name).to_owned())).collect(),
            zombies: Vec::new(),
            seeds: Vec::new(),
            ir: None,
            linkage,
            debug_path: name.to_owned(),
            map: ItemMap::default(),
            dts: None,
        }
    }

    /// The item's JavaScript with its header comment stripped.
    ///
    /// This is the form two definitions of the same instantiation are compared in. The comment
    /// holds a def path, and a def path is spelled *relative to the crate that printed it*: `core`
    /// codegens `<u32 as ops::bit::Shl>::shl` and a downstream crate codegens the very same body as
    /// `<u32 as core::ops::Shl>::shl`. That disagreement is about naming, not about code, and it
    /// would otherwise be reported as a miscompilation on every link against real `core`.
    pub(crate) fn code(&self) -> &str {
        let mut rest = self.js.as_str();
        loop {
            let trimmed = rest.trim_start_matches(['\n', '\r']);
            if !trimmed.starts_with("//") {
                return trimmed;
            }
            rest = match trimmed.find('\n') {
                Some(end) => &trimmed[end..],
                None => return "",
            };
        }
    }
}

/// A zombie without its span.
#[derive(Clone, Debug)]
pub(crate) struct FlatZombie {
    pub(crate) loc: String,
    pub(crate) message: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SerObject {
    pub(super) types: crate::ir::TypeTable,
    pub(super) items: Vec<SerItem>,
    pub(super) wbg_sections: Vec<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SerItem {
    pub(super) name: String,
    pub(super) kind: ItemKind,
    /// Byte offset of the item's JavaScript within the object file's body.
    pub(super) start: u32,
    pub(super) len: u32,
    pub(super) refs: Vec<String>,
    pub(super) zombies: Vec<SerZombie>,
    pub(super) seeds: Vec<crate::ir::ByteSeed>,
    pub(super) ir: Option<crate::ir::IrItem>,
    pub(super) fixed_name: Option<String>,
    pub(super) root: bool,
    pub(super) exported: bool,
    pub(super) debug_path: String,
    pub(super) map: ItemMap,
    pub(super) dts: Option<crate::dts::Dts>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SerZombie {
    pub(super) loc: String,
    pub(super) message: String,
}

/// Renders a codegen unit's items as an object file: runnable JavaScript plus the item table.
pub(crate) fn write_object(
    prologue: &str,
    items: &[JsItem],
    types: &crate::ir::TypeTable,
    wbg_sections: &[Vec<u8>],
    comments: bool,
) -> Result<String, postcard::Error> {
    let mut body = String::new();
    body.push_str(prologue);

    let mut table = Vec::with_capacity(items.len());
    for item in items {
        let (js, mappings) = item.to_js_mapped(comments);
        let start = body.len();
        body.push_str(&js);
        table.push(SerItem {
            name: item.name.as_str().to_owned(),
            kind: item.kind,
            start: start as u32,
            len: js.len() as u32,
            refs: item.refs.iter().map(|r| r.as_str().to_owned()).collect(),
            zombies: item
                .zombies
                .iter()
                .map(|z| SerZombie {
                    loc: z.loc.clone(),
                    message: z.message.clone(),
                })
                .collect(),
            seeds: item.seeds.clone(),
            ir: item.ir.clone(),
            fixed_name: item.linkage.fixed_name.clone(),
            root: item.linkage.root,
            exported: item.linkage.exported,
            debug_path: item.debug_path.clone(),
            map: ItemMap::of(mappings),
            dts: item.dts.clone(),
        });
    }

    let obj = SerObject {
        types: types.clone(),
        items: table,
        wbg_sections: wbg_sections.to_vec(),
    };
    // A postcard tuple concatenates its fields. Encode directly into one buffer while
    // retaining the separate version prefix consumed by read_object.
    let encoded = postcard::to_allocvec(&(FORMAT_VERSION, obj))?;
    let payload = base64::engine::general_purpose::STANDARD.encode(encoded);
    Ok(format!("{body}{FOOTER_PREFIX}{payload}\n"))
}

/// Renders items as a finished program: runnable JavaScript, no item table.
///
/// The banner, declaration joining and source line tracking are independent. In
/// particular omitting a banner must not implicitly disable source maps.
pub(crate) fn write_program(
    prologue: &str,
    items: &[&LinkItem],
    join_bindings: bool,
    collect_starts: bool,
) -> (String, Vec<u32>) {
    let mut out = String::from(prologue);
    let mut line = out.matches('\n').count() as u32;
    let mut starts = Vec::new();
    let mut previous = None;
    for item in items {
        let keyword = if join_bindings && item.kind.is_binding() {
            ["const ", "let "].into_iter().find(|kw| item.js.starts_with(kw))
        } else {
            None
        };
        if let Some(prefix) = keyword
            && previous == keyword
            && out.ends_with(";\n")
        {
            out.truncate(out.len() - 2);
            if collect_starts {
                line -= 1;
            }
            out.push(',');
            out.push_str(&item.js[prefix.len()..]);
        } else {
            out.push_str(&item.js);
        }
        if collect_starts {
            starts.push(line);
            line += item.js.matches('\n').count() as u32;
        }
        previous = keyword;
    }
    (out, starts)
}

pub(crate) struct ParsedObject {
    pub(crate) types: crate::ir::TypeTable,
    pub(crate) items: Vec<LinkItem>,
    pub(crate) wbg_sections: Vec<Vec<u8>>,
}

/// Reads an object file's item table back, slicing each declaration out of the body.
///
/// Returns `Ok(None)` for text with no footer — an object some other backend wrote, or one of
/// ours that was already pruned down to a finished program. A footer this backend cannot read is
/// an error rather than a `None`: dropping every item of a stale rlib on the floor would report
/// itself as a program missing half of `core`.
pub(crate) fn read_object(text: &str) -> Result<Option<ParsedObject>, String> {
    let Some(marker) = text.rfind(FOOTER_PREFIX) else {
        return Ok(None);
    };
    // The marker has to start a line, or it is JavaScript that merely looks like a footer.
    if marker != 0 && !text[..marker].ends_with('\n') {
        return Ok(None);
    }
    let body = &text[..marker];
    let payload = text[marker + FOOTER_PREFIX.len()..].trim_end();

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|err| format!("corrupt rcgjs item table (base64: {err})"))?;
    let (version, rest) = postcard::take_from_bytes::<u16>(&bytes)
        .map_err(|err| format!("corrupt rcgjs item table (postcard: {err})"))?;
    if version != FORMAT_VERSION {
        return Err(format!(
            "this object holds an rcgjs item table in format {version}, and this backend reads \
             format {FORMAT_VERSION}: it was written by another build of the backend. Rebuild \
             everything this program links against, the sysroot included \
             (`scripts/build_sysroot.sh --clean`)"
        ));
    }
    let obj: SerObject = postcard::from_bytes(rest)
        .map_err(|err| format!("corrupt rcgjs item table (postcard: {err})"))?;

    let mut items = Vec::with_capacity(obj.items.len());
    for entry in obj.items {
        let start = entry.start as usize;
        let end = start + entry.len as usize;
        let js = body
            .get(start..end)
            .ok_or_else(|| format!("rcgjs item `{}` points outside the object body", entry.name))?;
        let kind = entry.kind;
        let mut zombies = Vec::with_capacity(entry.zombies.len());
        for z in entry.zombies {
            zombies.push(FlatZombie { loc: z.loc, message: z.message });
        }
        items.push(LinkItem {
            name: JsName::new(entry.name),
            kind,
            js: js.to_owned(),
            refs: entry.refs.into_iter().map(JsName::new).collect(),
            zombies,
            seeds: entry.seeds,
            ir: entry.ir,
            linkage: Linkage {
                fixed_name: entry.fixed_name,
                root: entry.root,
                exported: entry.exported,
            },
            debug_path: entry.debug_path,
            map: entry.map,
            dts: entry.dts,
        });
    }
    Ok(Some(ParsedObject { types: obj.types, items, wbg_sections: obj.wbg_sections }))
}

#[test]
fn object_footer_preserves_version_prefix_and_binary_sections() -> Result<(), String> {
    let sections = [vec![0, 0xff, 0x80], vec![]];
    let object = write_object(
        "// object\n",
        &[],
        &crate::ir::TypeTable::default(),
        &sections,
        false,
    )
    .map_err(|err| err.to_string())?;
    let parsed = read_object(&object)?.ok_or("missing object footer")?;
    assert_eq!(parsed.wbg_sections, sections);
    assert!(parsed.items.is_empty());
    Ok(())
}
