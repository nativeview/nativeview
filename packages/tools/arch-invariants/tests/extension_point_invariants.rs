//! `[INV:extension-point-has-consumers]`: every named extension point (`pub trait` under
//! `nativeview-engine::ext`, `nativeview-runtime::ext`, `nativeview-resources`, `nativeview-abi::scene_facts`, plus
//! `SkiaTableSystem` / `WebTableSystem` / `PaintLayer`) has at least two consumer crates.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_arch_invariants::extension_points::{
    check_extension_point_consumers, check_repo_extension_points, implemented_traits, pub_traits,
    scan_extension_points,
};
use nativeview_arch_invariants::{assert_no_violations, repo_index};

/// Enforces [INV:extension-point-has-consumers] over the live workspace.
#[test]
fn every_extension_point_has_two_consumer_crates() {
    let (points, _) = scan_extension_points(repo_index());
    let names: BTreeSet<&str> = points.iter().map(|p| p.name.as_str()).collect();
    for expected in ["InputInterceptor", "DefaultAction", "PointerGeometry", "SkiaTableSystem", "WebTableSystem"] {
        assert!(names.contains(expected), "extension point {expected} must be discovered: {names:?}");
    }
    assert_no_violations(
        "Every extension point has >= 2 consumer crates ([INV:extension-point-has-consumers])",
        &check_repo_extension_points(repo_index()),
    );
}

fn parse(src: &str) -> syn::File {
    syn::parse_file(src).expect("fixture parses")
}

/// Mutation test for [INV:extension-point-has-consumers]: one consumer fails, a second consumer
/// crate passes, while test-only impls, a second impl in the same crate, private traits and
/// `#[cfg(test)]` traits never count.
#[test]
fn consumer_count_mutations() {
    let decl = parse(
        "pub trait Hook {} trait Private {} #[cfg(test)] pub trait TestOnly {} \
         #[cfg(test)] mod t { pub trait Nested {} }",
    );
    let points = pub_traits("packages/core/engine/src/ext/input/mod.rs", "nativeview_engine", &decl, |_| true);
    assert_eq!(points.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Hook"]);

    let mut impls = BTreeMap::new();
    let mut add = |rel: &str, src: &str| {
        let own = rel.split('/').nth(1).expect("crate dir");
        impls.insert(rel.to_owned(), implemented_traits(&parse(src), own));
        check_extension_point_consumers(&points, &impls).len()
    };
    const USE: &str = "use nativeview_engine::ext::input::Hook;";
    assert_eq!(add("packages/a/src/lib.rs", &format!("{USE} impl Hook for A {{}}")), 1, "one consumer fails");
    assert_eq!(add("packages/a/src/other.rs", "impl nativeview_engine::ext::input::Hook for B {}"), 1, "same crate counts once");
    assert_eq!(add("packages/b/src/lib.rs", &format!("{USE} #[cfg(test)] mod tests {{ impl Hook for T {{}} }}")), 1, "test mod");
    assert_eq!(add("packages/c/src/lib.rs", &format!("{USE} #[cfg(test)] impl Hook for T {{}}")), 1, "test impl");
    assert_eq!(add("packages/d/src/lib.rs", &format!("#![cfg(test)] {USE} impl Hook for T {{}}")), 1, "test file");
    assert_eq!(
        add("packages/e/src/lib.rs", "use nativeview_engine::ext; fn f() {} impl<A> ext::input::Hook for Wrapper<A> {}"),
        0,
        "second crate passes"
    );
    let named = pub_traits("packages/backends/web/src/x.rs", "nativeview_backend_web", &parse("pub trait WebTableSystem {} pub trait Other {}"), |n| {
        n == "WebTableSystem"
    });
    assert_eq!(named.len(), 1, "named extension points are matched by name");
}

/// Mutation test: only an impl whose trait path resolves to the declaring crate counts, from a
/// crate other than the declaring one. A same-named trait of another crate (imported, full path,
/// or defined locally) and impls inside the declaring crate never count; renames, module aliases
/// and globs of the declaring crate do.
#[test]
fn consumer_paths_resolve_to_the_declaring_crate() {
    let decl = parse("pub trait Hook {}");
    let points = pub_traits("packages/core/engine/src/ext/input/mod.rs", "nativeview_engine", &decl, |_| true);
    let consumers = |files: &[(&str, &str)]| {
        let impls: BTreeMap<_, _> = files
            .iter()
            .map(|(rel, src)| (rel.to_string(), implemented_traits(&parse(src), rel.split('/').nth(1).expect("dir"))))
            .collect();
        check_extension_point_consumers(&points, &impls).is_empty()
    };
    let real = ("packages/a/src/lib.rs", "use nativeview_engine::ext::input::Hook; impl Hook for A {}");
    for (fake, why) in [
        ("use other_crate::Hook; impl Hook for B {}", "imported same-named trait of another crate"),
        ("impl other_crate::hooks::Hook for B {}", "full path into another crate"),
        ("trait Hook {} impl Hook for B {}", "same-named local trait"),
        ("use nativeview_engine::ext::input::Hook as Engine; trait Hook {} impl Hook for B {}", "renamed import leaves `Hook` local"),
    ] {
        assert!(!consumers(&[real, ("packages/b/src/lib.rs", fake)]), "{why} must not count");
    }
    for (krate, decl_impl) in [
        ("packages/core/engine/src/other.rs", "impl crate::ext::input::Hook for X {}"),
        ("packages/core/engine/src/more.rs", "use crate::ext::input::Hook; impl Hook for Y {}"),
    ] {
        assert!(!consumers(&[real, (krate, decl_impl)]), "an impl in the declaring crate must not count");
    }
    for (genuine, how) in [
        ("use nativeview_engine::ext::input::Hook as Engine; impl Engine for B {}", "rename"),
        ("use nativeview_engine::ext::input as hooks; impl hooks::Hook for B {}", "module alias"),
        ("use nativeview_engine::ext::input::{self, *}; impl Hook for B {}", "glob"),
        ("impl ::nativeview_engine::ext::input::Hook for B {}", "absolute path"),
    ] {
        assert!(consumers(&[real, ("packages/b/src/lib.rs", genuine)]), "{how} counts");
    }
}
