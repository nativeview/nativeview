//! `[INV:extension-point-has-consumers]`: every named extension point (`pub trait` under
//! `nativeview-engine::ext`, `nativeview-runtime::ext`, `nativeview-resources`, `nativeview-abi::scene_facts`, plus
//! `SkiaTableSystem` / `WebTableSystem` / `PaintLayer`) has at least two consumer crates.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_arch_invariants::extension_points::{
    check_compositor_table_system_subtraits, check_compositor_table_system_subtraits_in,
    check_extension_point_consumers, check_repo_extension_points, compositor_table_system_methods,
    implemented_traits, pub_traits, scan_extension_points, COMPOSITOR_TABLE_SYSTEM_FILE,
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

/// Enforces [INV:compositor-table-system-subtrait] over the live workspace: every retained
/// backend `*TableSystem` trait (`SkiaTableSystem`, `TuiTableSystem`, `SvgTableSystem`, ...)
/// extends `CompositorTableSystem`, re-declares zero supertrait methods, and has no
/// `impl CompositorTableSystem for dyn ...` forwarding shim.
#[test]
fn retained_backend_table_traits_extend_compositor_table_system() {
    assert_no_violations(
        "Retained backend table traits extend CompositorTableSystem without duplicating methods ([INV:compositor-table-system-subtrait])",
        &check_compositor_table_system_subtraits(repo_index()),
    );
}

/// Mutation test for [INV:compositor-table-system-subtrait]: missing supertrait, re-declared
/// supertrait method, and `impl CompositorTableSystem for dyn ...` shims all fail; valid subtraits
/// and non-retained traits outside `src/table_system/` pass.
#[test]
fn compositor_table_system_subtrait_mutations() {
    let root = repo_index()
        .parse_rust(COMPOSITOR_TABLE_SYSTEM_FILE)
        .expect("table_registry.rs parses");
    let methods = compositor_table_system_methods(&root.ast);
    assert!(methods.contains("slot") && methods.contains("edit_handler"));

    let check = |rel: &str, src: &str| {
        check_compositor_table_system_subtraits_in(&methods, rel, &parse(src))
    };

    const USE: &str = "use nativeview_compositor::CompositorTableSystem;";

    for (src, why) in [
        (
            format!("{USE} pub trait SkiaTableSystem: CompositorTableSystem {{ fn paint(&self); }}"),
            "clean subtrait",
        ),
        (
            "use nativeview_compositor::CompositorTableSystem as Base; pub trait SkiaTableSystem: Base { fn paint(&self); }".to_owned(),
            "renamed import alias",
        ),
        (
            "use nativeview_compositor as comp; pub trait SkiaTableSystem: comp::CompositorTableSystem { fn paint(&self); }".to_owned(),
            "module alias",
        ),
        (
            "use nativeview_compositor::*; pub trait SkiaTableSystem: CompositorTableSystem { fn paint(&self); }".to_owned(),
            "glob import",
        ),
    ] {
        assert!(
            check("packages/backends/skia/src/table_system/mod.rs", &src).is_empty(),
            "{why} must pass"
        );
    }
    assert!(
        check(
            "packages/backends/web/src/table/mod.rs",
            "pub trait WebTableSystem { fn slot(&self); }"
        )
        .is_empty(),
        "non-retained web table trait outside src/table_system/ is untouched"
    );
    assert!(
        check(
            "packages/backends/skia/src/table_system/registry.rs",
            "use other::CompositorTableSystem; impl CompositorTableSystem for dyn Foo {}"
        )
        .is_empty(),
        "foreign namesake impl for dyn Foo must not false-positive"
    );
    for (src, why) in [
        (
            "pub trait SkiaTableSystem: Send + Sync { fn paint(&self); }",
            "missing CompositorTableSystem supertrait",
        ),
        (
            "use other::CompositorTableSystem; pub trait SkiaTableSystem: CompositorTableSystem { fn paint(&self); }",
            "foreign namesake supertrait",
        ),
        (
            "trait CompositorTableSystem {} pub trait SkiaTableSystem: CompositorTableSystem { fn paint(&self); }",
            "local namesake supertrait",
        ),
    ] {
        assert_eq!(
            check("packages/backends/skia/src/table_system/mod.rs", src).len(),
            1,
            "{why} must fail"
        );
    }
    assert_eq!(
        check(
            "packages/backends/skia/src/table_system/mod.rs",
            &format!("{USE} pub trait SkiaTableSystem: CompositorTableSystem {{ fn slot(&self); fn reset(&self); fn paint(&self); }}")
        )
        .len(),
        2,
        "re-declaring supertrait methods fails"
    );
    for (src, why) in [
        (
            format!("{USE} impl CompositorTableSystem for dyn SkiaTableSystem {{ fn slot(&self) {{}} }}"),
            "direct forwarding impl for dyn TableSystem",
        ),
        (
            "use nativeview_compositor::CompositorTableSystem as Base; impl Base for dyn SkiaTableSystem { fn slot(&self) {} }".to_owned(),
            "aliased forwarding impl for dyn TableSystem",
        ),
        (
            format!("{USE} impl CompositorTableSystem for (dyn SkiaTableSystem) {{ fn slot(&self) {{}} }}"),
            "parenthesized dyn forwarding impl",
        ),
        (
            "impl crate::CompositorTableSystem for dyn SkiaTableSystem { fn slot(&self) {} }".to_owned(),
            "crate-reexported forwarding impl",
        ),
    ] {
        assert_eq!(
            check("packages/backends/skia/src/table_system/registry.rs", &src).len(),
            1,
            "{why} must fail"
        );
    }
}
