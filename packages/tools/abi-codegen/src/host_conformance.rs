//! Evaluates the host conformance spec (`nativeview-host-conformance`,
//! [INV:host-conformance-single-source]) into the plain data `nativeview-codegen` renders for the C++,
//! Java, and JS host runners. Nothing here decides a verdict.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::mem::size_of;
use std::rc::Rc;

use nativeview_abi::table::{NV_ROW_INDEX_PAGE_LEN, NvTableView};
use nativeview_abi::{
    EventBatchBuf, FrameId, Key64, NodeId, NvLayoutRect, NvNodeRow, NvOverlayItem,
    NvParagraphSpan, NvParamOverride, NvSceneFact, NvSceneView, NvScrollOffset, NvTextRun,
    SceneFact, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_codec::ByteWriter;
use nativeview_codegen::abi::jni_frame;
use nativeview_codegen::{
    ConformanceCase, ConformanceCheck, GeneratedFile, HostConformanceVectors, MenuItemId,
    PackDirectConformanceVectors, PackDirectExpectedMenuItem, PayloadByteLen,
};
use nativeview_engine::Viewport;
use nativeview_host_conformance::{
    CaseVector, Check, FRAME_TOLERANCE, Host, PIXEL_TOLERANCE, SKIPS, Skip, WATCHED_EVENTS, cases,
    direct_pack_vectors, pack_cases,
};
use nativeview_store::ResourceId;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SceneReadGuard};

pub(crate) fn host_conformance_vectors() -> Result<HostConformanceVectors, String> {
    vectors_from_cases(cases(), SKIPS)
}

pub(crate) fn pack_conformance_vectors() -> Result<HostConformanceVectors, String> {
    vectors_from_cases(pack_cases(), &[])
}

pub(crate) fn pack_direct_files(
    specs: &[nativeview_codegen::SpecCrate],
) -> Result<Vec<GeneratedFile>, String> {
    let headers = ["clipboard", "desktop-menu", "filesystem", "linking", "system-env"]
        .map(|module| {
            specs
                .iter()
                .find(|s| s.cap_dir == module)
                .and_then(|s| s.cxx_abi_header_rel.as_deref())
                .ok_or_else(|| {
                    format!("pack direct conformance: missing generated ABI header for {module}")
                })
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    nativeview_codegen::generate_pack_direct_conformance_files(
        &pack_direct_conformance_vectors(),
        &headers,
    )
    .map_err(|e| format!("pack direct conformance codegen failed: {e}"))
}

fn pack_direct_conformance_vectors() -> PackDirectConformanceVectors {
    let v = direct_pack_vectors();
    let map_item = |e: nativeview_host_conformance::ExpectedMenuItem| PackDirectExpectedMenuItem {
        item_id: MenuItemId(e.item_id),
        label: e.label,
        enabled: e.enabled,
        checked: e.checked,
    };
    PackDirectConformanceVectors {
        hosts: Host::ALL.iter().map(|h| h.id()).collect(),
        menu_items_wire: v.menu_items_wire,
        menu_patch_wire: v.menu_patch_wire,
        invalid_menu_wires: v.invalid_menu_wires,
        expected_menu_initial: v.expected_menu_initial.into_iter().map(map_item).collect(),
        expected_menu_patched: v.expected_menu_patched.into_iter().map(map_item).collect(),
        clipboard_utf8_bytes: v.clipboard_utf8.as_bytes().to_vec(),
        clipboard_large_len: PayloadByteLen(v.clipboard_large_len),
        clipboard_nul_bytes: v.clipboard_nul.to_vec(),
        standard_path_kinds: v.standard_path_kinds,
        linking_valid_url: v.linking_valid_url,
        linking_invalid_can_open_urls: v
            .linking_invalid_can_open_urls
            .into_iter()
            .map(|s| s.as_bytes().to_vec())
            .collect(),
        linking_blocked_open_url: v.linking_blocked_open_url,
    }
}

fn vectors_from_cases(
    input_cases: Vec<CaseVector>,
    skips: &[Skip],
) -> Result<HostConformanceVectors, String> {
    let mut out_cases = Vec::new();
    for c in input_cases {
        let (packed_jni_frames, checks) =
            pack_case_jni_frames(c.viewport.0, c.viewport.1, &c.frames, &c.checks)?;
        out_cases.push(ConformanceCase {
            name: c.name,
            width: c.viewport.0,
            height: c.viewport.1,
            checks,
            frames: c.frames,
            packed_jni_frames,
        });
    }
    Ok(HostConformanceVectors {
        cases: out_cases,
        skips: skips.iter().map(|s| (s.host.id(), s.case, s.reason)).collect(),
        hosts: Host::ALL.iter().map(|h| h.id()).collect(),
        frame_tolerance: FRAME_TOLERANCE,
        pixel_tolerance: PIXEL_TOLERANCE,
        watched_events: WATCHED_EVENTS.iter().map(|&e| e as u32).collect(),
    })
}

struct WireReplayApp {
    pending: Rc<RefCell<Option<Vec<u8>>>>,
    current: Vec<u8>,
}

impl RuntimeApp for WireReplayApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        let Some(bytes) = self.pending.borrow_mut().take() else {
            return AppFrame::Clean;
        };
        self.current = bytes;
        AppFrame::Wire(&self.current)
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        self.pending.borrow().is_some()
    }
}

/// Syncs `live_resources` with the currently live `FlatResource`s in `guard`: prunes released
/// IDs (which `SurfaceRuntime` omits from `dirty_resources`) and refreshes every dirty live ID.
fn sync_live_resources(
    guard: &SceneReadGuard<'_>,
    live_resources: &mut BTreeMap<u32, (u64, Vec<u8>)>,
) {
    live_resources.retain(|&rid, _| guard.resource_payload(ResourceId(rid)).is_some());
    let v = guard.view();
    let dirty_res: &[u32] = if v.dirty_resources.is_null() || v.dirty_resource_count == 0 {
        &[]
    } else {
        // SAFETY: `v.dirty_resources` covers `dirty_resource_count` u32 ids for the guard lifetime.
        unsafe { core::slice::from_raw_parts(v.dirty_resources, v.dirty_resource_count as usize) }
    };
    for &rid in dirty_res {
        if let Some((kind, bytes)) = guard.resource_payload(ResourceId(rid)) {
            live_resources.insert(rid, (kind.0, bytes.to_vec()));
        }
    }
}

/// Runs `frames` and `Check::Focus` transitions through a real `SurfaceRuntime` and packs each
/// published `NvSceneView` into the exact `NvJniFrame` `(header, slabs)` order.
///
/// Indices `0..frames.len()` hold each `Check::Frame(i)` snapshot; any `Check::Focus` that
/// dirties the published scene (e.g. `:focus` `StateRules` visual overrides) appends its
/// post-focus snapshot at `frames.len()..` and stores `packed_index + 1` in `check.value`.
fn pack_case_jni_frames(
    width: f32,
    height: f32,
    frames: &[Vec<u8>],
    checks: &[Check],
) -> Result<(Vec<Vec<u8>>, Vec<ConformanceCheck>), String> {
    let pending = Rc::new(RefCell::new(None));
    let app = WireReplayApp { pending: Rc::clone(&pending), current: Vec::new() };
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport { width, height, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    let mut packed: Vec<Vec<u8>> = vec![Vec::new(); frames.len()];
    let mut live_resources: BTreeMap<u32, (u64, Vec<u8>)> = BTreeMap::new();
    let mut out_checks = Vec::with_capacity(checks.len());
    let mut ts_us = 1u64;
    let mut evs = EventBatchBuf::new();

    for check in checks {
        let mut flat = flatten(check);
        match *check {
            Check::Frame(i) => {
                *pending.borrow_mut() = Some(frames[i as usize].clone());
                if i > 0 {
                    evs.clear();
                    evs.push_custom(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(ts_us), "flush", &[]);
                    ts_us += 1;
                    let _ = rt.dispatch_events(evs.as_validated()).expect("flush dispatch");
                }
                let _ = rt.tick(0.0).expect("conformance frame ticks cleanly");
                let guard = rt.acquire_scene().expect("conformance SurfaceRuntime scene acquires cleanly");
                sync_live_resources(&guard, &mut live_resources);
                packed[i as usize] = encode_jni_scene_view(guard.view(), &live_resources)?;
            }
            Check::Focus { node } => {
                let target = NodeId::from_raw_or_null(node);
                evs.clear();
                let dispatched = if !target.is_null() {
                    evs.push_focus(SurfaceId::ROOT, target, TimestampUs(ts_us));
                    true
                } else if let Some(prev) = rt.focused_node().expect("focused_node") {
                    evs.push_blur(SurfaceId::ROOT, prev, TimestampUs(ts_us));
                    true
                } else {
                    false
                };
                if dispatched {
                    ts_us += 1;
                    let _ = rt.dispatch_events(evs.as_validated()).expect("focus/blur dispatch");
                    if rt.tick(0.0).expect("post-focus tick") {
                        let guard = rt.acquire_scene().expect("post-focus acquire");
                        if guard.view().dirty_count > 0 {
                            sync_live_resources(&guard, &mut live_resources);
                            let idx = packed.len();
                            packed.push(encode_jni_scene_view(guard.view(), &live_resources)?);
                            flat.value = u32::try_from(idx + 1).expect("packed frame idx fits u32");
                        }
                    }
                }
            }
            _ => {}
        }
        out_checks.push(flat);
    }

    Ok((packed, out_checks))
}

/// # Safety
/// `ptr` must be valid for `count` contiguous `T` elements (or `count == 0`).
unsafe fn raw_bytes<'a, T>(ptr: *const T, count: usize) -> &'a [u8] {
    if ptr.is_null() || count == 0 {
        return &[];
    }
    let len = count.checked_mul(size_of::<T>()).expect("slab byte length overflow");
    // SAFETY: caller holds `SceneReadGuard` keeping the published `NvSceneView` slabs immutable.
    unsafe { core::slice::from_raw_parts(ptr.cast::<u8>(), len) }
}

fn encode_jni_scene_view(
    v: &NvSceneView,
    resources: &BTreeMap<u32, (u64, Vec<u8>)>,
) -> Result<Vec<u8>, String> {
    let tables_n = v.table_count as usize;
    let tables: &[NvTableView] = if v.tables.is_null() || tables_n == 0 {
        &[]
    } else {
        // SAFETY: `v` comes from a live `SceneReadGuard` with `table_count` contiguous `NvTableView`s.
        unsafe { core::slice::from_raw_parts(v.tables, tables_n) }
    };
    let facts: &[NvSceneFact] = if v.facts.is_null() || v.fact_count == 0 {
        &[]
    } else {
        // SAFETY: `v` carries `fact_count` contiguous `NvSceneFact`s for the guard's lifetime.
        unsafe { core::slice::from_raw_parts(v.facts, v.fact_count as usize) }
    };

    let mut header = Vec::with_capacity(jni_frame::HEADER.len() + tables_n * jni_frame::TABLE_HEADER.len());
    for &slot in jni_frame::HEADER {
        let word = match slot {
            "schema" => v.schema_hash as i64,
            "frame_id" => v.frame_id as i64,
            "node_capacity" => i64::from(v.node_capacity),
            "dirty_count" => i64::from(v.dirty_count),
            "moved_count" => i64::from(v.moved_count),
            "removed_count" => i64::from(v.removed_count),
            "text_len" => i64::from(v.text_slab_len),
            "children_len" => i64::from(v.children_slab_len),
            "table_count" => i64::from(v.table_count),
            "scroll_count" => i64::from(v.scroll_count),
            "scene_epoch" => i64::from(v.scene_epoch),
            "dirty_resource_count" => i64::from(v.dirty_resource_count),
            "paragraph_count" => i64::from(v.paragraph_count),
            "paragraph_run_count" => i64::from(v.paragraph_run_count),
            "paragraph_text_len" => i64::from(v.paragraph_text_len.raw()),
            "overlay_count" => i64::from(v.overlay_count),
            "text_slab_epoch" => v.text_slab_epoch as i64,
            "paragraph_epoch" => v.paragraph_epoch as i64,
            "param_override_count" => i64::from(v.param_override_count),
            other => return Err(format!("unmapped NvJniFrame::HEADER slot `{other}`")),
        };
        header.push(word);
    }
    for tv in tables {
        let key = ((u64::from(tv.key_hi)) << 32) | u64::from(tv.key_lo);
        for &slot in jni_frame::TABLE_HEADER {
            let word = match slot {
                "key" => key as i64,
                "slot" => i64::from(tv.slot),
                "words" => i64::from(tv.words),
                "row_count" => i64::from(tv.row_count),
                "dirty_count" => i64::from(tv.dirty_count),
                "detached_count" => i64::from(tv.detached_count),
                "row_index_dir_len" => i64::from(tv.row_index_dir_len),
                "row_index_page_count" => i64::from(tv.row_index_page_count),
                other => return Err(format!("unmapped NvJniFrame::TABLE_HEADER slot `{other}`")),
            };
            header.push(word);
        }
    }

    let n2p_count = if v.node_to_paragraph.is_null() { 0 } else { v.node_capacity as usize };
    let mut slabs: Vec<&[u8]> = Vec::with_capacity(
        jni_frame::SLABS.len() + SceneFact::ALL.len() + tables_n * jni_frame::TABLE_SLABS.len(),
    );
    for &slot in jni_frame::SLABS {
        // SAFETY: every pointer/count pair is validated by `SurfaceRuntime::acquire_scene` and held alive.
        let bytes = unsafe {
            match slot {
                "rows" => raw_bytes::<NvNodeRow>(v.rows, v.node_capacity as usize),
                "rects" => raw_bytes::<NvLayoutRect>(v.rects, v.node_capacity as usize),
                "text" => raw_bytes::<u8>(v.text_slab, v.text_slab_len as usize),
                "children" => raw_bytes::<u32>(v.children_slab, v.children_slab_len as usize),
                "dirty" => raw_bytes::<u32>(v.dirty_indices, v.dirty_count as usize),
                "moved" => raw_bytes::<u32>(v.moved_indices, v.moved_count as usize),
                "removed" => raw_bytes::<u32>(v.removed_ids, v.removed_count as usize),
                "dirty_resources" => raw_bytes::<u32>(v.dirty_resources, v.dirty_resource_count as usize),
                "scroll_offsets" => raw_bytes::<NvScrollOffset>(v.scroll_offsets, v.scroll_count as usize),
                "node_to_paragraph" => raw_bytes::<u32>(v.node_to_paragraph, n2p_count),
                "paragraphs" => raw_bytes::<NvParagraphSpan>(v.paragraphs, v.paragraph_count as usize),
                "paragraph_runs" => raw_bytes::<NvTextRun>(v.paragraph_runs, v.paragraph_run_count as usize),
                "paragraph_text" => raw_bytes::<u8>(v.paragraph_text, v.paragraph_text_len.as_usize()),
                "overlays" => raw_bytes::<NvOverlayItem>(v.overlays, v.overlay_count as usize),
                "param_overrides" => raw_bytes::<NvParamOverride>(v.param_overrides, v.param_override_count as usize),
                other => return Err(format!("unmapped NvJniFrame::SLABS slot `{other}`")),
            }
        };
        slabs.push(bytes);
    }
    for sf in SceneFact::ALL {
        let bytes = facts
            .iter()
            .find(|f| f.fact_id == Key64(sf.id()))
            .map_or(&[][..], |f| {
                // SAFETY: `f.data` covers `f.count * f.stride` bytes for the `SceneReadGuard` lifetime.
                unsafe { raw_bytes::<u8>(f.data, (f.count as usize) * (f.stride as usize)) }
            });
        slabs.push(bytes);
    }
    for tv in tables {
        let row_words = (tv.row_count as usize) * (tv.words as usize);
        let owners_n = if tv.owners.is_null() { 0 } else { tv.row_count as usize };
        let page_words = (tv.row_index_page_count as usize) * (NV_ROW_INDEX_PAGE_LEN as usize);
        for &slot in jni_frame::TABLE_SLABS {
            // SAFETY: `tv` table slabs are valid for the `SceneReadGuard` lifetime.
            let bytes = unsafe {
                match slot {
                    "rows" => raw_bytes::<u32>(tv.rows, row_words),
                    "owners" => raw_bytes::<NodeId>(tv.owners, owners_n),
                    "dirty_owners" => raw_bytes::<NodeId>(tv.dirty_owners, tv.dirty_count as usize),
                    "detached_owners" => raw_bytes::<NodeId>(tv.detached_owners, tv.detached_count as usize),
                    "row_index_dir" => raw_bytes::<u32>(tv.row_index_dir, tv.row_index_dir_len as usize),
                    "row_index_pages" => raw_bytes::<u32>(tv.row_index_pages, page_words),
                    other => return Err(format!("unmapped NvJniFrame::TABLE_SLABS slot `{other}`")),
                }
            };
            slabs.push(bytes);
        }
    }

    let mut w = ByteWriter::new();
    w.write_u32(u32::try_from(header.len()).expect("header len fits u32"));
    for h in header {
        w.write_i64(h);
    }
    w.write_u32(u32::try_from(slabs.len()).expect("slab count fits u32"));
    for s in slabs {
        w.write_bytes(s).expect("packed JNI frame slab fits ByteWriter");
    }
    w.write_u32(u32::try_from(resources.len()).expect("resource count fits u32"));
    for (&rid, (kind, bytes)) in resources {
        w.write_u32(rid);
        w.write_u64(*kind);
        w.write_bytes(bytes).expect("packed JNI resource fits ByteWriter");
    }
    Ok(w.into_bytes())
}

fn flatten(check: &Check) -> ConformanceCheck {
    let base = ConformanceCheck { kind: check.kind(), ..ConformanceCheck::default() };
    let node = NodeId::from_raw_or_null;
    match *check {
        Check::Frame(i) => ConformanceCheck { value: i, ..base },
        Check::ExpectFrame { node: n, rect } => {
            ConformanceCheck { node: node(n), rect: [rect.x, rect.y, rect.width, rect.height], ..base }
        }
        Check::ExpectAbsent { node: n } => ConformanceCheck { node: node(n), ..base },
        Check::ExpectHit { x, y, node: n } => ConformanceCheck { node: node(n), x, y, ..base },
        Check::Click { x, y } => ConformanceCheck { x, y, ..base },
        Check::Key { node: n, key } => ConformanceCheck { node: node(n), text: key, ..base },
        Check::ExpectEvents(ref events) => ConformanceCheck { events: events.clone(), ..base },
        Check::ExpectA11y { node: n, role, label } => {
            ConformanceCheck { node: node(n), value: u32::from(role), text: label, ..base }
        }
        Check::ExpectA11yChecked { node: n, checked } => {
            ConformanceCheck { node: node(n), value: u32::from(checked), ..base }
        }
        Check::ExpectA11yValue { node: n, value } => {
            ConformanceCheck { node: node(n), x: value, ..base }
        }
        Check::ExpectPixel { x, y, rgba } => ConformanceCheck { x, y, value: rgba, ..base },
        Check::Focus { node: n } | Check::ExpectFocus { node: n } => ConformanceCheck { node: node(n), ..base },
        Check::ExpectCloseEvents(ref nodes) => {
            ConformanceCheck { events: nodes.iter().map(|&n| (n, 0)).collect(), ..base }
        }
        Check::Scroll { node: n, dx, dy } => ConformanceCheck { node: node(n), x: dx, y: dy, ..base },
        Check::ExpectScrollOffset { node: n, x, y } => ConformanceCheck { node: node(n), x, y, ..base },
    }
}
