// 2D and 3D analytic signed distance functions and ray-surface intersections.

fn sd_circle(p: vec2<f32>, r: f32) -> f32 {
    return length(p) - r;
}

fn sd_rbox(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn sd_capsule2(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = max(dot(ba, ba), 1e-6);
    let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h) - r;
}

// Horizontal stadium (pill) centered at origin with cap centers at (-half_len, 0) and (+half_len, 0).
fn sd_stadium(p: vec2<f32>, half_len: f32, r: f32) -> f32 {
    let q = vec2<f32>(abs(p.x) - half_len, p.y);
    return length(vec2<f32>(max(q.x, 0.0), q.y)) - r;
}

// Tapered 2D segment with radius r1 at `a` and r2 at `b` (ideal for clock hands).
fn sd_tapered_seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, r1: f32, r2: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = max(dot(ba, ba), 1e-6);
    let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h) - mix(r1, r2, h);
}

fn sd_box3(p: vec3<f32>, b: vec3<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
}

fn sd_rbox3(p: vec3<f32>, b: vec3<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec3<f32>(r);
    return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0) - r;
}

fn sd_cylinder_z(p: vec3<f32>, radius: f32, half_h: f32) -> f32 {
    let d = vec2<f32>(length(p.xy) - radius, abs(p.z) - half_h);
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0)));
}

// Exact 3D rounded cone SDF from point `a` (radius r1) to point `b` (radius r2).
fn sd_round_cone(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>, r1: f32, r2: f32) -> f32 {
    let ba = b - a;
    let l2 = max(dot(ba, ba), 1e-6);
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;

    let pa = p - a;
    let y = dot(pa, ba);
    let z = y - l2;
    let x_vec = pa * l2 - ba * y;
    let x2 = dot(x_vec, x_vec);
    let y2 = y * y * l2;
    let z2 = z * z * l2;

    let k = sign(rr) * rr * rr * x2;
    if (sign(z) * a2 * z2 > k) {
        return sqrt(x2 + z2) * il2 - r2;
    }
    if (sign(y) * a2 * y2 < k) {
        return sqrt(x2 + y2) * il2 - r1;
    }
    return (sqrt(x2 * a2 * il2) + y * rr) * il2 - r1;
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (b - a) / max(k, 1e-5), 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

// Analytic intersection with horizontal plane z = z_plane. Returns -1.0 if behind/parallel.
fn intersect_plane_z(ro: vec3<f32>, rd: vec3<f32>, z_plane: f32) -> f32 {
    if (abs(rd.z) < 1e-5) {
        return -1.0;
    }
    let t = (z_plane - ro.z) / rd.z;
    if (t < 0.0) {
        return -1.0;
    }
    return t;
}

// Analytic bounding-sphere intersection. Returns (t_near, t_far); t_far < 0.0 on miss.
fn intersect_sphere(ro: vec3<f32>, rd: vec3<f32>, center: vec3<f32>, radius: f32) -> vec2<f32> {
    let oc = ro - center;
    let b = dot(oc, rd);
    let c = dot(oc, oc) - radius * radius;
    let disc = b * b - c;
    if (disc < 0.0) {
        return vec2<f32>(-1.0, -1.0);
    }
    let s = sqrt(disc);
    return vec2<f32>(-b - s, -b + s);
}

// Analytic closed-form ray intersection with a vertical Z-aligned cylinder centered at `center_xy`
// with radius `rad`, z in [z_min, z_max].
// Returns vec2(t_hit, surface_kind): 0.0 = miss, 1.0 = top cap, 2.0 = outer wall.
fn intersect_cylinder_z(
    ro: vec3<f32>,
    rd: vec3<f32>,
    center_xy: vec2<f32>,
    rad: f32,
    z_min: f32,
    z_max: f32
) -> vec2<f32> {
    var best_t: f32 = 1e6;
    var best_kind: f32 = 0.0;

    // 1. Top cap at z = z_max.
    let t_top = intersect_plane_z(ro, rd, z_max);
    if (t_top > 0.0) {
        let hp = ro.xy + rd.xy * t_top - center_xy;
        if (length(hp) <= rad) {
            best_t = t_top;
            best_kind = 1.0;
        }
    }

    // 2. Cylindrical sidewall.
    let oc = ro.xy - center_xy;
    let a = dot(rd.xy, rd.xy);
    if (a > 1e-6) {
        let b = dot(oc, rd.xy);
        let c = dot(oc, oc) - rad * rad;
        let disc = b * b - a * c;
        if (disc >= 0.0) {
            let s = sqrt(disc);
            let t_side = (-b - s) / a;
            if (t_side > 0.0 && t_side < best_t) {
                let z_hit = ro.z + rd.z * t_side;
                if (z_hit >= z_min && z_hit <= z_max) {
                    best_t = t_side;
                    best_kind = 2.0;
                }
            }
        }
    }

    if (best_kind < 0.5) {
        return vec2<f32>(-1.0, 0.0);
    }
    return vec2<f32>(best_t, best_kind);
}
