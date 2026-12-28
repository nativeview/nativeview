//! Pure-Rust ISO/IEC 18004 QR Code encoder ([`QrMatrix`]) and vector [`QrCodeView`] primitive
//! backed by `nv.svg` (`SvgPicture`).

pub mod encoder;
pub mod matrix;
pub mod tables;
#[cfg(feature = "svg")]
pub mod view;

pub use encoder::{DEFAULT_QR_QUIET_ZONE, QrEncodeError, QrMatrix, QrMode};
pub use tables::{MAX_QR_VERSION, MIN_QR_VERSION, QrErrorCorrection};
#[cfg(feature = "svg")]
pub use view::{DEFAULT_QR_SIZE_PX, QrCodeView};
