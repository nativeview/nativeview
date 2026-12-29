//! Zero-allocation iterative RFC 8949 CBOR byte-slice ingress validator guarding against OOM,
//! stack exhaustion, malformed UTF-8, invalid simple values, and unclosed indefinite containers.

use core::fmt;

/// Hard upper bound for stack-allocated container depth in [`validate_cbor`].
pub const MAX_CBOR_STACK_DEPTH: usize = 128;

/// Maximum counter representable inside a packed 64-bit stack frame (`2^61 - 1`).
const MAX_FRAME_COUNT: u64 = (1u64 << 61) - 1;

const KIND_DEFINITE: u64 = 0 << 61;
const KIND_INDEF_ARRAY: u64 = 1 << 61;
const KIND_INDEF_MAP_KEY: u64 = 2 << 61;
const KIND_INDEF_MAP_VAL: u64 = 3 << 61;
const KIND_MASK: u64 = 3 << 61;
const COUNT_MASK: u64 = MAX_FRAME_COUNT;

/// Ingress resource limits enforced by [`validate_cbor`] before any CBOR decoder allocates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CborLimits {
    /// Maximum raw CBOR payload size in bytes.
    pub max_bytes: usize,
    /// Maximum container / semantic-tag nesting depth (clamped to [`MAX_CBOR_STACK_DEPTH`]).
    pub max_depth: usize,
    /// Maximum declared or indefinite length of any single array or map.
    pub max_collection_len: usize,
    /// Maximum total CBOR data items across the entire payload.
    pub max_items: usize,
}

impl CborLimits {
    /// Default CBOR ingress bounds (`4 MiB`, depth `64`, collection `65_536`, items `262_144`).
    pub const DEFAULT: Self = Self {
        max_bytes: 4 * 1024 * 1024,
        max_depth: 64,
        max_collection_len: 65_536,
        max_items: 262_144,
    };
}

impl Default for CborLimits {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Zero-allocation error returned by [`validate_cbor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CborValidationError {
    /// Raw payload length `len` exceeded `max`.
    MaxBytesExceeded {
        /// Actual payload byte length.
        len: usize,
        /// Configured maximum byte length.
        max: usize,
    },
    /// Container or semantic tag nesting exceeded [`CborLimits::max_depth`].
    MaxDepthExceeded(usize),
    /// Array or map length exceeded [`CborLimits::max_collection_len`].
    MaxCollectionLenExceeded(usize),
    /// Total CBOR item count exceeded [`CborLimits::max_items`].
    MaxItemsExceeded(usize),
    /// Input contained unconsumed trailing bytes after the root value.
    TrailingBytes(usize),
    /// Encountered a `0xff` CBOR break byte outside an indefinite-length container.
    UnexpectedBreak,
    /// Reached EOF before closing an indefinite-length CBOR container or string.
    UnclosedIndefinite,
    /// Input violated RFC 8949 wire syntax or UTF-8 well-formedness.
    Malformed(&'static str),
}

impl fmt::Display for CborValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::MaxBytesExceeded { len, max } => {
                write!(f, "CBOR payload {len} bytes exceeds limit of {max} bytes")
            }
            Self::MaxDepthExceeded(max) => write!(f, "CBOR max depth ({max}) exceeded"),
            Self::MaxCollectionLenExceeded(max) => {
                write!(f, "CBOR max collection length ({max}) exceeded")
            }
            Self::MaxItemsExceeded(max) => write!(f, "CBOR max items ({max}) exceeded"),
            Self::TrailingBytes(n) => write!(f, "CBOR input has {n} trailing byte(s)"),
            Self::UnexpectedBreak => f.write_str("unexpected CBOR break byte"),
            Self::UnclosedIndefinite => f.write_str("unclosed indefinite-length CBOR item"),
            Self::Malformed(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for CborValidationError {}

/// Iterative, zero-allocation RFC 8949 CBOR ingress validator enforcing payload size, nesting
/// depth (including empty containers and CBOR tags), definite & indefinite collection length,
/// total item count, indefinite-container break parity, UTF-8 validity, and exact EOF.
pub fn validate_cbor(bytes: &[u8], limits: CborLimits) -> Result<(), CborValidationError> {
    if bytes.len() > limits.max_bytes {
        return Err(CborValidationError::MaxBytesExceeded {
            len: bytes.len(),
            max: limits.max_bytes,
        });
    }
    if bytes.is_empty() {
        return Err(CborValidationError::Malformed("empty CBOR payload"));
    }

    let max_depth = limits.max_depth.min(MAX_CBOR_STACK_DEPTH);
    if max_depth <= 32 {
        validate_cbor_stack::<32>(bytes, limits, max_depth)
    } else if max_depth <= 64 {
        validate_cbor_stack::<64>(bytes, limits, max_depth)
    } else {
        validate_cbor_stack::<MAX_CBOR_STACK_DEPTH>(bytes, limits, max_depth)
    }
}

fn validate_cbor_stack<const N: usize>(
    bytes: &[u8],
    limits: CborLimits,
    max_depth: usize,
) -> Result<(), CborValidationError> {
    let mut stack = [0u64; N];
    let mut depth = 0usize;
    let mut total_items = 0usize;
    let mut root_complete = false;
    let mut pos = 0usize;
    let len = bytes.len();

    while !(depth == 0 && root_complete) {
        if pos >= len {
            if depth > 0 && (stack[depth - 1] & KIND_MASK) != KIND_DEFINITE {
                return Err(CborValidationError::UnclosedIndefinite);
            }
            return Err(CborValidationError::Malformed(
                "unexpected end of CBOR input",
            ));
        }

        let ib = bytes[pos];
        pos += 1;

        if ib == 0xff {
            if depth == 0 {
                return Err(CborValidationError::UnexpectedBreak);
            }
            match stack[depth - 1] & KIND_MASK {
                KIND_INDEF_ARRAY | KIND_INDEF_MAP_KEY => {
                    depth -= 1;
                    advance_parent(&mut stack, &mut depth, &mut root_complete);
                }
                KIND_INDEF_MAP_VAL => {
                    return Err(CborValidationError::Malformed(
                        "unpaired key in indefinite-length CBOR map",
                    ));
                }
                _ => return Err(CborValidationError::UnexpectedBreak),
            }
            continue;
        }

        if depth > 0 {
            let top = stack[depth - 1];
            let kind = top & KIND_MASK;
            if kind == KIND_INDEF_ARRAY || kind == KIND_INDEF_MAP_KEY {
                let count = (top & COUNT_MASK) + 1;
                if count > limits.max_collection_len as u64 {
                    return Err(CborValidationError::MaxCollectionLenExceeded(
                        limits.max_collection_len,
                    ));
                }
                stack[depth - 1] = kind | count;
            }
        }

        total_items += 1;
        if total_items > limits.max_items {
            return Err(CborValidationError::MaxItemsExceeded(limits.max_items));
        }

        let major = ib >> 5;
        let ai = ib & 0x1f;

        match major {
            0 | 1 => {
                skip_arg_bytes(len, &mut pos, ai)?;
                advance_parent(&mut stack, &mut depth, &mut root_complete);
            }
            2 | 3 => {
                if ai == 31 {
                    skip_indef_string(bytes, &mut pos, major, &mut total_items, limits.max_items)?;
                } else {
                    let str_len = read_len_arg(bytes, &mut pos, ai)?;
                    if len - pos < str_len {
                        return Err(CborValidationError::Malformed("truncated CBOR string"));
                    }
                    if major == 3 && core::str::from_utf8(&bytes[pos..pos + str_len]).is_err() {
                        return Err(CborValidationError::Malformed(
                            "invalid UTF-8 in CBOR text string",
                        ));
                    }
                    pos += str_len;
                }
                advance_parent(&mut stack, &mut depth, &mut root_complete);
            }
            4 => {
                if depth >= max_depth {
                    return Err(CborValidationError::MaxDepthExceeded(max_depth));
                }
                if ai == 31 {
                    stack[depth] = KIND_INDEF_ARRAY;
                    depth += 1;
                } else {
                    let count = read_u64_arg(bytes, &mut pos, ai)?;
                    let count = check_collection_len(count, limits.max_collection_len)?;
                    if count == 0 {
                        advance_parent(&mut stack, &mut depth, &mut root_complete);
                    } else {
                        stack[depth] = KIND_DEFINITE | count;
                        depth += 1;
                    }
                }
            }
            5 => {
                if depth >= max_depth {
                    return Err(CborValidationError::MaxDepthExceeded(max_depth));
                }
                if ai == 31 {
                    stack[depth] = KIND_INDEF_MAP_KEY;
                    depth += 1;
                } else {
                    let pairs = read_u64_arg(bytes, &mut pos, ai)?;
                    let pairs = check_collection_len(pairs, limits.max_collection_len)?;
                    let remaining = pairs
                        .checked_mul(2)
                        .filter(|&n| n <= MAX_FRAME_COUNT)
                        .ok_or(CborValidationError::MaxCollectionLenExceeded(
                            limits.max_collection_len,
                        ))?;
                    if remaining == 0 {
                        advance_parent(&mut stack, &mut depth, &mut root_complete);
                    } else {
                        stack[depth] = KIND_DEFINITE | remaining;
                        depth += 1;
                    }
                }
            }
            6 => {
                if depth >= max_depth {
                    return Err(CborValidationError::MaxDepthExceeded(max_depth));
                }
                skip_arg_bytes(len, &mut pos, ai)?;
                stack[depth] = KIND_DEFINITE | 1;
                depth += 1;
            }
            7 => {
                if ai == 24 {
                    if pos >= len {
                        return Err(CborValidationError::Malformed(
                            "unexpected end of CBOR input",
                        ));
                    }
                    // RFC 8949 §3.3: 2-byte simple values 0xf8 0x00..=0x1f are ill-formed.
                    if bytes[pos] < 32 {
                        return Err(CborValidationError::Malformed(
                            "ill-formed 2-byte CBOR simple value (< 32)",
                        ));
                    }
                    pos += 1;
                } else {
                    skip_arg_bytes(len, &mut pos, ai)?;
                }
                advance_parent(&mut stack, &mut depth, &mut root_complete);
            }
            _ => unreachable!("3-bit CBOR major type"),
        }
    }

    if pos != len {
        return Err(CborValidationError::TrailingBytes(len - pos));
    }
    Ok(())
}

fn skip_indef_string(
    bytes: &[u8],
    pos: &mut usize,
    major: u8,
    total_items: &mut usize,
    max_items: usize,
) -> Result<(), CborValidationError> {
    let len = bytes.len();
    loop {
        if *pos >= len {
            return Err(CborValidationError::UnclosedIndefinite);
        }
        let cb = bytes[*pos];
        *pos += 1;
        if cb == 0xff {
            return Ok(());
        }
        let chunk_major = cb >> 5;
        let chunk_ai = cb & 0x1f;
        if chunk_major != major || chunk_ai == 31 {
            return Err(CborValidationError::Malformed(
                "invalid chunk inside indefinite CBOR string",
            ));
        }
        let chunk_len = read_len_arg(bytes, pos, chunk_ai)?;
        if len - *pos < chunk_len {
            return Err(CborValidationError::Malformed(
                "truncated indefinite CBOR string chunk",
            ));
        }
        if major == 3 && core::str::from_utf8(&bytes[*pos..*pos + chunk_len]).is_err() {
            return Err(CborValidationError::Malformed(
                "invalid UTF-8 in indefinite CBOR text string",
            ));
        }
        *pos += chunk_len;
        *total_items += 1;
        if *total_items > max_items {
            return Err(CborValidationError::MaxItemsExceeded(max_items));
        }
    }
}

#[inline]
fn skip_arg_bytes(total_len: usize, pos: &mut usize, ai: u8) -> Result<(), CborValidationError> {
    let extra = match ai {
        0..=23 => 0usize,
        24 => 1,
        25 => 2,
        26 => 4,
        27 => 8,
        _ => {
            return Err(CborValidationError::Malformed(
                "reserved CBOR additional info",
            ));
        }
    };
    if total_len - *pos < extra {
        return Err(CborValidationError::Malformed(
            "unexpected end of CBOR input",
        ));
    }
    *pos += extra;
    Ok(())
}

#[inline]
fn read_u64_arg(bytes: &[u8], pos: &mut usize, ai: u8) -> Result<u64, CborValidationError> {
    let rem = &bytes[*pos..];
    match ai {
        0..=23 => Ok(u64::from(ai)),
        24 => {
            let b = *rem
                .first()
                .ok_or(CborValidationError::Malformed("unexpected end of CBOR input"))?;
            *pos += 1;
            Ok(u64::from(b))
        }
        25 => {
            let chunk: [u8; 2] = rem
                .get(..2)
                .and_then(|s| s.try_into().ok())
                .ok_or(CborValidationError::Malformed("unexpected end of CBOR input"))?;
            *pos += 2;
            Ok(u64::from(u16::from_be_bytes(chunk)))
        }
        26 => {
            let chunk: [u8; 4] = rem
                .get(..4)
                .and_then(|s| s.try_into().ok())
                .ok_or(CborValidationError::Malformed("unexpected end of CBOR input"))?;
            *pos += 4;
            Ok(u64::from(u32::from_be_bytes(chunk)))
        }
        27 => {
            let chunk: [u8; 8] = rem
                .get(..8)
                .and_then(|s| s.try_into().ok())
                .ok_or(CborValidationError::Malformed("unexpected end of CBOR input"))?;
            *pos += 8;
            Ok(u64::from_be_bytes(chunk))
        }
        _ => Err(CborValidationError::Malformed(
            "reserved CBOR additional info",
        )),
    }
}

#[inline]
fn read_len_arg(bytes: &[u8], pos: &mut usize, ai: u8) -> Result<usize, CborValidationError> {
    let raw = read_u64_arg(bytes, pos, ai)?;
    usize::try_from(raw)
        .map_err(|_| CborValidationError::Malformed("CBOR length exceeds addressable size"))
}

#[inline]
fn check_collection_len(
    len: u64,
    max_collection_len: usize,
) -> Result<u64, CborValidationError> {
    if len > max_collection_len as u64 || len > MAX_FRAME_COUNT {
        return Err(CborValidationError::MaxCollectionLenExceeded(
            max_collection_len,
        ));
    }
    Ok(len)
}

#[inline]
fn advance_parent<const N: usize>(stack: &mut [u64; N], depth: &mut usize, root_complete: &mut bool) {
    while *depth > 0 {
        let top = stack[*depth - 1];
        match top & KIND_MASK {
            KIND_DEFINITE if top > 1 => {
                stack[*depth - 1] = top - 1;
                return;
            }
            KIND_DEFINITE => *depth -= 1,
            KIND_INDEF_ARRAY => return,
            KIND_INDEF_MAP_KEY | KIND_INDEF_MAP_VAL => {
                stack[*depth - 1] = top ^ (1 << 61);
                return;
            }
            _ => unreachable!("2-bit frame kind"),
        }
    }
    *root_complete = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_nested_definite_indefinite_and_tags() {
        let valid: &[u8] = &[
            0xa2, 0x00, 0x83, 0x01, 0x02, 0x9f, 0x62, b'h', b'i', 0x03, 0xff, 0x01, 0xbf, 0x61,
            b'k', 0xc0, 0x61, b'v', 0xff,
        ];
        assert_eq!(validate_cbor(valid, CborLimits::DEFAULT), Ok(()));
    }

    #[test]
    fn rejects_adversarial_cbor_limits_and_syntax() {
        let lim = CborLimits {
            max_bytes: 64,
            max_depth: 4,
            max_collection_len: 4,
            max_items: 16,
        };
        assert_eq!(
            validate_cbor(&[], lim),
            Err(CborValidationError::Malformed("empty CBOR payload"))
        );
        assert_eq!(
            validate_cbor(&[0u8; 65], lim),
            Err(CborValidationError::MaxBytesExceeded { len: 65, max: 64 })
        );
        assert_eq!(
            validate_cbor(&[0x81, 0x81, 0x81, 0x81, 0x80], lim),
            Err(CborValidationError::MaxDepthExceeded(4))
        );
        assert_eq!(validate_cbor(&[0x81, 0x81, 0x81, 0x80], lim), Ok(()));
        assert_eq!(
            validate_cbor(&[0x9a, 0xff, 0xff, 0xff, 0xff], lim),
            Err(CborValidationError::MaxCollectionLenExceeded(4))
        );
        assert_eq!(
            validate_cbor(&[0x00, 0x01], lim),
            Err(CborValidationError::TrailingBytes(1))
        );
        assert_eq!(
            validate_cbor(&[0xff], lim),
            Err(CborValidationError::UnexpectedBreak)
        );
        assert_eq!(
            validate_cbor(&[0x9f, 0x01], lim),
            Err(CborValidationError::UnclosedIndefinite)
        );
        assert_eq!(
            validate_cbor(&[0xbf, 0x00, 0xff], lim),
            Err(CborValidationError::Malformed(
                "unpaired key in indefinite-length CBOR map"
            ))
        );
        assert_eq!(
            validate_cbor(&[0xf8, 0x1f], lim),
            Err(CborValidationError::Malformed(
                "ill-formed 2-byte CBOR simple value (< 32)"
            ))
        );
        assert_eq!(validate_cbor(&[0xf8, 0x20], lim), Ok(()));
    }
}
