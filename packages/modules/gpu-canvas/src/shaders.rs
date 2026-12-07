//! Portable WGSL shaders for anti-aliased instanced SDF circles, rounded rectangles,
//! quadratic Bézier / straight-line edges, and SDF/bitmap glyph labels.
//!
//! All shaders rely solely on a single 32-byte uniform buffer (`CameraUniform`), instanced vertex
//! buffers, and (for labels) one R8 atlas texture + linear sampler, guaranteeing compatibility
//! across Metal, Vulkan, D3D12, Android Vulkan/GLES, WebGPU, and WebGL2.

/// Instanced anti-aliased SDF circle (fill + stroke) shader.
pub const CIRCLES_WGSL: &str = r#"
struct CameraUniform {
    pan_zoom_inv: vec4<f32>,
    viewport_inv: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_cam: CameraUniform;

struct CircleIn {
    @location(0) center_rad_sw: vec4<f32>,
    @location(1) fill: vec4<f32>,
    @location(2) stroke: vec4<f32>,
    @location(3) z_lod: vec2<f32>,
};

struct CircleOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) rad_sw: vec2<f32>,
    @location(2) fill: vec4<f32>,
    @location(3) stroke: vec4<f32>,
};

fn world_to_ndc(world: vec2<f32>) -> vec2<f32> {
    let s = (world - u_cam.pan_zoom_inv.xy) * u_cam.pan_zoom_inv.z;
    return vec2<f32>(s.x * u_cam.viewport_inv.z, -s.y * u_cam.viewport_inv.w);
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: CircleIn) -> CircleOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = corners[vid];
    let radius = inst.center_rad_sw.z;
    let stroke_w = inst.center_rad_sw.w;
    let diam_px = 2.0 * radius * u_cam.pan_zoom_inv.z;
    let aa_world = 1.5 * u_cam.pan_zoom_inv.w;

    var out: CircleOut;
    if (radius <= 0.0 || diam_px < inst.z_lod.y) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.local_pos = vec2<f32>(0.0, 0.0);
        out.rad_sw = vec2<f32>(0.0, 0.0);
        out.fill = vec4<f32>(0.0);
        out.stroke = vec4<f32>(0.0);
        return out;
    }

    let extent = radius + 0.5 * stroke_w + aa_world;
    let local = corner * extent;
    let world = inst.center_rad_sw.xy + local;
    let ndc = world_to_ndc(world);

    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = local;
    out.rad_sw = vec2<f32>(radius, stroke_w);
    out.fill = inst.fill;
    out.stroke = inst.stroke;
    return out;
}

@fragment
fn fs_main(in: CircleOut) -> @location(0) vec4<f32> {
    let px = u_cam.pan_zoom_inv.w;
    let half_aa = 0.5 * px;
    let d = length(in.local_pos) - in.rad_sw.x;

    let fill_cov = 1.0 - smoothstep(-half_aa, half_aa, d);
    let fill_a = in.fill.a * fill_cov;
    var col_rgb = in.fill.rgb * fill_a;
    var col_a = fill_a;

    if (in.rad_sw.y > 0.0 && in.stroke.a > 0.0) {
        let sd = abs(d) - 0.5 * in.rad_sw.y;
        let stroke_cov = 1.0 - smoothstep(-half_aa, half_aa, sd);
        let sa = in.stroke.a * stroke_cov;
        col_rgb = in.stroke.rgb * sa + col_rgb * (1.0 - sa);
        col_a = sa + col_a * (1.0 - sa);
    }

    if (col_a <= 0.001) {
        discard;
    }
    return vec4<f32>(col_rgb / col_a, col_a);
}
"#;

/// Instanced anti-aliased SDF rounded rectangle (fill + stroke) shader.
pub const ROUNDED_RECTS_WGSL: &str = r#"
struct CameraUniform {
    pan_zoom_inv: vec4<f32>,
    viewport_inv: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_cam: CameraUniform;

struct RectIn {
    @location(0) origin_size: vec4<f32>,
    @location(1) radius_sw: vec2<f32>,
    @location(2) fill: vec4<f32>,
    @location(3) stroke: vec4<f32>,
};

struct RectOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) radius_sw: vec2<f32>,
    @location(3) fill: vec4<f32>,
    @location(4) stroke: vec4<f32>,
};

fn world_to_ndc(world: vec2<f32>) -> vec2<f32> {
    let s = (world - u_cam.pan_zoom_inv.xy) * u_cam.pan_zoom_inv.z;
    return vec2<f32>(s.x * u_cam.viewport_inv.z, -s.y * u_cam.viewport_inv.w);
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: RectIn) -> RectOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = corners[vid];
    let half_size = 0.5 * inst.origin_size.zw;
    let center = inst.origin_size.xy + half_size;
    let stroke_w = inst.radius_sw.y;
    let aa_world = 1.5 * u_cam.pan_zoom_inv.w;

    var out: RectOut;
    if (half_size.x <= 0.0 || half_size.y <= 0.0) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.local_pos = vec2<f32>(0.0);
        out.half_size = vec2<f32>(0.0);
        out.radius_sw = vec2<f32>(0.0);
        out.fill = vec4<f32>(0.0);
        out.stroke = vec4<f32>(0.0);
        return out;
    }

    let pad = 0.5 * stroke_w + aa_world;
    let local = corner * (half_size + vec2<f32>(pad, pad));
    let ndc = world_to_ndc(center + local);

    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = local;
    out.half_size = half_size;
    out.radius_sw = vec2<f32>(min(inst.radius_sw.x, min(half_size.x, half_size.y)), stroke_w);
    out.fill = inst.fill;
    out.stroke = inst.stroke;
    return out;
}

@fragment
fn fs_main(in: RectOut) -> @location(0) vec4<f32> {
    let px = u_cam.pan_zoom_inv.w;
    let half_aa = 0.5 * px;
    let r = in.radius_sw.x;
    let q = abs(in.local_pos) - (in.half_size - vec2<f32>(r, r));
    let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;

    let fill_cov = 1.0 - smoothstep(-half_aa, half_aa, d);
    let fill_a = in.fill.a * fill_cov;
    var col_rgb = in.fill.rgb * fill_a;
    var col_a = fill_a;

    if (in.radius_sw.y > 0.0 && in.stroke.a > 0.0) {
        let sd = abs(d) - 0.5 * in.radius_sw.y;
        let stroke_cov = 1.0 - smoothstep(-half_aa, half_aa, sd);
        let sa = in.stroke.a * stroke_cov;
        col_rgb = in.stroke.rgb * sa + col_rgb * (1.0 - sa);
        col_a = sa + col_a * (1.0 - sa);
    }

    if (col_a <= 0.001) {
        discard;
    }
    return vec4<f32>(col_rgb / col_a, col_a);
}
"#;

/// Instanced anti-aliased SDF line / quadratic Bézier edge shader with LOD opacity.
pub const EDGES_WGSL: &str = r#"
struct CameraUniform {
    pan_zoom_inv: vec4<f32>,
    viewport_inv: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_cam: CameraUniform;

struct EdgeIn {
    @location(0) p0_p1: vec4<f32>,
    @location(1) p2_w_op: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) z_lod: vec2<f32>,
};

struct EdgeOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec2<f32>,
    @location(1) p0: vec2<f32>,
    @location(2) p1: vec2<f32>,
    @location(3) p2: vec2<f32>,
    @location(4) width: f32,
    @location(5) color: vec4<f32>,
};

fn world_to_ndc(world: vec2<f32>) -> vec2<f32> {
    let s = (world - u_cam.pan_zoom_inv.xy) * u_cam.pan_zoom_inv.z;
    return vec2<f32>(s.x * u_cam.viewport_inv.z, -s.y * u_cam.viewport_inv.w);
}

fn dist_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let l2 = dot(ab, ab);
    if (l2 <= 1e-12) {
        return length(p - a);
    }
    let t = clamp(dot(p - a, ab) / l2, 0.0, 1.0);
    return length(p - (a + ab * t));
}

fn eval_quad(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, t: f32) -> vec2<f32> {
    let u = 1.0 - t;
    return u * u * p0 + 2.0 * u * t * p1 + t * t * p2;
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: EdgeIn) -> EdgeOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let p0 = inst.p0_p1.xy;
    let p1 = inst.p0_p1.zw;
    let p2 = inst.p2_w_op.xy;
    let width = inst.p2_w_op.z;
    let opacity = inst.p2_w_op.w;
    let width_px = width * u_cam.pan_zoom_inv.z;

    var out: EdgeOut;
    if (width <= 0.0 || opacity <= 0.0 || width_px < inst.z_lod.y) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.world_pos = vec2<f32>(0.0);
        out.p0 = vec2<f32>(0.0);
        out.p1 = vec2<f32>(0.0);
        out.p2 = vec2<f32>(0.0);
        out.width = 0.0;
        out.color = vec4<f32>(0.0);
        return out;
    }

    let aa_world = 1.5 * u_cam.pan_zoom_inv.w;
    let pad = 0.5 * width + aa_world;
    let bmin = min(min(p0, p1), p2) - vec2<f32>(pad, pad);
    let bmax = max(max(p0, p1), p2) + vec2<f32>(pad, pad);
    let world = mix(bmin, bmax, c);

    out.clip_pos = vec4<f32>(world_to_ndc(world), 0.0, 1.0);
    out.world_pos = world;
    out.p0 = p0;
    out.p1 = p1;
    out.p2 = p2;
    out.width = width;
    out.color = vec4<f32>(inst.color.rgb, inst.color.a * opacity);
    return out;
}

@fragment
fn fs_main(in: EdgeOut) -> @location(0) vec4<f32> {
    let px = u_cam.pan_zoom_inv.w;
    let half_aa = 0.5 * px;
    let mid = 0.5 * (in.p0 + in.p2);
    var dist: f32 = 1e9;
    if (length(in.p1 - mid) <= 1e-4) {
        dist = dist_segment(in.world_pos, in.p0, in.p2);
    } else {
        var prev = in.p0;
        for (var i: i32 = 1; i <= 10; i = i + 1) {
            let t = f32(i) / 10.0;
            let cur = eval_quad(in.p0, in.p1, in.p2, t);
            dist = min(dist, dist_segment(in.world_pos, prev, cur));
            prev = cur;
        }
    }

    let d = dist - 0.5 * in.width;
    let cov = 1.0 - smoothstep(-half_aa, half_aa, d);
    let alpha = in.color.a * cov;
    if (alpha <= 0.001) {
        discard;
    }
    return vec4<f32>(in.color.rgb, alpha);
}
"#;

/// Instanced SDF/bitmap glyph label shader sampling an R8 glyph atlas in a single draw call.
pub const LABELS_WGSL: &str = r#"
struct CameraUniform {
    pan_zoom_inv: vec4<f32>,
    viewport_inv: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_cam: CameraUniform;

@group(1) @binding(0)
var t_atlas: texture_2d<f32>;

@group(1) @binding(1)
var s_atlas: sampler;

struct GlyphIn {
    @location(0) anchor_offset: vec4<f32>,
    @location(1) size_uv_min: vec4<f32>,
    @location(2) uv_max_sdf: vec4<f32>,
    @location(3) color: vec4<f32>,
};

struct GlyphOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) sdf_params: vec2<f32>,
    @location(2) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: GlyphIn) -> GlyphOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let world_anchor = inst.anchor_offset.xy;
    let px_offset = inst.anchor_offset.zw;
    let px_size = inst.size_uv_min.xy;
    let uv_min = inst.size_uv_min.zw;
    let uv_max = inst.uv_max_sdf.xy;

    var out: GlyphOut;
    if (px_size.x <= 0.0 || px_size.y <= 0.0 || inst.color.a <= 0.0) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.uv = vec2<f32>(0.0);
        out.sdf_params = vec2<f32>(0.0);
        out.color = vec4<f32>(0.0);
        return out;
    }

    let anchor_centered = (world_anchor - u_cam.pan_zoom_inv.xy) * u_cam.pan_zoom_inv.z;
    let screen_centered = anchor_centered + px_offset + c * px_size;
    let ndc = vec2<f32>(
        screen_centered.x * u_cam.viewport_inv.z,
        -screen_centered.y * u_cam.viewport_inv.w,
    );

    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(uv_min, uv_max, c);
    out.sdf_params = inst.uv_max_sdf.zw;
    out.color = inst.color;
    return out;
}

@fragment
fn fs_main(in: GlyphOut) -> @location(0) vec4<f32> {
    let sample = textureSample(t_atlas, s_atlas, in.uv).r;
    var cov: f32;
    if (in.sdf_params.x > 0.5) {
        let px_range = max(in.sdf_params.y, 0.25);
        let aa = clamp(0.25 / px_range, 0.01, 0.45);
        cov = smoothstep(0.5 - aa, 0.5 + aa, sample);
    } else {
        cov = sample;
    }
    let alpha = in.color.a * cov;
    if (alpha <= 0.001) {
        discard;
    }
    return vec4<f32>(in.color.rgb, alpha);
}
"#;
