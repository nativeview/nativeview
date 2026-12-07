//! Pluggable, `wasm32`-clean font loading seam ([`FontSource`]), ordered [`FontSourceChain`]
//! (integrated with [`AssetSourceChain`] for URI-based font assets), format sniffing
//! ([`FontFormat`]), and built-in zero-alloc in-memory [`MemoryFontSource`].

use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::asset::{AssetBytes, AssetError, AssetSourceChain};
use crate::chain::{ArcChain, CowList, NamedChainItem};

/// Returns a process-wide shared empty `Arc<str>` (zero heap allocations on steady-state calls).
#[inline]
pub fn empty_arc_str() -> Arc<str> {
    static EMPTY: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::from("")))
}

/// Recognized SFNT / Web font container formats detected from raw header magic bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontFormat {
    /// TrueType outlines (`0x00010000` or `true`).
    TrueType,
    /// OpenType CFF/CFF2 outlines (`OTTO`).
    OpenType,
    /// Web Open Font Format 1.0 (`wOFF`).
    Woff,
    /// Web Open Font Format 2.0 (`wOF2`).
    Woff2,
    /// TrueType / OpenType font collection (`ttcf`).
    Collection,
    /// Unrecognized or truncated header.
    Unknown,
}

impl FontFormat {
    /// Sniffs the font container format from the leading 4 magic bytes.
    #[inline]
    pub const fn sniff(bytes: &[u8]) -> Self {
        if bytes.len() < 4 {
            return Self::Unknown;
        }
        match [bytes[0], bytes[1], bytes[2], bytes[3]] {
            [0x00, 0x01, 0x00, 0x00] | [b't', b'r', b'u', b'e'] => Self::TrueType,
            [b'O', b'T', b'T', b'O'] => Self::OpenType,
            [b'w', b'O', b'F', b'F'] => Self::Woff,
            [b'w', b'O', b'F', b'2'] => Self::Woff2,
            [b't', b't', b'c', b'f'] => Self::Collection,
            _ => Self::Unknown,
        }
    }

    /// Returns `true` for raw SFNT containers directly loadable by native shapers (`fontdb`/Skia).
    #[inline]
    pub const fn is_sfnt(self) -> bool {
        matches!(self, Self::TrueType | Self::OpenType | Self::Collection)
    }
}

/// Borrowed font lookup descriptor passed to [`FontSource::load_font`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FontQuery<'a> {
    /// Requested font family name (e.g. `"Inter"`, `"JetBrains Mono"`).
    pub family: &'a str,
    /// CSS numeric font weight (`100..=900`; `400` = normal, `700` = bold).
    pub weight: u16,
    /// `true` for italic/oblique faces, `false` for upright faces.
    pub italic: bool,
}

impl<'a> FontQuery<'a> {
    /// Creates a regular-weight upright query for `family`.
    #[inline]
    pub const fn new(family: &'a str) -> Self {
        Self {
            family,
            weight: 400,
            italic: false,
        }
    }

    /// Sets the requested numeric CSS font weight (`100..=900`).
    #[must_use]
    #[inline]
    pub const fn with_weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    /// Sets whether an italic/oblique face is requested.
    #[must_use]
    #[inline]
    pub const fn with_italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }
}

/// Zero-cost face index inside a font collection (`0` for single-face `.ttf`/`.otf` files).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceIndex(pub u32);

impl FaceIndex {
    /// Default face index (`0`) for single-face font files.
    pub const ZERO: Self = Self(0);

    /// Returns the raw zero-based face index.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Resolved font face bytes and metadata returned by a [`FontSource`].
///
/// Cloning a shared [`FontFaceData`] (`AssetBytes::Shared`) increments two `Arc` refcounts with
/// zero heap allocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFaceData {
    /// Font family name (e.g. `"Inter"`).
    pub family: Arc<str>,
    /// CSS numeric weight (`100..=900`; `400` = normal, `700` = bold).
    pub weight: u16,
    /// `true` for italic/oblique faces, `false` for upright faces.
    pub italic: bool,
    /// Raw SFNT or WOFF container bytes.
    pub bytes: AssetBytes,
    /// Face index inside a font collection (`0` for single-face `.ttf`/`.otf` files).
    pub face_index: FaceIndex,
}

impl FontFaceData {
    /// Creates a regular single-face descriptor (`weight = 400`, `italic = false`, `face_index = 0`).
    #[inline]
    pub fn new(family: impl Into<Arc<str>>, bytes: impl Into<AssetBytes>) -> Self {
        Self {
            family: family.into(),
            weight: 400,
            italic: false,
            bytes: bytes.into(),
            face_index: FaceIndex::ZERO,
        }
    }

    /// Overrides the numeric CSS font weight.
    #[must_use]
    #[inline]
    pub const fn with_weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    /// Overrides the italic flag.
    #[must_use]
    #[inline]
    pub const fn with_italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }

    /// Overrides the collection [`FaceIndex`].
    #[must_use]
    #[inline]
    pub const fn with_face_index(mut self, face_index: u32) -> Self {
        self.face_index = FaceIndex(face_index);
        self
    }

    /// Sniffs the container format from `self.bytes`.
    #[inline]
    pub fn format(&self) -> FontFormat {
        FontFormat::sniff(&self.bytes)
    }
}

/// Capability-agnostic extension point for loading custom/bundled/system font faces (`@font-face`,
/// bundled `asset://fonts/...`, embedded memory tables, platform font databases, remote caches).
pub trait FontSource: Send + Sync {
    /// Stable source name; registering a source replaces any registered source with the same name.
    fn name(&self) -> &'static str;

    /// Loads a font face matching `query`: `None` when this source does not own `query`,
    /// otherwise `Some(Ok(face))` or `Some(Err(err))`.
    fn load_font(&self, query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>>;

    /// Loads a font face directly from a URI (e.g. `asset://fonts/inter.ttf`, `file://...`).
    /// Defaults to declining (`None`) so [`FontSourceChain::load_uri`] falls back to
    /// [`AssetSourceChain::global`].
    fn load_uri(&self, uri: &str) -> Option<Result<FontFaceData, AssetError>> {
        let _ = uri;
        None
    }
}

/// Ordered, thread-safe chain of [`FontSource`]s. Dispatch iterates a copy-on-write snapshot with
/// no lock held and zero heap allocations; sources may register re-entrantly while called.
pub struct FontSourceChain {
    sources: ArcChain<dyn FontSource>,
}

impl Default for FontSourceChain {
    fn default() -> Self {
        Self::new()
    }
}

impl NamedChainItem for dyn FontSource {
    #[inline]
    fn chain_name(&self) -> &str {
        self.name()
    }
}

impl fmt::Debug for FontSourceChain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontSourceChain")
            .field("len", &self.len())
            .finish()
    }
}

impl FontSourceChain {
    /// Creates an empty [`FontSourceChain`].
    pub fn new() -> Self {
        Self::with_sources([])
    }

    /// A chain holding `sources` in priority order.
    pub fn with_sources(sources: impl IntoIterator<Item = Arc<dyn FontSource>>) -> Self {
        Self {
            sources: ArcChain::new(sources),
        }
    }

    /// The process-wide font source chain.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<FontSourceChain> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    /// Inserts `source` at highest priority, replacing any registered source with the same name.
    pub fn register(&self, source: Arc<dyn FontSource>) {
        self.sources.register_named(source);
    }

    /// Appends `source` at lowest priority, replacing any registered source with the same name.
    pub fn push(&self, source: Arc<dyn FontSource>) {
        self.sources.push_named(source);
    }

    /// Removes every source with `name`; returns `true` if any was removed.
    pub fn unregister(&self, name: &str) -> bool {
        self.sources.unregister_named(name)
    }

    /// Returns the number of registered font sources in this chain.
    #[inline]
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Returns `true` if no font sources are registered in this chain.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns `true` if a source with `name` is currently registered.
    pub fn contains(&self, name: &str) -> bool {
        self.sources.any(|existing| existing.name() == name)
    }

    /// Dispatches `query` through registered [`FontSource`]s in priority order: first `Some(Ok(_))`
    /// wins, else first `Some(Err(_))`, else `None`.
    pub fn load_font(&self, query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>> {
        self.sources.dispatch(|source| source.load_font(query))
    }

    /// Dispatches `uri` through registered [`FontSource`]s, falling back to
    /// [`AssetSourceChain::global`] when no font source handles `uri`.
    pub fn load_uri(&self, uri: &str) -> Option<Result<FontFaceData, AssetError>> {
        self.load_uri_with_assets(uri, AssetSourceChain::global())
    }

    /// Dispatches `uri` through registered [`FontSource`]s, falling back to `assets` whenever no
    /// font source returns `Ok(face)` (preserving the first font-source error if `assets` also
    /// fails or declines).
    pub fn load_uri_with_assets(
        &self,
        uri: &str,
        assets: &AssetSourceChain,
    ) -> Option<Result<FontFaceData, AssetError>> {
        let first_err = match self.sources.dispatch(|source| source.load_uri(uri)) {
            Some(Ok(face)) => return Some(Ok(face)),
            Some(Err(err)) => Some(err),
            None => None,
        };
        match assets.load(uri) {
            Some(Ok(payload)) => Some(Ok(FontFaceData {
                family: empty_arc_str(),
                weight: 400,
                italic: false,
                bytes: payload.bytes,
                face_index: FaceIndex::ZERO,
            })),
            Some(Err(asset_err)) => Some(Err(first_err.unwrap_or(asset_err))),
            None => first_err.map(Err),
        }
    }
}

/// Built-in [`FontSource`] backed by an in-memory copy-on-write snapshot list.
///
/// Storing shared `Arc<[u8]>` bytes makes steady-state [`FontSource::load_font`] and
/// [`FontSource::load_uri`] lookups completely lock-free (one `RwLock::read` + `Arc::clone`) with
/// zero heap allocations.
pub struct MemoryFontSource {
    name: &'static str,
    faces: CowList<FontFaceData>,
    uris: CowList<(Arc<str>, FontFaceData)>,
}

impl Default for MemoryFontSource {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MemoryFontSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryFontSource")
            .field("name", &self.name)
            .field("faces", &self.faces.len())
            .field("uris", &self.uris.len())
            .finish()
    }
}

impl MemoryFontSource {
    /// Default source name (`"memory-font"`).
    pub const DEFAULT_NAME: &'static str = "memory-font";

    /// Creates a new [`MemoryFontSource`] with [`Self::DEFAULT_NAME`].
    pub fn new() -> Self {
        Self::named(Self::DEFAULT_NAME)
    }

    /// Creates a new [`MemoryFontSource`] with an explicit stable `name`.
    pub fn named(name: &'static str) -> Self {
        Self {
            name,
            faces: CowList::new([]),
            uris: CowList::new([]),
        }
    }

    /// Registers (or replaces) a font face matching `(family, weight, italic, face_index)`.
    /// Converts owned bytes into `AssetBytes::Shared` so lookups clone with zero heap allocations.
    pub fn register_face(&self, mut face: FontFaceData) {
        if let AssetBytes::Owned(vec) = face.bytes {
            face.bytes = AssetBytes::Shared(Arc::from(vec));
        }
        self.faces.update(|list| {
            list.retain(|existing| {
                !(existing.family.eq_ignore_ascii_case(&face.family)
                    && existing.weight == face.weight
                    && existing.italic == face.italic
                    && existing.face_index == face.face_index)
            });
            list.push(face);
        });
    }

    /// Registers (or replaces) a font face addressable by `uri`.
    pub fn register_uri(&self, uri: impl Into<Arc<str>>, mut face: FontFaceData) {
        if let AssetBytes::Owned(vec) = face.bytes {
            face.bytes = AssetBytes::Shared(Arc::from(vec));
        }
        let uri: Arc<str> = uri.into();
        self.uris.update(|list| {
            list.retain(|(existing_uri, _)| existing_uri.as_ref() != uri.as_ref());
            list.push((uri, face));
        });
    }

    /// Clears all registered faces and URIs.
    pub fn clear(&self) {
        self.faces.update(Vec::clear);
        self.uris.update(Vec::clear);
    }

    /// Returns the number of registered font faces.
    #[inline]
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }
}

impl FontSource for MemoryFontSource {
    fn name(&self) -> &'static str {
        self.name
    }

    fn load_font(&self, query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>> {
        let family = query.family.trim();
        if family.is_empty() {
            return None;
        }
        let snapshot = self.faces.snapshot();
        let mut best: Option<(u32, usize)> = None;
        for (idx, face) in snapshot.iter().enumerate() {
            if !face.family.eq_ignore_ascii_case(family) {
                continue;
            }
            let style_penalty: u32 = if face.italic == query.italic { 0 } else { 10_000 };
            let weight_dist = u32::from(face.weight.abs_diff(query.weight));
            let score = style_penalty + weight_dist;
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, idx));
            }
        }
        best.map(|(_, idx)| Ok(snapshot[idx].clone()))
    }

    fn load_uri(&self, uri: &str) -> Option<Result<FontFaceData, AssetError>> {
        let snapshot = self.uris.snapshot();
        snapshot
            .iter()
            .find(|(k, _)| k.as_ref() == uri)
            .map(|(_, face)| Ok(face.clone()))
    }
}
