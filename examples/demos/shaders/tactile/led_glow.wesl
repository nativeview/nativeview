// Recessed hardware status LED dimple (OFF: dark smoked glass cavity; ON: incandescent
// orange-red core + inverse-square bloom spilling realistically onto adjacent brushed metal).

import package::common::{aa_fill, emissive_accent};

// Returns premultiplied RGBA of the LED dimple + its recessed rim bevel.
fn shade_led_dimple(
    delta_xy: vec2<f32>,
    r_led: f32,
    intensity: f32,
    accent: vec3<f32>,
    light2: vec2<f32>,
    px: f32
) -> vec4<f32> {
    let dist = length(delta_xy);
    let glow_on = clamp(intensity, 0.0, 1.2);

    // Outer micro-bevel ring around the drilled LED hole.
    let rim_a = aa_fill(dist - r_led * 1.32, px);
    let inner_a = aa_fill(dist - r_led, px);
    if (rim_a < 0.001) {
        return vec4<f32>(0.0);
    }

    let dir2 = select(vec2<f32>(0.0, 1.0), delta_xy / max(dist, 1e-5), dist > 1e-5);
    let rim_lit = dot(dir2, normalize(light2 + vec2<f32>(1e-5, 0.0)));
    // Recessed chamfer catches shadow on the light-facing edge and a crisp catchlight opposite.
    let rim_col = mix(vec3<f32>(0.18, 0.19, 0.21), vec3<f32>(0.90, 0.92, 0.95), smoothstep(-0.6, 0.65, -rim_lit));

    // Inside the dimple: OFF dark smoked lens vs ON bright warm emissive dome.
    let rn = clamp(dist / max(r_led, 0.001), 0.0, 1.0);
    let dome_z = sqrt(max(1.0 - rn * rn, 0.0));
    let off_spec = pow(max(dot(normalize(vec3<f32>(delta_xy / max(r_led, 0.001), dome_z)), normalize(vec3<f32>(light2.x, light2.y, 1.2))), 1e-5), 18.0);
    let off_col = vec3<f32>(0.11, 0.085, 0.08) * (0.65 + 0.35 * dome_z) + vec3<f32>(0.36) * off_spec;

    let hot_core = emissive_accent(accent, pow(max(dome_z, 1e-5), 2.2) * 0.68);
    let on_col = hot_core * (1.08 - 0.18 * rn * rn);

    let lens_col = mix(off_col, on_col, clamp(glow_on, 0.0, 1.0));
    let final_rgb = mix(rim_col, lens_col, inner_a);
    return vec4<f32>(clamp(final_rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * rim_a, rim_a);
}

// Soft warm emissive light spill across adjacent metal surfaces around an active LED.
fn led_metal_bloom(
    delta_xy: vec2<f32>,
    r_led: f32,
    intensity: f32,
    accent: vec3<f32>,
    dark: f32
) -> vec3<f32> {
    let on = clamp(intensity, 0.0, 1.2);
    if (on < 0.005) {
        return vec3<f32>(0.0);
    }
    let dist = length(delta_xy);
    let norm_d = dist / max(r_led, 0.005);
    let tight = exp(-norm_d * 0.58) * 0.44;
    let wide = 0.18 / (1.0 + norm_d * norm_d * 0.16);
    let boost = mix(0.85, 1.35, clamp(dark, 0.0, 1.0));
    return accent * (tight + wide) * on * boost;
}
