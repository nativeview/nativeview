// Photorealistic tactile analog hardware clock: chamfered brushed-steel bezel with 3D
// sidewall thickness, recessed dial face with soft inner bezel shadow, 60 crisp minute/hour
// ticks, tapered hour/minute hands with cast shadows, warm vermilion sweeping second hand,
// and subtle sapphire crystal reflection.

import package::common::{
    PI, TAU, aa_fill, aa_step, fmod_pos, over_pm, premul_rgba, resolve_accent, studio_camera,
    tactile_px, tactile_uv,
};
import package::sdf::{intersect_plane_z, sd_circle, sd_tapered_seg};
import package::lighting::{ground_shadow_disc, light_dir_3d, studio_env};
import package::brushed_metal::{brushed_linear_aluminum, brushed_radial_aluminum};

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
    uHours: f32,
    uMinutes: f32,
    uSeconds: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

fn clock_hand_dir(frac_turn: f32) -> vec2<f32> {
    let a = frac_turn * TAU;
    return vec2<f32>(sin(a), cos(a));
}

fn shade_clock_dial(
    xy: vec2<f32>,
    r_dial: f32,
    light3: vec3<f32>,
    view_dir: vec3<f32>,
    accent: vec3<f32>,
    dark: f32,
    px: f32
) -> vec3<f32> {
    let r = length(xy);
    let k = clamp(dark, 0.0, 1.0);

    // Matte porcelain-white dial in light mode, deep obsidian instrument dial in dark mode.
    var col = mix(vec3<f32>(0.968, 0.970, 0.974), vec3<f32>(0.068, 0.074, 0.088), k);

    // Subtle recessed inner bezel cast shadow + radial perimeter AO.
    let rim_dist = max(r_dial - r, 0.0);
    let rim_ao = 1.0 - (1.0 - smoothstep(0.0, 0.095, rim_dist)) * mix(0.22, 0.42, k);
    let shadow_shift = xy + light3.xy * 0.048;
    let inner_cast = smoothstep(r_dial - 0.075, r_dial + 0.015, length(shadow_shift)) * mix(0.14, 0.24, k);
    col = col * rim_ao * (1.0 - inner_cast);

    // 60 crisp minute ticks + 12 bold hour ticks via exact polar coordinates.
    let ang = fmod_pos(atan2(xy.x, xy.y + 1e-7), TAU);
    let sec_step = TAU / 60.0;
    let idx = floor(ang / sec_step + 0.5);
    let local_a = ang - idx * sec_step;
    let arc_d = abs(local_a) * max(r, 0.05);

    let hr_step = TAU / 12.0;
    let hr_idx = floor(ang / hr_step + 0.5);
    let hr_a = ang - hr_idx * hr_step;
    let hr_arc_d = abs(hr_a) * max(r, 0.05);

    // Minor minute ticks: r in [0.515, 0.558], half-width 0.0052.
    let d_min_rad = max(0.515 - r, r - 0.558);
    let d_min = max(arc_d - 0.0052, d_min_rad);
    let min_cov = aa_fill(d_min, px);

    // Major hour ticks: r in [0.472, 0.558], half-width 0.0115.
    let d_hr_rad = max(0.472 - r, r - 0.558);
    let d_hr = max(hr_arc_d - 0.0115, d_hr_rad);
    let hr_cov = aa_fill(d_hr, px);

    let tick_ink = mix(vec3<f32>(0.08, 0.085, 0.095), vec3<f32>(0.90, 0.92, 0.96), k);
    let minor_ink = mix(vec3<f32>(0.22, 0.23, 0.25), vec3<f32>(0.54, 0.57, 0.63), k);
    col = mix(col, minor_ink, min_cov);
    col = mix(col, tick_ink, hr_cov);

    // Hand geometry (12 o'clock = +Y, sweeping clockwise).
    let hr_dir = clock_hand_dir(u.uHours / 12.0);
    let mn_dir = clock_hand_dir(u.uMinutes / 60.0);
    let sc_dir = clock_hand_dir(u.uSeconds / 60.0);

    let hand_col = mix(vec3<f32>(0.085, 0.09, 0.10), vec3<f32>(0.93, 0.945, 0.97), k);
    let sh_col = mix(vec3<f32>(0.04, 0.05, 0.08), vec3<f32>(0.0, 0.0, 0.0), k);
    let sh_off_hr = -light3.xy * 0.018;
    let sh_off_mn = -light3.xy * 0.028;
    let sh_off_sc = -light3.xy * 0.036;

    // Hour hand shadow + fill.
    let d_hr_sh = sd_tapered_seg(xy - sh_off_hr, -hr_dir * 0.065, hr_dir * 0.305, 0.023, 0.015);
    let hr_sh = (1.0 - smoothstep(-0.005, 0.026, d_hr_sh)) * mix(0.18, 0.42, k);
    col = mix(col, sh_col, hr_sh);
    let d_hr_hand = sd_tapered_seg(xy, -hr_dir * 0.065, hr_dir * 0.305, 0.022, 0.014);
    let hr_h_cov = aa_fill(d_hr_hand, px);
    let hr_lit = hand_col + vec3<f32>(0.08) * smoothstep(-0.015, 0.015, dot(xy, vec2<f32>(-hr_dir.y, hr_dir.x)));
    col = mix(col, clamp(hr_lit, vec3<f32>(0.0), vec3<f32>(1.0)), hr_h_cov);

    // Minute hand shadow + fill.
    let d_mn_sh = sd_tapered_seg(xy - sh_off_mn, -mn_dir * 0.075, mn_dir * 0.455, 0.017, 0.010);
    let mn_sh = (1.0 - smoothstep(-0.005, 0.032, d_mn_sh)) * mix(0.17, 0.42, k);
    col = mix(col, sh_col, mn_sh);
    let d_mn_hand = sd_tapered_seg(xy, -mn_dir * 0.075, mn_dir * 0.455, 0.016, 0.0095);
    let mn_h_cov = aa_fill(d_mn_hand, px);
    col = mix(col, hand_col, mn_h_cov);

    // Sweeping vermilion second hand shadow + needle + center cap.
    let d_sc_sh = sd_tapered_seg(xy - sh_off_sc, -sc_dir * 0.125, sc_dir * 0.495, 0.007, 0.005);
    let sc_sh = (1.0 - smoothstep(-0.004, 0.034, d_sc_sh)) * mix(0.14, 0.36, k);
    col = mix(col, sh_col, sc_sh);

    let d_sc_hand = sd_tapered_seg(xy, -sc_dir * 0.125, sc_dir * 0.495, 0.0068, 0.0048);
    let d_sc_cap = sd_circle(xy, 0.031);
    let sc_cov = aa_fill(min(d_sc_hand, d_sc_cap), px);
    col = mix(col, accent, sc_cov);

    // Metallic brushed center pin rivet.
    let pin_cov = aa_fill(sd_circle(xy, 0.0115), px);
    let pin_col = mix(vec3<f32>(0.22, 0.24, 0.28), vec3<f32>(0.92, 0.94, 0.97), smoothstep(-0.01, 0.01, dot(xy, light3.xy)));
    col = mix(col, pin_col, pin_cov);

    // Subtle sapphire crystal dome gloss over upper-left quadrant.
    let dome_n = normalize(vec3<f32>(xy.x * 0.24, xy.y * 0.24, 1.0));
    let glass_ref = studio_env(reflect(-view_dir, dome_n), light3, 0.12, dark);
    let sheen_mask = smoothstep(-0.15, 0.55, dot(xy, light3.xy)) * 0.045;
    col = col + glass_ref * sheen_mask;

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = tactile_uv(pos, u.iResolution);
    let px = tactile_px(u.iResolution) * 1.08;
    let light3 = light_dir_3d(u.uLightDir);
    let accent = resolve_accent(u.uAccent);

    let r_out = 0.72;
    let r_dial = 0.595;
    let h_bezel = 0.175 - clamp(u.uPress, 0.0, 1.0) * 0.015;
    let z_dial = h_bezel - 0.042;

    let ray = studio_camera(p, u.uTilt, h_bezel * 0.48, 1.08);
    let view_dir = -ray.rd;

    // 1. Floor ground shadow on z = 0.
    var accum = vec4<f32>(0.0);
    let t_floor = intersect_plane_z(ray.ro, ray.rd, 0.0);
    if (t_floor > 0.0) {
        let f_xy = ray.ro.xy + ray.rd.xy * t_floor;
        accum = ground_shadow_disc(f_xy, vec2<f32>(0.0), r_out, h_bezel, light3, u.uDark);
    }

    // 2. Outer cylindrical brushed-steel wall (visible as uTilt increases).
    let a = dot(ray.rd.xy, ray.rd.xy);
    if (a > 1e-6) {
        let dir2 = ray.rd.xy / sqrt(a);
        let r_perp = abs(ray.ro.x * dir2.y - ray.ro.y * dir2.x);
        if (r_perp < r_out + px * 1.4) {
            let b = dot(ray.ro.xy, ray.rd.xy);
            let r_eval = r_out + px * 1.4;
            let disc = max(b * b - a * (dot(ray.ro.xy, ray.ro.xy) - r_eval * r_eval), 0.0);
            let t_side = (-b - sqrt(disc)) / a;
            if (t_side > 0.0) {
                let hp = ray.ro + ray.rd * t_side;
                if (hp.z >= -px * 1.4 && hp.z <= h_bezel + px * 1.4) {
                    let cov_lat = aa_fill(r_perp - r_out, px);
                    let cov_bot = aa_step(0.0, hp.z, px * 0.9);
                    let cov_top_cut = 1.0 - aa_step(h_bezel + px * 0.5, hp.z, px * 0.9);
                    let cov = cov_lat * cov_bot * cov_top_cut;
                    if (cov > 0.001) {
                        let z_n = clamp(hp.z / max(h_bezel, 0.01), 0.0, 1.0);
                        let n_cyl = normalize(vec3<f32>(hp.x, hp.y, 0.0));
                        let bevel_z = smoothstep(0.78, 1.0, z_n) * 0.45 - (1.0 - smoothstep(0.0, 0.14, z_n)) * 0.25;
                        let n = normalize(n_cyl + vec3<f32>(0.0, 0.0, bevel_z));
                        let metal_tint = mix(vec3<f32>(0.84, 0.86, 0.89), vec3<f32>(0.72, 0.75, 0.80), clamp(u.uDark, 0.0, 1.0));
                        var side_col = brushed_linear_aluminum(z_n * 0.6, n, view_dir, light3, px, u.uDark, 0.24, metal_tint);
                        side_col = side_col * mix(0.55, 1.0, smoothstep(0.0, 0.22, z_n));
                        accum = over_pm(premul_rgba(side_col, cov), accum);
                    }
                }
            }
        }
    }

    // 3. Top bezel plane (z = h_bezel) + true 3D recessed dial plane (z = z_dial).
    let t_top = intersect_plane_z(ray.ro, ray.rd, h_bezel);
    if (t_top > 0.0) {
        let top_xy = ray.ro.xy + ray.rd.xy * t_top;
        let r_top = length(top_xy);
        let cov_outer = aa_fill(r_top - r_out, px);
        if (cov_outer > 0.001) {
            // Evaluate recessed dial + inner metallic bezel step.
            var face_col = vec3<f32>(0.5);
            let cov_inner_open = aa_fill(r_top - r_dial, px);

            // Outer chamfered brushed steel bezel ring.
            let r_dir = select(vec2<f32>(1.0, 0.0), top_xy / max(r_top, 1e-5), r_top > 1e-5);
            let ring_t = clamp((r_top - r_dial) / max(r_out - r_dial, 0.01), 0.0, 1.0);
            // Smooth rounded crown profile across the bezel width: slopes inward near glass, outward near rim.
            let crown_slope = (ring_t - 0.45) * 1.15;
            let outer_chamfer = smoothstep(0.76, 1.0, ring_t) * 0.75;
            let inner_chamfer = -(1.0 - smoothstep(0.0, 0.22, ring_t)) * 0.65;
            let bezel_n = normalize(vec3<f32>(r_dir.x * (crown_slope * 0.35 + outer_chamfer + inner_chamfer), r_dir.y * (crown_slope * 0.35 + outer_chamfer + inner_chamfer), 1.0));
            let bezel_tint = mix(vec3<f32>(0.76, 0.785, 0.82), vec3<f32>(0.74, 0.77, 0.82), clamp(u.uDark, 0.0, 1.0));
            var bezel_col = brushed_radial_aluminum(top_xy, r_out, bezel_n, view_dir, light3, px, u.uDark, bezel_tint);
            // Crisp specular chrome hairline at inner bezel lip.
            let lip_d = (r_top - (r_dial + 0.012)) / 0.010;
            let inner_lip = exp(-lip_d * lip_d) * 0.26;
            bezel_col = clamp(bezel_col + vec3<f32>(inner_lip), vec3<f32>(0.0), vec3<f32>(1.0));

            if (cov_inner_open > 0.001) {
                let t_dial = intersect_plane_z(ray.ro, ray.rd, z_dial);
                let dial_xy = ray.ro.xy + ray.rd.xy * max(t_dial, 0.0);
                let r_d = length(dial_xy);
                let dial_col = shade_clock_dial(dial_xy, r_dial, light3, view_dir, accent, u.uDark, px);
                // If parallax reveals the recessed inner vertical wall (r_d > r_dial), shade inner chrome wall.
                let in_wall_cov = aa_step(r_dial, r_d, px * 0.9);
                let wall_n = normalize(vec3<f32>(-dial_xy.x, -dial_xy.y, 0.25));
                let inner_wall_col = brushed_linear_aluminum(r_d * 2.0, wall_n, view_dir, light3, px, u.uDark, 0.22, bezel_tint) * 0.68;
                let recess_col = mix(dial_col, inner_wall_col, in_wall_cov);
                face_col = mix(bezel_col, recess_col, cov_inner_open);
            } else {
                face_col = bezel_col;
            }

            // Subtle hover brighten lift.
            face_col = clamp(face_col + vec3<f32>(clamp(u.uHover, 0.0, 1.0) * 0.025), vec3<f32>(0.0), vec3<f32>(1.0));
            accum = over_pm(premul_rgba(face_col, cov_outer), accum);
        }
    }

    return accum;
}
