// Photorealistic tactile studio mixer fader: dual left/right graduated tick ladders that
// darken below the active level, deep recessed black capsule slot with glowing orange-red
// active center bar, and a raymarched 3D sculpted brushed-aluminum concave saddle cap with
// a recessed orange-red center hairline groove and directional cast shadow.

import package::common::{
    aa_fill, emissive_accent, fmod_pos, over_pm, premul_rgba, resolve_accent, studio_camera,
    tactile_px, tactile_uv,
};
import package::sdf::{
    intersect_plane_z, intersect_sphere, sd_capsule2, sd_rbox3, smin,
};
import package::lighting::{ground_shadow_rbox, light_dir_3d};
import package::brushed_metal::brushed_linear_aluminum;

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uAccent: vec4<f32>,
    uLightDir: vec2<f32>,
    uTilt: f32,
    uDark: f32,
    uPress: f32,
    uHover: f32,
    uValue: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

// Smooth maximum for sculpted concave saddle trough subtraction.
fn smax(a: f32, b: f32, k: f32) -> f32 {
    return -smin(-a, -b, k);
}

// 3D SDF of the sculpted concave saddle fader cap centered at (0, cap_y, cap_z).
fn sd_fader_cap(p: vec3<f32>, cap_y: f32, cap_z: f32) -> f32 {
    let q = p - vec3<f32>(0.0, cap_y, cap_z);
    // Slightly tapered sides for authentic studio console silhouette.
    let taper = 1.0 - max(q.z, 0.0) * 0.24;
    let qt = vec3<f32>(q.x / max(taper, 0.8), q.y / max(taper, 0.8), q.z);
    let d_box = sd_rbox3(qt, vec3<f32>(0.305, 0.205, 0.124), 0.036);

    // Deeper concave cylindrical finger trough carved along the X axis across the top face.
    let trough_center = vec2<f32>(0.0, 0.124 + 0.255 - 0.054);
    let d_trough = length(vec2<f32>(q.y, q.z) - trough_center) - 0.255;
    return smax(d_box, -d_trough, 0.020);
}

fn calc_cap_normal(p: vec3<f32>, cap_y: f32, cap_z: f32) -> vec3<f32> {
    let e = 0.0022;
    let dx = sd_fader_cap(p + vec3<f32>(e, 0.0, 0.0), cap_y, cap_z)
        - sd_fader_cap(p - vec3<f32>(e, 0.0, 0.0), cap_y, cap_z);
    let dy = sd_fader_cap(p + vec3<f32>(0.0, e, 0.0), cap_y, cap_z)
        - sd_fader_cap(p - vec3<f32>(0.0, e, 0.0), cap_y, cap_z);
    let dz = sd_fader_cap(p + vec3<f32>(0.0, 0.0, e), cap_y, cap_z)
        - sd_fader_cap(p - vec3<f32>(0.0, 0.0, e), cap_y, cap_z);
    return normalize(vec3<f32>(dx, dy, dz) + vec3<f32>(0.0, 0.0, 1e-6));
}

fn shade_fader_floor(
    xy: vec2<f32>,
    cap_y: f32,
    accent: vec3<f32>,
    dark: f32,
    px: f32
) -> vec4<f32> {
    let k = clamp(dark, 0.0, 1.0);
    var out_pm = vec4<f32>(0.0);

    // 1. Dual left & right graduated tick ladders spanning y in [-0.64, 0.64].
    let ax = abs(xy.x);
    if (ax > 0.31 && ax < 0.56 && abs(xy.y) < 0.69) {
        let n_steps = 30.0;
        let y_min = -0.64;
        let y_span = 1.28;
        let step_y = y_span / n_steps;
        let idx = clamp(floor((xy.y - y_min) / step_y + 0.5), 0.0, n_steps);
        let ty = y_min + idx * step_y;
        let dy = abs(xy.y - ty);

        let mod5 = fmod_pos(idx + 0.01, 5.0);
        let is_major = mod5 < 0.5;
        let x_in = 0.355;
        let x_out = select(0.455, 0.515, is_major);
        let half_h = select(0.0052, 0.0072, is_major);

        let d_tick = max(dy - half_h, max(x_in - ax, ax - x_out));
        let cov = aa_fill(d_tick, px * 1.05);
        if (cov > 0.001) {
            let is_below = ty <= cap_y + 0.01;
            let col_lit = mix(vec3<f32>(0.10, 0.11, 0.13), vec3<f32>(0.92, 0.94, 0.97), k);
            let col_dim = mix(vec3<f32>(0.76, 0.78, 0.81), vec3<f32>(0.26, 0.29, 0.34), k);
            out_pm = over_pm(premul_rgba(select(col_dim, col_lit, is_below), cov), out_pm);
        }
    }

    // 2. Deep recessed black capsule slot at x = 0, y in [-0.64, 0.64].
    let d_slot = sd_capsule2(xy, vec2<f32>(0.0, -0.64), vec2<f32>(0.0, 0.64), 0.048);
    let slot_bevel_cov = aa_fill(d_slot - 0.010, px);
    let slot_cov = aa_fill(d_slot, px);
    if (slot_bevel_cov > 0.001) {
        // Subtle chamfered rim around the routed slot.
        let rim_col = mix(vec3<f32>(0.78, 0.80, 0.83), vec3<f32>(0.20, 0.22, 0.26), k);
        var slot_col = vec3<f32>(0.055, 0.06, 0.072);
        // Subtle dark depth inside the slot walls.
        slot_col = slot_col * (0.65 + 0.35 * smoothstep(-0.05, 0.0, d_slot));

        // Glowing warm orange-red active strip inside the lower portion of the slot (up to cap_y).
        let bar_top = clamp(cap_y, -0.62, 0.62);
        if (bar_top > -0.615) {
            let d_bar = sd_capsule2(xy, vec2<f32>(0.0, -0.625), vec2<f32>(0.0, bar_top), 0.022);
            let bar_cov = aa_fill(d_bar, px);
            let core = 1.0 - smoothstep(0.0, 0.024, abs(xy.x));
            let bar_rgb = emissive_accent(accent, core * 0.30);
            // Warm glow spilling softly onto the black inner slot walls.
            let wall_glow = exp(-max(d_bar, 0.0) * 32.0) * 0.22;
            slot_col = slot_col + accent * wall_glow;
            slot_col = mix(slot_col, bar_rgb, bar_cov);
        }

        let combined = mix(rim_col, slot_col, slot_cov);
        out_pm = over_pm(premul_rgba(combined, slot_bevel_cov), out_pm);
    }

    return out_pm;
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = tactile_uv(pos, u.iResolution);
    let px = tactile_px(u.iResolution) * 1.12;
    let light3 = light_dir_3d(u.uLightDir);
    let accent = resolve_accent(u.uAccent);

    let val = clamp(u.uValue, 0.0, 1.0);
    let cap_y = mix(-0.52, 0.52, val);
    let cap_z = 0.132 - clamp(u.uPress, 0.0, 1.0) * 0.018;

    let ray = studio_camera(p, u.uTilt, 0.08, 1.12);
    let view_dir = -ray.rd;

    // 1. Floor plane z = 0: ticks + black/orange slot, then soft directional cap shadow OVER them.
    var accum = vec4<f32>(0.0);
    let t_floor = intersect_plane_z(ray.ro, ray.rd, 0.0);
    if (t_floor > 0.0) {
        let f_xy = ray.ro.xy + ray.rd.xy * t_floor;
        let floor_pm = shade_fader_floor(f_xy, cap_y, accent, u.uDark, px);
        let sh_pm = ground_shadow_rbox(
            f_xy,
            vec2<f32>(0.0, cap_y),
            vec2<f32>(0.295, 0.195),
            0.036,
            cap_z + 0.11,
            light3,
            u.uDark
        );
        accum = over_pm(sh_pm, floor_pm);
    }

    // 2. Bounded 3D raymarch of the sculpted concave brushed-aluminum saddle cap.
    let cap_center = vec3<f32>(0.0, cap_y, cap_z);
    let bs = intersect_sphere(ray.ro, ray.rd, cap_center, 0.42);
    if (bs.y > 0.0) {
        var t = max(bs.x, 0.0);
        let t_max = bs.y;
        var min_d: f32 = 1e5;
        var t_best: f32 = t;
        var hit = false;

        for (var i: i32 = 0; i < 20; i = i + 1) {
            let hp = ray.ro + ray.rd * t;
            let d = sd_fader_cap(hp, cap_y, cap_z);
            if (d < min_d) {
                min_d = d;
                t_best = t;
            }
            if (d < 0.0008) {
                hit = true;
                t_best = t;
                break;
            }
            t = t + d;
            if (t > t_max) {
                break;
            }
        }

        let cov = select(aa_fill(min_d, px * 0.9), 1.0, hit);
        if (cov > 0.001) {
            let hp = ray.ro + ray.rd * t_best;
            let n = calc_cap_normal(hp, cap_y, cap_z);
            let q = hp - cap_center;

            // Fine horizontal brushed aluminum grain along X across the saddle.
            let metal_tint = mix(vec3<f32>(0.93, 0.945, 0.965), vec3<f32>(0.80, 0.83, 0.88), clamp(u.uDark, 0.0, 1.0));
            let top_mask = smoothstep(0.25, 0.72, n.z);
            let rough = mix(0.26, 0.18, top_mask);
            var col = brushed_linear_aluminum(q.y * 1.4, n, view_dir, light3, px, u.uDark, rough, metal_tint);

            // Richer concave trough shading emphasizing the sculpted cylindrical dip and cheeks.
            let trough_ao = mix(0.76, 1.08, clamp((q.y * q.y) / 0.032, 0.0, 1.0));
            col = col * mix(1.0, trough_ao, top_mask * 0.72);

            // Ambient occlusion along the bottom skirt where the cap hovers over the slot.
            let skirt_ao = mix(0.68, 1.0, smoothstep(-0.12, -0.02, q.z));
            col = col * skirt_ao;

            // Recessed glowing orange-red center hairline groove across the saddle valley!
            if (n.z > 0.35 && abs(q.x) < 0.285) {
                let d_line = max(abs(q.y) - 0.0115, abs(q.x) - 0.275);
                let line_cov = aa_fill(d_line, px * 0.85);
                // Crisp tiny groove bevel on top/bottom edges of the orange stripe.
                let gy = q.y / 0.026;
                let groove_sh = exp(-gy * gy) * 0.24 * (1.0 - line_cov);
                col = col * (1.0 - groove_sh);
                // Subtle warm orange reflection onto the concave metallic walls adjacent to the line.
                let warm_spill = exp(-abs(q.y) * 28.0) * 0.10 * (1.0 - smoothstep(0.24, 0.285, abs(q.x)));
                col = col + accent * warm_spill;
                let line_core = 1.0 - smoothstep(0.0, 0.012, abs(q.y));
                let line_rgb = emissive_accent(accent, line_core * 0.24);
                col = mix(col, line_rgb, line_cov);
            }

            col = clamp(col + vec3<f32>(clamp(u.uHover, 0.0, 1.0) * 0.025), vec3<f32>(0.0), vec3<f32>(1.0));
            accum = over_pm(premul_rgba(col, cov), accum);
        }
    }

    return accum;
}
