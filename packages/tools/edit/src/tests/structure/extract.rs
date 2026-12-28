//! Exhaustive TDD suite for `ExtractComponent`: PascalCase & collision validation, `syn::visit`
//! free-variable analysis, deterministic type resolution, unprovable-type refusals, non-`Copy`
//! `.clone()` reuse handling, multiline raw strings, and single-step atomic Undo/Redo.

use std::path::Path;

use crate::{EditError, Project, plan_extract_component};

#[test]
fn extract_resolves_params_explicit_lets_literals_signals_and_clones_reused_non_copy() {
    let src = "\
struct User {
    name: String,
}

fn format_badge(n: u32) -> String {
    n.to_string()
}

#[component]
fn Dashboard(title: String, count: Signal<i32>) -> impl View {
    let subtitle: &'static str = \"Overview\";
    let flag = true;
    let limit = 10u32;
    let active = Signal::<bool>::new(false);
    let user: User = User { name: String::from(\"Ada\") };
    view! {
        Node(class: \"flex-col\") {
            Node(class: \"p-4\") {
                Text(\"{title}: {subtitle}\")
                Text(format_badge(limit))
                if flag {
                    Text(user.name.clone())
                }
                if active.get() {
                    Text(\"{count.get()}\")
                }
            }
            Text(\"{title}\")
            Text(\"{count.get()}\")
        }
    }
}
";
    let path = Path::new("src/dashboard.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let target_off = src.find("Node(class: \"p-4\")").unwrap();
    let applied = project
        .extract_component(path, target_off, "HeaderCard")
        .unwrap();
    let after = project.document(path).unwrap().text().to_owned();

    // Non-Copy `title: String` is reused in sibling `Text("{title}")` -> passed with `.clone()`!
    // Copy `count: Signal<i32>` is reused -> passed WITHOUT `.clone()`!
    // `format_badge` is a module-level fn (not a param), `user.name` captures `user` (not `name`),
    // `active.get()` captures `active` (not `get`), `class:` label is NOT captured!
    assert!(
        after.contains(
            "HeaderCard(title: title.clone(), subtitle: subtitle, limit: limit, flag: flag, user: user, active: active, count: count)"
        ),
        "{after}"
    );
    assert!(
        after.contains(
            "#[component]\nfn HeaderCard(title: String, subtitle: &'static str, limit: u32, flag: bool, user: User, active: Signal<bool>, count: Signal<i32>) -> impl View {"
        ),
        "{after}"
    );
    let focus = applied.edit.new_focus_offset.unwrap();
    assert!(after[focus..].starts_with("HeaderCard("));

    // One atomic Undo restores EVERY byte!
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), src);
}

#[test]
fn extract_validates_names_and_refuses_collisions() {
    let src = "\
struct ExistingStruct;
fn helper_fn() {}

#[component]
fn ExistingComp() -> impl View {
    view! {
        Node {
            Text(\"Hi\")
        }
    }
}
";
    let off = src.find(r#"Text("Hi")"#).unwrap();
    for bad in [
        "",
        "camelCase",
        "snake_case",
        "fn",
        "Self",
        "Node",
        "Text",
        "ExistingStruct",
        "ExistingComp",
        "helper_fn",
    ] {
        let err = plan_extract_component(src, off, bad).unwrap_err();
        assert!(
            matches!(err, EditError::Structure(_)),
            "expected refusal for `{bad}`, got {err:?}"
        );
    }
}

#[test]
fn extract_refuses_unprovable_types_for_bindings_self_mut_and_non_clone_reuse() {
    // 1. Inferred `let x = compute();`
    let inferred = "\
#[component]
fn Page() -> impl View {
    let computed = compute();
    view! {
        Node {
            Text(\"{computed}\")
        }
    }
}
";
    let err1 =
        plan_extract_component(inferred, inferred.find("Text(").unwrap(), "Extracted").unwrap_err();
    assert!(err1.to_string().contains("`computed`"), "{err1}");

    // 2. Untyped `for` loop binding
    let for_src = "\
#[component]
fn Page(items: Vec<String>) -> impl View {
    view! {
        Node {
            for item in items {
                Text(item)
            }
        }
    }
}
";
    let err2 =
        plan_extract_component(for_src, for_src.find("Text(item)").unwrap(), "Row").unwrap_err();
    assert!(err2.to_string().contains("`item`"), "{err2}");

    // 3. `self` capture
    let self_src = "\
impl Widget {
    fn render(&self) -> impl View {
        view! {
            Node {
                Text(self.label.clone())
            }
        }
    }
}
";
    let err3 =
        plan_extract_component(self_src, self_src.find("Text(").unwrap(), "Part").unwrap_err();
    assert!(err3.to_string().contains("`self`"), "{err3}");

    // 4. `&mut` capture
    let mut_src = "\
#[component]
fn Page(mut total: i32) -> impl View {
    view! {
        Node {
            Button(on_click: move || { total += 1; })
        }
    }
}
";
    let err4 =
        plan_extract_component(mut_src, mut_src.find("Button(").unwrap(), "Btn").unwrap_err();
    assert!(err4.to_string().contains("`total`"), "{err4}");

    // 5. Non-`Clone` reused variable (`AnyView`)
    let non_clone = "\
#[component]
fn Page(slot: AnyView) -> impl View {
    view! {
        Node {
            Node(class: \"a\") { {slot} }
            Node(class: \"b\") { {slot} }
        }
    }
}
";
    let err5 = plan_extract_component(
        non_clone,
        non_clone.find("Node(class: \"a\")").unwrap(),
        "SlotWrap",
    )
    .unwrap_err();
    assert!(err5.to_string().contains("`slot`"), "{err5}");
}

#[test]
fn extract_ignores_local_bindings_and_preserves_multiline_raw_strings() {
    let src = r##"#[component]
fn Page() -> impl View {
    view! {
        Node {
            Node(class: "card") {
                Text(r#"first
raw line stays unindented
end"#)
                Button(on_click: move |evt| { let local = evt; drop(local); })
            }
        }
    }
}
"##;
    let ed = plan_extract_component(src, src.find("Node(class: \"card\")").unwrap(), "CardBlock")
        .unwrap();
    let after = ed.patch.apply(src);
    assert!(
        after.contains("CardBlock()"),
        "no spurious params:\n{after}"
    );
    assert!(
        after.contains("#[component]\nfn CardBlock() -> impl View {"),
        "{after}"
    );
    assert!(
        after.contains("Text(r#\"first\nraw line stays unindented\nend\"#)"),
        "raw string lines must stay untouched:\n{after}"
    );
}

#[test]
fn extract_refuses_unsuffixed_int_and_if_let_match_bindings_and_handles_verbatim_fn_ptr_types() {
    // 1. Unsuffixed integer literal `let n = 42;` has ambiguous type -> refused naming `n`.
    let unsuffixed = "#[component]\nfn Page() -> impl View {\n    let n = 42;\n    view! { Node { Text(\"{n}\") } }\n}\n";
    let err =
        plan_extract_component(unsuffixed, unsuffixed.find("Text(").unwrap(), "Num").unwrap_err();
    assert!(err.to_string().contains("`n`"), "{err}");

    // 2. `if let` and `match` arm bindings cannot be extracted -> refused naming binding.
    let if_let_src = "#[component]\nfn Page(opt: Option<String>) -> impl View {\n    view! {\n        if let Some(val) = opt {\n            Text(val)\n        }\n    }\n}\n";
    let err_if =
        plan_extract_component(if_let_src, if_let_src.find("Text(").unwrap(), "Part").unwrap_err();
    assert!(err_if.to_string().contains("`val`"), "{err_if}");

    let match_src = "#[component]\nfn Page(opt: Option<String>) -> impl View {\n    view! {\n        match opt {\n            Some(val) => Text(val),\n            None => Text(\"-\"),\n        }\n    }\n}\n";
    let err_m = plan_extract_component(match_src, match_src.find("Text(val)").unwrap(), "Part")
        .unwrap_err();
    assert!(err_m.to_string().contains("`val`"), "{err_m}");

    // 3. Explicit `fn(i32) -> i32` verbatim type and `Signal::new(true)` both resolve cleanly!
    let verbatim_src = "#[component]\nfn Page() -> impl View {\n    let f: fn(i32) -> i32 = |x| x + 1;\n    let ready = Signal::new(true);\n    view! {\n        Node {\n            Text(\"{} {}\", f(1), ready.get())\n        }\n    }\n}\n";
    let ed = plan_extract_component(verbatim_src, verbatim_src.find("Text(").unwrap(), "Summary")
        .unwrap();
    let after = ed.patch.apply(verbatim_src);
    assert!(
        after.contains("fn Summary(f: fn(i32) -> i32, ready: Signal<bool>) -> impl View {"),
        "{after}"
    );
}
