//! Compact binary navigation packet wire codec (`NV_NAV\0`) for cross-surface and host
//! navigation messages.

use std::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError};

use crate::route::Routable;
use crate::stack::{NavigationAction, NavigationTransition};

/// 8-byte ASCII magic header identifying an NV binary navigation packet.
pub const NAV_PACKET_MAGIC: [u8; 8] = *b"NV_NAV\0\0";
/// Current navigation packet wire format version.
pub const NAV_PACKET_VERSION: u8 = 1;
/// Minimum packet length (`22`-byte fixed header + `2`-byte `tab_id_len`).
pub const NAV_PACKET_MIN_BYTES: usize = 24;

/// Flag bit indicating the router stack can navigate back.
pub const NAV_FLAG_CAN_GO_BACK: u8 = 1 << 0;
/// Flag bit indicating the router stack can navigate forward.
pub const NAV_FLAG_CAN_GO_FORWARD: u8 = 1 << 1;
/// Flag bit indicating the active route is presented inside a modal overlay.
pub const NAV_FLAG_IS_MODAL: u8 = 1 << 2;
const NAV_KNOWN_FLAGS_MASK: u8 =
    NAV_FLAG_CAN_GO_BACK | NAV_FLAG_CAN_GO_FORWARD | NAV_FLAG_IS_MODAL;

/// Error returned when encoding a [`NavPacket`] into wire bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavEncodeError {
    /// URI byte length exceeded `u16::MAX`.
    UriTooLong(usize),
    /// Tab identifier byte length exceeded `u16::MAX`.
    TabIdTooLong(usize),
}

impl fmt::Display for NavEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UriTooLong(len) => write!(f, "navigation packet URI length {len} exceeds u16::MAX"),
            Self::TabIdTooLong(len) => write!(f, "navigation packet tab_id length {len} exceeds u16::MAX"),
        }
    }
}

impl std::error::Error for NavEncodeError {}

/// Error returned when decoding a binary navigation packet from untrusted bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavDecodeError {
    /// Packet buffer ended before the expected length.
    Truncated,
    /// Leading 8 bytes did not match [`NAV_PACKET_MAGIC`].
    InvalidMagic([u8; 8]),
    /// Wire format version is unsupported.
    UnsupportedVersion(u8),
    /// Action byte did not map to a valid [`NavigationAction`].
    InvalidAction(u8),
    /// Unknown flag bits were set in the flags byte.
    InvalidFlags(u8),
    /// Reserved header byte was non-zero.
    NonZeroReserved(u8),
    /// Named string field contained invalid UTF-8.
    InvalidUtf8(&'static str),
    /// Unexpected bytes remained after the decoded packet.
    TrailingBytes(usize),
}

impl fmt::Display for NavDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "truncated navigation packet"),
            Self::InvalidMagic(m) => write!(f, "invalid navigation packet magic {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported navigation packet version {v}"),
            Self::InvalidAction(a) => write!(f, "invalid navigation action {a}"),
            Self::InvalidFlags(fl) => write!(f, "unknown navigation packet flag bits 0x{fl:02x}"),
            Self::NonZeroReserved(r) => write!(f, "non-zero navigation packet reserved byte 0x{r:02x}"),
            Self::InvalidUtf8(field) => write!(f, "invalid UTF-8 in navigation packet field {field}"),
            Self::TrailingBytes(n) => write!(f, "navigation packet has {n} unexpected trailing byte(s)"),
        }
    }
}

impl std::error::Error for NavDecodeError {}

/// Zero-copy borrowed view over a decoded binary navigation packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavPacketRef<'a> {
    /// Navigation action kind.
    pub action: NavigationAction,
    /// Whether back navigation is available.
    pub can_go_back: bool,
    /// Whether forward navigation is available.
    pub can_go_forward: bool,
    /// Whether the target route is displayed in a modal overlay.
    pub is_modal: bool,
    /// Active stack depth (`>= 1`).
    pub stack_depth: u32,
    /// Zero-based active tab index (`0` for non-tabbed routers).
    pub active_tab_index: u32,
    /// Canonical relative URI string.
    pub uri: &'a str,
    /// Active tab identifier string (empty for non-tabbed routers).
    pub tab_id: &'a str,
}

impl<'a> NavPacketRef<'a> {
    /// Converts this borrowed packet view into an owned [`NavPacket`].
    pub fn to_owned(self) -> NavPacket {
        NavPacket {
            action: self.action,
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            is_modal: self.is_modal,
            stack_depth: self.stack_depth,
            active_tab_index: self.active_tab_index,
            uri: self.uri.to_owned(),
            tab_id: self.tab_id.to_owned(),
        }
    }
}

/// Owned binary navigation state/command packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavPacket {
    /// Navigation action kind.
    pub action: NavigationAction,
    /// Whether back navigation is available.
    pub can_go_back: bool,
    /// Whether forward navigation is available.
    pub can_go_forward: bool,
    /// Whether the target route is displayed in a modal overlay.
    pub is_modal: bool,
    /// Active stack depth (`>= 1`).
    pub stack_depth: u32,
    /// Zero-based active tab index (`0` for non-tabbed routers).
    pub active_tab_index: u32,
    /// Canonical relative URI string.
    pub uri: String,
    /// Active tab identifier string (empty for non-tabbed routers).
    pub tab_id: String,
}

impl NavPacket {
    /// Builds a wire packet directly from a committed [`NavigationTransition`].
    pub fn from_transition<R: Routable>(tr: &NavigationTransition<R>) -> Self {
        Self {
            action: tr.action,
            can_go_back: tr.can_go_back,
            can_go_forward: tr.can_go_forward,
            is_modal: tr.is_modal,
            stack_depth: tr.stack_depth,
            active_tab_index: tr.active_tab_index,
            uri: tr.route.to_path(),
            tab_id: tr.active_tab_id.clone(),
        }
    }

    /// Borrows this owned packet as a zero-copy [`NavPacketRef`].
    pub fn as_ref(&self) -> NavPacketRef<'_> {
        NavPacketRef {
            action: self.action,
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            is_modal: self.is_modal,
            stack_depth: self.stack_depth,
            active_tab_index: self.active_tab_index,
            uri: &self.uri,
            tab_id: &self.tab_id,
        }
    }

    /// Encodes this packet into a compact binary wire buffer.
    pub fn encode(&self) -> Result<Vec<u8>, NavEncodeError> {
        encode_nav_packet(self.as_ref())
    }
}

/// Encodes `packet` into a fresh compact binary navigation packet buffer.
pub fn encode_nav_packet(packet: NavPacketRef<'_>) -> Result<Vec<u8>, NavEncodeError> {
    let mut buf = Vec::with_capacity(NAV_PACKET_MIN_BYTES + packet.uri.len() + packet.tab_id.len());
    encode_nav_packet_into(packet, &mut buf)?;
    Ok(buf)
}

/// Appends the compact binary navigation packet representation of `packet` into `dst`.
pub fn encode_nav_packet_into(
    packet: NavPacketRef<'_>,
    dst: &mut Vec<u8>,
) -> Result<(), NavEncodeError> {
    if packet.uri.len() > usize::from(u16::MAX) {
        return Err(NavEncodeError::UriTooLong(packet.uri.len()));
    }
    if packet.tab_id.len() > usize::from(u16::MAX) {
        return Err(NavEncodeError::TabIdTooLong(packet.tab_id.len()));
    }

    let mut flags = 0u8;
    if packet.can_go_back {
        flags |= NAV_FLAG_CAN_GO_BACK;
    }
    if packet.can_go_forward {
        flags |= NAV_FLAG_CAN_GO_FORWARD;
    }
    if packet.is_modal {
        flags |= NAV_FLAG_IS_MODAL;
    }

    ByteWriter::with_buf(dst, |w| {
        w.reserve(NAV_PACKET_MIN_BYTES + packet.uri.len() + packet.tab_id.len());
        w.write_raw(&NAV_PACKET_MAGIC);
        w.write_u8(NAV_PACKET_VERSION);
        w.write_u8(packet.action as u8);
        w.write_u8(flags);
        w.write_u8(0);
        w.write_u32(packet.stack_depth);
        w.write_u32(packet.active_tab_index);
        w.write_str_u16(packet.uri)
            .map_err(|_| NavEncodeError::UriTooLong(packet.uri.len()))?;
        w.write_str_u16(packet.tab_id)
            .map_err(|_| NavEncodeError::TabIdTooLong(packet.tab_id.len()))
    })
}

/// Decodes a binary navigation packet slice with zero heap allocations and strict bounds/UTF-8
/// validation.
pub fn decode_nav_packet_ref(bytes: &[u8]) -> Result<NavPacketRef<'_>, NavDecodeError> {
    if bytes.len() < NAV_PACKET_MIN_BYTES {
        return Err(NavDecodeError::Truncated);
    }

    let mut r = ByteReader::new(bytes);
    let magic = r.read_array::<8>().map_err(|_| NavDecodeError::Truncated)?;
    if magic != NAV_PACKET_MAGIC {
        return Err(NavDecodeError::InvalidMagic(magic));
    }
    let version = r.read_u8().map_err(|_| NavDecodeError::Truncated)?;
    if version != NAV_PACKET_VERSION {
        return Err(NavDecodeError::UnsupportedVersion(version));
    }
    let raw_action = r.read_u8().map_err(|_| NavDecodeError::Truncated)?;
    let action =
        NavigationAction::try_from_u32(u32::from(raw_action))
            .ok_or(NavDecodeError::InvalidAction(raw_action))?;
    let flags = r.read_u8().map_err(|_| NavDecodeError::Truncated)?;
    if (flags & !NAV_KNOWN_FLAGS_MASK) != 0 {
        return Err(NavDecodeError::InvalidFlags(flags));
    }
    let reserved = r.read_u8().map_err(|_| NavDecodeError::Truncated)?;
    if reserved != 0 {
        return Err(NavDecodeError::NonZeroReserved(reserved));
    }

    let stack_depth = r.read_u32().map_err(|_| NavDecodeError::Truncated)?;
    let active_tab_index = r.read_u32().map_err(|_| NavDecodeError::Truncated)?;
    let uri = r
        .read_str_u16(usize::from(u16::MAX))
        .map_err(|err| match err {
            CodecError::InvalidUtf8 => NavDecodeError::InvalidUtf8("uri"),
            _ => NavDecodeError::Truncated,
        })?;
    let tab_id = r
        .read_str_u16(usize::from(u16::MAX))
        .map_err(|err| match err {
            CodecError::InvalidUtf8 => NavDecodeError::InvalidUtf8("tab_id"),
            _ => NavDecodeError::Truncated,
        })?;
    r.finish().map_err(|err| match err {
        CodecError::TrailingBytes(n) => NavDecodeError::TrailingBytes(n),
        _ => NavDecodeError::Truncated,
    })?;

    Ok(NavPacketRef {
        action,
        can_go_back: (flags & NAV_FLAG_CAN_GO_BACK) != 0,
        can_go_forward: (flags & NAV_FLAG_CAN_GO_FORWARD) != 0,
        is_modal: (flags & NAV_FLAG_IS_MODAL) != 0,
        stack_depth,
        active_tab_index,
        uri,
        tab_id,
    })
}

/// Decodes a binary navigation packet slice into an owned [`NavPacket`].
pub fn decode_nav_packet(bytes: &[u8]) -> Result<NavPacket, NavDecodeError> {
    decode_nav_packet_ref(bytes).map(NavPacketRef::to_owned)
}
