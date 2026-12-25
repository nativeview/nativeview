//! Places after changes, and undo with somebody else editing the same file.

use std::path::Path;

use crate::change::Patch;
use crate::{Document, Edit, Input, Project};

const SOURCE: &str = "\
fn page() -> impl View {
    view! {
        Node(class: \"p-4\") {
            Text(\"One\")
            Text(\"Two\")
            Divider()
            Divider()
        }
    }
}
";

/// A document with one build, and the place of `at` in it.
fn built(source: &str, at: &str) -> (Document, impl Fn(&Document) -> Option<String>) {
    let mut document = Document::new(source);
    document.built(1);
    let offset = source.find(at).unwrap();
    let line = source[..offset].matches('\n').count() as u32 + 1;
    let column = source[..offset].chars().rev().take_while(|&c| c != '\n').count() as u32 + 1;
    let find = move |document: &Document| {
        let found = document.find(1, line, column)?;
        Some(document.text()[found..].lines().next().unwrap_or_default().to_owned())
    };
    (document, find)
}

#[test]
fn a_place_is_found_after_somebody_else_edited() {
    for (at, from, to, expected) in [
        // Above, below, and in the same line.
        ("Text(\"Two\")", "Text(\"One\")\n", "Text(\"One\")\n            Text(\"New\")\n", Some("Text(\"Two\")")),
        ("Text(\"Two\")", "            Text(\"One\")\n", "", Some("Text(\"Two\")")),
        ("Text(\"One\")", "Text(\"Two\")", "Text(\"2\")", Some("Text(\"One\")")),
        ("Node(", "p-4", "p-6", Some("Node(class: \"p-6\") {")),
        ("\"p-4\"", "Node(", "Node(id: 1, ", Some("\"p-4\") {")),
        ("Text(\"One\")", "Text(\"One\")", "Text(\"First\")", Some("Text(\"First\")")),
        // It is gone, or something else stands there.
        ("Text(\"One\")", "            Text(\"One\")\n", "", None),
        ("Text(\"One\")", "Text(\"One\")", "Image(one)", None),
        ("\"One\"", "\"One\"", "one", None),
        // A new indentation is still the same line.
        ("Text(\"One\")", "    Text(\"One\")", "        Text(\"One\")", Some("Text(\"One\")")),
    ] {
        let (mut document, find) = built(SOURCE, at);
        document.replace(&SOURCE.replace(from, to));
        assert_eq!(find(&document).as_deref(), expected, "{at}: {from} -> {to}");
    }
}

#[test]
fn lines_that_change_places_are_the_same_lines() {
    let (mut document, find) = built(SOURCE, "Text(\"One\")");
    let (one, two) = ("            Text(\"One\")\n", "            Text(\"Two\")\n");
    document.replace(&SOURCE.replace(&format!("{one}{two}"), &format!("{two}{one}")));
    // Only one of the two can keep its place. The other one is not mistaken for it.
    assert!([None, Some("Text(\"One\")".to_owned())].contains(&find(&document)), "{:?}", find(&document));
}

#[test]
fn a_place_is_found_through_many_edits() {
    let path = Path::new("page.rs");
    let mut project = Project::new();
    project.insert(path, SOURCE);
    project.built(1);
    let offset = SOURCE.find("Text(\"Two\")").unwrap();
    let line = SOURCE[..offset].matches('\n').count() as u32 + 1;
    let column = SOURCE[..offset].chars().rev().take_while(|&c| c != '\n').count() as u32 + 1;
    let find = |project: &Project| {
        let found = project.find(path, 1, line, column)?;
        let text = project.document(path)?.text();
        Some(text[found..].lines().next().unwrap_or_default().to_owned())
    };
    for i in 0..20 {
        let class = project.document(path).unwrap().text().find("\"p-").unwrap();
        let wide = Edit::Text(format!("p-{}", 1_u64 << i));
        project.edit(path, class, &[], &wide).unwrap();
        let replaced = project.document(path).unwrap().text().replacen("view! {", "view! {\n        // note", 1);
        project.external_save(path, &replaced);
        assert_eq!(find(&project).as_deref(), Some("Text(\"Two\")"));
    }
    while project.undo().is_some() {}
    assert_eq!(project.document(path).unwrap().text().replace("\n        // note", ""), SOURCE);
}

#[test]
fn a_place_belongs_to_its_build() {
    let mut document = Document::new("a(1)\nb(2)");
    document.built(1);
    document.replace("new()\na(1)\nb(2)");
    document.built(2);
    document.replace("newer()\nnew()\na(1)\nb(2)");
    let line = |build, line| document.find(build, line, 1).map(|at| &document.text()[at..at + 3]);
    assert_eq!(line(1, 2), Some("b(2"));
    assert_eq!(line(2, 2), Some("a(1"));
    assert_eq!(line(3, 1), None, "an unknown build");
    assert_eq!((line(1, 0), line(1, 9)), (None, None));
    // The column uses rustc display width, and one behind the end is the end.
    let mut wide = Document::new("\u{feff}é(\"ü\", x)");
    wide.built(1);
    assert_eq!(wide.find(1, 1, 1), Some(3));
    assert_eq!(wide.find(1, 1, 8).map(|at| &wide.text()[at..]), Some("x)"));
    assert_eq!(wide.find(1, 1, 99), None);
}

#[test]
fn only_the_last_builds_are_remembered() {
    let mut document = Document::new("a()");
    for id in 0..40 {
        document.built(id);
    }
    assert_eq!(document.find(39, 1, 1), Some(0));
    assert_eq!(document.find(0, 1, 1), None);
}

#[test]
fn undo_goes_on_when_somebody_else_edited_elsewhere() {
    let path = Path::new("page.rs");
    let mut project = Project::new();
    project.insert(path, SOURCE);
    let text = |project: &mut Project, at: &str, new: &str| {
        let offset = project.document(path).unwrap().text().find(at).unwrap();
        project.edit(path, offset, &[], &Edit::Text(new.into())).unwrap();
    };
    text(&mut project, "\"One\"", "1");
    text(&mut project, "\"Two\"", "2");
    text(&mut project, "\"p-4\"", "p-6");
    // Touches the second edit: that one and the first cannot be taken back any more.
    let foreign = project.document(path).unwrap().text().replace("Text(\"2\")", "Text(\"two!\")");
    project.external_save(path, &foreign);
    assert!(project.undo().is_some());
    assert_eq!(project.undo(), None);
    assert_eq!(project.document(path).unwrap().text(), SOURCE.replace("One", "1").replace("Two", "two!"));
    // Redo knows the new text as well.
    let foreign2 = project.document(path).unwrap().text().replace("fn page()", "pub fn page()");
    project.external_save(path, &foreign2);
    assert!(project.redo().is_some());
    let now = project.document(path).unwrap().text();
    assert!(now.starts_with("pub fn page()") && now.contains("p-6"));
}

#[test]
fn a_new_edit_ends_redo() {
    let path = Path::new("f.rs");
    let mut project = Project::new();
    project.insert(path, "f(1)");
    let value = |v: &str| Edit::Set { input: Input::At(0), value: v.into() };
    project.edit(path, 0, &[], &value("2")).unwrap();
    project.undo().unwrap();
    project.edit(path, 0, &[], &value("3")).unwrap();
    assert_eq!(project.redo(), None);
    assert!(project.edit(path, 0, &[], &value("3")).is_ok(), "the same again is no step");
    project.undo().unwrap();
    assert_eq!(project.undo(), None);
    assert_eq!(project.document(path).unwrap().text(), "f(1)");
}

#[test]
fn the_difference_leads_from_one_text_to_the_other() {
    let texts = ["", "a", "a\n", "a\nb\n", "b\na\n", "a\na\na\n", "a b\nc d\n", "a c\nb d\n", "\n\n", "äb\näc\n", "ä\n"];
    for old in texts {
        for new in texts {
            let patch = Patch::between(old, new);
            assert_eq!(patch.apply(old), new, "{old:?} -> {new:?}: {patch:?}");
            assert_eq!(patch.inverse(old).apply(new), old, "back from {new:?} to {old:?}");
            assert_eq!(patch.is_empty(), old == new);
        }
    }
}
