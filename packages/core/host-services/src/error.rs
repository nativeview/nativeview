//! Typed error model mapping `NvHostStatus` and binary codec failures without JSON.

use std::fmt;

use nativeview_abi::{NvHostStatus, NvModStatus};

/// Error returned by host service calls and binary payload codecs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    /// Operation is pending async completion under `request_id`.
    Pending {
        /// Monotonic host request ID tracking the pending completion.
        request_id: u64,
    },
    /// Host rejected output buffer capacity; caller needed `required` bytes.
    BufferTooSmall {
        /// Minimum response buffer capacity in bytes required by the host.
        required: usize,
    },
    /// Capability is not supported on this platform/environment (e.g. headless or unbundled CLI).
    Unsupported,
    /// Host denied permission for the requested capability.
    PermissionDenied,
    /// Caller supplied invalid arguments.
    InvalidArg(String),
    /// Requested resource/key was not found.
    NotFound,
    /// User cancelled an interactive prompt (file picker, auth, etc.).
    Cancelled,
    /// Underlying OS I/O error.
    IoError(String),
    /// Internal host or bridge failure.
    InternalError(String),
    /// Client/runtime service-ID or schema-hash mismatch.
    SchemaMismatch(String),
    /// Binary wire payload was corrupt, truncated, or invalid UTF-8.
    Codec(String),
}

/// Single source of truth for bidirectional mapping between C-ABI [`NvHostStatus`] codes and
/// [`ServiceError`].
macro_rules! impl_host_status_mapping {
    (
        unit: { $($unit_status:ident <=> $unit_err:ident),* $(,)? }
        payload: {
            $($p_status:ident => $p_make:expr ; $p_pat:pat),* $(,)?
        }
        extra_to_status: {
            $($extra_pat:pat => $extra_status:ident),* $(,)?
        }
    ) => {
        impl ServiceError {
            /// Converts a non-`Ok` [`NvHostStatus`] code into the corresponding [`ServiceError`].
            pub fn from_status(status: NvHostStatus) -> Self {
                match status {
                    NvHostStatus::Ok => {
                        Self::InternalError("unexpected Ok status in error path".into())
                    }
                    $(NvHostStatus::$unit_status => Self::$unit_err,)*
                    $(NvHostStatus::$p_status => $p_make,)*
                }
            }

            /// Maps this error back to a signed C-ABI [`NvHostStatus`] code.
            pub const fn to_status(&self) -> NvHostStatus {
                match self {
                    $(Self::$unit_err => NvHostStatus::$unit_status,)*
                    $($p_pat => NvHostStatus::$p_status,)*
                    $($extra_pat => NvHostStatus::$extra_status,)*
                }
            }
        }
    };
}

impl_host_status_mapping! {
    unit: {
        Unsupported <=> Unsupported,
        PermissionDenied <=> PermissionDenied,
        NotFound <=> NotFound,
        Cancelled <=> Cancelled,
    }
    payload: {
        Pending => Self::Pending { request_id: 0 }; Self::Pending { .. },
        BufferTooSmall => Self::BufferTooSmall { required: 0 }; Self::BufferTooSmall { .. },
        InvalidArg => Self::InvalidArg("invalid argument".into()); Self::InvalidArg(_),
        IoError => Self::IoError("host I/O error".into()); Self::IoError(_),
        InternalError => Self::InternalError("host internal error".into()); Self::InternalError(_),
        SchemaMismatch => Self::SchemaMismatch("service schema mismatch".into()); Self::SchemaMismatch(_),
    }
    extra_to_status: {
        Self::Codec(_) => InvalidArg,
    }
}

impl From<std::io::Error> for ServiceError {
    fn from(err: std::io::Error) -> Self {
        Self::IoError(err.to_string())
    }
}

impl From<nativeview_codec::CodecError> for ServiceError {
    fn from(err: nativeview_codec::CodecError) -> Self {
        match err {
            nativeview_codec::CodecError::BadEnum { .. } => Self::InvalidArg(err.to_string()),
            other => Self::Codec(other.to_string()),
        }
    }
}

/// Single source of truth for bidirectional mapping between [`NvModStatus`] and [`ServiceError`].
macro_rules! impl_mod_status_mapping {
    (
        unit: { $($unit_status:ident <=> $unit_err:ident),* $(,)? }
        payload: {
            $($p_status:ident => $p_make:expr ; $p_pat:pat),* $(,)?
        }
        extra_from_status: {
            $($extra_status:pat => $extra_make:expr),* $(,)?
        }
        extra_to_status: {
            $($extra_pat:pat => $extra_mod:ident),* $(,)?
        }
    ) => {
        impl From<NvModStatus> for ServiceError {
            #[inline]
            fn from(status: NvModStatus) -> Self {
                match status {
                    $(NvModStatus::$unit_status => Self::$unit_err,)*
                    $(NvModStatus::$p_status => $p_make,)*
                    $($extra_status => $extra_make,)*
                }
            }
        }

        impl ServiceError {
            /// Maps this error to a signed Direct-First [`NvModStatus`] error code.
            #[inline]
            pub const fn to_mod_status(&self) -> NvModStatus {
                match self {
                    $(Self::$unit_err => NvModStatus::$unit_status,)*
                    $($p_pat => NvModStatus::$p_status,)*
                    $($extra_pat => NvModStatus::$extra_mod,)*
                }
            }
        }

        impl From<ServiceError> for NvModStatus {
            #[inline]
            fn from(err: ServiceError) -> Self {
                err.to_mod_status()
            }
        }
    };
}

impl_mod_status_mapping! {
    unit: {
        Unsupported <=> Unsupported,
        PermissionDenied <=> PermissionDenied,
        NotFound <=> NotFound,
        Cancelled <=> Cancelled,
    }
    payload: {
        InvalidArg => Self::InvalidArg("invalid argument".into()); Self::InvalidArg(_),
        IoError => Self::IoError("host I/O error".into()); Self::IoError(_),
        InternalError => Self::InternalError("host internal error".into()); Self::InternalError(_),
        SchemaMismatch => Self::SchemaMismatch("module schema mismatch".into()); Self::SchemaMismatch(_),
        Codec => Self::Codec("binary codec error".into()); Self::Codec(_),
    }
    extra_from_status: {
        NvModStatus::NullHandle => Self::InvalidArg("null module handle".into()),
        NvModStatus::ErrMessage => Self::InternalError("host module error".into()),
        NvModStatus::Ok | NvModStatus::OkNone => {
            Self::InternalError("unexpected ok module status in error path".into())
        }
    }
    extra_to_status: {
        Self::Pending { .. } | Self::BufferTooSmall { .. } => InternalError,
    }
}

/// Single source of truth for bidirectional mapping between [`ServiceError`] and
/// [`nativeview_codec::TransportError`].
macro_rules! impl_transport_error_mapping {
    (
        unit: { $($err_unit:ident <=> $tr_unit:ident),* $(,)? }
        string: { $($err_str:ident <=> $tr_str:ident),* $(,)? }
    ) => {
        impl From<ServiceError> for nativeview_codec::TransportError {
            fn from(err: ServiceError) -> Self {
                match err {
                    $(ServiceError::$err_unit => Self::$tr_unit,)*
                    $(ServiceError::$err_str(msg) => Self::$tr_str(msg),)*
                    ServiceError::Codec(msg) => Self::Internal(format!("binary codec error: {msg}")),
                    ServiceError::BufferTooSmall { required } => {
                        if required > crate::FFI_MAX_RESPONSE_BYTES {
                            Self::BufferOverflow {
                                needed: required,
                                capacity: crate::FFI_MAX_RESPONSE_BYTES,
                            }
                        } else if required > crate::FFI_STACK_BUF_SIZE {
                            Self::BufferOverflow {
                                needed: required,
                                capacity: crate::FFI_STACK_BUF_SIZE,
                            }
                        } else {
                            Self::Internal(format!(
                                "host output buffer too small (required {required} bytes)"
                            ))
                        }
                    }
                    ServiceError::SchemaMismatch(_) => {
                        Self::Status(NvHostStatus::SchemaMismatch.as_i32())
                    }
                    ServiceError::Pending { .. } => Self::Status(NvHostStatus::Pending.as_i32()),
                }
            }
        }

        impl From<nativeview_codec::TransportError> for ServiceError {
            fn from(err: nativeview_codec::TransportError) -> Self {
                match err {
                    $(nativeview_codec::TransportError::$tr_unit => Self::$err_unit,)*
                    $(nativeview_codec::TransportError::$tr_str(msg) => Self::$err_str(msg),)*
                    nativeview_codec::TransportError::BufferOverflow { needed, .. } => {
                        Self::BufferTooSmall { required: needed }
                    }
                    nativeview_codec::TransportError::Codec(codec_err) => Self::from(codec_err),
                    nativeview_codec::TransportError::Status(code) => {
                        if code == NvHostStatus::Pending.as_i32() {
                            Self::Pending { request_id: 0 }
                        } else {
                            Self::from(NvModStatus::from_i32(code))
                        }
                    }
                }
            }
        }
    };
}

impl_transport_error_mapping! {
    unit: {
        Unsupported <=> Unsupported,
        PermissionDenied <=> PermissionDenied,
        NotFound <=> NotFound,
        Cancelled <=> Cancelled,
    }
    string: {
        InvalidArg <=> Invalid,
        IoError <=> Io,
        InternalError <=> Internal,
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pending { request_id } => {
                write!(f, "request {request_id} is pending async completion")
            }
            Self::BufferTooSmall { required } => {
                write!(f, "host output buffer too small (required {required} bytes)")
            }
            Self::Unsupported => f.write_str("host capability unsupported"),
            Self::PermissionDenied => f.write_str("host capability permission denied"),
            Self::InvalidArg(msg) => write!(f, "invalid argument: {msg}"),
            Self::NotFound => f.write_str("resource not found"),
            Self::Cancelled => f.write_str("operation cancelled"),
            Self::IoError(msg) => write!(f, "I/O error: {msg}"),
            Self::InternalError(msg) => write!(f, "internal host error: {msg}"),
            Self::SchemaMismatch(msg) => write!(f, "schema mismatch: {msg}"),
            Self::Codec(msg) => write!(f, "binary codec error: {msg}"),
        }
    }
}

impl std::error::Error for ServiceError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_mapping_roundtrips_bidirectionally() {
        for status in [
            NvHostStatus::Pending,
            NvHostStatus::BufferTooSmall,
            NvHostStatus::Unsupported,
            NvHostStatus::PermissionDenied,
            NvHostStatus::InvalidArg,
            NvHostStatus::NotFound,
            NvHostStatus::Cancelled,
            NvHostStatus::IoError,
            NvHostStatus::InternalError,
            NvHostStatus::SchemaMismatch,
        ] {
            assert_eq!(ServiceError::from_status(status).to_status(), status);
        }
        assert_eq!(
            ServiceError::from_status(NvHostStatus::Ok).to_status(),
            NvHostStatus::InternalError
        );
        assert_eq!(
            ServiceError::Codec("bad payload".into()).to_status(),
            NvHostStatus::InvalidArg
        );

        // ServiceError -> TransportError preserves Codec vs InvalidArg and BufferTooSmall capacities.
        assert_eq!(
            nativeview_codec::TransportError::from(ServiceError::InvalidArg("bad".into())),
            nativeview_codec::TransportError::Invalid("bad".into())
        );
        assert_eq!(
            nativeview_codec::TransportError::from(ServiceError::Codec("truncated".into())),
            nativeview_codec::TransportError::Internal("binary codec error: truncated".into())
        );
        assert_eq!(
            nativeview_codec::TransportError::from(ServiceError::BufferTooSmall { required: 8192 }),
            nativeview_codec::TransportError::BufferOverflow {
                needed: 8192,
                capacity: crate::FFI_STACK_BUF_SIZE,
            }
        );
        assert_eq!(
            nativeview_codec::TransportError::from(ServiceError::BufferTooSmall {
                required: crate::FFI_MAX_RESPONSE_BYTES + 1,
            }),
            nativeview_codec::TransportError::BufferOverflow {
                needed: crate::FFI_MAX_RESPONSE_BYTES + 1,
                capacity: crate::FFI_MAX_RESPONSE_BYTES,
            }
        );
        assert!(matches!(
            nativeview_codec::TransportError::from(ServiceError::BufferTooSmall { required: 0 }),
            nativeview_codec::TransportError::Internal(msg) if msg.contains("required 0 bytes")
        ));
    }

    #[test]
    fn mod_status_and_transport_error_conversions_roundtrip() {
        for status in [
            NvModStatus::Unsupported,
            NvModStatus::PermissionDenied,
            NvModStatus::InvalidArg,
            NvModStatus::NotFound,
            NvModStatus::Cancelled,
            NvModStatus::IoError,
            NvModStatus::InternalError,
            NvModStatus::Codec,
        ] {
            let err = ServiceError::from(status);
            assert_eq!(err.to_mod_status(), status);
            assert_eq!(NvModStatus::from(err), status);
        }
        assert!(matches!(
            ServiceError::from(NvModStatus::NullHandle),
            ServiceError::InvalidArg(_)
        ));
        assert!(matches!(
            ServiceError::from(NvModStatus::SchemaMismatch),
            ServiceError::SchemaMismatch(_)
        ));
        assert!(matches!(
            ServiceError::from(NvModStatus::Ok),
            ServiceError::InternalError(_)
        ));

        assert_eq!(
            ServiceError::from(nativeview_codec::TransportError::BufferOverflow {
                needed: 9000,
                capacity: 4096,
            }),
            ServiceError::BufferTooSmall { required: 9000 }
        );
        assert!(matches!(
            ServiceError::from(nativeview_codec::TransportError::Codec(
                nativeview_codec::CodecError::BadEnum { ty: "Test", raw: 99 }
            )),
            ServiceError::InvalidArg(_)
        ));
        assert!(matches!(
            ServiceError::from(nativeview_codec::TransportError::Codec(
                nativeview_codec::CodecError::InvalidUtf8
            )),
            ServiceError::Codec(_)
        ));
        assert_eq!(
            ServiceError::from(nativeview_codec::TransportError::Status(
                NvHostStatus::Pending.as_i32()
            )),
            ServiceError::Pending { request_id: 0 }
        );
        assert_eq!(
            ServiceError::from(nativeview_codec::TransportError::Status(
                NvModStatus::PermissionDenied.as_i32()
            )),
            ServiceError::PermissionDenied
        );
    }
}
