// `nv.blur_surface` Qt Quick `NativeViewComponent` (`QQuickPaintedItem`) rendering a clipped
// rounded / G2 continuous-squircle frosted blur backdrop + optional tint overlay.
#include <nv/blur/qt/component.hpp>
#include <nv/blur/spec.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/paint_helpers.hpp>

#include <QColor>
#include <QImage>
#include <QPainter>
#include <QPainterPath>
#include <QPointer>
#include <QQuickPaintedItem>
#include <QRectF>
#include <QVariant>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <memory>
#include <unordered_map>
#include <vector>

namespace nv::blur_qt {

namespace {

[[nodiscard]] QColor to_qcolor(host::Rgba c) noexcept {
  return QColor(static_cast<int>(c.r()), static_cast<int>(c.g()), static_cast<int>(c.b()), static_cast<int>(c.a()));
}

[[nodiscard]] QPainterPath build_clip_path(const QRectF& bounds, float radius, uint8_t corner_curve) {
  QPainterPath path;
  const float r = blur_cxx::clamp_corner_radius(radius, static_cast<float>(bounds.width()),
                                                static_cast<float>(bounds.height()));
  if (r <= 0.0f) {
    path.addRect(bounds);
    return path;
  }
  if (corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
    host::emit_continuous_rrect(
        static_cast<float>(bounds.x()), static_cast<float>(bounds.y()), static_cast<float>(bounds.width()),
        static_cast<float>(bounds.height()), r,
        [&path](float x, float y) { path.moveTo(static_cast<qreal>(x), static_cast<qreal>(y)); },
        [&path](float x, float y) { path.lineTo(static_cast<qreal>(x), static_cast<qreal>(y)); },
        [&path](float c1x, float c1y, float c2x, float c2y, float x, float y) {
          path.cubicTo(static_cast<qreal>(c1x), static_cast<qreal>(c1y), static_cast<qreal>(c2x),
                       static_cast<qreal>(c2y), static_cast<qreal>(x), static_cast<qreal>(y));
        },
        [&path]() { path.closeSubpath(); });
    return path;
  }
  path.addRoundedRect(bounds, static_cast<qreal>(r), static_cast<qreal>(r));
  return path;
}

/// Fast separable box blur (3 passes approximating Gaussian sigma) over premultiplied RGBA8888.
void box_blur_rgba_inplace(QImage& img, int radius) {
  if (radius <= 0 || img.isNull() || img.width() <= 1 || img.height() <= 1) return;
  const int w = img.width();
  const int h = img.height();
  const int r = std::clamp(radius, 1, 32);
  const int diam = 2 * r + 1;
  std::vector<uint8_t> tmp(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u, 0u);

  for (int pass = 0; pass < 3; ++pass) {
    // Horizontal pass: img -> tmp
    for (int y = 0; y < h; ++y) {
      const uint8_t* src = img.constScanLine(y);
      uint8_t* dst = tmp.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4u;
      int sum[4] = {0, 0, 0, 0};
      for (int dx = -r; dx <= r; ++dx) {
        const int sx = std::clamp(dx, 0, w - 1);
        for (int c = 0; c < 4; ++c) sum[c] += src[sx * 4 + c];
      }
      for (int x = 0; x < w; ++x) {
        for (int c = 0; c < 4; ++c) dst[x * 4 + c] = static_cast<uint8_t>(sum[c] / diam);
        const int rem_x = std::clamp(x - r, 0, w - 1);
        const int add_x = std::clamp(x + r + 1, 0, w - 1);
        for (int c = 0; c < 4; ++c) sum[c] += static_cast<int>(src[add_x * 4 + c]) - static_cast<int>(src[rem_x * 4 + c]);
      }
    }
    // Vertical pass: tmp -> img
    for (int x = 0; x < w; ++x) {
      int sum[4] = {0, 0, 0, 0};
      for (int dy = -r; dy <= r; ++dy) {
        const int sy = std::clamp(dy, 0, h - 1);
        const uint8_t* row = tmp.data() + static_cast<size_t>(sy) * static_cast<size_t>(w) * 4u;
        for (int c = 0; c < 4; ++c) sum[c] += row[x * 4 + c];
      }
      for (int y = 0; y < h; ++y) {
        uint8_t* out = img.scanLine(y) + x * 4;
        for (int c = 0; c < 4; ++c) out[c] = static_cast<uint8_t>(sum[c] / diam);
        const int rem_y = std::clamp(y - r, 0, h - 1);
        const int add_y = std::clamp(y + r + 1, 0, h - 1);
        const uint8_t* rem_row = tmp.data() + static_cast<size_t>(rem_y) * static_cast<size_t>(w) * 4u;
        const uint8_t* add_row = tmp.data() + static_cast<size_t>(add_y) * static_cast<size_t>(w) * 4u;
        for (int c = 0; c < 4; ++c) sum[c] += static_cast<int>(add_row[x * 4 + c]) - static_cast<int>(rem_row[x * 4 + c]);
      }
    }
  }
}

class NvQtQuickBlurItem final : public QQuickPaintedItem {
 public:
  explicit NvQtQuickBlurItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const blur_cxx::BlurSurfaceState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvBlurRadius", QVariant::fromValue<double>(static_cast<double>(state_.blur_radius_px())));
    setProperty("nvBlurMaterial", QVariant::fromValue<int>(static_cast<int>(state_.row.material)));
    setProperty("nvBlurIntensity", QVariant::fromValue<double>(static_cast<double>(state_.row.intensity)));
    setProperty("nvBlurHasTint", QVariant::fromValue<bool>(state_.effective_tint().has_value()));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || !state_.visible) return;
    const QRectF box = boundingRect();
    const qreal w = box.width();
    const qreal h = box.height();
    if (!(w > 0.0 && h > 0.0)) return;

    const float blur_px = state_.blur_radius_px();
    const auto tint = state_.effective_tint();
    if (blur_px <= 0.0f && !tint.has_value()) return;

    const QPainterPath clip = build_clip_path(box, state_.border_radius, state_.corner_curve);
    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);
    p->setRenderHint(QPainter::SmoothPixmapTransform, true);
    p->setClipPath(clip, Qt::IntersectClip);

    if (blur_px > 0.0f) {
      const host::Rgba frost = blur_cxx::material_frost_tint(state_.row.material, state_.row.intensity);
      if (frost.a() > 0u) {
        const int rw = std::clamp(static_cast<int>(std::ceil(w)), 1, 512);
        const int rh = std::clamp(static_cast<int>(std::ceil(h)), 1, 512);
        QImage plate(rw, rh, QImage::Format_RGBA8888_Premultiplied);
        plate.fill(Qt::transparent);
        {
          QPainter pp(&plate);
          pp.setRenderHint(QPainter::Antialiasing, true);
          pp.setPen(Qt::NoPen);
          pp.setBrush(to_qcolor(frost));
          const float sx = static_cast<float>(rw) / static_cast<float>(w);
          const float sy = static_cast<float>(rh) / static_cast<float>(h);
          pp.drawPath(build_clip_path(QRectF(0.0, 0.0, rw, rh), state_.border_radius * std::min(sx, sy),
                                      state_.corner_curve));
        }
        const int box_r = std::max(1, static_cast<int>(std::lround(blur_px * 0.5f)));
        box_blur_rgba_inplace(plate, box_r);
        p->drawImage(box, plate);
      }
    }

    if (tint.has_value()) {
      p->setPen(Qt::NoPen);
      p->setBrush(to_qcolor(*tint));
      p->drawRect(box);
    }

    p->restore();
  }

 private:
  bool synced_ = false;
  blur_cxx::BlurSurfaceState state_{};
};

class QtQuickBlurComponent final : public nv::qt::QtQuickNativeViewComponent {
 public:
  ~QtQuickBlurComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BLUR_SURFACE_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  void mount_batch(nv::qt::QtQuickSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickBlurItem(it.id);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(nv::qt::QtQuickSyncContext&, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);
    for (const auto& it : items) {
      QQuickItem* raw = it.handle != nullptr ? *it.handle : nullptr;
      auto* blur_item = dynamic_cast<NvQtQuickBlurItem*>(raw);
      if (blur_item == nullptr) continue;
      const auto row_idx = table.row_of_node(it.index);
      if (!row_idx) continue;
      const auto next = blur_cxx::BlurSurfaceState::read_node(scene, tables, table, it.index, *row_idx);
      if (!next) continue;
      blur_item->sync_state(*next);
    }
  }

  void unmount_batch(nv::qt::QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) items_.erase(it.id);
  }

  void clear() noexcept override { items_.clear(); }

 private:
  std::unordered_map<uint32_t, QPointer<NvQtQuickBlurItem>> items_;
};

}  // namespace

std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_blur_component() {
  return std::make_unique<QtQuickBlurComponent>();
}

}  // namespace nv::blur_qt
