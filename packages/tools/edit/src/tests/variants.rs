//! Tests for deriving the first variant and adding further variants across single and multiple files.

use std::path::Path;

use crate::{read, Asked, EditError, Project, RollbackOutcome};

fn offset_of(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("expected `{needle}` in:\n{text}"))
}

#[test]
fn derives_first_variant_multi_slot_with_shared_styles_and_single_undo() {
    let src = r#"use nativeview_style::{tw, StyleSpec};
use nativeview_view::{component, view, TextProp, View};

#[component]
pub fn KpiCard(label: &'static str, value: TextProp, value_class: StyleSpec) -> impl View {
    view! {
        Card(
            variant: CardVariant::Elevated,
            class: "flex-1 p-2.5 gap-1 bg-card rounded-lg border border-border",
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Text(label, class: "text-[10px] text-muted-foreground uppercase")
            Text(value, class: value_class)
        }
    }
}

fn page() -> impl View {
    view! {
        KpiCard(label: "FRAMES", value: "60", value_class: tw!("text-[18px]"))
    }
}
"#;
    let path = Path::new("src/metrics.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let def_off = offset_of(src, "KpiCard(label");
    let use_off = offset_of(src, "KpiCard(label: \"FRAMES\"");
    let added = project
        .add_variant(path, def_off, Some((path, use_off)), "Compact")
        .unwrap();

    assert_eq!(added.component, "KpiCard");
    assert_eq!(added.recipe, "KpiCardRecipe");
    assert_eq!(added.axis, "variant");
    assert_eq!(added.enum_name, "KpiCardVariant");
    assert_eq!(added.variant, "Compact");
    assert!(added.created_recipe);
    assert_eq!(added.shared.len(), 2, "nv_style and value_class stay shared: {:?}", added.shared);

    let out = project.document(path).unwrap().text();
    assert!(out.contains("use nativeview_style::{recipe, tw, StyleSpec};"), "{out}");
    assert!(out.contains("recipe! {\n    pub struct KpiCardRecipe {"), "{out}");
    assert!(out.contains("slots: { root, label },"), "{out}");
    assert!(!out.contains("base:"), "classes must go in arms, not base:\n{out}");
    assert!(out.contains("Default => {"), "{out}");
    assert!(out.contains("Compact => {"), "{out}");
    assert!(out.contains("#[prop(default)] variant: KpiCardVariant"), "{out}");
    assert!(out.contains("let look = KpiCardRecipeProps { variant };"), "{out}");
    assert!(out.contains("class: KpiCardRecipe.root(look)"), "{out}");
    assert!(out.contains("class: KpiCardRecipe.label(look)"), "{out}");
    assert!(out.contains("variant: KpiCardVariant::Compact"), "{out}");

    // `read()` tags classes inside variant arms with their variant name.
    let compact_off = out.find("Compact =>").unwrap();
    let lit_off = out[compact_off..].find("\"flex-1").unwrap() + compact_off;
    let code = read(out, &[Asked { offset: lit_off, input: None, required: &[] }])
        .remove(0)
        .unwrap();
    assert_eq!(code.value.as_ref().and_then(|v| v.variant.as_deref()), Some("Compact"));

    // One undo restores every byte identically.
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), src);
}

#[test]
fn derives_tw_cn_if_else_two_slots_and_non_move_closures_vs_iterator_adaptors() {
    let src = r#"use nativeview_style::{cn, tw, StyleSpec};
use nativeview_view::{component, view, For, View};

fn helper_class(flag: bool) -> StyleSpec {
    tw!("border")
}

#[component]
fn RowList(items: Vec<i32>, variant: bool) -> impl View {
    const FIXED: StyleSpec = tw!("opacity-50");
    let badge = |active: bool| -> StyleSpec {
        cn((
            tw!("px-2 py-1"),
            if active { tw!("bg-primary") } else { tw!("bg-muted") },
        ))
    };
    let rendered: Vec<_> = items.iter().map(|item| view! { Text("x", class: "text-xs") }).collect();
    view! {
        Node(class: "flex-col gap-2") {
            {For::new(
                move || vec![1, 2],
                |i| *i,
                |row| {
                    let c = cn((tw!("rounded-md"), helper_class(variant)));
                    view! { Node(class: c) { Text("item", class: "text-sm") } }
                },
            )}
        }
    }
}
"#;
    let path = Path::new("src/list.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let def_off = offset_of(src, "RowList(items");
    let added = project.add_variant(path, def_off, None, "Dense").unwrap();

    // Prop `variant` already exists -> axis falls back to `look` (`RowListLook`).
    assert_eq!(added.axis, "look");
    assert_eq!(added.enum_name, "RowListLook");
    // `const FIXED` stays untouched and reported in `shared`.
    assert!(added.shared.iter().any(|s| s.code.contains("const FIXED")), "{:?}", added.shared);

    let out = project.document(path).unwrap().text();
    assert!(out.contains("const FIXED: StyleSpec = tw!(\"opacity-50\");"), "const must stay untouched:\n{out}");
    assert!(out.contains("#[prop(default)] look: RowListLook"), "{out}");
    assert!(out.contains("let recipe_look = RowListRecipeProps { look };"), "{out}");
    // Non-move closures (`let badge = |active|` and `For::new(..., |row|)`) gain `move ` when
    // they do not borrow a shared outer binding.
    assert!(out.contains("let badge = move |active: bool| -> StyleSpec"), "{out}");
    // `|row|` references `variant`, which is not used elsewhere in `RowList`, so `move ` is safe.
    assert!(out.contains("move |row| {"), "{out}");
    // Iterator adaptor `.map(|item| ...)` does NOT gain `move `.
    assert!(out.contains(".map(|item| view!"), "{out}");
    // Both `if/else` `tw!` branches become distinct slots!
    assert!(out.contains("\"bg-primary\""), "{out}");
    assert!(out.contains("\"bg-muted\""), "{out}");
    assert!(!out.contains("tw!(\"bg-primary\")"), "{out}");
    assert!(!out.contains("tw!(\"bg-muted\")"), "{out}");
}

#[test]
fn refuses_invalid_names_zero_literals_and_macro_generated_components() {
    let src = r#"macro_rules! make_card {
    ($name:ident) => {
        #[component]
        fn $name() -> impl View { view! { Node(class: "p-4") } }
    };
}
make_card!(GeneratedCard);

#[component]
fn EmptyComp() -> impl View {
    view! { Node() { Text("hi") } }
}
"#;
    let path = Path::new("src/bad.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let empty_off = offset_of(src, "EmptyComp()");
    for bad in ["", "compact", "123Bad", "foo bar", "fn", "Self"] {
        let err = project.add_variant(path, empty_off, None, bad).unwrap_err();
        assert!(matches!(err, EditError::Variant(_)), "{bad}: {err:?}");
    }

    let err_empty = project.add_variant(path, empty_off, None, "Compact").unwrap_err();
    assert!(err_empty.to_string().contains("no class literals"), "{err_empty}");

    let macro_off = offset_of(src, "make_card!(GeneratedCard)");
    let err_macro = project.add_variant(path, macro_off, None, "Compact").unwrap_err();
    assert!(err_macro.to_string().contains("macro-generated"), "{err_macro}");

    let inside_macro_rules = offset_of(src, "fn $name");
    let err_rules = project.add_variant(path, inside_macro_rules, None, "Compact").unwrap_err();
    assert!(err_rules.to_string().contains("macro-generated"), "{err_rules}");
}

#[test]
fn extends_existing_recipe_copying_active_arm_and_compound_rules() {
    let src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    pub struct ButtonRecipe {
        slots: { root, label, icon },
        variants: {
            variant: {
                Default => { root: "bg-primary", label: "text-primary-foreground" },
                Ghost => { root: "bg-transparent", label: "text-foreground" },
            },
            size: {
                Sm => { root: "px-2" },
                Md => { root: "px-4" },
            },
        },
        compound_variants: [
            { when: { variant: Ghost, size: Sm }, styles: { root: "px-1.5" } },
            { when: { variant: Default, size: Sm }, styles: { root: "px-2.5" } },
        ],
        compound_slots: [
            { slots: [label, icon], when: { variant: Ghost }, class: "opacity-80" },
        ],
        default_variants: { variant: Default, size: Md },
    }
}

#[component]
pub fn Button(#[prop(default)] variant: ButtonVariant, #[prop(default)] size: ButtonSize) -> impl View {
    let look = ButtonRecipeProps { variant, size };
    view! { Node(class: ButtonRecipe.root(look)) { Text("ok", class: ButtonRecipe.label(look)) } }
}

fn page() -> impl View {
    view! { Button(variant: ButtonVariant::Ghost, size: ButtonSize::Sm) }
}
"#;
    let path = Path::new("src/button.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let def_off = offset_of(src, "Button(#");
    let use_off = offset_of(src, "Button(variant: ButtonVariant::Ghost");
    let added = project
        .add_variant(path, def_off, Some((path, use_off)), "Subtle")
        .unwrap();

    assert!(!added.created_recipe);
    assert_eq!(added.enum_name, "ButtonVariant");
    let out = project.document(path).unwrap().text();
    // Copied Ghost arm (the active variant at the selected call site!), NOT Default.
    assert!(out.contains("Subtle => { root: \"bg-transparent\", label: \"text-foreground\" },"), "{out}");
    // Copied matching compound_variants AND compound_slots for Ghost, NOT Default!
    assert!(out.contains("{ when: { variant: Subtle, size: Sm }, styles: { root: \"px-1.5\" } },"), "{out}");
    assert!(!out.contains("{ when: { variant: Subtle, size: Sm }, styles: { root: \"px-2.5\" } }"), "{out}");
    assert!(out.contains("{ slots: [label, icon], when: { variant: Subtle }, class: \"opacity-80\" },"), "{out}");
    // Call site switched to Subtle.
    assert!(out.contains("Button(variant: ButtonVariant::Subtle, size: ButtonSize::Sm)"), "{out}");

    // Duplicate variant name refused cleanly.
    let def_off2 = offset_of(out, "Button(#");
    let dup = project.add_variant(path, def_off2, None, "Subtle").unwrap_err();
    assert!(dup.to_string().contains("already exists"), "{dup}");
}

#[test]
fn recipe_without_enum_axis_moves_base_to_first_axis_and_updates_props_literals() {
    let src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    struct ChipRecipe {
        slots: { root },
        base: {
            root: "px-2 py-1 rounded-full",
        },
        variants: {
            active: bool {
                true => { root: "bg-primary" },
            },
        },
        default_variants: { active: false },
    }
}

fn preview_props() -> ChipRecipeProps {
    ChipRecipeProps { active: true }
}

#[component]
fn Chip(active: bool) -> impl View {
    let look = ChipRecipeProps { active };
    view! { Node(class: ChipRecipe.root(look)) }
}
"#;
    let path = Path::new("src/chip.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let def_off = offset_of(src, "Chip(active");
    let added = project.add_variant(path, def_off, None, "Outline").unwrap();
    assert_eq!(added.axis, "variant");
    assert_eq!(added.enum_name, "ChipVariant");

    let out = project.document(path).unwrap().text();
    assert!(!out.contains("base:"), "base must move into first axis arms:\n{out}");
    let var_pos = out.find("variant: {").expect("variant axis added");
    let active_pos = out.find("active: bool").expect("active axis kept");
    assert!(var_pos < active_pos, "variant must be the FIRST axis to preserve layer order:\n{out}");
    assert!(out.contains("Default => {\n                    root: \"px-2 py-1 rounded-full\","), "{out}");
    assert!(out.contains("Outline => {\n                    root: \"px-2 py-1 rounded-full\","), "{out}");
    assert!(out.contains("default_variants: { variant: Default, active: false }"), "{out}");
    assert!(out.contains("ChipRecipeProps { active: true, ..Default::default() }"), "{out}");
    assert!(out.contains("ChipRecipeProps { variant, active }"), "{out}");
    assert!(out.contains("#[prop(default)] variant: ChipVariant"), "{out}");
}

#[test]
fn app_defined_enum_extends_when_non_exhaustive_and_refuses_exhaustive_match_with_file_line() {
    let swatch_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwatchTone {
    Primary,
    Accent,
}

recipe! {
    struct SwatchRecipe {
        slots: { dot },
        variants: {
            tone: SwatchTone {
                Primary => { dot: "bg-primary" },
                Accent => { dot: "bg-accent" },
            },
        },
        default_variants: { tone: Primary },
    }
}

#[component]
pub fn Swatch(tone: SwatchTone) -> impl View {
    let look = SwatchRecipeProps { tone };
    view! { Node(class: SwatchRecipe.dot(look)) }
}
"#;
    let matcher_src = r#"use crate::swatch::SwatchTone;

fn label(tone: SwatchTone) -> &'static str {
    match tone {
        SwatchTone::Primary => "primary",
        SwatchTone::Accent => "accent",
    }
}
"#;
    let swatch_path = Path::new("src/swatch.rs");
    let matcher_path = Path::new("src/matcher.rs");
    let mut project = Project::new();
    project.insert(swatch_path, swatch_src);
    project.insert(matcher_path, matcher_src);

    let def_off = offset_of(swatch_src, "Swatch(tone");
    let err = project.add_variant(swatch_path, def_off, None, "Warning").unwrap_err();
    assert!(
        err.to_string().contains("src/matcher.rs:4"),
        "expected exhaustive match file:line, got: {err}"
    );

    // Adding a wildcard arm makes it non-exhaustive -> adding `Warning` succeeds!
    project.external_save(
        matcher_path,
        &matcher_src.replace("SwatchTone::Accent => \"accent\",", "SwatchTone::Accent => \"accent\",\n        _ => \"other\","),
    );
    let added = project.add_variant(swatch_path, def_off, None, "Warning").unwrap();
    assert_eq!(added.enum_name, "SwatchTone");
    let out = project.document(swatch_path).unwrap().text();
    assert!(out.contains("Accent,\n    Warning,\n}"), "{out}");
    assert!(out.contains("Warning => { dot: \"bg-primary\" },"), "{out}");
}

#[test]
fn refuses_library_enum_and_extends_recipe() {
    let lib_enum_src = r#"use nativeview_style::recipe;
use nativeview_ui::ButtonVariant;
use nativeview_view::{component, view, View};

recipe! {
    struct MyBtnRecipe {
        slots: { root },
        variants: {
            variant: ButtonVariant {
                Primary => { root: "bg-primary" },
            },
        },
    }
}

#[component]
fn MyBtn(variant: ButtonVariant) -> impl View {
    let look = MyBtnRecipeProps { variant };
    view! { Node(class: MyBtnRecipe.root(look)) }
}
"#;
    let extends_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    struct PillRecipe extends ButtonRecipe {
        base: { root: "rounded-full" },
    }
}

#[component]
fn Pill() -> impl View {
    let _ = PillRecipe;
    view! { Node(class: "p-2") }
}
"#;
    let p1 = Path::new("src/lib_enum.rs");
    let p2 = Path::new("src/ext.rs");
    let mut project = Project::new();
    project.insert(p1, lib_enum_src);
    project.insert(p2, extends_src);

    let err1 = project
        .add_variant(p1, offset_of(lib_enum_src, "MyBtn("), None, "Fancy")
        .unwrap_err();
    assert!(err1.to_string().contains("external enum"), "{err1}");

    let err2 = project
        .add_variant(p2, offset_of(extends_src, "Pill("), None, "Fancy")
        .unwrap_err();
    assert!(err2.to_string().contains("extends"), "{err2}");
}

#[test]
fn updates_cross_file_use_and_pub_use_reexports_and_undoes_atomically() {
    let card_src = r#"use nativeview_style::StyleSpec;
use nativeview_view::{component, view, View};

#[component]
pub fn MetricCard(title: &'static str) -> impl View {
    view! { Node(class: "p-4 bg-card") { Text(title, class: "text-sm") } }
}
"#;
    let mod_src = "pub mod card;\npub use card::MetricCard;\n";
    let page_src = r#"use crate::ui::MetricCard;

fn page() -> impl View {
    MetricCard::new("Latency")
}
"#;
    let card_p = Path::new("src/ui/card.rs");
    let mod_p = Path::new("src/ui/mod.rs");
    let page_p = Path::new("src/page.rs");

    let mut project = Project::new();
    project.insert(card_p, card_src);
    project.insert(mod_p, mod_src);
    project.insert(page_p, page_src);

    let def_off = offset_of(card_src, "MetricCard(");
    let use_off = offset_of(page_src, "MetricCard::new");
    let added = project
        .add_variant(card_p, def_off, Some((page_p, use_off)), "Compact")
        .unwrap();
    assert_eq!(added.disk_ops.len(), 3, "all 3 files changed in one atomic step");

    assert!(project.document(mod_p).unwrap().text().contains("pub use card::{MetricCard, MetricCardVariant};"));
    assert!(project.document(page_p).unwrap().text().contains("use crate::ui::{MetricCard, MetricCardVariant};"));
    assert!(project.document(page_p).unwrap().text().contains("MetricCard::new(\"Latency\").variant(MetricCardVariant::Compact)"));

    // One undo restores all 3 files byte-for-byte!
    let undone = project.undo().unwrap();
    assert_eq!(undone.len(), 3);
    assert_eq!(project.document(card_p).unwrap().text(), card_src);
    assert_eq!(project.document(mod_p).unwrap().text(), mod_src);
    assert_eq!(project.document(page_p).unwrap().text(), page_src);

    // One redo replays all 3 files!
    let redone = project.redo().unwrap();
    assert_eq!(redone.len(), 3);
    assert!(project.document(page_p).unwrap().text().contains("MetricCardVariant::Compact"));

    // `rollback_step(added.step_id)` undoes AND removes from redo stack!
    let RollbackOutcome::Reverted(rolled) = project.rollback_step(added.step_id) else {
        panic!("expected targeted step rollback");
    };
    assert_eq!(rolled.len(), 3);
    assert!(!project.can_undo() && !project.can_redo());
    assert_eq!(project.document(card_p).unwrap().text(), card_src);
}
