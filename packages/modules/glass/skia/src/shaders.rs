//! SkSL shader sources for the O(1) Dual-Kawase backdrop blur pyramid and Liquid Glass lens.

/// 5-tap Dual-Kawase downsample shader building one level (`1/2`, `1/4`, `1/8`) of the shared O(1)
/// backdrop blur pyramid.
pub(crate) const DUAL_KAWASE_DOWN_SKSL: &str = r#"
uniform shader uSrc;
uniform float2 uSrcSize;
uniform float uOffset;

half4 main(float2 coord) {
    // `uSrc` is already mapped from source pixels into destination mip space via
    // `image_filters::image(src, src_rect, dst_rect, Linear)`. Sample a 5-tap Dual-Kawase
    // cross in destination space, clamped to destination bounds.
    float2 o = float2(uOffset);
    float2 lo = float2(0.5);
    float2 hi = max(uSrcSize - float2(0.5), lo);
    half4 c = uSrc.eval(clamp(coord, lo, hi)) * 4.0;
    c += uSrc.eval(clamp(coord + float2(-o.x, -o.y), lo, hi));
    c += uSrc.eval(clamp(coord + float2( o.x, -o.y), lo, hi));
    c += uSrc.eval(clamp(coord + float2(-o.x,  o.y), lo, hi));
    c += uSrc.eval(clamp(coord + float2( o.x,  o.y), lo, hi));
    return c * 0.125;
}
"#;

/// Primary O(1) Liquid Glass shader sampling the shared Dual-Kawase pyramid level (`uBackdrop`) in
/// logical canvas coordinates and outputting premultiplied RGBA (`alpha = 0` outside the SDF) for
/// direct `SrcOver` compositing without per-node `save_layer`.
pub(crate) const LIQUID_GLASS_PYRAMID_SKSL: &str = r#"
uniform shader uBackdrop;
uniform float4 uRect;      // (x, y, w, h)
uniform float4 uParams;    // (radius, continuous, refraction_px, specular)
uniform float4 uOptics;    // (saturation, brightness, base_tint_alpha, chromatic)
uniform float4 uTint;      // (r, g, b, a) in 0..1
uniform float4 uMerge;     // (sib_count, merge_k, opacity, interactive)
uniform float4 uSib0;      // (cx, cy, hw, hh)
uniform float4 uSib1;
uniform float4 uSib2;
uniform float4 uSib3;
uniform float4 uSib4;
uniform float4 uSib5;
uniform float4 uSib6;
uniform float4 uSib7;
uniform float4 uSibR0;     // (r0, r1, r2, r3)
uniform float4 uSibR1;     // (r4, r5, r6, r7)

float sdBox(float2 p, float2 b, float r, float cont) {
    float cr = clamp(r, 0.0, min(b.x, b.y));
    float2 q = abs(p) - (b - float2(cr));
    float2 o = max(q, float2(0.0));
    // Apple G2 continuous squircles (`emit_continuous_rrect`) collapse smoothly to true
    // circular end-caps when `cr -> min(b.x, b.y)` (full pills and circles) and remain
    // close to circular at the 45-degree diagonal instead of bulging outward like `p = 3.6`.
    float shoulder = clamp((min(b.x, b.y) - cr) / max(0.528665 * cr, 1.0), 0.0, 1.0);
    float exponent = mix(2.0, 2.2, cont * shoulder);
    float outside = exponent > 2.01
        ? pow(pow(o.x, exponent) + pow(o.y, exponent) + 1e-6, 1.0 / exponent)
        : length(o);
    return outside + min(max(q.x, q.y), 0.0) - cr;
}

float sminPoly(float a, float b, float k) {
    if (k <= 0.001) return min(a, b);
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

float evalSceneSdf(float2 coord) {
    float2 halfExt = uRect.zw * 0.5;
    float2 center = uRect.xy + halfExt;
    float d = sdBox(coord - center, halfExt, uParams.x, uParams.y);
    float k = uMerge.y;
    int count = int(uMerge.x + 0.5);
    if (count > 0) d = sminPoly(d, sdBox(coord - uSib0.xy, uSib0.zw, uSibR0.x, uParams.y), k);
    if (count > 1) d = sminPoly(d, sdBox(coord - uSib1.xy, uSib1.zw, uSibR0.y, uParams.y), k);
    if (count > 2) d = sminPoly(d, sdBox(coord - uSib2.xy, uSib2.zw, uSibR0.z, uParams.y), k);
    if (count > 3) d = sminPoly(d, sdBox(coord - uSib3.xy, uSib3.zw, uSibR0.w, uParams.y), k);
    if (count > 4) d = sminPoly(d, sdBox(coord - uSib4.xy, uSib4.zw, uSibR1.x, uParams.y), k);
    if (count > 5) d = sminPoly(d, sdBox(coord - uSib5.xy, uSib5.zw, uSibR1.y, uParams.y), k);
    if (count > 6) d = sminPoly(d, sdBox(coord - uSib6.xy, uSib6.zw, uSibR1.z, uParams.y), k);
    if (count > 7) d = sminPoly(d, sdBox(coord - uSib7.xy, uSib7.zw, uSibR1.w, uParams.y), k);
    return d;
}

half4 main(float2 coord) {
    float d = evalSceneSdf(coord);
    float cov = smoothstep(0.75, -0.75, d);
    if (cov <= 0.001) {
        return half4(0.0);
    }

    // Analytical SDF outward normal for lens refraction & directional specular rim.
    float eps = 0.85;
    float gx = evalSceneSdf(coord + float2(eps, 0.0)) - evalSceneSdf(coord - float2(eps, 0.0));
    float gy = evalSceneSdf(coord + float2(0.0, eps)) - evalSceneSdf(coord - float2(0.0, eps));
    float glen = max(length(float2(gx, gy)), 1e-4);
    float2 normal = float2(gx, gy) / glen;

    float minSide = min(uRect.z, uRect.w);
    float bevel = clamp(18.0, 2.0, minSide * 0.48);
    float edgeT = clamp(1.0 - (-d / bevel), 0.0, 1.0);
    float dome = edgeT * edgeT * (3.0 - 2.0 * edgeT);
    float dispPx = dome * uParams.z;
    float2 refractOff = -normal * dispPx;

    // Chromatic RGB dispersion across the curved glass rim.
    float ca = uOptics.w * dome * 6.0;
    half4 sampleR = uBackdrop.eval(coord + refractOff * (1.0 + ca * 0.08));
    half4 sampleG = uBackdrop.eval(coord + refractOff);
    half4 sampleB = uBackdrop.eval(coord + refractOff * (1.0 - ca * 0.08));
    float3 rgb = float3(sampleR.r, sampleG.g, sampleB.b);

    // Saturation boost + subtle luminance lift.
    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    rgb = mix(float3(luma), rgb, uOptics.x) * uOptics.y;

    // Subtle luminous frost wash + explicit tint blend.
    rgb = mix(rgb, float3(1.0), uOptics.z);
    if (uTint.a > 0.001) {
        rgb = mix(rgb, uTint.rgb, uTint.a);
    }

    // Dual opposing directional specular rim highlights (key -pi/4 top-left, fill +3pi/4 bottom-right).
    float outerEdge = smoothstep(-1.4, -0.15, d) * smoothstep(0.5, -0.1, d);
    rgb *= 1.0 - outerEdge * 0.08;
    float rimBand = smoothstep(-1.6, -0.3, d) * smoothstep(0.45, -0.2, d);
    float innerSheen = smoothstep(-5.5, -0.6, d) * 0.045;
    float2 keyDir = float2(-0.70710678, -0.70710678);
    float2 fillDir = float2(0.70710678, 0.70710678);
    float keyAmt = pow(max(dot(normal, keyDir), 0.0), 2.2) * 0.44;
    float fillAmt = pow(max(dot(normal, fillDir), 0.0), 2.5) * 0.24;
    float rimLight = (rimBand * (0.08 + keyAmt + fillAmt) + innerSheen * (0.25 + 0.75 * keyAmt)) * uParams.w;
    if (uMerge.w > 0.5) {
        rimLight *= 1.15;
    }
    rgb = clamp(rgb + float3(rimLight), 0.0, 1.0);

    float alpha = clamp(cov * uMerge.z, 0.0, 1.0);
    return half4(half3(rgb * alpha), half(alpha));
}
"#;

/// Fallback `SaveLayerRec::backdrop` SkSL shader used only when painting into a recording canvas
/// without a backing `Surface` (e.g. `PictureRecorder`).
pub(crate) const LIQUID_GLASS_BACKDROP_SKSL: &str = r#"
uniform shader uBackdrop;
uniform float4 uRect;      // (x, y, w, h)
uniform float4 uParams;    // (radius, continuous, refraction_px, specular)
uniform float4 uOptics;    // (saturation, brightness, base_tint_alpha, chromatic)
uniform float4 uTint;      // (r, g, b, a) in 0..1
uniform float4 uMerge;     // (sib_count, merge_k, opacity, interactive)
uniform float4 uSib0;      // (cx, cy, hw, hh)
uniform float4 uSib1;
uniform float4 uSib2;
uniform float4 uSib3;
uniform float4 uSib4;
uniform float4 uSib5;
uniform float4 uSib6;
uniform float4 uSib7;
uniform float4 uSibR0;     // (r0, r1, r2, r3)
uniform float4 uSibR1;     // (r4, r5, r6, r7)

float sdBox(float2 p, float2 b, float r, float cont) {
    float cr = clamp(r, 0.0, min(b.x, b.y));
    float2 q = abs(p) - (b - float2(cr));
    float2 o = max(q, float2(0.0));
    // Apple G2 continuous squircles (`emit_continuous_rrect`) collapse smoothly to true
    // circular end-caps when `cr -> min(b.x, b.y)` (full pills and circles) and remain
    // close to circular at the 45-degree diagonal instead of bulging outward like `p = 3.6`.
    float shoulder = clamp((min(b.x, b.y) - cr) / max(0.528665 * cr, 1.0), 0.0, 1.0);
    float exponent = mix(2.0, 2.2, cont * shoulder);
    float outside = exponent > 2.01
        ? pow(pow(o.x, exponent) + pow(o.y, exponent) + 1e-6, 1.0 / exponent)
        : length(o);
    return outside + min(max(q.x, q.y), 0.0) - cr;
}

float sminPoly(float a, float b, float k) {
    if (k <= 0.001) return min(a, b);
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

float evalSceneSdf(float2 coord) {
    float2 halfExt = uRect.zw * 0.5;
    float2 center = uRect.xy + halfExt;
    float d = sdBox(coord - center, halfExt, uParams.x, uParams.y);
    float k = uMerge.y;
    int count = int(uMerge.x + 0.5);
    if (count > 0) d = sminPoly(d, sdBox(coord - uSib0.xy, uSib0.zw, uSibR0.x, uParams.y), k);
    if (count > 1) d = sminPoly(d, sdBox(coord - uSib1.xy, uSib1.zw, uSibR0.y, uParams.y), k);
    if (count > 2) d = sminPoly(d, sdBox(coord - uSib2.xy, uSib2.zw, uSibR0.z, uParams.y), k);
    if (count > 3) d = sminPoly(d, sdBox(coord - uSib3.xy, uSib3.zw, uSibR0.w, uParams.y), k);
    if (count > 4) d = sminPoly(d, sdBox(coord - uSib4.xy, uSib4.zw, uSibR1.x, uParams.y), k);
    if (count > 5) d = sminPoly(d, sdBox(coord - uSib5.xy, uSib5.zw, uSibR1.y, uParams.y), k);
    if (count > 6) d = sminPoly(d, sdBox(coord - uSib6.xy, uSib6.zw, uSibR1.z, uParams.y), k);
    if (count > 7) d = sminPoly(d, sdBox(coord - uSib7.xy, uSib7.zw, uSibR1.w, uParams.y), k);
    return d;
}

half4 main(float2 coord) {
    half4 orig = uBackdrop.eval(coord);
    float d = evalSceneSdf(coord);
    float cov = smoothstep(0.75, -0.75, d);
    if (cov <= 0.001) {
        return orig;
    }

    float eps = 0.85;
    float gx = evalSceneSdf(coord + float2(eps, 0.0)) - evalSceneSdf(coord - float2(eps, 0.0));
    float gy = evalSceneSdf(coord + float2(0.0, eps)) - evalSceneSdf(coord - float2(0.0, eps));
    float glen = max(length(float2(gx, gy)), 1e-4);
    float2 normal = float2(gx, gy) / glen;

    float minSide = min(uRect.z, uRect.w);
    float bevel = clamp(18.0, 2.0, minSide * 0.48);
    float edgeT = clamp(1.0 - (-d / bevel), 0.0, 1.0);
    float dome = edgeT * edgeT * (3.0 - 2.0 * edgeT);
    float dispPx = dome * uParams.z;
    float2 refractOff = -normal * dispPx;

    float ca = uOptics.w * dome * 6.0;
    half4 sampleR = uBackdrop.eval(coord + refractOff * (1.0 + ca * 0.08));
    half4 sampleG = uBackdrop.eval(coord + refractOff);
    half4 sampleB = uBackdrop.eval(coord + refractOff * (1.0 - ca * 0.08));
    float3 rgb = float3(sampleR.r, sampleG.g, sampleB.b);

    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    rgb = mix(float3(luma), rgb, uOptics.x) * uOptics.y;
    rgb = mix(rgb, float3(1.0), uOptics.z);
    if (uTint.a > 0.001) {
        rgb = mix(rgb, uTint.rgb, uTint.a);
    }

    float outerEdge = smoothstep(-1.4, -0.15, d) * smoothstep(0.5, -0.1, d);
    rgb *= 1.0 - outerEdge * 0.08;
    float rimBand = smoothstep(-1.6, -0.3, d) * smoothstep(0.45, -0.2, d);
    float innerSheen = smoothstep(-5.5, -0.6, d) * 0.045;
    float2 keyDir = float2(-0.70710678, -0.70710678);
    float2 fillDir = float2(0.70710678, 0.70710678);
    float keyAmt = pow(max(dot(normal, keyDir), 0.0), 2.2) * 0.44;
    float fillAmt = pow(max(dot(normal, fillDir), 0.0), 2.5) * 0.24;
    float rimLight = (rimBand * (0.08 + keyAmt + fillAmt) + innerSheen * (0.25 + 0.75 * keyAmt)) * uParams.w;
    if (uMerge.w > 0.5) {
        rimLight *= 1.15;
    }
    rgb = clamp(rgb + float3(rimLight), 0.0, 1.0);

    half4 glass = half4(half3(rgb), 1.0);
    return mix(orig, glass, half(cov * uMerge.z));
}
"#;
