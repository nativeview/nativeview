//! Chunks: splitting a program into several files that import from one another.

mod dynamic;

pub(super) use dynamic::write_dynamic_splits;

use super::*;

/// One requested chunk and what its entry point reaches.
pub(super) struct ChunkPlan<'a> {
    /// The name the chunk is requested, written and served under.
    pub(super) name: &'a str,
    /// The item the chunk exists to hold, which is never moved into the shared chunk.
    pub(super) root: &'a JsName,
    /// Every item the entry point reaches, and which item first reached each one.
    pub(super) reachable: Vec<JsName>,
    pub(super) parents: HashMap<JsName, JsName>,
}

/// Writes one file per requested chunk beside `path`, plus the shared chunk when two chunks reach
/// a common item.
///
/// # How the split is decided
///
/// Reachability is already a pure walk over the item table, so a chunk is one more walk from one
/// more root. Every name reached that way gets exactly one owner:
///
/// 1. a name that is some chunk's entry point belongs to that chunk, so `<name>.js` always exports
///    the entry the caller asked it for;
/// 2. a name only one chunk reaches belongs to that chunk;
/// 3. a name two or more chunks reach belongs to the shared chunk;
/// 4. an [`ItemKind::Import`] is the exception: it is replicated into every chunk that reaches it
///    rather than owned by one. An import *declares* a binding the module has to have, so moving
///    one into the shared chunk would leave a chunk calling `__rt.foo(..)` with no `__rt`.
///
/// A chunk then imports every name its own items mention that another chunk owns, and the owner
/// exports it. The shared chunk is closed under references, because everything an item two chunks
/// reach can reach is also reached by both, so it never imports from a chunk and the module graph
/// has no cycles.
///
/// The file the compiler was asked for is written as it always was: a split is an *extra*
/// emission, which is what keeps `--emit=obj` runnable and leaves an unsplit build untouched.
pub(super) fn write_chunks(sess: &Session, table: &BTreeMap<JsName, LinkItem>, path: &Path) {
    let opts = crate::opts::get();

    let mut plans: Vec<ChunkPlan<'_>> = Vec::with_capacity(opts.chunks.len());
    for (name, entry) in &opts.chunks {
        let Some(root) = entry_item(table, entry) else {
            sess.dcx().err(format!(
                "`-Cllvm-args=js-chunk={name}:{entry}` names no item in this program; the entry \
                 point of a chunk is an exported item's name, spelled exactly"
            ));
            continue;
        };
        let (reachable, parents) = reach_from(table, std::slice::from_ref(root));
        plans.push(ChunkPlan { name, root, reachable, parents });
    }
    if plans.len() != opts.chunks.len() {
        return;
    }

    // Rule 1 comes last so that an entry another chunk also reaches stays in its own chunk; the
    // chunk that reaches it then imports it, like any other name it does not own.
    let shared = plans.len();
    let mut owner: BTreeMap<&JsName, usize> = BTreeMap::new();
    for (index, plan) in plans.iter().enumerate() {
        for name in &plan.reachable {
            let Some((name, item)) = table.get_key_value(name) else { continue };
            if item.kind == ItemKind::Import {
                continue;
            }
            owner.entry(name).and_modify(|at| *at = if *at == index { index } else { shared }).or_insert(index);
        }
    }
    for (index, plan) in plans.iter().enumerate() {
        owner.insert(plan.root, index);
    }

    // Zombies once each, reported by the first chunk that reaches the item, so that the chain
    // walks back to an entry point the caller asked for.
    let mut reported = BTreeSet::new();
    for plan in &plans {
        report_zombies(sess, table, &plan.reachable, &plan.parents, Some(plan.name), &mut reported);
    }

    let mut names: Vec<Vec<JsName>> = vec![Vec::new(); shared + 1];
    for (name, at) in &owner {
        names[*at].push((*name).clone());
    }
    // The owned names decide what the unit holds; the imports it reaches come with them, because
    // an import belongs to every unit that mentions what it binds. They carry no references of
    // their own, so nothing below has to tell them apart from what the unit owns.
    for (at, owned) in names.iter_mut().enumerate() {
        owned.extend(replicated_imports(table, &owner, at));
    }

    // Every unit's cross-file imports, and every unit's extra exports, in one pass over the
    // references of the items each unit owns.
    let mut imported: Vec<BTreeMap<usize, BTreeSet<&str>>> = vec![BTreeMap::new(); shared + 1];
    let mut exported: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); shared + 1];
    for (at, owned) in names.iter().enumerate() {
        for name in owned {
            let Some(item) = table.get(name) else { continue };
            for referenced in &item.refs {
                let Some(&from) = owner.get(referenced) else { continue };
                if from == at {
                    continue;
                }
                let name = table.get_key_value(referenced).map_or(referenced.as_str(), |(name, _)| name.as_str());
                imported[at].entry(from).or_default().insert(name);
                exported[from].insert(name);
            }
        }
    }

    let label = |at: usize| match at == shared {
        true => opts.shared_chunk.as_str(),
        false => plans[at].name,
    };

    // The synthesized imports and the stubs are owned here, because a unit borrows its items.
    let crossings: Vec<Vec<LinkItem>> = imported
        .iter()
        .map(|from| {
            from.iter()
                .map(|(at, names)| cross_chunk_import(label(*at), names))
                .collect()
        })
        .collect();
    let stubs: Vec<Vec<LinkItem>> =
        names.iter().map(|owned| stub_missing(table, owned)).collect();

    let mut units = Vec::with_capacity(shared + 1);
    for (at, owned) in names.iter().enumerate() {
        // The shared chunk is written only when there is something to share: its absence is how
        // jsc-build reads "two chunks had nothing in common".
        if at == shared && owned.is_empty() {
            continue;
        }
        let mut items = order(table, owned);
        items.splice(0..0, crossings[at].iter());
        items.extend(stubs[at].iter());
        units.push(Unit {
            label: label(at).to_owned(),
            path: Some(path.with_file_name(format!("{}.js", label(at)))),
            items,
            exports: exported[at].clone(),
        });
    }

    for (unit, text) in units.iter().zip(print_units(sess, &units)) {
        let Some(path) = &unit.path else { continue };
        if let Err(err) = fs::write(path, text.as_bytes()) {
            sess.dcx().err(format!("error writing `{}`: {err}", path.display()));
        }
    }
}

/// The item a `js-chunk=<name>:<entry>` names, by the exact spelling the caller used.
///
/// An exported item's JavaScript name *is* its symbol name (see `naming.rs`), so the usual case is
/// a direct hit. The fallback covers an item whose emitted name and fixed name differ.
pub(super) fn entry_item<'a>(table: &'a BTreeMap<JsName, LinkItem>, entry: &str) -> Option<&'a JsName> {
    let name = JsName::new(entry.to_owned());
    if let Some((name, _)) = table.get_key_value(&name) {
        return Some(name);
    }
    table
        .iter()
        .find(|(_, item)| item.linkage.fixed_name.as_deref() == Some(entry))
        .map(|(name, _)| name)
}

/// The `import { .. } from "./<chunk>.js"` one chunk reaches another chunk's items through.
///
/// The specifier is **relative**, and deliberately: every chunk is published into one directory, so
/// a sibling path is correct wherever the files are served from and needs no import map entry to
/// resolve. The bare chunk name would need one, and the prefix that map is written with belongs to
/// the build tool rather than to the compiler, which never learns it.
///
/// The names are the items' own long ones. The item rename is a text pass that runs over this
/// declaration like any other, so both ends of the import come out spelled the same way.
pub(super) fn cross_chunk_import(chunk: &str, names: &BTreeSet<&str>) -> LinkItem {
    let source = format!("./{chunk}.js");
    cross_chunk_import_spec(&source, names)
}

pub(super) fn cross_chunk_import_spec(source: &str, names: &BTreeSet<&str>) -> LinkItem {
    let named: Vec<(String, String)> =
        names.iter().map(|name| ((*name).to_owned(), (*name).to_owned())).collect();
    let decl = jsast::import_named(named, source.to_owned());
    let style = match crate::opts::get().minify {
        true => jsast::Style::Compact,
        false => jsast::Style::Readable,
    };
    LinkItem {
        name: JsName::new(format!("$chunk${source}")),
        kind: ItemKind::Import,
        js: jsast::program_to_string_styled(std::slice::from_ref(&decl), style),
        refs: Default::default(),
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage: Linkage::internal(),
        debug_path: source.to_owned(),
        map: ItemMap::default(),
        dts: None,
    }
}

/// The import declarations the unit at `at` needs, which belong to every unit that reaches them.
///
/// An import is not owned by one chunk (see [`write_chunks`]), so it is picked up here from the
/// references of the items the unit does own.
pub(super) fn replicated_imports(
    table: &BTreeMap<JsName, LinkItem>,
    owner: &BTreeMap<&JsName, usize>,
    at: usize,
) -> BTreeSet<JsName> {
    let mut wanted: BTreeSet<JsName> = BTreeSet::new();
    for (name, _) in owner.iter().filter(|(_, owned)| **owned == at) {
        let Some(item) = table.get(*name) else { continue };
        for referenced in &item.refs {
            if table.get(referenced).is_some_and(|item| item.kind == ItemKind::Import) {
                wanted.insert(referenced.clone());
            }
        }
    }
    wanted
}
