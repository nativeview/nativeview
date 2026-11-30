//! `[INV:extension-point-has-consumers]`: every named extension point (`pub trait` under
//! `nve-engine::ext`, `nve-runtime::ext`, `nve-resources`, `nve-abi::scene_facts`, plus
//! `SkiaTableSystem` / `WebTableSystem` / `PaintLayer`) has at least two consumer crates.

use std::collections::{BTreeMap, BTreeSet};

use nve_arch_invariants::extension_points::{
    check_extension_point_consumers, check_repo_extension_points, implemented_traits, pub_traits,
    scan_extension_points,
};
use nve_arch_invariants::{assert_no_violations, repo_index};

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
    let points = pub_traits("packages/core/engine/src/ext/input/mod.rs", &decl, |_| true);
    assert_eq!(points.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Hook"]);

    let mut impls = BTreeMap::new();
    let mut add = |rel: &str, src: &str| {
        impls.insert(rel.to_owned(), implemented_traits(&parse(src)));
        check_extension_point_consumers(&points, &impls).len()
    };
    assert_eq!(add("packages/a/src/lib.rs", "impl Hook for A {}"), 1, "one consumer fails");
    assert_eq!(add("packages/a/src/other.rs", "impl crate::Hook for B {}"), 1, "same crate counts once");
    assert_eq!(add("packages/b/src/lib.rs", "#[cfg(test)] mod tests { impl Hook for T {} }"), 1, "test mod");
    assert_eq!(add("packages/c/src/lib.rs", "#[cfg(test)] impl Hook for T {}"), 1, "test impl");
    assert_eq!(add("packages/d/src/lib.rs", "#![cfg(test)] impl Hook for T {}"), 1, "test file");
    assert_eq!(add("packages/e/src/lib.rs", "fn f() {} impl<A> ext::Hook for Wrapper<A> {}"), 0, "second crate passes");
    let named = pub_traits("packages/backends/web/src/x.rs", &parse("pub trait WebTableSystem {} pub trait Other {}"), |n| {
        n == "WebTableSystem"
    });
    assert_eq!(named.len(), 1, "named extension points are matched by name");
}
