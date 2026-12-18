#version 460 core
#include <flutter/runtime_effect.glsl>

// Impeller ImageFilter.shader ABI:
// - First vec2 uniform is populated by Impeller with the filter input texture dimensions.
// - First sampler2D is populated by Impeller with the blurred backdrop texture.
uniform vec2 uSize;
uniform vec4 uRect;    // (x, y, w, h) in logical pixels
uniform vec4 uParams;  // (radiusPx, continuous, dispPx, specular)
uniform vec4 uOptics;  // (saturation, brightness, baseTintAlpha, interactive)
uniform vec4 uTint;    // (r, g, b, a) in 0..1
uniform vec2 uMerge;   // (sibCount, mergeKPx)
uniform vec4 uSib0;    // (cx, cy, hw, hh)
uniform vec4 uSib1;
uniform vec4 uSib2;
uniform vec4 uSib3;
uniform vec4 uSibR;    // (r0, r1, r2, r3)

uniform sampler2D uTexture;

out vec4 fragColor;

float sdBox(vec2 p, vec2 b, float r, float cont) {
  float cr = clamp(r, 0.0, min(b.x, b.y));
  vec2 q = abs(p) - (b - vec2(cr));
  vec2 o = max(q, vec2(0.0));
  float outside = cont > 0.5
      ? pow(pow(o.x, 3.6) + pow(o.y, 3.6) + 1e-5, 1.0 / 3.6)
      : length(o);
  return outside + min(max(q.x, q.y), 0.0) - cr;
}

float sminPoly(float a, float b, float k) {
  if (k <= 0.001) return min(a, b);
  float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
  return mix(b, a, h) - k * h * (1.0 - h);
}

float evalSdf(vec2 coord) {
  vec2 halfExt = uRect.zw * 0.5;
  vec2 center = uRect.xy + halfExt;
  float d = sdBox(coord - center, halfExt, uParams.x, uParams.y);
  int n = int(uMerge.x + 0.5);
  float k = uMerge.y;
  if (n > 0) d = sminPoly(d, sdBox(coord - uSib0.xy, uSib0.zw, uSibR.x, uParams.y), k);
  if (n > 1) d = sminPoly(d, sdBox(coord - uSib1.xy, uSib1.zw, uSibR.y, uParams.y), k);
  if (n > 2) d = sminPoly(d, sdBox(coord - uSib2.xy, uSib2.zw, uSibR.z, uParams.y), k);
  if (n > 3) d = sminPoly(d, sdBox(coord - uSib3.xy, uSib3.zw, uSibR.w, uParams.y), k);
  return d;
}

vec4 sampleBackdrop(vec2 px) {
  vec2 uv = clamp(px / max(uSize, vec2(1.0)), vec2(0.001), vec2(0.999));
  return texture(uTexture, uv);
}

void main() {
  vec2 coord = FlutterFragCoord().xy;
  vec4 orig = sampleBackdrop(coord);
  float d = evalSdf(coord);
  float cov = smoothstep(0.75, -0.75, d);
  vec4 outColor = orig;
  if (cov > 0.001) {
    float eps = 0.85;
    float gx = evalSdf(coord + vec2(eps, 0.0)) - evalSdf(coord - vec2(eps, 0.0));
    float gy = evalSdf(coord + vec2(0.0, eps)) - evalSdf(coord - vec2(0.0, eps));
    vec2 normal = vec2(gx, gy) / max(length(vec2(gx, gy)), 1e-4);

    float bevel = clamp(18.0, 2.0, min(uRect.z, uRect.w) * 0.48);
    float edgeT = clamp(1.0 - (-d / bevel), 0.0, 1.0);
    float dome = edgeT * edgeT * (3.0 - 2.0 * edgeT);
    vec2 refractOff = -normal * (dome * uParams.z);

    vec4 sR = sampleBackdrop(coord + refractOff * 1.08);
    vec4 sG = sampleBackdrop(coord + refractOff);
    vec4 sB = sampleBackdrop(coord + refractOff * 0.92);
    vec3 rgb = vec3(sR.r, sG.g, sB.b);

    float luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3(luma), rgb, uOptics.x) * uOptics.y;
    rgb = mix(rgb, vec3(1.0), uOptics.z);
    if (uTint.a > 0.001) {
      rgb = mix(rgb, uTint.rgb, uTint.a);
    }

    float outerEdge = smoothstep(-1.4, -0.15, d) * smoothstep(0.5, -0.1, d);
    rgb *= 1.0 - outerEdge * 0.08;
    float rimBand = smoothstep(-1.6, -0.3, d) * smoothstep(0.45, -0.2, d);
    float keyAmt = pow(max(dot(normal, vec2(-0.70710678, -0.70710678)), 0.0), 2.2) * 0.44;
    float fillAmt = pow(max(dot(normal, vec2(0.70710678, 0.70710678)), 0.0), 2.5) * 0.24;
    float rimLight = rimBand * (0.08 + keyAmt + fillAmt) * uParams.w * (uOptics.w > 0.5 ? 1.15 : 1.0);
    rgb = clamp(rgb + vec3(rimLight), 0.0, 1.0);

    outColor = mix(orig, vec4(rgb, 1.0), cov);
  }
  fragColor = outColor;
}
