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

fn z_circle(id: u32, z: f32) -> CircleInstance {
    let mut c = CircleInstance::new(
        PrimitiveId(id),
        [0.0, 0.0],
        10.0,
        ColorRgba32::WHITE,
        ColorRgba32::TRANSPARENT,
        0.0,
    );
    c.z_order = z;
    c
}

fn circle_ids(scene: &GpuScene2D) -> Vec<u32> {
    scene.circles().iter().map(|c| c.id).collect()
}

/// Renderers paint in buffer order without a depth buffer, so the buffer must be sorted by
/// `z_order` (stable for ties) whatever order the primitives were pushed in.
#[test]
fn buffers_are_kept_in_painter_order() {
    let mut scene = GpuScene2D::default();
    // Interleaved pushes: leaf (1), cluster (0), leaf (1), nested cluster (0.5), cluster (0),
    // NaN-free negative, and a tie with an earlier element.
    for (id, z) in [
        (1, 1.0),
        (2, 0.0),
        (3, 1.0),
        (4, 0.5),
        (5, 0.0),
        (6, -1.0),
        (7, 0.5),
    ] {
        let _ = scene.push_circle(z_circle(id, z));
    }
    assert_eq!(circle_ids(&scene), vec![6, 2, 5, 4, 7, 1, 3]);

    // The returned index points at the inserted element.
    let idx = scene.push_circle(z_circle(8, 0.25));
    assert_eq!(scene.circles()[idx].id, 8);
    assert_eq!(circle_ids(&scene), vec![6, 2, 5, 8, 4, 7, 1, 3]);

    // Raising z_order through update moves the element above the ties it now joins.
    let idx_of = |s: &GpuScene2D, id: u32| s.circles().iter().position(|c| c.id == id).unwrap();
    let i2 = idx_of(&scene, 2);
    assert!(scene.update_circle(i2, |c| c.z_order = 1.0));
    assert_eq!(circle_ids(&scene), vec![6, 5, 8, 4, 7, 1, 3, 2]);
    // Lowering moves it down; an update that keeps z_order keeps the position.
    let i2 = idx_of(&scene, 2);
    assert!(scene.update_circle(i2, |c| c.z_order = -2.0));
    assert_eq!(circle_ids(&scene), vec![2, 6, 5, 8, 4, 7, 1, 3]);
    assert!(scene.update_circle(4, |c| c.radius = 3.0));
    assert_eq!(circle_ids(&scene), vec![2, 6, 5, 8, 4, 7, 1, 3]);
    assert!(!scene.update_circle(99, |c| c.z_order = 0.0));

    // Rects and edges obey the same rule.
    let rect = |id: u32, z: f32| {
        let mut r = RoundedRectInstance::new(
            PrimitiveId(id),
            [0.0, 0.0],
            [1.0, 1.0],
            0.0,
            ColorRgba32::WHITE,
            ColorRgba32::TRANSPARENT,
            0.0,
        );
        r.z_order = z;
        r
    };
    let _ = scene.push_rounded_rect(rect(1, 2.0));
    let _ = scene.push_rounded_rect(rect(2, 1.0));
    let ids: Vec<u32> = scene.rects().iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![2, 1]);
    let _ = scene.push_line(
        PrimitiveId(1),
        [0.0, 0.0],
        [1.0, 1.0],
        1.0,
        ColorRgba32::WHITE,
    );
    let idx = scene.push_line(
        PrimitiveId(2),
        [0.0, 0.0],
        [1.0, 1.0],
        1.0,
        ColorRgba32::WHITE,
    );
    assert!(scene.update_edge(idx, |e| e.z_order = -5.0));
    let ids: Vec<u32> = scene.edges().iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![2, 1]);
}

/// Regression (norm graph): a paragraph leaf whose index precedes its category cluster was
/// painted behind it. Leaves must paint over every cluster, nested clusters over their parent.
#[cfg(feature = "graph-layout")]
#[test]
fn overview_bridge_paints_leaves_over_clusters_and_nested_clusters_over_parents() {
    use nativeview_gpu_canvas::bridge::graph_layout::{OverviewStyle, upload_overview_layout};
    use nativeview_graph_layout::{Forest, Graph, OverviewParams, overview};

    // Children are added before their parents get further children, and a nested cluster
    // (sub) has a higher index than leaves of the root cluster.
    let mut g = Graph::with_capacity(8, 0);
    let root = g.add_node(None);
    let leaf_a = g.add_node(Some(root));
    let sub = g.add_node(Some(root));
    let leaf_b = g.add_node(Some(sub));
    let leaf_c = g.add_node(Some(sub));
    let other = g.add_node(None);
    let leaf_d = g.add_node(Some(other));

    let forest = Forest::new(&g);
    let ov = overview(&g, &forest, &OverviewParams::default());
    let mut scene = GpuScene2D::default();
    upload_overview_layout(
        &mut scene,
        &g,
        &forest,
        &ov,
        None,
        &OverviewStyle::default(),
    );

    let pos = |id: nativeview_graph_layout::NodeIndex| {
        scene
            .circles()
            .iter()
            .position(|c| c.id == id.raw())
            .unwrap()
    };
    for leaf in [leaf_a, leaf_b, leaf_c, leaf_d] {
        for cluster in [root, sub, other] {
            assert!(
                pos(leaf) > pos(cluster),
                "leaf {leaf:?} painted under cluster {cluster:?}"
            );
        }
    }
    assert!(
        pos(sub) > pos(root),
        "nested cluster painted under its parent"
    );
    let z = scene
        .circles()
        .iter()
        .map(|c| c.z_order)
        .collect::<Vec<_>>();
    assert!(
        z.windows(2).all(|w| w[0] <= w[1]),
        "buffer not in painter order: {z:?}"
    );

    // Picking inside the nested cluster away from its leaves returns the nested cluster.
    let sp = ov.pos[sub.index()];
    let sr = ov.radius[sub.index()];
    let probe = [sp.x, sp.y + sr * 0.95];
    let covered_by_leaf = [leaf_b, leaf_c].iter().any(|l| {
        let p = ov.pos[l.index()];
        let r = ov.radius[l.index()];
        (p.x - probe[0]).hypot(p.y - probe[1]) <= r
    });
    if !covered_by_leaf {
        let hit = scene.pick_world(probe, 0.0).expect("hit sub");
        assert_eq!(hit.id, PrimitiveId(sub.raw()));
    }
}
