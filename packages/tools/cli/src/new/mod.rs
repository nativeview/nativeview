//! `nv new app <name>` & `nv init` — external consumer app scaffolder using crates.io `nativeview`.

mod basic;
mod desktop_workspace;
mod fullstack_docker;
mod mobile_consumer;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Subcommand, ValueEnum};

use crate::cache::{
    render_rust_toolchain_toml, resolve_remote_cache_spec, resolved_pinned_rust_channel_with,
    write_kache_config, SetupSpecInput, DEFAULT_PUBLIC_OCI_REPOSITORY, ENV_CACHE_BUCKET,
    ENV_CACHE_ENDPOINT,
};
use crate::cargo_env::sdk::CLI_VERSION;

/// Built-in starter templates for `nv new app <name> --template <TEMPLATE>` and `nv init --template <TEMPLATE>`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AppTemplate {
    /// Minimal cross-platform counter starter app.
    #[default]
    Basic,
    /// Multi-pane desktop workspace with sidebar, command palette, shortcuts, theme polarity, and native chrome.
    #[value(name = "desktop-workspace")]
    DesktopWorkspace,
    /// Mobile consumer app with safe-area tabs, bottom sheet, haptics, gestures, and iOS/Android manifest config.
    #[value(name = "mobile-consumer")]
    MobileConsumer,
    /// Standalone fullstack SSR + background worker server with multi-stage Dockerfile, `/healthz`, and SIGTERM shutdown.
    #[value(name = "fullstack-docker")]
    FullstackDocker,
}

impl AppTemplate {
    pub(crate) const fn slug(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::DesktopWorkspace => "desktop-workspace",
            Self::MobileConsumer => "mobile-consumer",
            Self::FullstackDocker => "fullstack-docker",
        }
    }

    pub(crate) const fn next_steps_cmd(self) -> &'static str {
        match self {
            Self::Basic | Self::DesktopWorkspace | Self::MobileConsumer => "nv dev --web",
            Self::FullstackDocker => "cargo run --features server",
        }
    }
}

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
        /// Starter template to scaffold.
        #[arg(long, value_enum, default_value_t = AppTemplate::Basic)]
        template: AppTemplate,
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
            template,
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
            scaffold_template_with_options(
                &dest,
                &name,
                template,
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
    template: AppTemplate,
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
    if let Err(err) = scaffold_template_with_options(
        &cwd,
        &app_name,
        template,
        sdk_version,
        &cache_opts,
        &|k| env::var(k).ok(),
    ) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

pub(crate) struct TemplateContext<'a> {
    pub name: &'a str,
    pub lib_name: String,
    pub app_id: String,
    pub url_scheme: String,
    pub sdk_req: String,
    pub head_meta: String,
    pub cache_section: String,
    pub rust_channel: String,
}

pub(crate) struct TemplateFile {
    pub rel_path: &'static str,
    pub contents: String,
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

#[cfg(test)]
pub(crate) fn scaffold_external_app_with_options(
    dest_dir: &Path,
    name: &str,
    sdk_version: &str,
    cache_opts: &ScaffoldCacheOptions,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    scaffold_template_with_options(
        dest_dir,
        name,
        AppTemplate::Basic,
        sdk_version,
        cache_opts,
        env_lookup,
    )
}

pub(crate) fn scaffold_template_with_options(
    dest_dir: &Path,
    name: &str,
    template: AppTemplate,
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

    let cargo_toml_path = dest_dir.join("Cargo.toml");
    if cargo_toml_path.exists() {
        return Err(format!(
            "refusing to overwrite existing '{}'",
            cargo_toml_path.display()
        ));
    }

    let lib_name = name.replace('-', "_");
    let id_slug = name.replace('_', "-").trim_matches('-').to_owned();
    let app_id = format!("com.example.{id_slug}");
    let url_scheme = format!("nv-{id_slug}");
    let sdk_req = format_sdk_version_req(sdk_version);
    let head_meta = nativeview_abi::document_head::DOCUMENT_HEAD_META.replace('\n', "\n  ");
    let cache_section = render_cache_section(cache_opts.no_cache);
    let rust_channel = resolved_pinned_rust_channel_with(env_lookup);

    let ctx = TemplateContext {
        name,
        lib_name,
        app_id,
        url_scheme,
        sdk_req,
        head_meta,
        cache_section,
        rust_channel: rust_channel.clone(),
    };

    let files = match template {
        AppTemplate::Basic => basic::render(&ctx),
        AppTemplate::DesktopWorkspace => desktop_workspace::render(&ctx),
        AppTemplate::MobileConsumer => mobile_consumer::render(&ctx),
        AppTemplate::FullstackDocker => fullstack_docker::render(&ctx),
    };

    let rust_toolchain_toml = render_rust_toolchain_toml(&rust_channel);
    write_project_files(dest_dir, &files, &rust_toolchain_toml)?;
    if let Some(ref spec) = cache_spec {
        write_kache_config(&dest_dir.join(".kache.toml"), spec)?;
    }

    println!(
        "Created NativeView app '{name}' (template: {}) in {}",
        template.slug(),
        dest_dir.display()
    );
    println!(
        "Next steps:\n  cd {}\n  {}",
        dest_dir.display(),
        template.next_steps_cmd()
    );
    Ok(())
}

fn write_project_files(
    dest_dir: &Path,
    files: &[TemplateFile],
    rust_toolchain_toml: &str,
) -> Result<(), String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("failed to create '{}': {e}", dest_dir.display()))?;
    for file in files {
        let target = dest_dir.join(file.rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(&target, &file.contents)
            .map_err(|e| format!("failed to write '{}': {e}", target.display()))?;
    }
    let toolchain_path = dest_dir.join("rust-toolchain.toml");
    fs::write(&toolchain_path, rust_toolchain_toml)
        .map_err(|e| format!("failed to write '{}': {e}", toolchain_path.display()))?;
    Ok(())
}

/// The files of a template that runs on every target and needs nothing but `nativeview`.
fn starter_files(
    ctx: &TemplateContext,
    nv_toml: String,
    lib_rs: String,
    readme: String,
) -> Vec<TemplateFile> {
    let (name, lib_name, sdk_req) = (ctx.name, &ctx.lib_name, &ctx.sdk_req);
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
    [
        ("Cargo.toml", cargo_toml),
        ("nativeview.toml", nv_toml),
        ("src/lib.rs", lib_rs),
        ("web/index.html", render_web_index_html(ctx)),
        ("README.md", readme),
    ]
    .into_iter()
    .map(|(rel_path, contents)| TemplateFile { rel_path, contents })
    .collect()
}

pub(crate) fn render_web_index_html(ctx: &TemplateContext) -> String {
    let head_meta = &ctx.head_meta;
    let name = ctx.name;
    let lib_name = &ctx.lib_name;
    format!(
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
    )
}

fn render_cache_section(no_cache: bool) -> String {
    if no_cache {
        return String::new();
    }
    format!(
        r#"
## Build Cache

When `kache` is installed, `nv dev` and `nv build` automatically enable the public read-only
`{DEFAULT_PUBLIC_OCI_REPOSITORY}` OCI Cargo build cache (no credentials required; opt out with
`NV_NO_REMOTE_CACHE=1`).

Run `nv cache setup` once to enable it globally for plain `cargo` commands as well.
"#
    )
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
mod tests;
