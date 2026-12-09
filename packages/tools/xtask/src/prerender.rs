//! `nv prerender` — Generic build-time Frame-0 `frame0.nv02` pre-baker for any native NV `cdylib`.
//!
//! Loads **any** `NvApp` `cdylib` exporting `nv_get_interface` — either directly via `--dylib`
//! or built via Cargo (`--package` / `--manifest-path`) — dispatches the target viewport layout,
//! renders Frame 0 (`FrameId(1)`), encodes its `NodeStore` into a `Frame0File` (`frame0.nv02` =
//! `NV02` keyframe + 40-byte footer), validates it via both `Frame0File::read_and_validate_bytes`
//! and a cold `StoreWireReplica<HeadlessBackend>` boot, and writes it atomically.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs, ROOT_NODE_ID};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::CosmicTextEngine;
use nativeview_engine::loader::HotAppInstance;
use nativeview_engine::{Frame0File, Frame0Meta, StoreBackend, StoreWireReplica, Viewport};
use nativeview_layout::TextMeasurer;
use nativeview_tables::tables::{core_realization_order, core_tables_schema_hash, register_core_tables};

use nativeview_cli::cargo_env;

/// Options passed to `nv prerender`.
#[derive(Debug, Clone)]
pub struct PrerenderOptions {
    pub dylib: Option<PathBuf>,
    pub package: Option<String>,
    pub manifest_path: Option<PathBuf>,
    pub release: bool,
    pub out: PathBuf,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub app_build_id: u64,
    pub env_hash: u64,
}

/// Summary returned after pre-baking a `frame0.nv02` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrerenderReport {
    pub source: String,
    pub dylib_path: PathBuf,
    pub table_schema_hash: u64,
    pub app_build_id: u64,
    pub env_hash: u64,
    pub node_count: usize,
    pub byte_len: usize,
    pub elapsed_us: u64,
}

fn resolve_prerender_dylib(opts: &PrerenderOptions) -> Result<(String, PathBuf), String> {
    if let Some(path) = &opts.dylib {
        if opts.package.is_some() || opts.manifest_path.is_some() {
            return Err(
                "--dylib cannot be combined with --package or --manifest-path".to_owned(),
            );
        }
        if !path.is_file() {
            return Err(format!(
                "specified --dylib does not exist or is not a file: '{}'",
                path.display()
            ));
        }
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| path.display().to_string());
        return Ok((label, path.clone()));
    }

    let built = cargo_env::build_package_cdylib(
        opts.package.as_deref(),
        opts.manifest_path.as_deref(),
        opts.release,
        false,
    )?;
    Ok((built.package_name, built.dylib_path))
}

/// Loads `dylib_path` via [`HotAppInstance`], renders Frame 0 at `viewport`, encodes `Frame0File`
/// with `meta`, and round-trip validates the encoded bytes into a cold [`HeadlessBackend`].
pub fn prerender_dylib_bytes(
    dylib_path: &Path,
    viewport: Viewport,
    meta: Frame0Meta,
    measurer: Arc<dyn TextMeasurer>,
) -> Result<(Vec<u8>, usize), String> {
    register_core_tables();
    let mut app = HotAppInstance::load(dylib_path, SurfaceId::ROOT, 1, None)
        .map_err(|e| format!("failed to load cdylib '{}': {e}", dylib_path.display()))?;

    let mut layout_ev = EventBatchBuf::with_capacity(1, 0);
    layout_ev.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::ROOT, node: ROOT_NODE_ID, timestamp: TimestampUs::ZERO, x: 0.0, y: 0.0, width: viewport.width, height: viewport.height });
    let _ = app.dispatch_events(layout_ev.as_validated());

    let mut backend = HeadlessBackend::new();
    backend.set_text_measurer(Arc::clone(&measurer));
    backend.set_viewport(SurfaceId::ROOT, viewport);
    let mut replica = StoreWireReplica::new(backend, core_realization_order());

    let frame1 = app.render(FrameId(1));
    if frame1.is_empty() {
        return Err(format!(
            "app cdylib '{}' rendered an empty Frame-0 payload",
            dylib_path.display()
        ));
    }
    replica
        .submit_nv02_frame(frame1)
        .map_err(|e| format!("failed to render Frame-0 NV02: {e}"))?;

    let expected_live_nodes = replica.store().stats().live_nodes;
    let buf = Frame0File::encode(replica.store(), meta)
        .map_err(|e| format!("failed to encode Frame-0 NV02: {e}"))?;

    // Single-pass XXH64 + envelope validation and cold replica boot before writing to disk.
    let mut verify_backend = HeadlessBackend::new();
    verify_backend.set_text_measurer(measurer);
    verify_backend.set_viewport(SurfaceId::ROOT, viewport);
    let mut verify_replica = StoreWireReplica::new(verify_backend, core_realization_order());
    let (boot_footer, _) = Frame0File::boot_bytes_into_replica(&buf, meta, &mut verify_replica)
        .map_err(|e| format!("generated frame0.nv02 failed cold replica boot: {e}"))?;
    let booted_live_nodes = verify_replica.store().stats().live_nodes;
    if boot_footer.node_count as usize != booted_live_nodes
        || boot_footer.node_count as usize != expected_live_nodes
    {
        return Err(format!(
            "frame0 node_count mismatch after cold boot (footer={}, booted={}, encoded={})",
            boot_footer.node_count, booted_live_nodes, expected_live_nodes
        ));
    }

    Ok((buf, booted_live_nodes))
}

/// Prerenders Frame 0 for any native NV `cdylib` (`--dylib`, `--package`, or `--manifest-path`),
/// validates it via `Frame0File::read_and_validate_bytes` + cold replica boot, and atomically
/// writes `frame0.nv02` to `opts.out`.
pub fn prerender_app_to_file(opts: &PrerenderOptions) -> Result<PrerenderReport, String> {
    if !opts.width.is_finite() || opts.width <= 0.0 {
        return Err(format!("invalid --width: {}", opts.width));
    }
    if !opts.height.is_finite() || opts.height <= 0.0 {
        return Err(format!("invalid --height: {}", opts.height));
    }
    if !opts.scale.is_finite() || opts.scale <= 0.0 {
        return Err(format!("invalid --scale: {}", opts.scale));
    }

    let viewport = Viewport {
        width: opts.width,
        height: opts.height,
        scale_factor: opts.scale,
    };
    let (source, dylib_path) = resolve_prerender_dylib(opts)?;
    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(opts.app_build_id),
        env_hash: opts.env_hash,
    };

    let t0 = Instant::now();
    let (buf, node_count) =
        prerender_dylib_bytes(&dylib_path, viewport, meta, CosmicTextEngine::shared())?;

    Frame0File::save_bytes(&opts.out, &buf)
        .map_err(|e| format!("failed to write '{}': {e}", opts.out.display()))?;

    Ok(PrerenderReport {
        source,
        dylib_path,
        table_schema_hash: meta.table_schema_hash,
        app_build_id: meta.app_build_id.0,
        env_hash: meta.env_hash,
        node_count,
        byte_len: buf.len(),
        elapsed_us: t0.elapsed().as_micros() as u64,
    })
}

pub fn cmd_prerender(opts: PrerenderOptions) {
    match prerender_app_to_file(&opts) {
        Ok(report) => {
            println!(
                "Prerendered {} ({}) Frame-0 NV02 -> {} ({} nodes, {} bytes, build_id={}, env_hash={}, {} us)",
                report.source,
                report.dylib_path.display(),
                opts.out.display(),
                report.node_count,
                report.byte_len,
                report.app_build_id,
                report.env_hash,
                report.elapsed_us
            );
        }
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_opts() -> PrerenderOptions {
        PrerenderOptions {
            dylib: None,
            package: None,
            manifest_path: None,
            release: false,
            out: std::env::temp_dir().join(format!(
                "nv_cli_prerender_unit_{}.nv02",
                std::process::id()
            )),
            width: 1280.0,
            height: 800.0,
            scale: 1.0,
            app_build_id: 0,
            env_hash: 0,
        }
    }

    #[test]
    fn prerender_rejects_invalid_dimensions_missing_sources_and_non_dylib_files() {
        for (w, h, s, needle) in [
            (0.0, 800.0, 1.0, "--width"),
            (-10.0, 800.0, 1.0, "--width"),
            (f32::NAN, 800.0, 1.0, "--width"),
            (1280.0, 0.0, 1.0, "--height"),
            (1280.0, f32::INFINITY, 1.0, "--height"),
            (1280.0, 800.0, 0.0, "--scale"),
            (1280.0, 800.0, -2.0, "--scale"),
        ] {
            let mut opts = base_opts();
            opts.width = w;
            opts.height = h;
            opts.scale = s;
            let err = prerender_app_to_file(&opts).unwrap_err();
            assert!(err.contains(needle), "expected {needle} in '{err}'");
        }

        // Missing source selection.
        let err = prerender_app_to_file(&base_opts()).unwrap_err();
        assert!(err.contains("--dylib") && err.contains("--package"), "{err}");

        // Missing dylib file.
        let mut missing_dylib = base_opts();
        missing_dylib.dylib = Some(PathBuf::from("/nonexistent/libfake_nv_app.dylib"));
        let err = prerender_app_to_file(&missing_dylib).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");

        // Conflicting --dylib + --package.
        let mut conflict = base_opts();
        conflict.dylib = Some(PathBuf::from("/tmp/libfoo.dylib"));
        conflict.package = Some("foo".into());
        let err = prerender_app_to_file(&conflict).unwrap_err();
        assert!(err.contains("cannot be combined"), "{err}");

        // Existing file that is not a valid shared library returns a clean load error.
        let bogus = std::env::temp_dir().join(format!(
            "nv_cli_prerender_bogus_{}.dylib",
            std::process::id()
        ));
        std::fs::write(&bogus, b"not a real shared library").unwrap();
        let mut bogus_opts = base_opts();
        bogus_opts.dylib = Some(bogus.clone());
        let err = prerender_app_to_file(&bogus_opts).unwrap_err();
        let _ = std::fs::remove_file(&bogus);
        assert!(err.contains("failed to load cdylib"), "{err}");
    }
}
