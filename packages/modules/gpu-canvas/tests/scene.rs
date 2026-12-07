use nativeview_gpu_canvas::{
    Aabb2D, Camera2D, CircleInstance, ColorRgba32, GpuScene2D, LodPolicy, PrimitiveId,
    PrimitiveKind, RoundedRectInstance,
};

#[test]
fn camera_roundtrip_cursor_zoom_and_fit_bounds() {
    let mut cam = Camera2D::new([1280.0, 720.0]);
    let world = [42.5, -18.25];
    let scr = cam.world_to_screen(world);
    let back = cam.screen_to_world(scr);
    assert!((back[0] - world[0]).abs() < 1e-4);
    assert!((back[1] - world[1]).abs() < 1e-4);

    // Cursor-anchored zoom must keep the world point under the cursor stationary.
    let cursor = [310.0, 505.0];
    let world_before = cam.screen_to_world(cursor);
    cam.zoom_at(cursor, 2.5);
    let world_after = cam.screen_to_world(cursor);
    assert!((world_before[0] - world_after[0]).abs() < 1e-3);
    assert!((world_before[1] - world_after[1]).abs() < 1e-3);

    // Pan shifts world center inversely by screen delta / zoom.
    let pan_before = cam.pan;
    cam.pan_by_screen([25.0, -50.0]);
    assert!((cam.pan[0] - (pan_before[0] - 10.0)).abs() < 1e-4);
    assert!((cam.pan[1] - (pan_before[1] + 20.0)).abs() < 1e-4);

    // Fit bounds keeps the entire target AABB inside visible_bounds().
    let target = Aabb2D::new([-100.0, -40.0], [300.0, 160.0]);
    cam.fit_bounds(target, 20.0);
    let vis = cam.visible_bounds();
    assert!(vis.min[0] <= target.min[0] + 1e-3);
    assert!(vis.min[1] <= target.min[1] + 1e-3);
    assert!(vis.max[0] >= target.max[0] - 1e-3);
    assert!(vis.max[1] >= target.max[1] - 1e-3);

    // Uniform matches NDC projection math.
    let u = cam.to_uniform();
    let ndc = cam.world_to_ndc(cam.pan);
    assert!(ndc[0].abs() < 1e-5 && ndc[1].abs() < 1e-5);
    assert!((u.pan_zoom_inv[2] * u.pan_zoom_inv[3] - 1.0).abs() < 1e-5);
}

#[test]
fn retained_scene_zero_replay_camera_updates_and_deterministic_digest() {
    let mut scene = GpuScene2D::new(Camera2D::new([800.0, 600.0]));
    scene.push_circle(CircleInstance::new(
        PrimitiveId(1),
        [10.0, 20.0],
        5.0,
        ColorRgba32::WHITE,
        ColorRgba32::BLACK,
        1.0,
    ));
    scene.push_rounded_rect(RoundedRectInstance::new(
        PrimitiveId(2),
        [-20.0, -10.0],
        [40.0, 20.0],
        4.0,
        ColorRgba32::from_hex(0x223344, 0.9),
        ColorRgba32::WHITE,
        1.0,
    ));
    scene.push_quad_bezier(
        PrimitiveId(3),
        [[-10.0, 0.0], [0.0, 25.0], [10.0, 0.0]],
        2.0,
        ColorRgba32::from_hex(0xFF8800, 1.0),
        0.8,
    );

    let geo_gen = scene.geometry_generation();
    let cam_gen = scene.camera_generation();
    let digest = scene.geometry_digest();

    // Panning and zooming must NEVER invalidate geometry generation or digest.
    scene.pan_by_screen([120.0, -45.0]);
    scene.zoom_at([400.0, 300.0], 1.75);
    scene.set_viewport(1024.0, 768.0);
    assert_eq!(scene.geometry_generation(), geo_gen);
    assert_eq!(scene.geometry_digest(), digest);
    assert!(scene.camera_generation() > cam_gen);

    // Mutating geometry DOES bump geometry generation and changes the XXH64 digest.
    assert!(scene.update_circle(0, |c| c.radius = 8.0));
    assert_ne!(scene.geometry_generation(), geo_gen);
    assert_ne!(scene.geometry_digest(), digest);
}

#[test]
fn spatial_picking_z_order_rounded_rect_corners_and_bezier_edges() {
    let mut scene = GpuScene2D::new(Camera2D::new([800.0, 600.0]));

    // Rounded rect at (0, 0) size 100x60 corner radius 20 -> top-left corner (1, 1) is outside!
    let mut rect = RoundedRectInstance::new(
        PrimitiveId(100),
        [0.0, 0.0],
        [100.0, 60.0],
        20.0,
        ColorRgba32::WHITE,
        ColorRgba32::TRANSPARENT,
        0.0,
    );
    rect.z_order = 0.0;
    scene.push_rounded_rect(rect);

    // Circle overlapping the rect center with higher z_order wins over the rect.
    let mut circle = CircleInstance::new(
        PrimitiveId(200),
        [50.0, 30.0],
        10.0,
        ColorRgba32::WHITE,
        ColorRgba32::TRANSPARENT,
        0.0,
    );
    circle.z_order = 2.0;
    scene.push_circle(circle);

    // Quadratic Bézier edge curving through (0, 50) -> (50, 130) -> (100, 50); apex at t=0.5 is (50, 90).
    scene.push_quad_bezier(
        PrimitiveId(300),
        [[0.0, 50.0], [50.0, 130.0], [100.0, 50.0]],
        4.0,
        ColorRgba32::WHITE,
        1.0,
    );

    // Center picks the higher z_order circle.
    let hit_circle = scene.pick_world([50.0, 30.0], 0.0).expect("circle hit");
    assert_eq!(hit_circle.kind, PrimitiveKind::Circle);
    assert_eq!(hit_circle.id, PrimitiveId(200));

    // Inside rect away from circle picks the rounded rect.
    let hit_rect = scene.pick_world([25.0, 30.0], 0.0).expect("rect hit");
    assert_eq!(hit_rect.kind, PrimitiveKind::RoundedRect);
    assert_eq!(hit_rect.id, PrimitiveId(100));

    // Extreme corner (1, 1) is clipped by corner_radius = 20 -> no hit!
    assert!(scene.pick_world([1.0, 1.0], 0.0).is_none());

    // Apex of quadratic Bézier at (50, 90) hits edge 300.
    let hit_edge = scene.pick_world([50.0, 90.0], 1.0).expect("edge hit");
    assert_eq!(hit_edge.kind, PrimitiveKind::Edge);
    assert_eq!(hit_edge.id, PrimitiveId(300));
}

#[test]
fn large_25k_scene_spatial_picking_frustum_culling_and_lod() {
    let mut scene = GpuScene2D::new(Camera2D::new([800.0, 600.0]));
    scene.reserve(25_000, 0, 0);
    // 250 x 100 grid spaced 20 units apart (world X in [0, 5000], Y in [0, 2000]).
    for gy in 0..100u32 {
        for gx in 0..250u32 {
            let id = gy * 250 + gx;
            scene.push_circle(CircleInstance::new(
                PrimitiveId(id),
                [(gx as f32) * 20.0, (gy as f32) * 20.0],
                6.0,
                ColorRgba32::from_hex(0x3B82F6, 1.0),
                ColorRgba32::TRANSPARENT,
                0.0,
            ));
        }
    }

    // Exact pick in the middle of 25,000 circles.
    let target_id = 47u32 * 250 + 183;
    let hit = scene
        .pick_world([183.0 * 20.0 + 1.5, 47.0 * 20.0 - 1.0], 0.5)
        .expect("pick in 25k grid");
    assert_eq!(hit.id, PrimitiveId(target_id));

    // Focus camera on a small 400x300 world patch -> frustum culling retains < 5% of scene!
    let mut cam = Camera2D::new([400.0, 300.0]);
    cam.pan = [1000.0, 1000.0];
    cam.zoom = 1.0;
    scene.set_camera(cam);
    let mut visible = Vec::new();
    let counts = scene.cull_visible(&mut visible);
    assert!(counts.circles > 200 && counts.circles < 600, "got {}", counts.circles);
    assert_eq!(visible.len(), counts.circles);

    // LOD thresholds.
    let lod = LodPolicy::default();
    assert!(lod.use_edge_bundles(0.2));
    assert!(!lod.use_edge_bundles(1.0));
    assert!(!lod.show_labels(0.5));
    assert!(lod.show_labels(1.2));
    assert_eq!(lod.edge_opacity(0.8, 1.0, 0.0, 0.05), 0.0);
    assert!((lod.edge_opacity(0.8, 2.0, 0.0, 1.0) - 0.8).abs() < 1e-5);
}

#[cfg(feature = "graph-layout")]
#[test]
fn graph_layout_bridge_uploads_overview_and_focus_in_one_pass() {
    use nativeview_gpu_canvas::bridge::graph_layout::{
        upload_focus_layout, upload_overview_layout, FocusStyle, OverviewStyle,
    };
    use nativeview_graph_layout::{
        bundles, focus, overview, Adjacency, EdgeKind, FocusParams, Forest, Graph, OverviewParams,
    };

    let mut g = Graph::with_capacity(8, 6);
    let c0 = g.add_node(None);
    let c1 = g.add_node(None);
    let n0 = g.add_node(Some(c0));
    let n1 = g.add_node(Some(c0));
    let n2 = g.add_node(Some(c1));
    let n3 = g.add_node(Some(c1));
    g.add_edge(n0, n1, EdgeKind::new(1));
    g.add_edge(n1, n2, EdgeKind::new(1));
    g.add_edge(n0, n3, EdgeKind::new(2));
    g.add_edge(n2, n3, EdgeKind::new(1));

    let forest = Forest::new(&g);
    let ov = overview(&g, &forest, &OverviewParams::default());
    let b = bundles(&g, &forest);

    let mut scene = GpuScene2D::default();
    upload_overview_layout(&mut scene, &g, &forest, &ov, Some(&b), &OverviewStyle::default());
    assert_eq!(scene.circles().len(), g.node_count());
    assert_eq!(scene.edges().len(), b.len());
    assert!(scene.fit_scene(16.0));

    // Picking the position of node n0 returns n0 (leaf z_order > cluster z_order).
    let p = ov.pos[n0.index()];
    let hit = scene.pick_world([p.x, p.y], 0.0).expect("hit n0");
    assert_eq!(hit.id, PrimitiveId(n0.raw()));

    // Focus layout bridge.
    let adj = Adjacency::new(&g);
    let fl = focus(&adj, n1, &FocusParams::default(), |_, _| true);
    upload_focus_layout(&mut scene, &fl, &FocusStyle::default());
    assert_eq!(scene.circles().len(), fl.nodes.len());
    assert!(scene.edges().len() >= fl.edges.len());
    let fp = fl.pos[0];
    let fhit = scene.pick_world([fp.x, fp.y], 0.0).expect("hit focus");
    assert_eq!(fhit.id, PrimitiveId(fl.focus.raw()));
}

#[cfg(all(feature = "wgpu-renderer", not(target_arch = "wasm32")))]
#[test]
fn wgpu_shaders_compile_render_offscreen_and_pan_without_geometry_reupload() {
    use nativeview_gpu_canvas::{EdgeInstance, GpuCanvasRenderer, RendererConfig};

    let instance = wgpu::Instance::default();
    let Some(adapter) = futures_lite::future::block_on(instance.request_adapter(
        &wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        },
    ))
    .ok() else {
        // Headless CI without a GPU adapter: skip pixel readback cleanly.
        return;
    };

    let (device, queue) = futures_lite::future::block_on(
        adapter.request_device(&wgpu::DeviceDescriptor::default()),
    )
    .expect("request wgpu device");

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = GpuCanvasRenderer::new(&device, RendererConfig::new(format));

    let width = 128u32;
    let height = 128u32;
    let mut scene = GpuScene2D::new(Camera2D::new([width as f32, height as f32]));
    // Red circle centered at world (0, 0) -> screen (64, 64), radius 20.
    scene.push_circle(CircleInstance::new(
        PrimitiveId(1),
        [0.0, 0.0],
        20.0,
        ColorRgba32::new(1.0, 0.0, 0.0, 1.0),
        ColorRgba32::TRANSPARENT,
        0.0,
    ));
    // Green rounded rect at world (-50, -50) size 24x24 -> screen (14..38, 14..38).
    scene.push_rounded_rect(RoundedRectInstance::new(
        PrimitiveId(2),
        [-50.0, -50.0],
        [24.0, 24.0],
        4.0,
        ColorRgba32::new(0.0, 1.0, 0.0, 1.0),
        ColorRgba32::TRANSPARENT,
        0.0,
    ));
    // Blue quadratic Bézier edge along bottom y=+40 from x=-40 to x=+40.
    scene.push_edge(EdgeInstance::line(
        PrimitiveId(3),
        [-40.0, 40.0],
        [40.0, 40.0],
        6.0,
        ColorRgba32::new(0.0, 0.0, 1.0, 1.0),
    ));

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen_test"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    let bytes_per_row = 512u32; // 128 * 4 == 512 (256-byte aligned!)
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(bytes_per_row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let render_once = |renderer: &mut GpuCanvasRenderer, scene: &GpuScene2D| -> (Vec<u8>, bool) {
        let stats = renderer.sync(&device, &queue, scene);
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.render(&mut pass);
        }
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().expect("mapped readback").to_vec();
        readback.unmap();
        (data, stats.geometry_uploaded)
    };

    let (pixels1, uploaded1) = render_once(&mut renderer, &scene);
    assert!(uploaded1, "first sync uploads retained geometry");

    let px = |buf: &[u8], x: u32, y: u32| -> [u8; 4] {
        let idx = ((y * width + x) * 4) as usize;
        [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
    };

    // Center (64, 64) must be bright red (circle).
    let c_center = px(&pixels1, 64, 64);
    assert!(c_center[0] > 240 && c_center[1] < 10 && c_center[2] < 10, "got {c_center:?}");

    // Green rect interior (26, 26) must be bright green.
    let c_rect = px(&pixels1, 26, 26);
    assert!(c_rect[1] > 240 && c_rect[0] < 10 && c_rect[2] < 10, "got {c_rect:?}");

    // Blue edge at (64, 104) must be bright blue.
    let c_edge = px(&pixels1, 64, 104);
    assert!(c_edge[2] > 240 && c_edge[0] < 10 && c_edge[1] < 10, "got {c_edge:?}");

    // Pan screen by (+32, 0): circle moves from (64, 64) to (96, 64) with ZERO geometry upload!
    scene.pan_by_screen([32.0, 0.0]);
    let (pixels2, uploaded2) = render_once(&mut renderer, &scene);
    assert!(!uploaded2, "camera pan must NOT re-upload geometry buffers");
    let c_shifted = px(&pixels2, 96, 64);
    assert!(c_shifted[0] > 240 && c_shifted[1] < 10, "shifted circle got {c_shifted:?}");
    let c_old_center = px(&pixels2, 64, 64);
    assert!(c_old_center[0] < 10, "old center should be background, got {c_old_center:?}");
}
