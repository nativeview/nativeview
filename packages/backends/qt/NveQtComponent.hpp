// Qt 6 backend component contracts (`PaintComponent` shared by Widgets + Quick, plus
// `NativeViewComponent` for Widgets and Quick), zero module deps.
#pragma once

#include <nve/host/component_registry.hpp>

#include <vector>

class QPainter;
class QQuickItem;
class QWidget;

namespace nve::qt {

/// Shared `QPainter` target handed to `QtPaintComponent::paint` by both Qt Widgets and Qt Quick.
struct QtPaintContext {
  QPainter* painter = nullptr;
};
using QtPaintComponent = host::PaintComponent<QtPaintContext>;
using QtPaintRegistry = host::ComponentRegistry<QtPaintContext, void*, void*>;

struct QtWidgetSyncContext { QWidget* root_widget = nullptr; };
using QtWidgetNativeViewComponent = host::NativeViewComponent<QWidget*, QtWidgetSyncContext>;

struct QtQuickSyncContext { QQuickItem* root_item = nullptr; };
using QtQuickNativeViewComponent = host::NativeViewComponent<QQuickItem*, QtQuickSyncContext>;

/// Shared zero-overhead component-batch adapter hooks reused by both `NveQtWidget` and `NveQtQuickItem`.
template <class Derived, class ImplT, class ViewT, class NativePtr, class SyncCtx>
struct QtBatchAdapterBase {
  using Handle = ViewT*;
  ImplT* host = nullptr;
  explicit QtBatchAdapterBase(ImplT* h = nullptr) noexcept : host(h) {}
  void begin_sync(const host::SceneReader& scene, bool) { host->native_components_.bind(scene); }
  void finish_sync() noexcept {}
  bool recreates_on_tag_change(uint32_t a, uint32_t b) const noexcept { return host->native_components_.recreates_on_tag_change(a, b); }
  bool handles_slot_batch(uint8_t s) const noexcept { return host->native_components_.handles_slot_batch(s); }
  bool wants_table_sync(uint8_t s) const noexcept { return host->native_components_.wants_table_sync(s); }
  bool wants_table_prepare(uint8_t s) const noexcept {
    return host->paint_components().wants_table_prepare(s) || host->native_components_.wants_table_prepare(s);
  }
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty, std::span<const uint32_t> detached,
                     std::span<const uint32_t> res_dirty, host::ResourceBinder& binder) {
    const auto slot = static_cast<uint8_t>(table.slot());
    const auto res = host::ResourceLookup::from_guard(host->active_scene());
    const host::PaintInvalidator inv{
        [](void* ctx, uint32_t nid) noexcept { static_cast<ImplT*>(ctx)->invalidate_node_paint(nid); }, host};
    if (host->paint_components().wants_table_prepare(slot))
      host->paint_components().prepare_table(scene, tables, table, dirty, detached, res_dirty, binder, res, inv);
    if (host->native_components_.wants_table_prepare(slot))
      host->native_components_.prepare_table(scene, tables, table, dirty, detached, res_dirty, binder, res, {});
  }
  void mount_batch(const host::SceneReader& scene, const host::SceneTables& tables, uint8_t slot,
                   std::span<host::MountItem<Handle>> items) {
    auto* native = host->native_components_.native_for_slot(slot);
    if (native == nullptr || items.empty()) return;
    auto* self = static_cast<Derived*>(this);
    std::vector<NativePtr> handles(items.size(), nullptr);
    std::vector<host::MountItem<NativePtr>> sub; sub.reserve(items.size());
    for (size_t i = 0u; i < items.size(); ++i) sub.push_back({items[i].id, items[i].index, items[i].tag, &handles[i]});
    auto ctx = self->sync_ctx();
    native->mount_batch(ctx, scene, tables, sub);
    for (size_t i = 0u; i < items.size(); ++i) {
      *items[i].handle = self->adopt_mounted(items[i].id, slot, handles[i], native);
      self->sync_node_chrome(scene, tables, *items[i].handle, items[i].index);
    }
  }
  void unmount_batch(uint8_t slot, std::span<host::UnmountItem<Handle>> items) {
    auto* native = host->native_components_.native_for_slot(slot);
    auto* self = static_cast<Derived*>(this);
    std::vector<host::UnmountItem<NativePtr>> sub; sub.reserve(items.size());
    for (auto& it : items)
      if (it.handle != nullptr) sub.push_back({it.id, it.index, it.tag, self->detach_unmounted(it.id, it.handle)});
    if (native != nullptr && !sub.empty()) { auto ctx = self->sync_ctx(); native->unmount_batch(ctx, sub); }
    for (auto& s : sub)
      if (s.handle != nullptr) { if (host->tearing_down_) delete s.handle; else s.handle->deleteLater(); }
  }
  void sync_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                  std::span<const host::SyncItem<Handle>> items, std::span<const uint32_t> detached) {
    auto* native = host->native_components_.native_for_slot(static_cast<uint8_t>(table.slot()));
    if (native == nullptr) return;
    std::vector<host::SyncItem<NativePtr>> sub; sub.reserve(items.size());
    for (const auto& it : items)
      if (it.handle != nullptr && *it.handle != nullptr) sub.push_back({it.id, it.index, it.tag, Derived::native_slot(*it.handle)});
    auto ctx = static_cast<Derived*>(this)->sync_ctx();
    native->sync_batch(ctx, scene, tables, table, sub, detached);
  }
};

template <class ImplT, class Comp>
inline bool register_qt_native_component(ImplT& impl, std::unique_ptr<Comp> component) {
  if (!impl.native_components_.register_native(std::move(component))) return false;
  impl.tree_.force_resync();
  return true;
}

}  // namespace nve::qt
