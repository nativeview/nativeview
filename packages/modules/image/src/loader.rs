//! Image resource pipeline on the [`nativeview_resources`] seams: [`PngResourceDecoder`] and
//! [`ImageDecodeParams`], the [`DataUriAssetSource`] / [`RegisteredBytesAssetSource`] sources, the
//! process-wide image decoder chain ([`image_decoders`]), and per-cache pipelines consulted before
//! the process-wide [`nativeview_resources::AssetSourceChain::global`] and [`image_decoders`].

use std::sync::{Arc, Mutex, OnceLock};

use nativeview_resources::{
    AssetError, AssetPayload, AssetSource, AssetSourceChain, DecodedResource, DecoderChain,
    strip_uri_scheme, trim_uri_ascii, ResourceDecoder, DEFAULT_MAX_ASSET_BYTES,
};
use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};
use nativeview_abi::strip_prefix_ignore_ascii_case;

use crate::cache::state::RegisteredSource;
use crate::cache::data_uri::{decode_base64, parse_media_type};
use crate::cache::{decode_png_scaled, image_src_hash, DecodedImage, ImageDecodeError};

const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// An image [`ResourceDecoder`]: errors stay typed [`ImageDecodeError`]s end to end.
pub type ImageDecoder = dyn ResourceDecoder<DecodedImage, ImageDecodeParams, ImageDecodeError>;

/// An ordered chain of [`ImageDecoder`]s.
pub type ImageDecoderChain = DecoderChain<DecodedImage, ImageDecodeParams, ImageDecodeError>;

/// Parameters passed to [`ResourceDecoder`] implementations decoding [`DecodedImage`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImageDecodeParams {
    /// Target maximum edge in pixels (`None` or `Some(0)` decodes at full natural resolution).
    pub max_edge: Option<u32>,
}

/// Pure-Rust streaming-downscale PNG [`ResourceDecoder`] (the built-in fallback of
/// [`image_decoders`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct PngResourceDecoder;

impl ResourceDecoder<DecodedImage, ImageDecodeParams, ImageDecodeError> for PngResourceDecoder {
    fn name(&self) -> &'static str {
        "png"
    }

    #[inline]
    fn can_decode(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(&PNG_SIG)
    }

    fn decode(&self, bytes: &[u8], params: &ImageDecodeParams) -> Option<Result<DecodedResource<DecodedImage>, ImageDecodeError>> {
        self.can_decode(bytes).then(|| {
            decode_png_scaled(bytes, params.max_edge)
                .map(|img| {
                    let cost = img.byte_len();
                    DecodedResource::new(img, cost)
                })
        })
    }
}

/// The process-wide image decoder chain ([`DecoderChain::global`] for images) with
/// [`PngResourceDecoder`] as its lowest-priority built-in. Codec modules register here (e.g.
/// `nativeview-image-skia` adds JPEG/WebP/GIF).
pub fn image_decoders() -> &'static ImageDecoderChain {
    static CHAIN: OnceLock<&'static ImageDecoderChain> = OnceLock::new();
    CHAIN.get_or_init(|| {
        let chain = DecoderChain::global();
        chain.push(Arc::new(PngResourceDecoder));
        chain
    })
}

/// [`AssetSource`] decoding `data:image/<type>;base64,...` and
/// `data:image/rgba;width=W;height=H;base64,...` URIs. The payload's media type keeps the URI's
/// header verbatim so the raw-RGBA dimensions are parsed once, by the same parser, at decode time.
#[derive(Debug, Clone, Copy)]
pub struct DataUriAssetSource {
    max_bytes: usize,
}

impl Default for DataUriAssetSource {
    fn default() -> Self {
        Self::with_max_bytes(DEFAULT_MAX_ASSET_BYTES)
    }
}

impl DataUriAssetSource {
    /// A source refusing payloads whose decoded size could exceed `max_bytes`.
    pub const fn with_max_bytes(max_bytes: usize) -> Self {
        Self { max_bytes }
    }

    fn load_data(&self, rest: &str) -> Result<AssetPayload, AssetError> {
        let (header, payload) = rest
            .split_once(',')
            .ok_or_else(|| AssetError::InvalidUri("data: URI without ','".into()))?;
        let (meta, base64) = parse_media_type(header);
        if !base64 {
            return Err(AssetError::InvalidUri("data: URI must be base64-encoded".into()));
        }
        if strip_prefix_ignore_ascii_case(meta.mime, "image/").is_none() {
            return Err(AssetError::Unsupported);
        }
        if meta.mime.eq_ignore_ascii_case("image/rgba") && meta.raw_dims().is_none() {
            return Err(AssetError::InvalidUri("data:image/rgba needs width and height".into()));
        }
        let max_decoded = payload.len() / 4 * 3 + 2;
        if max_decoded > self.max_bytes {
            return Err(AssetError::TooLarge { size: max_decoded, limit: self.max_bytes });
        }
        let bytes = decode_base64(payload).map_err(|_| AssetError::InvalidEncoding)?;
        Ok(AssetPayload::with_media_type(bytes, header))
    }
}

impl AssetSource for DataUriAssetSource {
    fn name(&self) -> &'static str {
        "data-uri"
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        strip_uri_scheme(uri, "data:").is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        let rest = strip_uri_scheme(uri, "data:")?;
        Some(self.load_data(rest))
    }
}

/// Bounded table of encoded bytes registered via [`crate::ImageCache::register_png_bytes`].
pub(crate) type RegisteredSources = Arc<Mutex<SlabLru<u64, RegisteredSource, IdentityU64BuildHasher>>>;

/// The registered encoded bytes for an `nv-mem://` `uri`, if any.
pub(crate) fn registered_bytes(sources: &RegisteredSources, uri: &str) -> Option<Arc<[u8]>> {
    if !uri.starts_with("nv-mem://") {
        return None;
    }
    let mut guard = sources.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_mut(&image_src_hash(uri))
        .filter(|r| r.key.as_ref() == uri)
        .map(|r| Arc::clone(&r.bytes))
}

/// [`AssetSource`] serving bytes registered via [`crate::ImageCache::register_png_bytes`]
/// (`nv-mem://...`).
pub struct RegisteredBytesAssetSource {
    sources: RegisteredSources,
}

impl std::fmt::Debug for RegisteredBytesAssetSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegisteredBytesAssetSource").finish()
    }
}

impl RegisteredBytesAssetSource {
    pub(crate) fn new(sources: RegisteredSources) -> Self {
        Self { sources }
    }
}

impl AssetSource for RegisteredBytesAssetSource {
    fn name(&self) -> &'static str {
        "registered-bytes"
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        uri.starts_with("nv-mem://")
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.can_load(uri)
            .then(|| registered_bytes(&self.sources, uri).map(AssetPayload::new).ok_or(AssetError::NotFound))
    }
}

/// The source and decoder chains one image consumer resolves through: its own chains first, then
/// (unless isolated) the process-wide [`AssetSourceChain::global`] and [`image_decoders`].
pub(crate) struct ImagePipeline {
    pub(crate) sources: AssetSourceChain,
    pub(crate) decoders: ImageDecoderChain,
    use_globals: bool,
}

impl ImagePipeline {
    pub(crate) fn with_globals(sources: AssetSourceChain, decoders: ImageDecoderChain) -> Self {
        Self { sources, decoders, use_globals: true }
    }

    pub(crate) fn isolated(sources: AssetSourceChain, decoders: ImageDecoderChain) -> Self {
        Self { sources, decoders, use_globals: false }
    }

    /// `[DataUriAssetSource, FileAssetSource]` plus the globals: the pipeline of the standalone
    /// `decode_image_uri*` functions.
    pub(crate) fn standalone() -> &'static Self {
        static STANDALONE: OnceLock<ImagePipeline> = OnceLock::new();
        STANDALONE.get_or_init(|| Self::with_globals(builtin_sources([]), DecoderChain::new()))
    }

    pub(crate) fn load(&self, uri: &str) -> Result<AssetPayload, ImageDecodeError> {
        let global = || self.use_globals.then(|| AssetSourceChain::global().load(uri)).flatten();
        match first_ok(self.sources.load(uri), global) {
            Some(result) => result.map_err(ImageDecodeError::from),
            None => Err(ImageDecodeError::UnsupportedFormat(format!("no asset source handles '{}'", trim_uri_ascii(uri)))),
        }
    }

    /// Decodes through the chains; a panicking decoder becomes [`ImageDecodeError::DecoderPanicked`]
    /// so the caller's failure backoff applies instead of re-decoding (and panicking) every frame.
    pub(crate) fn decode(&self, bytes: &[u8], max_edge: Option<u32>) -> Result<DecodedImage, ImageDecodeError> {
        let params = ImageDecodeParams { max_edge };
        let dispatch = || {
            let global = || self.use_globals.then(|| image_decoders().decode(bytes, &params)).flatten();
            first_ok(self.decoders.decode(bytes, &params), global)
        };
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(dispatch)) {
            Ok(Some(result)) => result.map(|decoded| decoded.value),
            Ok(None) => Err(ImageDecodeError::UnsupportedFormat("no registered decoder recognizes the payload".into())),
            Err(_) => Err(ImageDecodeError::DecoderPanicked),
        }
    }
}

/// The built-in sources (`extra` first, then `data:` and, natively, `file://`).
pub(crate) fn builtin_sources(extra: impl IntoIterator<Item = Arc<dyn AssetSource>>) -> AssetSourceChain {
    let chain = AssetSourceChain::with_sources(extra);
    chain.push(Arc::new(DataUriAssetSource::default()));
    #[cfg(not(target_arch = "wasm32"))]
    chain.push(Arc::new(nativeview_resources::FileAssetSource::new()));
    chain
}

/// `local` if it succeeded, else `fallback` if that succeeded, else the first error.
fn first_ok<R, E>(local: Option<Result<R, E>>, fallback: impl FnOnce() -> Option<Result<R, E>>) -> Option<Result<R, E>> {
    match local {
        Some(Ok(value)) => Some(Ok(value)),
        Some(Err(err)) => Some(fallback().filter(Result::is_ok).unwrap_or(Err(err))),
        None => fallback(),
    }
}
