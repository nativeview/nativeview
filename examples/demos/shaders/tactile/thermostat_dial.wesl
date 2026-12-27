// Photorealistic tactile smart thermostat dial: bright machined knurled metallic outer barrel
// rotating with uAngle, darker brushed-titanium chamfered bezel with inlaid orange-red index
// notch, recessed glossy jet-black OLED face with inner radial ring of 64 segmented ticks
// glowing warm amber-orange along the active arc (center left pure OLED black for crisp digits).

import package::common::{
    PI, TAU, aa_fill, aa_step, emissive_accent, fmod_pos, over_pm, premul_rgba, resolve_accent,
    studio_camera, tactile_px, tactile_uv, world_to_screen_angle,
};
import package::sdf::intersect_plane_z;
import package::lighting::{ground_shadow_disc, light_dir_3d, studio_env};
import package::brushed_metal::{brushed_linear_aluminum, brushed_radial_aluminum};
import package::knurl::shade_knurled_wall;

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
    uAngle: f32,
    uValue: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

fn shade_oled_face(
    xy: vec2<f32>,
    r_oled: f32,
    val_01: f32,
    accent: vec3<f32>,
    light3: vec3<f32>,
    view_dir: vec3<f32>,
    dark: f32,
    px: f32
) -> vec3<f32> {
    let r = length(xy);
    // Deep pure OLED black with ultra-subtle perimeter recess shadow.
    var col = vec3<f32>(0.011, 0.012, 0.016);

    // 66 crisp segmented radial ticks spanning 270 deg (7:30 clockwise to 4:30).
    let start_a = 2.3561945; // 3*PI/4
    let sweep_a = 4.7123890; // 3*PI/2
    let n_ticks = 64.0;
    let step_a = sweep_a / n_ticks;

    let scr_a = world_to_screen_angle(xy);
    let gap_half = 0.5 * (TAU - sweep_a);
    let rel = fmod_pos(scr_a - start_a + gap_half, TAU) - gap_half;

    if (r > 0.34 && r < 0.53 && rel >= -step_a * 0.5 && rel <= sweep_a + step_a * 0.5) {
        let idx = clamp(floor(rel / step_a + 0.5), 0.0, n_ticks);
        let tick_a = idx * step_a;
        var da = rel - tick_a;
        if (da > PI) {
            da = da - TAU;
        }
        if (da < -PI) {
            da = da + TAU;
        }

        let frac = idx / n_ticks;
        let v = clamp(val_01, 0.0, 1.0);

        // Subtle elongation right at the active leading-edge pointer (signature detail in ref_02/03).
        let ed = abs(frac - v) / 0.04;
        let tip_boost = exp(-ed * ed) * smoothstep(0.0, 0.04, v);
        let r_in = 0.382 - tip_boost * 0.016;
        let r_out = 0.486;

        let arc_d = abs(da) * max(r, 0.1);
        let d_tick = max(arc_d - 0.0052, max(r_in - r, r - r_out));
        let cov = aa_fill(d_tick, px * 0.95);

        // Active luminous OLED arc with a refined 3-tick trailing fade right past v.
        let lit = 1.0 - smoothstep(v - 0.005, v + 0.055, frac);
        let oled_lit = emissive_accent(accent, 0.16 + tip_boost * 0.18);
        let dim_tick = vec3<f32>(0.135, 0.14, 0.155);
        let tick_col = mix(dim_tick, oled_lit * (1.06 + tip_boost * 0.22), lit);

        // Soft emissive OLED bloom halo behind the active ticks.
        let rh = (r - 0.435) / 0.068;
        let radial_halo = exp(-rh * rh);
        let arc_lit = 1.0 - smoothstep(v, v + 0.06, clamp(rel / sweep_a, 0.0, 1.2));
        let end_mask = smoothstep(-0.04, 0.02, rel) * (1.0 - smoothstep(sweep_a - 0.02, sweep_a + 0.04, rel));
        col = col + oled_lit * radial_halo * arc_lit * end_mask * 0.12;

        col = mix(col, clamp(tick_col, vec3<f32>(0.0), vec3<f32>(1.0)), cov);
    }

    // Subtle curved sapphire OLED glass Fresnel highlight across upper-left edge.
    let dome_n = normalize(vec3<f32>(xy.x * 0.28, xy.y * 0.28, 1.0));
    let glass_env = studio_env(reflect(-view_dir, dome_n), light3, 0.10, dark);
    let glint = smoothstep(0.05, 0.62, dot(xy, light3.xy)) * 0.045;
    // Crisp dark recess vignette right under the inner metallic lip.
    let edge_ao = 1.0 - smoothstep(r_oled - 0.022, r_oled, r);
    col = col * (0.55 + 0.45 * edge_ao) + glass_env * glint;

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = tactile_uv(pos, u.iResolution);
    let px = tactile_px(u.iResolution) * 1.10;
    let light3 = light_dir_3d(u.uLightDir);
    let accent = resolve_accent(u.uAccent);

    let r_out = 0.695;
    let r_oled = 0.558;
    let h_dial = 0.225 - clamp(u.uPress, 0.0, 1.0) * 0.022;
    let z_oled = h_dial - 0.028;

    let ray = studio_camera(p, u.uTilt, h_dial * 0.45, 1.10);
    let view_dir = -ray.rd;

    // 1. Floor ground shadow on z = 0.
    var accum = vec4<f32>(0.0);
    let t_floor = intersect_plane_z(ray.ro, ray.rd, 0.0);
    if (t_floor > 0.0) {
        let f_xy = ray.ro.xy + ray.rd.xy * t_floor;
        accum = ground_shadow_disc(f_xy, vec2<f32>(0.0), r_out, h_dial, light3, u.uDark);
    }

    // 2. Analytic 3D knurled metallic outer cylinder wall (88 fine flutes rotating with uAngle).
    let a = dot(ray.rd.xy, ray.rd.xy);
    if (a > 1e-6) {
        let dir2 = ray.rd.xy / sqrt(a);
        let r_perp = abs(ray.ro.x * dir2.y - ray.ro.y * dir2.x);
        if (r_perp < r_out + px * 1.5) {
            let b = dot(ray.ro.xy, ray.rd.xy);
            let r_eval = r_out + px * 1.5;
            let disc = max(b * b - a * (dot(ray.ro.xy, ray.ro.xy) - r_eval * r_eval), 0.0);
            let t_side = (-b - sqrt(disc)) / a;
            if (t_side > 0.0) {
                let hp = ray.ro + ray.rd * t_side;
                if (hp.z >= -px * 1.5 && hp.z <= h_dial + px * 1.5) {
                    let phi = atan2(hp.y, hp.x + 1e-7);
                    let tooth_bump = cos((phi + u.uAngle) * 88.0) * 0.004;
                    let cov_lat = aa_fill(r_perp - (r_out + tooth_bump * 0.45), px);
                    let cov_bot = aa_step(0.0, hp.z - tooth_bump * 0.3, px * 0.9);
                    let cov_top_cut = 1.0 - aa_step(h_dial + px * 0.5, hp.z, px * 0.9);
                    let cov = cov_lat * cov_bot * cov_top_cut;
                    if (cov > 0.001) {
                        let z_n = clamp(hp.z / max(h_dial, 0.01), 0.0, 1.0);
                        let knurl_tint = vec3<f32>(0.88, 0.90, 0.93);
                        let wall_col = shade_knurled_wall(phi, z_n, u.uAngle, 88.0, view_dir, light3, px, u.uDark, knurl_tint);
                        accum = over_pm(premul_rgba(wall_col, cov), accum);
                    }
                }
            }
        }
    }

    // 3. Top brushed titanium bezel + inlaid orange index notch + recessed OLED screen.
    let t_top = intersect_plane_z(ray.ro, ray.rd, h_dial);
    if (t_top > 0.0) {
        let top_xy = ray.ro.xy + ray.rd.xy * t_top;
        let r_top = length(top_xy);
        let cov_outer = aa_fill(r_top - r_out, px);
        if (cov_outer > 0.001) {
            let r_dir = select(vec2<f32>(1.0, 0.0), top_xy / max(r_top, 1e-5), r_top > 1e-5);
            let ring_t = clamp((r_top - r_oled) / max(r_out - r_oled, 0.01), 0.0, 1.0);
            let outer_chamf = smoothstep(0.72, 1.0, ring_t) * 0.80;
            let inner_chamf = -(1.0 - smoothstep(0.0, 0.24, ring_t)) * 0.65;
            let slope = (ring_t - 0.42) * 0.30 + outer_chamf + inner_chamf;
            let n_bezel = normalize(vec3<f32>(r_dir.x * slope, r_dir.y * slope, 1.0));

            // Darker brushed titanium/gunmetal bezel contrasting against bright knurled skirt.
            let titanium = vec3<f32>(0.62, 0.65, 0.70);
            var bezel_col = brushed_radial_aluminum(top_xy, r_out, n_bezel, view_dir, light3, px, u.uDark, titanium);

            // Crisp bright inner bezel chrome lip framing the black OLED glass.
            let inner_lip_d = (r_top - (r_oled + 0.012)) / 0.011;
            bezel_col = clamp(bezel_col + vec3<f32>(0.30) * exp(-inner_lip_d * inner_lip_d), vec3<f32>(0.0), vec3<f32>(1.0));

            // Bright orange-red radial index notch inlaid across the outer bezel ring at uAngle.
            let scr_a = world_to_screen_angle(top_xy);
            var da = fmod_pos(scr_a - u.uAngle + PI, TAU) - PI;
            let notch_arc = abs(da) * max(r_top, 0.1);
            let d_notch = max(notch_arc - 0.0125, max((r_oled + 0.048) - r_top, r_top - (r_out - 0.014)));
            let notch_cov = aa_fill(d_notch, px * 0.9);
            bezel_col = mix(bezel_col, clamp(accent * 1.06, vec3<f32>(0.0), vec3<f32>(1.0)), notch_cov);

            // Recessed OLED glass face with inner metallic step parallax.
            let cov_oled = aa_fill(r_top - r_oled, px);
            var face_col = bezel_col;
            if (cov_oled > 0.001) {
                let t_oled = intersect_plane_z(ray.ro, ray.rd, z_oled);
                let oled_xy = ray.ro.xy + ray.rd.xy * max(t_oled, 0.0);
                let r_o = length(oled_xy);
                let oled_col = shade_oled_face(oled_xy, r_oled, u.uValue, accent, light3, view_dir, u.uDark, px);
                let in_wall_cov = aa_step(r_oled, r_o, px * 0.9);
                let wall_n = normalize(vec3<f32>(-oled_xy.x, -oled_xy.y, 0.25));
                let wall_col = brushed_linear_aluminum(r_o * 2.0, wall_n, view_dir, light3, px, u.uDark, 0.20, titanium) * 0.62;
                face_col = mix(bezel_col, mix(oled_col, wall_col, in_wall_cov), cov_oled);
            }

            face_col = clamp(face_col + vec3<f32>(clamp(u.uHover, 0.0, 1.0) * 0.025), vec3<f32>(0.0), vec3<f32>(1.0));
            accum = over_pm(premul_rgba(face_col, cov_outer), accum);
        }
    }

    return accum;
}
