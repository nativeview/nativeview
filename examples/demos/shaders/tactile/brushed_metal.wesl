// World-light-locked radial anisotropic brushed aluminum and linear brushed metal BRDFs.
// Anti-aliased concentric lathe micro-grooves stay crisp at high DPI with zero moire.

import package::common::aa_band;
import package::lighting::{fresnel_schlick, studio_env};

// Concentric radial anisotropic brushed metal (knob top, toggle disc, pill puck, bezel).
// The specular butterfly/cone highlight is locked strictly to world light direction `light3`.
fn brushed_radial_aluminum(
    local_xy: vec2<f32>,
    disc_radius: f32,
    base_normal: vec3<f32>,
    view_dir: vec3<f32>,
    light3: vec3<f32>,
    px: f32,
    dark: f32,
    metal_tint: vec3<f32>
) -> vec3<f32> {
    let r = length(local_xy);
    let r_norm = clamp(r / max(disc_radius, 0.01), 0.0, 1.0);
    let radial_dir = select(vec2<f32>(1.0, 0.0), local_xy / max(r, 1e-5), r > 1e-5);
    let tangent_dir = vec2<f32>(-radial_dir.y, radial_dir.x);
    let phi = atan2(radial_dir.y, radial_dir.x);

    // Anti-aliased multi-octave concentric CNC lathe grooves.
    let f1 = 148.0;
    let f2 = 290.0;
    let f3 = 64.0;
    let a1 = aa_band(f1 / max(disc_radius, 0.1), px);
    let a2 = aa_band(f2 / max(disc_radius, 0.1), px);
    let a3 = aa_band(f3 / max(disc_radius, 0.1), px);

    let g1 = sin(r_norm * f1 + sin(phi * 3.0) * 0.25) * a1;
    let g2 = sin(r_norm * f2 + 1.9 + cos(phi * 5.0) * 0.2) * a2;
    let g3 = sin(r_norm * f3 - 0.7) * a3;
    let groove_val = g1 * 0.52 + g2 * 0.28 + g3 * 0.20;
    let center_fade = smoothstep(0.0, 0.042, r_norm);

    // Radial groove slope perturbs the surface normal subtly outward/inward.
    let slope = (cos(r_norm * f1) * a1 * 0.095 + cos(r_norm * f2 + 1.9) * a2 * 0.065) * center_fade;
    let n = normalize(
        base_normal
            + vec3<f32>(radial_dir.x * slope, radial_dir.y * slope, 0.0)
            + vec3<f32>(0.0, 0.0, 1e-5)
    );

    // Anisotropic butterfly reflection: concentric scratches reflect strongly where
    // the halfway vector H is perpendicular to the scratch tangent T (dot(H, T) ~ 0).
    // Damp view-XY tilt dominance so the bright metallic butterfly wedges stay anchored
    // near 11:00/5:00 across uTilt in [0, 1] rather than flipping as the camera pitches.
    let aniso_view = vec3<f32>(view_dir.x * 0.25, view_dir.y * 0.25, view_dir.z);
    let h_key = normalize(light3 + aniso_view);
    let t3 = vec3<f32>(tangent_dir.x, tangent_dir.y, 0.0);
    let r3 = vec3<f32>(radial_dir.x, radial_dir.y, 0.0);

    let ht = dot(h_key, t3);
    let hr = dot(h_key, r3);
    let h_xy_len = max(sqrt(ht * ht + hr * hr), 0.08);
    let cos_aniso = clamp(abs(hr) / h_xy_len, 1e-5, 1.0);
    let sin_aniso = clamp(abs(ht) / h_xy_len, 1e-5, 1.0);

    // High-contrast studio lathe butterfly: deep gunmetal perpendicular wedges <-> crisp bright silver cones.
    let cone_dark = pow(sin_aniso, 1.45);
    let cone_bright = pow(cos_aniso, 2.6) * 0.58 + pow(cos_aniso, 10.0) * 0.46;

    // Subtle secondary studio fill lobe offset from key so dark wedges stay richly metallic.
    let fill_l = normalize(vec3<f32>(-light3.y * 0.55, light3.x * 0.55, 1.05));
    let h_fill = normalize(fill_l + aniso_view);
    let ft = dot(h_fill, t3);
    let fr = dot(h_fill, r3);
    let f_len = max(sqrt(ft * ft + fr * fr), 0.08);
    let fill_cone = pow(clamp(abs(fr) / f_len, 1e-5, 1.0), 3.6) * 0.14;

    // Fine radial micro-streaks visible across the butterfly transitions.
    let streak_a = aa_band(32.0, px);
    let micro_streak = (sin(phi * 28.0 + r_norm * 22.0) * 0.5 + sin(phi * 52.0 - r_norm * 14.0) * 0.5) * streak_a;
    let groove_grain = (groove_val * 0.115 + micro_streak * 0.032) * center_fade;

    let k = clamp(dark, 0.0, 1.0);
    let dark_lobe = mix(vec3<f32>(0.19, 0.205, 0.225), vec3<f32>(0.14, 0.155, 0.18), k) * metal_tint;
    let mid_steel = mix(vec3<f32>(0.53, 0.55, 0.58), vec3<f32>(0.42, 0.445, 0.49), k) * metal_tint;
    let spec_tint = mix(vec3<f32>(0.98, 0.99, 1.0), vec3<f32>(0.91, 0.94, 0.98), k) * metal_tint;

    var flat_col = mix(mid_steel, dark_lobe, cone_dark * center_fade * 0.88);
    flat_col = flat_col + spec_tint * (cone_bright * 0.52 + fill_cone * 0.34) * (0.35 + 0.65 * center_fade);
    // Subtle directional key-light warmth/falloff across the disc surface.
    let key_grad = 0.92 + 0.12 * clamp(dot(radial_dir, light3.xy), -1.0, 1.0) * r_norm;
    flat_col = flat_col * key_grad;
    flat_col = flat_col + vec3<f32>(groove_grain) * (0.58 + cone_bright * 0.85) * metal_tint;

    // On chamfered bezel slopes (base_normal.z < 0.96), blend crisp studio chrome HDRI bands.
    let ref_dir = reflect(-view_dir, n);
    let env = studio_env(ref_dir, light3, 0.15, dark);
    let bevel_w = clamp((1.0 - max(base_normal.z, 0.0)) * 2.8, 0.0, 0.85);
    let ndotv = max(dot(n, view_dir), 0.02);
    let fres = fresnel_schlick(ndotv, metal_tint * 0.84);
    let bevel_col = env * metal_tint * 0.88 + fres * env * 0.14 + vec3<f32>(groove_grain * 0.35);

    var col = mix(flat_col, bevel_col, bevel_w);

    // Crisp CNC lathe center singularity pin.
    let center_dot = (1.0 - smoothstep(0.0, 0.028, r_norm)) * 0.32;
    col = col * (1.0 - center_dot);

    return clamp(col, vec3<f32>(0.02), vec3<f32>(1.0));
}

// Smooth satin/linear brushed aluminum (for fader saddle cap, cylindrical rims, toggle shaft).
fn brushed_linear_aluminum(
    grain_coord: f32,
    normal: vec3<f32>,
    view_dir: vec3<f32>,
    light3: vec3<f32>,
    px: f32,
    dark: f32,
    roughness: f32,
    metal_tint: vec3<f32>
) -> vec3<f32> {
    let n = normalize(normal + vec3<f32>(0.0, 0.0, 1e-6));
    let ref_dir = reflect(-view_dir, n);
    let env = studio_env(ref_dir, light3, roughness, dark);

    let ndotl = max(dot(n, light3), 0.0);
    let ndotv = max(dot(n, view_dir), 0.02);
    let h = normalize(light3 + view_dir);
    let spec = pow(max(dot(n, h), 1e-5), mix(56.0, 10.0, clamp(roughness, 0.05, 0.9)));

    let a_grain = aa_band(150.0, px);
    let grain = (sin(grain_coord * 150.0) * 0.6 + sin(grain_coord * 290.0 + 1.1) * 0.4) * a_grain * 0.026;

    let fres = fresnel_schlick(ndotv, metal_tint * 0.82);
    let diffuse = metal_tint * (0.18 + 0.44 * ndotl) * mix(1.0, 0.86, clamp(dark, 0.0, 1.0));

    var col = mix(diffuse, env * metal_tint, 0.72) + fres * env * 0.16;
    col = col + vec3<f32>(1.0, 0.995, 0.985) * spec * mix(0.50, 0.20, clamp(roughness, 0.0, 1.0));
    col = col + vec3<f32>(grain);
    return clamp(col, vec3<f32>(0.02), vec3<f32>(1.0));
}
