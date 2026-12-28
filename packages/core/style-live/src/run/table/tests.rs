use std::collections::HashSet;
use std::path::Path;

use super::*;

fn listed() -> impl Iterator<Item = &'static Function> {
    [
        builders::OF_BOTH, builders::OF_ONE, builders::VALIDATED,
        types::CONSTANTS, types::FUNCTIONS, types::OTHERS,
    ]
    .into_iter()
    .flatten()
    .copied()
    .flatten()
}

#[test]
fn nothing_is_listed_twice() {
    let mut names = HashSet::new();
    for f in listed() {
        assert!(names.insert((f.of, f.name)), "{}::{}", f.of, f.name);
    }
}

/// Names of the builders in the `impl` blocks of `of`: public methods that take `self` and return
/// `Self`.
fn builders_in(source: &str, of: &str, names: &mut HashSet<String>) {
    let source = source.split("#[cfg(test)]").next().unwrap_or_default();
    for block in source.split("\nimpl ").chain(source.split("\n        impl ")).skip(1) {
        let Some(body) = block.strip_prefix(of).and_then(|b| b.strip_prefix(" {")) else { continue };
        let indent = if of == "$ty" { "\n        }\n" } else { "\n}\n" };
        let body = body.split(indent).next().unwrap_or_default();
        for item in body.split("pub fn ").skip(1) {
            let signature = item.split('{').next().unwrap_or_default();
            let Some((name, rest)) = signature.split_once('(') else { continue };
            let rest = rest.trim_start();
            if (rest.starts_with("self") || rest.starts_with("mut self")) && signature.trim_end().ends_with("-> Self") {
                // `$name`: the body of a macro, whose names `state_builders_in` finds.
                if !name.starts_with('$') {
                    names.insert(name.split('<').next().unwrap_or_default().to_owned());
                }
            }
        }
    }
}

/// Names in `state_rule_builders! { on_hover, on_hover_with => InteractionState::HOVER; .. }`.
fn state_builders_in(source: &str, names: &mut HashSet<String>) {
    let Some((_, list)) = source.split_once("\nstate_rule_builders! {") else { return };
    let list = list.split("\n}\n").next().unwrap_or_default();
    let before = names.len();
    for pair in list.lines().filter_map(|line| line.trim().split_once(" => InteractionState::")) {
        names.extend(pair.0.split(", ").map(str::to_owned));
    }
    assert!(names.len() > before, "no names in `state_rule_builders!`");
}

/// The source files of a crate next to this one. None for a packaged crate, which stands alone.
fn sources_of(name: &str) -> Vec<String> {
    let mut open = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name).join("src")];
    let mut sources = Vec::new();
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                sources.push(std::fs::read_to_string(path).unwrap());
            }
        }
    }
    sources
}

/// A variant that is missing here would need a build for every edit that names it.
#[test]
fn every_variant_and_every_other_name_of_a_type_is_listed() {
    let sources: Vec<String> = ["abi", "store", "style", "tables"].into_iter().flat_map(sources_of).collect();
    let constants: HashSet<_> = types::CONSTANTS.iter().copied().flatten().map(|f| (f.of, f.name)).collect();
    let types: HashSet<_> = listed().map(|f| f.of).collect();
    let (mut missing, mut enums) = (Vec::new(), 0);
    for source in &sources {
        for block in source.split("\npub enum ").skip(1) {
            let Some((name, body)) = block.split_once(" {\n") else { continue };
            if !types.contains(name) {
                continue;
            }
            enums += 1;
            let body = body.split("\n}").next().unwrap_or_default();
            // `Name,` and `Name = 1,`. A variant with fields is a function, whose types matter.
            let variants = body.lines().filter_map(|line| line.strip_prefix("    ")?.strip_suffix(','));
            let variants = variants.map(|v| v.split(" = ").next().unwrap_or(v));
            let plain = variants.filter(|v| v.starts_with(char::is_uppercase) && v.chars().all(char::is_alphanumeric));
            missing.extend(plain.filter(|v| !constants.contains(&(name, *v))).map(|v| format!("{name}::{v}")));
        }
        for line in source.lines().map(str::trim) {
            let other = line.strip_prefix("pub type ").and_then(|l| l.strip_suffix(';')?.split_once(" = "));
            let renamed = line.strip_prefix("pub use ").into_iter().flat_map(|l| l.split([',', '{', '}', ';']));
            let renamed = renamed.filter_map(|item| item.trim().split_once(" as ")).map(|(of, name)| (name, of));
            for (name, of) in other.into_iter().chain(renamed) {
                let of = of.rsplit("::").next().unwrap_or(of);
                let known = types.contains(name) || ALIASES.iter().any(|(alias, _)| *alias == name);
                let is_type = types.contains(of) || ALIASES.iter().any(|(alias, _)| *alias == of);
                if is_type && !known {
                    missing.push(format!("{name}, another name of {of}"));
                }
            }
        }
    }
    missing.sort();
    assert!(missing.is_empty(), "list them in `types.rs` or `ALIASES`: {missing:?}");
    assert!(sources.is_empty() || enums > 40, "only {enums} enums found");
    for (alias, of) in ALIASES {
        assert!(types.contains(of) && !types.contains(alias), "{alias} is {of}");
    }
}

/// A builder that is missing here would silently need a build for every edit.
#[test]
fn every_builder_is_listed() {
    let sources = sources_of("style");
    if sources.is_empty() {
        return;
    }
    let (mut of_styles, mut of_patches) = (HashSet::new(), HashSet::new());
    for source in &sources {
        // `$ty`: written once for both by a macro.
        builders_in(source, "$ty", &mut of_styles);
        builders_in(source, "$ty", &mut of_patches);
        builders_in(source, "TypedStyle", &mut of_styles);
        state_builders_in(source, &mut of_styles);
        builders_in(source, "PendingStylePatch", &mut of_patches);
    }
    assert!(of_styles.len() > 350 && of_patches.len() > 150, "{} {}", of_styles.len(), of_patches.len());

    let listed: HashSet<_> = listed().map(|f| (f.of, f.name)).collect();
    // Recording, merging whole styles, and text instead of a type.
    let internal = ["record_write", "record_at", "write_at", "merged", "merge_opt"];
    let mut missing = Vec::new();
    for (of, names) in [("TypedStyle", &of_styles), ("PendingStylePatch", &of_patches)] {
        for name in names {
            // `when_with(on, |patch| ..)` arrives as `when(on, ..)`.
            let without_closure = name.strip_suffix("_with").unwrap_or(name);
            let known = listed.contains(&(of, without_closure))
                || builders::NEEDS_BUILD.contains(&name.as_str())
                || internal.contains(&name.as_str())
                || name.ends_with("_str");
            if !known {
                missing.push(format!("{of}::{name}"));
            }
        }
    }
    missing.sort();
    assert!(missing.is_empty(), "list them in `builders.rs`: {missing:?}");
    for name in builders::NEEDS_BUILD {
        assert!(of_styles.contains(*name) || of_patches.contains(*name), "`{name}` is no builder any more");
    }
}
