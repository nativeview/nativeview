//! Out-of-workspace integration proofs for Slice 3D:
//! 1. All 22 Studio-copyable components from `COMPONENT_SOURCES` × all 4 skins (`Precision`,
//!    `Shadcn`, `Editorial`, `Soft`) compiled and executed in a standalone out-of-workspace
//!    fixture binary, asserting 100% byte-for-byte `NodeStore` table-field parity on every live
//!    node against unmodified `nativeview-ui`.
//! 2. Three-way update (`nv add --update` / `update_copied_item_with_upstream`): clean merge of
//!    non-overlapping local + upstream edits bumping `version` and `base_hash`, and standard
//!    conflict markers (`<<<<<<< local` / `=======` / `>>>>>>> upstream`) + non-zero CLI exit
//!    on overlapping edits.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::add::update::{update_copied_item_with_upstream, UpstreamFile};
use nativeview_cli::add::{run_add_in, AddArgs, AddReport};
use nativeview_cli::manifest::NvManifest;
use nativeview_ui::source::COMPONENT_SOURCES;
use tempfile::TempDir;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn resolve_test_target_dir(ws_root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(raw) => {
            let path = PathBuf::from(raw);
            if path.is_absolute() {
                path
            } else {
                let from_cwd = std::env::current_dir().ok().map(|c| c.join(&path));
                let from_ws = ws_root.join(&path);
                if let Some(p) = from_cwd.as_ref().filter(|p| p.exists()) {
                    p.clone()
                } else if from_ws.exists() {
                    from_ws
                } else {
                    from_cwd.unwrap_or(from_ws)
                }
            }
        }
        None => ws_root.join("target/agent"),
    }
}

/// `nv add` of every component that can be copied, into an app in `dir`.
fn copy_all_components(dir: &Path) -> AddReport {
    let components: Vec<String> = COMPONENT_SOURCES
        .iter()
        .filter(|c| c.non_copyable_reason.is_none())
        .map(|c| c.name.to_owned())
        .collect();
    assert!(
        components.len() >= 22,
        "expected at least 22 Studio-copyable components from COMPONENT_SOURCES, got: {components:?}"
    );
    fs::write(dir.join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").expect("write nativeview.toml");
    let args = AddArgs {
        components,
        ..AddArgs::default()
    };
    run_add_in(&args, dir).expect("nv add all copyable components succeeds")
}

/// A copied file compiles only with the files that it declares with `mod`, except for its tests.
#[test]
fn a_component_is_copied_with_every_file_that_it_declares() {
    let tmp = TempDir::new().expect("tempdir");
    let mut missing = Vec::new();
    for file in copy_all_components(tmp.path()).component_files {
        let source = fs::read_to_string(&file).expect("copied file");
        let dir = if file.ends_with("mod.rs") { file.with_file_name("") } else { file.with_extension("") };
        for item in syn::parse_file(&source).expect("copied file parses").items {
            let syn::Item::Mod(module) = item else { continue };
            let is_test = module.attrs.iter().any(|attr| {
                matches!(&attr.meta, syn::Meta::List(cfg) if cfg.tokens.to_string().contains("test"))
            });
            let name = module.ident.to_string();
            let exists = dir.join(format!("{name}.rs")).is_file() || dir.join(&name).join("mod.rs").is_file();
            if module.content.is_none() && !is_test && !exists {
                missing.push(format!("{}: mod {name}", file.display()));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn all_copyable_components_four_skins_nodestore_parity() {
    let ws_root = workspace_root();
    let tmp = TempDir::new().expect("tempdir");
    let report = copy_all_components(tmp.path());
    let expected_files: usize = COMPONENT_SOURCES
        .iter()
        .filter(|c| c.non_copyable_reason.is_none())
        .map(|c| c.files.len())
        .sum();
    assert_eq!(report.component_files.len(), expected_files);

    let dep = |rel: &str| ws_root.join(rel).display().to_string();
    let cargo_toml = format!(
        r#"[workspace]

[package]
name = "nv-slice3d-all-components-parity"
version = "0.1.0"
edition = "2024"

[dependencies]
nativeview-abi = {{ path = "{abi}" }}
nativeview-backend-headless = {{ path = "{headless}" }}
nativeview-interop = {{ path = "{interop}" }}
nativeview-motion = {{ path = "{motion}" }}
nativeview-physics = {{ path = "{physics}" }}
nativeview-primitives = {{ path = "{primitives}" }}
nativeview-reactive = {{ path = "{reactive}" }}
nativeview-store = {{ path = "{store}", features = ["devtools"] }}
nativeview-style = {{ path = "{style}" }}
nativeview-tables = {{ path = "{tables}" }}
nativeview-ui = {{ path = "{ui}", features = ["checkbox", "toggle", "overlays", "select", "motion", "progress", "gauge"] }}
nativeview-view = {{ path = "{view}" }}
"#,
        abi = dep("packages/core/abi"),
        headless = dep("packages/backends/headless"),
        interop = dep("packages/core/interop"),
        motion = dep("packages/modules/motion"),
        physics = dep("packages/core/physics"),
        primitives = dep("packages/framework/primitives"),
        reactive = dep("packages/core/reactive"),
        store = dep("packages/core/store"),
        style = dep("packages/core/style"),
        tables = dep("packages/core/tables"),
        ui = dep("packages/framework/ui"),
        view = dep("packages/core/view"),
    );
    fs::write(tmp.path().join("Cargo.toml"), cargo_toml).unwrap();
    let lock_src = ws_root.join("Cargo.lock");
    if lock_src.is_file() {
        let _ = fs::copy(&lock_src, tmp.path().join("Cargo.lock"));
    }

    let main_rs = r#"pub mod ui;

use std::fmt::Write as _;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_store::inspect::read_node_tables;
use nativeview_store::NodeStore;
use nativeview_ui::parts::MenuItem;
use nativeview_ui::{
    BadgeVariant, ButtonVariant, CardVariant, CheckboxState, ListOption, Orientation,
    PresentationPolicy, Skin, ThemeMode, ToastProvider, ToolbarVariant, UiProvider,
};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

fn dump_store(store: &NodeStore) -> (usize, String) {
    let mut out = String::new();
    let mut nodes = 0usize;
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        let children: Vec<NodeId> = store.children(id).to_vec();
        let tables = read_node_tables(store, id, true);
        let _ = writeln!(out, "node #{nodes} children={} tables={}", children.len(), tables.len());
        for t in tables {
            let _ = writeln!(out, "  table key={:?} name={} fields={}", t.key, t.name, t.fields.len());
            for f in t.fields {
                let _ = writeln!(
                    out,
                    "    field {} default={} explicit={} val={:?}",
                    f.name, f.is_default, f.is_explicit, f.value
                );
            }
        }
        nodes += 1;
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    (nodes, out)
}

macro_rules! build_all_22 {
    ($ns:ident, $skin:expr) => {{
        let skin = $skin;
        AnyView::new(
            UiProvider::builder()
                .skin(skin)
                .mode(ThemeMode::Light)
                .presentation(PresentationPolicy::CUSTOM)
                .children(AnyView::new(
                    ToastProvider::builder()
                        .children(AnyView::new(
                            Node::new()
                                .child($ns::Button::builder().label("Save").variant(ButtonVariant::Primary).build())
                                .child($ns::Badge::builder().label("Live").variant(BadgeVariant::Accent).build())
                                .child(
                                    $ns::Card::builder()
                                        .variant(CardVariant::Outlined)
                                        .children(AnyView::new(
                                            Node::new()
                                                .child($ns::CardHeader::builder().children(AnyView::new(
                                                    Node::new()
                                                        .child($ns::CardTitle::builder().children(AnyView::new(Text("Title"))).build())
                                                        .child($ns::CardDescription::builder().children(AnyView::new(Text("Desc"))).build())
                                                )).build())
                                                .child($ns::CardContent::builder().children(AnyView::new(Text("Body"))).build())
                                                .child($ns::CardFooter::builder().children(AnyView::new(Text("Foot"))).build())
                                        ))
                                        .build(),
                                )
                                .child($ns::Input::builder().value("hello").build())
                                .child($ns::Separator::builder().orientation(Orientation::Horizontal).build())
                                .child($ns::Progress::builder().value(0.6).total(1.0).build())
                                .child($ns::Gauge::builder().value(0.75).min(0.0).max(1.0).label("CPU").build())
                                .child($ns::Checkbox::builder().checked(CheckboxState::Checked).label("Accept").build())
                                .child($ns::Switch::builder().checked(true).label("Alerts").build())
                                .child(
                                    $ns::RadioGroup::builder()
                                        .options(vec![ListOption::new("a", "Alpha"), ListOption::new("b", "Beta")])
                                        .value("a")
                                        .build(),
                                )
                                .child(
                                    $ns::Collapsible::builder()
                                        .trigger(AnyView::new(Text("More")))
                                        .open(true)
                                        .children(move || Text("Details"))
                                        .build(),
                                )
                                .child(
                                    $ns::Accordion::builder()
                                        .items(vec![$ns::AccordionItem::new("s1", "Section 1", "Content 1")])
                                        .default_open_id("s1")
                                        .build(),
                                )
                                .child(
                                    $ns::TabsRoot::builder()
                                        .default_value("one")
                                        .children(AnyView::new(
                                            Node::new()
                                                .child(
                                                    $ns::TabList::builder()
                                                        .children(AnyView::new(
                                                            $ns::TabTrigger::builder()
                                                                .value("one")
                                                                .children(AnyView::new(Text("One")))
                                                                .build(),
                                                        ))
                                                        .build(),
                                                )
                                                .child(
                                                    $ns::TabPanel::builder()
                                                        .value("one")
                                                        .children(move || Text("Tab 1 body"))
                                                        .build(),
                                                ),
                                        ))
                                        .build(),
                                )
                                .child($ns::Navbar::builder().children(AnyView::new(Text("Nav"))).build())
                                .child(
                                    $ns::Toolbar::builder()
                                        .variant(ToolbarVariant::Surface)
                                        .children(AnyView::new(
                                            $ns::ToolbarGroup::builder()
                                                .children(AnyView::new(Text("Action")))
                                                .build(),
                                        ))
                                        .build(),
                                )
                                .child(
                                    $ns::Dialog::builder()
                                        .open(true)
                                        .title("Confirm")
                                        .children(move || Text("Proceed?"))
                                        .build(),
                                )
                                .child(
                                    $ns::Popover::builder()
                                        .open(true)
                                        .trigger_label("Info")
                                        .children(move || Text("Popover body"))
                                        .build(),
                                )
                                .child(
                                    $ns::Select::builder()
                                        .options(vec![ListOption::new("a", "Alpha")])
                                        .value("a")
                                        .build(),
                                )
                                .child(
                                    $ns::DropdownMenu::builder()
                                        .open(true)
                                        .trigger_label("Menu")
                                        .items(vec![MenuItem::new("edit", "Edit")])
                                        .build(),
                                )
                                .child(
                                    $ns::Tooltip::builder()
                                        .content("Tip text")
                                        .open(true)
                                        .children(AnyView::new(Text("Hover")))
                                        .build(),
                                )
                                .child(
                                    $ns::HoverCard::builder()
                                        .trigger(AnyView::new(Text("Profile")))
                                        .open(true)
                                        .children(move || Text("Card details"))
                                        .build(),
                                )
                                .child($ns::ToastViewport::builder().build()),
                        ))
                        .build(),
                ))
                .build(),
        )
    }};
}

mod orig_ns {
    pub use nativeview_ui::{
        Accordion, AccordionItem, Badge, Button, Card, CardContent, CardDescription, CardFooter,
        CardHeader, CardTitle, Checkbox, Collapsible, Dialog, DropdownMenu, Gauge, HoverCard,
        Input, Navbar, Popover, Progress, RadioGroup, Select, Separator, Switch, TabList, TabPanel,
        TabTrigger, TabsRoot, ToastViewport, Toolbar, ToolbarGroup, Tooltip,
    };
}

mod copied_ns {
    pub use crate::ui::accordion::{Accordion, AccordionItem};
    pub use crate::ui::badge::Badge;
    pub use crate::ui::button::Button;
    pub use crate::ui::card::{Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle};
    pub use crate::ui::checkbox::Checkbox;
    pub use crate::ui::collapsible::Collapsible;
    pub use crate::ui::dialog::Dialog;
    pub use crate::ui::dropdown_menu::DropdownMenu;
    pub use crate::ui::gauge::Gauge;
    pub use crate::ui::hover_card::HoverCard;
    pub use crate::ui::input::Input;
    pub use crate::ui::navbar::Navbar;
    pub use crate::ui::popover::Popover;
    pub use crate::ui::progress::Progress;
    pub use crate::ui::radio_group::RadioGroup;
    pub use crate::ui::select::Select;
    pub use crate::ui::separator::Separator;
    pub use crate::ui::switch::Switch;
    pub use crate::ui::tabs::{TabList, TabPanel, TabTrigger, TabsRoot};
    pub use crate::ui::toast::ToastViewport;
    pub use crate::ui::toolbar::{Toolbar, ToolbarGroup};
    pub use crate::ui::tooltip::Tooltip;
}

fn main() {
    let mode = std::env::args().nth(1).expect("pass `original` or `copied`");
    let out_dir = std::path::PathBuf::from(std::env::args().nth(2).expect("pass out_dir"));
    let skins = [
        ("precision", Skin::Precision),
        ("shadcn", Skin::Shadcn),
        ("editorial", Skin::Editorial),
        ("soft", Skin::Soft),
    ];
    for (name, skin) in skins {
        let mut surface = match mode.as_str() {
            "original" => ReactiveSurface::new(SurfaceId::ROOT, move || build_all_22!(orig_ns, skin)),
            "copied" => ReactiveSurface::new(SurfaceId::ROOT, move || build_all_22!(copied_ns, skin)),
            other => panic!("unknown mode {other}"),
        };
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).expect("commit");
        let (nodes, dump) = dump_store(surface.store());
        assert!(nodes > 50, "expected full 22-component tree for {name}, got {nodes} nodes");
        std::fs::write(out_dir.join(format!("{name}.txt")), dump).expect("write dump");
    }
}
"#;
    fs::write(tmp.path().join("src/main.rs"), main_rs).unwrap();

    let target_dir = resolve_test_target_dir(&ws_root);
    let build = Command::new(env!("CARGO"))
        .args(["build", "--offline", "--bin", "nv-slice3d-all-components-parity"])
        .current_dir(tmp.path())
        .env("CARGO_TARGET_DIR", &target_dir)
        .output()
        .expect("build parity binary");
    assert!(
        build.status.success(),
        "parity fixture build failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let bin = target_dir
        .join("debug")
        .join(if cfg!(windows) {
            "nv-slice3d-all-components-parity.exe"
        } else {
            "nv-slice3d-all-components-parity"
        });
    let orig_dir = tmp.path().join("out_original");
    let copied_dir = tmp.path().join("out_copied");
    fs::create_dir_all(&orig_dir).unwrap();
    fs::create_dir_all(&copied_dir).unwrap();

    let run_orig = Command::new(&bin)
        .args(["original", orig_dir.to_str().unwrap()])
        .output()
        .expect("run original");
    assert!(
        run_orig.status.success(),
        "original run failed: {}",
        String::from_utf8_lossy(&run_orig.stderr)
    );
    let run_copied = Command::new(&bin)
        .args(["copied", copied_dir.to_str().unwrap()])
        .output()
        .expect("run copied");
    assert!(
        run_copied.status.success(),
        "copied run failed: {}",
        String::from_utf8_lossy(&run_copied.stderr)
    );

    for skin_name in ["precision", "shadcn", "editorial", "soft"] {
        let orig_dump = fs::read_to_string(orig_dir.join(format!("{skin_name}.txt"))).unwrap();
        let copied_dump = fs::read_to_string(copied_dir.join(format!("{skin_name}.txt"))).unwrap();
        if orig_dump != copied_dump {
            let diff = nativeview_cli::add::diff::format_unified_diff(
                Path::new(skin_name),
                &orig_dump,
                &copied_dump,
            );
            panic!(
                "NodeStore table-field parity mismatch across 22 copied components under skin `{skin_name}`:\n{diff}"
            );
        }
    }
}

#[test]
fn three_way_update_clean_merge_and_conflict_markers() {
    let tmp = TempDir::new().expect("tempdir");
    fs::write(tmp.path().join("nativeview.toml"), "[ui]\ndir = \"src/ui\"\n").unwrap();

    // 1. Copy `button` via `run_add_in` — records `[ui.copied.button]` + `.nativeview/bases/<hash>.rs`.
    run_add_in(
        &AddArgs {
            components: vec!["button".into()],
            ..AddArgs::default()
        },
        tmp.path(),
    )
    .expect("nv add button succeeds");

    let manifest1 = NvManifest::load_for_dir(tmp.path()).unwrap();
    let origin1 = manifest1
        .ui
        .unwrap()
        .copied
        .remove("button")
        .expect("button origin recorded");
    let btn_path = tmp.path().join("src/ui/button.rs");
    let base_src = fs::read_to_string(&btn_path).unwrap();

    // 2. Non-overlapping local edit (top comment) + simulated upstream v0.2.0 edit (bottom comment).
    let local_src = format!("// Local team customization\n{base_src}");
    fs::write(&btn_path, &local_src).unwrap();
    let upstream_v2 = format!("{base_src}\n// Upstream nativeview-ui v0.2.0 improvement\n");

    let outcome = update_copied_item_with_upstream(
        tmp.path(),
        "button",
        &origin1,
        "0.2.0",
        &[UpstreamFile {
            rel_path: "src/ui/button.rs".into(),
            content: upstream_v2.clone(),
        }],
        false,
        false,
    )
    .expect("clean 3-way merge succeeds");
    assert!(outcome.clean);
    assert!(outcome.conflicts.is_empty());

    let merged_disk = fs::read_to_string(&btn_path).unwrap();
    assert!(merged_disk.contains("// Local team customization"), "{merged_disk}");
    assert!(
        merged_disk.contains("// Upstream nativeview-ui v0.2.0 improvement"),
        "{merged_disk}"
    );
    assert!(!merged_disk.contains("<<<<<<< local"));

    let manifest2 = NvManifest::load_for_dir(tmp.path()).unwrap();
    let origin2 = manifest2
        .ui
        .unwrap()
        .copied
        .remove("button")
        .expect("updated button origin");
    assert_eq!(origin2.version, "0.2.0");
    assert_ne!(origin2.base_hash, origin1.base_hash);

    // 3. Overlapping conflicting edit on the exact same line -> conflict markers + exact count!
    let target_line = "let has_children = !children.is_empty();";
    assert!(merged_disk.contains(target_line));
    let local_conflict = merged_disk.replace(
        target_line,
        "let has_children = !children.is_empty(); // local tweak",
    );
    fs::write(&btn_path, &local_conflict).unwrap();
    let upstream_v3 = upstream_v2.replace(
        target_line,
        "let has_children = !children.is_empty(); // upstream v0.3.0 refactor",
    );

    let conflict_outcome = update_copied_item_with_upstream(
        tmp.path(),
        "button",
        &origin2,
        "0.3.0",
        &[UpstreamFile {
            rel_path: "src/ui/button.rs".into(),
            content: upstream_v3,
        }],
        false,
        false,
    )
    .expect("conflicting 3-way merge writes markers without crashing");
    assert!(!conflict_outcome.clean);
    assert_eq!(conflict_outcome.conflicts.len(), 1);
    assert_eq!(conflict_outcome.conflicts[0].count, 1);

    let conflicted_disk = fs::read_to_string(&btn_path).unwrap();
    assert!(conflicted_disk.contains("<<<<<<< local"), "{conflicted_disk}");
    assert!(conflicted_disk.contains("// local tweak"), "{conflicted_disk}");
    assert!(conflicted_disk.contains("======="), "{conflicted_disk}");
    assert!(
        conflicted_disk.contains("// upstream v0.3.0 refactor"),
        "{conflicted_disk}"
    );
    assert!(conflicted_disk.contains(">>>>>>> upstream"), "{conflicted_disk}");
    // H9: Manifest version/base_hash advances to v0.3.0 while unresolved markers guard against
    // re-running `--update`, so once the user resolves markers the next `--update` is a clean no-op.
    let manifest3 = NvManifest::load_for_dir(tmp.path()).unwrap();
    assert_eq!(manifest3.ui.unwrap().copied["button"].version, "0.3.0");

    // 4. Verify CLI `nv add button --update` exits non-zero when conflicts occur (simulating an
    //    older recorded base snapshot where both local and current upstream diverged on the same line).
    let old_base = base_src.replace(target_line, "let has_children = false; // ancient base");
    let old_hash = nativeview_cli::add::origin::write_base_snapshot(tmp.path(), &old_base).unwrap();
    let mut origin_old = origin1.clone();
    origin_old.base_hash = old_hash;
    let toml_old = nativeview_cli::add::origin::upsert_copied_origin_in_toml(
        "[ui]\ndir = \"src/ui\"\n",
        "button",
        &origin_old,
    )
    .unwrap();
    fs::write(tmp.path().join("nativeview.toml"), toml_old).unwrap();
    fs::write(
        &btn_path,
        base_src.replace(target_line, "let has_children = true; // local conflict"),
    )
    .unwrap();

    let cli_out = Command::new(env!("CARGO_BIN_EXE_nv"))
        .args(["add", "button", "--update"])
        .current_dir(tmp.path())
        .output()
        .expect("spawn nv add --update");
    assert!(
        !cli_out.status.success(),
        "nv add --update must exit non-zero on merge conflicts"
    );
    let stderr = String::from_utf8_lossy(&cli_out.stderr);
    assert!(stderr.contains("conflict"), "expected conflict report on stderr:\n{stderr}");
}
