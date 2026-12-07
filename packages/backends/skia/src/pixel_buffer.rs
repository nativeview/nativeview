//! Contiguous `0x00RRGGBB` pixel image (+ optional alpha) read back from Skia surfaces.

use nativeview_abi::ColorRgba;

/// Contiguous `0x00RRGGBB` pixel buffer suitable for direct blitting into `softbuffer`,
/// with an optional alpha channel (`has_alpha == true` only for offscreen RGBA compositing).
#[derive(Debug, Clone)]
pub struct PixelBuffer {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    alpha: Vec<u8>,
    has_alpha: bool,
}

impl PixelBuffer {
    /// Allocates an opaque `width x height` pixel buffer zero-initialized to black.
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            pixels: vec![0; len],
            alpha: Vec::new(),
            has_alpha: false,
        }
    }

    /// Creates an alpha-tracking transparent RGBA pixel buffer cleared to `(0, 0, 0, 0)`.
    pub fn new_transparent_rgba(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            pixels: vec![0; len],
            alpha: vec![0; len],
            has_alpha: true,
        }
    }

    /// Resizes the backing pixel (and optional alpha) storage to `width x height`.
    pub fn resize(&mut self, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let len = (width as usize).saturating_mul(height as usize);
        self.pixels.resize(len, 0);
        if self.has_alpha {
            self.alpha.resize(len, 0);
        }
    }

    /// Buffer width in pixels.
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Buffer height in pixels.
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Packed `0x00RRGGBB` pixel slice in row-major order.
    #[inline]
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Mutable packed `0x00RRGGBB` pixel slice in row-major order.
    #[inline]
    pub fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }

    /// Returns the per-pixel alpha plane when alpha tracking (`has_alpha()`) is enabled.
    #[inline]
    pub fn alpha(&self) -> Option<&[u8]> {
        self.has_alpha.then_some(self.alpha.as_slice())
    }

    /// Returns a mutable view of the per-pixel alpha plane when alpha tracking is enabled.
    #[inline]
    pub fn alpha_mut(&mut self) -> Option<&mut [u8]> {
        self.has_alpha.then_some(self.alpha.as_mut_slice())
    }

    /// Copies unpremultiplied `RGBA8888` bytes (`width * height * 4`) into this buffer, resizing
    /// if needed and populating the alpha plane whenever [`Self::has_alpha`] is `true`.
    pub fn write_unpremul_rgba8(&mut self, width: u32, height: u32, rgba: &[u8]) {
        self.resize(width, height);
        debug_assert_eq!(rgba.len(), self.pixels.len().saturating_mul(4));
        let (rgba_chunks, _) = rgba.as_chunks::<4>();
        if self.has_alpha {
            for ((px, a), ch) in self
                .pixels
                .iter_mut()
                .zip(self.alpha.iter_mut())
                .zip(rgba_chunks)
            {
                *px = Self::pack_rgb(ch[0], ch[1], ch[2]);
                *a = ch[3];
            }
        } else {
            for (px, ch) in self.pixels.iter_mut().zip(rgba_chunks) {
                *px = Self::pack_rgb(ch[0], ch[1], ch[2]);
            }
        }
    }

    /// Constructs an alpha-tracking `PixelBuffer` from tight unpremultiplied `RGBA8888` bytes.
    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8]) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if rgba.len() != expected {
            return None;
        }
        let mut buf = Self::new_transparent_rgba(width, height);
        buf.write_unpremul_rgba8(width, height, rgba);
        Some(buf)
    }

    /// Tight straight-alpha `RGBA8888` bytes (`width * height * 4`), the inverse of
    /// [`Self::from_rgba8`]; buffers without an alpha plane read as opaque.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let alpha = self.has_alpha.then_some(self.alpha.as_slice());
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for (idx, &px) in self.pixels.iter().enumerate() {
            let (r, g, b) = Self::unpack_rgb(px);
            out.extend_from_slice(&[r, g, b, alpha.map_or(255, |a| a[idx])]);
        }
        out
    }

    /// Returns `true` when this buffer tracks per-pixel alpha (isolated offscreen RGBA surface).
    #[inline]
    pub const fn has_alpha(&self) -> bool {
        self.has_alpha
    }

    /// Packs `(r, g, b)` into a `0x00RRGGBB` word.
    #[inline]
    pub const fn pack_rgb(r: u8, g: u8, b: u8) -> u32 {
        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    }

    /// Unpacks a `0x00RRGGBB` word into `(r, g, b)`.
    #[inline]
    pub const fn unpack_rgb(pixel: u32) -> (u8, u8, u8) {
        (
            ((pixel >> 16) & 0xFF) as u8,
            ((pixel >> 8) & 0xFF) as u8,
            (pixel & 0xFF) as u8,
        )
    }

    /// Fills the entire buffer (and optional alpha plane) with `color`.
    pub fn clear(&mut self, color: ColorRgba) {
        let packed = Self::pack_rgb(color.r, color.g, color.b);
        self.pixels.fill(packed);
        if self.has_alpha {
            self.alpha.fill(color.a);
        }
    }

    /// Overwrites pixels (and alpha, when alpha-tracking is active) inside `[x0, x1) x [y0, y1)`.
    pub fn fill_rect_rgba(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: ColorRgba) {
        let sx0 = x0.clamp(0, self.width as i32) as usize;
        let sx1 = x1.clamp(0, self.width as i32) as usize;
        let sy0 = y0.clamp(0, self.height as i32) as usize;
        let sy1 = y1.clamp(0, self.height as i32) as usize;
        if sx0 >= sx1 || sy0 >= sy1 {
            return;
        }
        let packed = Self::pack_rgb(color.r, color.g, color.b);
        let stride = self.width as usize;
        let has_alpha = self.has_alpha;
        for py in sy0..sy1 {
            let row = py * stride;
            self.pixels[row + sx0..row + sx1].fill(packed);
            if has_alpha {
                self.alpha[row + sx0..row + sx1].fill(color.a);
            }
        }
    }

    /// Returns the `(r, g, b)` channels at `(x, y)`, or `None` if out of bounds.
    #[inline]
    pub fn get_rgb(&self, x: u32, y: u32) -> Option<(u8, u8, u8)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        self.pixels.get(idx).copied().map(Self::unpack_rgb)
    }

    /// Returns the alpha byte at `(x, y)` (`255` for opaque buffers), or `None` if out of bounds.
    #[inline]
    pub fn get_alpha(&self, x: u32, y: u32) -> Option<u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        if !self.has_alpha {
            return Some(255);
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        self.alpha.get(idx).copied()
    }

    /// Sets the pixel at `(x, y)` to `(r, g, b, a)` if in bounds.
    #[inline]
    pub fn set_rgba(&mut self, x: u32, y: u32, r: u8, g: u8, b: u8, a: u8) {
        if x < self.width && y < self.height {
            let idx = (y as usize) * (self.width as usize) + (x as usize);
            self.pixels[idx] = Self::pack_rgb(r, g, b);
            if self.has_alpha {
                self.alpha[idx] = a;
            }
        }
    }
}
