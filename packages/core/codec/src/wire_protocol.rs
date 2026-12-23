//! Single-source schema descriptors and declarative macro for framed tagged-enum binary wire
//! protocols (`[16B magic][u8 version][u8 variant_tag][fields...]`).
//!
//! Declaring a protocol with [`define_wire_protocol!`] produces the Rust `enum`, framing
//! constants, `encode_into` / `to_bytes` / `decode_raw`, and a `const` [`WireProtocolDesc`] from the
//! exact same tokens. Only the framing lives here: every field goes through its [`NvEncode`] /
//! [`NvDecode`] implementation, and [`WireField`] names the matching foreign type.
//! `nativeview-codegen` consumes the descriptor to emit foreign-host codecs (`*.generated.hpp`),
//! so Rust and native hosts can never drift.

use crate::{NvDecode, NvEncode};

/// Wire encoding of one field in a [`WireProtocolDesc`] variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireFieldType {
    /// Strict boolean byte (`0` = false, `1` = true).
    Bool,
    /// Unsigned 8-bit integer.
    U8,
    /// Little-endian unsigned 16-bit integer.
    U16,
    /// Little-endian unsigned 32-bit integer.
    U32,
    /// Little-endian unsigned 64-bit integer.
    U64,
    /// `u32`-length-prefixed UTF-8 string bounded by `WireProtocolDesc::max_bytes`.
    Str,
    /// `u32`-length-prefixed raw byte buffer bounded by `WireProtocolDesc::max_bytes`.
    Bytes,
    /// Strict `bool` presence tag followed by a [`Self::Str`] when `true`.
    OptStr,
    /// `u32`-count-prefixed sequence of little-endian `u16` values bounded by `max_items`.
    VecU16,
    /// `u32`-count-prefixed sequence of little-endian `u32` values bounded by `max_items`.
    VecU32,
    /// `u32`-count-prefixed sequence of `(u32, Str)` pairs.
    VecPairU32Str,
    /// `u32`-count-prefixed sequence of `(Str, Str)` pairs.
    VecPairStrStr,
}

/// Compile-time metadata for one named field of a [`WireVariantDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireFieldDesc {
    /// Snake-case field name shared across Rust and generated hosts.
    pub name: &'static str,
    /// Wire encoding of this field.
    pub ty: WireFieldType,
    /// Extracted rustdoc summary lines.
    pub doc: &'static str,
}

/// Compile-time metadata for one tagged variant of a [`WireProtocolDesc`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireVariantDesc {
    /// Pascal-case variant name shared across Rust and generated hosts.
    pub name: &'static str,
    /// Wire discriminant byte (`u8`).
    pub tag: u8,
    /// Extracted rustdoc summary lines.
    pub doc: &'static str,
    /// Ordered field descriptors matching exact wire layout.
    pub fields: &'static [WireFieldDesc],
}

/// Complete single-source descriptor of a framed tagged-enum binary wire protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireProtocolDesc {
    /// Pascal-case protocol stem (e.g. `"HotPatch"` -> `HotPatchMsg`, `HotPatchKind`).
    pub name: &'static str,
    /// 16-byte leading wire magic.
    pub magic: &'static [u8; 16],
    /// Wire protocol version byte immediately following [`Self::magic`].
    pub version: u8,
    /// Maximum element count permitted for every `Vec*` field.
    pub max_items: u32,
    /// Maximum byte length permitted for every `Str` / `Bytes` field.
    pub max_bytes: u32,
    /// Ordered tagged variants.
    pub variants: &'static [WireVariantDesc],
}

/// A Rust field type of a [`define_wire_protocol!`](crate::define_wire_protocol) variant and its
/// foreign-host counterpart.
pub trait WireField: NvEncode + NvDecode {
    /// Wire encoding produced by this type's [`NvEncode`] implementation.
    const TYPE: WireFieldType;
}

macro_rules! impl_wire_field {
    ($($ty:ty => $wire:ident),+ $(,)?) => {
        $(impl WireField for $ty {
            const TYPE: WireFieldType = WireFieldType::$wire;
        })+
    };
}

impl_wire_field!(
    bool => Bool,
    u8 => U8,
    u16 => U16,
    u32 => U32,
    u64 => U64,
    String => Str,
    Vec<u8> => Bytes,
    Option<String> => OptStr,
    Vec<u16> => VecU16,
    Vec<u32> => VecU32,
    Vec<(u32, String)> => VecPairU32Str,
    Vec<(String, String)> => VecPairStrStr,
);

/// Declares a framed tagged-enum wire protocol once, emitting its framing constants, `const`
/// [`WireProtocolDesc`], Rust `enum`, and `encode_into` / `to_bytes` / `decode_raw` codec from the
/// exact same variant and field tokens.
///
/// Field types are ordinary Rust types implementing [`WireField`]; lengths are bounded by
/// [`DEFAULT_MAX_ITEMS`](crate::DEFAULT_MAX_ITEMS) and [`DEFAULT_MAX_BYTES`](crate::DEFAULT_MAX_BYTES).
///
/// ```
/// nativeview_codec::define_wire_protocol! {
///     /// Example protocol.
///     pub enum PingMsg {
///         stem: "Ping",
///         desc: PING_DESC,
///         magic_const: PING_MAGIC = *b"NV_PING_EXAMPLE\0",
///         version_const: PING_VERSION = 1,
///         variants: {
///             /// Asks for a reply.
///             1 => Ping {
///                 /// Correlation id.
///                 id: u32,
///             },
///         }
///     }
/// }
/// let frame = PingMsg::Ping { id: 7 }.to_bytes().unwrap();
/// assert_eq!(PingMsg::decode_raw(&frame), Ok(PingMsg::Ping { id: 7 }));
/// ```
///
/// Duplicate tags do not compile:
///
/// ```compile_fail
/// nativeview_codec::define_wire_protocol! {
///     /// Example protocol.
///     pub enum DupMsg {
///         stem: "Dup",
///         desc: DUP_DESC,
///         magic_const: DUP_MAGIC = *b"NV_DUP_EXAMPLE\0\0",
///         version_const: DUP_VERSION = 1,
///         variants: {
///             /// First.
///             1 => A {},
///             /// Second.
///             1 => B {},
///         }
///     }
/// }
/// ```
#[macro_export]
macro_rules! define_wire_protocol {
    (
        $(#[doc = $enum_doc:literal])*
        $vis:vis enum $enum_name:ident {
            stem: $stem:literal,
            desc: $desc_const:ident,
            magic_const: $magic_const:ident = $magic:expr,
            version_const: $version_const:ident = $version:expr,
            variants: {
                $(
                    $(#[doc = $vdoc:literal])*
                    $tag:literal => $vname:ident {
                        $(
                            $(#[doc = $fdoc:literal])*
                            $fname:ident : $fty:ty
                        ),* $(,)?
                    }
                ),+ $(,)?
            }
        }
    ) => {
        /// 16-byte wire magic identifying a binary frame of this protocol.
        $vis const $magic_const: [u8; 16] = $magic;

        /// Wire protocol version byte immediately following the magic header.
        $vis const $version_const: u8 = $version;

        /// Single-source wire protocol descriptor consumed by `nativeview-codegen`.
        $vis const $desc_const: $crate::WireProtocolDesc = $crate::WireProtocolDesc {
            name: $stem,
            magic: &$magic_const,
            version: $version_const,
            max_items: $crate::DEFAULT_MAX_ITEMS as u32,
            max_bytes: $crate::DEFAULT_MAX_BYTES as u32,
            variants: &[
                $(
                    $crate::WireVariantDesc {
                        name: stringify!($vname),
                        tag: $tag,
                        doc: concat!($($vdoc, "\n"),*),
                        fields: &[
                            $(
                                $crate::WireFieldDesc {
                                    name: stringify!($fname),
                                    ty: <$fty as $crate::WireField>::TYPE,
                                    doc: concat!($($fdoc, "\n"),*),
                                }
                            ),*
                        ],
                    }
                ),+
            ],
        };

        // Compile-time lock: reject duplicate variant tags.
        const _: () = {
            let vs = $desc_const.variants;
            let mut i = 0;
            while i < vs.len() {
                let mut j = i + 1;
                while j < vs.len() {
                    assert!(vs[i].tag != vs[j].tag, "duplicate wire protocol variant tag");
                    j += 1;
                }
                i += 1;
            }
        };

        $(#[doc = $enum_doc])*
        #[derive(Debug, Clone, PartialEq)]
        $vis enum $enum_name {
            $(
                $(#[doc = $vdoc])*
                $vname {
                    $(
                        $(#[doc = $fdoc])*
                        $fname: $fty,
                    )*
                },
            )+
        }

        impl $enum_name {
            /// Returns the wire variant discriminant byte (`u8`) of this message.
            #[inline]
            $vis const fn variant_tag(&self) -> u8 {
                match self {
                    $(Self::$vname { .. } => $tag,)+
                }
            }

            /// Encodes this message (`[16B magic][u8 version][u8 tag][payload...]`) into any sink,
            /// such as a stack or slice writer. On error the sink holds a partial frame.
            $vis fn encode_into<W: $crate::ByteSink + ?Sized>(
                &self,
                w: &mut W,
            ) -> ::core::result::Result<(), $crate::CodecError> {
                w.put_raw(&$magic_const)?;
                w.put_u8($version_const)?;
                w.put_u8(self.variant_tag())?;
                match self {
                    $(
                        Self::$vname { $($fname),* } => {
                            $($crate::NvEncode::encode($fname, w)?;)*
                        }
                    )+
                }
                ::core::result::Result::Ok(())
            }

            /// Encodes this message into a newly allocated frame (see [`Self::encode_into`]).
            $vis fn to_bytes(&self) -> ::core::result::Result<::std::vec::Vec<u8>, $crate::CodecError> {
                let mut w = $crate::ByteWriter::with_capacity(64);
                self.encode_into(&mut w)?;
                ::core::result::Result::Ok(w.into_bytes())
            }

            /// Decodes a binary wire frame, validating magic, version, variant tag, bounds, UTF-8,
            /// and zero trailing bytes.
            $vis fn decode_raw(raw: &[u8]) -> ::core::result::Result<Self, $crate::CodecError> {
                let mut r = $crate::ByteReader::new(raw);
                r.expect_magic(&$magic_const)?;
                let version = r.read_u8()?;
                if version != $version_const {
                    return ::core::result::Result::Err($crate::CodecError::BadVersion(
                        ::core::primitive::u32::from(version),
                    ));
                }
                let variant = r.read_u8()?;
                let msg = match variant {
                    $(
                        $tag => Self::$vname {
                            $($fname: <$fty as $crate::NvDecode>::decode(&mut r)?,)*
                        },
                    )+
                    other => {
                        return ::core::result::Result::Err($crate::CodecError::BadEnum {
                            ty: stringify!($enum_name),
                            raw: ::core::primitive::i64::from(other),
                        });
                    }
                };
                r.finish()?;
                ::core::result::Result::Ok(msg)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::WireFieldType as T;
    use crate::{CodecError, StackWriter, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS};

    crate::define_wire_protocol! {
        /// Exercises every field type.
        enum ProbeMsg {
            stem: "Probe",
            desc: PROBE_DESC,
            magic_const: PROBE_MAGIC = *b"NV_PROBE_TEST\0\0\0",
            version_const: PROBE_VERSION = 3,
            variants: {
                /// Every field type once.
                1 => All {
                    /// Bool.
                    a: bool,
                    /// Bytes 1.
                    b: u8,
                    /// Bytes 2.
                    c: u16,
                    /// Bytes 4.
                    d: u32,
                    /// Bytes 8.
                    e: u64,
                    /// String.
                    f: String,
                    /// Raw bytes.
                    g: Vec<u8>,
                    /// Optional string.
                    h: Option<String>,
                    /// Shorts.
                    i: Vec<u16>,
                    /// Words.
                    j: Vec<u32>,
                    /// Indexed strings.
                    k: Vec<(u32, String)>,
                    /// String pairs.
                    l: Vec<(String, String)>,
                },
                /// No payload.
                200 => Empty {},
            }
        }
    }

    fn all() -> ProbeMsg {
        ProbeMsg::All {
            a: true,
            b: 2,
            c: 0x0304,
            d: 0x0506_0708,
            e: u64::MAX - 1,
            f: "é".into(),
            g: vec![0, 255],
            h: Some("x".into()),
            i: vec![1, 2],
            j: vec![u32::MAX],
            k: vec![(u32::MAX, "k".into())],
            l: vec![("a".into(), String::new())],
        }
    }

    #[test]
    fn descriptor_layout_and_every_prefix() {
        let tys: Vec<T> = PROBE_DESC.variants[0].fields.iter().map(|f| f.ty).collect();
        assert_eq!(
            tys,
            [
                T::Bool, T::U8, T::U16, T::U32, T::U64, T::Str, T::Bytes, T::OptStr, T::VecU16,
                T::VecU32, T::VecPairU32Str, T::VecPairStrStr,
            ]
        );
        assert!(PROBE_DESC.variants[1].fields.is_empty());

        let bytes = all().to_bytes().unwrap();
        assert_eq!(&bytes[..16], &PROBE_MAGIC);
        assert_eq!(bytes[16..26], [PROBE_VERSION, 1, 1, 2, 4, 3, 8, 7, 6, 5]);
        assert_eq!(ProbeMsg::decode_raw(&bytes), Ok(all()));
        for cut in 0..bytes.len() {
            assert!(ProbeMsg::decode_raw(&bytes[..cut]).is_err(), "prefix {cut} decoded");
        }
        let mut trailing = bytes;
        trailing.push(0);
        assert_eq!(ProbeMsg::decode_raw(&trailing), Err(CodecError::TrailingBytes(1)));

        let empty = ProbeMsg::Empty {}.to_bytes().unwrap();
        assert_eq!(empty[16..], [PROBE_VERSION, 200]);
        assert_eq!(ProbeMsg::decode_raw(&empty), Ok(ProbeMsg::Empty {}));
    }

    #[test]
    fn encodes_into_a_stack_sink_and_enforces_the_shared_limits() {
        let mut buf = [0u8; 256];
        let mut w = StackWriter::new(&mut buf);
        all().encode_into(&mut w).unwrap();
        assert_eq!(w.as_slice(), all().to_bytes().unwrap());

        let with = |i: Vec<u16>, g: Vec<u8>| {
            let mut msg = all();
            if let ProbeMsg::All { i: shorts, g: raw, .. } = &mut msg {
                *shorts = i;
                *raw = g;
            }
            msg.to_bytes()
        };
        assert!(with(vec![0; DEFAULT_MAX_ITEMS], Vec::new()).is_ok());
        assert!(matches!(
            with(vec![0; DEFAULT_MAX_ITEMS + 1], Vec::new()),
            Err(CodecError::LenOverflow { .. })
        ));
        assert!(matches!(
            with(Vec::new(), vec![0; DEFAULT_MAX_BYTES + 1]),
            Err(CodecError::LenOverflow { .. })
        ));
    }
}
