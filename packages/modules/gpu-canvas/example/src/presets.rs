//! Deterministic retained [`GpuScene2D`] preset builders (`Cluster Network`, `Chip Topology`,
//! `Stress 1k`) populating `CircleInstance`, `RoundedRectInstance`, quadratic Bézier
//! `EdgeInstance`, and priority-tiered `LabelInstance` primitives.

use std::collections::HashMap;

use nativeview_gpu_canvas::{
    CircleInstance, ColorRgba32, EdgeInstance, GpuScene2D, LabelAnchor, LabelInstance, PrimitiveId,
    RoundedRectInstance,
};

type RectSpec = (u32, &'static str, [f32; 2], [f32; 2], u32);
type NodeSpec = (u32, &'static str, [f32; 2], f32, u32, i32);

fn curved_ctrl(p0: [f32; 2], p2: [f32; 2], bend: f32) -> [f32; 2] {
    let dx = p2[0] - p0[0];
    let dy = p2[1] - p0[1];
    let mx = 0.5 * (p0[0] + p2[0]);
    let my = 0.5 * (p0[1] + p2[1]);
    [mx - dy * bend, my + dx * bend]
}

pub(crate) fn populate_cluster_network(
    scene: &mut GpuScene2D,
    names: &mut HashMap<u32, String>,
    probes: &mut Vec<[f32; 2]>,
) {
    // 4 zone containers (translucent fill so quadratic Bezier links crossing zones stay crisp)
    let zones: [RectSpec; 4] = [
        (101, "Ingress Edge", [-305.0, -118.0], [132.0, 236.0], 0x0EA5E9),
        (102, "Compute Mesh", [-145.0, -132.0], [290.0, 126.0], 0x10B981),
        (103, "Storage Tier", [-145.0, 14.0], [290.0, 126.0], 0x8B5CF6),
        (104, "Telemetry Bus", [173.0, -118.0], [132.0, 236.0], 0xF59E0B),
    ];

    for (id, name, origin, size, hex) in zones {
        let mut r = RoundedRectInstance::new(
            PrimitiveId(id),
            origin,
            size,
            14.0,
            ColorRgba32::from_hex(hex, 0.16),
            ColorRgba32::from_hex(hex, 0.78),
            2.0,
        );
        r.z_order = 0.5;
        scene.push_rounded_rect(r);
        names.insert(id, name.to_owned());
        scene.push_label(
            LabelInstance::new(
                PrimitiveId(id),
                [origin[0] + size[0] * 0.5, origin[1] + 6.0],
                name,
                13.5,
                ColorRgba32::from_hex(0xF1F5F9, 1.0),
            )
            .with_priority(320)
            .with_anchor(LabelAnchor::Below {
                offset_world: 0.0,
                offset_px: 2.0,
            }),
        );
    }

    // 20 service nodes across the 4 zones
    let nodes: [NodeSpec; 20] = [
        // Ingress
        (201, "LB-0", [-260.0, -56.0], 14.0, 0x38BDF8, 180),
        (202, "WAF", [-212.0, -18.0], 11.0, 0x0EA5E9, 90),
        (203, "API-GW", [-252.0, 32.0], 14.5, 0x38BDF8, 180),
        (204, "Auth", [-210.0, 82.0], 10.5, 0x0284C7, 80),
        // Compute
        (205, "Sched", [-104.0, -76.0], 15.0, 0x34D399, 200),
        (206, "Exec-A", [-34.0, -90.0], 11.5, 0x10B981, 100),
        (207, "Exec-B", [36.0, -88.0], 11.5, 0x10B981, 100),
        (208, "Exec-C", [104.0, -74.0], 11.5, 0x10B981, 100),
        (209, "Cache", [-52.0, -34.0], 11.0, 0x2DD4BF, 110),
        (210, "Queue", [48.0, -34.0], 11.0, 0x2DD4BF, 110),
        // Storage
        (211, "Shard-0", [-100.0, 56.0], 13.0, 0xA78BFA, 150),
        (212, "Shard-1", [-26.0, 84.0], 12.0, 0x8B5CF6, 90),
        (213, "Shard-2", [44.0, 56.0], 13.0, 0xA78BFA, 150),
        (214, "WAL", [108.0, 86.0], 10.5, 0x7C3AED, 85),
        (215, "Blob", [-100.0, 102.0], 10.0, 0xC084FC, 70),
        (216, "Index", [44.0, 102.0], 10.0, 0xC084FC, 70),
        // Telemetry
        (217, "Ingest", [214.0, -58.0], 13.5, 0xFBBF24, 170),
        (218, "Traces", [266.0, -12.0], 11.5, 0xF59E0B, 100),
        (219, "Metrics", [214.0, 36.0], 12.5, 0xFBBF24, 140),
        (220, "Alerts", [266.0, 82.0], 11.0, 0xFB7185, 110),
    ];

    let pos_of = |target_id: u32| -> [f32; 2] {
        nodes
            .iter()
            .find(|(id, ..)| *id == target_id)
            .map_or([0.0, 0.0], |(_, _, p, ..)| *p)
    };

    // 28 quadratic Bezier traffic links
    let links: [(u32, u32, f32, u32, f32); 28] = [
        (201, 202, 0.14, 0x38BDF8, 2.2),
        (201, 205, -0.18, 0x38BDF8, 2.6),
        (202, 203, 0.12, 0x38BDF8, 2.0),
        (203, 205, -0.10, 0x34D399, 2.4),
        (203, 209, 0.16, 0x34D399, 2.0),
        (203, 204, 0.14, 0x38BDF8, 1.8),
        (204, 211, 0.18, 0xA78BFA, 2.0),
        (205, 206, -0.18, 0x34D399, 2.4),
        (205, 209, 0.16, 0x2DD4BF, 2.0),
        (206, 207, -0.18, 0x34D399, 2.2),
        (207, 208, -0.18, 0x34D399, 2.2),
        (206, 209, 0.14, 0x2DD4BF, 1.8),
        (207, 210, -0.14, 0x2DD4BF, 1.8),
        (208, 210, 0.16, 0x2DD4BF, 1.8),
        (209, 210, 0.12, 0x2DD4BF, 2.2),
        (209, 211, -0.14, 0xA78BFA, 2.2),
        (209, 212, 0.10, 0xA78BFA, 1.8),
        (210, 213, -0.12, 0xA78BFA, 2.2),
        (210, 214, 0.15, 0xA78BFA, 1.8),
        (211, 212, 0.16, 0xC084FC, 2.0),
        (212, 213, -0.16, 0xC084FC, 2.0),
        (211, 215, 0.12, 0xC084FC, 1.6),
        (213, 216, -0.12, 0xC084FC, 1.6),
        (213, 214, 0.15, 0xC084FC, 1.8),
        (208, 217, -0.16, 0xFBBF24, 2.4),
        (210, 219, 0.14, 0xFBBF24, 2.0),
        (217, 218, 0.14, 0xFBBF24, 2.0),
        (219, 220, 0.14, 0xFB7185, 2.0),
    ];

    for (idx, (from, to, bend, hex, width)) in links.into_iter().enumerate() {
        let edge_id = 301 + idx as u32;
        let p0 = pos_of(from);
        let p2 = pos_of(to);
        let p1 = curved_ctrl(p0, p2, bend);
        let mut e = EdgeInstance::quad_bezier(
            PrimitiveId(edge_id),
            p0,
            p1,
            p2,
            width,
            ColorRgba32::from_hex(hex, 0.85),
            0.85,
        );
        e.z_order = 0.0;
        scene.push_edge(e);
        names.insert(edge_id, format!("Link {from}->{to}"));
    }

    for (id, name, pos, radius, hex, prio) in nodes {
        let mut c = CircleInstance::new(
            PrimitiveId(id),
            pos,
            radius,
            ColorRgba32::from_hex(hex, 0.96),
            ColorRgba32::from_hex(0xF8FAFC, 0.90),
            1.8,
        );
        c.z_order = 2.0;
        scene.push_circle(c);
        names.insert(id, name.to_owned());
        scene.push_label(
            LabelInstance::new(
                PrimitiveId(id),
                pos,
                name,
                12.0,
                ColorRgba32::from_hex(0xF8FAFC, 1.0),
            )
            .with_priority(prio)
            .with_anchor(LabelAnchor::Below {
                offset_world: radius,
                offset_px: 3.0,
            }),
        );
    }

    // Deterministic world probes hitting Circle -> RoundedRect -> Circle -> Edge
    probes.push([-104.0, -76.0]); // Sched circle (id 205)
    probes.push([235.0, -90.0]); // Telemetry Bus rect (id 104)
    probes.push([-252.0, 32.0]); // API-GW circle (id 203)
    probes.push([-185.0, -82.0]); // Bezier edge 201->205
}

pub(crate) fn populate_chip_topology(
    scene: &mut GpuScene2D,
    names: &mut HashMap<u32, String>,
    probes: &mut Vec<[f32; 2]>,
) {
    // Outer silicon die frame
    let mut die = RoundedRectInstance::new(
        PrimitiveId(400),
        [-312.0, -134.0],
        [624.0, 268.0],
        16.0,
        ColorRgba32::from_hex(0x1E293B, 0.25),
        ColorRgba32::from_hex(0x64748B, 0.85),
        2.2,
    );
    die.z_order = 0.2;
    scene.push_rounded_rect(die);
    names.insert(400, "SoC Die Package".to_owned());

    let blocks: [RectSpec; 8] = [
        (401, "Core 0", [-286.0, -110.0], [116.0, 74.0], 0x38BDF8),
        (402, "Core 1", [-154.0, -110.0], [116.0, 74.0], 0x38BDF8),
        (403, "Core 2", [38.0, -110.0], [116.0, 74.0], 0x38BDF8),
        (404, "Core 3", [170.0, -110.0], [116.0, 74.0], 0x38BDF8),
        (405, "L3 Cache Ring", [-154.0, -12.0], [308.0, 56.0], 0x10B981),
        (406, "NPU Matrix", [-286.0, 58.0], [176.0, 56.0], 0xA78BFA),
        (407, "DMA Fabric", [-88.0, 58.0], [176.0, 56.0], 0xF59E0B),
        (408, "PCIe / IO", [110.0, 58.0], [176.0, 56.0], 0xFB7185),
    ];

    for (id, name, origin, size, hex) in blocks {
        let mut r = RoundedRectInstance::new(
            PrimitiveId(id),
            origin,
            size,
            10.0,
            ColorRgba32::from_hex(hex, 0.22),
            ColorRgba32::from_hex(hex, 0.90),
            2.0,
        );
        r.z_order = 1.0;
        scene.push_rounded_rect(r);
        names.insert(id, name.to_owned());
        scene.push_label(
            LabelInstance::new(
                PrimitiveId(id),
                [origin[0] + size[0] * 0.5, origin[1] + size[1] * 0.5],
                name,
                12.5,
                ColorRgba32::from_hex(0xF8FAFC, 1.0),
            )
            .with_priority(300)
            .with_anchor(LabelAnchor::Center),
        );
    }

    let routers: [(u32, &str, [f32; 2], f32, u32); 14] = [
        (421, "R0", [-228.0, -24.0], 10.0, 0x38BDF8),
        (422, "R1", [-96.0, -24.0], 10.0, 0x34D399),
        (423, "R2", [0.0, -24.0], 11.5, 0xFBBF24),
        (424, "R3", [96.0, -24.0], 10.0, 0x34D399),
        (425, "R4", [228.0, -24.0], 10.0, 0x38BDF8),
        (426, "R5", [-198.0, 46.0], 10.0, 0xC084FC),
        (427, "R6", [0.0, 46.0], 11.5, 0xF59E0B),
        (428, "R7", [198.0, 46.0], 10.0, 0xFB7185),
        (429, "PLL-L", [-298.0, 14.0], 8.5, 0x22D3EE),
        (430, "PLL-R", [298.0, 14.0], 8.5, 0x22D3EE),
        (431, "DDR-0", [-220.0, -126.0], 7.0, 0x94A3B8),
        (432, "DDR-1", [220.0, -126.0], 7.0, 0x94A3B8),
        (433, "SERDES-0", [-220.0, 126.0], 7.0, 0x94A3B8),
        (434, "SERDES-1", [220.0, 126.0], 7.0, 0x94A3B8),
    ];

    let rpos = |tid: u32| -> [f32; 2] {
        routers
            .iter()
            .find(|(id, ..)| *id == tid)
            .map_or([0.0, 0.0], |(_, _, p, ..)| *p)
    };

    let buses: [(u32, u32, f32, u32); 18] = [
        (421, 422, -0.12, 0x38BDF8),
        (422, 423, -0.10, 0x34D399),
        (423, 424, -0.10, 0x34D399),
        (424, 425, -0.12, 0x38BDF8),
        (421, 426, 0.16, 0xA78BFA),
        (422, 426, -0.10, 0x34D399),
        (423, 427, 0.08, 0xFBBF24),
        (424, 428, 0.10, 0x34D399),
        (425, 428, -0.16, 0xFB7185),
        (426, 427, 0.12, 0xF59E0B),
        (427, 428, 0.12, 0xFB7185),
        (429, 421, -0.15, 0x22D3EE),
        (429, 426, 0.15, 0x22D3EE),
        (430, 425, 0.15, 0x22D3EE),
        (430, 428, -0.15, 0x22D3EE),
        (431, 421, 0.08, 0x94A3B8),
        (432, 425, -0.08, 0x94A3B8),
        (433, 426, -0.08, 0x94A3B8),
    ];

    for (idx, (a, b, bend, hex)) in buses.into_iter().enumerate() {
        let eid = 460 + idx as u32;
        let p0 = rpos(a);
        let p2 = rpos(b);
        let p1 = curved_ctrl(p0, p2, bend);
        scene.push_edge(EdgeInstance::quad_bezier(
            PrimitiveId(eid),
            p0,
            p1,
            p2,
            2.4,
            ColorRgba32::from_hex(hex, 0.85),
            0.9,
        ));
        names.insert(eid, format!("Bus {a}-{b}"));
    }

    for (id, name, pos, radius, hex) in routers {
        let mut c = CircleInstance::new(
            PrimitiveId(id),
            pos,
            radius,
            ColorRgba32::from_hex(hex, 0.95),
            ColorRgba32::WHITE,
            1.6,
        );
        c.z_order = 2.5;
        scene.push_circle(c);
        names.insert(id, name.to_owned());
        scene.push_label(
            LabelInstance::new(
                PrimitiveId(id),
                pos,
                name,
                10.0,
                ColorRgba32::from_hex(0xE2E8F0, 1.0),
            )
            .with_priority(110)
            .with_anchor(LabelAnchor::Above {
                offset_world: radius,
                offset_px: 2.0,
            }),
        );
    }

    probes.push([0.0, -24.0]); // R2 central router
    probes.push([-10.0, 16.0]); // L3 Cache Ring rect
    probes.push([-198.0, 86.0]); // NPU Matrix rect
    probes.push([0.0, 46.0]); // R6 DMA router
}

pub(crate) fn populate_stress_1k(
    scene: &mut GpuScene2D,
    names: &mut HashMap<u32, String>,
    probes: &mut Vec<[f32; 2]>,
) {
    // 6 radial sectors * (15 rects + 60 circles + 100 edges) = 90 rects + 360 circles + 600 edges = 1,050 primitives
    scene.reserve(360, 90, 600);
    let sector_colors: [u32; 6] = [0x38BDF8, 0x34D399, 0xA78BFA, 0xFBBF24, 0xFB7185, 0x22D3EE];
    let sector_centers: [[f32; 2]; 6] = [
        [-340.0, -125.0],
        [0.0, -130.0],
        [340.0, -125.0],
        [-340.0, 125.0],
        [0.0, 130.0],
        [340.0, 125.0],
    ];

    let mut next_id = 1000u32;
    let mut all_nodes: Vec<(u32, [f32; 2])> = Vec::with_capacity(360);

    for (s_idx, &sc) in sector_centers.iter().enumerate() {
        let hex = sector_colors[s_idx];
        let sector_id = next_id;
        next_id += 1;

        let mut frame = RoundedRectInstance::new(
            PrimitiveId(sector_id),
            [sc[0] - 148.0, sc[1] - 106.0],
            [296.0, 212.0],
            16.0,
            ColorRgba32::from_hex(hex, 0.10),
            ColorRgba32::from_hex(hex, 0.65),
            1.8,
        );
        frame.z_order = 0.2;
        scene.push_rounded_rect(frame);
        let s_name = format!("Sector {s_idx}");
        names.insert(sector_id, s_name.clone());
        scene.push_label(
            LabelInstance::new(
                PrimitiveId(sector_id),
                [sc[0], sc[1] - 96.0],
                s_name,
                12.5,
                ColorRgba32::from_hex(0xF8FAFC, 1.0),
            )
            .with_priority(320)
            .with_anchor(LabelAnchor::Below {
                offset_world: 0.0,
                offset_px: 1.0,
            }),
        );

        // 14 inner micro-tiles per sector (6 * 15 = 90 total rects)
        for t in 0..14u32 {
            let col = (t % 7) as f32;
            let row = (t / 7) as f32;
            let rid = next_id;
            next_id += 1;
            let mut tile = RoundedRectInstance::new(
                PrimitiveId(rid),
                [sc[0] - 128.0 + col * 37.0, sc[1] - 58.0 + row * 94.0],
                [28.0, 16.0],
                4.0,
                ColorRgba32::from_hex(hex, 0.16),
                ColorRgba32::from_hex(hex, 0.45),
                1.0,
            );
            tile.z_order = 0.4;
            scene.push_rounded_rect(tile);
        }

        // 60 sunflower-packed circle nodes per sector (360 total circles)
        let golden_angle = 2.399_963_2f32;
        let base_node_idx = all_nodes.len();
        for n in 0..60u32 {
            let nid = next_id;
            next_id += 1;
            let frac = ((n as f32) + 0.5) / 60.0;
            let r_orbit = frac.sqrt() * 88.0;
            let theta = (n as f32) * golden_angle + (s_idx as f32) * 0.7;
            let pos = [sc[0] + r_orbit * theta.cos() * 1.25, sc[1] + r_orbit * theta.sin() * 0.88];
            let is_hub = n < 4;
            let radius = if is_hub {
                8.5 - (n as f32) * 0.6
            } else {
                3.6 + ((n % 4) as f32) * 0.65
            };
            let mut c = CircleInstance::new(
                PrimitiveId(nid),
                pos,
                radius,
                ColorRgba32::from_hex(hex, if is_hub { 0.96 } else { 0.80 }),
                ColorRgba32::from_hex(0xF8FAFC, if is_hub { 0.9 } else { 0.35 }),
                if is_hub { 1.4 } else { 0.6 },
            );
            c.z_order = if is_hub { 2.5 } else { 1.5 };
            c.lod_min_px = if is_hub { 0.5 } else { 2.2 };
            scene.push_circle(c);
            all_nodes.push((nid, pos));

            if is_hub {
                let hname = format!("S{s_idx}-H{n}");
                names.insert(nid, hname.clone());
                scene.push_label(
                    LabelInstance::new(
                        PrimitiveId(nid),
                        pos,
                        hname,
                        10.5,
                        ColorRgba32::from_hex(0xE2E8F0, 1.0),
                    )
                    .with_priority(160)
                    .with_anchor(LabelAnchor::Below {
                        offset_world: radius,
                        offset_px: 2.0,
                    }),
                );
            } else if n < 20 {
                let lname = format!("n{s_idx}.{n}");
                names.insert(nid, lname.clone());
                scene.push_label(
                    LabelInstance::new(
                        PrimitiveId(nid),
                        pos,
                        lname,
                        9.5,
                        ColorRgba32::from_hex(0xCBD5E1, 0.9),
                    )
                    .with_priority(30)
                    .with_min_zoom(1.05)
                    .with_anchor(LabelAnchor::Below {
                        offset_world: radius,
                        offset_px: 2.0,
                    }),
                );
            }
        }

        // 96 intra-sector Bezier edges per sector (576)
        for i in 0..60usize {
            let (_, p0) = all_nodes[base_node_idx + i];
            let target_a = (i + 1) % 60;
            let (_, p2a) = all_nodes[base_node_idx + target_a];
            let mut e1 = EdgeInstance::quad_bezier(
                PrimitiveId(next_id),
                p0,
                curved_ctrl(p0, p2a, 0.14),
                p2a,
                1.0,
                ColorRgba32::from_hex(hex, 0.50),
                0.55,
            );
            e1.lod_min_px = 0.25;
            scene.push_edge(e1);
            next_id += 1;

            if i < 36 {
                let target_b = (i + 7) % 60;
                let (_, p2b) = all_nodes[base_node_idx + target_b];
                let mut e2 = EdgeInstance::quad_bezier(
                    PrimitiveId(next_id),
                    p0,
                    curved_ctrl(p0, p2b, -0.18),
                    p2b,
                    0.85,
                    ColorRgba32::from_hex(hex, 0.40),
                    0.45,
                );
                e2.lod_min_px = 0.35;
                scene.push_edge(e2);
                next_id += 1;
            }
        }
    }

    // 24 inter-sector curved highway edges (576 + 24 = 600 edges -> 1,050 total primitives)
    for s in 0..6usize {
        let next_s = (s + 1) % 6;
        let opp_s = (s + 3) % 6;
        let hex = sector_colors[s];
        for lane in 0..4usize {
            let (_, p0) = all_nodes[s * 60 + lane];
            let target_sector = if lane < 2 { next_s } else { opp_s };
            let (_, p2) = all_nodes[target_sector * 60 + lane];
            let bend = if lane % 2 == 0 { 0.16 } else { -0.16 };
            let mut e = EdgeInstance::quad_bezier(
                PrimitiveId(next_id),
                p0,
                curved_ctrl(p0, p2, bend),
                p2,
                1.6,
                ColorRgba32::from_hex(hex, 0.65),
                0.70,
            );
            e.z_order = 0.1;
            scene.push_edge(e);
            next_id += 1;
        }
    }

    probes.push(all_nodes[0].1);
    probes.push(all_nodes[60].1);
    probes.push(all_nodes[180].1);
}
