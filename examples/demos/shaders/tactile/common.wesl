// Shared coordinate, analytical anti-aliasing, camera, and premultiplied alpha helpers
// for the tactile hardware control shaders. Portable across SkSL, GLSL ES 3.00, WGSL, MSL,
// HLSL, and SPIR-V.

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318530;
const HALF_PI: f32 = 1.57079633;

struct Ray {
    ro: vec3<f32>,
    rd: vec3<f32>,
};

// Centered aspect-preserving coordinates in [-1, 1] along the shorter viewport side,
// with +X right and +Y up.
fn tactile_uv(pos: vec4<f32>, res: vec2<f32>) -> vec2<f32> {
    let safe_res = max(res, vec2<f32>(1.0));
    let min_dim = min(safe_res.x, safe_res.y);
    let centered = pos.xy - 0.5 * safe_res;
    return vec2<f32>(centered.x, -centered.y) * (2.0 / min_dim);
}

// Analytical world-space pixel width at the reference plane (replaces fwidth/dpdx).
fn tactile_px(res: vec2<f32>) -> f32 {
    let safe_res = max(res, vec2<f32>(1.0));
    return 2.0 / min(safe_res.x, safe_res.y);
}

// Analytical anti-aliased fill coverage for an SDF (negative inside, positive outside).
fn aa_fill(d: f32, px: f32) -> f32 {
    let w = max(px * 0.72, 0.0005);
    return 1.0 - smoothstep(-w, w, d);
}

// Analytical anti-aliased step transition.
fn aa_step(edge: f32, x: f32, px: f32) -> f32 {
    let w = max(px * 0.75, 0.0005);
    return smoothstep(edge - w, edge + w, x);
}

// Analytical Gaussian pre-filter factor that suppresses aliasing/moire on periodic bands.
fn aa_band(freq: f32, px: f32) -> f32 {
    let sigma = freq * px * 0.55;
    return exp(-0.5 * sigma * sigma);
}

// Positive float modulo in [0, y) avoiding integer '%' and trunc.
fn fmod_pos(x: f32, y: f32) -> f32 {
    return x - y * floor(x / y);
}

// Maps screen-space clockwise angle (0 = 3 o'clock, +PI/2 = 6 o'clock) to world XY (+Y up).
fn screen_angle_dir(theta: f32) -> vec2<f32> {
    return vec2<f32>(cos(theta), -sin(theta));
}

// Inverse of screen_angle_dir: world XY (+Y up) to screen clockwise angle in [-PI, PI].
fn world_to_screen_angle(xy: vec2<f32>) -> f32 {
    return atan2(-xy.y, xy.x + 1e-7);
}

// Telephoto studio product-photography camera (~85mm equivalent) pitching smoothly from
// flat top-down (tilt = 0.0) to ~34 deg angled 3D (tilt = 1.0).
fn studio_camera(p: vec2<f32>, tilt: f32, z_center: f32, view_scale: f32) -> Ray {
    let t = clamp(tilt, 0.0, 1.25);
    let pitch = t * 0.59;
    let sp = sin(pitch);
    let cp = cos(pitch);
    let cam_dist = 5.6;
    let look_at = vec3<f32>(0.0, -0.02 * t, z_center);
    let ro = look_at + vec3<f32>(0.0, -sp * cam_dist, cp * cam_dist);
    let fwd = vec3<f32>(0.0, sp, -cp);
    let right = vec3<f32>(1.0, 0.0, 0.0);
    let up = vec3<f32>(0.0, cp, sp);
    let focal = cam_dist / max(view_scale, 0.1);
    let rd = normalize(fwd * focal + right * p.x + up * p.y);
    return Ray(ro, rd);
}

// Porter-Duff SrcOver in premultiplied RGBA.
fn over_pm(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - clamp(src.a, 0.0, 1.0));
}

// Packs straight RGB + alpha into clamped premultiplied RGBA.
fn premul_rgba(rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    let a = clamp(alpha, 0.0, 1.0);
    let c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(c * a, a);
}

// Resolves the accent color uniform with a warm Braun/TE orange-red fallback if unset.
fn resolve_accent(u_accent: vec4<f32>) -> vec3<f32> {
    let mag = u_accent.r + u_accent.g + u_accent.b + u_accent.a;
    if (mag < 0.001) {
        return vec3<f32>(0.945, 0.255, 0.105);
    }
    return clamp(u_accent.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Hue-preserving luminous emissive lift for OLED ticks, LED cores, and backlit fader bars.
// Preserves hue purity across all accents (Vermilion, Amber, Cobalt, Emerald) while lifting
// lower-luminance blues so every swatch pops uniformly against pitch-black OLED glass.
fn emissive_accent(accent: vec3<f32>, hot_core: f32) -> vec3<f32> {
    let peak = max(max(accent.r, accent.g), max(accent.b, 0.001));
    let vivid = accent / peak;
    let lum = dot(accent, vec3<f32>(0.2126, 0.7152, 0.0722));
    let dark_lift = (1.0 - smoothstep(0.16, 0.58, lum)) * 0.24;
    let warm = smoothstep(0.35, 0.75, vivid.r - vivid.b * 0.5);
    let core_tint = mix(vec3<f32>(0.88, 0.96, 1.0), vec3<f32>(1.0, 0.84, 0.56), warm);
    return mix(vivid, core_tint, clamp(hot_core + dark_lift, 0.0, 0.85));
}
