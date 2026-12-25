//! Targeted regression tests for Slice 3B adversarial review findings in `nativeview-edit`:
//! C1 (`StepId` targeted rollback), H5 (exhaustive `match` accuracy), H6 (builder props &
//! cross-file `Props`), M1–M7 (closure borrow safety, name/type collisions, `"Default"`,
//! single-line `recipe!`, struct-literal field parsing, component prop != axis, enum
//! discriminants), and LOW (unused `tw` cleanup, descriptive slot names, single-line indentation,
//! module-path-scoped `pub use`).

use std::path::{Path, PathBuf};

use crate::{Change, DiskOp, Patch, Project, RollbackOutcome, StepOp};

fn offset_of(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("expected `{needle}` in:\n{text}"))
}

fn text_patch(doc_text: &str, needle: &str, replacement: &str) -> Patch {
    let start = offset_of(doc_text, needle);
    Patch::new(vec![Change::new(start..start + needle.len(), replacement)])
}

#[test]
fn c1_rollback_step_handles_newer_edit_already_undone_and_coalesced_steps() {
    // 1. Newer non-overlapping edit during build: rollback_step reverts ONLY the variant step,
    //    keeping the newer edit intact and still undoable.
    let mut project = Project::new();
    let a = PathBuf::from("src/a.rs");
    let b = PathBuf::from("src/b.rs");
    let a0 = "let header = \"v1\";\nlet footer = \"f1\";\n";
    let b0 = "let b = 1;\n";
    project.insert(&a, a0);
    project.insert(&b, b0);

    let (variant_id, _) = project
        .apply_step(vec![StepOp::Edited {
            path: a.clone(),
            patch: text_patch(a0, "\"v1\"", "\"variant\""),
        }])
        .unwrap();
    let variant_id = variant_id.unwrap();

    // Newer edit arrives on disjoint lines of `a.rs` and on `b.rs`.
    let a1 = project.document(&a).unwrap().text().to_owned();
    let (newer_id, _) = project
        .apply_step(vec![
            StepOp::Edited { path: a.clone(), patch: text_patch(&a1, "\"f1\"", "\"f2\"") },
            StepOp::Edited { path: b.clone(), patch: text_patch(b0, "1", "2") },
        ])
        .unwrap();
    assert!(newer_id.unwrap() > variant_id);

    let RollbackOutcome::Reverted(ops) = project.rollback_step(variant_id) else {
        panic!("expected buried non-overlapping step to roll back cleanly");
    };
    assert_eq!(ops.len(), 1);
    assert_eq!(project.document(&a).unwrap().text(), "let header = \"v1\";\nlet footer = \"f2\";\n");
    assert_eq!(project.document(&b).unwrap().text(), "let b = 2;\n");
    // The newer edit is STILL cleanly undoable!
    project.undo().unwrap();
    assert_eq!(project.document(&a).unwrap().text(), a0);
    assert_eq!(project.document(&b).unwrap().text(), b0);

    // 2. User already undid the variant step during build: rollback_step must be a no-op and
    //    must NOT undo an earlier unrelated step!
    let mut project2 = Project::new();
    project2.insert(&a, a0);
    let (_earlier_id, _) = project2
        .apply_step(vec![StepOp::Edited {
            path: a.clone(),
            patch: text_patch(a0, "\"f1\"", "\"f2\""),
        }])
        .unwrap();
    let cur = project2.document(&a).unwrap().text().to_owned();
    let (var_id2, _) = project2
        .apply_step(vec![StepOp::Edited {
            path: a.clone(),
            patch: text_patch(&cur, "\"v1\"", "\"v2\""),
        }])
        .unwrap();
    let var_id2 = var_id2.unwrap();
    project2.undo().unwrap(); // User undid the variant step!
    assert_eq!(project2.rollback_step(var_id2), RollbackOutcome::AlreadyUndone);
    // Earlier unrelated edit is STILL present and intact!
    assert_eq!(project2.document(&a).unwrap().text(), "let header = \"v1\";\nlet footer = \"f2\";\n");
    assert_eq!(project2.step_count(false), 1);

    // 3. Overlapping newer edit on the exact bytes of `variant_id`: must return Conflicted and
    //    leave the user's newer edit untouched!
    let mut project3 = Project::new();
    project3.insert(&a, a0);
    let (v_id3, _) = project3
        .apply_step(vec![StepOp::Edited {
            path: a.clone(),
            patch: text_patch(a0, "\"v1\"", "\"variant\""),
        }])
        .unwrap();
    let cur3 = project3.document(&a).unwrap().text().to_owned();
    project3
        .apply_step(vec![StepOp::Edited {
            path: a.clone(),
            patch: text_patch(&cur3, "\"variant\"", "\"user_custom\""),
        }])
        .unwrap();
    let RollbackOutcome::Conflicted(paths) = project3.rollback_step(v_id3.unwrap()) else {
        panic!("expected conflict when newer edit overlapped variant bytes");
    };
    assert_eq!(paths, vec![a.clone()]);
    assert_eq!(
        project3.document(&a).unwrap().text(),
        "let header = \"user_custom\";\nlet footer = \"f1\";\n"
    );

    // 4. Two variant steps coalesced into one failed build -> rollback_steps rolls back BOTH
    //    and composes per-file DiskOps!
    let mut project4 = Project::new();
    project4.insert(&a, a0);
    let (id_a, _) = project4
        .apply_step(vec![StepOp::Edited {
            path: a.clone(),
            patch: text_patch(a0, "\"v1\"", "\"v2\""),
        }])
        .unwrap();
    let cur4 = project4.document(&a).unwrap().text().to_owned();
    let (id_b, _) = project4
        .apply_step(vec![StepOp::Edited {
            path: a.clone(),
            patch: text_patch(&cur4, "\"v2\"", "\"v3\""),
        }])
        .unwrap();
    let RollbackOutcome::Reverted(combined) =
        project4.rollback_steps(&[id_a.unwrap(), id_b.unwrap()])
    else {
        panic!("expected both coalesced steps to revert");
    };
    assert_eq!(
        combined,
        vec![DiskOp::Replace {
            path: a.clone(),
            expected: "let header = \"v3\";\nlet footer = \"f1\";\n".into(),
            text: a0.into(),
        }]
    );
    assert_eq!(project4.document(&a).unwrap().text(), a0);
    assert!(!project4.can_undo() && !project4.can_redo());
}

#[test]
fn h5_exhaustive_match_catches_self_alias_generated_enum_and_allows_wrapped_wildcards() {
    let base_enum = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Default,
    Accent,
}

recipe! {
    struct PillRecipe {
        slots: { root },
        variants: {
            tone: Tone {
                Default => { root: "bg-muted" },
                Accent => { root: "bg-primary" },
            },
        },
        default_variants: { tone: Default },
    }
}

#[component]
pub fn Pill(tone: Tone) -> impl View {
    let look = PillRecipeProps { tone };
    view! { Node(class: PillRecipe.root(look)) }
}
"#;
    let p_pill = Path::new("src/pill.rs");
    let p_other = Path::new("src/other.rs");

    // Case 1: `impl Tone { fn name(&self) { match self { Self::Default => ..., Self::Accent => ... } } }`
    let impl_self = r#"use crate::pill::Tone;
impl Tone {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Default => "d",
            Self::Accent => "a",
        }
    }
}
"#;
    let mut proj = Project::new();
    proj.insert(p_pill, base_enum);
    proj.insert(p_other, impl_self);
    let err = proj
        .add_variant(p_pill, offset_of(base_enum, "Pill("), None, "Subtle")
        .unwrap_err();
    assert!(err.to_string().contains("src/other.rs:4"), "expected Self match refusal: {err}");

    // Case 2: Aliased import `use crate::pill::Tone as T; match x { T::Default => ..., T::Accent => ... }`
    let aliased = r#"use crate::pill::Tone as T;
fn f(x: T) -> u8 {
    match x {
        T::Default => 0,
        T::Accent => 1,
    }
}
"#;
    proj.external_save(p_other, aliased);
    let err = proj
        .add_variant(p_pill, offset_of(base_enum, "Pill("), None, "Subtle")
        .unwrap_err();
    assert!(err.to_string().contains("src/other.rs:3"), "expected alias match refusal: {err}");

    // Case 3: Wrapped wildcard `match opt { Some(Tone::Default) => ..., Some(_) => ..., None => ... }`
    // must NOT be falsely refused!
    let wrapped_wild = r#"use crate::pill::Tone;
fn f(opt: Option<Tone>) -> u8 {
    match opt {
        Some(Tone::Default) => 1,
        Some(_) => 2,
        None => 0,
    }
}
"#;
    proj.external_save(p_other, wrapped_wild);
    proj.add_variant(p_pill, offset_of(base_enum, "Pill("), None, "Subtle")
        .expect("Some(_) covers new variants inside Option<Tone>");

    // Case 4: `recipe!`-generated enum exhaustive match must ALSO be caught!
    let gen_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    pub struct TagRecipe {
        slots: { root },
        variants: {
            variant: {
                Default => { root: "bg-muted" },
                Bold => { root: "bg-primary" },
            },
        },
        default_variants: { variant: Default },
    }
}

#[component]
pub fn Tag(#[prop(default)] variant: TagVariant) -> impl View {
    let look = TagRecipeProps { variant };
    view! { Node(class: TagRecipe.root(look)) }
}

fn tag_label(v: TagVariant) -> &'static str {
    match v {
        TagVariant::Default => "d",
        TagVariant::Bold => "b",
    }
}
"#;
    let p_tag = Path::new("src/tag.rs");
    let mut proj_gen = Project::new();
    proj_gen.insert(p_tag, gen_src);
    let err = proj_gen
        .add_variant(p_tag, offset_of(gen_src, "Tag(#"), None, "Quiet")
        .unwrap_err();
    assert!(
        err.to_string().contains("TagVariant") && err.to_string().contains("src/tag.rs:24"),
        "expected generated-enum exhaustive match refusal: {err}"
    );
}

#[test]
fn h6_and_m5_builder_props_cross_file_literals_and_field_name_parsing() {
    let chip_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    pub struct ChipRecipe {
        slots: { root },
        base: {
            root: "px-2 py-1",
        },
        variants: {
            active: bool {
                true => { root: "bg-primary" },
            },
        },
        default_variants: { active: false },
    }
}

#[component]
pub fn Chip(active: bool) -> impl View {
    let look = ChipRecipeProps::default().active(active);
    view! { Node(class: ChipRecipe.root(look)) }
}
"#;
    // Cross-file struct literal whose value contains the substring "variant" (`is_variant_on`),
    // which must NOT fool field detection (M5) and MUST get `..Default::default()` (H6)!
    let other_src = r#"use crate::chip::ChipRecipeProps;

pub fn make_props(is_variant_on: bool) -> ChipRecipeProps {
    ChipRecipeProps { active: is_variant_on }
}
"#;
    let p_chip = Path::new("src/chip.rs");
    let p_other = Path::new("src/other.rs");
    let mut proj = Project::new();
    proj.insert(p_chip, chip_src);
    proj.insert(p_other, other_src);

    proj.add_variant(p_chip, offset_of(chip_src, "Chip(active"), None, "Outline")
        .unwrap();

    let out_chip = proj.document(p_chip).unwrap().text();
    assert!(
        out_chip.contains("ChipRecipeProps::default().variant(variant).active(active)"),
        "builder chain must wire `.variant(variant)`:\n{out_chip}"
    );
    let out_other = proj.document(p_other).unwrap().text();
    assert!(
        out_other.contains("ChipRecipeProps { active: is_variant_on, ..Default::default() }"),
        "cross-file Props literal must get `..Default::default()` even when value mentions `variant`:\n{out_other}"
    );

    // Component that does NOT construct `<Recipe>Props` directly must refuse cleanly instead of
    // silently ignoring the new variant!
    let opaque_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    pub struct OpaqueRecipe {
        slots: { root },
        base: { root: "p-2" },
    }
}

#[component]
pub fn Opaque(props: OpaqueRecipeProps) -> impl View {
    view! { Node(class: OpaqueRecipe.root(props)) }
}
"#;
    let p_opaque = Path::new("src/opaque.rs");
    let mut proj2 = Project::new();
    proj2.insert(p_opaque, opaque_src);
    let err = proj2
        .add_variant(p_opaque, offset_of(opaque_src, "Opaque("), None, "Compact")
        .unwrap_err();
    assert!(err.to_string().contains("does not construct"), "{err}");
}

#[test]
fn m1_closure_borrowing_non_copy_vec_used_after_does_not_get_move() {
    let src = r#"use nativeview_view::{component, view, View};

#[component]
fn Summary(items: Vec<String>) -> impl View {
    let render_header = || view! { Node(class: "p-2") { Text(format!("{}", items.len())) } };
    let header = render_header();
    let count = items.len();
    view! {
        Node(class: "flex-col gap-2") {
            {header}
            Text(format!("{count}"), class: "text-xs")
        }
    }
}
"#;
    let path = Path::new("src/summary.rs");
    let mut proj = Project::new();
    proj.insert(path, src);

    proj.add_variant(path, offset_of(src, "Summary("), None, "Compact")
        .unwrap();
    let out = proj.document(path).unwrap().text();
    // `render_header` borrows `items` (which is used later in `items.len()`), so adding `move`
    // would cause E0382! It must stay non-`move`.
    assert!(
        out.contains("let render_header = || view!"),
        "closure borrowing shared `items` must NOT get `move`:\n{out}"
    );
    assert!(!out.contains("let render_header = move ||"), "{out}");

    // Conversely, a `'static` `For::new` render closure whose inner closure params share names
    // with a SIBLING closure's local `let` bindings MUST still get `move ` (RemoteCursorsOverlay).
    let sibling_src = r#"use nativeview_view::{component, view, For, View};

#[component]
fn Overlay() -> impl View {
    let presence = 1usize;
    view! {
        Node(class: "fixed") {
            {For::new(
                move || {
                    let (label, idx) = ("a", presence);
                    vec![(label, idx)]
                },
                |(_, idx)| *idx,
                |row| {
                    let f = move || row.with(|(label, idx)| format!("{label}-{idx}"));
                    view! { Node(class: "pill") { Text(f, class: "text-xs") } }
                },
            )}
        }
    }
}
"#;
    let p_sib = Path::new("src/overlay.rs");
    let mut proj2 = Project::new();
    proj2.insert(p_sib, sibling_src);
    proj2.add_variant(p_sib, offset_of(sibling_src, "Overlay("), None, "Compact").unwrap();
    let out2 = proj2.document(p_sib).unwrap().text();
    assert!(
        out2.contains("move |row| {"),
        "sibling closure locals must not suppress `move ` on For::new render closure:\n{out2}"
    );
}

#[test]
fn m2_m3_m4_m6_m7_and_low_edge_cases() {
    // M2: Destructuring pattern `(look, n)` + closure param `|variant|` + existing `CardVariant` type
    let m2_src = r#"use nativeview_view::{component, view, View};

pub enum CardVariant { Legacy }

#[component]
fn Card(pair: (i32, i32)) -> impl View {
    let (look, n) = pair;
    let _f = |variant: i32| variant + look + n;
    view! { Node(class: "p-4 bg-card") { Text("Title", class: "text-sm") } }
}
"#;
    let p_m2 = Path::new("src/m2.rs");
    let mut proj = Project::new();
    proj.insert(p_m2, m2_src);
    // M3: `"Default"` rejected on first derivation.
    let err_def = proj
        .add_variant(p_m2, offset_of(m2_src, "Card("), None, "Default")
        .unwrap_err();
    assert!(err_def.to_string().contains("Default"), "{err_def}");

    let added = proj
        .add_variant(p_m2, offset_of(m2_src, "Card("), None, "Compact")
        .unwrap();
    // Neither `variant` (closure param / existing `CardVariant`) nor `look` (destructured local)
    // can be used -> falls back to `style_variant_2` and `recipe_look`!
    assert_eq!(added.axis, "style_variant_2");
    assert_eq!(added.enum_name, "CardStyleVariant2");
    let out_m2 = proj.document(p_m2).unwrap().text();
    assert!(out_m2.contains("let recipe_look = CardRecipeProps { style_variant_2 };"), "{out_m2}");

    // M4: Single-line `recipe!` with `base` must NOT panic or delete sibling sections!
    let m4_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};
recipe! { struct OneLineRecipe { slots: { root }, base: { root: "p-2" }, variants: { active: bool { true => { root: "p-4" } } } } }
#[component]
fn OneLine(active: bool) -> impl View { let look = OneLineRecipeProps { active }; view! { Node(class: OneLineRecipe.root(look)) } }
"#;
    let p_m4 = Path::new("src/m4.rs");
    let mut proj4 = Project::new();
    proj4.insert(p_m4, m4_src);
    proj4
        .add_variant(p_m4, offset_of(m4_src, "OneLine("), None, "Compact")
        .expect("single-line recipe with base must not panic");
    let out_m4 = proj4.document(p_m4).unwrap().text();
    assert!(!out_m4.contains("base:"), "{out_m4}");
    assert!(out_m4.contains("Compact => { root: \"p-2\" }"), "{out_m4}");
    assert!(out_m4.contains("active: bool"), "{out_m4}");

    // M6: Component prop name (`kind`) differs from recipe axis name (`variant`) -> call site
    // switches `kind: BtnVariant::Quiet` (NOT `variant: ...`)!
    let m6_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    pub struct BtnRecipe {
        slots: { root },
        variants: {
            variant: {
                Primary => { root: "bg-primary" },
                Ghost => { root: "bg-transparent" },
            },
        },
        default_variants: { variant: Primary },
    }
}

#[component]
pub fn Btn(#[prop(default)] kind: BtnVariant) -> impl View {
    let look = BtnRecipeProps { variant: kind };
    view! { Node(class: BtnRecipe.root(look)) }
}

fn page() -> impl View {
    view! { Btn(kind: BtnVariant::Ghost) }
}
"#;
    let p_m6 = Path::new("src/m6.rs");
    let mut proj6 = Project::new();
    proj6.insert(p_m6, m6_src);
    proj6
        .add_variant(
            p_m6,
            offset_of(m6_src, "Btn(#"),
            Some((p_m6, offset_of(m6_src, "Btn(kind:"))),
            "Quiet",
        )
        .unwrap();
    let out_m6 = proj6.document(p_m6).unwrap().text();
    assert!(out_m6.contains("Quiet => { root: \"bg-transparent\" },"), "copied Ghost arm:\n{out_m6}");
    assert!(out_m6.contains("Btn(kind: BtnVariant::Quiet)"), "switched `kind:`, not `variant:`:\n{out_m6}");

    // M7: Enum with explicit discriminant `Accent = 7` (no trailing comma) preserves `= 7`!
    let m7_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscTone {
    Default = 1,
    Accent = 7
}

recipe! {
    struct DiscRecipe {
        slots: { root },
        variants: {
            tone: DiscTone {
                Default => { root: "p-1" },
                Accent => { root: "p-2" },
            },
        },
        default_variants: { tone: Default },
    }
}

#[component]
pub fn Disc(tone: DiscTone) -> impl View {
    let look = DiscRecipeProps { tone };
    view! { Node(class: DiscRecipe.root(look)) }
}
"#;
    let p_m7 = Path::new("src/m7.rs");
    let mut proj7 = Project::new();
    proj7.insert(p_m7, m7_src);
    proj7
        .add_variant(p_m7, offset_of(m7_src, "Disc(tone"), None, "Bold")
        .unwrap();
    let out_m7 = proj7.document(p_m7).unwrap().text();
    assert!(out_m7.contains("Accent = 7,\n    Bold,\n}"), "must preserve `= 7`:\n{out_m7}");

    // LOW: Unused `tw` import replaced by `recipe`, descriptive slot names, single-line component
    // indentation, and module-path-scoped `pub use` (unrelated `pub use other_crate::Widget;` untouched).
    let low_widget = r#"use nativeview_style::tw;
use nativeview_view::{component, view, View};

#[component]
pub fn Widget() -> impl View { view! { Node(class: tw!("p-2")) { Node(class: "flex-row gap-1") { Text("Heading", class: "text-sm") } } } }
"#;
    let low_mod = "pub mod widget;\npub use widget::Widget;\n";
    let low_unrelated = "pub use third_party::Widget;\n";
    let low_page = "use crate::ui::Widget;\nfn p() -> impl View { view! { Widget() } }\n";

    let pw = Path::new("src/ui/widget.rs");
    let pm = Path::new("src/ui/mod.rs");
    let pu = Path::new("src/other.rs");
    let pp = Path::new("src/page.rs");
    let mut proj_low = Project::new();
    proj_low.insert(pw, low_widget);
    proj_low.insert(pm, low_mod);
    proj_low.insert(pu, low_unrelated);
    proj_low.insert(pp, low_page);

    proj_low
        .add_variant(pw, offset_of(low_widget, "Widget()"), Some((pp, offset_of(low_page, "Widget()"))), "Compact")
        .unwrap();
    let out_w = proj_low.document(pw).unwrap().text();
    assert!(out_w.contains("use nativeview_style::recipe;"), "unused `tw` replaced cleanly:\n{out_w}");
    assert!(!out_w.contains("use nativeview_style::tw;"), "{out_w}");
    assert!(out_w.contains("slots: { root, row, heading },"), "descriptive slot names:\n{out_w}");
    assert!(
        out_w.contains("{ let look = WidgetRecipeProps { variant }; view!"),
        "single-line component keeps clean inline binding:\n{out_w}"
    );
    assert!(
        proj_low.document(pm).unwrap().text().contains("pub use widget::{Widget, WidgetVariant};"),
        "real re-export updated"
    );
    assert_eq!(
        proj_low.document(pu).unwrap().text(),
        low_unrelated,
        "unrelated `pub use third_party::Widget;` must NOT be touched"
    );
}
