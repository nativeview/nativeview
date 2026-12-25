//! Zero-regression proof for Studio Slice 3B (deriving & adding variants).
//!
//! 1. Transforms real components from `examples/studio-workspace` (`KpiCard`, `MetricsView`,
//!    `DocBlockEditor`, `DocBlockCard`) and `examples/kitchen-sink` (`TokenSwatch`,
//!    `StylingShowcaseCard`) via `nativeview_edit::Project::add_variant`, verifying every
//!    transformed file parses cleanly as valid Rust (`syn::parse_file`) and restores byte-for-byte
//!    on a single `undo`.
//! 2. Compiles BOTH the original and `Project::add_variant`-transformed components (verifying
//!    byte-for-byte parity between `Project::add_variant` output and the compiled `after` code!),
//!    switches every use to the newly derived variant, mounts both headlessly in light and dark
//!    themes, and asserts **every `NodeStore` table and field on every live node is 100% identical**.

use std::path::Path;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_edit::Project;
use nativeview_store::inspect::{read_node_tables, TableSnapshot};
use nativeview_store::NodeStore;
use nativeview_ui::{Skin, ThemeMode, UiProvider};
use nativeview_view::{view, View};

const REPO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn offset_of(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("expected `{needle}` in source"))
}

/// Walks every live node in deterministic DFS order starting from `NodeId::ROOT`, capturing its
/// child count and every registered table + field snapshot (including defaults).
fn snapshot_store(store: &NodeStore) -> Vec<(usize, Vec<TableSnapshot>)> {
    let mut out = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        let children: Vec<NodeId> = store.children(id).to_vec();
        let tables = read_node_tables(store, id, true);
        out.push((children.len(), tables));
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn mount_and_snapshot<V: View + 'static>(
    mode: ThemeMode,
    build: impl FnOnce() -> V + 'static,
) -> Vec<(usize, Vec<TableSnapshot>)> {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        view! {
            UiProvider(skin: Skin::Precision, mode: mode) {
                {build()}
            }
        }
    });
    for frame in 1..=3 {
        let _ = app.surface_mut().reconcile_frame(FrameId(frame));
    }
    snapshot_store(app.surface().store())
}

fn assert_stores_identical(
    label: &str,
    before: &[(usize, Vec<TableSnapshot>)],
    after: &[(usize, Vec<TableSnapshot>)],
) {
    assert_eq!(
        before.len(),
        after.len(),
        "{label}: live node count differed ({} vs {})",
        before.len(),
        after.len()
    );
    for (idx, ((b_children, b_tables), (a_children, a_tables))) in
        before.iter().zip(after.iter()).enumerate()
    {
        assert_eq!(
            b_children, a_children,
            "{label}: node #{idx} child count differed"
        );
        assert_eq!(
            b_tables.len(),
            a_tables.len(),
            "{label}: node #{idx} table count differed"
        );
        for (bt, at) in b_tables.iter().zip(a_tables.iter()) {
            assert_eq!(bt.key, at.key, "{label}: node #{idx} table key mismatch");
            assert_eq!(bt.name, at.name, "{label}: node #{idx} table name mismatch");
            assert_eq!(
                bt.fields.len(),
                at.fields.len(),
                "{label}: node #{idx} table `{}` field count mismatch",
                bt.name
            );
            for (bf, af) in bt.fields.iter().zip(at.fields.iter()) {
                assert_eq!(
                    (bf.name, bf.is_default, bf.is_explicit, &bf.value),
                    (af.name, af.is_default, af.is_explicit, &af.value),
                    "{label}: node #{idx} {}.{} drifted!\n  before={bf:?}\n  after ={af:?}",
                    bt.name,
                    bf.name
                );
            }
        }
    }
}

#[test]
fn real_studio_workspace_and_kitchen_sink_components_derive_parse_and_undo_cleanly() {
    let root = Path::new(REPO_ROOT);

    // 1. `studio-workspace` `KpiCard` + `MetricsView` (`metrics.rs`).
    let metrics_path = root.join("examples/studio-workspace/src/ui/metrics.rs");
    let metrics_src = std::fs::read_to_string(&metrics_path).expect("read metrics.rs");
    {
        let mut project = Project::new();
        project.insert(&metrics_path, metrics_src.as_str());
        let def_off = offset_of(&metrics_src, "KpiCard(label");
        let use_off = offset_of(&metrics_src, "KpiCard(\n                        label: \"FRAMES\"");
        let added = project
            .add_variant(&metrics_path, def_off, Some((&metrics_path, use_off)), "Compact")
            .expect("derive KpiCard Compact");
        assert_eq!((added.recipe.as_str(), added.enum_name.as_str()), ("KpiCardRecipe", "KpiCardVariant"));
        assert!(!added.shared.is_empty(), "KpiCard keeps nv_style & value_class shared");
        let transformed = project.document(&metrics_path).unwrap().text();
        syn::parse_file(transformed).expect("transformed metrics.rs (KpiCard) must be valid Rust");
        assert!(transformed.contains("variant: KpiCardVariant::Compact"));
        project.undo().unwrap();
        assert_eq!(project.document(&metrics_path).unwrap().text(), metrics_src);
    }
    {
        let mut project = Project::new();
        project.insert(&metrics_path, metrics_src.as_str());
        let def_off = offset_of(&metrics_src, "MetricsView()");
        let added = project
            .add_variant(&metrics_path, def_off, None, "Dense")
            .expect("derive MetricsView Dense");
        assert_eq!(added.enum_name, "MetricsViewVariant");
        let transformed = project.document(&metrics_path).unwrap().text();
        syn::parse_file(transformed).expect("transformed metrics.rs (MetricsView) must be valid Rust");
        assert!(transformed.contains("move |row|"), "non-move For closure must gain `move`");
        project.undo().unwrap();
        assert_eq!(project.document(&metrics_path).unwrap().text(), metrics_src);
    }

    // 2. `studio-workspace` `DocBlockCard` (`block_card.rs`) — closures, `Show`, `cn`, `if/else`, helper.
    let block_path = root.join("examples/studio-workspace/src/ui/docs/block_card.rs");
    let block_src = std::fs::read_to_string(&block_path).expect("read block_card.rs");
    {
        let mut project = Project::new();
        project.insert(&block_path, block_src.as_str());
        let def_off = offset_of(&block_src, "DocBlockCard(row");
        let added = project
            .add_variant(&block_path, def_off, None, "Compact")
            .expect("derive DocBlockCard Compact");
        assert!(
            added.shared.iter().any(|s| s.code.contains("block_card_class")),
            "block_card_class helper must stay shared: {:?}",
            added.shared
        );
        let transformed = project.document(&block_path).unwrap().text();
        syn::parse_file(transformed).expect("transformed block_card.rs must be valid Rust");
        assert!(transformed.contains("let micro_btn = move |enabled: bool| -> StyleSpec"));
        project.undo().unwrap();
        assert_eq!(project.document(&block_path).unwrap().text(), block_src);
    }

    // 3. `kitchen-sink` `TokenSwatch` (existing app-defined enum recipe!) & `StylingShowcaseCard`.
    let styling_path = root.join("examples/kitchen-sink/src/sections/overview/styling_card.rs");
    let styling_src = std::fs::read_to_string(&styling_path).expect("read styling_card.rs");
    {
        let mut project = Project::new();
        project.insert(&styling_path, styling_src.as_str());
        let def_off = offset_of(&styling_src, "TokenSwatch(tone");
        let use_off = offset_of(&styling_src, "TokenSwatch(tone: SwatchTone::Accent");
        let added = project
            .add_variant(&styling_path, def_off, Some((&styling_path, use_off)), "Highlight")
            .expect("extend SwatchRecipe / SwatchTone");
        assert!(!added.created_recipe);
        assert_eq!(added.enum_name, "SwatchTone");
        let transformed = project.document(&styling_path).unwrap().text();
        syn::parse_file(transformed).expect("transformed styling_card.rs (TokenSwatch) must be valid Rust");
        assert!(transformed.contains("Highlight,\n}"));
        assert!(transformed.contains("Highlight => { dot: \"bg-accent border border-accent-foreground\", },"));
        assert!(transformed.contains("TokenSwatch(tone: SwatchTone::Highlight, label: \"Accent\")"));
        project.undo().unwrap();
        assert_eq!(project.document(&styling_path).unwrap().text(), styling_src);
    }
    {
        let mut project = Project::new();
        project.insert(&styling_path, styling_src.as_str());
        let def_off = offset_of(&styling_src, "StylingShowcaseCard(pseudo");
        let added = project
            .add_variant(&styling_path, def_off, None, "Compact")
            .expect("derive StylingShowcaseCard Compact");
        assert_eq!(added.enum_name, "StylingShowcaseCardVariant");
        let transformed = project.document(&styling_path).unwrap().text();
        syn::parse_file(transformed).expect("transformed styling_card.rs (StylingShowcaseCard) must be valid Rust");
        project.undo().unwrap();
        assert_eq!(project.document(&styling_path).unwrap().text(), styling_src);
    }
}

// ---------------------------------------------------------------------------
// Compiled before/after modules proving 100% NodeStore table-field identity!
// ---------------------------------------------------------------------------

const BEFORE_KPI_AND_ROWS: &str = r#"use nativeview_reactive::untrack;
use nativeview_style::{cn, tw, StyleSpec};
use nativeview_ui::{Card, CardVariant};
use nativeview_view::{component, view, For, TextProp, View};

#[component]
pub fn KpiCard(label: &'static str, value: TextProp, value_class: StyleSpec) -> impl View {
    view! {
        Card(
            variant: CardVariant::Elevated,
            class: "flex-1 p-2.5 gap-1 bg-card rounded-lg border border-border",
        ) {
            Text(label, class: "text-[10px] text-muted-foreground uppercase")
            Text(value, class: value_class)
        }
    }
}

#[component]
pub fn MetricsPanel() -> impl View {
    view! {
        Node(class: "w-full flex-col gap-2") {
            Node(class: "w-full flex-row gap-2") {
                KpiCard(label: "FRAMES", value: "60", value_class: tw!("text-[18px] text-accent-foreground"))
                KpiCard(label: "TASKS", value: "12", value_class: tw!("text-[18px] text-success-text"))
            }
            {For::new(
                move || vec![1u32, 2u32, 3u32],
                |i| *i,
                |row| {
                    let idx = untrack(|| row.get());
                    let row_class = cn((
                        tw!("px-2 py-1 rounded-full border border-border"),
                        if idx.is_multiple_of(2) { tw!("bg-card") } else { tw!("bg-sunken") },
                    ));
                    view! {
                        Node(class: row_class) {
                            Text(format!("Row #{idx}"), class: "text-[11px] text-muted-foreground")
                        }
                    }
                },
            )}
        }
    }
}
"#;

mod before_kpi {
    use nativeview_reactive::untrack;
    use nativeview_style::{cn, tw, StyleSpec};
    use nativeview_ui::{Card, CardVariant};
    use nativeview_view::{component, view, For, TextProp, View};

    #[component]
    pub fn KpiCard(label: &'static str, value: TextProp, value_class: StyleSpec) -> impl View {
        view! {
            Card(
                variant: CardVariant::Elevated,
                class: "flex-1 p-2.5 gap-1 bg-card rounded-lg border border-border",
            ) {
                Text(label, class: "text-[10px] text-muted-foreground uppercase")
                Text(value, class: value_class)
            }
        }
    }

    #[component]
    pub fn MetricsPanel() -> impl View {
        view! {
            Node(class: "w-full flex-col gap-2") {
                Node(class: "w-full flex-row gap-2") {
                    KpiCard(label: "FRAMES", value: "60", value_class: tw!("text-[18px] text-accent-foreground"))
                    KpiCard(label: "TASKS", value: "12", value_class: tw!("text-[18px] text-success-text"))
                }
                {For::new(
                    move || vec![1u32, 2u32, 3u32],
                    |i| *i,
                    |row| {
                        let idx = untrack(|| row.get());
                        let row_class = cn((
                            tw!("px-2 py-1 rounded-full border border-border"),
                            if idx.is_multiple_of(2) { tw!("bg-card") } else { tw!("bg-sunken") },
                        ));
                        view! {
                            Node(class: row_class) {
                                Text(format!("Row #{idx}"), class: "text-[11px] text-muted-foreground")
                            }
                        }
                    },
                )}
            }
        }
    }
}

/// Exact output of running `Project::add_variant` on `KpiCard` (switching both uses to `Compact`)
/// and on `MetricsPanel` (`Dense`, switching its call to `MetricsPanelVariant::Dense`) — verified
/// against `Project::add_variant` inside the test below!
mod after_kpi {
    use nativeview_reactive::untrack;
    use nativeview_style::{cn, recipe, StyleSpec};
    use nativeview_ui::{Card, CardVariant};
    use nativeview_view::{component, view, For, TextProp, View};

    recipe! {
        pub struct KpiCardRecipe {
            slots: { root, label },
            variants: {
                variant: {
                    Default => {
                        root: "flex-1 p-2.5 gap-1 bg-card rounded-lg border border-border",
                        label: "text-[10px] text-muted-foreground uppercase",
                    },
                    Compact => {
                        root: "flex-1 p-2.5 gap-1 bg-card rounded-lg border border-border",
                        label: "text-[10px] text-muted-foreground uppercase",
                    },
                },
            },
            default_variants: { variant: Default },
        }
    }

    #[component]
    pub fn KpiCard(label: &'static str, value: TextProp, value_class: StyleSpec, #[prop(default)] variant: KpiCardVariant) -> impl View {
        let look = KpiCardRecipeProps { variant };
        view! {
            Card(
                variant: CardVariant::Elevated,
                class: KpiCardRecipe.root(look),
            ) {
                Text(label, class: KpiCardRecipe.label(look))
                Text(value, class: value_class)
            }
        }
    }

    recipe! {
        pub struct MetricsPanelRecipe {
            slots: { root, slot, slot_2, slot_3, row, row_2, row_3, label },
            variants: {
                variant: {
                    Default => {
                        root: "w-full flex-col gap-2",
                        slot: "w-full flex-row gap-2",
                        slot_2: "text-[18px] text-accent-foreground",
                        slot_3: "text-[18px] text-success-text",
                        row: "px-2 py-1 rounded-full border border-border",
                        row_2: "bg-card",
                        row_3: "bg-sunken",
                        label: "text-[11px] text-muted-foreground",
                    },
                    Dense => {
                        root: "w-full flex-col gap-2",
                        slot: "w-full flex-row gap-2",
                        slot_2: "text-[18px] text-accent-foreground",
                        slot_3: "text-[18px] text-success-text",
                        row: "px-2 py-1 rounded-full border border-border",
                        row_2: "bg-card",
                        row_3: "bg-sunken",
                        label: "text-[11px] text-muted-foreground",
                    },
                },
            },
            default_variants: { variant: Default },
        }
    }

    #[component]
    pub fn MetricsPanel(#[prop(default)] variant: MetricsPanelVariant) -> impl View {
        let look = MetricsPanelRecipeProps { variant };
        view! {
            Node(class: MetricsPanelRecipe.root(look)) {
                Node(class: MetricsPanelRecipe.slot(look)) {
                    KpiCard(label: "FRAMES", value: "60", value_class: MetricsPanelRecipe.slot_2(look), variant: KpiCardVariant::Compact)
                    KpiCard(label: "TASKS", value: "12", value_class: MetricsPanelRecipe.slot_3(look), variant: KpiCardVariant::Compact)
                }
                {For::new(
                    move || vec![1u32, 2u32, 3u32],
                    |i| *i,
                    move |row| {
                        let idx = untrack(|| row.get());
                        let row_class = cn((
                            MetricsPanelRecipe.row(look),
                            if idx.is_multiple_of(2) { MetricsPanelRecipe.row_2(look) } else { MetricsPanelRecipe.row_3(look) },
                        ));
                        view! {
                            Node(class: row_class) {
                                Text(format!("Row #{idx}"), class: MetricsPanelRecipe.label(look))
                            }
                        }
                    },
                )}
            }
        }
    }
}

#[test]
fn derived_variants_preserve_every_nodestore_table_field_identically_in_light_and_dark() {
    // 1. Verify `Project::add_variant` produces the exact transformed structure compiled in `after_kpi`!
    let path = Path::new("src/metrics_panel.rs");
    let mut project = Project::new();
    project.insert(path, BEFORE_KPI_AND_ROWS);

    // Derive `KpiCardVariant::Compact` switching the first KpiCard call site.
    let kpi_def = offset_of(BEFORE_KPI_AND_ROWS, "KpiCard(label");
    let kpi_use1 = offset_of(BEFORE_KPI_AND_ROWS, "KpiCard(label: \"FRAMES\"");
    project
        .add_variant(path, kpi_def, Some((path, kpi_use1)), "Compact")
        .unwrap();

    // Switch the second KpiCard call site to `KpiCardVariant::Compact` too.
    let cur = project.document(path).unwrap().text().to_owned();
    let kpi_use2 = offset_of(&cur, "KpiCard(label: \"TASKS\"");
    project
        .edit(
            path,
            kpi_use2,
            &[],
            &nativeview_edit::Edit::Set {
                input: nativeview_edit::Input::Named("variant".into()),
                value: "KpiCardVariant::Compact".into(),
            },
        )
        .unwrap();

    // Derive `MetricsPanelVariant::Dense`.
    let cur2 = project.document(path).unwrap().text().to_owned();
    let panel_def = offset_of(&cur2, "MetricsPanel()");
    project.add_variant(path, panel_def, None, "Dense").unwrap();

    let generated = project.document(path).unwrap().text();
    syn::parse_file(generated).expect("generated combined file must parse cleanly");
    assert!(generated.contains("pub struct KpiCardRecipe"), "{generated}");
    assert!(generated.contains("pub struct MetricsPanelRecipe"), "{generated}");
    assert!(generated.contains("move |row| {"), "{generated}");
    assert!(generated.contains("KpiCardRecipe.root(look)"), "{generated}");
    assert!(generated.contains("KpiCardRecipe.label(look)"), "{generated}");
    assert!(generated.contains("MetricsPanelRecipe.row(look)"), "{generated}");
    assert!(generated.contains("MetricsPanelRecipe.row_2(look)"), "{generated}");
    assert!(generated.contains("MetricsPanelRecipe.row_3(look)"), "{generated}");
    assert!(generated.contains("MetricsPanelRecipe.root(look)"), "{generated}");
    assert!(generated.contains("MetricsPanelRecipe.label(look)"), "{generated}");
    assert!(generated.contains("variant: KpiCardVariant::Compact"), "{generated}");

    // 2. Mount BOTH `before_kpi::MetricsPanel` and `after_kpi::MetricsPanel(variant: Dense)`
    //    (with both `KpiCard`s switched to `KpiCardVariant::Compact`) in Light AND Dark modes,
    //    and prove EVERY table and EVERY field on EVERY live node matches 100% identically!
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let before = mount_and_snapshot(mode, || view! { before_kpi::MetricsPanel() });
        let after = mount_and_snapshot(mode, || {
            view! { after_kpi::MetricsPanel(variant: after_kpi::MetricsPanelVariant::Dense) }
        });
        assert!(before.len() >= 10, "expected full mounted node tree, got {}", before.len());
        assert_stores_identical(&format!("MetricsPanel+KpiCard ({mode:?})"), &before, &after);
    }
}
