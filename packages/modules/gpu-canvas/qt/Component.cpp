// `nv.gpu_surface` Qt 6 `QtPaintComponent` (Qt Widgets + Qt Quick).
#include <nv/gpu_canvas/qt/component.hpp>

#include <nv/media_fit/placement.hpp>
#include <nv/qt/host.hpp>

#include <QCoreApplication>
#include <QImage>
#include <QMetaObject>
#include <QObject>
#include <QPainter>
#include <QRectF>

#include <bit>
#include <cmath>
#include <cstdint>
#include <memory>
#include <utility>

static_assert(std::endian::native == std::endian::little,
              "QtGpuSurfacePaintComponent assumes little-endian ARGB32/BGRA8 byte layout");

namespace nv::gpu_canvas::qt {

namespace {

using nv::gpu_canvas::CpuPixelView;
using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::GpuBackingMask;
using nv::hybrid::GpuSurfacePixelFormat;

}  // namespace

GpuBackingMask qt_supported_backings() noexcept {
#if defined(__APPLE__)
  return GpuBackingMask::IoSurface | GpuBackingMask::Cpu;
#else
  return GpuBackingMask::Cpu;
#endif
}

QtGpuSurfacePaintComponent::QtGpuSurfacePaintComponent(FrameStore* store)
    : store_([store]() {
        FrameStore* resolved = (store != nullptr) ? store : &FrameStore::shared();
        resolved->set_supported_backings(qt_supported_backings());
        return resolved->weak_ref();
      }()),
      bridge_(std::make_shared<ObserverBridge>()) {
  bridge_->owner = this;
  QCoreApplication* app = QCoreApplication::instance();
  bridge_->app = app;
  std::weak_ptr<ObserverBridge> weak_bridge = bridge_;
  if (app != nullptr) {
    auto clear_app = [weak_bridge]() {
      if (const auto strong = weak_bridge.lock()) {
        std::lock_guard<std::mutex> lock(strong->mutex);
        strong->app = nullptr;
      }
    };
    app_quit_conn_ =
        QObject::connect(app, &QCoreApplication::aboutToQuit, app, clear_app, Qt::DirectConnection);
    app_destroyed_conn_ =
        QObject::connect(app, &QObject::destroyed, app, clear_app, Qt::DirectConnection);
  }

  observer_id_ = store_.add_observer([weak_bridge](uint32_t surface_id) {
    if (surface_id == 0u) return;
    auto strong = weak_bridge.lock();
    if (!strong) return;
    // Hold `bridge->mutex` across `QMetaObject::invokeMethod(..., Qt::QueuedConnection)` so
    // `QCoreApplication::destroyed` cannot free `app` concurrently while posting the queued event.
    std::lock_guard<std::mutex> lock(strong->mutex);
    if (!strong->alive || strong->app == nullptr || QCoreApplication::closingDown()) return;
    strong->pending_surfaces.insert(surface_id);
    if (strong->queued) return;
    strong->queued = true;
    QCoreApplication* target_app = strong->app;
    QMetaObject::invokeMethod(
        target_app,
        [strong]() {
          QtGpuSurfacePaintComponent* owner = nullptr;
          {
            std::lock_guard<std::mutex> inner_lock(strong->mutex);
            if (!strong->alive || strong->owner == nullptr) {
              strong->pending_surfaces.clear();
              strong->queued = false;
              return;
            }
            owner = strong->owner;
          }
          owner->drain_pending_on_gui();
        },
        Qt::QueuedConnection);
  });
}

QtGpuSurfacePaintComponent::~QtGpuSurfacePaintComponent() {
  if (bridge_) {
    std::lock_guard<std::mutex> lock(bridge_->mutex);
    bridge_->alive = false;
    bridge_->owner = nullptr;
    bridge_->app = nullptr;
    bridge_->pending_surfaces.clear();
  }
  QObject::disconnect(app_quit_conn_);
  QObject::disconnect(app_destroyed_conn_);
  if (observer_id_ != 0u) {
    store_.remove_observer(observer_id_);
    observer_id_ = 0u;
  }
  clear();
}

void QtGpuSurfacePaintComponent::drain_pending_on_gui() {
  std::unordered_set<uint32_t> batch;
  {
    std::lock_guard<std::mutex> lock(bridge_->mutex);
    batch.swap(bridge_->pending_surfaces);
    bridge_->queued = false;
  }
  for (const uint32_t sid : batch) {
    invalidate_surface(sid);
  }
}

void QtGpuSurfacePaintComponent::prepare_batch(const host::SceneReader& scene,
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
    if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
  }
  for (const uint32_t nid : dirty_owners) {
    const uint32_t idx = host::node_index(nid);
    const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx)
                                                                        : std::nullopt;
    if (!row) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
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
      invalidator.invalidate(nid);
    }
  }
}

bool QtGpuSurfacePaintComponent::paint(nv::qt::QtPaintContext& ctx,
                                       uint32_t node_id,
                                       const NvLayoutRect& content_rect) {
  if (ctx.painter == nullptr || !ctx.painter->isActive() || store_.expired()) return false;
  if (!std::isfinite(content_rect.x) || !std::isfinite(content_rect.y) ||
      !std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) ||
      content_rect.width <= 0.0f || content_rect.height <= 0.0f) {
    return false;
  }

  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.surface_id == 0u) return false;

  const auto frame = store_.latest(it->second.surface_id);
  if (!frame) return false;

  const CpuPixelView view = frame->map_cpu_readonly();
  if (!view.valid()) return false;

  const QImage::Format qt_fmt = (view.pixel_format() == GpuSurfacePixelFormat::Bgra8)
                                    ? QImage::Format_ARGB32
                                    : QImage::Format_RGBA8888;
  const QImage img(view.data(), static_cast<int>(view.width()), static_cast<int>(view.height()),
                   static_cast<qsizetype>(view.stride_bytes()), qt_fmt);
  if (img.isNull()) return false;

  const auto placed = nv::media_fit::compute_placement(
      content_rect.x, content_rect.y, content_rect.width, content_rect.height,
      static_cast<float>(view.width()), static_cast<float>(view.height()), NV_IMAGE_FIT_CONTAIN);
  if (!placed) return false;

  const QRectF dst(placed->dst_x, placed->dst_y, placed->dst_w, placed->dst_h);
  const QRectF src(placed->src_x, placed->src_y, placed->src_w, placed->src_h);

  ctx.painter->save();
  ctx.painter->setRenderHint(QPainter::Antialiasing, true);
  ctx.painter->setRenderHint(QPainter::SmoothPixmapTransform, true);
  ctx.painter->drawImage(dst, img, src);
  ctx.painter->restore();
  return true;
}

void QtGpuSurfacePaintComponent::clear() noexcept {
  entries_.clear();
}

void QtGpuSurfacePaintComponent::prune_resources() noexcept {
  // Stateless paint path: `OwnedFrame` resources live in `FrameStore`.
}

void QtGpuSurfacePaintComponent::invalidate_surface(uint32_t surface_id) {
  if (host_ == nullptr || surface_id == 0u) return;
  for (const auto& [nid, entry] : entries_) {
    if (entry.surface_id == surface_id) {
      host_->request_node_paint(nid);
    }
  }
}

uint32_t QtGpuSurfacePaintComponent::surface_id_for(uint32_t node_id) const noexcept {
  const auto it = entries_.find(node_id);
  return it != entries_.end() ? it->second.surface_id : 0u;
}

std::unique_ptr<nv::qt::QtPaintComponent> make_gpu_surface_component(FrameStore* store) {
  return std::make_unique<QtGpuSurfacePaintComponent>(store);
}

}  // namespace nv::gpu_canvas::qt
