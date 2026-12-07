//! Byte-budgeted `SlabLru` cache of compiled `skia_safe::RuntimeEffect` programs and pre-reflected
//! uniform slot descriptors for zero-allocation steady-state uniform packing.

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_backend_skia::MemoryPressureLevel;
use nativeview_hash::xxh64;
use nativeview_resources::{MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant};
use nativeview_shader::{
    MAX_SHADER_SOURCE_BYTES, ShaderPreset, ShaderUniformValue, ShaderUniformsView, UniformNameHash,
    color_to_f32, sanitize_f32,
};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use skia_safe::runtime_effect::{RuntimeEffect, uniform::Type as UniformType};

/// Default maximum compiled `RuntimeEffect` entries retained in [`ShaderEffectCache`].
pub const DEFAULT_SHADER_CACHE_MAX_ENTRIES: usize = 128;
/// Default approximate memory budget for [`ShaderEffectCache`] (2 MiB).
pub const DEFAULT_SHADER_CACHE_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Minimum byte budget floor ensuring any valid shader up to [`MAX_SHADER_SOURCE_BYTES`] plus
/// reflected metadata and Skia overhead is always cacheable.
pub const MIN_SHADER_CACHE_MAX_BYTES: usize = MAX_SHADER_SOURCE_BYTES + 8192;
/// Maximum uniform block byte size supported on the zero-allocation stack packing path.
pub const MAX_PACKED_UNIFORM_BYTES: usize = 1024;

const H_RESOLUTION: UniformNameHash = UniformNameHash::of("iResolution");
const H_TIME: UniformNameHash = UniformNameHash::of("iTime");
const H_SCALE: UniformNameHash = UniformNameHash::of("iScale");

/// Cache key identifying one SkSL program + preset default uniform binding set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShaderCacheKey {
    /// 64-bit `xxh64` digest of the SkSL source text.
    pub source_hash: u64,
    /// Discriminant of the [`ShaderPreset`] (`0` for custom shaders).
    pub preset: u8,
}

impl ShaderCacheKey {
    /// Builds a cache key for `(source, preset)`.
    #[inline]
    pub fn new(source: &str, preset: ShaderPreset) -> Self {
        Self {
            source_hash: xxh64(source.as_bytes(), 0),
            preset: preset as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReflectedKind {
    Resolution,
    Time,
    Scale,
    Float,
    Float2,
    Float3,
    Float4,
    Int,
    Other,
}

#[derive(Debug, Clone, Copy)]
struct ReflectedUniform {
    name_hash: UniformNameHash,
    name_start: u32,
    name_len: u16,
    offset: usize,
    size: usize,
    kind: ReflectedKind,
    default_bytes: [u8; 16],
}

#[repr(transparent)]
#[derive(Clone)]
struct SendRuntimeEffect(RuntimeEffect);

// SAFETY: In Skia C++, `SkRuntimeEffect` inherits from `SkRefCnt` (atomic refcounting) and is
// immutable after creation (`MakeForShader`); `makeShader`, `uniforms`, and `uniformSize` are
// `const` thread-safe operations (mirroring `skia-safe`'s own `unsafe_send_sync!` on
// `RuntimeShaderBuilder`, `Uniform`, and `Child`).
unsafe impl Send for SendRuntimeEffect {}
// SAFETY: Same immutable `SkRefCnt` guarantee as `Send` above.
unsafe impl Sync for SendRuntimeEffect {}

/// Compiled Skia [`RuntimeEffect`] plus pre-reflected uniform metadata.
#[derive(Clone)]
pub struct CompiledEffect {
    effect: SendRuntimeEffect,
    source: Arc<str>,
    name_buf: Arc<str>,
    uniform_size: usize,
    slots: Arc<[ReflectedUniform]>,
}

impl CompiledEffect {
    /// Underlying compiled Skia [`RuntimeEffect`].
    #[inline]
    pub fn effect(&self) -> &RuntimeEffect {
        &self.effect.0
    }

    /// Required byte length of the uniform data block for [`RuntimeEffect::make_shader`].
    #[inline]
    pub fn uniform_size(&self) -> usize {
        self.uniform_size
    }

    #[inline]
    fn slot_name(&self, slot: &ReflectedUniform) -> &str {
        let start = slot.name_start as usize;
        let end = start + usize::from(slot.name_len);
        self.name_buf.get(start..end).unwrap_or("")
    }

    /// Packs `iResolution`, `iTime`, `iScale`, and typed `uniforms` (with preset defaults) into
    /// `out` with zero heap allocations and hash-collision-safe exact uniform name matching.
    /// Returns the exact byte length written, or `None` if `out` is too small.
    pub fn pack_uniforms(
        &self,
        width: f32,
        height: f32,
        time_s: f32,
        uniforms: Option<ShaderUniformsView<'_>>,
        out: &mut [u8],
    ) -> Option<usize> {
        let total = self.uniform_size;
        if total > out.len() {
            return None;
        }
        out[..total].fill(0);
        let w = sanitize_f32(width);
        let h = sanitize_f32(height);
        let t = sanitize_f32(time_s);

        for slot in self.slots.iter() {
            let end = slot.offset.checked_add(slot.size)?;
            if end > total {
                continue;
            }
            let dst = &mut out[slot.offset..end];
            let name = self.slot_name(slot);
            match slot.kind {
                ReflectedKind::Resolution if slot.size == 8 => {
                    dst[0..4].copy_from_slice(&w.to_le_bytes());
                    dst[4..8].copy_from_slice(&h.to_le_bytes());
                }
                ReflectedKind::Time if slot.size == 4 => {
                    dst[0..4].copy_from_slice(&t.to_le_bytes());
                }
                ReflectedKind::Scale if slot.size == 4 => {
                    dst[0..4].copy_from_slice(&1.0_f32.to_le_bytes());
                }
                ReflectedKind::Float if slot.size == 4 => {
                    if let Some(ShaderUniformValue::Float(v)) =
                        uniforms.and_then(|u| u.get_by_hash_and_name(slot.name_hash, name))
                    {
                        dst.copy_from_slice(&sanitize_f32(v).to_le_bytes());
                    } else {
                        dst.copy_from_slice(&slot.default_bytes[..4]);
                    }
                }
                ReflectedKind::Float2 if slot.size == 8 => {
                    if let Some(ShaderUniformValue::Vec2([x, y])) =
                        uniforms.and_then(|u| u.get_by_hash_and_name(slot.name_hash, name))
                    {
                        dst[0..4].copy_from_slice(&sanitize_f32(x).to_le_bytes());
                        dst[4..8].copy_from_slice(&sanitize_f32(y).to_le_bytes());
                    } else {
                        dst.copy_from_slice(&slot.default_bytes[..8]);
                    }
                }
                ReflectedKind::Float3 if slot.size == 12 => {
                    if let Some(ShaderUniformValue::Vec3([x, y, z])) =
                        uniforms.and_then(|u| u.get_by_hash_and_name(slot.name_hash, name))
                    {
                        dst[0..4].copy_from_slice(&sanitize_f32(x).to_le_bytes());
                        dst[4..8].copy_from_slice(&sanitize_f32(y).to_le_bytes());
                        dst[8..12].copy_from_slice(&sanitize_f32(z).to_le_bytes());
                    } else {
                        dst.copy_from_slice(&slot.default_bytes[..12]);
                    }
                }
                ReflectedKind::Float4 if slot.size == 16 => {
                    if let Some(val) =
                        uniforms.and_then(|u| u.get_by_hash_and_name(slot.name_hash, name))
                        && let Some([r, g, b, a]) = val.as_rgba_f32()
                    {
                        dst[0..4].copy_from_slice(&sanitize_f32(r).to_le_bytes());
                        dst[4..8].copy_from_slice(&sanitize_f32(g).to_le_bytes());
                        dst[8..12].copy_from_slice(&sanitize_f32(b).to_le_bytes());
                        dst[12..16].copy_from_slice(&sanitize_f32(a).to_le_bytes());
                    } else {
                        dst.copy_from_slice(&slot.default_bytes[..16]);
                    }
                }
                ReflectedKind::Int if slot.size == 4 => {
                    if let Some(ShaderUniformValue::Int(i)) =
                        uniforms.and_then(|u| u.get_by_hash_and_name(slot.name_hash, name))
                    {
                        dst.copy_from_slice(&i.to_le_bytes());
                    } else {
                        dst.copy_from_slice(&slot.default_bytes[..4]);
                    }
                }
                _ => {
                    let copy_len = slot.size.min(slot.default_bytes.len());
                    dst[..copy_len].copy_from_slice(&slot.default_bytes[..copy_len]);
                }
            }
        }
        Some(total)
    }
}

fn encode_default_bytes(val: ShaderUniformValue) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    match val.sanitized() {
        ShaderUniformValue::Float(v) => bytes[0..4].copy_from_slice(&v.to_le_bytes()),
        ShaderUniformValue::Vec2([x, y]) => {
            bytes[0..4].copy_from_slice(&x.to_le_bytes());
            bytes[4..8].copy_from_slice(&y.to_le_bytes());
        }
        ShaderUniformValue::Vec3([x, y, z]) => {
            bytes[0..4].copy_from_slice(&x.to_le_bytes());
            bytes[4..8].copy_from_slice(&y.to_le_bytes());
            bytes[8..12].copy_from_slice(&z.to_le_bytes());
        }
        ShaderUniformValue::Vec4([x, y, z, w]) => {
            bytes[0..4].copy_from_slice(&x.to_le_bytes());
            bytes[4..8].copy_from_slice(&y.to_le_bytes());
            bytes[8..12].copy_from_slice(&z.to_le_bytes());
            bytes[12..16].copy_from_slice(&w.to_le_bytes());
        }
        ShaderUniformValue::Color(c) => {
            let [r, g, b, a] = color_to_f32(c);
            bytes[0..4].copy_from_slice(&r.to_le_bytes());
            bytes[4..8].copy_from_slice(&g.to_le_bytes());
            bytes[8..12].copy_from_slice(&b.to_le_bytes());
            bytes[12..16].copy_from_slice(&a.to_le_bytes());
        }
        ShaderUniformValue::Int(i) => bytes[0..4].copy_from_slice(&i.to_le_bytes()),
    }
    bytes
}

fn compile_effect(source: &str, preset: ShaderPreset) -> Option<CompiledEffect> {
    let effect = RuntimeEffect::make_for_shader(source, None).ok()?;
    let uniform_size = effect.uniform_size();
    if uniform_size > MAX_PACKED_UNIFORM_BYTES || !effect.children().is_empty() {
        return None;
    }
    let defaults = preset.default_uniforms();
    let mut name_buf = String::new();
    let mut slots = Vec::with_capacity(effect.uniforms().len());
    for u in effect.uniforms().iter() {
        let name = u.name();
        let name_start = u32::try_from(name_buf.len()).ok()?;
        let name_len = u16::try_from(name.len()).ok()?;
        name_buf.push_str(name);
        let name_hash = UniformNameHash::of(name);
        let kind = if name_hash == H_RESOLUTION
            && name == "iResolution"
            && u.ty() == UniformType::Float2
        {
            ReflectedKind::Resolution
        } else if name_hash == H_TIME && name == "iTime" && u.ty() == UniformType::Float {
            ReflectedKind::Time
        } else if name_hash == H_SCALE && name == "iScale" && u.ty() == UniformType::Float {
            ReflectedKind::Scale
        } else {
            match u.ty() {
                UniformType::Float => ReflectedKind::Float,
                UniformType::Float2 => ReflectedKind::Float2,
                UniformType::Float3 => ReflectedKind::Float3,
                UniformType::Float4 => ReflectedKind::Float4,
                UniformType::Int => ReflectedKind::Int,
                _ => ReflectedKind::Other,
            }
        };
        let default_bytes = defaults
            .iter()
            .find(|d| d.hash == name_hash && d.name == name)
            .map_or([0u8; 16], |d| encode_default_bytes(d.value));
        slots.push(ReflectedUniform {
            name_hash,
            name_start,
            name_len,
            offset: u.offset(),
            size: u.size_in_bytes(),
            kind,
            default_bytes,
        });
    }

    Some(CompiledEffect {
        effect: SendRuntimeEffect(effect),
        source: Arc::from(source),
        name_buf: Arc::from(name_buf),
        uniform_size,
        slots: Arc::from(slots),
    })
}

#[derive(Clone)]
enum EffectCacheEntry {
    Compiled(CompiledEffect),
    Failed(Arc<str>),
}

impl EffectCacheEntry {
    #[inline]
    fn source(&self) -> &str {
        match self {
            Self::Compiled(c) => c.source.as_ref(),
            Self::Failed(s) => s.as_ref(),
        }
    }
}

struct ShaderCacheInner {
    lru: SlabLru<ShaderCacheKey, EffectCacheEntry, FastBuildHasher>,
    hits: u64,
    misses: u64,
}

/// Thread-safe byte-budgeted O(1) `SlabLru` cache of compiled Skia [`RuntimeEffect`] programs
/// (with negative caching for failed SkSL compilations).
pub struct ShaderEffectCache {
    max_bytes: usize,
    inner: Mutex<ShaderCacheInner>,
}

impl ShaderEffectCache {
    /// Creates an isolated cache bounded by `max_entries` and `max_bytes`.
    ///
    /// `max_bytes` is floored to [`MIN_SHADER_CACHE_MAX_BYTES`] so every valid shader up to
    /// [`MAX_SHADER_SOURCE_BYTES`] is always cacheable.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(MIN_SHADER_CACHE_MAX_BYTES);
        Self {
            max_bytes: bytes,
            inner: Mutex::new(ShaderCacheInner {
                lru: SlabLru::with_initial_capacity_and_hasher(
                    cap,
                    bytes,
                    cap.min(16),
                    FastBuildHasher,
                ),
                hits: 0,
                misses: 0,
            }),
        }
    }

    /// Process-wide shared [`ShaderEffectCache`] registered on [`MemoryPressureHub::global`].
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<Arc<ShaderEffectCache>> = OnceLock::new();
        GLOBAL.get_or_init(|| {
            let cache = Arc::new(Self::new(
                DEFAULT_SHADER_CACHE_MAX_ENTRIES,
                DEFAULT_SHADER_CACHE_MAX_BYTES,
            ));
            MemoryPressureHub::global().register_weak(
                Arc::downgrade(&cache) as std::sync::Weak<dyn MemoryTrimParticipant>,
            );
            cache
        })
    }

    #[inline]
    fn lock(&self) -> std::sync::MutexGuard<'_, ShaderCacheInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Number of currently cached compiled effects.
    pub fn len(&self) -> usize {
        self.lock().lru.len()
    }

    /// Returns `true` when the cache holds zero compiled effects.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Approximate bytes tracked across live cached entries.
    pub fn total_bytes(&self) -> usize {
        self.lock().lru.live_bytes()
    }

    /// Cumulative `(hits, misses)` counters since creation.
    pub fn hit_miss(&self) -> (u64, u64) {
        let inner = self.lock();
        (inner.hits, inner.misses)
    }

    /// Removes all cached effects.
    pub fn clear(&self) {
        self.lock().lru.clear();
    }

    /// Trims cached effects under OS memory pressure (`Moderate` -> 50% byte cap;
    /// `Background` / `Critical` -> full clear).
    pub fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        let mut inner = self.lock();
        let bytes_before = inner.lru.live_bytes();
        let entries_before = inner.lru.len();
        match level {
            MemoryPressureLevel::Moderate => {
                inner.lru.trim_to_bytes(self.max_bytes / 2);
            }
            MemoryPressureLevel::Background | MemoryPressureLevel::Critical => {
                inner.lru.clear();
            }
        }
        MemoryTrimOutcome {
            bytes_freed: bytes_before.saturating_sub(inner.lru.live_bytes()),
            entries_evicted: entries_before.saturating_sub(inner.lru.len()),
        }
    }

    /// Looks up a compiled effect by `(source, preset)`, compiling and inserting on a miss.
    ///
    /// Exact source text is verified on hit so a 64-bit hash collision can never serve another
    /// shader. Failed SkSL compilations are negative-cached so invalid shaders are not recompiled
    /// on every frame.
    pub fn get_or_compile(&self, source: &str, preset: ShaderPreset) -> Option<CompiledEffect> {
        let key = ShaderCacheKey::new(source, preset);
        {
            let mut inner = self.lock();
            if let Some(hit) = inner
                .lru
                .get_mut(&key)
                .filter(|e| e.source() == source)
                .cloned()
            {
                inner.hits += 1;
                return match hit {
                    EffectCacheEntry::Compiled(compiled) => Some(compiled),
                    EffectCacheEntry::Failed(_) => None,
                };
            }
        }
        let compiled = compile_effect(source, preset);
        let mut inner = self.lock();
        inner.misses += 1;
        if let Some(existing) = inner.lru.peek(&key)
            && existing.source() == source
        {
            return match existing {
                EffectCacheEntry::Compiled(c) => Some(c.clone()),
                EffectCacheEntry::Failed(_) => None,
            };
        }
        match compiled {
            Some(compiled) => {
                let approx_bytes = source
                    .len()
                    .saturating_add(compiled.name_buf.len())
                    .saturating_add(
                        compiled.slots.len() * core::mem::size_of::<ReflectedUniform>(),
                    )
                    .saturating_add(4096)
                    .min(self.max_bytes);
                inner
                    .lru
                    .insert(key, EffectCacheEntry::Compiled(compiled.clone()), approx_bytes);
                Some(compiled)
            }
            None => {
                let approx_bytes = source.len().saturating_add(64).min(self.max_bytes);
                inner
                    .lru
                    .insert(key, EffectCacheEntry::Failed(Arc::from(source)), approx_bytes);
                None
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn insert_test_collision(
        &self,
        key: ShaderCacheKey,
        fake_source: &str,
        effect: CompiledEffect,
    ) {
        let mut inner = self.lock();
        inner.lru.insert(
            key,
            EffectCacheEntry::Compiled(CompiledEffect {
                source: Arc::from(fake_source),
                ..effect
            }),
            4096,
        );
    }
}

impl MemoryTrimParticipant for ShaderEffectCache {
    fn name(&self) -> &'static str {
        "shader-effect-cache"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        ShaderEffectCache::trim_memory(self, level)
    }
}
