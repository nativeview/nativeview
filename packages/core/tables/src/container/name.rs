//! Validated CSS `<custom-ident>` container names, `Key64` hashing, and zero-alloc stack buffer
//! unpacking for flat-word [`super::ContainerRules`] encoding.

use nativeview_abi::Key64;

/// Maximum UTF-8 byte length of a CSS `container-name` `<custom-ident>`.
pub const MAX_CONTAINER_NAME_BYTES: usize = 64;

/// Returns `true` iff `name` is a safe, valid CSS `<custom-ident>` for `container-name` /
/// `@container <name>` (ASCII `[A-Za-z0-9_-]`, `1..=64` bytes, does not start with a digit, `--`,
/// or `-{digit}`, and is not a CSS reserved keyword `none`/`and`/`not`/`or`).
#[inline]
pub fn is_valid_container_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_CONTAINER_NAME_BYTES {
        return false;
    }
    if bytes[0].is_ascii_digit() {
        return false;
    }
    if bytes[0] == b'-' && bytes.get(1).is_none_or(|&b| b == b'-' || b.is_ascii_digit()) {
        return false;
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return false;
    }
    !name.eq_ignore_ascii_case("none")
        && !name.eq_ignore_ascii_case("and")
        && !name.eq_ignore_ascii_case("not")
        && !name.eq_ignore_ascii_case("or")
        && !name.eq_ignore_ascii_case("initial")
        && !name.eq_ignore_ascii_case("inherit")
        && !name.eq_ignore_ascii_case("unset")
        && !name.eq_ignore_ascii_case("revert")
        && !name.eq_ignore_ascii_case("revert-layer")
        && !name.eq_ignore_ascii_case("default")
}

/// Deterministic `Key64` of a valid `container-name` (`Key64(0)` when empty or invalid).
#[inline]
pub fn container_name_key(name: &str) -> Key64 {
    if is_valid_container_name(name) {
        Key64::of(name)
    } else {
        Key64(0)
    }
}

/// Stack-resident decoded container name (`Copy`, 0 heap allocations, 100% safe UTF-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerNameBuf {
    bytes: [u8; MAX_CONTAINER_NAME_BYTES],
    len: u8,
}

impl ContainerNameBuf {
    /// Returns the validated container name as a UTF-8 string slice.
    #[inline]
    pub fn as_str(&self) -> &str {
        // Every constructed `ContainerNameBuf` has validated ASCII bytes (`is_valid_container_name`).
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

/// Packs a validated container name into `out` as `[key_lo, key_hi, byte_len, packed_le_words...]`.
pub(crate) fn write_name_words(name: &str, out: &mut Vec<u32>) -> bool {
    if !is_valid_container_name(name) {
        return false;
    }
    let key = Key64::of(name).0;
    let bytes = name.as_bytes();
    out.push(key as u32);
    out.push((key >> 32) as u32);
    out.push(bytes.len() as u32);
    for chunk in bytes.chunks(4) {
        let mut buf = [0u8; 4];
        buf[..chunk.len()].copy_from_slice(chunk);
        out.push(u32::from_le_bytes(buf));
    }
    true
}

/// Validates and decodes a packed container name starting at `words[pos]`, returning
/// `(key, name_buf, words_consumed)` on success.
pub(crate) fn decode_name_words(words: &[u32], pos: usize) -> Option<(Key64, ContainerNameBuf, usize)> {
    let key_lo = *words.get(pos)?;
    let key_hi = *words.get(pos + 1)?;
    let byte_len = *words.get(pos + 2)? as usize;
    if byte_len == 0 || byte_len > MAX_CONTAINER_NAME_BYTES {
        return None;
    }
    let word_count = byte_len.div_ceil(4);
    let data = words.get(pos + 3..pos + 3 + word_count)?;
    let mut bytes = [0u8; MAX_CONTAINER_NAME_BYTES];
    for (wi, &w) in data.iter().enumerate() {
        let le = w.to_le_bytes();
        let base = wi * 4;
        for (bi, &b) in le.iter().enumerate() {
            let idx = base + bi;
            if idx < byte_len {
                bytes[idx] = b;
            } else if b != 0 {
                // Non-zero trailing padding byte rejected for canonical encoding.
                return None;
            }
        }
    }
    let s = core::str::from_utf8(&bytes[..byte_len]).ok()?;
    if !is_valid_container_name(s) {
        return None;
    }
    let key = Key64(u64::from(key_lo) | (u64::from(key_hi) << 32));
    if key != Key64::of(s) {
        return None;
    }
    Some((
        key,
        ContainerNameBuf {
            bytes,
            len: byte_len as u8,
        },
        3 + word_count,
    ))
}
