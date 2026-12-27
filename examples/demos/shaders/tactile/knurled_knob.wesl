// Photorealistic tactile knurled aluminum rotary knob: 3D vertical fluted cylinder rotating
// with uAngle, chamfered outer lip + machined concentric inner trench, world-light-locked
// radial anisotropic brushed aluminum face, recessed glossy orange-red indicator dot, and
// radial studio scale ticks darkening behind the active sweep arc.

import package::common::{
    PI, TAU, aa_fill, aa_step, fmod_pos, over_pm, premul_rgba, resolve_accent, screen_angle_dir,
    studio_camera, tactile_px, tactile_uv, world_to_screen_angle,
};
import package::sdf::{intersect_plane_z, sd_circle};
import package::lighting::{ground_shadow_disc, light_dir_3d};
import package::brushed_metal::brushed_radial_aluminum;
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
    uStartAngle: f32,
    uSweepAngle: f32,
    uTicks: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

fn shade_floor_ticks(
    xy: vec2<f32>,
    start_a: f32,
    sweep_a: f32,
    val_01: f32,
    tick_count: f32,
    dark: f32,
    px: f32
) -> vec4<f32> {
    let r = length(xy);
    if (r < 0.64 || r > 0.90) {
        return vec4<f32>(0.0);
    }

    let scr_a = world_to_screen_angle(xy);
    let n_intervals = max(tick_count - 1.0, 4.0);
    let step_a = sweep_a / n_intervals;
    let gap_half = 0.5 * max(TAU - sweep_a, 0.0);
    let rel = fmod_pos(scr_a - start_a + gap_half, TAU) - gap_half;
    if (rel < -step_a * 0.5 || rel > sweep_a + step_a * 0.5) {
        return vec4<f32>(0.0);
    }

    // Nearest tick index clamped to [0, n_intervals].
    let idx = clamp(floor(rel / step_a + 0.5), 0.0, n_intervals);
    let tick_a = idx * step_a;
    var da = rel - tick_a;
    if (da > PI) {
        da = da - TAU;
    }
    if (da < -PI) {
        da = da + TAU;
    }

    let arc_d = abs(da) * r;
    // Major tick every 5 steps (and endpoints).
    let mod5 = fmod_pos(idx + 0.01, 5.0);
    let is_major = (mod5 < 0.5) || (abs(idx - n_intervals) < 0.5);

    let r_inner = 0.685;
    let r_outer = select(0.775, 0.845, is_major);
    let half_w = select(0.0058, 0.0078, is_major);

    let d_rad = max(r_inner - r, r - r_outer);
    let d_tick = max(arc_d - half_w, d_rad);
    let cov = aa_fill(d_tick, px * 1.05);
    if (cov < 0.001) {
        return vec4<f32>(0.0);
    }

    let tick_frac = idx / n_intervals;
    let is_lit = tick_frac <= clamp(val_01, 0.0, 1.0) + 0.008;
    let k = clamp(dark, 0.0, 1.0);
    let col_lit = mix(vec3<f32>(0.10, 0.11, 0.13), vec3<f32>(0.94, 0.96, 0.99), k);
    let col_dim = mix(vec3<f32>(0.73, 0.75, 0.78), vec3<f32>(0.27, 0.30, 0.35), k);
    let col = select(col_dim, col_lit, is_lit);
    return premul_rgba(col, cov);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = tactile_uv(pos, u.iResolution);
    let px = tactile_px(u.iResolution) * 1.12;
    let light3 = light_dir_3d(u.uLightDir);
    let accent = resolve_accent(u.uAccent);

    let start_a = select(2.3561945, u.uStartAngle, abs(u.uStartAngle) > 0.001);
    let sweep_a = select(4.7123890, abs(u.uSweepAngle), abs(u.uSweepAngle) > 0.05);
    let ticks = select(31.0, clamp(u.uTicks, 5.0, 61.0), u.uTicks >= 5.0);

    let r_knob = 0.60;
    let h_knob = 0.31 - clamp(u.uPress, 0.0, 1.0) * 0.028;

    let ray = studio_camera(p, u.uTilt, h_knob * 0.45, 1.12);
    let view_dir = -ray.rd;

    // 1. Floor plane z = 0: radial scale ticks FIRST, then soft studio drop shadow OVER ticks.
    var accum = vec4<f32>(0.0);
    let t_floor = intersect_plane_z(ray.ro, ray.rd, 0.0);
    if (t_floor > 0.0) {
        let f_xy = ray.ro.xy + ray.rd.xy * t_floor;
        let tick_pm = shade_floor_ticks(f_xy, start_a, sweep_a, u.uValue, ticks, u.uDark, px);
        let sh_pm = ground_shadow_disc(f_xy, vec2<f32>(0.0), r_knob, h_knob, light3, u.uDark);
        accum = over_pm(sh_pm, tick_pm);
    }

    // 2. Analytic 3D knurled aluminum cylinder sidewall (80 vertical flutes rotating with uAngle).
    let a = dot(ray.rd.xy, ray.rd.xy);
    if (a > 1e-6) {
        let dir2 = ray.rd.xy / sqrt(a);
        let r_perp = abs(ray.ro.x * dir2.y - ray.ro.y * dir2.x);
        if (r_perp < r_knob + px * 1.5) {
            let b = dot(ray.ro.xy, ray.rd.xy);
            let r_eval = r_knob + px * 1.5;
            let disc = max(b * b - a * (dot(ray.ro.xy, ray.ro.xy) - r_eval * r_eval), 0.0);
            let t_side = (-b - sqrt(disc)) / a;
            if (t_side > 0.0) {
                let hp = ray.ro + ray.rd * t_side;
                if (hp.z >= -px * 1.5 && hp.z <= h_knob + px * 1.5) {
                    let phi = atan2(hp.y, hp.x + 1e-7);
                    // Subtle micro-scallop at the very bottom silhouette where flutes meet the table.
                    let tooth_bump = cos((phi + u.uAngle) * 80.0) * 0.0045;
                    let cov_lat = aa_fill(r_perp - (r_knob + tooth_bump * 0.5), px);
                    let cov_bot = aa_step(0.0, hp.z - tooth_bump * 0.35, px * 0.9);
                    let cov_top_cut = 1.0 - aa_step(h_knob + px * 0.5, hp.z, px * 0.9);
                    let cov = cov_lat * cov_bot * cov_top_cut;
                    if (cov > 0.001) {
                        let z_n = clamp(hp.z / max(h_knob, 0.01), 0.0, 1.0);
                        let silver = vec3<f32>(0.93, 0.945, 0.965);
                        let wall_col = shade_knurled_wall(phi, z_n, u.uAngle, 80.0, view_dir, light3, px, u.uDark, silver);
                        accum = over_pm(premul_rgba(wall_col, cov), accum);
                    }
                }
            }
        }
    }

    // 3. Top brushed aluminum cap with outer chamfer, stepped concentric inner groove, and red dot.
    let t_top = intersect_plane_z(ray.ro, ray.rd, h_knob);
    if (t_top > 0.0) {
        let top_xy = ray.ro.xy + ray.rd.xy * t_top;
        let r_top = length(top_xy);
        let cov_top = aa_fill(r_top - r_knob, px);
        if (cov_top > 0.001) {
            let r_dir = select(vec2<f32>(1.0, 0.0), top_xy / max(r_top, 1e-5), r_top > 1e-5);
            let r_n = r_top / r_knob;

            // Machined top profile:
            //   [0.00 .. 0.875]: slightly dished radial brushed aluminum face
            //   [0.875 .. 0.915]: stepped concentric micro-trench (signature detail in ref_01)
            //   [0.915 .. 1.000]: crisp raised outer chamfered bevel rim
            var slope_r: f32 = -r_n * 0.07; // subtle concave dish
            let trench_c = (r_n - 0.892) / 0.018;
            let trench_dip = exp(-trench_c * trench_c);
            slope_r = slope_r + trench_c * trench_dip * 0.85;
            let outer_chamf = smoothstep(0.925, 1.0, r_n) * 0.95;
            slope_r = slope_r + outer_chamf;

            let n_top = normalize(vec3<f32>(r_dir.x * slope_r, r_dir.y * slope_r, 1.0));
            let silver = vec3<f32>(0.95, 0.96, 0.975);
            var col = brushed_radial_aluminum(top_xy, r_knob * 0.92, n_top, view_dir, light3, px, u.uDark, silver);

            // Darken the recessed concentric machined groove valley + bright inner ridge catchlight.
            col = col * (1.0 - trench_dip * 0.42);
            let ridge_c = (r_n - 0.928) / 0.015;
            let rim_lit = smoothstep(-0.3, 0.85, dot(r_dir, light3.xy));
            col = col + vec3<f32>(0.24) * exp(-ridge_c * ridge_c) * (0.45 + 0.55 * rim_lit);
            // Outer rim dark steel edge on shadow side for razor-sharp cylindrical separation.
            let rim_edge = smoothstep(0.955, 1.0, r_n);
            col = mix(col, col * mix(0.32, 1.15, rim_lit), rim_edge * 0.72);

            // Recessed glossy orange-red indicator dot rotating with uAngle.
            let dot_pos = screen_angle_dir(u.uAngle) * (r_knob * 0.68);
            let d_dot_xy = top_xy - dot_pos;
            let d_dot = sd_circle(d_dot_xy, 0.045);
            let dot_bevel = aa_fill(d_dot - 0.008, px);
            let dot_cov = aa_fill(d_dot, px);
            if (dot_bevel > 0.001) {
                let d_dir = select(vec2<f32>(0.0, 1.0), d_dot_xy / max(length(d_dot_xy), 1e-5), length(d_dot_xy) > 1e-5);
                let bv_lit = smoothstep(-0.6, 0.7, -dot(d_dir, light3.xy));
                let bv_col = mix(vec3<f32>(0.18, 0.19, 0.21), vec3<f32>(0.95, 0.96, 0.98), bv_lit);
                let dot_rn = clamp(length(d_dot_xy) / 0.045, 0.0, 1.0);
                let dot_z = sqrt(max(1.0 - dot_rn * dot_rn * 0.55, 0.0));
                let dot_n = normalize(vec3<f32>(-d_dot_xy.x * 3.0, -d_dot_xy.y * 3.0, dot_z));
                let dot_spec = pow(max(dot(dot_n, normalize(light3 + view_dir)), 1e-5), 24.0);
                // Recessed inner top-left rim shadow inside the painted inlay dot.
                let inner_sh = smoothstep(0.45, 1.0, dot_rn) * smoothstep(-0.2, 0.85, dot(d_dir, light3.xy)) * 0.28;
                let dot_rgb = accent * (1.02 - inner_sh) + vec3<f32>(0.22) * dot_spec;
                let inlay = mix(bv_col, clamp(dot_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), dot_cov);
                col = mix(col, inlay, dot_bevel);
            }

            col = clamp(col + vec3<f32>(clamp(u.uHover, 0.0, 1.0) * 0.025), vec3<f32>(0.0), vec3<f32>(1.0));
            accum = over_pm(premul_rgba(col, cov_top), accum);
        }
    }

    return accum;
}
