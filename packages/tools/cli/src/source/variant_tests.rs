//! End-to-end tests for `SourceChange::AddVariant` through `SharedSources`.

use std::fs;
use std::path::PathBuf;

use crossbeam_channel::{Receiver, Sender, unbounded};
use nativeview_engine::devtools::{
    DevToolsResponse, SourceChange, SourceEdit, SourcePlace, SourceRequest,
};

use super::{SharedSources, Show};
use crate::dev::control::WatchTrigger;

fn mock_watch_loop() -> (Sender<WatchTrigger>, Receiver<Vec<PathBuf>>) {
    let (triggers, incoming) = unbounded();
    let (saved_tx, saved_rx) = unbounded();
    std::thread::spawn(move || {
        while let Ok(WatchTrigger::Show(show)) = incoming.recv() {
            match show {
                Show::Preview { reply, .. } | Show::EndPreview { reply } => {
                    let _ = reply.send(Ok(None));
                }
                Show::Saved { paths, reply, .. } => {
                    let _ = saved_tx.send(paths);
                    let _ = reply.send(Ok(None));
                }
            }
        }
    });
    (triggers, saved_rx)
}

#[test]
fn add_variant_via_source_request_updates_definition_call_site_imports_and_undoes_atomically() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"app\"\n[workspace]\n",
    )
    .unwrap();
    let card_src = r#"use nativeview_style::TypedStyle;
use nativeview_view::{component, view, View};

#[component]
pub fn Card(title: String) -> impl View {
    let extra = TypedStyle::new().gap(4.0);
    view! { Node(class: "p-4 bg-card", style: extra) { Text(title, class: "text-sm") } }
}
"#;
    let page_src = r#"use crate::card::Card;

fn page() -> impl View {
    Card::new("Plans".into())
}
"#;
    fs::write(dir.path().join("src/card.rs"), card_src).unwrap();
    fs::write(dir.path().join("src/page.rs"), page_src).unwrap();
    let sources = SharedSources::new(&[dir.path().join("src")]);
    let card_p = dir.path().join("src/card.rs").canonicalize().unwrap();
    let page_p = dir.path().join("src/page.rs").canonicalize().unwrap();
    sources.lock().adopt_build([
        (&card_p, &card_src.to_owned()),
        (&page_p, &page_src.to_owned()),
    ]);

    let (triggers, saved_rx) = mock_watch_loop();
    // Pass only the call site (as CLI `--new-variant` / MCP `new_variant` do).
    let edit = SourceEdit {
        place: SourcePlace {
            file: "src/page.rs".into(),
            line: 0,
            col: 0,
            now: Some((4, 5)),
            ..SourcePlace::default()
        },
        change: SourceChange::AddVariant {
            name: "Compact".into(),
        },
        component: None,
    };
    let DevToolsResponse::Source(answer) = sources.serve(SourceRequest::edit(edit), &triggers)
    else {
        panic!("expected Source answer");
    };
    assert_eq!(
        answer.saved.len(),
        2,
        "both card.rs and page.rs saved atomically"
    );
    assert!(answer.can_undo);
    assert!(
        !answer.shared.is_empty(),
        "shared TypedStyle reported: {:?}",
        answer.shared
    );
    assert_eq!(saved_rx.recv().unwrap().len(), 2);

    let card_after = fs::read_to_string(&card_p).unwrap();
    let page_after = fs::read_to_string(&page_p).unwrap();
    assert!(card_after.contains("pub struct CardRecipe"), "{card_after}");
    assert!(card_after.contains("Compact =>"), "{card_after}");
    assert!(
        page_after.contains("use crate::card::{Card, CardVariant};"),
        "{page_after}"
    );
    assert!(
        page_after.contains(".variant(CardVariant::Compact)"),
        "{page_after}"
    );

    // Single undo restores both files byte-for-byte!
    let DevToolsResponse::Source(undone) = sources.serve(SourceRequest::Undo, &triggers) else {
        panic!("expected undo answer");
    };
    assert_eq!(undone.saved.len(), 2);
    assert_eq!(fs::read_to_string(&card_p).unwrap(), card_src);
    assert_eq!(fs::read_to_string(&page_p).unwrap(), page_src);
}

#[test]
fn h2_client_timeout_scales_for_add_variant_and_server_timeout_returns_504_never_success() {
    use nativeview_engine::devtools::DevToolsRequest;
    use std::time::Duration;

    let add_req = DevToolsRequest::Source(SourceRequest::edit(SourceEdit {
        place: SourcePlace::default(),
        change: SourceChange::AddVariant {
            name: "Compact".into(),
        },
        component: None,
    }));
    let read_req = DevToolsRequest::Source(SourceRequest::Read(Vec::new()));
    assert!(
        super::effective_request_timeout_ms(&add_req, 5_000)
            > super::serve::BUILD_VERIFY_WITHIN.as_millis() as u64,
        "client timeout for AddVariant must exceed server build verification wait"
    );
    assert_eq!(super::effective_request_timeout_ms(&read_req, 5_000), 5_000);

    // Server timeout on a verified build MUST return `Error { code: 504 }` (never false success).
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"app\"\n[workspace]\n",
    )
    .unwrap();
    let card_src = "#[component]\npub fn Card() -> impl View { view! { Node(class: \"p-4\") } }\n";
    fs::write(dir.path().join("src/card.rs"), card_src).unwrap();
    let sources = SharedSources::new(&[dir.path().join("src")]);
    let card_p = dir.path().join("src/card.rs").canonicalize().unwrap();
    sources
        .lock()
        .adopt_build([(&card_p, &card_src.to_owned())]);

    // Channel whose receiver is held alive without ever replying (simulates build exceeding wait).
    let (triggers, _hold_rx) = unbounded::<WatchTrigger>();
    let started = sources.start(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: "src/card.rs".into(),
                line: 0,
                col: 0,
                now: Some((2, 8)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Compact".into(),
            },
            component: None,
        }),
        &triggers,
    );
    match started.finish_within(Duration::from_millis(25)) {
        DevToolsResponse::Error { code, message } => {
            assert_eq!(code, 504);
            assert!(message.contains("timed out"), "{message}");
        }
        other => panic!("verified build timeout must return 504 error, got {other:?}"),
    }
}

#[test]
fn h7_refuses_unknown_or_aliased_external_component_instead_of_deriving_on_enclosing_page() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"app\"\n[workspace]\n",
    )
    .unwrap();
    let page_src = r#"use other_ui::FancyButton;
use nativeview_view::{component, view, View};

#[component]
pub fn SettingsPage() -> impl View {
    view! {
        Node(class: "p-6") {
            FancyButton("Save")
        }
    }
}
"#;
    fs::write(dir.path().join("src/page.rs"), page_src).unwrap();
    let sources = SharedSources::new(&[dir.path().join("src")]);
    let page_p = dir.path().join("src/page.rs").canonicalize().unwrap();
    sources
        .lock()
        .adopt_build([(&page_p, &page_src.to_owned())]);

    let (triggers, _) = mock_watch_loop();
    let edit = SourceEdit {
        place: SourcePlace {
            file: "src/page.rs".into(),
            line: 0,
            col: 0,
            now: Some((8, 13)), // `FancyButton("Save")` inside `SettingsPage`
            ..SourcePlace::default()
        },
        change: SourceChange::AddVariant {
            name: "Compact".into(),
        },
        component: None,
    };
    let resp = sources.serve(SourceRequest::edit(edit), &triggers);
    match resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(message.contains("FancyButton"), "{message}");
            assert!(message.contains("not defined in this app"), "{message}");
        }
        other => panic!(
            "must refuse external FancyButton instead of deriving on SettingsPage, got {other:?}"
        ),
    }
    assert_eq!(fs::read_to_string(&page_p).unwrap(), page_src);
}

#[test]
fn m8_and_m10_stale_call_site_errors_propagate_and_shared_styles_target_innermost_recipe_component()
{
    use nativeview_engine::devtools::SourceQuestion;

    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"app\"\n[workspace]\n",
    )
    .unwrap();
    let src = r#"use nativeview_style::{recipe, TypedStyle};
use nativeview_view::{component, view, View};

recipe! {
    struct OtherRecipe {
        slots: { root },
        base: { root: "p-1" },
    }
}

#[component]
pub fn PlainComp() -> impl View {
    let s = TypedStyle::new().gap(4.0);
    view! { Node(class: "p-4", style: s) }
}

#[component]
pub fn OuterWithRecipe() -> impl View {
    let outer_s = TypedStyle::new().gap(8.0);
    let look = OtherRecipeProps::default();
    view! { Node(class: OtherRecipe.root(look), style: outer_s) { PlainComp() } }
}
"#;
    fs::write(dir.path().join("src/ui.rs"), src).unwrap();
    let sources = SharedSources::new(&[dir.path().join("src")]);
    let p = dir.path().join("src/ui.rs").canonicalize().unwrap();
    sources.lock().adopt_build([(&p, &src.to_owned())]);

    // M8: stale `code` on call site must be refused with "changed in the meantime", not silently ignored!
    let (triggers, _) = mock_watch_loop();
    let stale_edit = SourceEdit {
        place: SourcePlace {
            file: "src/ui.rs".into(),
            line: 21,
            col: 67,
            code: Some("DifferentComp()".into()),
            ..SourcePlace::default()
        },
        change: SourceChange::AddVariant {
            name: "Compact".into(),
        },
        component: Some(SourcePlace {
            file: "src/ui.rs".into(),
            line: 12,
            col: 8,
            ..SourcePlace::default()
        }),
    };
    let resp = sources.serve(SourceRequest::edit(stale_edit), &triggers);
    match resp {
        DevToolsResponse::Error { message, .. } => {
            assert!(message.contains("changed in the meantime"), "{message}");
        }
        other => panic!("stale call site must error, got {other:?}"),
    }

    // M10: `asked` lists outer (`OuterWithRecipe`, uses `OtherRecipe`) first and innermost
    // (`PlainComp`, NO recipe — even though `OtherRecipe` exists in the same file!) last.
    // `shared_styles_for` MUST match the innermost component (last) AND return EMPTY because
    // `PlainComp` itself does not use a `recipe!`!
    let asked = vec![
        SourceQuestion {
            place: SourcePlace {
                file: "src/ui.rs".into(),
                line: 21,
                col: 13,
                ..SourcePlace::default()
            },
            input: None,
            component: Some(SourcePlace {
                file: "src/ui.rs".into(),
                line: 18,
                col: 8,
                ..SourcePlace::default()
            }),
        },
        SourceQuestion {
            place: SourcePlace {
                file: "src/ui.rs".into(),
                line: 14,
                col: 13,
                ..SourcePlace::default()
            },
            input: None,
            component: Some(SourcePlace {
                file: "src/ui.rs".into(),
                line: 12,
                col: 8,
                ..SourcePlace::default()
            }),
        },
    ];
    assert!(
        sources.lock().shared_styles_for(&asked).is_empty(),
        "PlainComp does not use a recipe!, so shared_styles_for must be empty"
    );

    // When innermost IS `OuterWithRecipe` (which DOES use `OtherRecipe`), `shared_styles_for`
    // returns both the `TypedStyle::new()` builder and the `style: outer_s` binding!
    let asked_outer = vec![asked[0].clone()];
    let outer_shared = sources.lock().shared_styles_for(&asked_outer);
    assert_eq!(
        outer_shared.len(),
        2,
        "expected TypedStyle builder + style arg: {outer_shared:?}"
    );
}

#[test]
fn low_app_component_with_builtin_name_is_targeted_before_builtin_tags() {
    let dir = tempfile::tempdir().unwrap();
    let src_dir = dir.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"app\"\n[workspace]\n",
    )
    .unwrap();
    let img_path = src_dir.join("image.rs");
    let page_path = src_dir.join("page.rs");
    let img_src = "use nativeview_style::StyleSpec;\nuse nativeview_view::{component, view, View};\n\n#[component]\npub fn Image(src: &'static str) -> impl View {\n    view! { Node(class: \"rounded-md\") { Text(src) } }\n}\n";
    let page_src = "use crate::image::Image;\n\n#[component]\nfn Page() -> impl View {\n    view! { Node(class: \"p-6\") { Image(src: \"hero.png\") } }\n}\n";
    fs::write(&img_path, img_src).unwrap();
    fs::write(&page_path, page_src).unwrap();

    let sources = SharedSources::new(std::slice::from_ref(&src_dir));
    let img_p = img_path.canonicalize().unwrap();
    let page_p = page_path.canonicalize().unwrap();
    sources.lock().adopt_build([
        (&img_p, &img_src.to_owned()),
        (&page_p, &page_src.to_owned()),
    ]);
    let (triggers, _saved_rx) = mock_watch_loop();

    let use_col = page_src.lines().nth(4).unwrap().find("Image(").unwrap() as u32 + 1;
    let resp = sources.serve(
        SourceRequest::edit(SourceEdit {
            place: SourcePlace {
                file: "src/page.rs".into(),
                line: 0,
                col: 0,
                now: Some((5, use_col)),
                ..SourcePlace::default()
            },
            change: SourceChange::AddVariant {
                name: "Hero".into(),
            },
            component: None,
        }),
        &triggers,
    );
    assert!(
        matches!(resp, DevToolsResponse::Source(ref a) if !a.saved.is_empty()),
        "{resp:?}"
    );
    let updated_img = fs::read_to_string(&img_path).unwrap();
    let updated_page = fs::read_to_string(&page_path).unwrap();
    assert!(updated_img.contains("struct ImageRecipe"), "{updated_img}");
    assert!(
        updated_page.contains("ImageVariant::Hero"),
        "{updated_page}"
    );
    assert!(
        !updated_page.contains("PageRecipe"),
        "must not fall through to Page:\n{updated_page}"
    );
}

#[test]
fn source_request_component_returns_structured_metadata_by_name_and_place() {
    use nativeview_engine::devtools::ComponentQuery;

    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("src");
    fs::create_dir_all(&app_dir).unwrap();
    let card_path = app_dir.join("card.rs");
    let page_path = app_dir.join("page.rs");

    let card_src = r#"recipe! {
    pub struct StatCardRecipe {
        slots: { root, title },
        base: { root: "flex-col", title: "text-sm" },
        variants: {
            variant: {
                Default => { root: "p-4" },
                Compact => { root: "p-2" },
            },
        },
        default_variants: { variant: Default },
    }
}

#[component]
pub fn StatCard(
    title: TextProp,
    #[prop(default = StatCardVariant::Default)] variant: StatCardVariant,
) -> impl View {
    let look = StatCardRecipeProps { variant };
    view! {
        Node(class: StatCardRecipe.root(look), style: TypedStyle::new().gap(4.0)) {
            Text(title, class: StatCardRecipe.title(look))
        }
    }
}
"#;
    let page_src = r#"pub fn overview() -> impl View {
    view! {
        StatCard(title: "MRR", variant: StatCardVariant::Compact)
    }
}
"#;
    fs::write(&card_path, card_src).unwrap();
    fs::write(&page_path, page_src).unwrap();

    let sources = SharedSources::new(&[tmp.path().to_path_buf()]);
    let mut files = std::collections::BTreeMap::new();
    files.insert(card_path.clone(), card_src.to_owned());
    files.insert(page_path.clone(), page_src.to_owned());
    sources.lock().adopt_build(&files);

    let (triggers, _rx) = crossbeam_channel::unbounded();
    let resp = sources.serve(
        SourceRequest::Component(ComponentQuery::Name("StatCard".into())),
        &triggers,
    );
    let DevToolsResponse::Component(info) = resp else {
        panic!("expected DevToolsResponse::Component, got {resp:?}");
    };
    assert_eq!(info.name, "StatCard");
    assert_eq!(info.props.len(), 2);
    assert!(info.props[0].required);
    assert!(!info.props[1].required);
    let recipe = info.recipe.as_ref().expect("recipe");
    assert_eq!(recipe.name, "StatCardRecipe");
    assert_eq!(recipe.slots, vec!["root", "title"]);
    assert_eq!(recipe.axes[0].cases, vec!["Default", "Compact"]);
    assert_eq!(info.uses.len(), 1);
    assert_eq!(info.uses[0].args.len(), 2);
    assert_eq!(info.shared.len(), 1);

    // Verify `for nativeview_ui::recipes::ButtonRecipe` resolves directly from
    // `nativeview_ui::source::RECIPE_FILES` (including `spinner`, `skin`, `terminal`, zero hand-copied table!).
    let btn_path = app_dir.join("pill_button.rs");
    let btn_src = r#"recipe! {
    pub struct PillButtonRecipe for nativeview_ui::recipes::ButtonRecipe {
        base: { root: "rounded-full" },
    }
}

#[component]
pub fn PillButton() -> impl View {
    let look = PillButtonRecipeProps::default();
    view! { Node(class: PillButtonRecipe.root(look)) }
}
"#;
    fs::write(&btn_path, btn_src).unwrap();
    files.insert(btn_path, btn_src.to_owned());
    sources.lock().adopt_build(&files);

    let resp_btn = sources.serve(
        SourceRequest::Component(ComponentQuery::Name("PillButton".into())),
        &triggers,
    );
    let DevToolsResponse::Component(btn_info) = resp_btn else {
        panic!("expected Component response, got {resp_btn:?}");
    };
    let btn_rec = btn_info.recipe.expect("PillButtonRecipe");
    assert!(
        btn_rec.slots.contains(&"spinner".to_owned()),
        "missing spinner slot: {:?}",
        btn_rec.slots
    );
    assert!(
        btn_rec.axes.iter().any(|a| a.name == "skin"),
        "missing skin axis: {:?}",
        btn_rec.axes
    );
    assert!(
        btn_rec.axes.iter().any(|a| a.name == "terminal"),
        "missing terminal axis: {:?}",
        btn_rec.axes
    );
}
