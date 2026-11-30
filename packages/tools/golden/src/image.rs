//! Straight-alpha `RGBA8` pixels: a borrowed, strided [`RgbaView`] (the input of every comparison,
//! so any renderer or screenshot source plugs in without copying) and an owned, tight
//! [`RgbaImage`] (decoded references, diff images, test fixtures).

use crate::GoldenDiffError;

/// One straight-alpha `[r, g, b, a]` pixel.
pub type Rgba8 = [u8; 4];

/// Borrowed straight-alpha `RGBA8` pixels; row `y` starts at byte `y * stride`.
#[derive(Debug, Clone, Copy)]
pub struct RgbaView<'a> {
    width: u32,
    height: u32,
    stride: usize,
    data: &'a [u8],
}

impl<'a> RgbaView<'a> {
    /// A view over rows of `stride` bytes; `stride >= width * 4` and every row must be in bounds.
    pub fn new(width: u32, height: u32, stride: usize, data: &'a [u8]) -> Result<Self, GoldenDiffError> {
        let row = (width as usize).checked_mul(4);
        let needed = match (row, height.checked_sub(1)) {
            (Some(row), _) if stride < row => None,
            (Some(_), None) => Some(0),
            (Some(row), Some(last)) => stride.checked_mul(last as usize).and_then(|n| n.checked_add(row)),
            (None, _) => None,
        };
        match needed {
            Some(n) if data.len() >= n => Ok(Self { width, height, stride, data }),
            _ => Err(GoldenDiffError::InvalidView { width, height, stride, len: data.len() }),
        }
    }

    /// A view over tightly packed rows (`stride = width * 4`).
    pub fn tight(width: u32, height: u32, data: &'a [u8]) -> Result<Self, GoldenDiffError> {
        Self::new(width, height, (width as usize).saturating_mul(4), data)
    }

    #[inline]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The `width * 4` pixel bytes of row `y` (`y < height`).
    #[inline]
    pub fn row(&self, y: u32) -> &'a [u8] {
        let start = (y as usize) * self.stride;
        &self.data[start..start + (self.width as usize) * 4]
    }

    /// The pixel at `(x, y)` (`x < width`, `y < height`).
    #[inline]
    pub fn pixel(&self, x: u32, y: u32) -> Rgba8 {
        let at = (y as usize) * self.stride + (x as usize) * 4;
        [self.data[at], self.data[at + 1], self.data[at + 2], self.data[at + 3]]
    }
}

/// Owned, tightly packed straight-alpha `RGBA8` pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl RgbaImage {
    /// A `width x height` image filled with `fill`.
    pub fn new(width: u32, height: u32, fill: Rgba8) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self { width, height, data: fill.repeat(len) }
    }

    /// Takes ownership of tight `RGBA8` bytes (`width * height * 4`).
    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Result<Self, GoldenDiffError> {
        RgbaView::tight(width, height, &data)?;
        Ok(Self { width, height, data })
    }

    #[inline]
    pub fn view(&self) -> RgbaView<'_> {
        RgbaView { width: self.width, height: self.height, stride: self.width as usize * 4, data: &self.data }
    }

    #[inline]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// The pixel at `(x, y)`, or `None` out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Rgba8> {
        (x < self.width && y < self.height).then(|| self.view().pixel(x, y))
    }

    /// Overwrites the pixel at `(x, y)`; out-of-bounds writes are ignored.
    pub fn set_pixel(&mut self, x: u32, y: u32, px: Rgba8) {
        if x < self.width && y < self.height {
            let at = ((y as usize) * (self.width as usize) + x as usize) * 4;
            self.data[at..at + 4].copy_from_slice(&px);
        }
    }

    /// Overwrites every pixel.
    pub fn fill(&mut self, px: Rgba8) {
        self.data.as_chunks_mut::<4>().0.fill(px);
    }

    /// Overwrites `[x0, x1) x [y0, y1)`, clamped to the image.
    pub fn fill_rect(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, px: Rgba8) {
        for y in y0..y1.min(self.height) {
            for x in x0..x1.min(self.width) {
                self.set_pixel(x, y, px);
            }
        }
    }

    /// Resizes to `width x height` (keeping the allocation when the pixel count is unchanged).
    pub(crate) fn reshape(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.data.resize((width as usize).saturating_mul(height as usize).saturating_mul(4), 0);
    }

    #[inline]
    pub(crate) fn put(&mut self, idx: usize, px: Rgba8) {
        self.data[idx * 4..idx * 4 + 4].copy_from_slice(&px);
    }
}
