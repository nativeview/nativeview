//! Validated CSS `<custom-ident>` container names and `Key64` hashing for [`crate::rules::StyleRules`].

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
