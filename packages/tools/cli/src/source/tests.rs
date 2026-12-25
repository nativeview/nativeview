use std::fs;
use std::path::PathBuf;

use crossbeam_channel::{unbounded, Receiver, Sender};
use nativeview_edit::{Change, DiskOp, Patch, StepOp};
use nativeview_engine::devtools::{
    ComponentUse, DevToolsResponse, HitTestResult, SourceAnswer, SourceChange, SourceEdit, SourcePlace, SourceQuestion, SourceRequest, SourceValue,
};

use super::commit::commit_disk_ops_with;
use super::{SharedSources, Show};
use crate::dev::control::WatchTrigger;

const CARD: &str = r#"#[component]
fn Card(title: String, #[prop(default)] wide: bool) -> impl View {
    view! { Text(title, class: "p-4 gap-2") }
}
"#;
const PAGE: &str = r#"fn page() -> AnyView {
    // The plans.
    Card::new("Plans").into_any_view()
}
"#;

/// An app that was built from two files.
struct App {
    dir: tempfile::TempDir,
    sources: SharedSources,
}

fn class(remove: &str, add: &str) -> SourceChange {
    let list = |s: &str| s.split_whitespace().map(str::to_owned).collect();
    SourceChange::Classes { remove: list(remove), add: list(add) }
}

impl App {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"app\"\n[workspace]\n").unwrap();
        fs::write(dir.path().join("src/card.rs"), CARD).unwrap();
        fs::write(dir.path().join("src/page.rs"), PAGE).unwrap();
        let app = Self { sources: SharedSources::new(&[dir.path().join("src")]), dir };
        app.build();
        app
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join("src").join(file).canonicalize().unwrap()
    }

    fn text(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).unwrap()
    }

    fn save(&self, file: &str, text: &str) {
        fs::write(self.path(file), text).unwrap();
    }

    fn build(&self) {
        let files: Vec<_> = ["card.rs", "page.rs"].map(|f| (self.path(f), self.text(f))).into();
        self.sources.lock().adopt_build(files.iter().map(|(path, text)| (path, text)));
    }

    /// The place of `code` in the build, which has it once.
    fn place(&self, file: &str, built: &str, code: &str) -> SourcePlace {
        let before = &built[..built.find(code).unwrap()];
        let line = before.matches('\n').count() as u32 + 1;
        let col = before.rsplit('\n').next().unwrap().chars().count() as u32 + 1;
        SourcePlace { file: format!("src/{file}"), line, col, ..SourcePlace::default() }
    }

    fn edit(&self, place: SourcePlace, change: SourceChange) -> Result<Vec<PathBuf>, String> {
        self.sources.lock().edit(&SourceEdit { place, change, component: None })
    }

    fn class_place(&self) -> SourcePlace {
        self.place("card.rs", CARD, "\"p-4")
    }
}

#[test]
fn an_edit_is_saved_where_the_code_is_now() {
    let app = App::new();
    // Somebody typed above it, and no build and no watcher has seen it.
    app.save("card.rs", &format!("// Shows a plan.\n\n{CARD}"));
    app.edit(app.class_place(), class("p-4", "p-6")).unwrap();
    assert_eq!(app.text("card.rs"), format!("// Shows a plan.\n\n{}", CARD.replace("p-4", "p-6")));
    // The place is still that of the build.
    app.edit(app.class_place(), class("gap-2", "")).unwrap();
    assert!(app.text("card.rs").contains("class: \"p-6\""));
    app.build();
    let error = app.edit(SourcePlace { line: 99, ..app.class_place() }, class("", "p-1")).unwrap_err();
    assert_eq!(error, "the code of src/card.rs:99:32 is gone since the last build");
}

/// A build takes a while, and knows only what was there when it started.
#[test]
fn a_file_that_was_saved_during_a_build_is_found_in_it() {
    let app = App::new();
    app.save("card.rs", &format!("// Shows a plan.\n{CARD}"));
    let started_with = [(app.path("card.rs"), CARD.to_owned())];
    app.sources.lock().adopt_build(started_with.iter().map(|(path, text)| (path, text)));
    assert_eq!(app.sources.lock().built(&app.path("card.rs")), Some(CARD));
    app.edit(app.class_place(), class("p-4", "p-6")).unwrap();
    assert_eq!(app.text("card.rs"), format!("// Shows a plan.\n{}", CARD.replace("p-4", "p-6")));
    // A file that is not in the build any more has no places.
    assert!(app.edit(app.place("page.rs", PAGE, "\"Plans\""), SourceChange::Text("x".into())).is_err());
}

#[test]
fn a_place_of_now_is_found_in_the_text_of_now() {
    let app = App::new();
    let text = format!("// Shows a plan.\n{CARD}");
    app.save("card.rs", &text);
    app.sources.lock().saved(&app.path("card.rs"), &text);
    let now = SourcePlace { line: 0, col: 0, now: Some((4, 32)), ..app.class_place() };
    app.edit(now, class("p-4", "p-6")).unwrap();
    assert_eq!(app.text("card.rs"), text.replace("p-4", "p-6"));
}

/// Two people see the same class, and one of them is faster.
#[test]
fn code_that_is_not_what_somebody_saw_is_not_changed() {
    let app = App::new();
    let seen = |code: &str| SourcePlace { code: Some(code.into()), ..app.class_place() };
    app.edit(seen("\"p-4 gap-2\""), class("p-4", "p-6")).unwrap();
    let error = app.edit(seen("\"p-4 gap-2\""), class("gap-2", "gap-4")).unwrap_err();
    assert_eq!(error, "the code of src/card.rs:3:32 changed in the meantime");
    assert_eq!(app.text("card.rs"), CARD.replace("p-4", "p-6"));
    app.edit(seen("\"p-6 gap-2\""), class("gap-2", "gap-4")).unwrap();
}

#[test]
fn what_a_component_needs_is_given_by_position() {
    let app = App::new();
    let place = app.place("page.rs", PAGE, "Card::new");
    let change = SourceChange::Input { name: "title".into(), value: "\"Prices\"".into() };
    let edit = |component| SourceEdit { place: place.clone(), change: change.clone(), component };
    let card = app.place("card.rs", CARD, "Card(title");
    app.sources.lock().edit(&edit(Some(card.clone()))).unwrap();
    assert_eq!(app.text("page.rs"), PAGE.replace("Plans", "Prices"));
    let wide = SourceChange::Input { name: "wide".into(), value: "true".into() };
    app.sources.lock().edit(&SourceEdit { change: wide, ..edit(Some(card)) }).unwrap();
    assert!(app.text("page.rs").contains("Card::new(\"Prices\").wide(true).into_any_view()"));
}

/// `nv debug source edit` and coding agents name the use, and not the component.
#[test]
fn a_component_is_found_by_its_name() {
    let app = App::new();
    let place = || app.place("page.rs", PAGE, "Card::new");
    let title = |value: &str| SourceChange::Input { name: "title".into(), value: value.into() };
    app.edit(place(), title("\"Prices\"")).unwrap();
    assert_eq!(app.text("page.rs"), PAGE.replace("Plans", "Prices"));
    // Two of the same name: which one it is stands in the imports, and this does not guess.
    app.save("card.rs", &format!("{CARD}mod other {{ #[component] fn Card(body: String) {{}} }}"));
    app.save("page.rs", &format!("{}#[component] fn Card(body: String) {{}}", app.text("page.rs")));
    app.build();
    let error = app.edit(app.place("page.rs", &app.text("page.rs"), "Card::new"), title("\"x\"")).unwrap_err();
    assert_eq!(error, "`title` may be given by position here. Change the argument by its number");
}

#[test]
fn a_file_nobody_has_seen_yet_is_read_before_it_is_changed() {
    let app = App::new();
    // Saved a moment ago, and the watcher has not told anybody.
    let text = format!("// one\n// two\n{CARD}");
    fs::write(app.path("card.rs"), &text).unwrap();
    let at = app.place("card.rs", &text, "\"p-4");
    let now = SourcePlace { now: Some((at.line, at.col)), line: 0, col: 0, ..at };
    assert_eq!(app.edit(now, class("p-4", "p-6")), Ok(vec![app.path("card.rs")]));
    assert_eq!(app.text("card.rs"), text.replace("p-4", "p-6"));
}

#[test]
fn an_edit_that_changes_nothing_saves_nothing() {
    let app = App::new();
    assert_eq!(app.edit(app.class_place(), class("p-4", "p-4")), Ok(Vec::new()));
    assert!(!app.sources.lock().answer(&[], None).can_undo);
}

#[test]
fn undo_goes_through_the_files_in_the_order_of_the_edits() {
    let app = App::new();
    let title = || app.place("page.rs", PAGE, "\"Plans\"");
    app.edit(app.class_place(), class("p-4", "p-6")).unwrap();
    app.edit(title(), SourceChange::Text("Prices".into())).unwrap();
    app.edit(app.class_place(), class("p-6", "p-8")).unwrap();
    // An edit that changes nothing is no step.
    app.edit(app.class_place(), class("", "")).unwrap();
    let after = (app.text("card.rs"), app.text("page.rs"));

    let step = |again| app.sources.lock().step_back(again);
    assert_eq!(step(false).unwrap(), vec![app.path("card.rs")]);
    assert_eq!(app.text("card.rs"), CARD.replace("p-4", "p-6"));
    assert_eq!(step(false).unwrap(), vec![app.path("page.rs")]);
    assert_eq!(step(false).unwrap(), vec![app.path("card.rs")]);
    assert_eq!((app.text("card.rs").as_str(), app.text("page.rs").as_str()), (CARD, PAGE), "every byte is back");
    assert_eq!(step(false), Err("there is nothing to undo".into()));

    for _ in 0..3 {
        step(true).unwrap();
    }
    assert_eq!((app.text("card.rs"), app.text("page.rs")), after);
    assert_eq!(step(true), Err("there is nothing to redo".into()));

    // Something new ends what could be made again.
    step(false).unwrap();
    app.edit(title(), SourceChange::Text("Offers".into())).unwrap();
    assert_eq!(step(true), Err("there is nothing to redo".into()));
}

#[test]
fn undo_leaves_what_somebody_else_typed() {
    let app = App::new();
    app.edit(app.class_place(), class("p-4", "p-6")).unwrap();
    app.edit(app.place("page.rs", PAGE, "\"Plans\""), SourceChange::Text("Prices".into())).unwrap();
    // Around the first edit, and on top of the second one.
    app.save("card.rs", &app.text("card.rs").replace("fn Card", "/// A plan.\nfn Card"));
    app.save("page.rs", &PAGE.replace("Plans", "Typed"));
    assert_eq!(app.sources.lock().step_back(false).unwrap(), vec![app.path("card.rs")]);
    assert_eq!(app.text("card.rs"), CARD.replace("fn Card", "/// A plan.\nfn Card"));
    assert_eq!(app.text("page.rs"), PAGE.replace("Plans", "Typed"));
}

#[test]
fn a_deleted_file_cannot_be_edited_and_ends_no_undo() {
    let app = App::new();
    app.edit(app.class_place(), class("p-4", "p-6")).unwrap();
    app.edit(app.place("page.rs", PAGE, "\"Plans\""), SourceChange::Text("Prices".into())).unwrap();
    fs::remove_file(app.dir.path().join("src/page.rs")).unwrap();
    assert!(app.edit(app.place("page.rs", PAGE, "\"Plans\""), SourceChange::Text("x".into())).is_err());
    assert_eq!(app.sources.lock().step_back(false).unwrap(), vec![app.path("card.rs")]);
    assert_eq!(app.text("card.rs"), CARD);
}

#[test]
fn only_the_source_of_the_app_can_be_changed() {
    let app = App::new();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.rs");
    fs::write(&secret, "const A: &str = \"a\";").unwrap();
    for file in [secret.display().to_string(), "../secret.rs".into(), "src/missing.rs".into(), "Cargo.toml".into()] {
        let place = SourcePlace { file, line: 1, col: 17, ..SourcePlace::default() };
        assert!(app.edit(place, SourceChange::Text("b".into())).is_err());
    }
    assert_eq!(fs::read_to_string(&secret).unwrap(), "const A: &str = \"a\";");
}

#[test]
fn places_get_their_code_and_where_it_is_now() {
    let app = App::new();
    let text = format!("// Moved.\n{}", CARD.replace("p-4", "p-6"));
    app.save("card.rs", &text);
    app.sources.lock().saved(&app.path("card.rs"), &text);
    let gone = SourcePlace { line: 40, ..app.class_place() };
    let mut hit = DevToolsResponse::HitTest(HitTestResult {
        hit_node: Some(1),
        ancestors: Vec::new(),
        rect: None,
        place: Some(app.class_place()),
        components: vec![ComponentUse {
            name: "Card".into(),
            defined: Some(app.place("card.rs", CARD, "Card(title")),
            used: Some(app.place("page.rs", PAGE, "Card::new")),
            inputs: vec![("title".into(), gone.clone())],
        }],
    });
    app.sources.lock().fill(&mut hit);
    let DevToolsResponse::HitTest(hit) = hit else { unreachable!("it was one") };
    let place = hit.place.unwrap();
    assert_eq!((place.code.as_deref(), place.now, place.line), (Some("\"p-6 gap-2\""), Some((4, 32)), 3));
    assert_eq!(place.to_string(), "src/card.rs:4:32");
    let used = hit.components[0].used.as_ref().unwrap();
    assert_eq!((used.code.as_deref(), used.now), (Some("Card::new(\"Plans\")"), None));
    assert_eq!(hit.components[0].inputs[0].1, gone, "nothing is said about code that is gone");
}

#[test]
fn places_are_read_on_their_own() {
    let app = App::new();
    let (triggers, _shown) = watch_loop(None);
    let gone = SourcePlace { line: 40, ..app.class_place() };
    let card = app.place("card.rs", CARD, "Card(title");
    let used = app.place("page.rs", PAGE, "Card::new");
    let own = |place| SourceQuestion { place, input: None, component: None };
    let input = |name: &str| SourceQuestion {
        place: used.clone(),
        input: Some(name.into()),
        component: Some(card.clone()),
    };
    let asked = vec![own(app.class_place()), own(gone.clone()), own(used.clone()), input("title"), input("wide")];
    let DevToolsResponse::Source(answer) = app.sources.serve(SourceRequest::Read(asked), &triggers) else {
        panic!("an answer");
    };
    let value = |name: &str, text: &str| {
        Some(SourceValue { name: name.into(), text: text.into(), variant: None })
    };
    let [class, missing, card, title, wide] = answer.places.as_slice() else { panic!("{answer:?}") };
    assert_eq!(class.code.as_deref(), Some("\"p-4 gap-2\""));
    assert_eq!(class.value, value("class", "p-4 gap-2"));
    assert_eq!(*missing, gone);
    assert_eq!((card.code.as_deref(), &card.value), (Some("Card::new(\"Plans\")"), &None));
    assert_eq!(title.value, value("title", "Plans"));
    assert_eq!(wide.value, None, "it has its default");

    // What somebody types over it is written the way it stands there.
    let typed = SourceChange::Type { input: Some("title".into()), text: "{x} \"y\"".into() };
    let edit = SourceEdit { place: title.clone(), change: typed, component: Some(app.place("card.rs", CARD, "Card(title")) };
    app.sources.lock().edit(&edit).unwrap();
    assert_eq!(app.text("page.rs"), PAGE.replace("\"Plans\"", r#""{x} \"y\"""#));
}

/// The watch loop for tests: answers `reply` and passes on what it was told to show.
fn watch_loop(reply: Option<&str>) -> (Sender<WatchTrigger>, Receiver<(Option<String>, Vec<PathBuf>)>) {
    let (triggers, incoming) = unbounded();
    let (shown_tx, shown) = unbounded();
    let answer = reply.map(str::to_owned);
    std::thread::spawn(move || {
        while let Ok(WatchTrigger::Show(show)) = incoming.recv() {
            let (shown, reply) = match show {
                Show::Preview { text, reply, .. } => ((Some(text), Vec::new()), reply),
                Show::EndPreview { reply } => ((None, Vec::new()), reply),
                Show::Saved { paths, reply, .. } => ((None, paths), reply),
            };
            let _ = shown_tx.send(shown);
            let _ = reply.send(Ok(answer.clone()));
        }
    });
    (triggers, shown)
}

#[test]
fn a_request_is_carried_out_and_shown() {
    let app = App::new();
    let (triggers, shown) = watch_loop(None);
    let serve = |request| match app.sources.serve(request, &triggers) {
        DevToolsResponse::Source(answer) => answer,
        other => panic!("{other:?}"),
    };
    let edit = |change| SourceEdit { place: app.class_place(), change, component: None };
    let after = CARD.replace("p-4", "p-6");

    let answer = serve(SourceRequest::Preview(edit(class("p-4", "p-6"))));
    assert_eq!(answer, SourceAnswer::default(), "nothing is saved, and nothing can be undone");
    assert_eq!(shown.recv().unwrap(), (Some(after.clone()), Vec::new()));
    assert_eq!(app.text("card.rs"), CARD);

    serve(SourceRequest::EndPreview);
    assert_eq!(shown.recv().unwrap(), (None, Vec::new()));

    let answer = serve(SourceRequest::Edit(edit(class("p-4", "p-6"))));
    assert!(answer.saved.len() == 1 && answer.saved[0].ends_with("card.rs") && answer.can_undo && !answer.can_redo);
    assert_eq!(shown.recv().unwrap(), (None, vec![app.path("card.rs")]));
    assert_eq!(app.text("card.rs"), after);

    let answer = serve(SourceRequest::Undo);
    assert!(!answer.can_undo && answer.can_redo && answer.saved.len() == 1);
    assert_eq!(app.text("card.rs"), CARD);
    assert!(serve(SourceRequest::Redo).can_undo);
    assert_eq!(app.text("card.rs"), after);
}

#[test]
fn a_request_that_cannot_be_carried_out_says_why() {
    let app = App::new();
    let (triggers, shown) = watch_loop(Some("a style was added"));
    let edit = |change| SourceEdit { place: app.class_place(), change, component: None };
    let wrong = app.sources.serve(SourceRequest::Edit(edit(class("p-5", "p-6"))), &triggers);
    let message = "there is no class `p-5` at this place".to_owned();
    assert_eq!(wrong, DevToolsResponse::Error { code: 400, message });
    assert!(shown.is_empty());
    let DevToolsResponse::Source(answer) =
        app.sources.serve(SourceRequest::Edit(edit(class("p-4", "p-6"))), &triggers)
    else {
        panic!("it is saved");
    };
    assert!(!answer.saved.is_empty(), "a build shows it");
    assert_eq!(answer.needs_build.as_deref(), Some("a style was added"));
}

/// A build blocks the watch loop, but not somebody who edits.
#[test]
fn an_edit_during_a_build_is_saved_at_once() {
    let app = App::new();
    let (triggers, _busy) = unbounded();
    let edit = SourceEdit { place: app.class_place(), change: class("p-4", "p-6"), component: None };
    let DevToolsResponse::Source(answer) = app.sources.serve(SourceRequest::Edit(edit), &triggers) else {
        panic!("it is saved");
    };
    assert_eq!(answer.needs_build.as_deref(), Some("a build is running"));
    assert!(app.text("card.rs").contains("p-6"));
}

#[test]
fn atomic_disk_commit_rolls_back_all_files_and_cleans_temp_files_on_rename_failure() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.rs");
    let b = dir.path().join("b.rs");
    let created = dir.path().join("created.rs");
    let removed = dir.path().join("removed.rs");
    fs::write(&a, "original a").unwrap();
    fs::write(&b, "original b").unwrap();
    fs::write(&removed, "original removed").unwrap();

    let ops = vec![
        DiskOp::Replace { path: a.clone(), expected: "original a".into(), text: "modified a".into() },
        DiskOp::Create { path: created.clone(), text: "brand new".into() },
        DiskOp::Delete { path: removed.clone(), expected: "original removed".into() },
        DiskOp::Replace { path: b.clone(), expected: "original b".into(), text: "modified b".into() },
    ];

    // Fail on the 2nd rename (`b.rs`) AFTER `a.rs` was overwritten, `created.rs` was created, and
    // `removed.rs` was deleted. Every single change must be rolled back with zero stray `.tmp`s!
    let mut renames = 0usize;
    let err = commit_disk_ops_with(
        &ops,
        &std::collections::HashMap::new(),
        |from, to| {
            renames += 1;
            if renames == 2 {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "simulated rename failure"));
            }
            fs::rename(from, to)
        },
        |from, to| fs::hard_link(from, to),
        |path| fs::remove_file(path),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("simulated rename failure"), "{err}");

    assert_eq!(fs::read_to_string(&a).unwrap(), "original a");
    assert_eq!(fs::read_to_string(&b).unwrap(), "original b");
    assert_eq!(fs::read_to_string(&removed).unwrap(), "original removed");
    assert!(!created.exists(), "created file must be removed on rollback");

    let stray_temps: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(stray_temps.is_empty(), "stray temp files left behind: {stray_temps:?}");
}

#[test]
fn multi_file_step_and_created_file_undo_redo_return_all_saved_paths() {
    let app = App::new();
    let (triggers, shown) = watch_loop(None);
    let card_path = app.path("card.rs");
    let page_path = app.path("page.rs");
    let extra_path = app.dir.path().join("src/extra.rs");
    let p_card = Patch::new(vec![Change::new(
        CARD.find("p-4").unwrap()..CARD.find("p-4").unwrap() + 3,
        "p-8",
    )]);
    let p_page = Patch::new(vec![Change::new(
        PAGE.find("Plans").unwrap()..PAGE.find("Plans").unwrap() + 5,
        "Teams",
    )]);
    let saved = app
        .sources
        .lock()
        .apply_step(vec![
            StepOp::Edited { path: card_path.clone(), patch: p_card },
            StepOp::Edited { path: page_path.clone(), patch: p_page },
            StepOp::Created { path: extra_path.clone(), text: "pub fn extra() {}\n".into() },
        ])
        .unwrap();
    assert_eq!(saved, vec![card_path.clone(), page_path.clone(), extra_path.clone()]);
    assert_eq!(fs::read_to_string(&extra_path).unwrap(), "pub fn extra() {}\n");

    // Undo via `serve` reverts all 3 files in one atomic step and reports all 3 paths in `saved`.
    let DevToolsResponse::Source(answer) = app.sources.serve(SourceRequest::Undo, &triggers) else {
        panic!("expected source answer");
    };
    assert_eq!(answer.saved.len(), 3);
    assert!(!answer.can_undo && answer.can_redo);
    assert_eq!(app.text("card.rs"), CARD);
    assert_eq!(app.text("page.rs"), PAGE);
    assert!(!extra_path.exists());
    assert_eq!(shown.recv().unwrap().1.len(), 3);

    // Redo recreates `extra.rs` and restores edits to `card.rs` and `page.rs` atomically.
    let DevToolsResponse::Source(redo_ans) = app.sources.serve(SourceRequest::Redo, &triggers) else {
        panic!("expected source answer");
    };
    assert_eq!(redo_ans.saved.len(), 3);
    assert!(redo_ans.can_undo && !redo_ans.can_redo);
    assert!(app.text("card.rs").contains("p-8"));
    assert!(app.text("page.rs").contains("Teams"));
    assert_eq!(fs::read_to_string(&extra_path).unwrap(), "pub fn extra() {}\n");
    assert_eq!(shown.recv().unwrap().1.len(), 3);
}

#[test]
fn created_file_made_during_build_retains_undo_history_after_adopt_build() {
    let app = App::new();
    let card_path = app.path("card.rs");
    let page_path = app.path("page.rs");
    let extra_path = app.dir.path().join("src/created_mid_build.rs");

    // Snapshot captured BEFORE `extra_path` was created (as happens when a build starts first).
    let build_files = vec![
        (card_path.clone(), CARD.to_owned()),
        (page_path.clone(), PAGE.to_owned()),
    ];
    app.sources
        .lock()
        .apply_step(vec![StepOp::Created { path: extra_path.clone(), text: "pub fn mid() {}\n".into() }])
        .unwrap();
    assert!(extra_path.exists());

    // Build completes and adopts its older snapshot; `extra_path` still exists on disk so its
    // `Created` undo step must survive!
    app.sources.lock().adopt_build(build_files.iter().map(|(k, v)| (k, v)));
    assert!(app.sources.lock().answer(&[], None).can_undo);
    app.sources.lock().step_back(false).unwrap();
    assert!(!extra_path.exists());
}

#[test]
fn concurrent_save_before_apply_step_and_transient_read_error_preserve_safety() {
    let app = App::new();
    let card_path = app.path("card.rs");
    let p_card = Patch::new(vec![Change::new(
        CARD.find("p-4").unwrap()..CARD.find("p-4").unwrap() + 3,
        "p-8",
    )]);
    // Concurrent external write happens after `Sources` synced, right before `apply_step` commits.
    fs::write(&card_path, format!("{CARD}// Concurrent\n")).unwrap();
    let err = app
        .sources
        .lock()
        .apply_step(vec![StepOp::Edited { path: card_path.clone(), patch: p_card }])
        .unwrap_err();
    assert!(err.contains("changed on disk"), "{err}");
    assert!(app.text("card.rs").contains("Concurrent"), "concurrent save must not be clobbered");

    // L3: invalid UTF-8 read failure during undo must return an error without dropping undo history!
    let page_path = app.path("page.rs");
    let p_page = Patch::new(vec![Change::new(
        PAGE.find("Plans").unwrap()..PAGE.find("Plans").unwrap() + 5,
        "Teams",
    )]);
    app.sources
        .lock()
        .apply_step(vec![StepOp::Edited { path: page_path.clone(), patch: p_page }])
        .unwrap();
    assert!(app.sources.lock().answer(&[], None).can_undo);
    fs::write(&page_path, [0xFFu8, 0xFE, 0xFD]).unwrap();
    let err_utf8 = app.sources.lock().step_back(false).unwrap_err();
    assert!(err_utf8.contains("cannot read"), "{err_utf8}");
    assert!(
        app.sources.lock().answer(&[], None).can_undo,
        "transient read error must not drop undo history"
    );
}

#[test]
fn creating_two_files_in_new_directory_and_undoing_removes_both_and_directory() {
    let app = App::new();
    let card_dir = app.dir.path().join("src/card");
    let a = card_dir.join("a.rs");
    let b = card_dir.join("b.rs");

    app.sources
        .lock()
        .apply_step(vec![
            StepOp::Created { path: a.clone(), text: "pub fn a() {}\n".into() },
            StepOp::Created { path: b.clone(), text: "pub fn b() {}\n".into() },
        ])
        .unwrap();
    assert!(a.exists() && b.exists() && card_dir.exists());

    // Undoing the single step deletes both files and prunes `card/` after all deletes finish.
    app.sources.lock().step_back(false).unwrap();
    assert!(!a.exists() && !b.exists());
    assert!(!card_dir.exists(), "newly created directory must be removed when both files are undone");

    // Failing on the first Create while a second staged temp file is still inside `card/` must
    // remove the remaining temp file BEFORE pruning `card/`, leaving zero leftover dirs.
    let err = super::commit::commit_disk_ops_with(
        &[
            nativeview_edit::DiskOp::Create { path: a.clone(), text: "a\n".into() },
            nativeview_edit::DiskOp::Create { path: b.clone(), text: "b\n".into() },
        ],
        &std::collections::HashMap::new(),
        |from, to| fs::rename(from, to),
        |_, _| Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "fail create a")),
        |path| fs::remove_file(path),
    )
    .unwrap_err();
    assert!(err.to_string().contains("fail create a"), "{err}");
    assert!(!card_dir.exists(), "rollback must prune created dir after removing sibling temp files");

    // Row 2: nested creates (`card/a.rs` succeeds, `card/sub/b.rs` fails) must clean `card/sub/`
    // BEFORE rolling back `card/a.rs` and pruning `card/`.
    let sub_dir = card_dir.join("sub");
    let sub_b = sub_dir.join("b.rs");
    let err2 = super::commit::commit_disk_ops_with(
        &[
            nativeview_edit::DiskOp::Create { path: a.clone(), text: "a\n".into() },
            nativeview_edit::DiskOp::Create { path: sub_b.clone(), text: "b\n".into() },
        ],
        &std::collections::HashMap::new(),
        |from, to| fs::rename(from, to),
        |from, to| {
            if to == sub_b.as_path() {
                Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "fail create sub_b"))
            } else {
                fs::hard_link(from, to)
            }
        },
        |path| fs::remove_file(path),
    )
    .unwrap_err();
    assert!(err2.to_string().contains("fail create sub_b"), "{err2}");
    assert!(!sub_dir.exists() && !card_dir.exists(), "nested rollback must remove both sub/ and card/");

    // Row 3: `z.rs` fails while nested `card/a.rs` and `card/sub/b.rs` remain staged -> strict
    // reverse cleanup removes `card/sub/` temp + dir before `card/` temp + dir.
    let z = app.dir.path().join("src/z.rs");
    let err3 = super::commit::commit_disk_ops_with(
        &[
            nativeview_edit::DiskOp::Create { path: z.clone(), text: "z\n".into() },
            nativeview_edit::DiskOp::Create { path: a.clone(), text: "a\n".into() },
            nativeview_edit::DiskOp::Create { path: sub_b.clone(), text: "b\n".into() },
        ],
        &std::collections::HashMap::new(),
        |from, to| fs::rename(from, to),
        |_, _| Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "fail create z")),
        |path| fs::remove_file(path),
    )
    .unwrap_err();
    assert!(err3.to_string().contains("fail create z"), "{err3}");
    assert!(!z.exists() && !sub_dir.exists() && !card_dir.exists(), "strict reverse cleanup must leave zero leaked dirs");
}

#[test]
fn editor_position_converts_rustc_display_column_to_character_column() {
    let app = App::new();
    let wide = "\t/*中文*/ fn target() {}\n";
    let wide_path = app.dir.path().join("src/wide.rs");
    fs::write(&wide_path, wide).unwrap();
    app.sources.lock().adopt_build([(&wide_path, &wide.to_owned())]);

    let target_off = wide.find("fn target").unwrap();
    // Prefix is `\t/*中文*/ ` -> 8 chars (char col 9), display width 4 + 2 + 4 + 3 = 13 (display col 14).
    let display_pos = nativeview_edit::Document::new(wide).position(target_off);
    assert_eq!(display_pos, (1, 14));

    let place = SourcePlace {
        file: "src/wide.rs".into(),
        line: display_pos.0,
        col: display_pos.1,
        code: None,
        value: None,
        now: None,
    };
    let editor_pos = app.sources.lock().editor_position(&place, &wide_path).unwrap();
    assert_eq!(editor_pos, (1, 9), "external editors expect 1-based Unicode character columns");
}
