//! Flat-word [`FlatResource`] encoding, ingress validation, and zero-allocation
//! [`ShaderUniformsView`] iteration for [`ShaderUniforms`].

use core::cmp::Ordering;

use nativeview_abi::{ColorRgba, Key64};
use nativeview_hash::xxh64_words;
use nativeview_store::{
    FlatResource, ValidatedWords, read_str_words_unchecked, validate_str_words, write_str_words,
};

use super::{
    MAX_SHADER_UNIFORMS, MAX_UNIFORM_NAME_BYTES, ShaderUniformEntry, ShaderUniformValue,
    ShaderUniforms, TAG_COLOR, TAG_FLOAT, TAG_INT, TAG_VEC2, TAG_VEC3, TAG_VEC4, UniformNameHash,
    is_valid_uniform_name,
};

#[inline]
const fn pack_color(c: ColorRgba) -> u32 {
    u32::from_le_bytes([c.r, c.g, c.b, c.a])
}

#[inline]
const fn unpack_color(word: u32) -> ColorRgba {
    let [r, g, b, a] = word.to_le_bytes();
    ColorRgba::rgba(r, g, b, a)
}

/// Zero-copy borrowed entry yielded by [`ShaderUniformsView::iter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShaderUniformRef<'a> {
    /// Canonical `xxh64(name, 0)` digest.
    pub name_hash: UniformNameHash,
    /// Borrowed uniform identifier directly from the flat resource slab.
    pub name: &'a str,
    /// Decoded uniform value.
    pub value: ShaderUniformValue,
}

impl FlatResource for ShaderUniforms {
    const KIND: Key64 = Key64::of("nv.res.shader_uniforms");
    type View<'a> = ShaderUniformsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.entries.len() > MAX_SHADER_UNIFORMS {
            return false;
        }
        let start = out.len();
        out.push(0); // content_hash_lo placeholder
        out.push(0); // content_hash_hi placeholder
        out.push(self.entries.len() as u32);

        for entry in &self.entries {
            if !is_valid_uniform_name(&entry.name) {
                out.truncate(start);
                return false;
            }
            let hash = UniformNameHash::of(&entry.name);
            let value = entry.value.sanitized();
            out.push(hash.lo());
            out.push(hash.hi());
            out.push(value.tag());
            match value {
                ShaderUniformValue::Float(v) => out.push(v.to_bits()),
                ShaderUniformValue::Vec2([x, y]) => {
                    out.push(x.to_bits());
                    out.push(y.to_bits());
                }
                ShaderUniformValue::Vec3([x, y, z]) => {
                    out.push(x.to_bits());
                    out.push(y.to_bits());
                    out.push(z.to_bits());
                }
                ShaderUniformValue::Vec4([x, y, z, w]) => {
                    out.push(x.to_bits());
                    out.push(y.to_bits());
                    out.push(z.to_bits());
                    out.push(w.to_bits());
                }
                ShaderUniformValue::Color(c) => out.push(pack_color(c)),
                ShaderUniformValue::Int(i) => out.push(i as u32),
            }
            if !write_str_words(out, &entry.name, MAX_UNIFORM_NAME_BYTES) {
                out.truncate(start);
                return false;
            }
        }

        let content_hash = xxh64_words(&out[start + 2..], Self::KIND.0);
        out[start] = content_hash as u32;
        out[start + 1] = (content_hash >> 32) as u32;
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < 3 {
            return false;
        }
        let count = words[2] as usize;
        if count > MAX_SHADER_UNIFORMS {
            return false;
        }
        let mut pos = 3usize;
        let mut prev: Option<(UniformNameHash, &str)> = None;

        for _ in 0..count {
            let Some(&lo) = words.get(pos) else {
                return false;
            };
            let Some(&hi) = words.get(pos + 1) else {
                return false;
            };
            let Some(&tag) = words.get(pos + 2) else {
                return false;
            };
            let hash = UniformNameHash::from_halves(lo, hi);
            pos += 3;

            let val_words = match tag {
                TAG_FLOAT => 1,
                TAG_VEC2 => 2,
                TAG_VEC3 => 3,
                TAG_VEC4 => 4,
                TAG_COLOR | TAG_INT => 1,
                _ => return false,
            };
            let Some(val_slice) = words.get(pos..pos + val_words) else {
                return false;
            };
            if matches!(tag, TAG_FLOAT | TAG_VEC2 | TAG_VEC3 | TAG_VEC4) {
                for &bits in val_slice {
                    if !f32::from_bits(bits).is_finite() || bits == (-0.0_f32).to_bits() {
                        return false;
                    }
                }
            }
            pos += val_words;

            let str_start = pos;
            if !validate_str_words(words, &mut pos, MAX_UNIFORM_NAME_BYTES) {
                return false;
            }
            let mut str_pos = str_start;
            // SAFETY: `validate_str_words` just verified UTF-8 and bounds at `str_start`.
            let Some(name) = (unsafe { read_str_words_unchecked(words, &mut str_pos) }) else {
                return false;
            };
            if !is_valid_uniform_name(name) || UniformNameHash::of(name) != hash {
                return false;
            }
            if let Some((prev_hash, prev_name)) = prev {
                let ord = prev_hash.cmp(&hash).then_with(|| prev_name.cmp(name));
                if ord != Ordering::Less {
                    return false;
                }
            }
            prev = Some((hash, name));
        }

        if pos != words.len() {
            return false;
        }
        let stored_hash = u64::from(words[0]) | (u64::from(words[1]) << 32);
        stored_hash == xxh64_words(&words[2..], Self::KIND.0)
    }

    #[inline]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        ShaderUniformsView(words.as_slice())
    }
}

/// Zero-copy borrowed view over an ingress-validated [`ShaderUniforms`] flat buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderUniformsView<'a>(&'a [u32]);

impl<'a> ShaderUniformsView<'a> {
    /// Underlying flat `u32` word slice.
    #[inline]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Deterministic 64-bit `xxh64` content hash of this uniform buffer.
    #[inline]
    pub const fn content_hash(self) -> u64 {
        if self.0.len() < 2 {
            0
        } else {
            (self.0[0] as u64) | ((self.0[1] as u64) << 32)
        }
    }

    /// Number of uniform entries in this buffer.
    #[inline]
    pub const fn len(self) -> usize {
        if self.0.len() < 3 {
            0
        } else {
            self.0[2] as usize
        }
    }

    /// Returns `true` if the buffer contains zero uniforms.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Zero-allocation iterator over all `(name_hash, name, value)` entries in canonical sorted order.
    #[inline]
    pub const fn iter(self) -> ShaderUniformsIter<'a> {
        ShaderUniformsIter {
            words: self.0,
            pos: 3,
            remaining: self.len(),
        }
    }

    /// Zero-allocation lookup of a uniform by exact name.
    #[inline]
    pub fn get(self, name: &str) -> Option<ShaderUniformValue> {
        self.get_by_hash_and_name(UniformNameHash::of(name), name)
    }

    /// Zero-allocation hash-collision-safe lookup using a precomputed [`UniformNameHash`] and
    /// exact uniform `name`.
    #[inline]
    pub fn get_by_hash_and_name(
        self,
        target: UniformNameHash,
        name: &str,
    ) -> Option<ShaderUniformValue> {
        for entry in self.iter() {
            match entry.name_hash.cmp(&target) {
                Ordering::Less => continue,
                Ordering::Equal if entry.name == name => return Some(entry.value),
                Ordering::Equal => continue,
                Ordering::Greater => return None,
            }
        }
        None
    }

    /// Zero-allocation lookup of a uniform by precomputed [`UniformNameHash`].
    #[inline]
    pub fn get_by_hash(self, hash: UniformNameHash) -> Option<ShaderUniformValue> {
        for entry in self.iter() {
            match entry.name_hash.cmp(&hash) {
                Ordering::Less => continue,
                Ordering::Equal => return Some(entry.value),
                Ordering::Greater => return None,
            }
        }
        None
    }

    /// Returns a scalar float uniform by precomputed hash, or `default` if absent/mismatched.
    #[inline]
    pub fn float_by_hash_or(self, hash: UniformNameHash, default: f32) -> f32 {
        self.get_by_hash(hash)
            .and_then(ShaderUniformValue::as_float)
            .unwrap_or(default)
    }

    /// Returns a `Vec2` uniform by precomputed hash, or `default` if absent/mismatched.
    #[inline]
    pub fn vec2_by_hash_or(self, hash: UniformNameHash, default: [f32; 2]) -> [f32; 2] {
        self.get_by_hash(hash)
            .and_then(ShaderUniformValue::as_vec2)
            .unwrap_or(default)
    }

    /// Returns a color/vec4 uniform as normalized RGBA floats by precomputed hash, or `default`.
    #[inline]
    pub fn rgba_by_hash_or(self, hash: UniformNameHash, default: [f32; 4]) -> [f32; 4] {
        self.get_by_hash(hash)
            .and_then(ShaderUniformValue::as_rgba_f32)
            .unwrap_or(default)
    }

    /// Copies the view into an owned [`ShaderUniforms`] collection.
    pub fn to_owned(self) -> ShaderUniforms {
        let mut entries = Vec::with_capacity(self.len());
        for entry in self.iter() {
            entries.push(ShaderUniformEntry {
                name_hash: entry.name_hash,
                name: entry.name.to_owned(),
                value: entry.value,
            });
        }
        ShaderUniforms { entries }
    }
}

impl<'a> IntoIterator for ShaderUniformsView<'a> {
    type Item = ShaderUniformRef<'a>;
    type IntoIter = ShaderUniformsIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Zero-allocation iterator yielded by [`ShaderUniformsView::iter`].
#[derive(Debug, Clone)]
pub struct ShaderUniformsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for ShaderUniformsIter<'a> {
    type Item = ShaderUniformRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let lo = *self.words.get(self.pos)?;
        let hi = *self.words.get(self.pos + 1)?;
        let tag = *self.words.get(self.pos + 2)?;
        self.pos += 3;

        let value = match tag {
            TAG_FLOAT => {
                let v = f32::from_bits(*self.words.get(self.pos)?);
                self.pos += 1;
                ShaderUniformValue::Float(v)
            }
            TAG_VEC2 => {
                let x = f32::from_bits(*self.words.get(self.pos)?);
                let y = f32::from_bits(*self.words.get(self.pos + 1)?);
                self.pos += 2;
                ShaderUniformValue::Vec2([x, y])
            }
            TAG_VEC3 => {
                let x = f32::from_bits(*self.words.get(self.pos)?);
                let y = f32::from_bits(*self.words.get(self.pos + 1)?);
                let z = f32::from_bits(*self.words.get(self.pos + 2)?);
                self.pos += 3;
                ShaderUniformValue::Vec3([x, y, z])
            }
            TAG_VEC4 => {
                let x = f32::from_bits(*self.words.get(self.pos)?);
                let y = f32::from_bits(*self.words.get(self.pos + 1)?);
                let z = f32::from_bits(*self.words.get(self.pos + 2)?);
                let w = f32::from_bits(*self.words.get(self.pos + 3)?);
                self.pos += 4;
                ShaderUniformValue::Vec4([x, y, z, w])
            }
            TAG_COLOR => {
                let c = unpack_color(*self.words.get(self.pos)?);
                self.pos += 1;
                ShaderUniformValue::Color(c)
            }
            TAG_INT => {
                let i = *self.words.get(self.pos)? as i32;
                self.pos += 1;
                ShaderUniformValue::Int(i)
            }
            _ => return None,
        };

        // SAFETY: `ShaderUniformsView` is only constructed from `ValidatedWords<ShaderUniforms>`,
        // whose `validate` verified every entry's UTF-8 name via `validate_str_words`.
        let name = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        self.remaining -= 1;
        Some(ShaderUniformRef {
            name_hash: UniformNameHash::from_halves(lo, hi),
            name,
            value,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ShaderUniformsIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}
