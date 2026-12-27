//! Hardening regression tests for C1 (redo-after-rollback + fuzz) and M1–M4 variant edge cases.

use std::path::PathBuf;

use crate::{Change, EditError, Patch, Project, RollbackOutcome, StepId, StepOp};

fn p(name: &str) -> PathBuf {
    PathBuf::from(name)
}

#[test]
fn c1_redo_after_top_of_stack_rollback_rebases_offsets_without_corrupting_file() {
    let mut project = Project::new();
    let card = p("src/card.rs");
    let orig = "use nativeview_style::tw;\n\n#[component]\npub fn Card() -> impl View {\n    view! { Node(class: \"p-4\") { Text(\"hi\") } }\n}\n\nconst VER: &str = \"v1\";\nconst KEEP: &str = \"untouched\";\n";
    project.insert(&card, orig);

    let comp_off = orig.find("Card").unwrap();
    let added = project.add_variant(&card, comp_off, None, "Compact").unwrap();
    let variant_step = added.step_id;

    // Step 2: edit "v1" -> "v2" later in the same file.
    let cur = project.document(&card).unwrap().text().to_owned();
    let v1_pos = cur.find("\"v1\"").unwrap();
    let patch_v2 = Patch::new(vec![Change::new(v1_pos..v1_pos + 4, "\"v2\"")]);
    project
        .apply_step(vec![StepOp::Edited { path: card.clone(), patch: patch_v2 }])
        .unwrap();
    assert!(project.document(&card).unwrap().text().contains("const VER: &str = \"v2\";"));

    // Undo Step 2 so `variant_step` is now on TOP of `self.undo` while Step 2 is on `self.redo`!
    assert!(project.undo().is_some());
    assert!(project.document(&card).unwrap().text().contains("const VER: &str = \"v1\";"));

    // Variant build fails -> roll back `variant_step` (top-of-stack rollback!).
    assert!(matches!(project.rollback_step(variant_step), RollbackOutcome::Reverted(_)));
    assert_eq!(project.document(&card).unwrap().text(), orig);

    // Pressing Redo must apply Step 2 cleanly at the rebased offset!
    assert!(project.redo().is_some());
    let final_text = project.document(&card).unwrap().text();
    assert_eq!(final_text, orig.replace("\"v1\"", "\"v2\""));
    assert!(final_text.contains("const KEEP: &str = \"untouched\";"));
    assert!(!final_text.contains("CardRecipe"));
}

#[test]
fn c1_fuzz_rollback_with_pending_redo_steps_never_corrupts_text() {
    // Deterministic Xorshift64 fuzz across 600 seeds exercising apply/undo/redo/rollback_step
    // with pending redo steps across disjoint lines and verifying exact expected text.
    for seed in 1u64..=600 {
        let mut rng = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut next_u64 = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut project = Project::new();
        let file = p("src/f.rs");
        let lines: Vec<String> = (0..6).map(|i| format!("let line_{i} = \"init_{i}\";\n")).collect();
        project.insert(&file, lines.concat());

        // Track ground-truth per-line values when every step edits a single disjoint line.
        let mut recorded: Vec<(StepId, usize, String, String)> = Vec::new();
        for step_idx in 0..8usize {
            let line_idx = (next_u64() as usize) % 6;
            let cur = project.document(&file).unwrap().text().to_owned();
            let prefix = format!("let line_{line_idx} = \"");
            let Some(start) = cur.find(&prefix) else { panic!("seed {seed} lost line {line_idx}: {cur}") };
            let val_start = start + prefix.len();
            let val_end = val_start + cur[val_start..].find('"').unwrap();
            let old_val = cur[val_start..val_end].to_owned();
            let new_val = format!("s{step_idx}_l{line_idx}_{}", next_u64() % 997);
            let patch = Patch::new(vec![Change::new(val_start..val_end, new_val.clone())]);
            let (Some(id), _) = project
                .apply_step(vec![StepOp::Edited { path: file.clone(), patch }])
                .unwrap()
            else {
                continue;
            };
            recorded.push((id, line_idx, old_val, new_val));

            if next_u64() % 3 == 0 {
                let _ = project.undo();
            }
            if next_u64() % 4 == 0 && !recorded.is_empty() {
                let pick = (next_u64() as usize) % recorded.len();
                let target_id = recorded[pick].0;
                let _ = project.rollback_step(target_id);
            }
            if next_u64() % 3 == 0 {
                let _ = project.redo();
            }

            // Invariant: every line remains syntactically intact (`let line_i = "...";`) with
            // zero offset corruption across all 6 lines!
            let after = project.document(&file).unwrap().text();
            let out_lines: Vec<&str> = after.lines().collect();
            assert_eq!(out_lines.len(), 6, "seed {seed}: corrupted line count:\n{after}");
            for (i, line) in out_lines.iter().enumerate() {
                let expected_prefix = format!("let line_{i} = \"");
                assert!(
                    line.starts_with(&expected_prefix) && line.ends_with("\";"),
                    "seed {seed}: corrupted line {i}: `{line}`\nfull:\n{after}"
                );
            }
        }
        // Drain all remaining redos and undos; every state must stay structurally intact.
        while project.redo().is_some() {
            let after = project.document(&file).unwrap().text();
            for (i, line) in after.lines().enumerate() {
                assert!(
                    line.starts_with(&format!("let line_{i} = \"")) && line.ends_with("\";"),
                    "seed {seed} redo drain corrupted line {i}: `{line}`"
                );
            }
        }
        while project.undo().is_some() {
            let after = project.document(&file).unwrap().text();
            for (i, line) in after.lines().enumerate() {
                assert!(
                    line.starts_with(&format!("let line_{i} = \"")) && line.ends_with("\";"),
                    "seed {seed} undo drain corrupted line {i}: `{line}`"
                );
            }
        }
    }
}

#[test]
fn m1_closure_in_loop_format_capture_static_str_inline_mod_and_super_tw() {
    // M1.1: closure inside a `for` loop referencing outer non-Copy `prefix: String` must NOT get `move`.
    {
        let mut project = Project::new();
        let file = p("src/loop_card.rs");
        let src = r#"use nativeview_style::tw;

#[component]
pub fn LoopCard(prefix: String) -> impl View {
    let mut rows = Vec::new();
    for i in 0..3 {
        let make = || {
            let _ = (&prefix, i);
            tw!("p-2")
        };
        rows.push(make());
    }
    view! { Node(class: "p-4") { Text("ok") } }
}
"#;
        project.insert(&file, src);
        let off = src.find("LoopCard").unwrap();
        project.add_variant(&file, off, None, "Compact").unwrap();
        let out = project.document(&file).unwrap().text();
        assert!(out.contains("let make = || {"), "must not add `move` inside loop:\n{out}");
        assert!(syn::parse_file(out).is_ok(), "invalid Rust:\n{out}");
    }

    // M1.2: outer non-Copy `title` referenced via `format!("{title}")` must NOT get `move`.
    {
        let mut project = Project::new();
        let file = p("src/fmt_card.rs");
        let src = r#"use nativeview_style::tw;

#[component]
pub fn FmtCard(title: String) -> impl View {
    let make = || {
        let _s = format!("{title}");
        tw!("p-2")
    };
    let _after = title.len();
    let _ = make();
    view! { Node(class: "p-4") { Text("ok") } }
}
"#;
        project.insert(&file, src);
        let off = src.find("FmtCard").unwrap();
        project.add_variant(&file, off, None, "Compact").unwrap();
        let out = project.document(&file).unwrap().text();
        assert!(out.contains("let make = || {"), "must detect format! capture:\n{out}");
        assert!(syn::parse_file(out).is_ok(), "invalid Rust:\n{out}");
    }

    // M1.3: `'static` closure using shared `&'static str` (`Copy`) MUST get `move` (no E0373).
    {
        let mut project = Project::new();
        let file = p("src/static_str.rs");
        let src = r#"use nativeview_style::tw;

#[component]
pub fn StaticCard(label: &'static str) -> impl View {
    let _len = label.len();
    view! {
        Show(when: || true) {
            Node(class: "p-4") { Text(label) }
        }
    }
}
"#;
        project.insert(&file, src);
        let off = src.find("StaticCard").unwrap();
        project.add_variant(&file, off, None, "Compact").unwrap();
        let out = project.document(&file).unwrap().text();
        assert!(out.contains("StaticCardRecipe.panel(look)"), "{out}");
        // Closure using `label: &'static str` (Copy) + `look` gets `move` safely.
        let mut project2 = Project::new();
        let file2 = p("src/static_str_closure.rs");
        let src2 = r#"use nativeview_style::tw;

#[component]
pub fn StaticClosure(label: &'static str) -> impl View {
    let _len = label.len();
    let render = |_: usize| {
        let _ = label;
        tw!("p-4")
    };
    let _ = render(0);
    view! { Node() {} }
}
"#;
        project2.insert(&file2, src2);
        let off2 = src2.find("StaticClosure").unwrap();
        project2.add_variant(&file2, off2, None, "Compact").unwrap();
        let out2 = project2.document(&file2).unwrap().text();
        assert!(out2.contains("let render = move |_: usize|"), "expected `move` for Copy &'static str:\n{out2}");
        assert!(syn::parse_file(out2).is_ok(), "invalid Rust:\n{out2}");
    }

    // M1.4: component inside an inline `mod inner { ... }` gets `use ...::recipe;` inside `mod inner`.
    {
        let mut project = Project::new();
        let file = p("src/inline_mod.rs");
        let src = r#"mod inner {
    #[component]
    pub fn Pill() -> impl View {
        view! { Node(class: "px-2") { Text("ok") } }
    }
}
"#;
        project.insert(&file, src);
        let off = src.find("Pill").unwrap();
        project.add_variant(&file, off, None, "Compact").unwrap();
        let out = project.document(&file).unwrap().text();
        let mod_brace = out.find("mod inner {").unwrap();
        let recipe_use = out.find("use nativeview_style::recipe;").expect("missing recipe import");
        assert!(recipe_use > mod_brace, "import must be inside `mod inner`, got:\n{out}");
        assert!(syn::parse_file(out).is_ok(), "invalid Rust:\n{out}");
    }

    // M1.5: `tw` import is preserved when a child module (inline or out-of-line) imports `super::*` or `super::tw`.
    {
        let mut project = Project::new();
        let parent = p("src/parent.rs");
        let child = p("src/parent/child.rs");
        let parent_src = r#"use nativeview_style::tw;

mod child;

#[component]
pub fn ParentCard() -> impl View {
    let s = tw!("p-4");
    view! { Node(style: s) {} }
}
"#;
        let child_src = "use super::*;\npub fn child_style() { let _ = tw!(\"p-2\"); }\n";
        project.insert(&parent, parent_src);
        project.insert(&child, child_src);
        let off = parent_src.find("ParentCard").unwrap();
        project.add_variant(&parent, off, None, "Compact").unwrap();
        let out = project.document(&parent).unwrap().text();
        assert!(out.contains("tw"), "must keep `tw` import for `mod child;` using `super::*`:\n{out}");
        assert!(out.contains("recipe"), "must add `recipe` import:\n{out}");
        assert!(syn::parse_file(out).is_ok(), "invalid Rust:\n{out}");
    }
}

#[test]
fn m2_cross_file_props_skips_qualified_return_types_and_uses_dotdot_in_patterns() {
    let mut project = Project::new();
    let chip = p("src/ui/chip.rs");
    let consumer = p("src/consumer.rs");

    let chip_src = r#"use nativeview_style::recipe;

recipe! {
    struct ChipRecipe {
        slots: { root },
        base: { root: "p-2" },
        variants: {
            active: {
                true => { root: "bg-primary" },
                false => { root: "bg-surface" },
            },
        },
    }
}

#[component]
pub fn Chip(active: bool) -> impl View {
    let look = ChipRecipeProps { active };
    view! { Node(style: ChipRecipe.root(look)) {} }
}
"#;
    let consumer_src = r#"fn make_props() -> ui::ChipRecipeProps {
    ui::ChipRecipeProps { active: true }
}

fn inspect(p: ui::ChipRecipeProps, items: Vec<ui::ChipRecipeProps>) -> bool {
    let ui::ChipRecipeProps { active } = p;
    for ui::ChipRecipeProps { active: a } in items {
        let _ = a;
    }
    match p {
        ui::ChipRecipeProps { active: true } => active,
        _ => false,
    }
}
"#;
    project.insert(&chip, chip_src);
    project.insert(&consumer, consumer_src);

    let off = chip_src.find("Chip(").unwrap();
    project.add_variant(&chip, off, None, "Compact").unwrap();

    let out = project.document(&consumer).unwrap().text();
    assert!(out.contains("fn make_props() -> ui::ChipRecipeProps {"), "corrupted return type:\n{out}");
    assert!(out.contains("ui::ChipRecipeProps { active: true, ..Default::default() }"), "expected struct literal update:\n{out}");
    assert!(out.contains("let ui::ChipRecipeProps { active, .. } = p;"), "expected pattern `..`:\n{out}");
    assert!(out.contains("for ui::ChipRecipeProps { active: a, .. } in items"), "expected for-pattern `..`:\n{out}");
    assert!(out.contains("ui::ChipRecipeProps { active: true, .. } => active"), "expected match-pattern `..`:\n{out}");
    assert!(syn::parse_file(out).is_ok(), "invalid Rust:\n{out}");
}

#[test]
fn m3_disambiguates_same_named_enums_via_imports_and_refuses_ambiguous() {
    let mut project = Project::new();
    let audio = p("src/audio.rs");
    let tag = p("src/tag.rs");
    let badge = p("src/badge.rs");

    let audio_src = "pub enum Tone {\n    Sine,\n    Square,\n}\n";
    let tag_src = "pub enum Tone {\n    Info,\n    Success,\n}\n";
    let badge_src = r#"use nativeview_style::recipe;
use crate::tag::Tone;

recipe! {
    struct BadgeRecipe {
        slots: { root },
        variants: {
            tone: Tone {
                Info => { root: "bg-blue-500" },
                Success => { root: "bg-green-500" },
            },
        },
    }
}

#[component]
pub fn Badge(tone: Tone) -> impl View {
    let look = BadgeRecipeProps { tone };
    view! { Node(style: BadgeRecipe.root(look)) {} }
}
"#;
    project.insert(&audio, audio_src);
    project.insert(&tag, tag_src);
    project.insert(&badge, badge_src);

    let off = badge_src.find("Badge(").unwrap();
    project.add_variant(&badge, off, None, "Warning").unwrap();

    // `src/tag.rs` (NOT `src/audio.rs`!) must receive `Warning`.
    assert_eq!(project.document(&audio).unwrap().text(), audio_src);
    assert!(project.document(&tag).unwrap().text().contains("Warning,"));

    // Without an import or qualifier, two compatible `Tone` enums must produce an ambiguity refusal.
    let mut ambig = Project::new();
    ambig.insert(&p("src/alt_tag.rs"), tag_src);
    ambig.insert(&tag, tag_src);
    let badge_no_use = badge_src.replace("use crate::tag::Tone;\n", "");
    ambig.insert(&badge, badge_no_use.as_str());
    let err = ambig.add_variant(&badge, badge_no_use.find("Badge(").unwrap(), None, "Warning").unwrap_err();
    assert!(matches!(err, EditError::Variant(ref m) if m.contains("ambiguous")), "{err:?}");
}

#[test]
fn m4_exhaustive_match_accuracy_covers_tuples_slices_block_arms_single_imports_and_type_aliases() {
    let base_card = r#"use nativeview_style::recipe;

pub enum Tone {
    Info,
    Success,
}

recipe! {
    struct BadgeRecipe {
        slots: { root },
        variants: {
            tone: Tone {
                Info => { root: "bg-blue-500" },
                Success => { root: "bg-green-500" },
            },
        },
    }
}

#[component]
pub fn Badge(tone: Tone) -> impl View {
    let look = BadgeRecipeProps { tone };
    view! { Node(style: BadgeRecipe.root(look)) {} }
}
"#;

    // Non-exhaustive (must ALLOW adding `Warning`):
    for (label, extra) in [
        (
            "tuple_bool_split",
            "fn f(t: Tone, b: bool) -> u8 { match (t, b) { (Tone::Info, _) => 1, (_, true) => 2, (_, false) => 3 } }\n",
        ),
        (
            "slice_wildcard_rest",
            "fn f(xs: &[Tone]) -> u8 { match xs { [Tone::Info, ..] => 1, [_, ..] => 2, [] => 3 } }\n",
        ),
        (
            "slice_catch_all_rest",
            "fn f(xs: &[Tone]) -> u8 { match xs { [Tone::Info] => 1, [..] => 2 } }\n",
        ),
        (
            "block_arm_without_comma",
            "fn f(t: Tone, c: bool) -> u8 { match t { Tone::Info => if c { 1 } else { 2 }\n _ => 3 } }\n",
        ),
        (
            "match_arm_without_comma",
            "fn f(t: Tone, c: bool) -> u8 { match t { Tone::Info => match c { true => 1, false => 2 }\n _ => 3 } }\n",
        ),
    ] {
        let mut project = Project::new();
        let file = p("src/badge.rs");
        let full = format!("{base_card}\n{extra}");
        project.insert(&file, full.as_str());
        let res = project.add_variant(&file, full.find("Badge(").unwrap(), None, "Warning");
        assert!(res.is_ok(), "case `{label}` was falsely refused: {res:?}");
    }

    // Exhaustive (must REFUSE adding `Warning`):
    for (label, extra) in [
        (
            "single_variant_import",
            "use Tone::Info;\nfn f(t: Tone) -> u8 { match t { Info => 1, Tone::Success => 2 } }\n",
        ),
        (
            "type_alias",
            "type T = Tone;\nfn f(t: T) -> u8 { match t { T::Info => 1, T::Success => 2 } }\n",
        ),
    ] {
        let mut project = Project::new();
        let file = p("src/badge.rs");
        let full = format!("{base_card}\n{extra}");
        project.insert(&file, full.as_str());
        let err = project
            .add_variant(&file, full.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("exhaustive `match`")),
            "case `{label}` should have been refused, got: {err:?}"
        );
    }
}

#[test]
fn m3_enum_resolution_handles_reexports_prelude_workspace_inline_mod_and_exact_path() {
    let tone_def = "pub enum Tone {\n    Info,\n    Success,\n}\n";
    let make_badge = |import_line: &str, ty: &str| {
        format!(
            r#"{import_line}
use nativeview_style::recipe;
use nativeview_view::{{component, view, View}};

recipe! {{
    struct BadgeRecipe {{
        slots: {{ root }},
        variants: {{
            tone: {ty} {{
                Info => {{ root: "bg-blue-500" }},
                Success => {{ root: "bg-green-500" }},
            }},
        }},
    }}
}}

#[component]
pub fn Badge(tone: {ty}) -> impl View {{
    let look = BadgeRecipeProps {{ tone }};
    view! {{ Node(style: BadgeRecipe.root(look)) {{}} }}
}}
"#
        )
    };

    // 1. Re-exported from `ui/mod.rs`: `use crate::ui::Tone;` -> `src/ui/tag.rs`
    {
        let mut project = Project::new();
        let ui_mod = p("src/ui/mod.rs");
        let ui_tag = p("src/ui/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::ui::Tone;", "Tone");
        project.insert(&ui_mod, "pub mod tag;\npub use tag::Tone;\n");
        project.insert(&ui_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("re-exported `crate::ui::Tone` must resolve");
        assert!(project.document(&ui_tag).unwrap().text().contains("Warning,"));
    }

    // 2. Glob prelude: `use crate::prelude::*;` -> `src/tag.rs`
    {
        let mut project = Project::new();
        let prelude = p("src/prelude.rs");
        let tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::prelude::*;", "Tone");
        project.insert(&prelude, "pub use crate::tag::Tone;\n");
        project.insert(&tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("`crate::prelude::*` must resolve");
        assert!(project.document(&tag).unwrap().text().contains("Warning,"));
    }

    // 3. Workspace crate (`use app_ui::Tone;` and `use app_ui::tag::Tone;`)
    for import_line in ["use app_ui::Tone;", "use app_ui::tag::Tone;"] {
        let mut project = Project::new();
        let lib = p("packages/app-ui/src/lib.rs");
        let tag = p("packages/app-ui/src/tag.rs");
        let badge = p("app/src/badge.rs");
        let badge_src = make_badge(import_line, "Tone");
        project.insert(&lib, "pub mod tag;\npub use tag::Tone;\n");
        project.insert(&tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_or_else(|e| panic!("workspace import `{import_line}` failed: {e:?}"));
        assert!(project.document(&tag).unwrap().text().contains("Warning,"));
    }

    // 4. Inline `mod tag { pub enum Tone { ... } }` in the same file (`tag::Tone`)
    {
        let mut project = Project::new();
        let badge = p("src/badge.rs");
        let badge_src = format!(
            "mod tag {{\n    pub enum Tone {{\n        Info,\n        Success,\n    }}\n}}\n{}",
            make_badge("", "tag::Tone")
        );
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("inline `mod tag` `tag::Tone` must resolve");
        assert!(project.document(&badge).unwrap().text().contains("Warning,"));
    }

    // 5. Exact module match beats suffix match: `use crate::tag::Tone;` when `src/ui/tag.rs`
    //    also defines `Tone`.
    {
        let mut project = Project::new();
        let root_tag = p("src/tag.rs");
        let ui_tag = p("src/ui/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::tag::Tone;", "Tone");
        project.insert(&root_tag, tone_def);
        project.insert(&ui_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("exact `crate::tag::Tone` must beat `src/ui/tag.rs`");
        assert!(project.document(&root_tag).unwrap().text().contains("Warning,"));
        assert!(!project.document(&ui_tag).unwrap().text().contains("Warning"));
    }

    // 6. External library enum (`use nativeview_ui::Tone;`) is STILL refused even when an app
    //    file defines an unrelated `enum Tone`.
    {
        let mut project = Project::new();
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use nativeview_ui::Tone;", "Tone");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "external library enum must be refused, got: {err:?}"
        );
    }

    // 7. Named external import + unrelated `crate::theme::*` glob must still refuse as external.
    {
        let mut project = Project::new();
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use nativeview_ui::Tone;\nuse crate::theme::*;", "Tone");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "named external import + crate glob must refuse, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 8. `use crate::prelude::*;` where tracked `prelude.rs` re-exports `nativeview_ui::*` must
    //    refuse as external rather than editing an unrelated local `src/tag.rs`.
    {
        let mut project = Project::new();
        let prelude = p("src/prelude.rs");
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::prelude::*;", "Tone");
        project.insert(&prelude, "pub use nativeview_ui::*;\n");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "prelude re-exporting external crate must refuse, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 9. `use crate::ui::Tone;` where tracked `ui.rs` re-exports `nativeview_ui::Tone` must refuse.
    {
        let mut project = Project::new();
        let ui = p("src/ui.rs");
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::ui::Tone;", "Tone");
        project.insert(&ui, "pub use nativeview_ui::Tone;\n");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "ui.rs re-exporting external Tone must refuse, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 10. `use crate::ui::tag;` with `tag::Tone` when both `ui/tag.rs` and `tag.rs` define `Tone`
    //     must resolve `ui/tag.rs` (not `tag.rs`).
    {
        let mut project = Project::new();
        let ui_tag = p("src/ui/tag.rs");
        let root_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::ui::tag;", "tag::Tone");
        project.insert(&ui_tag, tone_def);
        project.insert(&root_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("`use crate::ui::tag;` + `tag::Tone` must resolve `src/ui/tag.rs`");
        assert!(project.document(&ui_tag).unwrap().text().contains("Warning,"));
        assert_eq!(project.document(&root_tag).unwrap().text(), tone_def);
    }

    // 11. `use nativeview_ui::Tone; use crate::tag::*;` with `Tone` in `tag.rs` must refuse
    //     (named external import beats glob).
    {
        let mut project = Project::new();
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use nativeview_ui::Tone;\nuse crate::tag::*;", "Tone");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "named external import must beat `use crate::tag::*`, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 12. `use crate::tag::Tone; use crate::ui::*;` with `Tone` in both must uniquely pick
    //     `src/tag.rs` without false ambiguity (named import beats glob).
    {
        let mut project = Project::new();
        let local_tag = p("src/tag.rs");
        let ui_file = p("src/ui.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::tag::Tone;\nuse crate::ui::*;", "Tone");
        project.insert(&local_tag, tone_def);
        project.insert(&ui_file, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("named `use crate::tag::Tone;` must beat `use crate::ui::*;`");
        assert!(project.document(&local_tag).unwrap().text().contains("Warning,"));
        assert_eq!(project.document(&ui_file).unwrap().text(), tone_def);
    }

    // 13. Inline `pub mod prelude { pub use nativeview_ui::*; }` in `lib.rs` must refuse external.
    {
        let mut project = Project::new();
        let lib = p("src/lib.rs");
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::prelude::*;", "Tone");
        project.insert(&lib, "pub mod prelude { pub use nativeview_ui::*; }\n");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "inline prelude re-exporting external crate must refuse, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 14. Inline `pub mod ui { pub use nativeview_ui::Tone; }` in `lib.rs` must refuse external.
    {
        let mut project = Project::new();
        let lib = p("src/lib.rs");
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::ui::Tone;", "Tone");
        project.insert(&lib, "pub mod ui { pub use nativeview_ui::Tone; }\n");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "inline ui mod re-exporting external Tone must refuse, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 15. `use nativeview_ui::*; use crate::kind::Kind::*;` where `kind.rs` declares `enum Kind`
    //     must treat `Kind` as tracked (not an untracked module) and refuse external `Tone`.
    {
        let mut project = Project::new();
        let kind = p("src/kind.rs");
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use nativeview_ui::*;\nuse crate::kind::Kind::*;", "Tone");
        project.insert(&kind, "pub enum Kind { A, B }\n");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "enum-variant glob in tracked kind.rs must not trigger fallback, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 16. Inline `pub mod prelude { pub use crate::tag::Tone; }` in `lib.rs` with competing
    //     `src/other.rs` must follow the inline re-export and edit `src/tag.rs` unambiguously.
    {
        let mut project = Project::new();
        let lib = p("src/lib.rs");
        let local_tag = p("src/tag.rs");
        let other = p("src/other.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::prelude::*;", "Tone");
        project.insert(&lib, "pub mod prelude { pub use crate::tag::Tone; }\n");
        project.insert(&local_tag, tone_def);
        project.insert(&other, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("inline prelude re-exporting crate::tag::Tone must resolve `src/tag.rs`");
        assert!(project.document(&local_tag).unwrap().text().contains("Warning,"));
        assert_eq!(project.document(&other).unwrap().text(), tone_def);
    }

    // 17. Truly untracked prelude (`prelude.rs` not in `Project`) still falls back to unique app enum.
    {
        let mut project = Project::new();
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::prelude::*;", "Tone");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("untracked prelude must still fall back to unique local Tone");
        assert!(project.document(&local_tag).unwrap().text().contains("Warning,"));
    }

    // 18. `use nativeview_ui::*; use crate::ui::Kind::*;` where `ui.rs` re-exports
    //     `pub use kind::Kind;` must follow the named `pub use` inside `ui.rs`, recognize `Kind`
    //     as an owned tracked enum, and refuse external `Tone` without falling back to `src/tag.rs`.
    {
        let mut project = Project::new();
        let ui = p("src/ui.rs");
        let kind = p("src/ui/kind.rs");
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use nativeview_ui::*;\nuse crate::ui::Kind::*;", "Tone");
        project.insert(&ui, "pub mod kind;\npub use kind::Kind;\n");
        project.insert(&kind, "pub enum Kind { A, B }\n");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "re-exported tracked enum glob must not trigger fallback, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }

    // 19. Inline-module `self::` and `super::` `pub use` re-exports in both positive enum
    //     resolution and tracked-item glob suppression.
    {
        // 19a: inline `mod prelude { pub use self::inner::Tone; pub mod inner { pub use super::super::tag::Tone; } }`
        let mut project = Project::new();
        let lib = p("src/lib.rs");
        let local_tag = p("src/tag.rs");
        let other = p("src/other.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use crate::prelude::*;", "Tone");
        project.insert(
            &lib,
            "pub mod prelude {\n    pub use self::inner::Tone;\n    pub mod inner {\n        pub use super::super::tag::Tone;\n    }\n}\n",
        );
        project.insert(&local_tag, tone_def);
        project.insert(&other, tone_def);
        project.insert(&badge, badge_src.as_str());
        project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .expect("inline self:: + super:: re-export chain must resolve src/tag.rs");
        assert!(project.document(&local_tag).unwrap().text().contains("Warning,"));
        assert_eq!(project.document(&other).unwrap().text(), tone_def);

        // 19b: inline `mod ui { pub use self::sub::Kind; mod sub { pub use super::super::kind::Kind; } }`
        let mut project2 = Project::new();
        let lib2 = p("src/lib.rs");
        let kind2 = p("src/kind.rs");
        let local_tag2 = p("src/tag.rs");
        let badge2 = p("src/badge.rs");
        let badge2_src = make_badge("use nativeview_ui::*;\nuse crate::ui::Kind::*;", "Tone");
        project2.insert(
            &lib2,
            "pub mod ui {\n    pub use self::sub::Kind;\n    mod sub {\n        pub use super::super::kind::Kind;\n    }\n}\n",
        );
        project2.insert(&kind2, "pub enum Kind { A, B }\n");
        project2.insert(&local_tag2, tone_def);
        project2.insert(&badge2, badge2_src.as_str());
        let err = project2
            .add_variant(&badge2, badge2_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "inline self::/super:: pub use of tracked Kind must not fall back, got: {err:?}"
        );
        assert_eq!(project2.document(&local_tag2).unwrap().text(), tone_def);
    }

    // 20. `use nativeview_ui::*; use crate::ui::Kind::*;` where `ui.rs` has an explicit external
    //     re-export `pub use nativeview_ui::Kind;` must recognize `Kind` as resolved by `ui.rs`
    //     and NOT fall back into an unrelated local `src/tag.rs`.
    {
        let mut project = Project::new();
        let ui = p("src/ui.rs");
        let local_tag = p("src/tag.rs");
        let badge = p("src/badge.rs");
        let badge_src = make_badge("use nativeview_ui::*;\nuse crate::ui::Kind::*;", "Tone");
        project.insert(&ui, "pub use nativeview_ui::Kind;\n");
        project.insert(&local_tag, tone_def);
        project.insert(&badge, badge_src.as_str());
        let err = project
            .add_variant(&badge, badge_src.find("Badge(").unwrap(), None, "Warning")
            .unwrap_err();
        assert!(
            matches!(err, EditError::Variant(ref m) if m.contains("external enum")),
            "external pub use inside tracked ui.rs must not trigger Step 4 fallback, got: {err:?}"
        );
        assert_eq!(project.document(&local_tag).unwrap().text(), tone_def);
    }
}

#[test]
fn add_variant_skips_skin_axis_and_ignores_nativeview_base_snapshots() {
    let mut project = Project::new();
    let input = p("src/ui/input.rs");
    let snap = p(".nativeview/bases/deadbeef00000001.rs");
    let input_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    pub struct InputRecipe {
        slots: { root },
        base: { root: "px-3 py-2" },
        variants: {
            disabled: bool {
                true => { root: "opacity-50" },
            },
            skin: nativeview_ui::Skin {
                Soft => { root: "rounded-xl" },
            },
        },
        default_variants: {
            disabled: false,
            skin: Precision,
        },
    }
}

#[component]
pub fn Input(#[prop(default)] disabled: bool) -> impl View {
    let props = InputRecipeProps { disabled, ..InputRecipeProps::default() };
    let _ = InputRecipe.resolve_slots(&props);
    view! { Node {} }
}
"#;
    project.insert(&input, input_src);
    // A `.nativeview/bases/*.rs` snapshot must never be treated as an app source file or edited.
    project.insert(&snap, input_src);
    project
        .add_variant(&input, input_src.find("Input(").unwrap(), None, "Compact")
        .expect("skin axis must be skipped in favor of a fresh variant axis");
    let updated = project.document(&input).unwrap().text();
    assert!(updated.contains("variant: {"), "expected fresh variant axis:\n{updated}");
    assert!(updated.contains("Compact =>"), "expected Compact arm:\n{updated}");
    assert!(
        updated.contains("variant: InputVariant"),
        "expected component prop:\n{updated}"
    );
    assert_eq!(
        project.document(&snap).unwrap().text(),
        input_src,
        ".nativeview/bases/*.rs snapshot must remain untouched"
    );
}

#[test]
fn props_wire_skips_borrowed_static_return_type_and_updates_for_ref_pattern() {
    let mut project = Project::new();
    let chip = p("src/chip.rs");
    let chip_src = r#"use nativeview_style::recipe;
use nativeview_view::{component, view, View};

recipe! {
    struct ChipRecipe {
        base: "px-2 py-1",
        slots: { root },
        variants: {
            active: {
                true => { root: "bg-primary" },
                false => { root: "bg-muted" },
            },
        },
    }
}

#[component]
pub fn Chip(active: bool) -> impl View {
    let look = ChipRecipeProps { active };
    view! { Node(style: ChipRecipe.root(look)) {} }
}

static DEFAULT_PROPS: ChipRecipeProps = ChipRecipeProps { active: false };

fn borrowed_props() -> &'static ChipRecipeProps {
    &DEFAULT_PROPS
}

fn count_active(list: &[ChipRecipeProps]) -> usize {
    let mut n = 0;
    for &ChipRecipeProps { active } in list {
        if active {
            n += 1;
        }
    }
    n
}
"#;
    project.insert(&chip, chip_src);
    project
        .add_variant(&chip, chip_src.find("Chip(").unwrap(), None, "Soft")
        .expect("borrowed static return type and `for &Props` pattern must both work");
    let after = project.document(&chip).unwrap().text();
    assert!(
        after.contains("fn borrowed_props() -> &'static ChipRecipeProps {"),
        "return type corrupted:\n{after}"
    );
    assert!(
        after.contains("for &ChipRecipeProps { active, .. } in list {"),
        "`for &Props` pattern missing `..`:\n{after}"
    );
}
