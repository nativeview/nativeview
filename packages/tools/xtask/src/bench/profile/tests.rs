use super::*;

#[test]
fn bench_helpers_generate_valid_initial_and_incremental_buffers_across_edge_cases() {
    let mut feed0 = BenchFeedSource::new(0);
    let empty_init = feed0.build_initial_frame();
    assert_eq!(&empty_init[0..4], b"NV02");
    let empty_patch = feed0.build_incremental_frame(2);
    assert_eq!(&empty_patch[0..4], b"NV02");

    let mut feed3 = BenchFeedSource::new(3);
    let init3 = feed3.build_initial_frame();
    let mut headless = StoreWireReplica::new(HeadlessBackend::new(), core_realization_order());
    let mut skia = StoreWireReplica::new(SkiaBackend::new(), core_realization_order());
    let mut web = StoreWireReplica::new(WebBackend::new(), core_realization_order());
    headless
        .backend_mut()
        .set_viewport(SurfaceId::ROOT, Viewport::default());
    skia.backend_mut()
        .set_viewport(SurfaceId::ROOT, Viewport::default());
    web.backend_mut()
        .set_viewport(SurfaceId::ROOT, Viewport::default());

    headless.submit_nv02_frame(&init3).expect("headless init");
    skia.submit_nv02_frame(&init3).expect("skia init");
    web.submit_nv02_frame(&init3).expect("web init");
    assert_eq!(web.store().live_nodes().count(), 1 + 3 * 2);

    let patch3 = feed3.build_incremental_frame(2);
    headless.submit_nv02_frame(&patch3).expect("headless patch");
    web.submit_nv02_frame(&patch3).expect("web patch");
    assert!(web.backend().render_html(web.store()).contains("Frame 2"));

    let mut feed50 = BenchFeedSource::new(50);
    let _ = feed50.build_initial_frame();
    let patch50 = feed50.build_incremental_frame(5);
    assert_eq!(&patch50[0..4], b"NV02");
}

#[test]
fn run_backend_bench_writes_valid_chrome_trace_json() {
    let trace_path = std::env::temp_dir().join(format!(
        "nv-cli-bench-test-{}.trace.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&trace_path);

    run_backend_bench(HeadlessBackend::new(), 12, 4, Some(&trace_path));
    let raw = std::fs::read_to_string(&trace_path).expect("trace file written");
    let _ = std::fs::remove_file(&trace_path);

    let events: Vec<serde_json::Value> =
        serde_json::from_str(&raw).expect("valid Chrome trace JSON");
    assert_eq!(events.len(), 4 * 6);
}

#[test]
fn maxrss_normalization_handles_apple_bytes_linux_kib_and_edge_cases() {
    assert_eq!(normalize_maxrss_to_bytes(16_777_216, true), 16_777_216);
    assert_eq!(normalize_maxrss_to_bytes(16_384, false), 16_777_216);
    assert_eq!(normalize_maxrss_to_bytes(0, true), 0);
    assert_eq!(normalize_maxrss_to_bytes(0, false), 0);
    assert_eq!(normalize_maxrss_to_bytes(-42, true), 0);
    assert_eq!(normalize_maxrss_to_bytes(-42, false), 0);
    assert_eq!(normalize_maxrss_to_bytes(i64::MAX, false), u64::MAX);
    assert_eq!(
        format_bytes_kib_mib(1_048_576),
        "1.00 MiB (1024.0 KiB, 1048576 B)"
    );
}

#[test]
fn peak_rss_and_cold_init_measurements_succeed_on_host_platform() {
    #[cfg(unix)]
    {
        let rss = peak_rss_bytes().expect("getrusage must succeed on unix");
        assert!(rss > 0, "peak RSS must be non-zero");
        assert!(
            rss < 64 * 1024 * 1024 * 1024,
            "peak RSS ({rss} B) looks unnormalized"
        );
    }

    let samples = measure_cold_init_latencies();
    assert_eq!(samples.len(), 3);
    assert!(samples.iter().all(|s| s.frame0_bytes > 0));
}

#[test]
fn collect_artifact_sizes_discovers_existing_binaries_and_ignores_missing() {
    let root = std::env::temp_dir().join(format!(
        "nv-cli-artifacts-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let release_dir = root.join("target/release");
    let bundle_dir = root.join("hosts/web-shell/pkg/studio");
    let wasm_dir = bundle_dir.join("0123456789abcdef");
    std::fs::create_dir_all(&release_dir).expect("mkdir release");
    std::fs::create_dir_all(&wasm_dir).expect("mkdir wasm");

    let fake_exe = root.join("nv-fake");
    let fake_dylib = release_dir.join(dylib_filename("nativeview_example_kitchen_sink"));
    let fake_wasm = wasm_dir.join("nativeview_web_shell_bg.wasm");
    std::fs::write(&fake_exe, vec![0u8; 4096]).expect("write exe");
    std::fs::write(&fake_dylib, vec![1u8; 8192]).expect("write dylib");
    std::fs::write(&fake_wasm, vec![2u8; 2048]).expect("write wasm");
    std::fs::write(
        bundle_dir.join("manifest.json"),
        r#"{"js":"0123456789abcdef/nativeview_web_shell.js","wasm":"0123456789abcdef/nativeview_web_shell_bg.wasm"}"#,
    )
    .expect("write manifest");
    std::fs::create_dir_all(root.join("hosts/web-shell/pkg/counter")).expect("mkdir counter");
    std::fs::write(
        root.join("hosts/web-shell/pkg/counter/nativeview_web_shell_bg.wasm"),
        vec![3u8; 1024],
    )
    .expect("write counter");

    let found = collect_artifact_sizes(&root, &root.join("target"), Some(&fake_exe));
    assert_eq!(found.len(), 3);
    assert_eq!(found[0].bytes, 4096);
    assert!(found.iter().any(|a| a.bytes == 8192));
    assert!(found.iter().any(|a| a.bytes == 2048));

    let custom_target = root.join("custom-target");
    let custom_debug = custom_target.join("debug");
    std::fs::create_dir_all(&custom_debug).expect("mkdir debug");
    let custom_dylib = custom_debug.join(dylib_filename("nativeview_studio_workspace"));
    std::fs::write(&custom_dylib, vec![4u8; 12_288]).expect("write studio");
    let custom_found = collect_artifact_sizes(&root, &custom_target, Some(&fake_exe));
    let _ = std::fs::remove_dir_all(&root);

    assert_eq!(custom_found.len(), 3);
    assert!(custom_found.iter().any(|a| a.bytes == 12_288));
}
