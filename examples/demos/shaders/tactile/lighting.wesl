// 3-point studio softbox environment reflection, Fresnel, and soft studio drop shadows
// adapting smoothly across light studio (uDark = 0.0) and dark studio (uDark = 1.0).

import package::sdf::{sd_circle, sd_rbox, sd_stadium};

// Converts 2D XY light hint into a normalized 3D studio key-light direction (+Z overhead).
fn light_dir_3d(u_light: vec2<f32>) -> vec3<f32> {
    let l2 = u_light;
    let mag = length(l2);
    var xy: vec2<f32> = vec2<f32>(-0.48, 0.68);
    if (mag > 0.02) {
        xy = (l2 / mag) * min(mag, 1.0) * 0.82;
    }
    return normalize(vec3<f32>(xy.x, xy.y, 1.18));
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let x = clamp(1.0 - cos_theta, 0.0, 1.0);
    let x2 = x * x;
    return f0 + (vec3<f32>(1.0) - f0) * (x2 * x2 * x);
}

// High-contrast 3-point photography softbox dome for machined metals & glass.
// Notice the dark studio horizon ring: this is what separates real chrome/aluminum from flat grey.
fn studio_env(ref_dir: vec3<f32>, light3: vec3<f32>, roughness: f32, dark: f32) -> vec3<f32> {
    let r = normalize(ref_dir + vec3<f32>(0.0, 0.0, 1e-6));
    let rough = clamp(roughness, 0.04, 0.95);
    let k = clamp(dark, 0.0, 1.0);

    // Base studio cyclorama: dark near horizon, bright overhead softbox, clean floor bounce.
    let hb = (r.z - 0.14) / (0.19 + rough * 0.28);
    let horiz_band = exp(-hb * hb);
    let upper_dome = smoothstep(-0.08, 0.72, r.z);
    let floor_bounce = 1.0 - smoothstep(-0.55, 0.10, r.z);

    let sky_light = mix(vec3<f32>(0.56, 0.58, 0.62), vec3<f32>(0.48, 0.52, 0.58), k);
    let dark_band = mix(vec3<f32>(0.095, 0.105, 0.120), vec3<f32>(0.065, 0.075, 0.095), k);
    let floor_col = mix(vec3<f32>(0.76, 0.78, 0.81), vec3<f32>(0.18, 0.20, 0.24), k);

    var env = mix(dark_band, sky_light, upper_dome);
    env = mix(env, dark_band * 0.78, horiz_band * (0.82 - rough * 0.32));
    env = mix(env, floor_col, floor_bounce * 0.68);

    // Tight overhead key softbox aligned with light3 so flat top faces never blow out.
    let key_dot = max(dot(r, light3), 1e-5);
    let key_exp = mix(30.0, 5.5, rough);
    let key_box = pow(key_dot, key_exp);
    let key_broad = smoothstep(0.76 - rough * 0.16, 0.985, key_dot);
    env = env + vec3<f32>(1.01, 1.005, 0.99) * (key_box * 0.88 + key_broad * 0.34) * mix(1.0, 0.94, k);

    // Secondary rim/fill strip on opposite upper-right quadrant for metallic separation.
    let rim_dir = normalize(vec3<f32>(-light3.x * 1.05, -light3.y * 0.95, 0.62));
    let rim_dot = max(dot(r, rim_dir), 1e-5);
    let rim_box = pow(rim_dot, mix(14.0, 3.8, rough));
    env = env + vec3<f32>(0.90, 0.93, 0.98) * rim_box * mix(0.50, 0.56, k);

    // Crisp side dark studio flags (adds dark reflections on vertical cylindrical walls).
    let side_dir = normalize(vec3<f32>(light3.y, -light3.x, 0.10));
    let side_flag = pow(max(abs(dot(r, side_dir)), 1e-5), mix(5.0, 2.0, rough));
    env = env * (1.0 - side_flag * mix(0.36, 0.34, k) * (1.0 - rough * 0.45));

    return clamp(env, vec3<f32>(0.025), vec3<f32>(1.25));
}

// Premultiplied studio drop shadow + tight contact AO from a signed distance at the floor.
fn studio_shadow_from_sd(
    d_contact: f32,
    d_cast: f32,
    height: f32,
    dark: f32
) -> vec4<f32> {
    let k = clamp(dark, 0.0, 1.0);
    let sh_col = mix(vec3<f32>(0.05, 0.06, 0.09), vec3<f32>(0.0, 0.0, 0.01), k);

    // Tight dark ambient-occlusion contact ring right around the object footprint.
    let ao_width = 0.055 + height * 0.08;
    let ao = (1.0 - smoothstep(-0.02, ao_width, d_contact)) * mix(0.28, 0.56, k);

    // Soft directional cast shadow penumbra shifted opposite the key light.
    let penumbra = 0.14 + height * 0.36;
    let cast_a = (1.0 - smoothstep(-0.05, penumbra, d_cast)) * mix(0.14, 0.34, k);

    // Extra wide gentle studio grounding halo.
    let wide_a = (1.0 - smoothstep(-0.04, penumbra * 1.75, d_cast)) * mix(0.055, 0.16, k);

    let alpha = clamp(ao + cast_a * (1.0 - ao * 0.45) + wide_a * (1.0 - ao * 0.6), 0.0, 0.82);
    return vec4<f32>(sh_col * alpha, alpha);
}

fn ground_shadow_disc(
    xy: vec2<f32>,
    center: vec2<f32>,
    radius: f32,
    height: f32,
    light3: vec3<f32>,
    dark: f32
) -> vec4<f32> {
    let shift = -light3.xy * (height * 0.46);
    let d_contact = sd_circle(xy - center, radius * 1.005);
    let d_cast = sd_circle(xy - center - shift, radius * 0.99);
    return studio_shadow_from_sd(d_contact, d_cast, height, dark);
}

fn ground_shadow_stadium(
    xy: vec2<f32>,
    half_len: f32,
    radius: f32,
    height: f32,
    light3: vec3<f32>,
    dark: f32
) -> vec4<f32> {
    let shift = -light3.xy * (height * 0.42);
    let d_contact = sd_stadium(xy, half_len, radius * 1.005);
    let d_cast = sd_stadium(xy - shift, half_len, radius * 0.985);
    return studio_shadow_from_sd(d_contact, d_cast, height, dark);
}

fn ground_shadow_rbox(
    xy: vec2<f32>,
    center: vec2<f32>,
    half_ext: vec2<f32>,
    corner_r: f32,
    height: f32,
    light3: vec3<f32>,
    dark: f32
) -> vec4<f32> {
    let shift = -light3.xy * (height * 0.48);
    let d_contact = sd_rbox(xy - center, half_ext, corner_r);
    let d_cast = sd_rbox(xy - center - shift, half_ext * 0.98, corner_r);
    return studio_shadow_from_sd(d_contact, d_cast, height, dark);
}
