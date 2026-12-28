//! End-to-end `SharedSources` tests for Slice 4D structural dispatch (`Insert`, `Remove`, `Move`,
//! `Wrap`, `Unwrap`, `ExtractComponent`), `focus_place`, `live_edits_since_build`, and
//! `ListComponents`.

use std::fs;
use std::path::PathBuf;

use crossbeam_channel::{Receiver, Sender, unbounded};
use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, SourceAnswer, SourceChange, SourceEdit, SourcePlace,
    SourcePlacement, SourceRequest,
};
use nativeview_style_live::Code;

use super::{SharedSources, Show, VerifyMode, request_awaits_build_verify};
use crate::dev::control::WatchTrigger;

const APP_RS: &str = r#"use nativeview_view::{component, view, View};

#[component]
pub fn Card(title: &'static str, #[prop(default)] compact: bool, children: AnyView) -> impl View {
    let _ = (title, compact);
    view! {
        Node(class: "p-4") {
            Text("First")
            Text("Second")
        }
    }
}

#[component]
fn LocalLeaf(label: &'static str) -> impl View {
    view! { Text(label) }
}

#[cfg(test)]
mod tests {
    #[component]
    fn IgnoredTestComp() -> impl View {
        view! { Node() {} }
    }
}
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    sources: SharedSources,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let app_rs = src.join("app.rs");
        fs::write(&app_rs, APP_RS).unwrap();
        let canon_app = fs::canonicalize(&app_rs).unwrap();
        let sources = SharedSources::new(&[dir.path().to_path_buf()]);
        sources
            .lock()
            .adopt_build([(&canon_app, &APP_RS.to_owned())]);
        let root = fs::canonicalize(dir.path()).unwrap();
        Self {
            _dir: dir,
            root,
            sources,
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn place_of(&self, needle: &str) -> SourcePlace {
        let text = self.text("src/app.rs");
        let off = text.find(needle).expect("needle in src/app.rs");
        let (line, col) = self
            .sources
            .lock()
            .project
            .document(&self.path("src/app.rs"))
            .unwrap()
            .position(off);
        SourcePlace {
            file: "src/app.rs".into(),
            line: 0,
            col: 0,
            now: Some((line, col)),
            ..SourcePlace::default()
        }
    }
}

fn mock_watch_loop() -> (Sender<WatchTrigger>, Receiver<Show>) {
    let (tx, rx) = unbounded();
    let (seen_tx, seen_rx) = unbounded();
    std::thread::spawn(move || {
        while let Ok(WatchTrigger::Show(show)) = rx.recv() {
            match &show {
                Show::Preview { reply, .. }
                | Show::EndPreview { reply }
                | Show::Saved { reply, .. } => {
                    let _ = reply.send(Ok(None));
                }
            }
            let _ = seen_tx.send(show);
        }
    });
    (tx, seen_rx)
}

fn serve_ok(
    sources: &SharedSources,
    req: SourceRequest,
    tx: &Sender<WatchTrigger>,
) -> SourceAnswer {
    match sources.serve(req, tx) {
        DevToolsResponse::Source(ans) => ans,
        other => panic!("expected SourceAnswer, got {other:?}"),
    }
}

#[test]
fn insert_wrap_unwrap_remove_and_undo_redo_with_focus_place() {
    let app = Fixture::new();
    let (tx, _seen) = mock_watch_loop();

    // 1. Insert a new Text element after Text("First"), verify focus_place, and chain an edit on it.
    let insert_req = SourceRequest::Edit(SourceEdit {
        place: app.place_of("Text(\"First\")"),
        change: SourceChange::Insert {
            placement: SourcePlacement::After,
            tag: "Text".into(),
            props: vec![("class".into(), "\"text-sm\"".into())],
            text: Some("Inserted".into()),
        },
        component: None,
    });
    assert!(!request_awaits_build_verify(&DevToolsRequest::Source(
        insert_req.clone()
    )));
    let ans = serve_ok(&app.sources, insert_req, &tx);
    assert_eq!(ans.saved.len(), 1);
    assert!(ans.can_undo);
    assert!(ans.needs_build.is_none());
    let focus = ans.focus_place.expect("Insert must return focus_place");
    assert_eq!(focus.file, "src/app.rs");
    assert!(focus.now.is_some());
    assert!(
        app.text("src/app.rs")
            .contains("Text(\"Inserted\", class: \"text-sm\")")
    );

    // Verify `live_edits_since_build` produces a Tier-1 `Code::Template` edit!
    let live = app
        .sources
        .lock()
        .live_edits_since_build(&app.path("src/app.rs"), &app.text("src/app.rs"))
        .expect("structural Insert must be Tier-1 LiveTemplate-eligible");
    assert!(
        live.iter().any(|e| matches!(e.code, Code::Template(_))),
        "expected Code::Template, got {live:?}"
    );

    // 2. Wrap the newly inserted element directly using `focus_place`!
    let wrap_ans = serve_ok(
        &app.sources,
        SourceRequest::Edit(SourceEdit {
            place: focus,
            change: SourceChange::Wrap {
                tag: "Node".into(),
                props: vec![
                    ("class".into(), "\"p-2\"".into()),
                    ("test_id".into(), "\"wrapped\"".into()),
                ],
            },
            component: None,
        }),
        &tx,
    );
    let wrap_focus = wrap_ans.focus_place.expect("Wrap must return focus_place");
    assert!(
        app.text("src/app.rs")
            .contains("Node(class: \"p-2\", test_id: \"wrapped\")")
    );

    // 3. Unwrap with force=false refuses because wrapper carries props; force=true succeeds!
    let err = app.sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: wrap_focus.clone(),
            change: SourceChange::Unwrap { force: false },
            component: None,
        }),
        &tx,
    );
    assert!(
        matches!(err, DevToolsResponse::Error { code: 400, .. }),
        "{err:?}"
    );

    let unwrap_ans = serve_ok(
        &app.sources,
        SourceRequest::Edit(SourceEdit {
            place: wrap_focus,
            change: SourceChange::Unwrap { force: true },
            component: None,
        }),
        &tx,
    );
    let unwrap_focus = unwrap_ans
        .focus_place
        .expect("Unwrap must return focus_place");
    assert!(!app.text("src/app.rs").contains("test_id: \"wrapped\""));

    // 4. Remove using `unwrap_focus`.
    let rem_ans = serve_ok(
        &app.sources,
        SourceRequest::Edit(SourceEdit {
            place: unwrap_focus,
            change: SourceChange::Remove,
            component: None,
        }),
        &tx,
    );
    assert!(rem_ans.can_undo);
    assert!(!app.text("src/app.rs").contains("Inserted"));

    // 5. Undo all 4 steps cleanly back to exact original text.
    for _ in 0..4 {
        serve_ok(&app.sources, SourceRequest::Undo, &tx);
    }
    assert_eq!(app.text("src/app.rs"), APP_RS);

    // 6. Redo brings back Inserted.
    serve_ok(&app.sources, SourceRequest::Redo, &tx);
    assert!(app.text("src/app.rs").contains("Inserted"));
}

#[test]
fn move_tracks_duplicate_siblings_for_live_template_and_refuses_cross_file() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let dup_src = r#"use nativeview_view::{view, View};

fn dup() -> impl View {
    view! {
        Node(class: "flex") {
            Text("Same")
            Text("Same")
        }
    }
}
"#;
    let a = src.join("a.rs");
    let b = src.join("b.rs");
    fs::write(&a, dup_src).unwrap();
    fs::write(&b, dup_src).unwrap();
    let ca = fs::canonicalize(&a).unwrap();
    let cb = fs::canonicalize(&b).unwrap();
    let sources = SharedSources::new(&[dir.path().to_path_buf()]);
    sources
        .lock()
        .adopt_build([(&ca, &dup_src.to_owned()), (&cb, &dup_src.to_owned())]);

    let (tx, _seen) = mock_watch_loop();
    let first_off = dup_src.find("Text(\"Same\")").unwrap();
    let second_off = dup_src[first_off + 1..].find("Text(\"Same\")").unwrap() + first_off + 1;
    let (l1, c1) = sources
        .lock()
        .project
        .document(&ca)
        .unwrap()
        .position(first_off);
    let (l2, c2) = sources
        .lock()
        .project
        .document(&ca)
        .unwrap()
        .position(second_off);

    // Swap duplicate siblings via Move(After): `Document::live_edits_since` uses tracked ElementIds!
    let ans = serve_ok(
        &sources,
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/a.rs".into(),
                now: Some((l1, c1)),
                ..SourcePlace::default()
            },
            change: SourceChange::Move {
                target: SourcePlace {
                    file: "src/a.rs".into(),
                    now: Some((l2, c2)),
                    ..SourcePlace::default()
                },
                placement: SourcePlacement::After,
            },
            component: None,
        }),
        &tx,
    );
    assert!(ans.focus_place.is_some());
    let after = fs::read_to_string(&ca).unwrap();
    let edits = sources
        .lock()
        .live_edits_since_build(&ca, &after)
        .expect("duplicate-sibling move must produce live template");
    assert!(
        edits.iter().any(|e| matches!(e.code, Code::Template(_))),
        "tracked ElementMap must detect duplicate-sibling reorder: {edits:?}"
    );

    // Cross-file Move is refused cleanly.
    let err = sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "src/a.rs".into(),
                now: Some((l1, c1)),
                ..SourcePlace::default()
            },
            change: SourceChange::Move {
                target: SourcePlace {
                    file: "src/b.rs".into(),
                    now: Some((l2, c2)),
                    ..SourcePlace::default()
                },
                placement: SourcePlacement::After,
            },
            component: None,
        }),
        &tx,
    );
    match err {
        DevToolsResponse::Error { code, message } => {
            assert_eq!(code, 400);
            assert!(message.contains("across different files"), "{message}");
        }
        other => panic!("expected cross-file move refusal, got {other:?}"),
    }
}

#[test]
fn extract_component_awaits_tier2_and_structural_preview_and_library_refusal() {
    let app = Fixture::new();
    let (tx, seen) = mock_watch_loop();

    let extract_req = SourceRequest::Edit(SourceEdit {
        place: app.place_of("Text(\"First\")"),
        change: SourceChange::ExtractComponent {
            name: "FirstLabel".into(),
        },
        component: None,
    });
    assert!(request_awaits_build_verify(&DevToolsRequest::Source(
        extract_req.clone()
    )));

    // Previewing ExtractComponent is cleanly refused.
    let preview_err = app.sources.serve(
        SourceRequest::Preview(SourceEdit {
            place: app.place_of("Text(\"First\")"),
            change: SourceChange::ExtractComponent {
                name: "FirstLabel".into(),
            },
            component: None,
        }),
        &tx,
    );
    assert!(matches!(
        preview_err,
        DevToolsResponse::Error { code: 400, .. }
    ));

    // Previewing Insert works without touching disk.
    let preview_ok = serve_ok(
        &app.sources,
        SourceRequest::Preview(SourceEdit {
            place: app.place_of("Text(\"First\")"),
            change: SourceChange::Insert {
                placement: SourcePlacement::Before,
                tag: "Text".into(),
                props: vec![],
                text: Some("Ghost".into()),
            },
            component: None,
        }),
        &tx,
    );
    assert!(preview_ok.saved.is_empty());
    assert!(!app.text("src/app.rs").contains("Ghost"));
    let _ = seen.recv().unwrap();

    // Executing ExtractComponent writes the new component and returns Tier2Sync StepId + focus_place.
    let ans = serve_ok(&app.sources, extract_req, &tx);
    assert!(ans.focus_place.is_some());
    assert!(app.text("src/app.rs").contains("fn FirstLabel"));
    match seen.recv().unwrap() {
        Show::Saved {
            verify: VerifyMode::Tier2Sync(_, label),
            ..
        } => assert!(label.contains("FirstLabel"), "{label}"),
        other => panic!("expected Show::Saved with VerifyMode::Tier2Sync, got {other:?}"),
    }

    // Structural edits targeting nativeview-ui library files are refused cleanly.
    let lib_err = app.sources.serve(
        SourceRequest::Edit(SourceEdit {
            place: SourcePlace {
                file: "packages/framework/ui/src/components/inputs/actions/button.rs".into(),
                line: 40,
                col: 1,
                ..SourcePlace::default()
            },
            change: SourceChange::Remove,
            component: None,
        }),
        &tx,
    );
    match lib_err {
        DevToolsResponse::Error { code, message } => {
            assert_eq!(code, 400);
            assert!(message.contains("nativeview-ui"), "{message}");
        }
        other => panic!("expected library structural refusal, got {other:?}"),
    }
}

#[test]
fn list_components_returns_primitives_project_and_library_catalog() {
    let app = Fixture::new();
    let (tx, _seen) = mock_watch_loop();

    let ans = serve_ok(&app.sources, SourceRequest::ListComponents, &tx);
    assert!(!ans.components.is_empty());

    // 1. Built-in primitives.
    let node = ans
        .components
        .iter()
        .find(|c| c.source == "primitive" && c.name == "Node")
        .expect("Node primitive");
    assert!(node.accepts_children);
    assert!(node.file.is_none());

    let text = ans
        .components
        .iter()
        .find(|c| c.source == "primitive" && c.name == "Text")
        .expect("Text primitive");
    assert!(!text.accepts_children);
    assert!(text.props.iter().any(|p| p.name == "text" && p.required));

    // 2. Project components (Card + LocalLeaf, excluding #[cfg(test)] IgnoredTestComp).
    let card = ans
        .components
        .iter()
        .find(|c| c.source == "project" && c.name == "Card")
        .expect("project Card");
    assert!(card.accepts_children);
    assert!(card.file.as_deref().unwrap().ends_with("src/app.rs"));
    assert!(card.props.iter().any(|p| p.name == "title" && p.required));
    assert!(
        card.props
            .iter()
            .any(|p| p.name == "compact" && !p.required)
    );
    assert!(
        !card.props.iter().any(|p| p.name == "children"),
        "children is represented by accepts_children"
    );

    let leaf = ans
        .components
        .iter()
        .find(|c| c.source == "project" && c.name == "LocalLeaf")
        .expect("project LocalLeaf");
    assert!(!leaf.accepts_children);

    assert!(
        !ans.components.iter().any(|c| c.name == "IgnoredTestComp"),
        "#[cfg(test)] components must be excluded from catalog"
    );

    // 3. `nativeview-ui` library components extracted from COMPONENT_SOURCES.
    let button = ans
        .components
        .iter()
        .find(|c| c.source == "library" && c.name == "Button")
        .expect("library Button");
    assert!(button.props.iter().any(|p| p.name == "label"));
    assert!(
        button
            .file
            .as_deref()
            .unwrap()
            .contains("nativeview-ui/src/components/")
    );

    let ui_card = ans
        .components
        .iter()
        .find(|c| c.source == "library" && c.name == "Card")
        .expect("library Card");
    assert!(ui_card.accepts_children);
    assert!(
        ans.components
            .iter()
            .any(|c| c.source == "library" && c.name == "Checkbox")
    );
    assert!(
        ans.components
            .iter()
            .any(|c| c.source == "library" && c.name == "Switch")
    );
}

#[test]
fn every_library_component_in_catalog_resolves_auto_import() {
    let app = Fixture::new();
    let catalog = app.sources.lock().list_components();
    let library_names: Vec<String> = catalog
        .into_iter()
        .filter(|c| c.source == "library")
        .map(|c| c.name)
        .collect();
    assert!(!library_names.is_empty());

    let host_src = r#"use nativeview_view::{view, View};

fn demo() -> impl View {
    view! {
        Node() {
            Text("Anchor")
        }
    }
}
"#;
    let anchor = host_src.find("Text(\"Anchor\")").unwrap();
    let mut missing = Vec::new();
    for name in &library_names {
        let edit = nativeview_edit::plan_insert(
            host_src,
            anchor,
            nativeview_edit::Placement::After,
            name,
            &[],
            None,
        )
        .unwrap_or_else(|e| panic!("plan_insert failed for library component `{name}`: {e}"));
        let patched = edit.patch.apply(host_src);
        let expected_import = format!("use nativeview_ui::{name};");
        if !patched.contains(&expected_import) {
            missing.push(name.clone());
        }
    }
    assert!(
        missing.is_empty(),
        "every library component in list_components() must resolve an auto-import in KNOWN_UI_COMPONENTS; missing: {missing:?}"
    );
}

#[test]
fn catalog_handles_compound_cfg_test_not_test_and_const_generic_braces() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let code = r#"use nativeview_view::{component, view, View};

#[cfg(all(test, unix))]
#[component]
fn SkippedAllTest() -> impl View {
    view! { Node() {} }
}

#[cfg(any(test, debug_assertions))]
#[component]
fn SkippedAnyTest() -> impl View {
    view! { Node() {} }
}

#[cfg(not(test))]
#[component]
pub fn KeptNotTest() -> impl View {
    view! { Node() {} }
}

#[cfg(feature = "test")]
#[component]
pub fn KeptFeatureTest() -> impl View {
    view! { Node() {} }
}

#[component]
pub fn ConstGeneric<const N: usize = { 1 }>() -> impl View {
    view! { Node() {} }
}

#[component]
pub fn AfterConstGeneric() -> impl View {
    view! { Node() {} }
}
"#;
    let f = src.join("app.rs");
    fs::write(&f, code).unwrap();
    let canon = fs::canonicalize(&f).unwrap();
    let sources = SharedSources::new(&[dir.path().to_path_buf()]);
    sources.lock().adopt_build([(&canon, &code.to_owned())]);

    let names: Vec<String> = sources
        .lock()
        .list_components()
        .into_iter()
        .filter(|c| c.source == "project")
        .map(|c| c.name)
        .collect();
    assert!(!names.contains(&"SkippedAllTest".to_owned()), "{names:?}");
    assert!(!names.contains(&"SkippedAnyTest".to_owned()), "{names:?}");
    assert!(names.contains(&"KeptNotTest".to_owned()), "{names:?}");
    assert!(names.contains(&"KeptFeatureTest".to_owned()), "{names:?}");
    assert!(names.contains(&"ConstGeneric".to_owned()), "{names:?}");
    assert!(names.contains(&"AfterConstGeneric".to_owned()), "{names:?}");
}

#[test]
fn structural_preview_duplicate_sibling_move_preserves_live_template_identity() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let dup_src = r#"use nativeview_view::{view, View};

fn dup() -> impl View {
    view! {
        Node(class: "flex") {
            Text("Same")
            Text("Same")
        }
    }
}
"#;
    let a = src.join("a.rs");
    fs::write(&a, dup_src).unwrap();
    let ca = fs::canonicalize(&a).unwrap();
    let sources = SharedSources::new(&[dir.path().to_path_buf()]);
    sources.lock().adopt_build([(&ca, &dup_src.to_owned())]);

    let first_off = dup_src.find("Text(\"Same\")").unwrap();
    let second_off = dup_src[first_off + 1..].find("Text(\"Same\")").unwrap() + first_off + 1;
    let (l1, c1) = sources
        .lock()
        .project
        .document(&ca)
        .unwrap()
        .position(first_off);
    let (l2, c2) = sources
        .lock()
        .project
        .document(&ca)
        .unwrap()
        .position(second_off);

    let plan = sources
        .lock()
        .preview(&SourceEdit {
            place: SourcePlace {
                file: "src/a.rs".into(),
                now: Some((l1, c1)),
                ..SourcePlace::default()
            },
            change: SourceChange::Move {
                target: SourcePlace {
                    file: "src/a.rs".into(),
                    now: Some((l2, c2)),
                    ..SourcePlace::default()
                },
                placement: SourcePlacement::After,
            },
            component: None,
        })
        .expect("structural preview should succeed");
    let live_edits = plan
        .live_edits
        .expect("structural preview must precompute tracked live edits")
        .expect("duplicate-sibling move preview must be Tier-1 eligible");
    assert!(
        live_edits
            .iter()
            .any(|e| matches!(e.code, Code::Template(_))),
        "preview of duplicate-sibling move must emit Code::Template with tracked ElementId: {live_edits:?}"
    );
}

#[test]
fn list_components_excludes_watched_sdk_files_outside_app_root() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("my-app");
    let sdk_dir = tmp.path().join("sdk-ui");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::create_dir_all(sdk_dir.join("src")).unwrap();

    let app_src = "#[component]\npub fn MyAppWidget() -> impl View { view! { Node {} } }\n";
    let sdk_src = "#[component]\npub fn Badge(label: String) -> impl View { view! { Node {} } }\n";
    let app_file = app_dir.join("src/lib.rs");
    let sdk_file = sdk_dir.join("src/badge.rs");
    fs::write(&app_file, app_src).unwrap();
    fs::write(&sdk_file, sdk_src).unwrap();
    let capp = fs::canonicalize(&app_file).unwrap();
    let csdk = fs::canonicalize(&sdk_file).unwrap();

    let sources = SharedSources::with_library_roots_and_app(
        &[app_dir.clone(), sdk_dir.clone()],
        &[],
        Some(app_dir.clone()),
    );
    sources
        .lock()
        .adopt_build([(&capp, &app_src.to_owned()), (&csdk, &sdk_src.to_owned())]);

    let (tx, _seen) = mock_watch_loop();
    let ans = serve_ok(&sources, SourceRequest::ListComponents, &tx);

    let project_names: Vec<_> = ans
        .components
        .iter()
        .filter(|c| c.source == "project")
        .map(|c| (c.name.as_str(), c.file.as_deref()))
        .collect();
    assert_eq!(project_names, vec![("MyAppWidget", Some("src/lib.rs"))]);
    assert!(
        ans.components
            .iter()
            .any(|c| c.source == "library" && c.name == "Badge"),
        "library Badge must remain listed once under library"
    );
}
