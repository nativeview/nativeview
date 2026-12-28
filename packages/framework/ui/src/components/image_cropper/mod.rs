//! Interactive [`ImageCropper`] component, normalized [`CropRegion`] geometry, and reactive
//! [`ImageCropperHandle`] controller.

pub mod controls;
pub mod geometry;
#[cfg(feature = "image")]
#[doc(hidden)]
pub mod overlay;
pub mod state;
#[cfg(feature = "image")]
pub mod view;

pub use geometry::{
    CropAspect, CropConstraints, CropHandle, CropKeyOutcome, CropRegion, apply_crop_key,
    clamp_crop_region, default_crop_for_aspect, format_crop_valuetext, move_crop_region,
    resize_crop_region, zoom_crop_region,
};
pub use state::{ImageCropperHandle, use_image_cropper};
#[cfg(feature = "image")]
pub use view::ImageCropper;
