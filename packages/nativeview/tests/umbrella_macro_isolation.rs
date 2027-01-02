//! Isolated external-consumer verification for umbrella-crate and renamed-dependency macro
//! expansion (`view!`, `#[component]`, `#[derive(FlatState)]`, `#[derive(ReactiveStore)]`, `tw!`).
//!
//! Each test creates a fresh temporary Cargo workspace outside the repository workspace with its
//! own `[workspace]` table so the consumer crate sees only the dependencies it explicitly declares.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempCrate {
    dir: PathBuf,
}

impl TempCrate {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nv-r2-macro-iso-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).expect("create temp crate src dir");
        Self { dir }
    }

    fn write(&self, rel: &str, contents: &str) {
        let path = self.dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&path, contents).expect("write temp file");
    }

    fn seed_lockfile(&self, repo_root: &Path) {
        let lock = repo_root.join("Cargo.lock");
        if lock.exists() {
            fs::copy(&lock, self.dir.join("Cargo.lock")).expect("copy workspace Cargo.lock");
        }
    }

    fn run_cargo(&self, repo_root: &Path, args: &[&str]) -> std::process::Output {
        let target_dir = repo_root.join("target/umbrella-macro-isolation");
        let output = Command::new(env!("CARGO"))
            .args(args)
            .current_dir(&self.dir)
            .env("CARGO_TARGET_DIR", &target_dir)
            .output()
            .expect("spawn cargo");
        assert!(
            output.status.success(),
            "cargo {args:?} failed in {}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            self.dir.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        output
    }
}

impl Drop for TempCrate {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root two levels above packages/nativeview")
        .to_path_buf()
}

fn toml_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

#[test]
fn external_consumer_counter_headless_depends_only_on_nativeview() {
    let root = repo_root();
    let nv_path = toml_path(&root.join("packages/nativeview"));
    let example_src = fs::read_to_string(root.join("packages/nativeview/examples/01_counter_headless.rs"))
        .expect("read 01_counter_headless.rs");

    let project = TempCrate::new("counter_headless");
    project.seed_lockfile(&root);
    project.write(
        "Cargo.toml",
        &format!(
            r#"[workspace]

[package]
name = "ext_counter_headless"
version = "0.1.0"
edition = "2024"

[dependencies]
nativeview = {{ path = "{nv_path}", features = ["headless"] }}
"#
        ),
    );
    project.write("src/main.rs", &example_src);

    let out = project.run_cargo(&root, &["run", "--offline"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("NativeView Counter") && stdout.contains("Count: 0"),
        "unexpected headless output:\n{stdout}"
    );
}

#[test]
fn external_consumer_with_renamed_nativeview_runs_macros_events_and_rerender() {
    let root = repo_root();
    let nv_path = toml_path(&root.join("packages/nativeview"));

    let project = TempCrate::new("renamed_umbrella");
    project.seed_lockfile(&root);
    project.write(
        "Cargo.toml",
        &format!(
            r#"[workspace]

[package]
name = "ext_renamed_umbrella"
version = "0.1.0"
edition = "2024"

[dependencies]
nv_custom = {{ package = "nativeview", path = "{nv_path}", features = ["headless"] }}
"#
        ),
    );
    project.write(
        "src/main.rs",
        r#"use nv_custom::abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nv_custom::backends::headless::HeadlessBackend;
use nv_custom::engine::{StoreBackend, Viewport};
use nv_custom::prelude::*;
use nv_custom::tables::TestIdExt;

#[derive(Clone, Debug, PartialEq, nv_custom::FlatState)]
struct StepMeta {
    step: i32,
}

#[derive(nv_custom::ReactiveStore)]
struct CounterModel {
    count: i32,
    meta: StepMeta,
}

#[nv_custom::component]
fn CounterBadge(
    title: TextProp,
    #[prop(default = 1)] step: i32,
) -> impl View {
    let model = CounterModel {
        count: 0,
        meta: StepMeta { step },
    }
    .into_store();
    let count = model.count();
    let show_positive = Memo::new(move || count.get() > 0);
    let tags = vec!["alpha", "beta"];

    nv_custom::view! {
        ThemeProvider {
            Card(class: "p-4", test_id: "counter-card") {
                Text(title)
                Text("Count: {count}")
                if show_positive.get() {
                    Text("Positive!")
                }
                for tag in tags key |t| *t {
                    Text("{tag}")
                }
                Button(
                    test_id: "inc-btn",
                    variant: ButtonVariant::Primary,
                    on_press: move |()| {
                        let delta = model.meta().get().step;
                        model.update_count(|n| *n += delta);
                    },
                ) {
                    Text("Increment")
                }
            }
        }
    }
}

fn main() {
    let spec = tw!("p-2 rounded-md");
    let resolved = spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    assert!(resolved.layout().padding.left > 0.0);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        CounterBadge::builder().title("Renamed Facade").step(1).build()
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );

    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let frame1 = backend.render_ascii_tree(surface.store());
    assert!(frame1.contains("Renamed Facade"), "frame1 missing prop title:\n{frame1}");
    assert!(frame1.contains("Count: 0"), "frame1 missing initial count:\n{frame1}");
    assert!(!frame1.contains("Positive!"), "frame1 should not show Positive!:\n{frame1}");
    assert!(frame1.contains("alpha") && frame1.contains("beta"), "frame1 missing for items:\n{frame1}");

    let btn_id = surface
        .store()
        .find_by_test_id("inc-btn")
        .expect("inc-btn node");

    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, btn_id, TimestampUs(1), 4.0, 4.0);
    assert!(surface.dispatch_events(batch.as_validated()), "press event handled");

    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    let frame2 = backend.render_ascii_tree(surface.store());
    assert!(frame2.contains("Count: 1"), "frame2 missing updated count:\n{frame2}");
    assert!(frame2.contains("Positive!"), "frame2 missing conditional branch:\n{frame2}");
}
"#,
    );

    project.run_cargo(&root, &["run", "--offline"]);
}

#[test]
fn external_consumer_cli_new_starter_template_checks_cleanly() {
    let root = repo_root();
    let nv_path = toml_path(&root.join("packages/nativeview"));
    let new_rs = fs::read_to_string(root.join("packages/tools/cli/src/new/basic.rs"))
        .expect("read packages/tools/cli/src/new/basic.rs");

    let start_marker = "let lib_rs = r#\"";
    let start = new_rs
        .find(start_marker)
        .expect("find lib_rs template start in new/basic.rs")
        + start_marker.len();
    let rest = &new_rs[start..];
    let end = rest
        .find("\"#\n")
        .expect("find lib_rs template end in new/basic.rs");
    let template_lib_rs = &rest[..end];
    assert!(
        template_lib_rs.contains("#[component]") && template_lib_rs.contains("view!"),
        "extracted template should contain #[component] and view!"
    );

    let project = TempCrate::new("cli_starter_lib");
    project.seed_lockfile(&root);
    project.write(
        "Cargo.toml",
        &format!(
            r#"[workspace]

[package]
name = "ext_cli_starter"
version = "0.1.0"
edition = "2024"

[lib]
name = "ext_cli_starter"
crate-type = ["cdylib", "rlib"]

[dependencies]
nativeview = {{ path = "{nv_path}", default-features = false, features = ["core", "ui"] }}
"#
        ),
    );
    project.write("src/lib.rs", template_lib_rs);

    project.run_cargo(&root, &["check", "--offline"]);
}

#[test]
fn external_consumer_renamed_direct_nativeview_view_checks_cleanly() {
    let root = repo_root();
    let view_path = toml_path(&root.join("packages/core/view"));

    let project = TempCrate::new("renamed_direct_view");
    project.seed_lockfile(&root);
    project.write(
        "Cargo.toml",
        &format!(
            r#"[workspace]

[package]
name = "ext_renamed_direct_view"
version = "0.1.0"
edition = "2024"

[dependencies]
my_view = {{ package = "nativeview-view", path = "{view_path}" }}
"#
        ),
    );
    project.write(
        "src/lib.rs",
        r#"use my_view::prelude::*;

#[my_view::component]
pub fn DirectPanel(label: TextProp) -> impl View {
    let items = vec!["one", "two"];
    my_view::view! {
        Node(class: "p-4", test_id: "panel") {
            Text(label)
            if true {
                Text("direct ok")
            }
            for item in items key |s| *s {
                Text("{item}")
            }
        }
    }
}
"#,
    );

    project.run_cargo(&root, &["check", "--offline"]);
}
