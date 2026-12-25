//! Random edits of the real sources of an example app.

use std::path::{Path, PathBuf};

use nativeview_hash::xxh64;
use nativeview_view_syntax::{scan_file_views, Lex, LexTables};

use crate::{Document, Edit, Input, Patch, Project};

/// Numbers that are the same in every run.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = xxh64(&self.0.to_le_bytes(), 7);
        (self.0 % end.max(1) as u64) as usize
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())].clone()
    }
}

fn sources() -> Vec<(PathBuf, String)> {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/studio-workspace/src")];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("the example app is there").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source file");
                files.push((path, text));
            }
        }
    }
    files.sort();
    files.retain(|(_, text)| text.contains("view!") || text.contains("TypedStyle::new()"));
    assert!(files.len() > 3, "the example app has views");
    files
}

/// An edit for a string, or for a name.
fn edit(random: &mut Random, is_string: bool, class: &str) -> Edit {
    let word = |s: &str| s.to_owned();
    match random.below(if is_string { 4 } else { 3 }) + if is_string { 0 } else { 4 } {
        0 => Edit::Classes { remove: vec![word(class)], add: vec![word("p-6")] },
        1 => Edit::Classes { remove: vec![word(class)], add: Vec::new() },
        2 => Edit::Classes { remove: Vec::new(), add: vec![word("m-2"), word("hover:opacity-50")] },
        3 => Edit::Text(random.pick(&[word("New"), word("{a} \"b\" \\ c"), word("Größe\n😀"), String::new()])),
        4 | 5 => {
            let named = Input::Named(random.pick(&[word("class"), word("title"), word("test_id"), word("fresh")]));
            let value = random.pick(&[word("\"x\""), word("7.5"), word("Some(|a, b| a)")]);
            Edit::Set { input: random.pick(&[named, Input::At(0), Input::Value]), value }
        }
        _ => Edit::Unset(random.pick(&[word("class"), word("test_id"), word("style")])),
    }
}

/// Whether an app could report token `i` as a place: a string, a call, an element or an argument.
fn starts_something(lex: &Lex<'_>, i: usize) -> bool {
    let opens = |b: &[u8]| lex.punct_byte(i + 1).is_some_and(|next| b.contains(&next));
    lex.is_string_lit(i) || (lex.ident(i).is_some() && opens(b"(:{"))
}

/// Errors in the `view!`s of `text`. An edit adds none. It may replace an argument with a view in it.
fn view_errors(text: &str) -> Vec<String> {
    let views = scan_file_views(text).expect("the source can still be read");
    views.into_iter().filter_map(|view| view.body.err()).map(|e| e.to_string()).collect()
}

#[test]
fn edits_change_only_their_value_and_undo_to_the_byte() {
    let mut random = Random(42);
    let mut made = 0;
    for (path, original) in sources() {
        assert_eq!(view_errors(&original), [""; 0], "{}", path.display());
        let mut project = Project::new();
        project.insert(&path, original.clone());
        project.built(1);
        let mut steps = vec![original.clone()];
        for _ in 0..180 {
            let before = project.document(&path).unwrap().text().to_owned();
            let tables = LexTables::tokenize(&before).expect("the source can be read");
            let lex = tables.lex(&before);
            let places: Vec<usize> = (0..lex.len()).filter(|&i| starts_something(&lex, i)).collect();
            let token = random.pick(&places);
            let content = lex.text(token).trim_matches('"');
            let classes: Vec<&str> = content.split_whitespace().chain(["p-4"]).collect();
            let is_string = lex.is_string_lit(token);
            let edit = edit(&mut random, is_string, classes[0]);
            let offset = lex.tokens[token].start;
            let Ok(maybe_patch) = project.edit(&path, offset, &[], &edit) else {
                assert_eq!(project.document(&path).unwrap().text(), before, "a refused edit changes nothing");
                continue;
            };
            let Some(patch) = maybe_patch else {
                assert_eq!(project.document(&path).unwrap().text(), before);
                continue;
            };
            let now_text = project.document(&path).unwrap().text();
            let context = || format!("{} at {offset}, {edit:?}: {patch:?}", path.display());
            assert_eq!(patch.apply(&before), now_text, "{}", context());
            assert_eq!(view_errors(now_text), [""; 0], "{}", context());
            // A call can also be a pattern, where no app is, and then the file is broken from there on. A
            // string is one everywhere.
            let is_rust = |text: &str| syn::parse_file(text).is_ok();
            assert!(!is_string || is_rust(now_text) || !is_rust(&before), "{}", context());
            // Everything that stands outside of the changed bytes is found where it is now.
            for other in lex.tokens.iter().step_by(7) {
                let touched = patch.changes().iter().any(|c| c.range.start < other.end && other.start < c.range.end);
                if !touched {
                    let now = patch.map(other.start).expect("it was not replaced");
                    let same = &before[other.start..other.end];
                    assert_eq!(&now_text[now..now + same.len()], same, "{}", context());
                }
            }
            steps.push(now_text.to_owned());
            made += 1;
        }
        for step in steps.iter().rev().skip(1) {
            project.undo().expect("every edit can be undone");
            assert_eq!(project.document(&path).unwrap().text(), step, "{}", path.display());
        }
        assert_eq!(project.undo(), None);
        for step in steps.iter().skip(1) {
            project.redo().expect("and made again");
            assert_eq!(project.document(&path).unwrap().text(), step, "{}", path.display());
        }
    }
    assert!(made > 1_000, "only {made} random edits fit");
}

#[test]
fn a_random_difference_leads_to_the_new_text_and_back() {
    let mut random = Random(7);
    for (path, original) in sources() {
        let lines: Vec<&str> = original.split_inclusive('\n').collect();
        for _ in 0..12 {
            let mut new = lines.clone();
            for _ in 0..=random.below(5) {
                let at = random.below(new.len());
                match random.below(4) {
                    0 => drop(new.remove(at)),
                    1 => new.insert(at, "    // a new line\n"),
                    2 => new[at] = "    Text(\"changed\")\n",
                    _ => {
                        let to = random.below(new.len());
                        new.swap(at, to);
                    }
                }
            }
            let new = new.concat();
            let mut document = Document::new(original.clone());
            let patch = document.replace(&new);
            assert_eq!(document.text(), new, "{}", path.display());
            assert_eq!(patch.inverse(&original).apply(&new), original, "{}", path.display());
            let lines2: Vec<&str> = new.split_inclusive('\n').collect();
            let mut third = lines2.clone();
            if !third.is_empty() {
                let at = random.below(third.len());
                third.insert(at, "    // second pass\n");
                if third.len() > 2 {
                    let del = random.below(third.len());
                    third.remove(del);
                }
            }
            let third = third.concat();
            let p2 = Patch::between(&new, &third);
            let composed = patch.compose(&p2, &original, &new);
            assert_eq!(composed.apply(&original), third, "compose {}", path.display());
            assert_eq!(composed.inverse(&original).apply(&third), original, "compose inv {}", path.display());
        }
    }
}
