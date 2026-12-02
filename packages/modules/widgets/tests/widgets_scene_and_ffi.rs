//! Scene publisher, non-destructive toggle pruning, C ABI `NveWidgetBatch`, and `CountingAlloc`
//! steady-state zero-allocation verification for `nve-widgets`.

use std::ffi::CString;
use std::sync::{Arc, OnceLock};

use nve_abi::{
    Key64, NveBufferSlice, NveRuntimeStatus, NveSceneView, SceneFact, NVE_BOX_KIND_BOX,
    NVE_BOX_KIND_CONTENTS, NVE_BOX_KIND_NONE, NVE_RUNTIME_SCHEMA_HASH,
};
use nve_codec::{ByteReader, NveDecode, NveEncode};
use nve_store::{ChangeSet, FlatResource, NodeId, NodeStore, NveTable, Rgba};
use nve_svg::{Svg, SvgPicture};
use nve_tables::tables::{
    register_core_tables, AdaptivePaint, Display, Image, ImageSrc, Layout, SystemColor,
    TextContent, Visual,
};
use nve_test_support::measure_allocs;
use nve_toggle::{Toggle, ToggleRow};
use nve_widgets::{
    fallback_system_color_for_node, match_stock_light_theme_rgba, nve_widget_batch_begin,
    nve_widget_batch_end, nve_widget_batch_render, nve_widget_batch_resource_payload,
    nve_widget_free_buffer, nve_widget_get_timeline, nve_widget_list_config_options,
    register_widget_tables, BudgetKind, ImageAccentMode, NveWidgetBatch, WidgetAction,
    WidgetActionPayload, WidgetActionRow, WidgetActionRouter, WidgetBatchSession,
    WidgetConfigOption, WidgetEntryInput, WidgetError, WidgetFamily, WidgetProducer,
    WidgetReloadPolicy, WidgetRuntime, WidgetScenePublisher, WidgetStyle, WidgetStyleRow,
    WidgetTimelineEntry, WidgetTimelineMeta, MAX_SVG_OP_BYTES, MAX_WIDGET_DEPTH, MAX_WIDGET_NODES,
    WIDGET_ACTION_CODEC_NVE_CODEC, WIDGET_STYLE_ACCENTABLE, WIDGET_STYLE_PRIVACY_SENSITIVE,
};

nve_test_support::install_counting_allocator!();

fn init_tables() {
    register_core_tables();
    register_widget_tables();
    let _ = Toggle::slot();
    let _ = Svg::slot();
}

#[test]
fn widget_tables_word_sizes_and_effects_locked() {
    assert_eq!(WidgetStyle::DESC.words(), 1);
    assert_eq!(WidgetStyle::DESC.words() * 4, 4);
    assert_eq!(WidgetStyle::DESC.name, "nve.widget.style");
    assert_eq!(WidgetStyle::DESC.storage, nve_abi::table::Storage::Sparse);
    assert_ne!(
        WidgetStyle::DESC.flags & nve_abi::table::table_flags::PUBLISH_TO_SCENE,
        0
    );

    assert_eq!(WidgetAction::DESC.words(), 8);
    assert_eq!(WidgetAction::DESC.words() * 4, 32);
    assert_eq!(WidgetAction::DESC.name, "nve.widget.action");
    assert_eq!(WidgetAction::DESC.storage, nve_abi::table::Storage::Sparse);
    assert_ne!(
        WidgetAction::DESC.flags & nve_abi::table::table_flags::PUBLISH_TO_SCENE,
        0
    );
    for field in WidgetAction::DESC.fields {
        assert_eq!(
            field.effects,
            nve_abi::table::effect::EVENTS,
            "WidgetAction field `{}` must be events-only",
            field.name
        );
    }
}

#[test]
fn publisher_publishes_exhaustive_scene_facts_and_box_kinds() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let hidden = tx.create();
    let contents = tx.create();
    let visible = tx.create();
    tx.set_children(NodeId::ROOT, &[hidden, contents, visible]);
    tx.edit::<Layout>(hidden).display(Display::None);
    tx.edit::<Layout>(contents).display(Display::Contents);
    tx.edit::<Layout>(visible).display(Display::Flex);
    tx.edit::<TextContent>(visible).text("hello");
    WidgetStyleRow::write(
        &mut tx,
        visible,
        &WidgetStyleRow::new()
            .accentable(true)
            .privacy_sensitive(true)
            .image_accent_mode(ImageAccentMode::Accented),
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut publisher = WidgetScenePublisher::new();
    let view = *publisher.publish(&store).expect("publish");

    assert_eq!(view.schema_hash, NVE_RUNTIME_SCHEMA_HASH);
    assert_eq!(view.frame_id, 1);
    assert!(view.scene_epoch >= 1);
    assert_eq!(view.paragraph_count, 0);
    assert!(view.node_to_paragraph.is_null());
    assert_eq!(view.scroll_count, 0);
    assert_eq!(view.dirty_resource_count, 0);
    assert_eq!(view.fact_count as usize, SceneFact::ALL.len());
    assert!(!view.facts.is_null());

    // SAFETY: `view.facts` points to `publisher`'s live `Box<[NveSceneFact; FACTS]>`.
    let facts = unsafe { core::slice::from_raw_parts(view.facts, view.fact_count as usize) };
    let box_fact = facts
        .iter()
        .find(|f| f.fact_id == Key64(SceneFact::BoxKinds.id()))
        .expect("BoxKinds fact present");
    assert_eq!(box_fact.count, view.node_capacity);
    // SAFETY: `box_fact.data` has `node_capacity` bytes.
    let box_kinds = unsafe { core::slice::from_raw_parts(box_fact.data, box_fact.count as usize) };
    assert_eq!(box_kinds[hidden.node_index().as_usize()], NVE_BOX_KIND_NONE);
    assert_eq!(
        box_kinds[contents.node_index().as_usize()],
        NVE_BOX_KIND_CONTENTS
    );
    assert_eq!(box_kinds[visible.node_index().as_usize()], NVE_BOX_KIND_BOX);

    let style = store.try_row::<WidgetStyle>(visible).expect("style row");
    assert_eq!(
        style.style_flags(),
        WIDGET_STYLE_ACCENTABLE | WIDGET_STYLE_PRIVACY_SENSITIVE
    );
    assert_eq!(style.image_accent_mode(), ImageAccentMode::Accented);

    // Second publish increments frame_id monotonically.
    let view2 = publisher.publish(&store).expect("publish 2");
    assert_eq!(view2.frame_id, 2);
}

#[test]
fn publisher_prunes_toggle_descendants_non_destructively_before_budgets() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let switch_node = tx.create();
    tx.set_children(NodeId::ROOT, &[switch_node]);
    ToggleRow::write(
        &mut tx,
        switch_node,
        &ToggleRow {
            checked: true,
            disabled: false,
            label: "Auto-sync".to_owned(),
            tint: None,
        },
    );

    // Build a deep (depth 12) + wide (70 nodes) fallback subtree under the toggle node.
    let mut parent = switch_node;
    let mut fallback_chain = Vec::new();
    for _ in 0..12 {
        let child = tx.create();
        tx.set_children(parent, &[child]);
        fallback_chain.push(child);
        parent = child;
    }
    let mut leaves = Vec::new();
    for _ in 0..60 {
        leaves.push(tx.create());
    }
    tx.set_children(parent, &leaves);
    tx.commit_into(&mut ChangeSet::default());

    let mut publisher = WidgetScenePublisher::new();
    publisher
        .publish(&store)
        .expect("nve.toggle descendants must be pruned before MAX_DEPTH/MAX_NODES");

    // Store MUST NOT be destructively mutated!
    assert_eq!(store.children(switch_node), &[fallback_chain[0]]);
    assert_eq!(store.children(parent).len(), 60);

    // Removing `nve.toggle` causes the exact same tree to exceed depth/node caps.
    let mut tx2 = store.tx();
    tx2.detach::<Toggle>(switch_node);
    tx2.commit_into(&mut ChangeSet::default());
    let err = publisher
        .publish(&store)
        .expect_err("unpruned tree must exceed depth budget");
    assert!(matches!(
        err,
        WidgetError::BudgetExceeded {
            kind: BudgetKind::Depth,
            limit: MAX_WIDGET_DEPTH,
            ..
        }
    ));
}

#[test]
fn publisher_enforces_depth_nodes_svg_and_inline_raster_budgets() {
    init_tables();
    let mut publisher = WidgetScenePublisher::new();

    // 1. Node count cap (> 64 nodes).
    let mut store_nodes = NodeStore::new();
    let mut tx = store_nodes.tx();
    let kids: Vec<NodeId> = (0..MAX_WIDGET_NODES).map(|_| tx.create()).collect();
    tx.set_children(NodeId::ROOT, &kids);
    tx.commit_into(&mut ChangeSet::default());
    let err = publisher.publish(&store_nodes).expect_err("65 nodes > 64");
    assert!(matches!(
        err,
        WidgetError::BudgetExceeded {
            kind: BudgetKind::Nodes,
            actual: 65,
            limit: MAX_WIDGET_NODES,
        }
    ));

    // 2. Inline raw raster bitmap (`ImageSrc::EncodedBytes`) rejected.
    let mut store_img = NodeStore::new();
    let mut tx = store_img.tx();
    let img = tx.create();
    tx.set_children(NodeId::ROOT, &[img]);
    tx.set_resource(
        img,
        Image::SRC,
        Some(ImageSrc::EncodedBytes(Arc::from([0x89, b'P', b'N', b'G']))),
    );
    tx.commit_into(&mut ChangeSet::default());
    assert_eq!(
        publisher.publish(&store_img).unwrap_err(),
        WidgetError::InlineRasterForbidden
    );

    // Data URI raster also rejected, while URL / SVG data URI allowed.
    let mut tx = store_img.tx();
    tx.set_resource(
        img,
        Image::SRC,
        Some(ImageSrc::Url("data:image/png;base64,AAAA".to_owned())),
    );
    tx.commit_into(&mut ChangeSet::default());
    assert_eq!(
        publisher.publish(&store_img).unwrap_err(),
        WidgetError::InlineRasterForbidden
    );

    let mut tx = store_img.tx();
    tx.set_resource(
        img,
        Image::SRC,
        Some(ImageSrc::Url("https://cdn.example/thumb.webp".to_owned())),
    );
    tx.commit_into(&mut ChangeSet::default());
    publisher.publish(&store_img).expect("remote URL allowed");

    // 3. `SvgPicture` op-stream budget (> 2048 B rejected, <= 2048 B accepted).
    let mut store_svg = NodeStore::new();
    let mut tx = store_svg.tx();
    let svg_node = tx.create();
    tx.set_children(NodeId::ROOT, &[svg_node]);
    let small_pic = SvgPicture::from_paths(24.0, 24.0, &["M0 0 L24 24"]);
    tx.set_resource(svg_node, Svg::PICTURE, Some(small_pic));
    tx.commit_into(&mut ChangeSet::default());
    publisher.publish(&store_svg).expect("small SVG allowed");

    let big_paths: Vec<String> = (0..120)
        .map(|i| format!("M{i} {i} L{} {} L{} {}", i + 1, i + 2, i + 3, i + 4))
        .collect();
    let big_refs: Vec<&str> = big_paths.iter().map(String::as_str).collect();
    let big_pic = SvgPicture::from_paths(24.0, 24.0, &big_refs);
    let mut tx = store_svg.tx();
    tx.set_resource(svg_node, Svg::PICTURE, Some(big_pic));
    tx.commit_into(&mut ChangeSet::default());
    let svg_err = publisher
        .publish(&store_svg)
        .expect_err("oversize SVG rejected");
    assert!(matches!(
        svg_err,
        WidgetError::BudgetExceeded {
            kind: BudgetKind::SvgOpBytes,
            limit: MAX_SVG_OP_BYTES,
            ..
        }
    ));
}

#[test]
fn stock_light_theme_rgba_fallback_respects_adaptive_paint_presence() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let legacy = tx.create();
    let adaptive = tx.create();
    tx.set_children(NodeId::ROOT, &[legacy, adaptive]);
    tx.edit::<Visual>(legacy).background(Rgba::WHITE);
    tx.edit::<AdaptivePaint>(adaptive)
        .bg_system(SystemColor::SurfaceElevated);
    tx.commit_into(&mut ChangeSet::default());

    assert_eq!(
        match_stock_light_theme_rgba(Rgba::WHITE),
        SystemColor::SurfaceBase
    );
    assert_eq!(
        fallback_system_color_for_node(&store, legacy, Rgba::WHITE),
        SystemColor::SurfaceBase
    );
    assert_eq!(
        fallback_system_color_for_node(&store, adaptive, Rgba::WHITE),
        SystemColor::None
    );
}

struct DemoSession {
    store: NodeStore,
    text_node: NodeId,
    action_res_id: u32,
    rendered: bool,
}

impl DemoSession {
    fn new() -> Self {
        init_tables();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let text_node = tx.create();
        tx.set_children(NodeId::ROOT, &[text_node]);
        tx.edit::<TextContent>(text_node).text("init");
        let payload = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x42];
        assert!(WidgetActionRow::write(
            &mut tx,
            text_node,
            &WidgetActionRow {
                action_id: 0x1234,
                schema_hash: 0x5678,
                flags: 0,
                codec: WIDGET_ACTION_CODEC_NVE_CODEC,
                route: String::new(),
                payload,
            }
        ));
        tx.commit_into(&mut ChangeSet::default());
        let action_res_id = store
            .try_row::<WidgetAction>(text_node)
            .expect("action row")
            .payload()
            .raw();
        Self {
            store,
            text_node,
            action_res_id,
            rendered: false,
        }
    }
}

impl WidgetBatchSession for DemoSession {
    fn render_entry(&mut self, input: &WidgetEntryInput) -> Result<&NodeStore, WidgetError> {
        let mut tx = self.store.tx();
        let msg = if input.effective_epoch_s % 2 == 0 {
            "even"
        } else {
            "odd"
        };
        tx.edit::<TextContent>(self.text_node).text(msg);
        tx.commit_into(&mut ChangeSet::default());
        self.rendered = true;
        Ok(&self.store)
    }

    fn current_store(&self) -> Option<&NodeStore> {
        self.rendered.then_some(&self.store)
    }
}

struct DemoProducer;

impl WidgetProducer for DemoProducer {
    fn get_timeline(
        &self,
        kind: &str,
        _family: WidgetFamily,
        _config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError> {
        if kind != "demo" {
            return Err(WidgetError::UnknownKind(kind.to_owned()));
        }
        Ok(WidgetTimelineMeta {
            entries: vec![WidgetTimelineEntry {
                effective_epoch_s: 1_700_000_000,
                relevance_score: 1.0,
                state_bytes: vec![1, 2, 3],
            }],
            reload_policy: WidgetReloadPolicy::AtEnd,
        })
    }

    fn begin_batch(
        &self,
        kind: &str,
        _family: WidgetFamily,
        _config: &[u8],
    ) -> Result<Box<dyn WidgetBatchSession>, WidgetError> {
        if kind != "demo" {
            return Err(WidgetError::UnknownKind(kind.to_owned()));
        }
        Ok(Box::new(DemoSession::new()))
    }

    fn list_config_options(
        &self,
        _kind: &str,
        query: &str,
    ) -> Result<Vec<WidgetConfigOption>, WidgetError> {
        let all = vec![
            WidgetConfigOption {
                id: "inbox".into(),
                title: "Inbox".into(),
                subtitle: Some("Default list".into()),
            },
            WidgetConfigOption {
                id: "work".into(),
                title: "Work".into(),
                subtitle: None,
            },
        ];
        Ok(all
            .into_iter()
            .filter(|o| query.is_empty() || o.title.to_lowercase().contains(&query.to_lowercase()))
            .collect())
    }
}

fn ensure_runtime_installed() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = WidgetRuntime::install(WidgetRuntime::new(
            Arc::new(DemoProducer),
            Arc::new(WidgetActionRouter::default()),
        ));
    });
}

#[test]
fn c_abi_batch_resource_payload_timeline_options_and_thread_guard() {
    ensure_runtime_installed();
    let kind = CString::new("demo").unwrap();

    // 1. Timeline metadata round-trip + free_buffer.
    let mut meta_buf = NveBufferSlice::EMPTY;
    // SAFETY: valid C string and writable output slice.
    let rc = unsafe {
        nve_widget_get_timeline(
            kind.as_ptr(),
            WidgetFamily::SystemSmall as u8,
            core::ptr::null(),
            0,
            &mut meta_buf,
        )
    };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    // SAFETY: `meta_buf` returned by `nve_widget_get_timeline` is live until freed.
    let meta_slice = unsafe { meta_buf.try_as_slice() }.expect("non-empty meta");
    let meta = WidgetTimelineMeta::decode(&mut ByteReader::new(meta_slice)).expect("decode meta");
    assert_eq!(meta.entries.len(), 1);
    assert_eq!(meta.entries[0].state_bytes, vec![1, 2, 3]);
    // SAFETY: freeing owned buffer returned by `nve_widget_get_timeline` once.
    unsafe { nve_widget_free_buffer(meta_buf) };

    // 2. Config options round-trip.
    let query = CString::new("work").unwrap();
    let mut opt_buf = NveBufferSlice::EMPTY;
    // SAFETY: valid C strings and writable output slice.
    let rc = unsafe { nve_widget_list_config_options(kind.as_ptr(), query.as_ptr(), &mut opt_buf) };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    // SAFETY: `opt_buf` returned by `nve_widget_list_config_options` is live until freed.
    let opt_slice = unsafe { opt_buf.try_as_slice() }.expect("options slice");
    let opts = Vec::<WidgetConfigOption>::decode(&mut ByteReader::new(opt_slice)).expect("decode");
    assert_eq!(opts.len(), 1);
    assert_eq!(opts[0].id, "work");
    // SAFETY: freeing owned buffer returned by `nve_widget_list_config_options` once.
    unsafe { nve_widget_free_buffer(opt_buf) };

    // 3. Scoped batch render + borrowed resource payload + ThreadId guard.
    let mut status = -1;
    // SAFETY: valid C string and writable status out-pointer.
    let batch = unsafe {
        nve_widget_batch_begin(
            kind.as_ptr(),
            WidgetFamily::SystemSmall as u8,
            core::ptr::null(),
            0,
            &mut status,
        )
    };
    assert_eq!(status, NveRuntimeStatus::Ok as i32);
    assert!(!batch.is_null());

    // SAFETY: `batch` created on this thread via `nve_widget_batch_begin`.
    let view_ptr = unsafe { nve_widget_batch_render(batch, 100, core::ptr::null(), 0, &mut status) };
    assert_eq!(status, NveRuntimeStatus::Ok as i32);
    assert!(!view_ptr.is_null());

    let expected_res_id = DemoSession::new().action_res_id;
    let mut res_kind = 0u64;
    let mut res_payload = NveBufferSlice::EMPTY;
    // SAFETY: `batch` is live on owner thread and output pointers are valid.
    let rc = unsafe {
        nve_widget_batch_resource_payload(batch, expected_res_id, &mut res_kind, &mut res_payload)
    };
    assert_eq!(rc, NveRuntimeStatus::Ok as i32);
    assert_eq!(res_kind, WidgetActionPayload::KIND.0);
    // SAFETY: borrowed slice valid until next `batch_render` or `batch_end`.
    let raw_bytes = unsafe { res_payload.try_as_slice() }.expect("borrowed payload");
    assert_eq!(
        WidgetActionPayload::decode_canonical_bytes(raw_bytes),
        Some(&[0xDE, 0xAD, 0xBE, 0xEF, 0x42][..])
    );

    // ThreadId guard: calling batch_render / resource_payload from another thread returns Busy.
    let batch_addr = batch as usize;
    let (other_render_status, other_res_status) = std::thread::spawn(move || {
        let b = batch_addr as *mut NveWidgetBatch;
        let mut st = 0i32;
        // SAFETY: testing cross-thread ThreadId guard while owner thread blocks on join.
        let v = unsafe { nve_widget_batch_render(b, 200, core::ptr::null(), 0, &mut st) };
        assert!(v.is_null());
        let mut k = 0u64;
        let mut s = NveBufferSlice::EMPTY;
        // SAFETY: testing cross-thread ThreadId guard while owner thread blocks on join.
        let r = unsafe { nve_widget_batch_resource_payload(b, expected_res_id, &mut k, &mut s) };
        (st, r)
    })
    .join()
    .expect("join thread");
    assert_eq!(other_render_status, NveRuntimeStatus::Busy as i32);
    assert_eq!(other_res_status, NveRuntimeStatus::Busy as i32);

    // SAFETY: destroying `batch` on its owning thread.
    unsafe { nve_widget_batch_end(batch) };
}

#[test]
fn counting_alloc_24_entry_publish_and_router_lookup_are_zero_alloc() {
    init_tables();
    let session = DemoSession::new();
    let mut publisher = WidgetScenePublisher::new();
    // Warm up grow-only slabs once.
    let _ = publisher.publish(&session.store).expect("warmup");

    let (last_frame, stats) = measure_allocs(|| {
        let mut last = 0u64;
        for _ in 0..24 {
            let v = publisher.publish(&session.store).expect("publish");
            last = v.frame_id;
        }
        last
    });
    assert_eq!(last_frame, 25);
    assert_eq!(
        stats.allocs, 0,
        "24-entry WidgetScenePublisher steady-state reuse must perform 0 heap allocs, got {stats:?}"
    );

    let router = WidgetActionRouter::default();
    let (found, router_stats) = measure_allocs(|| router.lookup_spec(0xDEAD_BEEF));
    assert!(found.is_none());
    assert_eq!(
        router_stats.allocs, 0,
        "WidgetActionRouter lookup must perform 0 heap allocs, got {router_stats:?}"
    );

    let req = nve_widgets::WidgetActionRequest {
        action_id: 1,
        schema_hash: 2,
        payload: vec![3, 4],
        toggle_value: Some(true),
        now_ns: 5,
    };
    let bytes = req.encode_to_vec().unwrap();
    let decoded = nve_widgets::WidgetActionRequest::decode(&mut ByteReader::new(&bytes)).unwrap();
    assert_eq!(decoded, req);
    let _ = core::mem::size_of::<NveSceneView>();
}
