// Procedural electric-blue curved-ripple hero card background inspired by layered contour
// acoustics cards. Portable across all 6 GPU targets: SkSL/AGSL, GLSL ES 3.00, WGSL, MSL,
// HLSL, and SPIR-V (no derivatives, no u32, no integer modulo, analytical anti-aliasing).

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uPointer: vec2<f32>,
    uTime: f32,
    uDark: f32,
    uHover: f32,
    uPress: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

// Analytic C1-smooth anti-aliased periodic sawtooth contour in [0, 1] with zero seam at 0/1.
// The discontinuity sits at phase_frac = 0.5 and transitions smoothly across `2 * half_w`.
fn aa_contour_step(phase_frac: f32, half_w: f32) -> f32 {
    let jump = smoothstep(0.5 - half_w, 0.5 + half_w, phase_frac);
    return (0.5 - phase_frac) + jump;
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let safe_res = max(u.iResolution, vec2<f32>(1.0));
    let min_dim = min(safe_res.x, safe_res.y);
    let uv = clamp(pos.xy / safe_res, vec2<f32>(0.0), vec2<f32>(1.0));
    let p = pos.xy / min_dim;
    let px = 1.0 / min_dim;

    let dark = clamp(u.uDark, 0.0, 1.0);
    let hover = clamp(u.uHover, 0.0, 1.0);
    let press = clamp(u.uPress, 0.0, 1.0);
    let ptr = clamp(u.uPointer, vec2<f32>(0.0), vec2<f32>(1.0));

    // 1. Vibrant electric-blue base gradient (light) cross-fading to deep cobalt/sapphire (dark).
    // Light: #1852D6 top-left -> #1E60E2 mid -> #246CEB bottom-right (WCAG AA >= 4.5:1 under #FFF).
    // Dark:  #1646C4 top-left -> #1D54D8 mid -> #2563EB bottom-right.
    let top_col = mix(vec3<f32>(0.094, 0.322, 0.839), vec3<f32>(0.086, 0.275, 0.769), dark);
    let mid_col = mix(vec3<f32>(0.118, 0.376, 0.886), vec3<f32>(0.114, 0.329, 0.847), dark);
    let bot_col = mix(vec3<f32>(0.141, 0.424, 0.922), vec3<f32>(0.145, 0.388, 0.922), dark);

    let grad_t = clamp(uv.x * 0.40 + uv.y * 0.68, 0.0, 1.0);
    let grad_lo = mix(top_col, mid_col, smoothstep(0.0, 0.54, grad_t));
    var col = mix(grad_lo, bot_col, smoothstep(0.42, 1.0, grad_t));

    // Subtle atmospheric lift near the bottom-left and crisp sheen along the upper edge.
    let upper_sheen = (1.0 - smoothstep(0.0, 0.26, uv.y)) * mix(0.018, 0.018, dark);
    let lower_lift = smoothstep(0.52, 1.0, uv.y) * (1.0 - uv.x * 0.35) * mix(0.008, 0.012, dark);
    col = col + vec3<f32>(0.38, 0.68, 1.0) * (upper_sheen + lower_lift);

    // 2. Sweeping concentric elliptical contour bands radiating from just above top-left.
    // Produces ~14-16 calm low-contrast architectural arcs matching the hero card macro shots.
    let origin = vec2<f32>(-0.08, -0.22);
    let delta = p - origin;
    let metric = vec2<f32>(0.86, 1.06);
    let scaled = delta * metric;
    let radius = sqrt(dot(scaled, scaled) + 1e-6);

    // Exact analytical gradient magnitude |grad(radius)| in p-space for uniform pixel AA.
    let grad_vec = scaled * metric;
    let dr_dp = length(grad_vec) / max(radius, 1e-4);

    // Gentle outward drift driven natively by GPU iTime (zero Rust per-frame work) plus an
    // optional additive uTime phase offset for deterministic snapshots.
    let band_freq = 10.4;
    let drift = (u.iTime + u.uTime) * 0.14;
    let phase = radius * band_freq - drift;
    let phase_frac = phase - floor(phase);

    let dphase_px = max(dr_dp * band_freq * px, 0.001);
    let half_w = clamp(dphase_px * 1.25, 0.014, 0.24);

    // Analytic Gaussian pre-filter eliminates moire when the card scales down.
    let aa_atten = exp(-2.4 * dphase_px * dphase_px);

    let step_val = aa_contour_step(phase_frac, half_w);
    let band_signed = (step_val - 0.5) * aa_atten;

    // Fine specular highlight hugging the crest edge of each contour step.
    let crest_d = (phase_frac - (0.5 + half_w * 1.15)) / max(half_w * 2.5, 0.070);
    let crest_sheen = exp(-crest_d * crest_d) * aa_atten;

    // Soft outer radial falloff keeps the far bottom corner airy and serene.
    let radial_envelope = mix(1.0, 0.58, smoothstep(1.20, 2.25, radius));
    let band_strength = mix(0.068, 0.076, dark) * radial_envelope;

    let band_hi = mix(vec3<f32>(0.44, 0.68, 1.00), vec3<f32>(0.42, 0.67, 1.00), dark);
    let band_lo = mix(vec3<f32>(0.04, 0.19, 0.72), vec3<f32>(0.03, 0.13, 0.50), dark);

    let hi_amt = max(band_signed, 0.0) * band_strength * 1.05;
    let lo_amt = max(-band_signed, 0.0) * band_strength * 0.92;
    col = mix(col, band_hi, hi_amt);
    col = mix(col, band_lo, lo_amt);
    col = col + band_hi * (crest_sheen * mix(0.012, 0.020, dark) * radial_envelope);

    // 3. Subtle pointer / press luminance bloom and interactive contour catchlight.
    let interaction = clamp(hover + press * 0.85, 0.0, 1.35);
    if (interaction > 0.001) {
        let ptr_delta = (pos.xy - ptr * safe_res) / min_dim;
        let ptr_dist2 = dot(ptr_delta, ptr_delta);
        let bloom_wide = exp(-ptr_dist2 * 2.1);
        let bloom_core = exp(-ptr_dist2 * 9.0);

        let bloom_col = mix(vec3<f32>(0.58, 0.80, 1.00), vec3<f32>(0.36, 0.64, 1.00), dark);
        let bloom_gain = hover * 0.095 + press * 0.085;
        col = col + bloom_col * (bloom_wide * 0.68 + bloom_core * 0.32) * bloom_gain;

        // Gentle specular catchlight kissing the contour ridges under the pointer.
        let ridge_catch = crest_sheen * bloom_wide * (hover * 0.055 + press * 0.065);
        col = col + vec3<f32>(0.76, 0.91, 1.00) * ridge_catch;

        // Slight tactile micro-lift on hover, slight deepening at outer corners on press.
        col = col + vec3<f32>(0.014, 0.020, 0.032) * hover;
        col = col * (1.0 - press * 0.035 * (1.0 - bloom_wide));
    }

    let final_rgb = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(final_rgb, 1.0);
}
