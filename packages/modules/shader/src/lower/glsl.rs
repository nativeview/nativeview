//! GLSL ES 3.00 (WebGL2 / GTK / Qt) lowering for built-in presets.

use crate::presets::ShaderPreset;

/// Shared fullscreen-triangle GLSL ES 3.00 vertex shader used by WebGL2 fragment effects.
pub const WEBGL2_FULLSCREEN_VERT: &str = r#"#version 300 es
precision highp float;
void main() {
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

pub(super) const fn lower(preset: ShaderPreset) -> Option<&'static str> {
    match preset {
        ShaderPreset::Custom => None,
        ShaderPreset::MeshGradient => Some(GLSL_MESH_GRADIENT),
        ShaderPreset::AuroraGlow => Some(GLSL_AURORA_GLOW),
        ShaderPreset::RippleWave => Some(GLSL_RIPPLE_WAVE),
        ShaderPreset::NoiseGrain => Some(GLSL_NOISE_GRAIN),
        ShaderPreset::ChromaticGlass => Some(GLSL_CHROMATIC_GLASS),
    }
}

const GLSL_MESH_GRADIENT: &str = r#"#version 300 es
precision highp float;
uniform vec2 iResolution;
uniform float iTime;
uniform vec4 uColorA;
uniform vec4 uColorB;
uniform vec4 uColorC;
uniform vec4 uColorD;
uniform float uSpeed;
out vec4 fragColor;

void main() {
    vec2 res = max(iResolution, vec2(1.0));
    vec2 uv = vec2(gl_FragCoord.x / res.x, 1.0 - gl_FragCoord.y / res.y);
    float t = iTime * uSpeed;
    float wx = clamp(uv.x + 0.12 * sin(uv.y * 3.1415926 + t), 0.0, 1.0);
    float wy = clamp(uv.y + 0.12 * cos(uv.x * 3.1415926 - t * 0.8), 0.0, 1.0);
    float sx = wx * wx * (3.0 - 2.0 * wx);
    float sy = wy * wy * (3.0 - 2.0 * wy);
    vec3 top = mix(uColorA.rgb, uColorB.rgb, sx);
    vec3 bot = mix(uColorC.rgb, uColorD.rgb, sx);
    vec3 rgb = clamp(mix(top, bot, sy), 0.0, 1.0);
    fragColor = vec4(rgb, 1.0);
}
"#;

const GLSL_AURORA_GLOW: &str = r#"#version 300 es
precision highp float;
uniform vec2 iResolution;
uniform float iTime;
uniform vec4 uPrimary;
uniform vec4 uSecondary;
uniform vec4 uBackground;
uniform float uIntensity;
uniform float uSpeed;
out vec4 fragColor;

void main() {
    vec2 res = max(iResolution, vec2(1.0));
    vec2 uv = vec2(gl_FragCoord.x / res.x, 1.0 - gl_FragCoord.y / res.y);
    float t = iTime * uSpeed;
    float wave1 = 0.35 + 0.16 * sin(uv.x * 4.2 + t * 0.9) + 0.08 * cos(uv.x * 7.5 - t * 0.6);
    float wave2 = 0.62 + 0.14 * cos(uv.x * 3.4 - t * 0.7) + 0.07 * sin(uv.x * 6.3 + t * 1.1);
    float d1 = uv.y - wave1;
    float d2 = uv.y - wave2;
    float band1 = exp(-18.0 * d1 * d1);
    float band2 = exp(-14.0 * d2 * d2);
    float inten = clamp(uIntensity, 0.0, 2.0);
    vec3 rgb = clamp(uBackground.rgb + (uPrimary.rgb * band1 + uSecondary.rgb * band2) * inten, 0.0, 1.0);
    fragColor = vec4(rgb, 1.0);
}
"#;

const GLSL_RIPPLE_WAVE: &str = r#"#version 300 es
precision highp float;
uniform vec2 iResolution;
uniform float iTime;
uniform vec4 uColorA;
uniform vec4 uColorB;
uniform vec2 uCenter;
uniform float uFrequency;
uniform float uAmplitude;
uniform float uSpeed;
out vec4 fragColor;

void main() {
    vec2 res = max(iResolution, vec2(1.0));
    vec2 uv = vec2(gl_FragCoord.x / res.x, 1.0 - gl_FragCoord.y / res.y);
    vec2 delta = uv - uCenter;
    float dist = sqrt(delta.x * delta.x + delta.y * delta.y);
    float wave = 0.5 + 0.5 * sin(dist * uFrequency - iTime * uSpeed);
    float atten = exp(-dist * 2.5);
    float k = clamp(wave * atten * uAmplitude + (1.0 - atten) * 0.25, 0.0, 1.0);
    vec3 rgb = clamp(mix(uColorA.rgb, uColorB.rgb, k), 0.0, 1.0);
    fragColor = vec4(rgb, 1.0);
}
"#;

const GLSL_NOISE_GRAIN: &str = r#"#version 300 es
precision highp float;
uniform vec2 iResolution;
uniform float iTime;
uniform vec4 uTint;
uniform vec4 uBackground;
uniform float uAmount;
uniform float uScale;
out vec4 fragColor;

void main() {
    vec2 res = max(iResolution, vec2(1.0));
    vec2 uv = vec2(gl_FragCoord.x / res.x, 1.0 - gl_FragCoord.y / res.y);
    float sc = max(uScale, 1.0);
    float gx = floor(uv.x * sc);
    float gy = floor(uv.y * sc);
    float grain = 0.5 + 0.5 * sin(gx * 12.9898 + gy * 78.233 + iTime * 1.7) * cos(gx * 37.719 - gy * 19.137);
    float k = clamp(grain * clamp(uAmount, 0.0, 1.0), 0.0, 1.0);
    vec3 rgb = clamp(mix(uBackground.rgb, uTint.rgb, k), 0.0, 1.0);
    fragColor = vec4(rgb, 1.0);
}
"#;

const GLSL_CHROMATIC_GLASS: &str = r#"#version 300 es
precision highp float;
uniform vec2 iResolution;
uniform float iTime;
uniform vec4 uTint;
uniform float uDispersion;
uniform float uIntensity;
uniform float uSpeed;
out vec4 fragColor;

void main() {
    vec2 res = max(iResolution, vec2(1.0));
    vec2 uv = vec2(gl_FragCoord.x / res.x, 1.0 - gl_FragCoord.y / res.y);
    float t = iTime * uSpeed;
    float phase = (uv.x * 0.7 + uv.y * 0.5) * 6.2831853 + t;
    float disp = uDispersion * 3.1415926;
    vec3 irid = vec3(
        0.5 + 0.5 * sin(phase),
        0.5 + 0.5 * sin(phase + disp),
        0.5 + 0.5 * sin(phase + disp * 2.0)
    );
    float edge = 1.0 - 4.0 * min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    float sheen = clamp(edge, 0.0, 1.0) * 0.35 + 0.65 * (0.5 + 0.5 * cos((uv.x - uv.y) * 4.5 - t * 0.6));
    float k = clamp(uIntensity, 0.0, 1.0);
    vec3 rgb = clamp(mix(uTint.rgb, irid, k * 0.55) + vec3(sheen * k * 0.22), 0.0, 1.0);
    fragColor = vec4(rgb, 1.0);
}
"#;
