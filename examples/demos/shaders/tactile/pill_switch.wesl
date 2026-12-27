// Photorealistic tactile ceramic pill toggle switch: sculpted matte porcelain stadium
// housing with visible 3D outer wall and deep recessed cavity that cross-fades from cool
// ceramic grey (OFF) to vibrant warm orange-red (ON), paired with a heavy circular radial-
// brushed metal puck sliding smoothly across the basin with shifting contact shadow and
// warm orange cavity bounce reflection.

import package::common::{
    aa_fill, aa_step, over_pm, premul_rgba, resolve_accent, studio_camera, tactile_px, tactile_uv,
};
import package::sdf::{intersect_plane_z, intersect_sphere, sd_stadium, smin};
import package::lighting::{ground_shadow_stadium, light_dir_3d, studio_env};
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
    uProgress: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

fn smax(a: f32, b: f32, k: f32) -> f32 {
    return -smin(-a, -b, k);
}

// 3D SDF of the ceramic stadium housing with deep recessed pill cavity.
fn sd_pill_housing(p: vec3<f32>) -> f32 {
    let half_len = 0.285;
    let r_out = 0.455;
    let r_in = 0.305;
    let h_body = 0.215;
    let z_floor = 0.042;
    let lip_r = 0.036;

    // Outer rounded stadium extrusion: z in [0, h_body].
    let d_out_2d = sd_stadium(p.xy, half_len, r_out - lip_r);
    let d_out_z = abs(p.z - h_body * 0.5) - (h_body * 0.5 - lip_r);
    let d_outer = length(max(vec2<f32>(d_out_2d, d_out_z), vec2<f32>(0.0)))
        + min(max(d_out_2d, d_out_z), 0.0)
        - lip_r;

    // Inner recessed cavity subtraction: z >= z_floor, xy inside inner stadium.
    let d_in_2d = sd_stadium(p.xy, half_len, r_in);
    let d_cavity = max(d_in_2d, z_floor - p.z);

    return smax(d_outer, -d_cavity, 0.022);
}

fn calc_housing_normal(p: vec3<f32>) -> vec3<f32> {
    let e = 0.0022;
    let dx = sd_pill_housing(p + vec3<f32>(e, 0.0, 0.0))
        - sd_pill_housing(p - vec3<f32>(e, 0.0, 0.0));
    let dy = sd_pill_housing(p + vec3<f32>(0.0, e, 0.0))
        - sd_pill_housing(p - vec3<f32>(0.0, e, 0.0));
    let dz = sd_pill_housing(p + vec3<f32>(0.0, 0.0, e))
        - sd_pill_housing(p - vec3<f32>(0.0, 0.0, e));
    return normalize(vec3<f32>(dx, dy, dz) + vec3<f32>(0.0, 0.0, 1e-6));
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = tactile_uv(pos, u.iResolution);
    let px = tactile_px(u.iResolution) * 1.12;
    let light3 = light_dir_3d(u.uLightDir);
    let accent = resolve_accent(u.uAccent);
    let k = clamp(u.uDark, 0.0, 1.0);

    let on_mix = clamp(u.uProgress, 0.0, 1.0);
    let puck_travel = clamp(u.uProgress, -0.035, 1.035);
    let puck_x = mix(-0.280, 0.280, puck_travel);
    let r_puck = 0.285;
    let z_floor = 0.042;
    let h_puck = 0.240 - clamp(u.uPress, 0.0, 1.0) * 0.022;

    let ray = studio_camera(p, u.uTilt, 0.11, 1.12);
    let view_dir = -ray.rd;

    // 1. Floor ground shadow on z = 0.
    var accum = vec4<f32>(0.0);
    let t_floor = intersect_plane_z(ray.ro, ray.rd, 0.0);
    if (t_floor > 0.0) {
        let f_xy = ray.ro.xy + ray.rd.xy * t_floor;
        accum = ground_shadow_stadium(f_xy, 0.285, 0.455, 0.215, light3, u.uDark);
    }

    // 2. Bounded 3D raymarch of the sculpted matte ceramic stadium housing + recessed cavity.
    var housing_t: f32 = 1e6;
    var housing_pm = vec4<f32>(0.0);
    let bs = intersect_sphere(ray.ro, ray.rd, vec3<f32>(0.0, 0.0, 0.11), 0.80);
    if (bs.y > 0.0) {
        var t = max(bs.x, 0.0);
        let t_max = bs.y;
        var min_d: f32 = 1e5;
        var t_best: f32 = t;
        var hit = false;

        for (var i: i32 = 0; i < 22; i = i + 1) {
            let hp = ray.ro + ray.rd * t;
            let d = sd_pill_housing(hp);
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
            housing_t = t_best;
            let n = calc_housing_normal(hp);

            let d_in = sd_stadium(hp.xy, 0.285, 0.305);
            let is_cavity_floor = (1.0 - smoothstep(0.048, 0.085, hp.z)) * (1.0 - smoothstep(-0.025, 0.015, d_in));
            let is_inner_wall = (1.0 - smoothstep(-0.015, 0.030, d_in)) * (1.0 - smoothstep(0.160, 0.205, hp.z));

            // Matte ceramic white housing (light mode) vs sleek obsidian ceramic (dark mode).
            let shell_base = mix(vec3<f32>(0.945, 0.950, 0.960), vec3<f32>(0.155, 0.170, 0.200), k);
            let ndotl = max(dot(n, light3), 0.0);
            let fill_l = max(dot(n, normalize(vec3<f32>(-light3.x, -light3.y, 0.65))), 0.0);
            let h_vec = normalize(light3 + view_dir);
            let spec_ceramic = pow(max(dot(n, h_vec), 1e-5), 22.0) * mix(0.16, 0.24, k);

            // Outer wall vertical ambient occlusion + crisp top rim light.
            let wall_ao = mix(0.84, 1.0, smoothstep(0.0, 0.14, hp.z));
            var shell_col = shell_base * (0.72 + 0.30 * ndotl + 0.10 * fill_l) * wall_ao + vec3<f32>(spec_ceramic);

            // Cavity basin color: smooth crossfade from cool ceramic grey (OFF) to rich vermilion-orange (ON).
            let basin_off = mix(vec3<f32>(0.865, 0.875, 0.892), vec3<f32>(0.065, 0.072, 0.088), k);
            let basin_on = accent * vec3<f32>(1.03, 0.98, 0.94);
            var basin_col = mix(basin_off, basin_on, on_mix);

            // Deep inner perimeter ambient occlusion where the basin floor meets the vertical inner walls.
            let wall_dist = max(-d_in, 0.0);
            let corner_ao = 1.0 - (1.0 - smoothstep(0.0, 0.105, wall_dist)) * mix(0.26, 0.48, k);
            let upper_shadow = smoothstep(-0.08, 0.02, d_in + dot(hp.xy, light3.xy) * 0.06) * mix(0.16, 0.28, k);
            basin_col = basin_col * corner_ao * (1.0 - upper_shadow) * (0.86 + 0.18 * ndotl);

            // Soft shifting puck contact + directional cast shadow on the recessed basin floor!
            let sh_off = -light3.xy * 0.075;
            let d_pk_contact = length(hp.xy - vec2<f32>(puck_x, 0.0)) - r_puck;
            let d_pk_cast = length(hp.xy - vec2<f32>(puck_x, 0.0) - sh_off) - r_puck * 0.96;
            let pk_ao = (1.0 - smoothstep(-0.02, 0.075, d_pk_contact)) * mix(0.32, 0.56, k);
            let pk_cast = (1.0 - smoothstep(-0.04, 0.155, d_pk_cast)) * mix(0.22, 0.44, k);
            let pk_sh = clamp(pk_ao + pk_cast * (1.0 - pk_ao * 0.5), 0.0, 0.72);
            let sh_tint = mix(vec3<f32>(0.08, 0.09, 0.12), accent * 0.30, on_mix * 0.65);
            basin_col = mix(basin_col, sh_tint, pk_sh * 0.78);

            // Blend basin floor and subtle warm orange bounce tint along the inner ceramic walls.
            let inner_wall_tinted = mix(shell_col * (0.84 + 0.16 * smoothstep(z_floor, 0.21, hp.z)), basin_col * 0.94, 0.35 * on_mix + 0.15);
            var h_col = mix(shell_col, inner_wall_tinted, is_inner_wall);
            h_col = mix(h_col, basin_col, is_cavity_floor);
            h_col = clamp(h_col + vec3<f32>(clamp(u.uHover, 0.0, 1.0) * 0.02), vec3<f32>(0.0), vec3<f32>(1.0));
            housing_pm = premul_rgba(h_col, cov);
        }
    }

    // 3. Analytic heavy circular brushed-metal sliding puck inside the cavity.
    var puck_t: f32 = 1e6;
    var puck_pm = vec4<f32>(0.0);
    let puck_c = vec2<f32>(puck_x, 0.0);
    let silver = mix(vec3<f32>(0.95, 0.965, 0.98), vec3<f32>(0.84, 0.87, 0.91), k);

    // 3a. Puck cylindrical brushed sidewall (with warm orange cavity bounce on lower skirt when ON!).
    let a = dot(ray.rd.xy, ray.rd.xy);
    if (a > 1e-6) {
        let dir2 = ray.rd.xy / sqrt(a);
        let oc = ray.ro.xy - puck_c;
        let r_perp = abs(oc.x * dir2.y - oc.y * dir2.x);
        if (r_perp < r_puck + px * 1.4) {
            let b = dot(oc, ray.rd.xy);
            let r_eval = r_puck + px * 1.4;
            let disc = max(b * b - a * (dot(oc, oc) - r_eval * r_eval), 0.0);
            let t_side = (-b - sqrt(disc)) / a;
            if (t_side > 0.0) {
                let hp = ray.ro + ray.rd * t_side;
                if (hp.z >= z_floor - px * 1.4 && hp.z <= h_puck + px * 1.4) {
                    let cov = aa_fill(r_perp - r_puck, px)
                        * aa_step(z_floor, hp.z, px * 0.9)
                        * (1.0 - aa_step(h_puck + px * 0.5, hp.z, px * 0.9));
                    if (cov > 0.001) {
                        let z_n = clamp((hp.z - z_floor) / max(h_puck - z_floor, 0.01), 0.0, 1.0);
                        let rel_xy = hp.xy - puck_c;
                        let n_cyl = normalize(vec3<f32>(rel_xy.x, rel_xy.y, 0.0));
                        let bevel_z = smoothstep(0.76, 1.0, z_n) * 0.48 - (1.0 - smoothstep(0.0, 0.16, z_n)) * 0.20;
                        let n = normalize(n_cyl + vec3<f32>(0.0, 0.0, bevel_z));
                        var s_col = brushed_linear_aluminum(z_n * 0.8, n, view_dir, light3, px, u.uDark, 0.17, silver);
                        // Warm orange cavity floor bounce reflection onto the lower chrome skirt!
                        let bounce = (1.0 - smoothstep(0.0, 0.58, z_n)) * on_mix * 0.30;
                        s_col = mix(s_col, s_col * 0.55 + accent * 0.72, bounce);
                        s_col = s_col * mix(0.62, 1.0, smoothstep(0.0, 0.18, z_n));
                        puck_pm = over_pm(premul_rgba(s_col, cov), puck_pm);
                        puck_t = min(puck_t, t_side);
                    }
                }
            }
        }
    }

    // 3b. Puck radial-brushed top cap with concentric machined chamfered rings.
    let t_top = intersect_plane_z(ray.ro, ray.rd, h_puck);
    if (t_top > 0.0) {
        let local_xy = ray.ro.xy + ray.rd.xy * t_top - puck_c;
        let r_top = length(local_xy);
        let cov_top = aa_fill(r_top - r_puck, px);
        if (cov_top > 0.001) {
            let r_dir = select(vec2<f32>(1.0, 0.0), local_xy / max(r_top, 1e-5), r_top > 1e-5);
            let r_n = r_top / r_puck;
            let ring_c = (r_n - 0.84) / 0.032;
            let ring_dip = exp(-ring_c * ring_c);
            let slope = -r_n * 0.08 + ring_c * ring_dip * 0.72 + smoothstep(0.90, 1.0, r_n) * 0.88;
            let n_top = normalize(vec3<f32>(r_dir.x * slope, r_dir.y * slope, 1.0));
            var cap_col = brushed_radial_aluminum(local_xy, r_puck * 0.90, n_top, view_dir, light3, px, u.uDark, silver);
            cap_col = cap_col * (1.0 - ring_dip * 0.32);
            let rim_lit = smoothstep(-0.35, 0.85, dot(r_dir, light3.xy));
            cap_col = mix(cap_col, cap_col * mix(0.45, 1.16, rim_lit), smoothstep(0.93, 1.0, r_n) * 0.65);
            puck_pm = over_pm(premul_rgba(cap_col, cov_top), puck_pm);
            puck_t = min(puck_t, t_top);
        }
    }

    // Depth-ordered compositing: if the front ceramic lip is closer to the camera than the puck
    // (at high tilt), the front ceramic rim naturally occludes the bottom edge of the puck!
    if (puck_t < housing_t) {
        accum = over_pm(housing_pm, accum);
        accum = over_pm(puck_pm, accum);
    } else {
        accum = over_pm(puck_pm, accum);
        accum = over_pm(housing_pm, accum);
    }

    return accum;
}
