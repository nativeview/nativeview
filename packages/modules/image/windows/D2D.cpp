// `nv.image` Windows `PaintComponent` plugin: portable `ImagePaintState` snapshot preparation +
// Direct2D / WIC bitmap decode & cache under `#if defined(_WIN32)`.
#include <nv/image/windows/paint_component.hpp>

#if defined(_WIN32)
#include <nv/assets/file.hpp>
#include <nv/host/ascii.hpp>
#include <nv/host/clock.hpp>
#include <nv/host/urls.hpp>
#include <nv/host/utf16.hpp>
#include <nv/image/cache_guard.hpp>
#include <nv/image/cache_abi.h>
#include <nv/media_fit/placement.hpp>

#include <shlwapi.h>
#include <wincodec.h>
#include <wincrypt.h>
#include <wrl/client.h>

#include <algorithm>
#include <cstdio>
#include <string>
#include <vector>
#endif

namespace nv::image_windows {

#if defined(_WIN32)
namespace {

using host::ascii_starts_with_ci;
using Microsoft::WRL::ComPtr;

/// Decodes a base64 payload slice via native `CryptStringToBinaryA`.
std::vector<uint8_t> decode_base64_bytes(std::string_view b64) {
  if (b64.empty() || b64.size() > 0x7FFFFFFFu) return {};
  DWORD len = 0u;
  if (!::CryptStringToBinaryA(b64.data(), static_cast<DWORD>(b64.size()), CRYPT_STRING_BASE64,
                              nullptr, &len, nullptr, nullptr) ||
      len == 0u) {
    return {};
  }
  std::vector<uint8_t> out(len);
  if (!::CryptStringToBinaryA(b64.data(), static_cast<DWORD>(b64.size()), CRYPT_STRING_BASE64,
                              out.data(), &len, nullptr, nullptr)) {
    return {};
  }
  out.resize(len);
  return out;
}

/// A drive-rooted path `X:\...`: never UNC (`\\host`), NT / device (`\??\`, `\\?\`, `\\.\`), or
/// drive-relative (`X:foo`).
bool drive_path(const std::wstring& p) noexcept {
  return p.size() >= 3u && ::PathGetDriveNumberW(p.c_str()) >= 0 && p[1] == L':' && p[2] == L'\\';
}

/// Local filesystem path of an image URL (`host::local_file_path`; `file:` URLs decoded by
/// `PathCreateFromUrlW`), only ever a local drive path (never UNC / NTLM leak).
std::wstring local_file(std::string_view url) {
  const auto local = host::local_file_path(url);
  if (!local) return {};
  std::wstring path;
  if (ascii_starts_with_ci(url, "file:")) {
    const std::wstring wurl = host::utf8_to_wstring_lossy(url);
    wchar_t buf[MAX_PATH * 4] = {};
    DWORD len = static_cast<DWORD>(std::size(buf));
    if (FAILED(::PathCreateFromUrlW(wurl.c_str(), buf, &len, 0))) return {};
    path.assign(buf, len);
  } else {
    path = host::utf8_to_wstring_lossy(*local);
  }
  if (!host::local_decoded_path(host::wstring_to_utf8_or_empty(path))) return {};
  std::replace(path.begin(), path.end(), L'/', L'\\');
  if (!drive_path(path)) return {};
  wchar_t full[MAX_PATH * 4] = {};
  const DWORD n = ::GetFullPathNameW(path.c_str(), static_cast<DWORD>(std::size(full)), full, nullptr);
  if (n == 0u || n >= std::size(full)) return {};
  const std::wstring resolved(full, n);
  return drive_path(resolved) ? resolved : std::wstring();
}

/// Builds a collision-free tinted cache key using `'\0'` (never valid in URLs) as separator.
std::string make_tinted_cache_key(std::string_view base_key, uint32_t tint) {
  char hex[12];
  const int n = std::snprintf(hex, sizeof(hex), "%08x", tint);
  std::string out;
  out.reserve(base_key.size() + 1u + static_cast<size_t>(std::max(0, n)));
  out.append(base_key);
  out.push_back('\0');
  if (n > 0) out.append(hex, static_cast<size_t>(n));
  return out;
}

}  // namespace

void D2DImageCache::evict_bitmap(uintptr_t handle, void*) noexcept {
  if (handle != 0u) reinterpret_cast<ID2D1Bitmap*>(handle)->Release();
}

void D2DImageCache::clear_bitmaps() noexcept {
  if (bitmap_cache_ != nullptr) {
    nv_image_cache_trim(static_cast<NvImageCache*>(bitmap_cache_), NV_MEMORY_PRESSURE_CRITICAL);
  }
  target_ = nullptr;
}

void D2DImageCache::release() noexcept {
  if (bitmap_cache_ != nullptr) {
    nv_image_cache_destroy(static_cast<NvImageCache*>(bitmap_cache_));
    bitmap_cache_ = nullptr;
  }
  if (wic_ != nullptr) {
    wic_->Release();
    wic_ = nullptr;
  }
  if (com_) {
    ::CoUninitialize();
    com_ = false;
  }
  target_ = nullptr;
}

void D2DImageCache::bind_target(ID2D1RenderTarget* rt) noexcept {
  if (rt == target_) return;
  clear_bitmaps();
  target_ = rt;
}

ID2D1Bitmap* D2DImageCache::bitmap(ID2D1RenderTarget* rt, const nv::image::ImageSource& src,
                                   std::optional<uint32_t> tint) {
  if (src.url.empty() && src.encoded.empty()) return nullptr;
  if (src.is_url() && !tint.has_value()) {
    return bitmap(rt, src, src.url, std::nullopt);
  }
  std::string owned_base;
  std::string_view base_key = src.url;
  if (!src.is_url()) {
    owned_base = nv::image::image_cache_key(src);
    base_key = owned_base;
  }
  if (!tint.has_value()) return bitmap(rt, src, base_key, std::nullopt);
  const std::string tinted_key = make_tinted_cache_key(base_key, *tint);
  return bitmap(rt, src, tinted_key, tint);
}

ID2D1Bitmap* D2DImageCache::bitmap(ID2D1RenderTarget* rt, const nv::image::ImageSource& src,
                                   std::string_view full_cache_key, std::optional<uint32_t> tint) {
  if (rt == nullptr || full_cache_key.empty() || (src.url.empty() && src.encoded.empty())) {
    return nullptr;
  }
  bind_target(rt);
  if (bitmap_cache_ == nullptr) {
    const uint32_t cap = static_cast<uint32_t>(std::max<size_t>(1u, max_entries_));
    bitmap_cache_ = nv_image_cache_create(cap, SIZE_MAX, &D2DImageCache::evict_bitmap, nullptr);
    if (bitmap_cache_ == nullptr) return nullptr;
  }
  auto* c = static_cast<NvImageCache*>(bitmap_cache_);
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(full_cache_key.data());
  const uint64_t now_ms = host::steady_now_ms();
  NvImageLookupResult res{};
  const uint8_t status =
      nv_image_cache_lookup(c, key_ptr, full_cache_key.size(), 0.0f, 0.0f, now_ms, &res);
  if (status == NV_IMAGE_LOOKUP_HIT && res.user_handle != 0u) {
    return reinterpret_cast<ID2D1Bitmap*>(res.user_handle);
  }
  if (status != NV_IMAGE_LOOKUP_MISS) return nullptr;

  nv::image::InFlightCancelGuard cancel_guard(c, key_ptr, full_cache_key.size(), res.bucket,
                                               res.generation);
  ID2D1Bitmap* bmp = decode(rt, src, tint);
  if (bmp == nullptr) {
    cancel_guard.disarm();
    nv_image_cache_fail(c, key_ptr, full_cache_key.size(), res.bucket, res.generation, now_ms);
    return nullptr;
  }
  const D2D1_SIZE_U px = bmp->GetPixelSize();
  const size_t bytes =
      std::max<size_t>(1u, static_cast<size_t>(px.width) * static_cast<size_t>(px.height) * 4u);
  const uint8_t ok = nv_image_cache_deliver(
      c, key_ptr, full_cache_key.size(), res.bucket, res.generation, px.width, px.height, bytes,
      reinterpret_cast<uintptr_t>(bmp), now_ms);
  cancel_guard.disarm();
  if (ok != 0u) return bmp;
  bmp->Release();
  return nullptr;
}

ID2D1Bitmap* D2DImageCache::decode(ID2D1RenderTarget* rt, const nv::image::ImageSource& src,
                                   std::optional<uint32_t> tint) {
  if (wic_ == nullptr) {
    if (!com_) com_ = SUCCEEDED(::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED));
    if (FAILED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER,
                                  IID_PPV_ARGS(&wic_)))) {
      wic_ = nullptr;
      return nullptr;
    }
  }
  std::vector<uint8_t> url_bytes;
  std::span<const uint8_t> memory = src.encoded;
  std::wstring path;
  if (src.is_url()) {
    // `asset://<rel>`: `<exe dir>/assets` under the shared nativeview-assets policy.
    if (auto asset = nv::assets::read(src.url); asset.status != NV_ASSET_NOT_HANDLED) {
      if (!asset.ok()) return nullptr;
      url_bytes = std::move(asset.bytes);
      memory = url_bytes;
    } else if (const auto b64 = nv::image::extract_base64_data_uri(src.url)) {
      url_bytes = decode_base64_bytes(*b64);
      memory = url_bytes;
    } else {
      path = local_file(src.url);
    }
    if (memory.empty() && path.empty()) return nullptr;
  }
  ComPtr<IWICBitmapDecoder> decoder;
  ComPtr<IWICStream> stream;
  HRESULT hr = E_FAIL;
  if (!path.empty()) {
    hr = wic_->CreateDecoderFromFilename(path.c_str(), nullptr, GENERIC_READ,
                                         WICDecodeMetadataCacheOnLoad, &decoder);
  } else if (!memory.empty() && memory.size() <= 0xFFFFFFFFu) {
    hr = wic_->CreateStream(&stream);
    if (SUCCEEDED(hr)) {
      hr = stream->InitializeFromMemory(const_cast<BYTE*>(memory.data()),
                                        static_cast<DWORD>(memory.size()));
    }
    if (SUCCEEDED(hr)) {
      hr = wic_->CreateDecoderFromStream(stream.Get(), nullptr, WICDecodeMetadataCacheOnLoad,
                                         &decoder);
    }
  }
  ComPtr<IWICBitmapFrameDecode> frame;
  ComPtr<IWICFormatConverter> converter;
  ComPtr<ID2D1Bitmap> bitmap;
  if (SUCCEEDED(hr)) hr = decoder->GetFrame(0u, &frame);
  if (SUCCEEDED(hr)) hr = wic_->CreateFormatConverter(&converter);
  if (SUCCEEDED(hr)) {
    hr = converter->Initialize(frame.Get(), GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
                               nullptr, 0.0, WICBitmapPaletteTypeCustom);
  }
  if (SUCCEEDED(hr)) {
    if (!tint.has_value()) {
      hr = rt->CreateBitmapFromWicBitmap(converter.Get(), nullptr, &bitmap);
    } else {
      UINT w = 0u, h = 0u;
      hr = converter->GetSize(&w, &h);
      if (SUCCEEDED(hr) && w > 0u && h > 0u &&
          static_cast<uint64_t>(w) * static_cast<uint64_t>(h) <= 64u * 1024u * 1024u) {
        const UINT stride = w * 4u;
        std::vector<uint8_t> px(static_cast<size_t>(stride) * static_cast<size_t>(h));
        hr = converter->CopyPixels(nullptr, stride, static_cast<UINT>(px.size()), px.data());
        if (SUCCEEDED(hr)) {
          const uint32_t tr = *tint & 0xFFu;
          const uint32_t tg = (*tint >> 8u) & 0xFFu;
          const uint32_t tb = (*tint >> 16u) & 0xFFu;
          const uint32_t ta = (*tint >> 24u) & 0xFFu;
          for (size_t i = 0u; i + 3u < px.size(); i += 4u) {
            const uint32_t a = (static_cast<uint32_t>(px[i + 3u]) * ta + 127u) / 255u;
            px[i + 0u] = static_cast<uint8_t>((tb * a + 127u) / 255u);
            px[i + 1u] = static_cast<uint8_t>((tg * a + 127u) / 255u);
            px[i + 2u] = static_cast<uint8_t>((tr * a + 127u) / 255u);
            px[i + 3u] = static_cast<uint8_t>(a);
          }
          const D2D1_BITMAP_PROPERTIES props = D2D1::BitmapProperties(
              D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
          hr = rt->CreateBitmap(D2D1::SizeU(w, h), px.data(), stride, &props, &bitmap);
        }
      } else {
        hr = E_FAIL;
      }
    }
  }
  return SUCCEEDED(hr) ? bitmap.Detach() : nullptr;
}

void WinImagePaintComponent::on_drop(void* ctx, uint32_t node_id) noexcept {
  static_cast<WinImagePaintComponent*>(ctx)->tinted_keys_.erase(node_id);
}

void WinImagePaintComponent::on_update(void* ctx, uint32_t node_id,
                                       const nv::image::ImagePaintState::Entry& entry,
                                       nv::image::ChangeFlags changes) {
  auto* self = static_cast<WinImagePaintComponent*>(ctx);
  if (!entry.tint.has_value() || entry.empty()) {
    self->tinted_keys_.erase(node_id);
    return;
  }
  if (nv::image::has_change(changes,
                             nv::image::ChangeFlags::Source | nv::image::ChangeFlags::Tint) ||
      !self->tinted_keys_.contains(node_id)) {
    self->tinted_keys_[node_id] = make_tinted_cache_key(entry.cache_key_view(), *entry.tint);
  }
}
#endif

void WinImagePaintComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                           const host::TableReader& table,
                                           std::span<const uint32_t> dirty_owners,
                                           std::span<const uint32_t> detached_owners,
                                           std::span<const uint32_t> resource_dirty_owners,
                                           host::ResourceBinder& binder,
                                           host::ResourceLookup resources,
                                           host::PaintInvalidator invalidator, bool full) {
#if defined(_WIN32)
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, invalidator, full, &WinImagePaintComponent::on_drop, this,
                       &WinImagePaintComponent::on_update, this);
#else
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, invalidator, full);
#endif
}

bool WinImagePaintComponent::paint(nv::win::WinPaintContext& ctx, uint32_t node_id,
                                   const NvLayoutRect& content_rect) {
#if defined(_WIN32)
  if (ctx.rt == nullptr) return false;
  const auto* entry = state_.find(node_id);
  if (entry == nullptr || entry->empty()) return false;
  std::string_view key = entry->cache_key_view();
  if (entry->tint.has_value()) {
    const auto it = tinted_keys_.find(node_id);
    if (it == tinted_keys_.end()) return false;
    key = it->second;
  }
  ID2D1Bitmap* bmp = cache_.bitmap(ctx.resource_target(), entry->source_view(), key, entry->tint);
  if (bmp == nullptr) return false;
  const D2D1_SIZE_U px = bmp->GetPixelSize();
  const D2D1_SIZE_F dip = bmp->GetSize();
  const auto placed = nv::media_fit::compute_placement(
      content_rect.x, content_rect.y, content_rect.width, content_rect.height,
      static_cast<float>(px.width), static_cast<float>(px.height), entry->framing);
  if (!placed) return false;
  const float sx = px.width > 0u ? dip.width / static_cast<float>(px.width) : 1.0f;
  const float sy = px.height > 0u ? dip.height / static_cast<float>(px.height) : 1.0f;
  const D2D1_RECT_F src = D2D1::RectF(placed->src_x * sx, placed->src_y * sy,
                                      (placed->src_x + placed->src_w) * sx,
                                      (placed->src_y + placed->src_h) * sy);
  const D2D1_RECT_F dst = D2D1::RectF(placed->dst_x, placed->dst_y,
                                      placed->dst_x + placed->dst_w,
                                      placed->dst_y + placed->dst_h);
  const D2D1_BITMAP_INTERPOLATION_MODE mode =
      entry->sampling == NV_IMAGE_SAMPLING_NEAREST ? D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
                                                    : D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
  ctx.rt->DrawBitmap(bmp, dst, 1.0f, mode, &src);
  return true;
#else
  (void)ctx;
  (void)node_id;
  (void)content_rect;
  return false;
#endif
}

void WinImagePaintComponent::clear() noexcept {
#if defined(_WIN32)
  tinted_keys_.clear();
  cache_.release();
#endif
  state_.clear();
}

#if defined(_WIN32)
void D2DImageCache::trim_memory(NvMemoryPressureLevel level) noexcept {
  if (bitmap_cache_ != nullptr) {
    (void)nv_image_cache_trim(static_cast<NvImageCache*>(bitmap_cache_), static_cast<uint8_t>(level));
  }
}
#endif

void WinImagePaintComponent::prune_resources() noexcept {
#if defined(_WIN32)
  cache_.clear_bitmaps();
#endif
}

void WinImagePaintComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept {
#if defined(_WIN32)
  cache_.trim_memory(level);
#else
  (void)level;
#endif
}

std::unique_ptr<nv::win::WinPaintComponent> make_image_paint_component() {
  return std::make_unique<WinImagePaintComponent>();
}

}  // namespace nv::image_windows
