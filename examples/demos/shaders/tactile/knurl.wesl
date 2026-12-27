// Analytic machined vertical knurling / fluting shader for cylindrical hardware dials.
// Flutes rotate cleanly with `angle_rad` without moire across resolutions.

import package::common::aa_band;
import package::lighting::{fresnel_schlick, studio_env};

// Shades a vertical cylindrical knurled sidewall at azimuth `phi` (world XY atan2(y, x)),
// normalized height `z_norm` in [0 = bottom table contact, 1 = top chamfer], rotating clockwise
// with `angle_rad` (matching screen_angle_dir).
fn shade_knurled_wall(
    phi: f32,
    z_norm: f32,
    angle_rad: f32,
    flute_count: f32,
    view_dir: vec3<f32>,
    light3: vec3<f32>,
    px: f32,
    dark: f32,
    metal_tint: vec3<f32>
) -> vec3<f32> {
    let cyl_n = vec3<f32>(cos(phi), sin(phi), 0.0);
    let tang = vec3<f32>(-sin(phi), cos(phi), 0.0);

    // Flutes rotate clockwise as `angle_rad` increases (world dot sits at phi = -angle_rad).
    let phase = (phi + angle_rad) * flute_count;
    let c = cos(phase);
    let s = sin(phase);

    // Analytical pre-filter so high-density flutes never shimmer or alias at small pixel sizes.
    let foreshorten = max(abs(dot(cyl_n.xy, view_dir.xy)), 0.16);
    let aa = aa_band(flute_count * 1.15 / foreshorten, px);

    // Machined flute cross-section: crisp flat-topped silver crest + deep dark V-groove valley.
    let ridge = smoothstep(-0.74, 0.52, c);
    let valley_ao = mix(1.0, mix(0.15, 1.0, ridge), aa);
    let crest_hi = smoothstep(0.48, 0.98, c) * aa;

    // Perturbed flute normal along cylinder tangent + top/bottom edge bevel tilt.
    let top_bevel = smoothstep(0.84, 1.0, z_norm);
    let bot_bevel = 1.0 - smoothstep(0.0, 0.15, z_norm);
    let slope = -s * 0.88 * aa;
    let n_flute = normalize(
        cyl_n
            + tang * slope
            + vec3<f32>(0.0, 0.0, top_bevel * 0.42 - bot_bevel * 0.25)
    );

    let ref_dir = reflect(-view_dir, n_flute);
    let env = studio_env(ref_dir, light3, 0.16, dark);
    let ndotl = max(dot(n_flute, light3), 0.0);
    let ndotv = max(dot(n_flute, view_dir), 0.05);
    let h = normalize(light3 + view_dir);
    let spec = pow(max(dot(n_flute, h), 1e-5), 28.0);
    let fres = fresnel_schlick(ndotv, metal_tint * 0.85);

    // Vertical light gradation across the machined barrel + crisp dark contact rim at table edge.
    let vert_grad = 0.84 + 0.22 * smoothstep(0.0, 0.88, z_norm);
    let bot_ao = mix(0.32, 1.0, smoothstep(0.0, 0.19, z_norm));
    let top_lip = top_bevel * 0.20;

    var col = mix(metal_tint * (0.24 + 0.56 * ndotl), env * metal_tint, 0.74);
    col = col * valley_ao * vert_grad * bot_ao;
    col = col + vec3<f32>(1.0, 0.995, 0.985) * (spec * 0.62 + crest_hi * 0.22 * (0.35 + 0.65 * ndotl) + top_lip);
    col = col + fres * env * 0.14 * valley_ao;

    // Subtle dark groove floor tint in grazing silhouettes so edges read like cut aluminum teeth.
    let edge_dark = (1.0 - smoothstep(0.05, 0.28, ndotv)) * (1.0 - ridge) * aa * 0.45;
    col = col * (1.0 - edge_dark);

    return clamp(col, vec3<f32>(0.02), vec3<f32>(1.0));
}
