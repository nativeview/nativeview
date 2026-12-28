//! Zero-allocation steady-state wire dispatch & round-trip verification for `nativeview-icons`.

use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, SliceWriter};
use nativeview_icons::direct::DirectIconsEngine;
use nativeview_icons::spec::wire::dispatch_icons_wire;
use nativeview_icons::spec::{
    IconPackBuildInput, IconPackInfo, IconRegistryHandle, IconSourceEntry, MemoryPressure,
    ResolvedIconData, NV_MOD_ICONS_METHOD_BUILD_PACK, NV_MOD_ICONS_METHOD_CREATE_REGISTRY,
    NV_MOD_ICONS_METHOD_DESTROY_REGISTRY, NV_MOD_ICONS_METHOD_INSPECT_PACK,
    NV_MOD_ICONS_METHOD_IS_DIRECTIONAL_NAME, NV_MOD_ICONS_METHOD_LIST_PACK_NAMES,
    NV_MOD_ICONS_METHOD_MOUNT_PACK, NV_MOD_ICONS_METHOD_RESOLVE, NV_MOD_ICONS_METHOD_SUGGEST,
    NV_MOD_ICONS_METHOD_TRIM_MEMORY, NV_MOD_ICONS_METHOD_UNMOUNT_PACK,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

const SEARCH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>"#;
const ARROW_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>"#;

#[test]
fn icons_wire_dispatch_roundtrips_all_methods_and_guards_zero_alloc_hot_paths() {
    let mut engine = DirectIconsEngine::new();

    // Positive control: CountingAlloc must observe heap allocations.
    let (_, probe) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe > 0, "CountingAlloc positive control must observe allocations");

    // 1. Build a binary NVIP pack over wire.
    let build_input = IconPackBuildInput {
        prefix: "lucide".to_owned(),
        license_spdx: "ISC".to_owned(),
        author: "Lucide".to_owned(),
        version: "1.0.0".to_owned(),
        include_names: true,
        icons: vec![
            IconSourceEntry {
                name: "search".to_owned(),
                svg_markup: SEARCH_SVG.to_owned(),
                flags: 0,
            },
            IconSourceEntry {
                name: "arrow-right".to_owned(),
                svg_markup: ARROW_SVG.to_owned(),
                flags: 1,
            },
        ],
    };
    let mut req = ByteWriter::new();
    build_input.encode(&mut req).unwrap();
    let mut pack_bytes = Vec::new();
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_BUILD_PACK, req.as_slice(), |reply| {
        pack_bytes.extend_from_slice(reply);
    })
    .unwrap();
    assert!(pack_bytes.starts_with(b"NVIP"));

    // 2. Inspect pack over wire.
    let mut info: Option<IconPackInfo> = None;
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_INSPECT_PACK, &pack_bytes, |reply| {
        let mut r = ByteReader::new(reply);
        info = Some(IconPackInfo::decode(&mut r).unwrap());
        r.finish().unwrap();
    })
    .unwrap();
    let info = info.unwrap();
    assert_eq!(info.prefix, "lucide");
    assert_eq!(info.icon_count, 2);
    assert!(info.has_names);

    // 3. Create registry handle, mount pack, list names, suggest, resolve.
    let mut reg_handle = IconRegistryHandle(0);
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_CREATE_REGISTRY, &[], |reply| {
        let mut r = ByteReader::new(reply);
        reg_handle = IconRegistryHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_ne!(reg_handle.raw(), 0);
    assert_eq!(engine.live_registry_count(), 1);

    req.clear();
    reg_handle.encode(&mut req).unwrap();
    req.put_bytes(&pack_bytes).unwrap();
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_MOUNT_PACK, req.as_slice(), |reply| {
        let mut r = ByteReader::new(reply);
        let mounted = IconPackInfo::decode(&mut r).unwrap();
        r.finish().unwrap();
        assert_eq!(mounted.prefix, "lucide");
    })
    .unwrap();

    req.clear();
    reg_handle.encode(&mut req).unwrap();
    req.put_str("lucide").unwrap();
    let mut names = Vec::new();
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_LIST_PACK_NAMES, req.as_slice(), |reply| {
        let mut r = ByteReader::new(reply);
        names = Vec::<String>::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    names.sort();
    assert_eq!(names, vec!["arrow-right", "search"]);

    req.clear();
    reg_handle.encode(&mut req).unwrap();
    req.put_str("lucide").unwrap();
    req.put_str("serch").unwrap();
    req.put_u32(3).unwrap();
    let mut suggestions = Vec::new();
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_SUGGEST, req.as_slice(), |reply| {
        let mut r = ByteReader::new(reply);
        suggestions = Vec::<String>::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_eq!(suggestions, vec!["search"]);

    req.clear();
    reg_handle.encode(&mut req).unwrap();
    req.put_str("lucide:arrow-right").unwrap();
    req.put_f32(24.0).unwrap();
    req.put_f32(24.0).unwrap();
    Some(0x38BD_F8FFu32).encode(&mut req).unwrap();
    let mut resolved: Option<ResolvedIconData> = None;
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_RESOLVE, req.as_slice(), |reply| {
        let mut r = ByteReader::new(reply);
        resolved = Option::<ResolvedIconData>::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    let resolved = resolved.expect("resolved icon");
    assert!(resolved.mirror_rtl);
    assert!(!resolved.svg_words.is_empty());
    assert!(resolved.inline_svg.starts_with("<svg "));
    assert!(resolved.inline_svg.contains("#38bdf8"));

    // 4. Steady-state zero-alloc hot paths: `is_directional_name` + `trim_memory(Moderate)` +
    //    `unmount_pack` miss on pre-encoded stack buffers.
    let mut stack_buf = [0u8; 64];
    let trim_len = {
        let mut w = SliceWriter::new(&mut stack_buf);
        reg_handle.encode(&mut w).unwrap();
        MemoryPressure::Moderate.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut got_dir = false;
    let mut evicted = 99u32;
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            dispatch_icons_wire(
                &mut engine,
                NV_MOD_ICONS_METHOD_IS_DIRECTIONAL_NAME,
                b"chevron-right",
                |reply| {
                    let mut r = ByteReader::new(reply);
                    got_dir = bool::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
            dispatch_icons_wire(
                &mut engine,
                NV_MOD_ICONS_METHOD_TRIM_MEMORY,
                &stack_buf[..trim_len],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    evicted = u32::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(allocs, 0, "icons sync scalar wire paths must allocate 0 bytes");
    assert!(got_dir);
    assert_eq!(evicted, 0);

    // 5. Unmount + destroy registry + verify use-after-close rejected with NullHandle.
    req.clear();
    reg_handle.encode(&mut req).unwrap();
    req.put_str("lucide").unwrap();
    let mut unmounted = false;
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_UNMOUNT_PACK, req.as_slice(), |reply| {
        let mut r = ByteReader::new(reply);
        unmounted = bool::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert!(unmounted);

    req.clear();
    reg_handle.encode(&mut req).unwrap();
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_DESTROY_REGISTRY, req.as_slice(), |_| {}).unwrap();
    assert_eq!(engine.live_registry_count(), 0);
    assert!(dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_DESTROY_REGISTRY, req.as_slice(), |_| {}).is_err());
    assert!(dispatch_icons_wire(&mut engine, 9999, &[], |_| unreachable!()).is_err());
}

#[test]
fn icons_direct_build_pack_leaves_svg_thread_local_cache_untouched() {
    use nativeview_svg::SvgPicture;

    const HOST_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 3L21 21"/></svg>"#;
    const PACK_ONLY_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 20L22 4"/></svg>"#;

    // 1. Warm HOST_SVG in the per-thread SVG cache.
    let _ = SvgPicture::from_markup(HOST_SVG).expect("warm host svg");
    let (_, warm_before) = count_allocs(|| SvgPicture::from_markup(HOST_SVG).expect("cached"));
    assert_eq!(warm_before, 0, "HOST_SVG must be cached before build_pack");

    // 2. Build a pack with 300 distinct SVG icons via DirectIconsEngine::build_pack.
    let mut icons = Vec::with_capacity(301);
    icons.push(IconSourceEntry {
        name: "pack-only".to_owned(),
        svg_markup: PACK_ONLY_SVG.to_owned(),
        flags: 0,
    });
    for i in 0..300 {
        icons.push(IconSourceEntry {
            name: format!("g-{i}"),
            svg_markup: format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M{i} 1L20 20"/></svg>"#
            ),
            flags: 0,
        });
    }
    let build_input = IconPackBuildInput {
        prefix: "guest".to_owned(),
        license_spdx: "MIT".to_owned(),
        author: "Guest".to_owned(),
        version: "1.0.0".to_owned(),
        include_names: false,
        icons,
    };
    let mut engine = DirectIconsEngine::new();
    let mut req = ByteWriter::new();
    build_input.encode(&mut req).unwrap();
    let mut pack_bytes = Vec::new();
    dispatch_icons_wire(&mut engine, NV_MOD_ICONS_METHOD_BUILD_PACK, req.as_slice(), |reply| {
        pack_bytes.extend_from_slice(reply);
    })
    .unwrap();
    assert!(pack_bytes.starts_with(b"NVIP"));

    // 3. HOST_SVG must still be cached (0 allocs -> build_pack did not evict host entries).
    let (_, warm_after) = count_allocs(|| SvgPicture::from_markup(HOST_SVG).expect("still cached"));
    assert_eq!(warm_after, 0, "icons build_pack must not evict host SVG TLS cache entries");

    // 4. PACK_ONLY_SVG must NOT be cached (cold parse -> build_pack did not populate TLS cache).
    let (_, cold_pack) = count_allocs(|| SvgPicture::from_markup(PACK_ONLY_SVG).expect("cold parse"));
    assert!(cold_pack > 0, "icons build_pack must not insert guest SVGs into TLS cache");
}
