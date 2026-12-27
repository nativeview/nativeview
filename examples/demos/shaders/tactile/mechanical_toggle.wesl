// Photorealistic tactile mechanical aerospace toggle switch: circular radial-brushed
// aluminum faceplate with chamfered 3D thickness, deep black recessed oval slot with chrome
// inner bevel, true 3D raymarched tapered metallic bat-handle lever pivoting smoothly across
// [-36 deg .. +36 deg] with physically cast real-time shadow, and recessed glowing LED dimple.

import package::common::{
    aa_fill, aa_step, over_pm, premul_rgba, resolve_accent, studio_camera, tactile_px, tactile_uv,
};
import package::sdf::{intersect_plane_z, intersect_sphere, sd_round_cone, sd_stadium};
import package::lighting::{fresnel_schlick, ground_shadow_disc, light_dir_3d, studio_env};
import package::brushed_metal::{brushed_linear_aluminum, brushed_radial_aluminum};
import package::led_glow::{led_metal_bloom, shade_led_dimple};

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

struct LeverGeom {
    a: vec3<f32>,
    b: vec3<f32>,
    r1: f32,
    r2: f32,
    center: vec3<f32>,
    bound_r: f32,
};

fn build_lever(progress: f32, h_disc: f32) -> LeverGeom {
    // Allow subtle spring overshoot beyond [0, 1] while keeping lever inside slot clearance.
    let p_clamped = clamp(progress, -0.18, 1.18);
    let ang = mix(-0.64, 0.64, p_clamped);
    let pivot = vec3<f32>(0.0, 0.0, h_disc - 0.075);
    let len = 0.58;
    let tip = pivot + vec3<f32>(sin(ang) * len, 0.025 * abs(sin(ang)), cos(ang) * len);
    let mid = (pivot + tip) * 0.5;
    return LeverGeom(pivot, tip, 0.064, 0.098, mid, len * 0.52 + 0.12);
}

fn calc_lever_normal(p: vec3<f32>, lv: LeverGeom) -> vec3<f32> {
    let e = 0.0020;
    let dx = sd_round_cone(p + vec3<f32>(e, 0.0, 0.0), lv.a, lv.b, lv.r1, lv.r2)
        - sd_round_cone(p - vec3<f32>(e, 0.0, 0.0), lv.a, lv.b, lv.r1, lv.r2);
    let dy = sd_round_cone(p + vec3<f32>(0.0, e, 0.0), lv.a, lv.b, lv.r1, lv.r2)
        - sd_round_cone(p - vec3<f32>(0.0, e, 0.0), lv.a, lv.b, lv.r1, lv.r2);
    let dz = sd_round_cone(p + vec3<f32>(0.0, 0.0, e), lv.a, lv.b, lv.r1, lv.r2)
        - sd_round_cone(p - vec3<f32>(0.0, 0.0, e), lv.a, lv.b, lv.r1, lv.r2);
    return normalize(vec3<f32>(dx, dy, dz) + vec3<f32>(0.0, 0.0, 1e-6));
}

// Fast 6-step physically soft shadow cast by the 3D bat-handle lever onto faceplate & table.
fn lever_soft_shadow(p: vec3<f32>, light3: vec3<f32>, lv: LeverGeom) -> f32 {
    var shade: f32 = 1.0;
    var t: f32 = 0.03;
    for (var i: i32 = 0; i < 6; i = i + 1) {
        let sp = p + light3 * t;
        let d = sd_round_cone(sp, lv.a, lv.b, lv.r1, lv.r2);
        shade = min(shade, clamp(3.4 * d / max(t, 0.06), 0.0, 1.0));
        t = t + clamp(d, 0.045, 0.14);
    }
    return clamp(shade, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = tactile_uv(pos, u.iResolution);
    let px = tactile_px(u.iResolution) * 1.12;
    let light3 = light_dir_3d(u.uLightDir);
    let accent = resolve_accent(u.uAccent);

    let r_disc = 0.65;
    let h_disc = 0.165 - clamp(u.uPress, 0.0, 1.0) * 0.015;
    let slot_half = 0.185;
    let slot_r = 0.115;
    let led_pos = vec2<f32>(0.0, -0.365);
    let led_r = 0.028;
    let led_on = smoothstep(0.32, 0.92, u.uProgress);

    let lv = build_lever(u.uProgress, h_disc);
    let ray = studio_camera(p, u.uTilt, h_disc * 0.72, 1.12);
    let view_dir = -ray.rd;

    // 1. Floor ground shadow on z = 0 (disc shadow + dynamic lever shadow cast past disc edge).
    var accum = vec4<f32>(0.0);
    let t_floor = intersect_plane_z(ray.ro, ray.rd, 0.0);
    if (t_floor > 0.0) {
        let f_xy = ray.ro.xy + ray.rd.xy * t_floor;
        accum = ground_shadow_disc(f_xy, vec2<f32>(0.0), r_disc, h_disc, light3, u.uDark);
        // Add subtle projected shadow of the tall lever tip if it extends past the disc rim.
        if (length(f_xy) < 1.12) {
            let lv_sh = 1.0 - lever_soft_shadow(vec3<f32>(f_xy.x, f_xy.y, 0.0), light3, lv);
            let lv_a = lv_sh * mix(0.11, 0.24, clamp(u.uDark, 0.0, 1.0));
            let sh_col = mix(vec3<f32>(0.05, 0.06, 0.09), vec3<f32>(0.0, 0.0, 0.01), clamp(u.uDark, 0.0, 1.0));
            accum = over_pm(vec4<f32>(sh_col * lv_a, lv_a), accum);
        }
    }

    // 2. Smooth brushed aluminum disc cylindrical sidewall.
    let a = dot(ray.rd.xy, ray.rd.xy);
    if (a > 1e-6) {
        let dir2 = ray.rd.xy / sqrt(a);
        let r_perp = abs(ray.ro.x * dir2.y - ray.ro.y * dir2.x);
        if (r_perp < r_disc + px * 1.4) {
            let b = dot(ray.ro.xy, ray.rd.xy);
            let r_eval = r_disc + px * 1.4;
            let disc = max(b * b - a * (dot(ray.ro.xy, ray.ro.xy) - r_eval * r_eval), 0.0);
            let t_side = (-b - sqrt(disc)) / a;
            if (t_side > 0.0) {
                let hp = ray.ro + ray.rd * t_side;
                if (hp.z >= -px * 1.4 && hp.z <= h_disc + px * 1.4) {
                    let cov = aa_fill(r_perp - r_disc, px)
                        * aa_step(0.0, hp.z, px * 0.9)
                        * (1.0 - aa_step(h_disc + px * 0.5, hp.z, px * 0.9));
                    if (cov > 0.001) {
                        let z_n = clamp(hp.z / max(h_disc, 0.01), 0.0, 1.0);
                        let n_cyl = normalize(vec3<f32>(hp.x, hp.y, 0.0));
                        let bevel_z = smoothstep(0.75, 1.0, z_n) * 0.45 - (1.0 - smoothstep(0.0, 0.14, z_n)) * 0.25;
                        let n = normalize(n_cyl + vec3<f32>(0.0, 0.0, bevel_z));
                        let silver = mix(vec3<f32>(0.88, 0.90, 0.93), vec3<f32>(0.74, 0.77, 0.82), clamp(u.uDark, 0.0, 1.0));
                        var side_col = brushed_linear_aluminum(z_n * 0.5, n, view_dir, light3, px, u.uDark, 0.22, silver);
                        side_col = side_col * mix(0.52, 1.0, smoothstep(0.0, 0.22, z_n));
                        accum = over_pm(premul_rgba(side_col, cov), accum);
                    }
                }
            }
        }
    }

    // 3. Top brushed aluminum faceplate + recessed black pill slot + glowing status LED dimple.
    let t_top = intersect_plane_z(ray.ro, ray.rd, h_disc);
    if (t_top > 0.0) {
        let top_xy = ray.ro.xy + ray.rd.xy * t_top;
        let r_top = length(top_xy);
        let cov_top = aa_fill(r_top - r_disc, px);
        if (cov_top > 0.001) {
            let r_dir = select(vec2<f32>(1.0, 0.0), top_xy / max(r_top, 1e-5), r_top > 1e-5);
            let r_n = r_top / r_disc;
            let outer_chamf = smoothstep(0.90, 1.0, r_n) * 0.82;
            let n_face = normalize(vec3<f32>(r_dir.x * outer_chamf, r_dir.y * outer_chamf, 1.0));

            let silver = mix(vec3<f32>(0.95, 0.96, 0.975), vec3<f32>(0.82, 0.85, 0.89), clamp(u.uDark, 0.0, 1.0));
            var face_col = brushed_radial_aluminum(top_xy, r_disc, n_face, view_dir, light3, px, u.uDark, silver);

            // Real-time soft cast shadow from the 3D bat-handle lever onto the faceplate!
            let lv_vis = lever_soft_shadow(vec3<f32>(top_xy.x, top_xy.y, h_disc), light3, lv);
            face_col = face_col * mix(0.46, 1.0, lv_vis);

            // Warm emissive LED light spill blooming onto adjacent brushed metal when ON.
            face_col = face_col + led_metal_bloom(top_xy - led_pos, led_r, led_on, accent, u.uDark);

            // Recessed LED dimple composite.
            let led_pm = shade_led_dimple(top_xy - led_pos, led_r, led_on, accent, light3.xy, px);
            face_col = mix(face_col, led_pm.rgb / max(led_pm.a, 1e-4), led_pm.a);

            // Deep recessed oval/stadium black slot with bright beveled chrome rim.
            let d_slot = sd_stadium(top_xy, slot_half, slot_r);
            let slot_bevel_cov = aa_fill(d_slot - 0.024, px);
            let slot_in_cov = aa_fill(d_slot, px);
            if (slot_bevel_cov > 0.001) {
                // Outward normal of the stadium perimeter for crisp recessed bevel lighting.
                let qx = clamp(top_xy.x, -slot_half, slot_half);
                let rim_vec = top_xy - vec2<f32>(qx, 0.0);
                let rim_dir = select(vec2<f32>(0.0, 1.0), rim_vec / max(length(rim_vec), 1e-5), length(rim_vec) > 1e-5);
                let bevel_n = normalize(vec3<f32>(-rim_dir.x * 0.75, -rim_dir.y * 0.75, 0.66));
                let bevel_col = studio_env(reflect(-view_dir, bevel_n), light3, 0.14, u.uDark) * silver;

                // Deep matte jet-black recessed slot interior with subtle depth gradient.
                var slot_col = vec3<f32>(0.038, 0.042, 0.048);
                let wall_ao = smoothstep(-0.045, 0.0, d_slot);
                slot_col = mix(slot_col, vec3<f32>(0.09, 0.095, 0.11), wall_ao * 0.45) * mix(0.60, 1.0, lv_vis);

                let slot_rgb = mix(bevel_col, slot_col, slot_in_cov);
                face_col = mix(face_col, slot_rgb, slot_bevel_cov);
            }

            face_col = clamp(face_col + vec3<f32>(clamp(u.uHover, 0.0, 1.0) * 0.025), vec3<f32>(0.0), vec3<f32>(1.0));
            accum = over_pm(premul_rgba(face_col, cov_top), accum);
        }
    }

    // 4. Bounded 3D raymarch of the tapered turned-chrome bat-handle lever!
    let bs = intersect_sphere(ray.ro, ray.rd, lv.center, lv.bound_r);
    if (bs.y > 0.0) {
        var t = max(bs.x, 0.0);
        let t_max = bs.y;
        var min_d: f32 = 1e5;
        var t_best: f32 = t;
        var hit = false;

        for (var i: i32 = 0; i < 18; i = i + 1) {
            let hp = ray.ro + ray.rd * t;
            let d = sd_round_cone(hp, lv.a, lv.b, lv.r1, lv.r2);
            if (d < min_d) {
                min_d = d;
                t_best = t;
            }
            if (d < 0.0007) {
                hit = true;
                t_best = t;
                break;
            }
            t = t + d;
            if (t > t_max) {
                break;
            }
        }

        let cov = select(aa_fill(min_d, px * 0.85), 1.0, hit);
        if (cov > 0.001) {
            let hp = ray.ro + ray.rd * t_best;
            // Clip lever cleanly where it emerges from the recessed dark slot.
            let above_slot = aa_step(h_disc - 0.048, hp.z, px * 1.1);
            let final_cov = cov * above_slot;
            if (final_cov > 0.001) {
                let n = calc_lever_normal(hp, lv);
                let ref_dir = reflect(-view_dir, n);
                let ndotv = max(dot(n, view_dir), 0.02);
                let h_vec = normalize(light3 + view_dir);

                // Satin-polished turned aerospace steel with bright overhead + fill studio softboxes
                // so the cylindrical lever gleams silver in both light and dark studio modes.
                let lever_dark = clamp(u.uDark, 0.0, 1.0) * 0.28;
                let env_chrome = studio_env(ref_dir, light3, 0.13, lever_dark);
                let env_satin = studio_env(ref_dir, light3, 0.30, lever_dark);
                let chrome_tint = vec3<f32>(0.93, 0.95, 0.98);
                let ndotl = max(dot(n, light3), 0.0);
                let fill_l = max(dot(n, normalize(vec3<f32>(-light3.x, -light3.y, 0.85))), 0.0);
                let fres = fresnel_schlick(ndotv, chrome_tint * 0.86);
                let spec_sharp = pow(max(dot(n, h_vec), 1e-5), 38.0);
                let spec_broad = pow(max(dot(n, h_vec), 1e-5), 8.5);

                // Ambient occlusion at the base neck where the lever enters the dark slot.
                let axis = lv.b - lv.a;
                let along = clamp(dot(hp - lv.a, axis) / max(dot(axis, axis), 1e-5), 0.0, 1.0);
                let base_ao = mix(0.52, 1.0, smoothstep(0.0, 0.30, along));
                let shaft_diff = chrome_tint * (0.24 + 0.44 * ndotl + 0.22 * fill_l);

                var lv_col = mix(shaft_diff, mix(env_satin, env_chrome, 0.55) * chrome_tint, 0.62) * base_ao;
                lv_col = lv_col + vec3<f32>(1.0, 0.995, 0.99) * (spec_sharp * 0.56 + spec_broad * 0.20) * base_ao;
                lv_col = lv_col + fres * env_chrome * 0.16 * base_ao;
                // Crisp specular highlight crown around the domed chrome bat tip.
                let tip_crown = smoothstep(0.84, 0.98, along) * smoothstep(0.35, 0.88, ndotv) * 0.18;
                lv_col = lv_col + vec3<f32>(0.98, 0.99, 1.0) * tip_crown;
                // Subtle warm orange bounce reflection near the lever shaft when LED is glowing.
                lv_col = lv_col + accent * led_on * 0.055 * (1.0 - along * 0.55);

                accum = over_pm(premul_rgba(lv_col, final_cov), accum);
            }
        }
    }

    return accum;
}
