//! Architectural invariant guards for Tier-2 Production Maturity:
//! - `[INV:semantic-query-a11y-parity]` (structural half; the behavioral half is the explicit
//!   expected-role matrix + AccessKit tree check in `nativeview-accessibility`'s tests)
//! - `[INV:golden-artifacts-out-of-tree]`

use nativeview_arch_invariants::repo_index;
use nativeview_golden::GoldenArtifactDir;

/// Enforces [INV:semantic-query-a11y-parity]: AccessKit roles are a projection of the canonical
/// `nativeview_engine::semantics` resolution, never a second implicit-role lookup.
#[test]
fn semantic_query_a11y_parity_is_single_sourced_in_nv_tables() {
    let idx = repo_index();
    let role_src = idx
        .read_text("packages/modules/accessibility/src/role.rs")
        .expect("read packages/modules/accessibility/src/role.rs");

    assert!(
        role_src.contains("semantics::resolve_node_role"),
        "[INV:semantic-query-a11y-parity] packages/modules/accessibility/src/role.rs must delegate directly to nativeview_engine::semantics::resolve_node_role"
    );
    // Core table role lookups remain single-sourced in `nativeview_engine::semantics::resolve_node_role`;
    // `TextInput` lives in `packages/modules/text-input` (core cannot depend on modules).
    for forbidden_dup in [
        "store.has::<",
        "try_row::<Accessibility>",
        "try_row::<Interaction>",
    ] {
        assert!(
            !role_src.contains(forbidden_dup),
            "[INV:semantic-query-a11y-parity] duplicate role lookup `{forbidden_dup}` must not live in packages/modules/accessibility/src/role.rs"
        );
    }
}

/// Enforces [INV:golden-artifacts-out-of-tree].
#[test]
fn golden_diff_artifacts_stay_out_of_tracked_tree() {
    let idx = repo_index();
    let tracked_golden_artifacts: Vec<&String> = idx
        .tracked
        .iter()
        .filter(|rel| {
            rel.ends_with(".diff.png")
                || rel.ends_with(".actual.png")
                || rel.ends_with(".expected.png")
        })
        .collect();
    assert!(
        tracked_golden_artifacts.is_empty(),
        "[INV:golden-artifacts-out-of-tree] tracked golden diff artifacts are forbidden: {tracked_golden_artifacts:?}"
    );

    // Checked-in references live only in `<crate>/tests/goldens/` as small PNGs.
    const MAX_REFERENCE_BYTES: u64 = 16 * 1024;
    for rel in idx
        .tracked
        .iter()
        .filter(|rel| rel.contains("/tests/goldens/"))
    {
        let bytes = std::fs::metadata(idx.root.join(rel))
            .unwrap_or_else(|e| {
                panic!("[INV:golden-artifacts-out-of-tree] tracked golden reference {rel} is missing: {e}")
            })
            .len();
        let allowed_ext = rel.ends_with(".png")
            || (rel.starts_with("packages/backends/svg/tests/goldens/") && rel.ends_with(".svg"));
        assert!(
            allowed_ext && bytes <= MAX_REFERENCE_BYTES,
            "[INV:golden-artifacts-out-of-tree] golden reference {rel} must be a .png (or .svg under packages/backends/svg/tests/goldens/) <= {MAX_REFERENCE_BYTES} bytes (got {bytes})"
        );
    }

    // Checked-in references only guard anything if the suites actually run them: every crate with
    // `tests/goldens/` is a workspace member (so `cargo nextest run --workspace` runs its golden tests,
    // nativeview-arch-invariants being the only exclusion), and the suites run that workspace test.
    let members: Vec<String> = idx
        .graph
        .workspace()
        .iter()
        .filter_map(|p| Some(nativeview_arch_invariants::rel_path(&idx.root, p.manifest_path().parent()?.as_std_path())))
        .collect();
    for rel in idx.tracked.iter().filter(|rel| rel.contains("/tests/goldens/")) {
        let krate = &rel[..rel.find("/tests/goldens/").unwrap_or(0)];
        assert!(
            members.iter().any(|m| m == krate) && krate != "packages/tools/arch-invariants",
            "[INV:golden-artifacts-out-of-tree] {krate} holds golden references but is not run by `cargo nextest run --workspace --exclude nativeview-arch-invariants`"
        );
    }
    const GOLDEN_SUITE: &str = "cargo nextest run --locked --workspace --exclude nativeview-arch-invariants";
    for (path, min_runs) in [
        (".github/workflows/ci.yml", 3),
        ("scripts/suites/rust.sh", 1),
    ] {
        let text = idx.read_text(path).unwrap_or_else(|| panic!("read {path}"));
        let runs = text.matches(GOLDEN_SUITE).count();
        assert!(
            runs >= min_runs,
            "[INV:golden-artifacts-out-of-tree] {path} must run `{GOLDEN_SUITE}` (found {runs}, need {min_runs})"
        );
    }

    // Runtime containment guard: GoldenArtifactDir MUST reject workspace root and any tracked
    // source directory (including `..` traversal escaping `target/`), while allowing `target/`
    // and system temp dirs.
    let root = &idx.root;
    for forbidden in [
        root.clone(),
        root.join("foo.diff.png"),
        root.join("packages/backends/skia/golden-out"),
        root.join("hosts/skia-shell/golden"),
        root.join("docs/golden"),
        root.join("target/../packages/escape"),
        root.join("target_sneaky"),
    ] {
        assert!(
            GoldenArtifactDir::new(&forbidden).is_err(),
            "[INV:golden-artifacts-out-of-tree] GoldenArtifactDir must reject in-tree path {}",
            forbidden.display()
        );
    }

    assert!(
        GoldenArtifactDir::new(root.join("target/nv-golden-inv-check")).is_ok(),
        "[INV:golden-artifacts-out-of-tree] GoldenArtifactDir must allow <workspace>/target/..."
    );
    assert!(
        GoldenArtifactDir::new(std::env::temp_dir().join("nv-golden-inv-check")).is_ok(),
        "[INV:golden-artifacts-out-of-tree] GoldenArtifactDir must allow OS temp dir"
    );
}
