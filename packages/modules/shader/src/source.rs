//! Validated multi-target custom shader source bundle (`FlatResource`: `"nv.res.shader_source"`).

use core::fmt;

use nativeview_abi::Key64;
use nativeview_hash::xxh64_words;
use nativeview_store::{
    FlatResource, ValidatedWords, read_fixed_str_pack_unchecked, validate_fixed_str_pack,
    write_fixed_str_pack,
};

/// Maximum UTF-8 byte length permitted per shading language target in one [`ShaderSource`].
pub const MAX_SHADER_SOURCE_BYTES: usize = 64 * 1024;

const BIT_SKSL: u32 = 1 << 0;
const BIT_GLSL_ES300: u32 = 1 << 1;
const BIT_WGSL: u32 = 1 << 2;
const BIT_MSL: u32 = 1 << 3;
const ALL_LANG_MASK: u32 = BIT_SKSL | BIT_GLSL_ES300 | BIT_WGSL | BIT_MSL;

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
    /// Apple Metal Shading Language (`[[stitchable]]` / SwiftUI `Shader`).
    Msl = 4,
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
        }
    }
}

/// Validation failure returned by [`validate_shader_text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderValidationError {
    /// Source string is empty or whitespace-only.
    Empty,
    /// Source exceeds [`MAX_SHADER_SOURCE_BYTES`].
    TooLarge,
    /// Source contains a NUL byte or disallowed ASCII control character.
    DisallowedControlChar,
    /// Parentheses or curly braces are unbalanced.
    UnbalancedDelimiters,
    /// Missing required entry-point token for the target shading language.
    MissingEntryPoint,
}

impl fmt::Display for ShaderValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("shader source is empty"),
            Self::TooLarge => f.write_str("shader source exceeds maximum byte limit"),
            Self::DisallowedControlChar => {
                f.write_str("shader source contains NUL or disallowed control byte")
            }
            Self::UnbalancedDelimiters => f.write_str("shader source has unbalanced braces/parens"),
            Self::MissingEntryPoint => f.write_str("shader source is missing target entry point"),
        }
    }
}

impl core::error::Error for ShaderValidationError {}

#[inline]
const fn is_disallowed_control_byte(b: u8) -> bool {
    b == 0 || (b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t')) || b == 0x7F
}

#[inline]
pub(crate) const fn read_packed_u64_header(words: &[u32]) -> u64 {
    if words.len() < 2 {
        0
    } else {
        (words[0] as u64) | ((words[1] as u64) << 32)
    }
}

#[inline]
fn matches_ident_token(bytes: &[u8], i: usize, token: &[u8]) -> bool {
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    if !bytes[i..].starts_with(token) {
        return false;
    }
    let before_ok = i == 0 || !is_id(bytes[i - 1]);
    let after_ok = bytes
        .get(i + token.len())
        .is_none_or(|&next| !is_id(next));
    before_ok && after_ok
}

#[inline]
fn matches_wgsl_fragment_attr(bytes: &[u8], i: usize) -> bool {
    if bytes.get(i) != Some(&b'@') {
        return false;
    }
    let mut j = i + 1;
    while let Some(&b) = bytes.get(j) {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            j += 1;
        } else {
            break;
        }
    }
    bytes[j..].starts_with(b"fragment")
        && bytes
            .get(j + b"fragment".len())
            .is_none_or(|&next| !(next.is_ascii_alphanumeric() || next == b'_'))
}

#[inline]
fn matches_msl_stitchable_attr(bytes: &[u8], i: usize) -> bool {
    if !bytes[i..].starts_with(b"[[") {
        return false;
    }
    let mut j = i + 2;
    while let Some(&b) = bytes.get(j) {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            j += 1;
        } else {
            break;
        }
    }
    if !bytes[j..].starts_with(b"stitchable") {
        return false;
    }
    j += b"stitchable".len();
    while let Some(&b) = bytes.get(j) {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            j += 1;
        } else {
            break;
        }
    }
    bytes[j..].starts_with(b"]]")
}

/// Validates a custom shader source string for basic safety, size bounds, balanced delimiters
/// outside comments, and identifier-bounded target entry-point presence outside comments.
///
/// Performs a single zero-allocation pass over `src`, skipping `//` line comments and `/* ... */`
/// block comments (including nested `/* /* */ */` block comments for [`ShaderLanguage::Wgsl`]).
pub fn validate_shader_text(
    lang: ShaderLanguage,
    src: &str,
) -> Result<(), ShaderValidationError> {
    if src.trim().is_empty() {
        return Err(ShaderValidationError::Empty);
    }
    if src.len() > MAX_SHADER_SOURCE_BYTES {
        return Err(ShaderValidationError::TooLarge);
    }
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut paren_depth: i32 = 0;
    let mut brace_depth: i32 = 0;
    let mut in_line_comment = false;
    let mut block_depth: usize = 0;
    let mut has_entry = false;

    while i < bytes.len() {
        let b = bytes[i];
        if is_disallowed_control_byte(b) {
            return Err(ShaderValidationError::DisallowedControlChar);
        }

        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }

        if block_depth > 0 {
            if lang == ShaderLanguage::Wgsl && b == b'/' && bytes.get(i + 1) == Some(&b'*') {
                block_depth += 1;
                i += 2;
                continue;
            }
            if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                block_depth -= 1;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }

        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            block_depth = 1;
            i += 2;
            continue;
        }

        match b {
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return Err(ShaderValidationError::UnbalancedDelimiters);
                }
            }
            b'{' => brace_depth += 1,
            b'}' => {
                brace_depth -= 1;
                if brace_depth < 0 {
                    return Err(ShaderValidationError::UnbalancedDelimiters);
                }
            }
            _ => {}
        }

        if !has_entry {
            has_entry = match lang {
                ShaderLanguage::Sksl | ShaderLanguage::GlslEs300 => {
                    b == b'm' && matches_ident_token(bytes, i, b"main")
                }
                ShaderLanguage::Wgsl => b == b'@' && matches_wgsl_fragment_attr(bytes, i),
                ShaderLanguage::Msl => {
                    (b == b'[' && matches_msl_stitchable_attr(bytes, i))
                        || (b == b'f' && matches_ident_token(bytes, i, b"fragment"))
                }
            };
        }

        i += 1;
    }

    if block_depth != 0 || paren_depth != 0 || brace_depth != 0 {
        return Err(ShaderValidationError::UnbalancedDelimiters);
    }
    if !has_entry {
        return Err(ShaderValidationError::MissingEntryPoint);
    }
    Ok(())
}

/// Multi-target custom shader source bundle (`FlatResource`: `"nv.res.shader_source"`).
///
/// Authors may supply one target (for example [`ShaderSource::sksl`]) or attach multiple backend
/// translations onto one deduplicated resource.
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
///   - **WGSL / MSL**: fragment position has origin `(0, 0)` at top-left; `iResolution` matches
///     the fragment coordinate space.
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

    /// Returns the source attached for `lang`, if present.
    #[inline]
    pub fn for_language(&self, lang: ShaderLanguage) -> Option<&str> {
        match lang {
            ShaderLanguage::Sksl => self.sksl.as_deref(),
            ShaderLanguage::GlslEs300 => self.glsl_es300.as_deref(),
            ShaderLanguage::Wgsl => self.wgsl.as_deref(),
            ShaderLanguage::Msl => self.msl.as_deref(),
        }
    }

    /// Validates every attached target source via [`validate_shader_text`].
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
        let start = out.len();
        out.push(0); // content_hash_lo
        out.push(0); // content_hash_hi
        out.push(mask);
        let strs = [
            self.sksl.as_deref().unwrap_or(""),
            self.glsl_es300.as_deref().unwrap_or(""),
            self.wgsl.as_deref().unwrap_or(""),
            self.msl.as_deref().unwrap_or(""),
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
        if words.len() < 7 {
            return false;
        }
        let mask = words[2];
        if mask == 0 || (mask & !ALL_LANG_MASK) != 0 {
            return false;
        }
        let pack = &words[3..];
        if !validate_fixed_str_pack::<4>(pack, MAX_SHADER_SOURCE_BYTES) {
            return false;
        }
        let targets = [
            (BIT_SKSL, ShaderLanguage::Sksl, 0usize),
            (BIT_GLSL_ES300, ShaderLanguage::GlslEs300, 1usize),
            (BIT_WGSL, ShaderLanguage::Wgsl, 2usize),
            (BIT_MSL, ShaderLanguage::Msl, 3usize),
        ];
        for (bit, lang, idx) in targets {
            // SAFETY: `validate_fixed_str_pack::<4>` verified UTF-8 and bounds above.
            let text = unsafe { read_fixed_str_pack_unchecked::<4>(pack, idx) };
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

    #[inline]
    fn target_str(self, bit: u32, idx: usize) -> Option<&'a str> {
        if self.0.len() < 7 || (self.0[2] & bit) == 0 {
            return None;
        }
        // SAFETY: `ShaderSourceView` is built from `ValidatedWords<ShaderSource>`, whose
        // `validate` ran `validate_fixed_str_pack::<4>(&words[3..], ...)`.
        Some(unsafe { read_fixed_str_pack_unchecked::<4>(&self.0[3..], idx) })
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

    /// Returns the source string for `lang`, if present.
    #[inline]
    pub fn for_language(self, lang: ShaderLanguage) -> Option<&'a str> {
        match lang {
            ShaderLanguage::Sksl => self.sksl(),
            ShaderLanguage::GlslEs300 => self.glsl_es300(),
            ShaderLanguage::Wgsl => self.wgsl(),
            ShaderLanguage::Msl => self.msl(),
        }
    }

    /// Copies into an owned [`ShaderSource`].
    pub fn to_owned(self) -> ShaderSource {
        ShaderSource {
            sksl: self.sksl().map(str::to_owned),
            glsl_es300: self.glsl_es300().map(str::to_owned),
            wgsl: self.wgsl().map(str::to_owned),
            msl: self.msl().map(str::to_owned),
        }
    }
}
