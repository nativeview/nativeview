// NVE host runtime: zero-overhead two-capability component contracts (`PaintComponent` and
// `NativeViewComponent`) and slot-indexed 128-slot `u128`-mask `ComponentRegistry` wired to
// ABI v15 batch `RetainedTree` + `ResourceUsers`.
//
// Hot-path guarantees (`[INV:zero-overhead-component-dispatch]`):
//   - Plain nodes incur a single 128-bit mask test (`0` hash-map lookups, `0` linear scans,
//     `0` virtual calls).
//   - Realizing component nodes dispatch in O(1) by `NveNodeRow::primary_slot` into a flat
//     128-entry pointer table resolved once per `scene_epoch` / `table_count` change.
//   - Table-major `prepare_batch` / `mount_batch` / `sync_batch` / `unmount_batch` run only on
//     ABI v15 `dirty_owners`, `detached_owners`, and `ResourceUsers`-routed `dirty_resources`.
#pragma once

#include <array>
#include <bit>
#include <cstdint>
#include <memory>
#include <span>
#include <utility>
#include <vector>

#include "retained_tree_batch.hpp"
#include "runtime_session.hpp"

namespace nve::host {

/// 128-bit table-slot bitmask (matches `NveNodeRow::table_set[4]`).
struct SlotMask128 {
  uint64_t lo = 0u;
  uint64_t hi = 0u;

  constexpr void set(uint8_t s) noexcept {
    if (s < 64u) lo |= (uint64_t{1} << s); else if (s < 128u) hi |= (uint64_t{1} << (s - 64u));
  }

  constexpr void clear(uint8_t s) noexcept {
    if (s < 64u) lo &= ~(uint64_t{1} << s); else if (s < 128u) hi &= ~(uint64_t{1} << (s - 64u));
  }

  [[nodiscard]] constexpr bool test(uint8_t slot) const noexcept {
    if (slot < 64u) return (lo & (uint64_t{1} << slot)) != 0u;
    if (slot < 128u) return (hi & (uint64_t{1} << (slot - 64u))) != 0u;
    return false;
  }

  [[nodiscard]] constexpr bool empty() const noexcept { return (lo | hi) == 0u; }
  [[nodiscard]] constexpr bool any() const noexcept { return (lo | hi) != 0u; }

  [[nodiscard]] constexpr SlotMask128 operator&(SlotMask128 o) const noexcept { return {lo & o.lo, hi & o.hi}; }
  [[nodiscard]] constexpr SlotMask128 operator|(SlotMask128 o) const noexcept { return {lo | o.lo, hi | o.hi}; }
  [[nodiscard]] constexpr bool operator==(const SlotMask128&) const noexcept = default;

  [[nodiscard]] static constexpr SlotMask128 from_table_set(const uint32_t (&ts)[4]) noexcept {
    return {static_cast<uint64_t>(ts[0]) | (static_cast<uint64_t>(ts[1]) << 32u),
            static_cast<uint64_t>(ts[2]) | (static_cast<uint64_t>(ts[3]) << 32u)};
  }

  [[nodiscard]] static constexpr SlotMask128 from_row(const NveNodeRow& row) noexcept {
    return from_table_set(row.table_set);
  }

  template <class Fn>
  void for_each_slot(Fn&& fn) const {
    for (uint64_t b = lo; b != 0u; b &= b - 1u) {
      fn(static_cast<uint8_t>(std::countr_zero(b)));
    }
    for (uint64_t b = hi; b != 0u; b &= b - 1u) {
      fn(static_cast<uint8_t>(64u + static_cast<uint32_t>(std::countr_zero(b))));
    }
  }
};

/// Where a `PaintComponent` draws relative to the host node's borders and children.
enum class PaintLayer : uint8_t {
  BeforeBorders = 0u,  ///< Between background/inset-shadows and borders/children (e.g. svg, canvas).
  Foreground = 1u,     ///< Above children (optional overlay pass).
};

/// Borrowed zero-allocation resource reader handed to component `prepare_batch`.
struct ResourceLookup {
  using Callback = std::span<const uint8_t> (*)(void* ctx, uint32_t id, Key64 kind) noexcept;
  Callback fn = nullptr;
  void* ctx = nullptr;

  [[nodiscard]] std::span<const uint8_t> get(uint32_t id, Key64 kind) const noexcept {
    return (fn != nullptr && id != 0u) ? fn(ctx, id, kind) : std::span<const uint8_t>{};
  }

  [[nodiscard]] static ResourceLookup from_guard(const RuntimeSceneGuard* guard) noexcept {
    return ResourceLookup{
        [](void* p, uint32_t id, Key64 kind) noexcept -> std::span<const uint8_t> {
          if (p == nullptr || id == 0u) return {};
          const auto res = static_cast<const RuntimeSceneGuard*>(p)->resource(id);
          return res && res->kind == kind ? res->bytes : std::span<const uint8_t>{};
        },
        const_cast<RuntimeSceneGuard*>(guard),
    };
  }
};

/// Repaint invalidation sink handed to `PaintComponent::prepare_batch` (also usable for async
/// decodes/animations to schedule node repaints).
struct PaintInvalidator {
  using Callback = void (*)(void* ctx, uint32_t node_id) noexcept;
  Callback fn = nullptr;
  void* ctx = nullptr;

  void invalidate(uint32_t node_id) const noexcept {
    if (fn != nullptr && node_id != 0u) fn(ctx, node_id);
  }
};

/// Backend-independent contract for table-driven custom-painted components (`svg`, `canvas`, etc.).
template <class PaintContext>
class PaintComponent {
 public:
  virtual ~PaintComponent() = default;

  /// `TableDesc::key` (`xxh64("nve.svg")`, `xxh64("nve.canvas")`, ...) bound to this component.
  [[nodiscard]] virtual uint64_t table_key() const noexcept = 0;
  /// `BeforeBorders` (default) or `Foreground`.
  [[nodiscard]] virtual PaintLayer paint_layer() const noexcept { return PaintLayer::BeforeBorders; }
  /// `false` (default) for realizing components (dispatched by `primary_slot`); `true` for
  /// priority-0 modifier painters that overlay any node carrying their table.
  [[nodiscard]] virtual bool is_modifier() const noexcept { return false; }

  /// Table-major batch preparation driven by ABI v15 `dirty_owners`, `detached_owners`, and
  /// `ResourceUsers`-routed `resource_dirty_owners`. Call `binder` to subscribe to resource ids
  /// and `invalidator.invalidate(node_id)` whenever a node's painted state changed.
  virtual void prepare_batch(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                             std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                             std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder,
                             ResourceLookup resources, PaintInvalidator invalidator) = 0;

  /// Paints `node_id` into `content_rect` (node-local content box; width/height > 0).
  /// Returns `true` if anything was drawn.
  virtual bool paint(PaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) = 0;

  /// Drops all per-node state (host `clear()` / `scene_epoch` reset).
  virtual void clear() noexcept {}

  /// Releases device/GPU-bound cached resources (e.g. D2D render-target reset) while keeping
  /// portable per-node snapshot state intact.
  virtual void prune_resources() noexcept {}
};

/// Backend-independent contract for table-driven native-widget/view components (`webview`, `video`,
/// `camera`, OS-material `blur`, etc.).
template <class NativeHandle, class SyncContext>
class NativeViewComponent {
 public:
  virtual ~NativeViewComponent() = default;

  [[nodiscard]] virtual uint64_t table_key() const noexcept = 0;
  [[nodiscard]] virtual uint16_t subtag(const SceneReader&, const SceneTables&, uint32_t) const noexcept { return 0u; }

  virtual void prepare_batch(const SceneReader&, const SceneTables&, const TableReader&, std::span<const uint32_t>,
                             std::span<const uint32_t>, std::span<const uint32_t>, ResourceBinder&, ResourceLookup) {}

  virtual void mount_batch(SyncContext& ctx, const SceneReader& scene, const SceneTables& tables,
                           std::span<MountItem<NativeHandle>> items) = 0;

  virtual void sync_batch(SyncContext& ctx, const SceneReader& scene, const SceneTables& tables,
                          const TableReader& table, std::span<const SyncItem<NativeHandle>> items,
                          std::span<const uint32_t> detached_owners) = 0;

  virtual void unmount_batch(SyncContext& ctx, std::span<UnmountItem<NativeHandle>> items) = 0;

  virtual void move(SyncContext&, NativeHandle&, const NodeGeometry&) {}

  [[nodiscard]] virtual NativeHandle child_container(const NativeHandle&) const noexcept { return NativeHandle{}; }

  virtual void clear() noexcept {}
};

/// Slot-indexed 128-slot registry bridging `PaintComponent` + `NativeViewComponent` into a host's
/// `RetainedTree` adapter with zero per-frame hash-map or linear scans over nodes.
template <class PaintContext, class NativeHandle, class SyncContext>
class ComponentRegistry {
 public:
  using PaintComp = PaintComponent<PaintContext>;
  using NativeComp = NativeViewComponent<NativeHandle, SyncContext>;

  bool register_paint(std::unique_ptr<PaintComp> comp) { return register_into(paint_plugins_, std::move(comp)); }
  bool register_native(std::unique_ptr<NativeComp> comp) { return register_into(native_plugins_, std::move(comp)); }

  /// Resolves plugin `table_key()`s into 128-slot O(1) tables once per `(scene_epoch, table_count,
  /// registration)` tuple. Steady-state cost: two integer comparisons.
  void bind(const SceneReader& scene) noexcept {
    if (paint_plugins_.empty() && native_plugins_.empty() && bound_reg_gen_ == reg_gen_) return;
    if (bound_epoch_ != kNoEpoch && bound_epoch_ != scene.scene_epoch()) clear_plugins();
    if (bound_epoch_ == scene.scene_epoch() && bound_table_count_ == scene.table_count() && bound_reg_gen_ == reg_gen_) return;
    reset_tables();
    for (const auto& p : paint_plugins_) {
      if (const auto t = scene.find_table(Key64{p->table_key()}); t && t->slot() < kMaxBatchTableSlots) {
        const auto s = static_cast<uint8_t>(t->slot());
        paint_by_slot_[s] = p.get();
        paint_mask_.set(s);
        (p->is_modifier() ? modifier_paint_mask_ : realizing_paint_mask_).set(s);
        (p->paint_layer() == PaintLayer::Foreground ? paint_fg_mask_ : paint_before_mask_).set(s);
      }
    }
    for (const auto& n : native_plugins_) {
      if (const auto t = scene.find_table(Key64{n->table_key()}); t && t->slot() < kMaxBatchTableSlots) {
        const auto s = static_cast<uint8_t>(t->slot());
        native_by_slot_[s] = n.get();
        native_mask_.set(s);
      }
    }
    bound_epoch_ = scene.scene_epoch();
    bound_table_count_ = scene.table_count();
    bound_reg_gen_ = reg_gen_;
  }

  [[nodiscard]] bool empty() const noexcept { return paint_plugins_.empty() && native_plugins_.empty(); }
  [[nodiscard]] size_t paint_count() const noexcept { return paint_plugins_.size(); }
  [[nodiscard]] size_t native_count() const noexcept { return native_plugins_.size(); }

  [[nodiscard]] SlotMask128 paint_mask() const noexcept { return paint_mask_; }
  [[nodiscard]] SlotMask128 paint_before_mask() const noexcept { return paint_before_mask_; }
  [[nodiscard]] SlotMask128 paint_foreground_mask() const noexcept { return paint_fg_mask_; }
  [[nodiscard]] SlotMask128 native_mask() const noexcept { return native_mask_; }

  [[nodiscard]] PaintComp* paint_for_slot(uint8_t slot) const noexcept {
    return slot < kMaxBatchTableSlots ? paint_by_slot_[slot] : nullptr;
  }

  [[nodiscard]] NativeComp* native_for_slot(uint8_t slot) const noexcept {
    return slot < kMaxBatchTableSlots ? native_by_slot_[slot] : nullptr;
  }

  [[nodiscard]] bool has_realizing_paint(uint8_t primary_slot) const noexcept {
    return primary_slot < kMaxBatchTableSlots && realizing_paint_mask_.test(primary_slot);
  }

  /// Active paint mask for a node row: O(1) bitmask test (0 on plain nodes).
  [[nodiscard]] SlotMask128 active_paint_mask(const NveNodeRow& row) const noexcept {
    if (paint_mask_.empty()) return {};
    SlotMask128 out = SlotMask128::from_row(row) & modifier_paint_mask_;
    if (row.primary_slot < kMaxBatchTableSlots && realizing_paint_mask_.test(row.primary_slot)) {
      out.set(row.primary_slot);
    }
    return out;
  }

  [[nodiscard]] bool wants_table_prepare(uint8_t slot) const noexcept {
    return slot < kMaxBatchTableSlots && (paint_by_slot_[slot] != nullptr || native_by_slot_[slot] != nullptr);
  }

  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept {
    return slot < kMaxBatchTableSlots && native_by_slot_[slot] != nullptr;
  }

  [[nodiscard]] bool handles_slot_batch(uint8_t primary_slot) const noexcept {
    return primary_slot < kMaxBatchTableSlots && native_by_slot_[primary_slot] != nullptr;
  }

  /// True when a tag transition crosses a `NativeViewComponent` slot boundary or changes subtag
  /// (attaching/detaching `PaintComponent`s preserves the existing host view).
  [[nodiscard]] bool recreates_on_tag_change(uint32_t old_tag, uint32_t new_tag) const noexcept {
    const uint8_t old_s = tag_primary_slot(old_tag);
    const uint8_t new_s = tag_primary_slot(new_tag);
    return (old_s != new_s && (handles_slot_batch(old_s) || handles_slot_batch(new_s))) ||
           tag_subtag(old_tag) != tag_subtag(new_tag);
  }

  void prepare_table(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder, ResourceLookup resources,
                     PaintInvalidator invalidator) const {
    const auto slot = static_cast<uint8_t>(table.slot());
    if (slot >= kMaxBatchTableSlots) return;
    if (PaintComp* p = paint_by_slot_[slot]) {
      p->prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                       invalidator);
    }
    if (NativeComp* n = native_by_slot_[slot]) {
      n->prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources);
    }
  }

  /// Paints registered `PaintComponent`s active on `node_id` for `layer`.
  /// Fast path: plain nodes (`active_mask.empty()`) exit in 1 branch with zero lookups.
  bool paint_node(PaintContext& ctx, uint32_t node_id, uint8_t primary_slot, SlotMask128 active_mask, PaintLayer layer,
                  const NveLayoutRect& content_rect) const {
    if (active_mask.empty()) return false;
    const SlotMask128 layer_mask = layer == PaintLayer::Foreground ? paint_fg_mask_ : paint_before_mask_;
    const SlotMask128 active = active_mask & layer_mask;
    if (active.empty()) return false;
    bool drawn = false;
    if (primary_slot < kMaxBatchTableSlots && active.test(primary_slot)) {
      if (PaintComp* p = paint_by_slot_[primary_slot]) {
        drawn = p->paint(ctx, node_id, content_rect) || drawn;
      }
    }
    const SlotMask128 mods = active & modifier_paint_mask_;
    if (mods.any()) {
      mods.for_each_slot([&](uint8_t s) {
        if (s != primary_slot) {
          if (PaintComp* p = paint_by_slot_[s]) {
            drawn = p->paint(ctx, node_id, content_rect) || drawn;
          }
        }
      });
    }
    return drawn;
  }

  /// Cold-path lookup by table key (diagnostics/tests).
  [[nodiscard]] PaintComp* find_paint_by_key(uint64_t key) const noexcept {
    for (const auto& p : paint_plugins_) {
      if (p->table_key() == key) return p.get();
    }
    return nullptr;
  }

  void clear_plugins() noexcept {
    for (auto& p : paint_plugins_) p->clear();
    for (auto& n : native_plugins_) n->clear();
  }

  void prune_paint_resources() noexcept {
    for (auto& p : paint_plugins_) p->prune_resources();
  }

  void reset_binding() noexcept {
    bound_epoch_ = kNoEpoch;
    bound_table_count_ = 0u;
    reset_tables();
  }

 private:
  static constexpr uint32_t kNoEpoch = UINT32_MAX;

  template <class T>
  bool register_into(std::vector<std::unique_ptr<T>>& list, std::unique_ptr<T> comp) {
    if (!comp) return false;
    const uint64_t key = comp->table_key();
    for (auto& existing : list) {
      if (existing->table_key() == key) { existing = std::move(comp); ++reg_gen_; return true; }
    }
    list.push_back(std::move(comp));
    ++reg_gen_;
    return true;
  }

  void reset_tables() noexcept {
    paint_by_slot_.fill(nullptr);
    native_by_slot_.fill(nullptr);
    paint_mask_ = realizing_paint_mask_ = modifier_paint_mask_ = paint_before_mask_ = paint_fg_mask_ = native_mask_ = {};
  }

  std::vector<std::unique_ptr<PaintComp>> paint_plugins_;
  std::vector<std::unique_ptr<NativeComp>> native_plugins_;
  std::array<PaintComp*, kMaxBatchTableSlots> paint_by_slot_{};
  std::array<NativeComp*, kMaxBatchTableSlots> native_by_slot_{};
  SlotMask128 paint_mask_{};
  SlotMask128 realizing_paint_mask_{};
  SlotMask128 modifier_paint_mask_{};
  SlotMask128 paint_before_mask_{};
  SlotMask128 paint_fg_mask_{};
  SlotMask128 native_mask_{};
  uint32_t bound_epoch_ = kNoEpoch;
  uint32_t bound_table_count_ = 0u;
  uint64_t reg_gen_ = 0u;
  uint64_t bound_reg_gen_ = 0u;
};

}  // namespace nve::host
