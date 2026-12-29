//! Cross-platform visual capture primitives: [`ViewportSnapshot`] and [`SubtreeCapture`]
//! rendering a viewport or node subtree to size-bounded WebP / JPEG / PNG bytes with node
//! exclusion masks.

use core::fmt;

use nativeview_abi::{ColorRgba, NodeId};

use crate::cache::DecodedImage;
use crate::raster::{
    encode_image_bounded, ImageEncodeFormat, ImageEncodeOptions, ImageRasterError,
};

/// Which scene region to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptureTarget {
    /// Capture the full visible viewport.
    Viewport,
    /// Capture the visual bounding box of a single node subtree.
    Subtree(NodeId),
}

/// Configuration for [`ViewportSnapshot`] and [`SubtreeCapture`].
#[derive(Debug, Clone, PartialEq)]
pub struct CaptureOptions {
    /// Encoded image format (`Webp`, `Jpeg`, or `Png`; default `Png`).
    pub format: ImageEncodeFormat,
    /// Initial lossy quality (`1..=100`, default `85`).
    pub quality: u8,
    /// Hard maximum output byte budget (`None` for unbounded).
    pub max_bytes: Option<usize>,
    /// Lowest quality allowed when searching to satisfy `max_bytes` (default `25`).
    pub min_quality: u8,
    /// Allow progressive downscaling when quality reduction alone cannot meet `max_bytes`.
    pub allow_downscale: bool,
    /// Optional explicit scale factor override (`None` inherits the host viewport's scale factor).
    pub scale_factor: Option<f32>,
    /// Clear background color behind transparent scene regions.
    pub background: ColorRgba,
    /// Node IDs (and their descendants) excluded from the captured image (e.g. sensitive inputs,
    /// floating toolbars, or capture trigger buttons).
    pub exclude_nodes: Vec<NodeId>,
    /// Extra logical pixel padding around a [`CaptureTarget::Subtree`] bounding box (`>= 0.0`).
    pub padding_px: f32,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            format: ImageEncodeFormat::Png,
            quality: 85,
            max_bytes: None,
            min_quality: 25,
            allow_downscale: true,
            scale_factor: None,
            background: ColorRgba::TRANSPARENT,
            exclude_nodes: Vec::new(),
            padding_px: 0.0,
        }
    }
}

impl CaptureOptions {
    /// Background actually painted beneath captured content: JPEG has no alpha channel, so a
    /// translucent [`Self::background`] is flattened onto opaque white before encoding.
    #[must_use]
    pub const fn effective_background(&self) -> ColorRgba {
        match self.format {
            ImageEncodeFormat::Jpeg if self.background.a < 255 => {
                self.background.flatten_onto(ColorRgba::WHITE)
            }
            _ => self.background,
        }
    }

    /// Records `node` in [`Self::exclude_nodes`] if not already present.
    pub(crate) fn push_excluded(&mut self, node: NodeId) {
        if !self.exclude_nodes.contains(&node) {
            self.exclude_nodes.push(node);
        }
    }

    /// Records every unique node from `nodes` in [`Self::exclude_nodes`].
    pub(crate) fn extend_excluded(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        for node in nodes {
            self.push_excluded(node);
        }
    }
}

/// Encoded output of a [`ViewportSnapshot`] or [`SubtreeCapture`] operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureResult {
    /// Output width in physical pixels.
    pub width: u32,
    /// Output height in physical pixels.
    pub height: u32,
    /// Output image format.
    pub format: ImageEncodeFormat,
    /// Canonical MIME type (`image/webp`, `image/jpeg`, `image/png`).
    pub mime_type: &'static str,
    /// Effective encoder quality (`1..=100`).
    pub quality: u8,
    /// Whether the captured bitmap was downscaled to satisfy `max_bytes`.
    pub downscaled: bool,
    /// Number of node IDs in the exclusion mask.
    pub excluded_count: usize,
    /// Encoded image bytes.
    pub bytes: Vec<u8>,
}

/// Errors produced by [`ViewportSnapshot`] / [`SubtreeCapture`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    /// Requested subtree root node is not present or has no layout bounds.
    NodeNotFound(NodeId),
    /// Target viewport or subtree has zero area.
    EmptyBounds,
    /// Underlying raster / encoding / size-bound failure.
    Raster(ImageRasterError),
    /// Capture backend is unavailable in the current environment.
    Unsupported(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeNotFound(id) => write!(f, "capture target node {:?} not found", id),
            Self::EmptyBounds => f.write_str("capture target has empty bounds"),
            Self::Raster(err) => write!(f, "capture encode error: {err}"),
            Self::Unsupported(msg) => write!(f, "capture unsupported: {msg}"),
        }
    }
}

impl std::error::Error for CaptureError {}

impl From<ImageRasterError> for CaptureError {
    fn from(err: ImageRasterError) -> Self {
        Self::Raster(err)
    }
}

/// Platform-neutral visual capture seam implemented by Skia (`SkiaCaptureBackend`), Web, and
/// native host leaves.
pub trait CaptureBackend {
    /// Captures `target` according to `options` into size-bounded encoded bytes.
    fn capture(
        &self,
        target: CaptureTarget,
        options: &CaptureOptions,
    ) -> Result<CaptureResult, CaptureError>;
}

/// Ergonomic builder for capturing the full visible viewport.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewportSnapshot {
    /// Capture options.
    pub options: CaptureOptions,
}

impl ViewportSnapshot {
    /// Creates a new [`ViewportSnapshot`] with default options.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the encoded output format (`Png`, `Jpeg`, or `Webp`).
    #[must_use]
    pub fn format(mut self, format: ImageEncodeFormat) -> Self {
        self.options.format = format;
        self
    }

    /// Sets the initial encoder quality (`1..=100`).
    #[must_use]
    pub fn quality(mut self, quality: u8) -> Self {
        self.options.quality = quality.clamp(1, 100);
        self
    }

    /// Enforces a hard maximum output byte ceiling.
    #[must_use]
    pub fn max_bytes(mut self, max_bytes: usize) -> Self {
        self.options.max_bytes = Some(max_bytes);
        self
    }

    /// Overrides the capture pixel scale factor.
    #[must_use]
    pub fn scale_factor(mut self, scale: f32) -> Self {
        self.options.scale_factor = Some(scale);
        self
    }

    /// Sets the clear background color.
    #[must_use]
    pub fn background(mut self, color: ColorRgba) -> Self {
        self.options.background = color;
        self
    }

    /// Excludes a node (and its entire descendant subtree) from the snapshot.
    #[must_use]
    pub fn exclude(mut self, node: NodeId) -> Self {
        self.options.push_excluded(node);
        self
    }

    /// Excludes all nodes in `nodes` (and their descendants) from the snapshot.
    #[must_use]
    pub fn exclude_many(mut self, nodes: impl IntoIterator<Item = NodeId>) -> Self {
        self.options.extend_excluded(nodes);
        self
    }

    /// Executes the viewport snapshot through `backend`.
    pub fn capture_with(
        &self,
        backend: &(impl CaptureBackend + ?Sized),
    ) -> Result<CaptureResult, CaptureError> {
        backend.capture(CaptureTarget::Viewport, &self.options)
    }
}

/// Ergonomic builder for capturing a specific node subtree to size-bounded image bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtreeCapture {
    /// Root node of the subtree to capture.
    pub root: NodeId,
    /// Capture options.
    pub options: CaptureOptions,
}

impl SubtreeCapture {
    /// Creates a new [`SubtreeCapture`] targeting `root`.
    #[must_use]
    pub fn new(root: NodeId) -> Self {
        Self {
            root,
            options: CaptureOptions::default(),
        }
    }

    /// Sets the encoded output format (`Png`, `Jpeg`, or `Webp`).
    #[must_use]
    pub fn format(mut self, format: ImageEncodeFormat) -> Self {
        self.options.format = format;
        self
    }

    /// Sets the initial encoder quality (`1..=100`).
    #[must_use]
    pub fn quality(mut self, quality: u8) -> Self {
        self.options.quality = quality.clamp(1, 100);
        self
    }

    /// Enforces a hard maximum output byte ceiling.
    #[must_use]
    pub fn max_bytes(mut self, max_bytes: usize) -> Self {
        self.options.max_bytes = Some(max_bytes);
        self
    }

    /// Sets extra logical pixel padding around the subtree's visual bounds.
    #[must_use]
    pub fn padding_px(mut self, padding_px: f32) -> Self {
        self.options.padding_px = if padding_px.is_finite() {
            padding_px.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Overrides the capture pixel scale factor.
    #[must_use]
    pub fn scale_factor(mut self, scale: f32) -> Self {
        self.options.scale_factor = Some(scale);
        self
    }

    /// Sets the clear background color.
    #[must_use]
    pub fn background(mut self, color: ColorRgba) -> Self {
        self.options.background = color;
        self
    }

    /// Excludes a descendant node (and its subtree) from the capture.
    #[must_use]
    pub fn exclude(mut self, node: NodeId) -> Self {
        self.options.push_excluded(node);
        self
    }

    /// Excludes all nodes in `nodes` from the capture.
    #[must_use]
    pub fn exclude_many(mut self, nodes: impl IntoIterator<Item = NodeId>) -> Self {
        self.options.extend_excluded(nodes);
        self
    }

    /// Executes the subtree capture through `backend`.
    pub fn capture_with(
        &self,
        backend: &(impl CaptureBackend + ?Sized),
    ) -> Result<CaptureResult, CaptureError> {
        backend.capture(CaptureTarget::Subtree(self.root), &self.options)
    }
}

/// Shared encoder bridge turning raw captured RGBA8888 pixels into a size-bounded
/// [`CaptureResult`] according to `options`.
///
/// Capture rasterizers paint [`CaptureOptions::effective_background`] onto the target surface
/// before calling this bridge, so any remaining translucent pixel during JPEG encoding flattens
/// onto opaque white (`[255, 255, 255]`) rather than applying `options.background` a second time.
pub fn encode_captured_rgba(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    options: &CaptureOptions,
) -> Result<CaptureResult, CaptureError> {
    if width == 0 || height == 0 {
        return Err(CaptureError::EmptyBounds);
    }
    let decoded = DecodedImage::from_rgba(width, height, rgba)
        .map_err(|e| CaptureError::Raster(ImageRasterError::Decode(e)))?;
    let encode_opts = ImageEncodeOptions {
        format: options.format,
        quality: options.quality,
        max_bytes: options.max_bytes,
        min_quality: options.min_quality,
        allow_downscale: options.allow_downscale,
        background_rgb: [255, 255, 255],
    };
    let encoded = encode_image_bounded(&decoded, encode_opts)?;
    Ok(CaptureResult {
        width: encoded.width,
        height: encoded.height,
        format: encoded.format,
        mime_type: encoded.mime_type,
        quality: encoded.quality,
        downscaled: encoded.downscaled,
        excluded_count: options.exclude_nodes.len(),
        bytes: encoded.bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_effective_background_flattens_translucent_onto_white() {
        let jpeg = |background| CaptureOptions { format: ImageEncodeFormat::Jpeg, background, ..CaptureOptions::default() };
        assert_eq!(jpeg(ColorRgba::TRANSPARENT).effective_background(), ColorRgba::WHITE);
        assert_eq!(jpeg(ColorRgba::rgba(0, 0, 0, 128)).effective_background(), ColorRgba::rgb(127, 127, 127));
        assert_eq!(jpeg(ColorRgba::rgb(9, 8, 7)).effective_background(), ColorRgba::rgb(9, 8, 7));
        for format in [ImageEncodeFormat::Png, ImageEncodeFormat::Webp] {
            let opts = CaptureOptions { format, background: ColorRgba::rgba(1, 2, 3, 4), ..CaptureOptions::default() };
            assert_eq!(opts.effective_background(), ColorRgba::rgba(1, 2, 3, 4), "{format:?} keeps alpha");
        }
    }
}
