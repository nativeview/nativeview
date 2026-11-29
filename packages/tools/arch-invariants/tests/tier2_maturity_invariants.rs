//! Architectural invariant guards for Tier-2 Production Maturity:
//! - `[INV:semantic-query-a11y-parity]`
//! - `[INV:golden-artifacts-out-of-tree]`

use nve_abi::InteractionEvent;
use nve_arch_invariants::repo_index;
use nve_backend_skia::golden::GoldenArtifactDir;
use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_tables::semantics::{NativeRole, ResolvedRole, resolve_node_role};
use nve_tables::tables::{
    Accessibility, AriaRole, Image, InputKind, Interaction, Link, Scroll, TextContent, TextInput,
    register_core_tables,
};

/// Enforces [INV:semantic-query-a11y-parity].
#[test]
fn semantic_query_a11y_parity_is_single_sourced_in_nve_tables() {
    let idx = repo_index();
    let role_src = idx
        .read_text("packages/modules/accessibility/src/role.rs")
        .expect("read packages/modules/accessibility/src/role.rs");

    assert!(
        role_src.contains("semantics::resolve_node_role"),
        "[INV:semantic-query-a11y-parity] packages/modules/accessibility/src/role.rs must delegate directly to nve_tables::semantics::resolve_node_role"
    );
    for forbidden_dup in [
        "store.has::<Link>",
        "store.has::<Image>",
        "store.has::<Scroll>",
        "store.has::<TextContent>",
    ] {
        assert!(
            !role_src.contains(forbidden_dup),
            "[INV:semantic-query-a11y-parity] duplicate implicit-role lookup `{forbidden_dup}` must not live in packages/modules/accessibility/src/role.rs"
        );
    }

    let a11y_tests_src = idx
        .read_text("packages/modules/accessibility/src/tests.rs")
        .expect("read packages/modules/accessibility/src/tests.rs");
    assert!(
        a11y_tests_src.contains("role_parity_matrix_matches_nve_tables_semantics"),
        "[INV:semantic-query-a11y-parity] nve-accessibility must maintain an active role parity matrix test against nve_tables::semantics"
    );

    // Runtime verification of canonical role precedence in `nve_tables::semantics`.
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (pw_pres, focus_pres_btn, nonfocus_pres_btn, search_in, link, img, scroll, txt) = {
        let mut tx = store.tx();

        let pw_pres = tx.create();
        tx.edit::<TextInput>(pw_pres).secure(true);
        tx.edit::<Accessibility>(pw_pres)
            .role(Some(AriaRole::Presentation));

        let focus_pres_btn = tx.create();
        tx.edit::<Accessibility>(focus_pres_btn)
            .role(Some(AriaRole::Presentation));
        tx.edit::<Interaction>(focus_pres_btn)
            .focusable(true)
            .listen(InteractionEvent::Press);

        let nonfocus_pres_btn = tx.create();
        tx.edit::<Accessibility>(nonfocus_pres_btn)
            .role(Some(AriaRole::Presentation));
        tx.edit::<Interaction>(nonfocus_pres_btn)
            .listen(InteractionEvent::Press);

        let search_in = tx.create();
        tx.edit::<TextInput>(search_in)
            .input_kind(InputKind::Search);

        let link = tx.create();
        tx.edit::<Link>(link).href("https://example.com");

        let img = tx.create();
        tx.edit::<Image>(img).alt("icon");

        let scroll = tx.create();
        tx.edit::<Scroll>(scroll);

        let txt = tx.create();
        tx.edit::<TextContent>(txt).text("hello");

        tx.set_children(
            NodeId::ROOT,
            &[
                pw_pres,
                focus_pres_btn,
                nonfocus_pres_btn,
                search_in,
                link,
                img,
                scroll,
                txt,
            ],
        );
        tx.commit_into(&mut changes);
        (
            pw_pres,
            focus_pres_btn,
            nonfocus_pres_btn,
            search_in,
            link,
            img,
            scroll,
            txt,
        )
    };

    assert_eq!(
        resolve_node_role(&store, NodeId::ROOT),
        ResolvedRole::WINDOW
    );
    assert_eq!(
        resolve_node_role(&store, pw_pres),
        ResolvedRole::refined(AriaRole::TextBox, NativeRole::PasswordInput)
    );
    assert_eq!(
        resolve_node_role(&store, focus_pres_btn),
        ResolvedRole::aria(AriaRole::Button)
    );
    assert_eq!(
        resolve_node_role(&store, nonfocus_pres_btn),
        ResolvedRole::GENERIC
    );
    assert_eq!(
        resolve_node_role(&store, search_in),
        ResolvedRole::aria(AriaRole::SearchBox)
    );
    assert_eq!(
        resolve_node_role(&store, link),
        ResolvedRole::aria(AriaRole::Link)
    );
    assert_eq!(
        resolve_node_role(&store, img),
        ResolvedRole::aria(AriaRole::Image)
    );
    assert_eq!(
        resolve_node_role(&store, scroll),
        ResolvedRole::aria(AriaRole::ScrollArea)
    );
    assert_eq!(
        resolve_node_role(&store, txt),
        ResolvedRole::aria(AriaRole::Text)
    );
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
        GoldenArtifactDir::new(root.join("target/nve-golden-inv-check")).is_ok(),
        "[INV:golden-artifacts-out-of-tree] GoldenArtifactDir must allow <workspace>/target/..."
    );
    assert!(
        GoldenArtifactDir::new(std::env::temp_dir().join("nve-golden-inv-check")).is_ok(),
        "[INV:golden-artifacts-out-of-tree] GoldenArtifactDir must allow OS temp dir"
    );
}
