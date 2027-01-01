//! Validated multi-target custom shader source bundle (`FlatResource`: `"nv.res.shader_source"`).

#[cfg(any(feature = "packed", test))]
mod packed;
mod validate;

use nativeview_abi::Key64;
use nativeview_hash::xxh64_words;
use nativeview_store::{
    FlatResource, ValidatedWords, read_fixed_str_pack_unchecked, validate_fixed_str_pack,
    write_fixed_str_pack,
};

pub use crate::policy::{
    MAX_SHADER_SOURCE_BYTES, MAX_SHADER_SPIRV_BYTES, SHADER_SOURCE_HEADER_WORDS,
    SHADER_SOURCE_TEXT_TARGETS, SHADER_SPIRV_MAGIC, SHADER_SPIRV_MIN_WORDS,
};
pub use validate::{
    ShaderValidationError, validate_shader_text, validate_spirv_bytes, validate_spirv_words,
};

use validate::MAX_SHADER_SPIRV_WORDS;

const BIT_SKSL: u32 = 1 << 0;
const BIT_GLSL_ES300: u32 = 1 << 1;
const BIT_WGSL: u32 = 1 << 2;
const BIT_MSL: u32 = 1 << 3;
const BIT_HLSL: u32 = 1 << 4;
const BIT_SPIRV: u32 = 1 << 5;
const ALL_LANG_MASK: u32 =
    BIT_SKSL | BIT_GLSL_ES300 | BIT_WGSL | BIT_MSL | BIT_HLSL | BIT_SPIRV;

const MIN_WORDS: usize = SHADER_SOURCE_HEADER_WORDS + SHADER_SOURCE_TEXT_TARGETS;

/// Target shading language supported by Native View Engine renderers.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderLanguage {
    /// Skia Shading Language (`SkRuntimeEffect`) and Android 13+ AGSL (`RuntimeShader`).
    Sksl = 1,
    /// OpenGL ES 3.00 / WebGL2 fragment shader language.
    GlslEs300 = 2,
    /// WebGPU Shading Language.
    Wgsl = 3,
    /// Apple Metal Shading Language (standard `fragment` MSL 2.3 and `[[stitchable]]` SwiftUI `Shader`).
    Msl = 4,
    /// Direct3D High-Level Shading Language (HLSL / DXIL / D2D effect shader).
    Hlsl = 5,
    /// Standard Portable Intermediate Representation (binary aligned 32-bit SPIR-V words).
    Spirv = 6,
}

impl ShaderLanguage {
    /// Stable lowercase identifier for diagnostics and data attributes.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sksl => "sksl",
            Self::GlslEs300 => "glsl-es300",
            Self::Wgsl => "wgsl",
            Self::Msl => "msl",
            Self::Hlsl => "hlsl",
            Self::Spirv => "spirv",
        }
    }

    #[inline]
    const fn mask_bit(self) -> u32 {
        match self {
            Self::Sksl => BIT_SKSL,
            Self::GlslEs300 => BIT_GLSL_ES300,
            Self::Wgsl => BIT_WGSL,
            Self::Msl => BIT_MSL,
            Self::Hlsl => BIT_HLSL,
            Self::Spirv => BIT_SPIRV,
        }
    }
}

#[inline]
pub(crate) const fn read_packed_u64_header(words: &[u32]) -> u64 {
    if words.len() < 2 {
        0
    } else {
        (words[0] as u64) | ((words[1] as u64) << 32)
    }
}

/// Multi-target custom shader source bundle (`FlatResource`: `"nv.res.shader_source"`).
///
/// Authors may supply one target (for example [`ShaderSource::sksl`] or [`ShaderSource::spirv`])
/// or attach up to 6 backend translations (`SkSL`, `GLSL ES 3.00`, `WGSL`, `MSL`, `HLSL`, and
/// 4-byte-aligned binary `SPIR-V`) onto one deduplicated resource.
///
/// # Built-in Uniform, Coordinate-Space, and Alpha Contract
///
/// Renderers automatically bind the following built-in uniforms when declared by the shader:
///
/// - `iResolution` (`float2` / `vec2`): Viewport extent matching the fragment coordinate units so
///   `coord / max(iResolution, 1.0)` always yields normalized `[0, 1]` UV coordinates.
///   - **Skia (`SkSL`)**: `fragCoord` is in node-local **logical** points with origin `(0, 0)` at
///     top-left; `iResolution` is `(logical_w, logical_h)` and `iScale` is `1.0`.
///   - **WebGL2 (`GLSL ES 3.00`)**: `gl_FragCoord.xy` is in **physical** backing pixels with
///     origin `(0, 0)` at bottom-left; `iResolution` is `(backing_w, backing_h)` and `iScale` is
///     the backing-to-logical ratio (`backing_w / logical_w`, i.e., clamped DPR). Divide by
///     `iScale` for DPR-independent pixel lengths or compute top-left UVs as
///     `vec2(gl_FragCoord.x / iResolution.x, 1.0 - gl_FragCoord.y / iResolution.y)`.
///   - **WGSL / MSL / HLSL / SPIR-V**: fragment position has origin `(0, 0)` at top-left;
///     `iResolution` matches the fragment coordinate space.
/// - `iTime` (`float` / `f32`): Elapsed time in seconds (`Shader::time_s` plus live elapsed time
///   when `SHADER_FLAG_ANIMATE` is active and not `SHADER_FLAG_PAUSED`).
/// - `iScale` (`float` / `f32`, optional): Coordinate-to-logical pixel scale factor (`1.0` on
///   Skia's resolution-independent picture canvas; physical DPR scale on WebGL2).
/// - **Premultiplied Alpha**: Fragment outputs MUST use **premultiplied RGBA** (`rgb <= a`) in
///   sRGB-encoded destination color space. Both Skia `SkRuntimeEffect` and HTML5 WebGL2/Canvas2D
///   composite shader output with `SrcOver` assuming premultiplied alpha.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShaderSource {
    sksl: Option<String>,
    glsl_es300: Option<String>,
    wgsl: Option<String>,
    msl: Option<String>,
    hlsl: Option<String>,
    spirv: Option<Vec<u32>>,
}

impl ShaderSource {
    /// Creates an empty bundle (attach at least one language target before interning).
    #[inline]
    pub const fn new() -> Self {
        Self {
            sksl: None,
            glsl_es300: None,
            wgsl: None,
            msl: None,
            hlsl: None,
            spirv: None,
        }
    }

    /// Creates a bundle containing SkSL source (Skia `SkRuntimeEffect` / Android AGSL).
    #[inline]
    pub fn sksl(src: impl Into<String>) -> Self {
        Self::new().with_sksl(src)
    }

    /// Creates a bundle containing GLSL ES 3.00 fragment source (WebGL2 / GTK / Qt).
    #[inline]
    pub fn glsl_es300(src: impl Into<String>) -> Self {
        Self::new().with_glsl_es300(src)
    }

    /// Creates a bundle containing WGSL source (WebGPU / wgpu).
    #[inline]
    pub fn wgsl(src: impl Into<String>) -> Self {
        Self::new().with_wgsl(src)
    }

    /// Creates a bundle containing Metal Shading Language source (Apple / SwiftUI).
    #[inline]
    pub fn msl(src: impl Into<String>) -> Self {
        Self::new().with_msl(src)
    }

    /// Creates a bundle containing HLSL source (Windows Direct3D / Direct2D).
    #[inline]
    pub fn hlsl(src: impl Into<String>) -> Self {
        Self::new().with_hlsl(src)
    }

    /// Creates a bundle containing aligned 32-bit SPIR-V binary words (Vulkan / Impeller / wgpu).
    #[inline]
    pub fn spirv(words: impl Into<Vec<u32>>) -> Self {
        Self::new().with_spirv(words)
    }

    /// Creates a bundle from little-endian SPIR-V bytes, returning `None` if `bytes` fails
    /// [`validate_spirv_bytes`] (unaligned, invalid header, or out of bounds).
    #[inline]
    pub fn spirv_bytes(bytes: &[u8]) -> Option<Self> {
        Self::new().with_spirv_bytes(bytes)
    }

    /// Attaches or replaces the SkSL target source.
    #[inline]
    pub fn with_sksl(mut self, src: impl Into<String>) -> Self {
        self.sksl = Some(src.into());
        self
    }

    /// Attaches or replaces the GLSL ES 3.00 target source.
    #[inline]
    pub fn with_glsl_es300(mut self, src: impl Into<String>) -> Self {
        self.glsl_es300 = Some(src.into());
        self
    }

    /// Attaches or replaces the WGSL target source.
    #[inline]
    pub fn with_wgsl(mut self, src: impl Into<String>) -> Self {
        self.wgsl = Some(src.into());
        self
    }

    /// Attaches or replaces the MSL target source.
    #[inline]
    pub fn with_msl(mut self, src: impl Into<String>) -> Self {
        self.msl = Some(src.into());
        self
    }

    /// Attaches or replaces the HLSL target source.
    #[inline]
    pub fn with_hlsl(mut self, src: impl Into<String>) -> Self {
        self.hlsl = Some(src.into());
        self
    }

    /// Attaches or replaces the aligned 32-bit SPIR-V binary word stream.
    #[inline]
    pub fn with_spirv(mut self, words: impl Into<Vec<u32>>) -> Self {
        self.spirv = Some(words.into());
        self
    }

    /// Decodes little-endian SPIR-V bytes and attaches them, returning `None` if `bytes` fails
    /// [`validate_spirv_bytes`].
    pub fn with_spirv_bytes(mut self, bytes: &[u8]) -> Option<Self> {
        validate_spirv_bytes(bytes).ok()?;
        let mut words = Vec::with_capacity(bytes.len() / 4);
        for chunk in bytes.as_chunks::<4>().0 {
            words.push(u32::from_le_bytes(*chunk));
        }
        self.spirv = Some(words);
        Some(self)
    }

    /// Returns the attached SPIR-V binary words, if present.
    #[inline]
    pub fn spirv_words(&self) -> Option<&[u32]> {
        self.spirv.as_deref()
    }

    /// Returns `true` when `lang` is attached to this source bundle.
    #[inline]
    pub fn has_language(&self, lang: ShaderLanguage) -> bool {
        match lang {
            ShaderLanguage::Sksl => self.sksl.is_some(),
            ShaderLanguage::GlslEs300 => self.glsl_es300.is_some(),
            ShaderLanguage::Wgsl => self.wgsl.is_some(),
            ShaderLanguage::Msl => self.msl.is_some(),
            ShaderLanguage::Hlsl => self.hlsl.is_some(),
            ShaderLanguage::Spirv => self.spirv.is_some(),
        }
    }

    /// Returns the text source attached for `lang`, if present (always `None` for
    /// [`ShaderLanguage::Spirv`]; use [`Self::spirv_words`]).
    #[inline]
    pub fn for_language(&self, lang: ShaderLanguage) -> Option<&str> {
        match lang {
            ShaderLanguage::Sksl => self.sksl.as_deref(),
            ShaderLanguage::GlslEs300 => self.glsl_es300.as_deref(),
            ShaderLanguage::Wgsl => self.wgsl.as_deref(),
            ShaderLanguage::Msl => self.msl.as_deref(),
            ShaderLanguage::Hlsl => self.hlsl.as_deref(),
            ShaderLanguage::Spirv => None,
        }
    }

    /// Validates every attached text target via [`validate_shader_text`] and any attached SPIR-V
    /// payload via [`validate_spirv_words`].
    pub fn validate_targets(&self) -> Result<(), ShaderValidationError> {
        let mut any = false;
        if let Some(s) = self.sksl.as_deref() {
            validate_shader_text(ShaderLanguage::Sksl, s)?;
            any = true;
        }
        if let Some(s) = self.glsl_es300.as_deref() {
            validate_shader_text(ShaderLanguage::GlslEs300, s)?;
            any = true;
        }
        if let Some(s) = self.wgsl.as_deref() {
            validate_shader_text(ShaderLanguage::Wgsl, s)?;
            any = true;
        }
        if let Some(s) = self.msl.as_deref() {
            validate_shader_text(ShaderLanguage::Msl, s)?;
            any = true;
        }
        if let Some(s) = self.hlsl.as_deref() {
            validate_shader_text(ShaderLanguage::Hlsl, s)?;
            any = true;
        }
        if let Some(w) = self.spirv.as_deref() {
            validate_spirv_words(w)?;
            any = true;
        }
        if !any {
            return Err(ShaderValidationError::Empty);
        }
        Ok(())
    }
}

impl FlatResource for ShaderSource {
    const KIND: Key64 = Key64::of("nv.res.shader_source");
    type View<'a> = ShaderSourceView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.validate_targets().is_err() {
            return false;
        }
        let mut mask = 0u32;
        if self.sksl.is_some() {
            mask |= BIT_SKSL;
        }
        if self.glsl_es300.is_some() {
            mask |= BIT_GLSL_ES300;
        }
        if self.wgsl.is_some() {
            mask |= BIT_WGSL;
        }
        if self.msl.is_some() {
            mask |= BIT_MSL;
        }
        if self.hlsl.is_some() {
            mask |= BIT_HLSL;
        }
        let spirv_slice = self.spirv.as_deref().unwrap_or(&[]);
        if self.spirv.is_some() {
            mask |= BIT_SPIRV;
        }
        let start = out.len();
        out.push(0); // content_hash_lo
        out.push(0); // content_hash_hi
        out.push(mask);
        out.push(spirv_slice.len() as u32);
        out.extend_from_slice(spirv_slice);
        let strs = [
            self.sksl.as_deref().unwrap_or(""),
            self.glsl_es300.as_deref().unwrap_or(""),
            self.wgsl.as_deref().unwrap_or(""),
            self.msl.as_deref().unwrap_or(""),
            self.hlsl.as_deref().unwrap_or(""),
        ];
        if !write_fixed_str_pack(out, strs, MAX_SHADER_SOURCE_BYTES) {
            out.truncate(start);
            return false;
        }
        let hash = xxh64_words(&out[start + 2..], Self::KIND.0);
        out[start] = hash as u32;
        out[start + 1] = (hash >> 32) as u32;
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < MIN_WORDS {
            return false;
        }
        let mask = words[2];
        if mask == 0 || (mask & !ALL_LANG_MASK) != 0 {
            return false;
        }
        let spirv_wc = words[3] as usize;
        if (mask & BIT_SPIRV) != 0 {
            if !(SHADER_SPIRV_MIN_WORDS..=MAX_SHADER_SPIRV_WORDS).contains(&spirv_wc) {
                return false;
            }
        } else if spirv_wc != 0 {
            return false;
        }
        let Some(pack_start) = SHADER_SOURCE_HEADER_WORDS.checked_add(spirv_wc) else {
            return false;
        };
        if words.len() < pack_start + SHADER_SOURCE_TEXT_TARGETS {
            return false;
        }
        if spirv_wc > 0 && validate_spirv_words(&words[SHADER_SOURCE_HEADER_WORDS..pack_start]).is_err() {
            return false;
        }
        let pack = &words[pack_start..];
        if !validate_fixed_str_pack::<SHADER_SOURCE_TEXT_TARGETS>(pack, MAX_SHADER_SOURCE_BYTES) {
            return false;
        }
        let targets = [
            (BIT_SKSL, ShaderLanguage::Sksl, 0usize),
            (BIT_GLSL_ES300, ShaderLanguage::GlslEs300, 1usize),
            (BIT_WGSL, ShaderLanguage::Wgsl, 2usize),
            (BIT_MSL, ShaderLanguage::Msl, 3usize),
            (BIT_HLSL, ShaderLanguage::Hlsl, 4usize),
        ];
        for (bit, lang, idx) in targets {
            // SAFETY: `validate_fixed_str_pack::<5>` verified UTF-8 and bounds above.
            let text = unsafe { read_fixed_str_pack_unchecked::<SHADER_SOURCE_TEXT_TARGETS>(pack, idx) };
            if (mask & bit) != 0 {
                if validate_shader_text(lang, text).is_err() {
                    return false;
                }
            } else if !text.is_empty() {
                return false;
            }
        }
        let stored_hash = u64::from(words[0]) | (u64::from(words[1]) << 32);
        stored_hash == xxh64_words(&words[2..], Self::KIND.0)
    }

    #[inline]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        ShaderSourceView(words.as_slice())
    }
}

/// Zero-copy borrowed view over an ingress-validated [`ShaderSource`] flat resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderSourceView<'a>(&'a [u32]);

impl<'a> ShaderSourceView<'a> {
    /// Deterministic 64-bit `xxh64` content hash of this source bundle.
    #[inline]
    pub const fn content_hash(self) -> u64 {
        read_packed_u64_header(self.0)
    }

    /// Underlying validated flat `u32` word slice.
    #[inline]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Returns `true` when `lang` is present in this validated source bundle.
    #[inline]
    pub const fn has(self, lang: ShaderLanguage) -> bool {
        self.0.len() >= MIN_WORDS && (self.0[2] & lang.mask_bit()) != 0
    }

    #[inline]
    fn target_str(self, bit: u32, idx: usize) -> Option<&'a str> {
        if self.0.len() < MIN_WORDS || (self.0[2] & bit) == 0 {
            return None;
        }
        let pack_start = SHADER_SOURCE_HEADER_WORDS.saturating_add(self.0[3] as usize);
        let pack = self.0.get(pack_start..)?;
        // SAFETY: `ShaderSourceView` is built from `ValidatedWords<ShaderSource>`, whose
        // `validate` ran `validate_fixed_str_pack::<5>(&words[4 + spirv_wc..], ...)`.
        Some(unsafe { read_fixed_str_pack_unchecked::<SHADER_SOURCE_TEXT_TARGETS>(pack, idx) })
    }

    /// SkSL source string, if attached.
    #[inline]
    pub fn sksl(self) -> Option<&'a str> {
        self.target_str(BIT_SKSL, 0)
    }

    /// GLSL ES 3.00 fragment source string, if attached.
    #[inline]
    pub fn glsl_es300(self) -> Option<&'a str> {
        self.target_str(BIT_GLSL_ES300, 1)
    }

    /// WGSL source string, if attached.
    #[inline]
    pub fn wgsl(self) -> Option<&'a str> {
        self.target_str(BIT_WGSL, 2)
    }

    /// Metal Shading Language source string, if attached.
    #[inline]
    pub fn msl(self) -> Option<&'a str> {
        self.target_str(BIT_MSL, 3)
    }

    /// HLSL source string, if attached.
    #[inline]
    pub fn hlsl(self) -> Option<&'a str> {
        self.target_str(BIT_HLSL, 4)
    }

    /// Zero-copy aligned 32-bit SPIR-V binary words, if attached.
    #[inline]
    pub fn spirv_words(self) -> Option<&'a [u32]> {
        if self.0.len() < MIN_WORDS || (self.0[2] & BIT_SPIRV) == 0 {
            return None;
        }
        let wc = self.0[3] as usize;
        self.0.get(SHADER_SOURCE_HEADER_WORDS..SHADER_SOURCE_HEADER_WORDS.saturating_add(wc))
    }

    /// Returns the text source string for `lang`, if present (always `None` for
    /// [`ShaderLanguage::Spirv`]; use [`Self::spirv_words`]).
    #[inline]
    pub fn for_language(self, lang: ShaderLanguage) -> Option<&'a str> {
        match lang {
            ShaderLanguage::Sksl => self.sksl(),
            ShaderLanguage::GlslEs300 => self.glsl_es300(),
            ShaderLanguage::Wgsl => self.wgsl(),
            ShaderLanguage::Msl => self.msl(),
            ShaderLanguage::Hlsl => self.hlsl(),
            ShaderLanguage::Spirv => None,
        }
    }

    /// Copies into an owned [`ShaderSource`].
    pub fn to_owned(self) -> ShaderSource {
        ShaderSource {
            sksl: self.sksl().map(str::to_owned),
            glsl_es300: self.glsl_es300().map(str::to_owned),
            wgsl: self.wgsl().map(str::to_owned),
            msl: self.msl().map(str::to_owned),
            hlsl: self.hlsl().map(str::to_owned),
            spirv: self.spirv_words().map(<[u32]>::to_vec),
        }
    }
}
