//! `nv new app <name>` & `nv init` — external consumer app scaffolder using crates.io `nativeview`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;

use crate::cache::{
    render_rust_toolchain_toml, resolve_remote_cache_spec, resolved_pinned_rust_channel_with,
    write_kache_config, SetupSpecInput, DEFAULT_PUBLIC_OCI_REPOSITORY, ENV_CACHE_BUCKET,
    ENV_CACHE_ENDPOINT,
};
use crate::cargo_env::sdk::CLI_VERSION;

#[derive(Debug, Clone, Default)]
pub(crate) struct ScaffoldCacheOptions {
    pub endpoint: Option<String>,
    pub bucket: Option<String>,
    pub region: Option<String>,
    pub prefix: Option<String>,
    pub no_cache: bool,
}

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum NewAction {
    /// Scaffold a standalone cross-platform NativeView app (`Cargo.toml`, `nativeview.toml`, `rust-toolchain.toml`, `src/lib.rs`, `web/index.html`).
    App {
        /// Kebab-case application name (e.g. `hello-nv`).
        name: String,
        /// Destination directory (defaults to `./<name>`).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// `nativeview` crate version constraint (defaults to this CLI's version).
        #[arg(long, default_value = CLI_VERSION)]
        sdk_version: String,
        /// Optional S3/R2 remote kache endpoint URL (or `NV_CACHE_ENDPOINT`) to also emit a read-only `.kache.toml`.
        #[arg(long)]
        cache_endpoint: Option<String>,
        /// Optional S3/R2 remote kache bucket name (or `NV_CACHE_BUCKET`) to also emit a read-only `.kache.toml`.
        #[arg(long)]
        cache_bucket: Option<String>,
        /// Optional S3/R2 remote kache region (defaults to `NV_CACHE_REGION` or `auto`).
        #[arg(long)]
        cache_region: Option<String>,
        /// Optional S3/R2 remote kache key prefix (defaults to `NV_CACHE_PREFIX` or `nativeview/v1`).
        #[arg(long)]
        cache_prefix: Option<String>,
        /// Opt out of configuring or mentioning the public remote build cache in generated files.
        #[arg(long, default_value_t = false)]
        no_cache: bool,
    },
}

pub(crate) fn cmd_new(action: NewAction) {
    let res = match action {
        NewAction::App {
            name,
            dir,
            sdk_version,
            cache_endpoint,
            cache_bucket,
            cache_region,
            cache_prefix,
            no_cache,
        } => {
            let dest = dir.unwrap_or_else(|| PathBuf::from(&name));
            let cache_opts = ScaffoldCacheOptions {
                endpoint: cache_endpoint,
                bucket: cache_bucket,
                region: cache_region,
                prefix: cache_prefix,
                no_cache,
            };
            scaffold_external_app_with_options(
                &dest,
                &name,
                &sdk_version,
                &cache_opts,
                &|k| env::var(k).ok(),
            )
        }
    };
    if let Err(err) = res {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

pub(crate) fn cmd_init(
    name: Option<String>,
    sdk_version: &str,
    cache_opts: ScaffoldCacheOptions,
) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let app_name = name.unwrap_or_else(|| {
        cwd.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("nativeview-app")
            .to_owned()
    });
    if let Err(err) = scaffold_external_app_with_options(
        &cwd,
        &app_name,
        sdk_version,
        &cache_opts,
        &|k| env::var(k).ok(),
    ) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn validate_app_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        || !name.as_bytes()[0].is_ascii_lowercase()
    {
        return Err(format!(
            "invalid app name '{name}': must start with a lowercase letter and use only a-z, 0-9, '-', or '_'"
        ));
    }
    Ok(())
}

pub(crate) fn scaffold_external_app_with_options(
    dest_dir: &Path,
    name: &str,
    sdk_version: &str,
    cache_opts: &ScaffoldCacheOptions,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    validate_app_name(name)?;
    let has_any_cache_hint = !cache_opts.no_cache
        && (cache_opts
            .endpoint
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || cache_opts
                .bucket
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            || cache_opts
                .region
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            || cache_opts
                .prefix
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            || env_lookup(ENV_CACHE_ENDPOINT).is_some_and(|s| !s.trim().is_empty())
            || env_lookup(ENV_CACHE_BUCKET).is_some_and(|s| !s.trim().is_empty()));
    let cache_spec = if has_any_cache_hint {
        // Explicit S3/R2 scaffold hint: require both endpoint and bucket even if only `--cache-prefix` was passed.
        let eff_region = cache_opts.region.as_deref().or_else(|| {
            if cache_opts.endpoint.is_none()
                && cache_opts.bucket.is_none()
                && env_lookup(ENV_CACHE_ENDPOINT).is_none()
                && env_lookup(ENV_CACHE_BUCKET).is_none()
            {
                Some("auto")
            } else {
                None
            }
        });
        Some(resolve_remote_cache_spec(
            SetupSpecInput {
                oci_repository: None,
                endpoint: cache_opts.endpoint.as_deref(),
                bucket: cache_opts.bucket.as_deref(),
                region: eff_region,
                prefix: cache_opts.prefix.as_deref(),
                read_write: false,
                public: false,
            },
            env_lookup,
        )?)
    } else {
        None
    };

    let lib_name = name.replace('-', "_");
    let id_slug: String = name
        .replace('_', "-")
        .trim_matches('-')
        .to_owned();
    let app_id = format!("com.example.{id_slug}");

    let cargo_toml_path = dest_dir.join("Cargo.toml");
    if cargo_toml_path.exists() {
        return Err(format!(
            "refusing to overwrite existing '{}'",
            cargo_toml_path.display()
        ));
    }

    fs::create_dir_all(dest_dir.join("src"))
        .map_err(|e| format!("failed to create '{}/src': {e}", dest_dir.display()))?;
    fs::create_dir_all(dest_dir.join("web"))
        .map_err(|e| format!("failed to create '{}/web': {e}", dest_dir.display()))?;

    let sdk_req = format_sdk_version_req(sdk_version);
    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_name}"
crate-type = ["cdylib", "rlib"]

[features]
web = ["nativeview/web", "dep:wasm-bindgen"]

[dependencies]
nativeview = {{ version = "{sdk_req}", default-features = false, features = ["core", "ui"] }}
wasm-bindgen = {{ version = "0.2", optional = true }}
"#
    );

    let nv_toml = format!(
        r#"[app]
name = "{name}"
id = "{app_id}"
width = 1024
height = 720

[web]
root = "web"
index = "index.html"
"#
    );

    let lib_rs = r#"use nativeview::prelude::*;

#[component]
pub fn App() -> impl View {
    let count = Signal::new(0i32);
    view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(24.0)
                .gap(16.0),
        ) {
            Text(
                "Hello from NativeView ({count})",
                style: TypedStyle::new().font_size(24.0),
            )
            Button(on_press: move |()| count.update(|n| *n += 1)) {
                Text("Increment")
            }
        }
    }
}

// The app's `nv_get_interface` export. Only a leaf package (no dependents, no `[[bin]]`) may
// export it; split the export into a cdylib-only crate before another crate depends on this one.
#[cfg(not(target_arch = "wasm32"))]
mod native_export {
    struct AppSpec;

    impl nativeview::app::ReactiveAppSpec for AppSpec {
        fn create_surface(surface_id: nativeview::abi::SurfaceId) -> super::ReactiveSurface {
            super::ReactiveSurface::new(surface_id, super::App::new)
        }
    }

    type NativeApp = nativeview::app::ReactiveSurfaceApp<AppSpec>;
    nativeview::engine::export_nv_app!(NativeApp);
}

#[cfg(all(feature = "web", target_arch = "wasm32"))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web_main() {
    nativeview::backends::web_runtime::mount_reactive_app(App::new);
}
"#;

    let head_meta = nativeview_tables::document_head::DOCUMENT_HEAD_META.replace('\n', "\n  ");
    let index_html = format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  {head_meta}
  <title>{name}</title>
</head>
<body>
  <div id="nv-root"></div>
  <script type="module">
    import init from "./pkg/{lib_name}.js";
    init();
  </script>
</body>
</html>
"#
    );

    let cache_section = if cache_opts.no_cache {
        String::new()
    } else {
        format!(
            r#"
## Build Cache

When `kache` is installed, `nv dev` and `nv build` automatically enable the public read-only
`{DEFAULT_PUBLIC_OCI_REPOSITORY}` OCI Cargo build cache (no credentials required; opt out with
`NV_NO_REMOTE_CACHE=1`).

Run `nv cache setup` once to enable it globally for plain `cargo` commands as well.
"#
        )
    };

    let readme = format!(
        r#"# {name}

Standalone NativeView application scaffolded via `nv new app {name}`.

## Run

```bash
nv dev --web
nv build --target web
```
{cache_section}"#
    );

    let rust_toolchain_toml =
        render_rust_toolchain_toml(&resolved_pinned_rust_channel_with(env_lookup));

    fs::write(&cargo_toml_path, cargo_toml)
        .map_err(|e| format!("failed to write '{}': {e}", cargo_toml_path.display()))?;
    fs::write(dest_dir.join("nativeview.toml"), nv_toml)
        .map_err(|e| format!("failed to write nativeview.toml: {e}"))?;
    fs::write(dest_dir.join("rust-toolchain.toml"), rust_toolchain_toml)
        .map_err(|e| format!("failed to write rust-toolchain.toml: {e}"))?;
    if let Some(ref spec) = cache_spec {
        write_kache_config(&dest_dir.join(".kache.toml"), spec)?;
    }
    fs::write(dest_dir.join("src/lib.rs"), lib_rs)
        .map_err(|e| format!("failed to write src/lib.rs: {e}"))?;
    fs::write(dest_dir.join("web/index.html"), index_html)
        .map_err(|e| format!("failed to write web/index.html: {e}"))?;
    fs::write(dest_dir.join("README.md"), readme)
        .map_err(|e| format!("failed to write README.md: {e}"))?;

    println!("Created NativeView app '{name}' in {}", dest_dir.display());
    println!("Next steps:\n  cd {}\n  nv dev --web", dest_dir.display());
    Ok(())
}

fn format_sdk_version_req(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with(['=', '^', '~', '>', '<', '*']) {
        trimmed.to_owned()
    } else {
        format!("={trimmed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    fn mk_tmp(tag: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "nv-new-app-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn scaffolds_valid_standalone_external_app_with_pinned_toolchain() {
        let tmp = mk_tmp("basic");
        scaffold_external_app_with_options(
            &tmp,
            "demo-app",
            "0.1.0",
            &ScaffoldCacheOptions::default(),
            &|_| None,
        )
        .expect("scaffold app");
        let cargo = fs::read_to_string(tmp.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("name = \"demo-app\""));
        assert!(cargo.contains("nativeview = { version = \"=0.1.0\""));
        assert!(cargo.contains("web = [\"nativeview/web\""));
        assert!(tmp.join("nativeview.toml").is_file());
        let toolchain = fs::read_to_string(tmp.join("rust-toolchain.toml")).unwrap();
        assert!(
            toolchain.contains(&format!("channel = \"{}\"", crate::cache::PINNED_RUST_CHANNEL)),
            "{toolchain}"
        );
        assert!(
            toolchain.contains("targets = [\"wasm32-unknown-unknown\"]"),
            "{toolchain}"
        );
        assert!(!tmp.join(".kache.toml").exists());
        let manifest = nativeview_cli::manifest::NvManifest::load_for_dir(&tmp)
            .expect("scaffolded nativeview.toml must parse cleanly");
        assert_eq!(manifest.app.id.as_deref(), Some("com.example.demo-app"));
        let lib_rs = fs::read_to_string(tmp.join("src/lib.rs")).unwrap();
        assert!(lib_rs.contains("ReactiveAppSpec"));
        assert!(lib_rs.contains("ReactiveSurfaceApp"));
        assert!(lib_rs.contains("mount_reactive_app"));
        assert!(lib_rs.contains("view!"));
        assert!(tmp.join("web/index.html").is_file());
        let readme = fs::read_to_string(tmp.join("README.md")).unwrap();
        assert!(readme.contains("ghcr.io/nativeview/kache-cache"), "{readme}");
        assert!(readme.contains("nv cache setup"), "{readme}");
        let _ = fs::remove_dir_all(&tmp);

        let tmp_no_cache = mk_tmp("no-cache");
        scaffold_external_app_with_options(
            &tmp_no_cache,
            "quiet-app",
            "0.1.0",
            &ScaffoldCacheOptions {
                no_cache: true,
                ..ScaffoldCacheOptions::default()
            },
            &|k| match k {
                "NV_CACHE_ENDPOINT" => Some("https://env-cdn.example.test".into()),
                "NV_CACHE_BUCKET" => Some("nv-env-cdn".into()),
                _ => None,
            },
        )
        .expect("scaffold app with --no-cache");
        assert!(!tmp_no_cache.join(".kache.toml").exists());
        let no_cache_readme = fs::read_to_string(tmp_no_cache.join("README.md")).unwrap();
        assert!(!no_cache_readme.contains("kache-cache"), "{no_cache_readme}");
        assert!(!no_cache_readme.contains("nv cache setup"), "{no_cache_readme}");
        let _ = fs::remove_dir_all(&tmp_no_cache);
    }

    #[test]
    fn scaffolds_readonly_kache_toml_from_flags_or_env_and_rejects_partial() {
        let tmp_flags = mk_tmp("flags");
        let opts = ScaffoldCacheOptions {
            endpoint: Some("https://cdn.example.test".into()),
            bucket: Some("nv-cdn".into()),
            region: None,
            prefix: None,
            no_cache: false,
        };
        scaffold_external_app_with_options(&tmp_flags, "demo-app", "0.1.0", &opts, &|_| None)
            .expect("scaffold with cache flags");
        let kache_toml = fs::read_to_string(tmp_flags.join(".kache.toml")).unwrap();
        assert!(kache_toml.contains("remote_readonly = true"), "{kache_toml}");
        assert!(kache_toml.contains("bucket = \"nv-cdn\""), "{kache_toml}");
        assert!(kache_toml.contains("endpoint = \"https://cdn.example.test\""), "{kache_toml}");
        let _ = fs::remove_dir_all(&tmp_flags);

        let tmp_env = mk_tmp("env");
        scaffold_external_app_with_options(
            &tmp_env,
            "demo-env",
            "0.1.0",
            &ScaffoldCacheOptions::default(),
            &|k| match k {
                "NV_CACHE_ENDPOINT" => Some("https://env-cdn.example.test".into()),
                "NV_CACHE_BUCKET" => Some("nv-env-cdn".into()),
                "NV_PINNED_RUST_CHANNEL" => Some("1.99.0".into()),
                _ => None,
            },
        )
        .expect("scaffold with cache env");
        let toolchain = fs::read_to_string(tmp_env.join("rust-toolchain.toml")).unwrap();
        assert!(toolchain.contains("channel = \"1.99.0\""), "{toolchain}");
        let kache_toml = fs::read_to_string(tmp_env.join(".kache.toml")).unwrap();
        assert!(kache_toml.contains("remote_readonly = true"));
        assert!(kache_toml.contains("bucket = \"nv-env-cdn\""));
        let _ = fs::remove_dir_all(&tmp_env);

        let tmp_partial = mk_tmp("partial");
        let partial_opts = ScaffoldCacheOptions {
            endpoint: Some("https://cdn.example.test".into()),
            bucket: None,
            region: None,
            prefix: None,
            no_cache: false,
        };
        let err = scaffold_external_app_with_options(
            &tmp_partial,
            "demo-partial",
            "0.1.0",
            &partial_opts,
            &|_| None,
        )
        .expect_err("must reject partial cache configuration");
        assert!(err.contains("NV_CACHE_BUCKET"), "{err}");
        assert!(!tmp_partial.exists(), "must not create files on validation error");

        let tmp_region_only = mk_tmp("region-only");
        let region_only = ScaffoldCacheOptions {
            endpoint: None,
            bucket: None,
            region: Some("us-east-1".into()),
            prefix: None,
            no_cache: false,
        };
        let err_region = scaffold_external_app_with_options(
            &tmp_region_only,
            "demo-region",
            "0.1.0",
            &region_only,
            &|_| None,
        )
        .expect_err("must reject --cache-region without endpoint/bucket");
        assert!(err_region.contains("NV_CACHE_ENDPOINT"), "{err_region}");
        assert!(err_region.contains("NV_CACHE_BUCKET"), "{err_region}");
        assert!(!tmp_region_only.exists());

        let tmp_prefix_only = mk_tmp("prefix-only");
        let prefix_only = ScaffoldCacheOptions {
            endpoint: None,
            bucket: None,
            region: None,
            prefix: Some("custom/v1".into()),
            no_cache: false,
        };
        let err_prefix = scaffold_external_app_with_options(
            &tmp_prefix_only,
            "demo-prefix",
            "0.1.0",
            &prefix_only,
            &|_| None,
        )
        .expect_err("must reject --cache-prefix without endpoint/bucket");
        assert!(err_prefix.contains("NV_CACHE_ENDPOINT"), "{err_prefix}");
        assert!(err_prefix.contains("NV_CACHE_BUCKET"), "{err_prefix}");
        assert!(!tmp_prefix_only.exists());
    }
}
