use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn check_reports_locations_and_fixes_only_validated_typos() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::create_dir(app.join("src")).unwrap();
    fs::write(
        app.join("Cargo.toml"),
        "[package.metadata.nativeview]\ntargets = [\"ios\"]\n",
    )
    .unwrap();
    let path = app.join("src/lib.rs");
    let source = r##"use web_sys::Window;
view!{ IconButton(icon: "pencil", class: "hovre:flex web:hidden") }
view! { Text("Label", style: TypedStyle::new().height_px(44.)) }
tw!(r#"dark:item-center"#);
recipe!{ struct R {base:{root:"bg-primry/80"}} }
"##;
    fs::write(&path, source).unwrap();
    let run = |fix: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_nv"));
        cmd.current_dir(app).args(["check", "--format", "json"]);
        if fix {
            cmd.arg("--fix");
        }
        let result = cmd.output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Vec<Value>>(&result.stdout).unwrap()
    };
    let before = run(false);
    assert_eq!(before.len(), 7, "{before:?}");
    assert_eq!(before[0]["line"], 1);
    assert_eq!(before[0]["col"], 5);
    assert_eq!(before[0]["code"], "host-api");
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    let remaining = run(true);
    assert_eq!(remaining.len(), 4, "{remaining:?}");
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        source
            .replace("hovre:", "hover:")
            .replace("item-center", "items-center")
            .replace("primry", "primary")
    );
    assert_eq!(remaining, run(true));
}

#[test]
fn labels_and_guarded_calls_do_not_trigger_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.rs");
    fs::write(
        &file,
        r#"
        #[cfg(target_arch="wasm32")]
        use web_sys::Window;
        view! { IconButton(label: "Save", icon: "save", class:"ios:flex") }
        view! { Button { Icon(name:"save") Text("Save") } }
        // tw!("flec")
    "#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args(["check", "--format", "json", "--target", "ios"])
        .arg(file)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "[]");
}

#[cfg(unix)]
#[test]
fn verify_validates_complete_matrix_and_forwards_failures() {
    use nativeview_test_driver::verify::matrix;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let runner = dir.path().join("route runner");
    let run = |reports: &[Value], route: &str| {
        let json = serde_json::to_string(reports).unwrap();
        fs::write(&runner, format!("#!/bin/sh\nprintf '%s' '{json}'\n")).unwrap();
        fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
        Command::new(env!("CARGO_BIN_EXE_nv"))
            .args(["verify", "--route", route, "--json", "--runner"])
            .arg(&runner)
            .output()
            .unwrap()
    };
    let mut reports=matrix().map(|(width,dark,text_percent)|serde_json::json!({
        "width":width,"dark":dark,"text_percent":text_percent,"route":"/","issues":[],"focus_order":[],"max_shift_px":0.0,"max_response_ms":0
    })).collect::<Vec<_>>();
    assert_eq!(run(&[], "/").status.code(), Some(2));
    assert_eq!(run(&reports[1..], "/").status.code(), Some(2));
    assert_eq!(run(&reports, "/unknown").status.code(), Some(2));
    assert!(run(&reports, "/").status.success());
    reports[0]["issues"] =
        serde_json::json!([{"code":"LOW_CONTRAST","node":1,"message":"contrast"}]);
    let out = run(&reports, "/");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Vec<Value>>(&out.stdout).unwrap(),
        reports
    );
    reports.push(reports[0].clone());
    assert_eq!(run(&reports, "/").status.code(), Some(2));
}

#[test]
fn controls_use_actual_view_children_and_project_ancestors() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::create_dir(app.join("src")).unwrap();
    fs::write(
        app.join("Cargo.toml"),
        "[package.metadata.nativeview]\ntargets=[\"web\"]",
    )
    .unwrap();
    fs::write(
        app.join("src/main.rs"),
        r##"
        struct Button { icon: Icon }
        use crate::windows::config;
        use objc2_ui_kit::UIView;
        view! { IconButton(label: r#""#,icon:"save") }
        view! { Button { Icon("save") } }
        view! { Node(style: TypedStyle::new().height_px(8.)) }
        view! { Button(aria: AriaProps::new().label(title)) { Icon("x") } }
        view! { Button { Image("x.png") Text("Photo") } }
    "##,
    )
    .unwrap();
    let run = |path: &str| {
        Command::new(env!("CARGO_BIN_EXE_nv"))
            .current_dir(app.join("src"))
            .args(["check", path, "--format", "json"])
            .output()
            .unwrap()
    };
    let output = run("main.rs");
    let items = serde_json::from_slice::<Vec<Value>>(&output.stdout).unwrap();
    assert_eq!(
        items
            .iter()
            .map(|i| i["code"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["host-api", "missing-label", "missing-label"]
    );
    assert_eq!(run("missing").status.code(), Some(2));
}
