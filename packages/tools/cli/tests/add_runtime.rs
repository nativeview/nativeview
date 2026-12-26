//! Runtime and default-feature verification tests for `nv add` (C1, H2, H3, H4, H5).
//!
//! Proves:
//! - Copied blocks import the local components installed alongside them (H4).
//! - Copied `slider` preserves native leaf presentation and tick snapping via `parts` (H3).
//! - Default controls (`slider`, `auth-card`, `tabs`, `collapsible`) plus standalone
//!   `use-media-query` and `checkbox` compile cleanly using ONLY their own reported dependencies
//!   and `nativeview-ui` features (H5).
//! - Editing a copied `Button`'s local `recipe!` takes effect under `None`, static `ThemeProvider`,
//!   reactive `ThemeProvider`, and `UiProvider`, while unedited copied `Button` and `Badge`
//!   preserve `Soft`, `Editorial`, and `Terminal` skin rules (C1).
//! - Copied `Tabs` interoperates bidirectionally with library `Tabs` via `nativeview_ui::parts::TabsContext` (H2).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::add::recipes::BUILTIN_RECIPES;
use nativeview_cli::add::{run_add, AddArgs};
use tempfile::TempDir;

fn make_args(components: Vec<String>, dir: PathBuf) -> AddArgs {
    AddArgs {
        components,
        list: false,
        dir: Some(dir),
        force: false,
        dry_run: false,
        diff: false,
    }
}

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
                let from_cwd = std::env::current_dir().ok().map(|cwd| cwd.join(&path));
                let from_ws = ws_root.join(&path);
                if from_cwd.as_ref().is_some_and(|p| p.exists()) {
                    from_cwd.expect("checked Some")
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

fn dep_line_for_crate(ws_root: &Path, crate_name: &str, ui_features: &[String]) -> String {
    let rel = match crate_name {
        "nativeview-abi" => "packages/core/abi",
        "nativeview-interop" => "packages/core/interop",
        "nativeview-motion" => "packages/modules/motion",
        "nativeview-primitives" => "packages/framework/primitives",
        "nativeview-reactive" => "packages/core/reactive",
        "nativeview-style" => "packages/core/style",
        "nativeview-tables" => "packages/core/tables",
        "nativeview-ui" => "packages/framework/ui",
        "nativeview-view" => "packages/core/view",
        other => panic!("unexpected crate dependency reported by nv add: {other}"),
    };
    let path = ws_root.join(rel).display().to_string();
    if crate_name == "nativeview-ui" && !ui_features.is_empty() {
        let feats = ui_features
            .iter()
            .map(|f| format!("\"{f}\""))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{crate_name} = {{ path = \"{path}\", features = [{feats}] }}")
    } else {
        format!("{crate_name} = {{ path = \"{path}\" }}")
    }
}

#[test]
fn nv_add_blocks_import_local_components_and_slider_preserves_native_parts() {
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("src/ui");

    // H4: `nv add auth-card pricing-card` rewrites imports to point at installed local components.
    let report = run_add(&make_args(
        vec!["auth-card".into(), "pricing-card".into(), "slider".into()],
        ui_dir.clone(),
    ))
    .expect("nv add auth-card pricing-card slider succeeds");
    assert!(
        report.ui_features.is_empty(),
        "auth-card + pricing-card + slider must compile under default nativeview-ui features, got: {:?}",
        report.ui_features
    );

    let auth_src = fs::read_to_string(ui_dir.join("blocks/auth_card.rs")).expect("auth_card.rs");
    assert!(auth_src.contains("use super::super::button::Button;"), "{auth_src}");
    assert!(auth_src.contains("use super::super::card::{"), "{auth_src}");
    assert!(auth_src.contains("use super::super::input::Input;"), "{auth_src}");
    assert!(
        !auth_src.contains("use nativeview_ui::"),
        "auth_card should import all installed UI deps locally:\n{auth_src}"
    );

    let pricing_src =
        fs::read_to_string(ui_dir.join("blocks/pricing_card.rs")).expect("pricing_card.rs");
    assert!(pricing_src.contains("use super::super::badge::Badge;"), "{pricing_src}");
    assert!(pricing_src.contains("use super::super::button::Button;"), "{pricing_src}");
    assert!(pricing_src.contains("use super::super::card::{"), "{pricing_src}");
    assert!(pricing_src.contains("use super::super::collapsible::Collapsible;"), "{pricing_src}");
    let pill_src = fs::read_to_string(ui_dir.join("effects/animated_tabs_pill.rs"))
        .expect("animated_tabs_pill.rs");
    assert!(pill_src.contains("use super::super::badge::Badge;"), "{pill_src}");
    assert!(pill_src.contains("use super::super::tabs::{"), "{pill_src}");

    // H3: `nv add slider` preserves full native presentation and tick quantization via `parts`.
    let slider_src = fs::read_to_string(ui_dir.join("slider/mod.rs")).expect("slider/mod.rs");
    assert!(slider_src.contains("slider_native_or_drawn"), "{slider_src}");
    assert!(slider_src.contains("slider_quantize_ticks"), "{slider_src}");
    assert!(
        !slider_src.contains("#[cfg(feature = \"slider\")]"),
        "copied slider must not leak internal cfg gates"
    );
}

fn check_generated_crate(
    ws_root: &Path,
    pkg_name: &str,
    items: Vec<String>,
    expected_ui_features: &[&str],
) {
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("src/ui");
    let report = run_add(&make_args(items.clone(), ui_dir)).expect("nv add succeeds");
    let expected: Vec<String> = expected_ui_features.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(
        report.ui_features, expected,
        "unexpected ui_features for {items:?}"
    );

    let deps = report
        .crate_dependencies
        .iter()
        .map(|c| dep_line_for_crate(ws_root, c, &report.ui_features))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        tmp.path().join("Cargo.toml"),
        format!(
            "[workspace]\n\n[package]\nname = \"{pkg_name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{deps}\n"
        ),
    )
    .expect("write Cargo.toml");
    fs::write(tmp.path().join("src/lib.rs"), "#![deny(warnings)]\npub mod ui;\n")
        .expect("write src/lib.rs");

    let lock_src = ws_root.join("Cargo.lock");
    if lock_src.is_file() {
        let _ = fs::copy(&lock_src, tmp.path().join("Cargo.lock"));
    }
    let output = Command::new(env!("CARGO"))
        .arg("check")
        .arg("--offline")
        .current_dir(tmp.path())
        .env("CARGO_TARGET_DIR", resolve_test_target_dir(ws_root))
        .output()
        .expect("run cargo check on generated crate");
    assert!(
        output.status.success(),
        "H5: nv add {items:?} failed with reported deps ({:?}, ui_features {:?}):\n{}\n{}",
        report.crate_dependencies,
        report.ui_features,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn nv_add_default_controls_and_standalone_items_compile_with_reported_deps_only() {
    let ws_root = workspace_root();
    check_generated_crate(
        &ws_root,
        "nv-add-default-features-check",
        vec![
            "slider".into(),
            "auth-card".into(),
            "pricing-card".into(),
            "tabs".into(),
            "collapsible".into(),
        ],
        &[],
    );
    // Standalone `pricing-card` must resolve all transitive deps (`card`, `badge`, `button`,
    // `collapsible`, `tabs`, `animated-tabs-pill`, `number-ticker`) and compile cleanly alone.
    check_generated_crate(
        &ws_root,
        "nv-add-pricing-card-standalone",
        vec!["pricing-card".into()],
        &[],
    );
    // Standalone `use-media-query` must compile with zero extra feature flags (no interop/reactive).
    check_generated_crate(
        &ws_root,
        "nv-add-use-media-query-standalone",
        vec!["use-media-query".into()],
        &[],
    );
    // Standalone `checkbox` must declare `ui_features = ["checkbox"]` and compile cleanly alone.
    check_generated_crate(
        &ws_root,
        "nv-add-checkbox-standalone",
        vec!["checkbox".into()],
        &["checkbox"],
    );
}

#[test]
fn copied_button_recipe_edits_win_under_all_providers_and_copied_tabs_interoperate() {
    let ws_root = workspace_root();
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("src/ui");
    let unedited_dir = tmp.path().join("src/unedited_ui");
    let report = run_add(&make_args(
        vec!["button".into(), "tabs".into()],
        ui_dir.clone(),
    ))
    .expect("nv add button tabs succeeds");
    run_add(&make_args(
        vec!["button".into(), "badge".into()],
        unedited_dir.clone(),
    ))
    .expect("nv add unedited button badge succeeds");

    // Verify clean clippy-friendly codegen (no `(*(&props)).clone()`).
    let unedited_btn_src = fs::read_to_string(unedited_dir.join("button.rs")).expect("button.rs");
    assert!(
        !unedited_btn_src.contains("(*(&"),
        "generated recipe resolution must not emit `(*(&...)`: \n{unedited_btn_src}"
    );
    assert!(
        unedited_btn_src.contains("let mut __nv_props = props.clone();"),
        "expected clean `props.clone()` in generated button.rs"
    );

    // Edit the copied local ButtonRecipe Primary variant to use destructive red + square corners
    // and remove Soft pill override so we prove local edits win under ALL providers (C1).
    let btn_path = ui_dir.join("button.rs");
    let btn_src = fs::read_to_string(&btn_path).expect("read copied button.rs");
    let edited_btn = btn_src
        .replace(
            "root: \"bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80\",",
            "root: \"bg-destructive border-destructive rounded-none hc:border-2\",",
        )
        .replace("root: \"rounded-full\",", "root: \"rounded-none\",");
    assert_ne!(btn_src, edited_btn, "button recipe edit must match copied source");
    fs::write(&btn_path, edited_btn).expect("write edited button.rs");

    let deps = report
        .crate_dependencies
        .iter()
        .map(|c| dep_line_for_crate(&ws_root, c, &report.ui_features))
        .collect::<Vec<_>>()
        .join("\n");
    let headless_dep = format!(
        "nativeview-backend-headless = {{ path = \"{}\" }}",
        ws_root.join("packages/backends/headless").display()
    );
    fs::write(
        tmp.path().join("Cargo.toml"),
        format!(
            "[workspace]\n\n[package]\nname = \"nv-add-runtime-verify\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{deps}\n\n[dev-dependencies]\n{headless_dep}\n"
        ),
    )
    .expect("write Cargo.toml");

    fs::write(
        tmp.path().join("src/lib.rs"),
        r#"pub mod ui;
pub mod unedited_ui;

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_tables::tables::{Accessibility, AriaTriState, Interaction, Visual};
    use nativeview_tables::TestIdExt;
    use nativeview_ui::{PlatformLook, Polarity, Skin, Theme, ThemeMode, ThemeProvider, UiProvider};
    use nativeview_view::{AnyView, ReactiveSurface, Text};

    use crate::ui::button::Button as CopiedButton;
    use crate::ui::tabs::{TabList as CopiedTabList, TabTrigger as CopiedTabTrigger, TabsRoot as CopiedTabsRoot};
    use crate::unedited_ui::badge::Badge as UneditedBadge;
    use crate::unedited_ui::button::Button as UneditedButton;

    fn mount_and_read_visual(
        test_id: &str,
        build: impl Fn() -> AnyView + 'static,
    ) -> (nativeview_abi::ColorRgba, f32, f32) {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, build);
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).expect("commit");
        let store = surface.store();
        let node = store.find_by_test_id(test_id).expect("target node");
        let vis = store.try_row::<Visual>(node).expect("visual row");
        (vis.background().into(), vis.border_radius(), vis.border_width())
    }

    fn mount_and_read_button(build: impl Fn() -> AnyView + 'static) -> (nativeview_abi::ColorRgba, f32) {
        let (bg, rad, _) = mount_and_read_visual("copied-btn", build);
        (bg, rad)
    }

    #[test]
    fn c1_edited_copied_button_wins_under_none_static_reactive_and_ui_provider() {
        use nativeview_style::{SemanticColor, ThemeValues};

        let default_tv = ThemeValues::default();
        let default_danger = default_tv.colors[SemanticColor::Destructive as usize];
        let default_primary = default_tv.colors[SemanticColor::Primary as usize];

        let soft = Theme::preset(Polarity::Light, Skin::Soft);
        let soft_tv = soft.to_theme_values();
        let soft_danger = soft_tv.colors[SemanticColor::Destructive as usize];
        let soft_primary = soft_tv.colors[SemanticColor::Primary as usize];
        assert_ne!(default_danger, default_primary);
        assert_ne!(soft_danger, soft_primary);

        let make_btn = || {
            AnyView::new(
                CopiedButton::builder()
                    .test_id("copied-btn")
                    .children(AnyView::new(Text("Save")))
                    .build(),
            )
        };

        // 1. No provider
        let (bg, rad) = mount_and_read_button(make_btn);
        assert_eq!(bg, default_danger, "None provider: edited bg-destructive must win");
        assert_eq!(rad, 0.0, "None provider: edited rounded-none must win");

        // 2. Static ThemeProvider(Soft)
        let (bg, rad) = mount_and_read_button(move || {
            AnyView::new(ThemeProvider::builder().theme(soft).children(make_btn()).build())
        });
        assert_eq!(bg, soft_danger, "Static ThemeProvider: edited bg-destructive must win");
        assert_eq!(rad, 0.0, "Static ThemeProvider: edited rounded-none must win");

        // 3. Reactive ThemeProvider(Soft)
        let (bg, rad) = mount_and_read_button(move || {
            AnyView::new(
                ThemeProvider::builder()
                    .theme(move || soft)
                    .children(make_btn())
                    .build(),
            )
        });
        assert_eq!(bg, soft_danger, "Reactive ThemeProvider: edited bg-destructive must win");
        assert_eq!(rad, 0.0, "Reactive ThemeProvider: edited rounded-none must win");

        // 4. UiProvider(Soft)
        let (bg, rad) = mount_and_read_button(move || {
            AnyView::new(
                UiProvider::builder()
                    .skin(Skin::Soft)
                    .mode(ThemeMode::Light)
                    .children(make_btn())
                    .build(),
            )
        });
        assert_eq!(bg, soft_danger, "UiProvider: edited bg-destructive must win");
        assert_eq!(rad, 0.0, "UiProvider: edited rounded-none must win");
    }

    #[test]
    fn c1_unedited_copied_button_and_badge_honor_soft_editorial_and_terminal_skins() {
        use nativeview_style::SemanticRadius;

        let soft_term = Theme::preset(Polarity::Light, Skin::Soft)
            .with_platform_look(PlatformLook::Terminal);
        let editorial = Theme::preset(Polarity::Light, Skin::Editorial);
        let edit_xs = editorial.to_theme_values().radii[SemanticRadius::Xs as usize];

        let make_btn = || {
            AnyView::new(
                UneditedButton::builder()
                    .test_id("unedited-btn")
                    .children(AnyView::new(Text("Save")))
                    .build(),
            )
        };
        let make_badge = || {
            AnyView::new(
                UneditedBadge::builder()
                    .test_id("unedited-badge")
                    .label("New")
                    .build(),
            )
        };

        // Unedited Button under Soft -> pill (9999.0); Soft + Terminal -> suppresses pill (!= 9999.0).
        let (_, soft_btn_rad, _) = mount_and_read_visual("unedited-btn", move || {
            AnyView::new(
                UiProvider::builder()
                    .skin(Skin::Soft)
                    .mode(ThemeMode::Light)
                    .children(make_btn())
                    .build(),
            )
        });
        assert_eq!(soft_btn_rad, 9999.0, "unedited copied Button must honor Soft pill radius");

        let (_, term_btn_rad, _) = mount_and_read_visual("unedited-btn", move || {
            AnyView::new(ThemeProvider::builder().theme(soft_term).children(make_btn()).build())
        });
        assert_ne!(
            term_btn_rad, 9999.0,
            "unedited copied Button must honor Terminal suppression of Soft pill"
        );

        let (_, edit_btn_rad, _) = mount_and_read_visual("unedited-btn", move || {
            AnyView::new(ThemeProvider::builder().theme(editorial).children(make_btn()).build())
        });
        assert_eq!(edit_btn_rad, edit_xs, "unedited copied Button must honor Editorial rounded-xs");

        // Unedited Badge under Editorial -> rounded-xs; Soft + Terminal -> rounded-none (0) & border-0 (0).
        let (_, edit_badge_rad, _) = mount_and_read_visual("unedited-badge", move || {
            AnyView::new(ThemeProvider::builder().theme(editorial).children(make_badge()).build())
        });
        assert_eq!(edit_badge_rad, edit_xs, "unedited copied Badge must honor Editorial rounded-xs");

        let (_, term_badge_rad, term_badge_bw) = mount_and_read_visual("unedited-badge", move || {
            AnyView::new(ThemeProvider::builder().theme(soft_term).children(make_badge()).build())
        });
        assert_eq!(term_badge_rad, 0.0, "unedited copied Badge under Terminal must be rounded-none");
        assert_eq!(term_badge_bw, 0.0, "unedited copied Badge under Terminal must have border-0");
    }

    #[test]
    fn h2_copied_tabs_interoperate_both_ways_with_library_tabs() {
        fn assert_tabs_active(build: impl Fn() -> AnyView + 'static, label: &str) {
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, build);
            let mut headless = HeadlessBackend::new();
            surface.commit_to(FrameId(1), &mut headless).expect("commit");
            let store = surface.store();
            let a = store.find_by_test_id("tab-a").expect("tab-a");
            let b = store.find_by_test_id("tab-b").expect("tab-b");
            assert_eq!(
                store.try_row::<Accessibility>(a).and_then(|r| r.selected()),
                Some(AriaTriState::True),
                "{label}: active trigger must have aria-selected=true"
            );
            assert_eq!(
                store.try_row::<Interaction>(a).and_then(|r| r.tab_index()),
                Some(0),
                "{label}: active trigger must have tab_index=0"
            );
            assert_eq!(
                store.try_row::<Accessibility>(b).and_then(|r| r.selected()),
                Some(AriaTriState::False),
                "{label}: inactive trigger must have aria-selected=false"
            );
            assert_eq!(
                store.try_row::<Interaction>(b).and_then(|r| r.tab_index()),
                Some(-1),
                "{label}: inactive trigger must have tab_index=-1"
            );
        }

        // Direction 1: Library TabsRoot + Copied TabList / TabTrigger.
        assert_tabs_active(
            || {
                AnyView::new(
                    nativeview_ui::TabsRoot::builder()
                        .default_value("a")
                        .children(AnyView::new(
                            CopiedTabList::builder()
                                .children(AnyView::new((
                                    CopiedTabTrigger::builder()
                                        .value("a")
                                        .test_id("tab-a")
                                        .children(AnyView::new(Text("A")))
                                        .build(),
                                    CopiedTabTrigger::builder()
                                        .value("b")
                                        .test_id("tab-b")
                                        .children(AnyView::new(Text("B")))
                                        .build(),
                                )))
                                .build(),
                        ))
                        .build(),
                )
            },
            "library TabsRoot + copied TabTrigger",
        );

        // Direction 2: Copied TabsRoot + Library TabList / TabTrigger.
        assert_tabs_active(
            || {
                AnyView::new(
                    CopiedTabsRoot::builder()
                        .default_value("a")
                        .children(AnyView::new(
                            nativeview_ui::TabList::builder()
                                .children(AnyView::new((
                                    nativeview_ui::TabTrigger::builder()
                                        .value("a")
                                        .test_id("tab-a")
                                        .children(AnyView::new(Text("A")))
                                        .build(),
                                    nativeview_ui::TabTrigger::builder()
                                        .value("b")
                                        .test_id("tab-b")
                                        .children(AnyView::new(Text("B")))
                                        .build(),
                                )))
                                .build(),
                        ))
                        .build(),
                )
            },
            "copied TabsRoot + library TabTrigger",
        );
    }
}
"#,
    )
    .expect("write src/lib.rs");

    let lock_src = ws_root.join("Cargo.lock");
    if lock_src.is_file() {
        let _ = fs::copy(&lock_src, tmp.path().join("Cargo.lock"));
    }
    let output = Command::new(env!("CARGO"))
        .args(["test", "--offline"])
        .current_dir(tmp.path())
        .env("CARGO_TARGET_DIR", resolve_test_target_dir(&ws_root))
        .output()
        .expect("run cargo test on copied runtime verify crate");
    assert!(
        output.status.success(),
        "C1/H2 copied-component runtime verification failed!\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn every_nv_add_recipe_compiles_with_cargo_check() {
    let ws_root = workspace_root();
    let tmp = TempDir::new().expect("tempdir");
    let ui_dir = tmp.path().join("src/ui");
    let all_names: Vec<String> = BUILTIN_RECIPES.iter().map(|r| r.name.to_owned()).collect();
    assert_eq!(all_names.len(), 44);

    let report = run_add(&make_args(all_names, ui_dir)).expect("add all 44 recipes succeeds");
    assert!(report.component_files.len() >= 44);

    // Build Cargo.toml using ONLY the exact crate_dependencies + ui_features reported by `nv add`.
    let deps = report
        .crate_dependencies
        .iter()
        .map(|c| dep_line_for_crate(&ws_root, c, &report.ui_features))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        tmp.path().join("Cargo.toml"),
        format!(
            "[workspace]\n\n[package]\nname = \"nv-add-all-recipes-check\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{deps}\n"
        ),
    )
    .expect("write Cargo.toml");
    fs::write(
        tmp.path().join("src/lib.rs"),
        r#"#![deny(warnings)]

pub mod ui;

pub fn _verify_key_contracts() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<ui::hooks::use_debounce::DebouncedState<String>>();
    assert_copy::<ui::effects::number_ticker::NumberTickerController>();
    assert_copy::<ui::effects::marquee::MarqueeController>();
    let _preset: &'static str = ui::UI_PRESET;
    let _ = ui::themes::shadcn_zinc::shadcn_zinc_preset_code();
    let _ = ui::themes::rose::rose_preset_code();
    let _ = ui::themes::emerald::emerald_preset_code();
}
"#,
    )
    .expect("write src/lib.rs");

    let lock_src = ws_root.join("Cargo.lock");
    if lock_src.is_file() {
        let _ = fs::copy(&lock_src, tmp.path().join("Cargo.lock"));
    }
    let output = Command::new(env!("CARGO"))
        .arg("check")
        .arg("--offline")
        .current_dir(tmp.path())
        .env("CARGO_TARGET_DIR", resolve_test_target_dir(&ws_root))
        .output()
        .expect("run cargo check on generated crate");

    assert!(
        output.status.success(),
        "cargo check failed for generated nv add templates!\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
