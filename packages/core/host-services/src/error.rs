//! Typed error model mapping `NveHostStatus` and binary codec failures without JSON.

use std::fmt;

use nve_abi::{NveHostStatus, NveModStatus};

/// Error returned by host service calls and binary payload codecs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    /// Operation is pending async completion under `request_id`.
    Pending { request_id: u64 },
    /// Host rejected output buffer capacity; caller needed `required` bytes.
    BufferTooSmall { required: usize },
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
    /// Binary wire payload was corrupt, truncated, or invalid UTF-8.
    Codec(String),
}

/// Single source of truth for bidirectional mapping between C-ABI [`NveHostStatus`] codes and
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
            /// Converts a non-`Ok` [`NveHostStatus`] code into the corresponding [`ServiceError`].
            pub fn from_status(status: NveHostStatus) -> Self {
                match status {
                    NveHostStatus::Ok => {
                        Self::InternalError("unexpected Ok status in error path".into())
                    }
                    $(NveHostStatus::$unit_status => Self::$unit_err,)*
                    $(NveHostStatus::$p_status => $p_make,)*
                }
            }

            /// Maps this error back to a signed C-ABI [`NveHostStatus`] code.
            pub const fn to_status(&self) -> NveHostStatus {
                match self {
                    $(Self::$unit_err => NveHostStatus::$unit_status,)*
                    $($p_pat => NveHostStatus::$p_status,)*
                    $($extra_pat => NveHostStatus::$extra_status,)*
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

impl From<nve_codec::CodecError> for ServiceError {
    fn from(err: nve_codec::CodecError) -> Self {
        match err {
            nve_codec::CodecError::BadEnum { .. } => Self::InvalidArg(err.to_string()),
            other => Self::Codec(other.to_string()),
        }
    }
}

/// Single source of truth for bidirectional mapping between [`NveModStatus`] and [`ServiceError`].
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
        impl From<NveModStatus> for ServiceError {
            #[inline]
            fn from(status: NveModStatus) -> Self {
                match status {
                    $(NveModStatus::$unit_status => Self::$unit_err,)*
                    $(NveModStatus::$p_status => $p_make,)*
                    $($extra_status => $extra_make,)*
                }
            }
        }

        impl ServiceError {
            /// Maps this error to a signed Direct-First [`NveModStatus`] error code.
            #[inline]
            pub const fn to_mod_status(&self) -> NveModStatus {
                match self {
                    $(Self::$unit_err => NveModStatus::$unit_status,)*
                    $($p_pat => NveModStatus::$p_status,)*
                    $($extra_pat => NveModStatus::$extra_mod,)*
                }
            }
        }

        impl From<ServiceError> for NveModStatus {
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
        Codec => Self::Codec("binary codec error".into()); Self::Codec(_),
    }
    extra_from_status: {
        NveModStatus::SchemaMismatch => Self::InternalError("module schema mismatch".into()),
        NveModStatus::NullHandle => Self::InvalidArg("null module handle".into()),
        NveModStatus::ErrMessage => Self::InternalError("host module error".into()),
        NveModStatus::Ok | NveModStatus::OkNone => {
            Self::InternalError("unexpected ok module status in error path".into())
        }
    }
    extra_to_status: {
        Self::Pending { .. } | Self::BufferTooSmall { .. } => InternalError,
    }
}

/// Single source of truth for bidirectional mapping between [`ServiceError`] and
/// [`nve_codec::TransportError`].
macro_rules! impl_transport_error_mapping {
    (
        unit: { $($err_unit:ident <=> $tr_unit:ident),* $(,)? }
        string: { $($err_str:ident <=> $tr_str:ident),* $(,)? }
    ) => {
        impl From<ServiceError> for nve_codec::TransportError {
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
                    ServiceError::Pending { .. } => Self::Status(NveHostStatus::Pending.as_i32()),
                }
            }
        }

        impl From<nve_codec::TransportError> for ServiceError {
            fn from(err: nve_codec::TransportError) -> Self {
                match err {
                    $(nve_codec::TransportError::$tr_unit => Self::$err_unit,)*
                    $(nve_codec::TransportError::$tr_str(msg) => Self::$err_str(msg),)*
                    nve_codec::TransportError::BufferOverflow { needed, .. } => {
                        Self::BufferTooSmall { required: needed }
                    }
                    nve_codec::TransportError::Codec(codec_err) => Self::from(codec_err),
                    nve_codec::TransportError::Status(code) => {
                        if code == NveHostStatus::Pending.as_i32() {
                            Self::Pending { request_id: 0 }
                        } else {
                            Self::from(NveModStatus::from_i32(code))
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
            NveHostStatus::Pending,
            NveHostStatus::BufferTooSmall,
            NveHostStatus::Unsupported,
            NveHostStatus::PermissionDenied,
            NveHostStatus::InvalidArg,
            NveHostStatus::NotFound,
            NveHostStatus::Cancelled,
            NveHostStatus::IoError,
            NveHostStatus::InternalError,
        ] {
            assert_eq!(ServiceError::from_status(status).to_status(), status);
        }
        assert_eq!(
            ServiceError::from_status(NveHostStatus::Ok).to_status(),
            NveHostStatus::InternalError
        );
        assert_eq!(
            ServiceError::Codec("bad payload".into()).to_status(),
            NveHostStatus::InvalidArg
        );

        // ServiceError -> TransportError preserves Codec vs InvalidArg and BufferTooSmall capacities.
        assert_eq!(
            nve_codec::TransportError::from(ServiceError::InvalidArg("bad".into())),
            nve_codec::TransportError::Invalid("bad".into())
        );
        assert_eq!(
            nve_codec::TransportError::from(ServiceError::Codec("truncated".into())),
            nve_codec::TransportError::Internal("binary codec error: truncated".into())
        );
        assert_eq!(
            nve_codec::TransportError::from(ServiceError::BufferTooSmall { required: 8192 }),
            nve_codec::TransportError::BufferOverflow {
                needed: 8192,
                capacity: crate::FFI_STACK_BUF_SIZE,
            }
        );
        assert_eq!(
            nve_codec::TransportError::from(ServiceError::BufferTooSmall {
                required: crate::FFI_MAX_RESPONSE_BYTES + 1,
            }),
            nve_codec::TransportError::BufferOverflow {
                needed: crate::FFI_MAX_RESPONSE_BYTES + 1,
                capacity: crate::FFI_MAX_RESPONSE_BYTES,
            }
        );
        assert!(matches!(
            nve_codec::TransportError::from(ServiceError::BufferTooSmall { required: 0 }),
            nve_codec::TransportError::Internal(msg) if msg.contains("required 0 bytes")
        ));
    }

    #[test]
    fn mod_status_and_transport_error_conversions_roundtrip() {
        for status in [
            NveModStatus::Unsupported,
            NveModStatus::PermissionDenied,
            NveModStatus::InvalidArg,
            NveModStatus::NotFound,
            NveModStatus::Cancelled,
            NveModStatus::IoError,
            NveModStatus::InternalError,
            NveModStatus::Codec,
        ] {
            let err = ServiceError::from(status);
            assert_eq!(err.to_mod_status(), status);
            assert_eq!(NveModStatus::from(err), status);
        }
        assert!(matches!(
            ServiceError::from(NveModStatus::NullHandle),
            ServiceError::InvalidArg(_)
        ));
        assert!(matches!(
            ServiceError::from(NveModStatus::SchemaMismatch),
            ServiceError::InternalError(_)
        ));
        assert!(matches!(
            ServiceError::from(NveModStatus::Ok),
            ServiceError::InternalError(_)
        ));

        assert_eq!(
            ServiceError::from(nve_codec::TransportError::BufferOverflow {
                needed: 9000,
                capacity: 4096,
            }),
            ServiceError::BufferTooSmall { required: 9000 }
        );
        assert!(matches!(
            ServiceError::from(nve_codec::TransportError::Codec(
                nve_codec::CodecError::BadEnum { ty: "Test", raw: 99 }
            )),
            ServiceError::InvalidArg(_)
        ));
        assert!(matches!(
            ServiceError::from(nve_codec::TransportError::Codec(
                nve_codec::CodecError::InvalidUtf8
            )),
            ServiceError::Codec(_)
        ));
        assert_eq!(
            ServiceError::from(nve_codec::TransportError::Status(
                NveHostStatus::Pending.as_i32()
            )),
            ServiceError::Pending { request_id: 0 }
        );
        assert_eq!(
            ServiceError::from(nve_codec::TransportError::Status(
                NveModStatus::PermissionDenied.as_i32()
            )),
            ServiceError::PermissionDenied
        );
    }
}
