// `nv.gpu_surface` Windows `WinPaintComponent`: D3D11/D2D1 shared-handle import + CPU fallback.
#include <nv/gpu_canvas/windows/component.hpp>

#include <nv/media_fit/placement.hpp>

#include <algorithm>
#include <cmath>
#include <cstring>

#if defined(_WIN32)
#include <dxgi1_2.h>
#endif

namespace nv::gpu_canvas::windows {

namespace {

using nv::gpu_canvas::CpuPixelView;
using nv::gpu_canvas::FrameKind;
using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::GpuBackingMask;
using nv::gpu_canvas::OwnedFrame;
using nv::hybrid::GpuSurfacePixelFormat;

#if defined(_WIN32)
using Microsoft::WRL::ComPtr;

bool is_device_removed_hr(HRESULT hr) noexcept {
  return hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET ||
         hr == DXGI_ERROR_DEVICE_HUNG || hr == DXGI_ERROR_DRIVER_INTERNAL_ERROR;
}

bool is_supported_4bpp_dxgi_format(DXGI_FORMAT fmt, bool* out_is_rgba) noexcept {
  switch (fmt) {
    case DXGI_FORMAT_B8G8R8A8_UNORM:
    case DXGI_FORMAT_B8G8R8A8_UNORM_SRGB:
      if (out_is_rgba != nullptr) *out_is_rgba = false;
      return true;
    case DXGI_FORMAT_R8G8B8A8_UNORM:
    case DXGI_FORMAT_R8G8B8A8_UNORM_SRGB:
      if (out_is_rgba != nullptr) *out_is_rgba = true;
      return true;
    default:
      return false;
  }
}

/// Converts straight RGBA8/BGRA8 pixels into tight premultiplied BGRA8 for Direct2D.
void convert_to_pbgra(const CpuPixelView& view, std::vector<uint8_t>& dst) {
  const uint32_t w = view.width();
  const uint32_t h = view.height();
  const size_t tight_row = static_cast<size_t>(w) * 4u;
  dst.resize(tight_row * static_cast<size_t>(h));
  const bool is_bgra = (view.pixel_format() == GpuSurfacePixelFormat::Bgra8);
  for (uint32_t y = 0u; y < h; ++y) {
    const uint8_t* src_row = view.data() + static_cast<size_t>(y) * view.stride_bytes();
    uint8_t* out_row = dst.data() + static_cast<size_t>(y) * tight_row;
    for (uint32_t x = 0u; x < w; ++x) {
      const size_t o = static_cast<size_t>(x) * 4u;
      const uint32_t a = src_row[o + 3u];
      const uint32_t r = is_bgra ? src_row[o + 2u] : src_row[o + 0u];
      const uint32_t g = src_row[o + 1u];
      const uint32_t b = is_bgra ? src_row[o + 0u] : src_row[o + 2u];
      out_row[o + 0u] = static_cast<uint8_t>((b * a + 127u) / 255u);
      out_row[o + 1u] = static_cast<uint8_t>((g * a + 127u) / 255u);
      out_row[o + 2u] = static_cast<uint8_t>((r * a + 127u) / 255u);
      out_row[o + 3u] = static_cast<uint8_t>(a);
    }
  }
}

/// Swizzles strided RGBA8 bytes to tight BGRA8 for D2D1 targets that require B8G8R8A8_UNORM.
void swizzle_rgba_to_bgra(const uint8_t* src,
                          uint32_t width,
                          uint32_t height,
                          UINT row_pitch,
                          std::vector<uint8_t>& dst) {
  const size_t tight_row = static_cast<size_t>(width) * 4u;
  dst.resize(tight_row * static_cast<size_t>(height));
  for (uint32_t y = 0u; y < height; ++y) {
    const uint8_t* srow = src + static_cast<size_t>(y) * static_cast<size_t>(row_pitch);
    uint8_t* drow = dst.data() + static_cast<size_t>(y) * tight_row;
    for (uint32_t x = 0u; x < width; ++x) {
      const size_t o = static_cast<size_t>(x) * 4u;
      drow[o + 0u] = srow[o + 2u];
      drow[o + 1u] = srow[o + 1u];
      drow[o + 2u] = srow[o + 0u];
      drow[o + 3u] = srow[o + 3u];
    }
  }
}
#endif

}  // namespace

GpuBackingMask windows_supported_backings() noexcept {
#if defined(_WIN32)
  return GpuBackingMask::D3d11SharedHandle | GpuBackingMask::Cpu;
#else
  return GpuBackingMask::Cpu;
#endif
}

WinGpuSurfacePaintComponent::WinGpuSurfacePaintComponent(FrameStore* store)
    : store_([store]() {
        FrameStore* resolved = (store != nullptr) ? store : &FrameStore::shared();
        resolved->set_supported_backings(windows_supported_backings());
        return resolved->weak_ref();
      }()),
      bridge_(std::make_shared<ObserverBridge>()) {
  std::weak_ptr<ObserverBridge> weak_bridge = bridge_;
  observer_id_ = store_.add_observer([weak_bridge](uint32_t surface_id) {
    if (surface_id == 0u) return;
    const auto strong = weak_bridge.lock();
    if (!strong || !strong->alive.load(std::memory_order_acquire)) return;
    std::function<void(uint32_t)> cb;
    {
      std::lock_guard<std::mutex> lock(strong->mutex);
      if (!strong->alive.load(std::memory_order_acquire)) return;
      strong->dirty_surfaces.insert(surface_id);
      strong->has_dirty.store(true, std::memory_order_release);
      cb = strong->on_dirty;
    }
    if (cb) {
      cb(surface_id);
    }
  });
}

WinGpuSurfacePaintComponent::~WinGpuSurfacePaintComponent() {
  if (bridge_) {
    bridge_->alive.store(false, std::memory_order_release);
    std::function<void(uint32_t)> old_cb;
    {
      std::lock_guard<std::mutex> lock(bridge_->mutex);
      bridge_->dirty_surfaces.clear();
      bridge_->has_dirty.store(false, std::memory_order_release);
      old_cb.swap(bridge_->on_dirty);
    }
  }
  if (observer_id_ != 0u) {
    store_.remove_observer(observer_id_);
    observer_id_ = 0u;
  }
  clear();
}

void WinGpuSurfacePaintComponent::set_on_surface_dirty(std::function<void(uint32_t)> callback) {
  if (!bridge_) return;
  std::function<void(uint32_t)> old_cb;
  {
    std::lock_guard<std::mutex> lock(bridge_->mutex);
    old_cb = std::move(bridge_->on_dirty);
    bridge_->on_dirty = std::move(callback);
  }
}

bool WinGpuSurfacePaintComponent::has_live_paint() const noexcept {
  return !entries_.empty() || (bridge_ && bridge_->has_dirty.load(std::memory_order_acquire));
}

void WinGpuSurfacePaintComponent::invalidate_live_nodes(
    host::PaintInvalidator invalidator) noexcept {
  if (!bridge_ || !bridge_->has_dirty.load(std::memory_order_acquire)) return;
  std::unordered_set<uint32_t> dirty;
  try {
    {
      std::lock_guard<std::mutex> lock(bridge_->mutex);
      dirty.swap(bridge_->dirty_surfaces);
      bridge_->has_dirty.store(false, std::memory_order_release);
    }
    for (const uint32_t sid : dirty) {
      const auto latest = store_.latest(sid);
      const uint64_t latest_uid = latest ? latest->uid() : 0u;
      for (const auto& [nid, entry] : entries_) {
        if (entry.surface_id != sid) continue;
#if defined(_WIN32)
        if (const auto bit = bitmaps_.find(nid); bit != bitmaps_.end()) {
          if (!latest || bit->second.frame_uid != latest_uid) {
            bitmaps_.erase(bit);
          }
        }
#else
        (void)latest_uid;
#endif
        invalidator.invalidate(nid);
      }
    }
  } catch (...) {
  }
}

void WinGpuSurfacePaintComponent::prepare_batch(const host::SceneReader& scene,
                                                const host::SceneTables&,
                                                const host::TableReader& table,
                                                std::span<const uint32_t> dirty_owners,
                                                std::span<const uint32_t> detached_owners,
                                                std::span<const uint32_t>,
                                                host::ResourceBinder&,
                                                host::ResourceLookup,
                                                host::PaintInvalidator invalidator,
                                                bool full) {
  if (full) {
    entries_.clear();
#if defined(_WIN32)
    bitmaps_.clear();
#endif
    for (uint32_t r = 0u, n = table.row_count(); r < n; ++r) {
      const auto owner_id = table.owner(r);
      if (!owner_id) continue;
      const uint32_t nid = *owner_id;
      const uint32_t idx = host::node_index(nid);
      if (!scene.is_live(idx) || scene.node_id(idx) != nid) continue;
      entries_[nid] = NodeEntry{
          table.bits(r, NV_TABLE_GPU_SURFACE_SURFACE_ID).value_or(0u),
          table.bits(r, NV_TABLE_GPU_SURFACE_FRAME_REV).value_or(0u),
      };
      invalidator.invalidate(nid);
    }
    return;
  }

  for (const uint32_t nid : detached_owners) {
    if (entries_.erase(nid) > 0u) {
#if defined(_WIN32)
      bitmaps_.erase(nid);
#endif
      invalidator.invalidate(nid);
    }
  }
  for (const uint32_t nid : dirty_owners) {
    const uint32_t idx = host::node_index(nid);
    const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx)
                                                                        : std::nullopt;
    if (!row) {
      if (entries_.erase(nid) > 0u) {
#if defined(_WIN32)
        bitmaps_.erase(nid);
#endif
        invalidator.invalidate(nid);
      }
      continue;
    }
    const NodeEntry next{
        table.bits(*row, NV_TABLE_GPU_SURFACE_SURFACE_ID).value_or(0u),
        table.bits(*row, NV_TABLE_GPU_SURFACE_FRAME_REV).value_or(0u),
    };
    const auto it = entries_.find(nid);
    if (it == entries_.end() || it->second.surface_id != next.surface_id ||
        it->second.frame_rev != next.frame_rev) {
      entries_[nid] = next;
#if defined(_WIN32)
      bitmaps_.erase(nid);
#endif
      invalidator.invalidate(nid);
    }
  }
}

#if defined(_WIN32)
void WinGpuSurfacePaintComponent::reset_d3d11_device() noexcept {
  d3d11_context_.Reset();
  d3d11_device_.Reset();
}

bool WinGpuSurfacePaintComponent::ensure_d3d11_device() noexcept {
  if (d3d11_device_ && d3d11_context_) {
    if (d3d11_device_->GetDeviceRemovedReason() == S_OK) {
      return true;
    }
    reset_d3d11_device();
  }
  ComPtr<ID3D11Device> dev;
  ComPtr<ID3D11DeviceContext> ctx;
  const D3D_FEATURE_LEVEL levels[] = {
      D3D_FEATURE_LEVEL_11_1,
      D3D_FEATURE_LEVEL_11_0,
  };
  const UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
  HRESULT hr = ::D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, flags, levels, 2u,
                                   D3D11_SDK_VERSION, &dev, nullptr, &ctx);
  if (FAILED(hr)) {
    hr = ::D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, flags, levels, 2u,
                             D3D11_SDK_VERSION, &dev, nullptr, &ctx);
  }
  if (FAILED(hr) || !dev || !ctx) return false;
  ComPtr<ID3D11Device1> dev1;
  if (FAILED(dev.As(&dev1)) || !dev1) return false;
  d3d11_device_ = std::move(dev1);
  d3d11_context_ = std::move(ctx);
  return true;
}

ComPtr<ID2D1Bitmap> WinGpuSurfacePaintComponent::upload_cpu_bitmap(
    ID2D1RenderTarget* rt, const CpuPixelView& view) {
  if (rt == nullptr || !view.valid()) return nullptr;
  convert_to_pbgra(view, scratch_pbgra_);
  const D2D1_BITMAP_PROPERTIES props = D2D1::BitmapProperties(
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
  ComPtr<ID2D1Bitmap> bmp;
  const UINT32 pitch = view.width() * 4u;
  if (FAILED(rt->CreateBitmap(D2D1::SizeU(view.width(), view.height()), scratch_pbgra_.data(),
                              pitch, &props, &bmp))) {
    return nullptr;
  }
  return bmp;
}

ComPtr<ID2D1Bitmap> WinGpuSurfacePaintComponent::import_shared_handle_bitmap(
    nv::win::WinPaintContext& ctx, const OwnedFrame& frame) {
  if (frame.win_shared_handle() == nullptr || !ensure_d3d11_device()) return nullptr;

  ComPtr<ID3D11Texture2D> shared_tex;
  HRESULT hr = d3d11_device_->OpenSharedResource1(static_cast<HANDLE>(frame.win_shared_handle()),
                                                  IID_PPV_ARGS(&shared_tex));
  if (is_device_removed_hr(hr)) {
    reset_d3d11_device();
    if (!ensure_d3d11_device()) return nullptr;
    hr = d3d11_device_->OpenSharedResource1(static_cast<HANDLE>(frame.win_shared_handle()),
                                            IID_PPV_ARGS(&shared_tex));
  }
  if (FAILED(hr) || !shared_tex) return nullptr;

  D3D11_TEXTURE2D_DESC desc{};
  shared_tex->GetDesc(&desc);
  bool is_rgba = false;
  if (desc.Width == 0u || desc.Height == 0u || desc.SampleDesc.Count > 1u ||
      !is_supported_4bpp_dxgi_format(desc.Format, &is_rgba)) {
    return nullptr;
  }

  // Fast zero-copy path when `ctx.dc` shares the same DXGI device as `shared_tex`.
  if (ctx.dc != nullptr) {
    ComPtr<IDXGISurface> dxgi_surf;
    if (SUCCEEDED(shared_tex.As(&dxgi_surf)) && dxgi_surf) {
      const DXGI_FORMAT d2d_fmt =
          is_rgba ? DXGI_FORMAT_R8G8B8A8_UNORM : DXGI_FORMAT_B8G8R8A8_UNORM;
      const D2D1_BITMAP_PROPERTIES1 props = D2D1::BitmapProperties1(
          D2D1_BITMAP_OPTIONS_NONE, D2D1::PixelFormat(d2d_fmt, D2D1_ALPHA_MODE_PREMULTIPLIED));
      ComPtr<ID2D1Bitmap1> d2d_bmp1;
      if (SUCCEEDED(ctx.dc->CreateBitmapFromDxgiSurface(dxgi_surf.Get(), &props, &d2d_bmp1)) &&
          d2d_bmp1) {
        ComPtr<ID2D1Bitmap> base;
        if (SUCCEEDED(d2d_bmp1.As(&base))) return base;
      }
    }
  }

  // Cross-device fallback: GPU->staging copy on our D3D11 device -> upload to `ctx.rt`.
  D3D11_TEXTURE2D_DESC stage_desc = desc;
  stage_desc.ArraySize = 1u;
  stage_desc.MipLevels = 1u;
  stage_desc.BindFlags = 0u;
  stage_desc.MiscFlags = 0u;
  stage_desc.Usage = D3D11_USAGE_STAGING;
  stage_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
  ComPtr<ID3D11Texture2D> staging;
  hr = d3d11_device_->CreateTexture2D(&stage_desc, nullptr, &staging);
  if (FAILED(hr) || !staging) {
    if (is_device_removed_hr(hr)) reset_d3d11_device();
    return nullptr;
  }
  d3d11_context_->CopySubresourceRegion(staging.Get(), 0u, 0u, 0u, 0u, shared_tex.Get(), 0u,
                                        nullptr);
  D3D11_MAPPED_SUBRESOURCE mapped{};
  hr = d3d11_context_->Map(staging.Get(), 0u, D3D11_MAP_READ, 0u, &mapped);
  if (FAILED(hr)) {
    if (is_device_removed_hr(hr)) reset_d3d11_device();
    return nullptr;
  }
  const D2D1_BITMAP_PROPERTIES props = D2D1::BitmapProperties(
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
  ComPtr<ID2D1Bitmap> bmp;
  if (mapped.pData != nullptr &&
      static_cast<uint64_t>(mapped.RowPitch) >= static_cast<uint64_t>(desc.Width) * 4u) {
    if (is_rgba) {
      swizzle_rgba_to_bgra(static_cast<const uint8_t*>(mapped.pData), desc.Width, desc.Height,
                           mapped.RowPitch, scratch_pbgra_);
      (void)ctx.rt->CreateBitmap(D2D1::SizeU(desc.Width, desc.Height), scratch_pbgra_.data(),
                                 desc.Width * 4u, &props, &bmp);
    } else {
      (void)ctx.rt->CreateBitmap(D2D1::SizeU(desc.Width, desc.Height), mapped.pData,
                                 mapped.RowPitch, &props, &bmp);
    }
  }
  d3d11_context_->Unmap(staging.Get(), 0u);
  return bmp;
}

ID2D1Bitmap* WinGpuSurfacePaintComponent::resolve_bitmap(
    nv::win::WinPaintContext& ctx, uint32_t node_id, const std::shared_ptr<const OwnedFrame>& frame) {
  if (ctx.rt == nullptr || !frame) return nullptr;
  if (bound_rt_ != ctx.rt) {
    prune_resources();
    bound_rt_ = ctx.rt;
  }
  const uint64_t uid = frame->uid();
  if (const auto it = bitmaps_.find(node_id);
      it != bitmaps_.end() && it->second.frame_uid == uid && it->second.bitmap) {
    return it->second.bitmap.Get();
  }

  ComPtr<ID2D1Bitmap> bmp;
  if (frame->kind() == FrameKind::D3d11SharedHandle) {
    bmp = import_shared_handle_bitmap(ctx, *frame);
  }
  if (!bmp) {
    const CpuPixelView view = frame->map_cpu_readonly();
    if (view.valid()) {
      bmp = upload_cpu_bitmap(ctx.rt, view);
    }
  }
  if (!bmp) return nullptr;
  ID2D1Bitmap* raw = bmp.Get();
  bitmaps_[node_id] = CachedBitmap{uid, std::move(bmp)};
  return raw;
}
#endif

bool WinGpuSurfacePaintComponent::paint(nv::win::WinPaintContext& ctx,
                                        uint32_t node_id,
                                        const NvLayoutRect& content_rect) {
#if defined(_WIN32)
  if (ctx.rt == nullptr || store_.expired()) return false;
  if (!std::isfinite(content_rect.x) || !std::isfinite(content_rect.y) ||
      !std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) ||
      content_rect.width <= 0.0f || content_rect.height <= 0.0f) {
    return false;
  }
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.surface_id == 0u) return false;
  const auto frame = store_.latest(it->second.surface_id);
  if (!frame) {
    bitmaps_.erase(node_id);
    return false;
  }

  ID2D1Bitmap* bmp = resolve_bitmap(ctx, node_id, frame);
  if (bmp == nullptr) return false;

  const D2D1_SIZE_U px = bmp->GetPixelSize();
  const D2D1_SIZE_F dip = bmp->GetSize();
  const auto placed = nv::media_fit::compute_placement(
      content_rect.x, content_rect.y, content_rect.width, content_rect.height,
      static_cast<float>(px.width), static_cast<float>(px.height), NV_IMAGE_FIT_CONTAIN);
  if (!placed) return false;
  const float sx = px.width > 0u ? dip.width / static_cast<float>(px.width) : 1.0f;
  const float sy = px.height > 0u ? dip.height / static_cast<float>(px.height) : 1.0f;
  const D2D1_RECT_F src = D2D1::RectF(placed->src_x * sx, placed->src_y * sy,
                                      (placed->src_x + placed->src_w) * sx,
                                      (placed->src_y + placed->src_h) * sy);
  const D2D1_RECT_F dst = D2D1::RectF(placed->dst_x, placed->dst_y,
                                      placed->dst_x + placed->dst_w,
                                      placed->dst_y + placed->dst_h);
  ctx.rt->DrawBitmap(bmp, dst, 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, &src);
  return true;
#else
  (void)ctx;
  (void)node_id;
  (void)content_rect;
  return false;
#endif
}

void WinGpuSurfacePaintComponent::clear() noexcept {
  prune_resources();
  entries_.clear();
  if (bridge_) {
    try {
      std::lock_guard<std::mutex> lock(bridge_->mutex);
      bridge_->dirty_surfaces.clear();
      bridge_->has_dirty.store(false, std::memory_order_release);
    } catch (...) {
      bridge_->has_dirty.store(false, std::memory_order_release);
    }
  }
}

void WinGpuSurfacePaintComponent::prune_resources() noexcept {
#if defined(_WIN32)
  bitmaps_.clear();
  scratch_pbgra_.clear();
  reset_d3d11_device();
  bound_rt_ = nullptr;
#endif
}

uint32_t WinGpuSurfacePaintComponent::surface_id_for(uint32_t node_id) const noexcept {
  const auto it = entries_.find(node_id);
  return it != entries_.end() ? it->second.surface_id : 0u;
}

size_t WinGpuSurfacePaintComponent::cached_bitmap_count() const noexcept {
#if defined(_WIN32)
  return bitmaps_.size();
#else
  return 0u;
#endif
}

std::unique_ptr<nv::win::WinPaintComponent> make_gpu_surface_component(FrameStore* store) {
  return std::make_unique<WinGpuSurfacePaintComponent>(store);
}

}  // namespace nv::gpu_canvas::windows
