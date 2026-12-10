//! Single-pass zero-allocation validators for text shading languages and binary SPIR-V modules.

use core::fmt;

use super::{
    MAX_SHADER_SOURCE_BYTES, MAX_SHADER_SPIRV_BYTES, SHADER_SPIRV_MAGIC, SHADER_SPIRV_MIN_WORDS,
    ShaderLanguage,
};

/// Maximum number of 32-bit words permitted for a SPIR-V binary payload.
pub(crate) const MAX_SHADER_SPIRV_WORDS: usize = MAX_SHADER_SPIRV_BYTES / 4;

/// Validation failure returned by [`validate_shader_text`], [`validate_spirv_words`], and
/// [`validate_spirv_bytes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderValidationError {
    /// Source string or SPIR-V buffer is empty (or whitespace-only for text shaders).
    Empty,
    /// Source exceeds [`MAX_SHADER_SOURCE_BYTES`] or SPIR-V exceeds [`MAX_SHADER_SPIRV_BYTES`].
    TooLarge,
    /// Text source contains a NUL byte or disallowed ASCII control character.
    DisallowedControlChar,
    /// Parentheses, curly braces, or block comments are unbalanced.
    UnbalancedDelimiters,
    /// Missing required entry-point token for the target shading language.
    MissingEntryPoint,
    /// SPIR-V binary is unaligned, shorter than [`SHADER_SPIRV_MIN_WORDS`], has wrong magic,
    /// zero ID bound, or non-zero reserved schema word.
    InvalidSpirv,
    /// Text validation was invoked with binary target [`ShaderLanguage::Spirv`].
    BinaryTargetNotText,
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
            Self::InvalidSpirv => {
                f.write_str("SPIR-V binary has invalid alignment, length, magic, bound, or schema")
            }
            Self::BinaryTargetNotText => {
                f.write_str("SPIR-V is a binary target; use validate_spirv_words/validate_spirv_bytes")
            }
        }
    }
}

impl core::error::Error for ShaderValidationError {}

#[inline]
const fn is_disallowed_control_byte(b: u8) -> bool {
    b == 0 || (b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t')) || b == 0x7F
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

/// Validates an aligned SPIR-V 32-bit word stream for header integrity and policy size bounds.
///
/// Enforces:
/// - `words.len() >= SHADER_SPIRV_MIN_WORDS` (5-word SPIR-V header)
/// - `words.len() * 4 <= MAX_SHADER_SPIRV_BYTES` (256 KiB cap)
/// - `words[0] == SHADER_SPIRV_MAGIC` (`0x0723_0203`)
/// - `words[3] > 0` (non-zero SPIR-V ID bound)
/// - `words[4] == 0` (reserved instruction schema word must be zero)
#[inline]
pub const fn validate_spirv_words(words: &[u32]) -> Result<(), ShaderValidationError> {
    if words.is_empty() {
        return Err(ShaderValidationError::Empty);
    }
    if words.len() > MAX_SHADER_SPIRV_WORDS {
        return Err(ShaderValidationError::TooLarge);
    }
    if words.len() < SHADER_SPIRV_MIN_WORDS {
        return Err(ShaderValidationError::InvalidSpirv);
    }
    if words[0] != SHADER_SPIRV_MAGIC || words[3] == 0 || words[4] != 0 {
        return Err(ShaderValidationError::InvalidSpirv);
    }
    Ok(())
}

/// Validates a little-endian SPIR-V byte slice with zero allocations (4-byte alignment plus
/// [`validate_spirv_words`] header checks).
#[inline]
pub const fn validate_spirv_bytes(bytes: &[u8]) -> Result<(), ShaderValidationError> {
    if bytes.is_empty() {
        return Err(ShaderValidationError::Empty);
    }
    if (bytes.len() & 3) != 0 {
        return Err(ShaderValidationError::InvalidSpirv);
    }
    if bytes.len() > MAX_SHADER_SPIRV_BYTES {
        return Err(ShaderValidationError::TooLarge);
    }
    if bytes.len() < SHADER_SPIRV_MIN_WORDS * 4 {
        return Err(ShaderValidationError::InvalidSpirv);
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let bound = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let schema = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if magic != SHADER_SPIRV_MAGIC || bound == 0 || schema != 0 {
        return Err(ShaderValidationError::InvalidSpirv);
    }
    Ok(())
}

/// Validates a custom shader source string for basic safety, size bounds, balanced delimiters
/// outside comments, and identifier-bounded target entry-point presence outside comments.
///
/// Performs a single zero-allocation pass over `src`, skipping `//` line comments and `/* ... */`
/// block comments (including nested `/* /* */ */` block comments for [`ShaderLanguage::Wgsl`]).
/// Returns [`ShaderValidationError::BinaryTargetNotText`] when called with
/// [`ShaderLanguage::Spirv`].
pub fn validate_shader_text(
    lang: ShaderLanguage,
    src: &str,
) -> Result<(), ShaderValidationError> {
    if lang == ShaderLanguage::Spirv {
        return Err(ShaderValidationError::BinaryTargetNotText);
    }
    if src.is_empty() {
        return Err(ShaderValidationError::Empty);
    }
    if src.len() > MAX_SHADER_SOURCE_BYTES {
        return Err(ShaderValidationError::TooLarge);
    }
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut all_ascii_ws = true;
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
        if all_ascii_ws && !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            all_ascii_ws = false;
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
                ShaderLanguage::Hlsl => {
                    (b == b'm' && matches_ident_token(bytes, i, b"main"))
                        || (b == b'f' && matches_ident_token(bytes, i, b"fs_main"))
                }
                ShaderLanguage::Spirv => unreachable!(),
            };
        }

        i += 1;
    }

    if all_ascii_ws {
        return Err(ShaderValidationError::Empty);
    }
    if block_depth != 0 || paren_depth != 0 || brace_depth != 0 {
        return Err(ShaderValidationError::UnbalancedDelimiters);
    }
    if !has_entry {
        return Err(ShaderValidationError::MissingEntryPoint);
    }
    Ok(())
}
