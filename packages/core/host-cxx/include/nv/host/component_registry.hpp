// NV host runtime: zero-overhead two-capability component contracts (`PaintComponent` and
// `NativeViewComponent`) and slot-indexed 128-slot `u128`-mask `ComponentRegistry` wired to
// ABI v15 batch `RetainedTree` + `ResourceUsers`.
//
// Hot-path guarantees (`[INV:zero-overhead-component-dispatch]`):
//   - Plain nodes incur a single 128-bit mask test (`0` hash-map lookups, `0` linear scans,
//     `0` virtual calls).
//   - Realizing component nodes dispatch in O(1) by `NvNodeRow::primary_slot` into a flat
//     128-entry pointer table resolved once per `scene_epoch` / `table_count` change.
//   - Table-major `prepare_batch` / `mount_batch` / `sync_batch` / `unmount_batch` run only on
//     ABI v15 `dirty_owners`, `detached_owners`, and `ResourceUsers`-routed `dirty_resources`.
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cstdint>
#include <memory>
#include <span>
#include <utility>
#include <vector>

#include "detail/leaf_measurer_binder.hpp"
#include "detail/retained_tree_batch.hpp"
#include "runtime_session.hpp"

namespace nv::host {

/// 128-bit table-slot bitmask (matches `NvNodeRow::table_set[4]`).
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

  [[nodiscard]] static constexpr SlotMask128 from_row(const NvNodeRow& row) noexcept { return from_table_set(row.table_set); }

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

  [[nodiscard]] virtual uint64_t table_key() const noexcept = 0;
  [[nodiscard]] virtual PaintLayer paint_layer() const noexcept { return PaintLayer::BeforeBorders; }
  [[nodiscard]] virtual bool is_modifier() const noexcept { return false; }
  [[nodiscard]] virtual bool invalidates_on_children() const noexcept { return false; }
  [[nodiscard]] virtual bool watches_typography() const noexcept { return false; }
  [[nodiscard]] virtual bool watches_visual() const noexcept { return false; }
  [[nodiscard]] virtual bool watches_interaction() const noexcept { return false; }
  [[nodiscard]] virtual bool has_live_paint() const noexcept { return false; }
  [[nodiscard]] virtual uint32_t live_paint_interval_ms() const noexcept { return 1000u; }
  virtual void set_reduced_motion(bool) noexcept {}
  virtual void invalidate_live_nodes(PaintInvalidator) noexcept {}

  /// Table-major batch preparation driven by ABI v15 `dirty_owners`, `detached_owners`, and
  /// `ResourceUsers`-routed `resource_dirty_owners` (`full == true` on non-incremental syncs:
  /// re-read resources and prune entries whose owner is no longer live in `table`). Call `binder`
  /// to subscribe to resource ids and `invalidator.invalidate(node_id)` whenever painted state changed.
  virtual void prepare_batch(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                             std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                             std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder,
                             ResourceLookup resources, PaintInvalidator invalidator, bool full) = 0;

  /// Paints `node_id` into `content_rect` (node-local content box; width/height > 0).
  /// Returns `true` if anything was drawn.
  virtual bool paint(PaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) = 0;

  /// Drops all per-node state (host `clear()` / `scene_epoch` reset).
  virtual void clear() noexcept {}

  /// Releases GPU/device cached resources while keeping portable per-node snapshot state intact.
  virtual void prune_resources() noexcept {}
  /// Responds to OS memory pressure (`NV_MEMORY_PRESSURE_*`); defaults to `prune_resources()` >= BACKGROUND.
  virtual void on_memory_pressure(NvMemoryPressureLevel level) noexcept {
    if (level >= NV_MEMORY_PRESSURE_BACKGROUND) prune_resources();
  }
  [[nodiscard]] virtual bool has_leaf_measurer() const noexcept { return false; }
  [[nodiscard]] virtual bool measure_leaf(const NvLeafMeasureInput&, float&, float&) const noexcept { return false; }
  /// Consumes whether newly decoded resource state invalidates cached intrinsic leaf measurements.
  [[nodiscard]] virtual bool take_leaf_measure_dirty() noexcept { return false; }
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
                             std::span<const uint32_t>, std::span<const uint32_t>, ResourceBinder&, ResourceLookup,
                             bool) {}

  virtual void mount_batch(SyncContext& ctx, const SceneReader& scene, const SceneTables& tables,
                           std::span<MountItem<NativeHandle>> items, ResourceLookup resources) = 0;

  virtual void sync_batch(SyncContext& ctx, const SceneReader& scene, const SceneTables& tables,
                          const TableReader& table, std::span<const SyncItem<NativeHandle>> items,
                          std::span<const uint32_t> detached_owners) = 0;

  virtual void unmount_batch(SyncContext& ctx, std::span<UnmountItem<NativeHandle>> items) = 0;

  virtual void move(SyncContext&, NativeHandle&, const NodeGeometry&) {}

  /// Requests native OS focus for the bound widget; returns `true` if handled.
  virtual bool focus(SyncContext&, NativeHandle&) { return false; }

  /// Releases native OS focus from the bound widget.
  virtual void blur(SyncContext&, NativeHandle&) {}

  [[nodiscard]] virtual bool captures_text_keys(const NativeHandle&) const noexcept { return false; }
  [[nodiscard]] virtual bool is_composing(const NativeHandle&) const noexcept { return false; }
  /// `true` when the native control handles pointer click/press activation itself so the host
  /// skips attaching a duplicate click gesture.
  [[nodiscard]] virtual bool owns_press(const NativeHandle&) const noexcept { return false; }
  /// `true` when the native control owns primary pointer handling directly so the host yields raw
  /// `POINTER_DOWN` (preserving open top-layer modal barriers and light-dismiss popovers).
  [[nodiscard]] virtual bool owns_native_pointer(uint32_t, const NativeHandle&) const noexcept { return false; }
  [[nodiscard]] virtual bool has_leaf_measurer() const noexcept { return false; }
  [[nodiscard]] virtual bool measure_leaf(const NvLeafMeasureInput&, float&, float&) const noexcept { return false; }
  [[nodiscard]] virtual bool take_leaf_measure_dirty() noexcept { return false; }
  /// `true` when synced native state depends on the owner node's visual children.
  [[nodiscard]] virtual bool invalidates_on_children() const noexcept { return false; }
  [[nodiscard]] virtual bool watches_typography() const noexcept { return false; }
  [[nodiscard]] virtual bool watches_visual() const noexcept { return false; }
  [[nodiscard]] virtual bool watches_interaction() const noexcept { return false; }
  virtual void on_before_key(SyncContext&, NativeHandle&) {}
  [[nodiscard]] virtual NativeHandle child_container(const NativeHandle&) const noexcept { return NativeHandle{}; }
  virtual void clear() noexcept {}
  virtual void prune_resources() noexcept {}
  virtual void on_memory_pressure(NvMemoryPressureLevel level) noexcept {
    if (level >= NV_MEMORY_PRESSURE_BACKGROUND) prune_resources();
  }
};

/// Slot-indexed 128-slot registry bridging `PaintComponent` + `NativeViewComponent` into a host's
/// `RetainedTree` adapter with zero per-frame hash-map or linear scans over nodes.
template <class PaintContext, class NativeHandle, class SyncContext>
class ComponentRegistry {
 public:
  using PaintComp = PaintComponent<PaintContext>;
  using NativeComp = NativeViewComponent<NativeHandle, SyncContext>;

  bool register_paint(std::unique_ptr<PaintComp> comp, LeafMeasurerBinder* binder = nullptr,
                      RuntimeSession* session = nullptr) {
    if (comp) comp->set_reduced_motion(reduced_motion_);
    return register_into(paint_plugins_, std::move(comp), binder, session, false);
  }
  bool register_native(std::unique_ptr<NativeComp> comp, LeafMeasurerBinder* binder = nullptr,
                       RuntimeSession* session = nullptr) {
    return register_into(native_plugins_, std::move(comp), binder, session, true);
  }

  /// Resolves plugin `table_key()`s into 128-slot O(1) tables once per `(scene_epoch, table_count,
  /// registration)` tuple, and validates a `(slot, key)` layout hash on non-incremental (`full`)
  /// syncs so same-epoch slot swaps always rebind. Steady-state incremental cost: 3 int compares.
  void bind(const SceneReader& scene, bool full = false) noexcept {
    if (paint_plugins_.empty() && native_plugins_.empty() && bound_reg_gen_ == reg_gen_) return;
    if (bound_epoch_ != kNoEpoch && bound_epoch_ != scene.scene_epoch()) clear_plugins();
    const bool same_header =
        bound_epoch_ == scene.scene_epoch() && bound_table_count_ == scene.table_count() && bound_reg_gen_ == reg_gen_;
    if (same_header && !full) return;
    const uint64_t layout_hash = table_layout_hash(scene);
    if (same_header && layout_hash == bound_layout_hash_) return;
    reset_tables();
    for (const auto& p : paint_plugins_) {
      if (const auto t = scene.find_table(Key64{p->table_key()}); t && t->slot() < kMaxBatchTableSlots) {
        const auto s = static_cast<uint8_t>(t->slot());
        paint_by_slot_[s] = p.get();
        paint_mask_.set(s);
        if (p->is_modifier()) {
          modifier_paint_mask_.set(s);
          modifier_order_[modifier_count_++] = s;
        } else {
          realizing_paint_mask_.set(s);
        }
        (p->paint_layer() == PaintLayer::Foreground ? paint_fg_mask_ : paint_before_mask_).set(s);
        if (p->invalidates_on_children()) children_watch_mask_.set(s);
        if (p->watches_typography()) typo_watch_mask_.set(s);
        if (p->watches_visual()) visual_watch_mask_.set(s);
        if (p->watches_interaction()) interaction_watch_mask_.set(s);
      }
    }
    for (const auto& n : native_plugins_) {
      if (const auto t = scene.find_table(Key64{n->table_key()}); t && t->slot() < kMaxBatchTableSlots) {
        const auto s = static_cast<uint8_t>(t->slot());
        native_by_slot_[s] = n.get();
        native_mask_.set(s);
        if (n->invalidates_on_children()) children_watch_mask_.set(s);
        if (n->watches_typography()) typo_watch_mask_.set(s);
        if (n->watches_visual()) visual_watch_mask_.set(s);
        if (n->watches_interaction()) interaction_watch_mask_.set(s);
      }
    }
    bound_epoch_ = scene.scene_epoch();
    bound_table_count_ = scene.table_count();
    bound_reg_gen_ = reg_gen_;
    bound_layout_hash_ = layout_hash;
  }

  [[nodiscard]] bool empty() const noexcept { return paint_plugins_.empty() && native_plugins_.empty(); }
  [[nodiscard]] size_t paint_count() const noexcept { return paint_plugins_.size(); }
  [[nodiscard]] size_t native_count() const noexcept { return native_plugins_.size(); }

  [[nodiscard]] SlotMask128 paint_mask() const noexcept { return paint_mask_; }
  [[nodiscard]] SlotMask128 paint_before_mask() const noexcept { return paint_before_mask_; }
  [[nodiscard]] SlotMask128 paint_foreground_mask() const noexcept { return paint_fg_mask_; }
  [[nodiscard]] SlotMask128 native_mask() const noexcept { return native_mask_; }
  [[nodiscard]] SlotMask128 children_watch_mask() const noexcept { return children_watch_mask_; }
  [[nodiscard]] SlotMask128 typo_watch_mask() const noexcept { return typo_watch_mask_; }
  [[nodiscard]] SlotMask128 visual_watch_mask() const noexcept { return visual_watch_mask_; }
  [[nodiscard]] SlotMask128 interaction_watch_mask() const noexcept { return interaction_watch_mask_; }
  [[nodiscard]] uint32_t live_paint_interval_ms() const noexcept {
    uint32_t interval = 0u;
    for (const auto& p : paint_plugins_) {
      if (!p->has_live_paint()) continue;
      const auto requested = p->live_paint_interval_ms();
      interval = interval == 0u ? requested : std::min(requested, interval);
    }
    return interval;
  }
  [[nodiscard]] bool has_live_paint() const noexcept { return live_paint_interval_ms() != 0u; }
  void set_reduced_motion(bool reduced) noexcept {
    if (reduced_motion_ == reduced) return;
    reduced_motion_ = reduced;
    for (const auto& p : paint_plugins_) p->set_reduced_motion(reduced);
  }
  void invalidate_live_nodes(PaintInvalidator invalidator) noexcept {
    for (const auto& p : paint_plugins_) { if (p->has_live_paint()) p->invalidate_live_nodes(invalidator); }
  }

  [[nodiscard]] PaintComp* paint_for_slot(uint8_t slot) const noexcept { return slot < kMaxBatchTableSlots ? paint_by_slot_[slot] : nullptr; }
  [[nodiscard]] NativeComp* native_for_slot(uint8_t slot) const noexcept { return slot < kMaxBatchTableSlots ? native_by_slot_[slot] : nullptr; }
  /// Forwards native OS focus/blur and text-input capability queries to the `NativeViewComponent` at `primary_slot`.
  [[nodiscard]] bool focus_native(uint8_t s, SyncContext& ctx, NativeHandle& h) const { auto* n = native_for_slot(s); return n != nullptr && n->focus(ctx, h); }
  void blur_native(uint8_t s, SyncContext& ctx, NativeHandle& h) const { if (auto* n = native_for_slot(s)) n->blur(ctx, h); }
  [[nodiscard]] bool captures_text_keys(uint8_t s, const NativeHandle& h) const noexcept { auto* n = native_for_slot(s); return n != nullptr && n->captures_text_keys(h); }
  [[nodiscard]] bool owns_press(uint8_t s, const NativeHandle& h) const noexcept { auto* n = native_for_slot(s); return n != nullptr && n->owns_press(h); }
  [[nodiscard]] bool owns_native_pointer(uint8_t s, uint32_t node_id, const NativeHandle& h) const noexcept {
    auto* n = native_for_slot(s); return n != nullptr && n->owns_native_pointer(node_id, h);
  }
  [[nodiscard]] bool is_composing(uint8_t s, const NativeHandle& h) const noexcept { auto* n = native_for_slot(s); return n != nullptr && n->is_composing(h); }
  void on_before_key(uint8_t s, SyncContext& ctx, NativeHandle& h) const { if (auto* n = native_for_slot(s)) n->on_before_key(ctx, h); }
  [[nodiscard]] bool has_realizing_paint(uint8_t s) const noexcept { return s < kMaxBatchTableSlots && realizing_paint_mask_.test(s); }

  /// Active paint mask for a node row: O(1) bitmask test (0 on plain nodes).
  [[nodiscard]] SlotMask128 active_paint_mask(const NvNodeRow& row) const noexcept {
    if (paint_mask_.empty()) return {};
    SlotMask128 out = SlotMask128::from_row(row) & modifier_paint_mask_;
    if (row.primary_slot < kMaxBatchTableSlots && realizing_paint_mask_.test(row.primary_slot)) {
      out.set(row.primary_slot);
    }
    return out;
  }

  [[nodiscard]] bool wants_table_prepare(uint8_t slot) const noexcept { return slot < kMaxBatchTableSlots && (paint_by_slot_[slot] != nullptr || native_by_slot_[slot] != nullptr); }
  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept { return slot < kMaxBatchTableSlots && native_by_slot_[slot] != nullptr; }
  [[nodiscard]] bool handles_slot_batch(uint8_t primary_slot) const noexcept { return primary_slot < kMaxBatchTableSlots && native_by_slot_[primary_slot] != nullptr; }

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
                     PaintInvalidator invalidator, bool full = false) const {
    const auto slot = static_cast<uint8_t>(table.slot());
    if (slot >= kMaxBatchTableSlots) return;
    if (PaintComp* p = paint_by_slot_[slot]) {
      p->prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                       invalidator, full);
    }
    if (NativeComp* n = native_by_slot_[slot]) {
      n->prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                       full);
    }
  }

  /// Paints registered `PaintComponent`s active on `node_id` for `layer` (realizing primary first,
  /// then modifiers in registration order). Fast path: plain nodes exit in 1 branch; a single
  /// active modifier dispatches via 1 `countr_zero` without scanning `modifier_order_`.
  bool paint_node(PaintContext& ctx, uint32_t node_id, uint8_t primary_slot, SlotMask128 active_mask, PaintLayer layer,
                  const NvLayoutRect& content_rect) const {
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
      const bool single = mods.lo != 0u ? (mods.hi == 0u && (mods.lo & (mods.lo - 1u)) == 0u)
                                        : ((mods.hi & (mods.hi - 1u)) == 0u);
      if (single) {
        const uint8_t s = mods.lo != 0u ? static_cast<uint8_t>(std::countr_zero(mods.lo))
                                        : static_cast<uint8_t>(64u + static_cast<uint32_t>(std::countr_zero(mods.hi)));
        if (s != primary_slot) {
          if (PaintComp* p = paint_by_slot_[s]) drawn = p->paint(ctx, node_id, content_rect) || drawn;
        }
      } else {
        for (uint8_t i = 0u; i < modifier_count_; ++i) {
          const uint8_t s = modifier_order_[i];
          if (s != primary_slot && mods.test(s)) {
            if (PaintComp* p = paint_by_slot_[s]) drawn = p->paint(ctx, node_id, content_rect) || drawn;
          }
        }
      }
    }
    return drawn;
  }

  /// Cold-path lookup by table key (diagnostics/tests).
  /// `keys` plus each registered plugin's `table_key()` not yet in it (paint, then native): the realized
  /// tables a host reports via `push_host_environment`; split registries chain (`b.table_keys(a.table_keys())`).
  [[nodiscard]] std::vector<uint64_t> table_keys(std::vector<uint64_t> keys = {}) const {
    auto add = [&keys](uint64_t key) {
      if (std::find(keys.begin(), keys.end(), key) == keys.end()) keys.push_back(key);
    };
    for (const auto& p : paint_plugins_) add(p->table_key());
    for (const auto& n : native_plugins_) add(n->table_key());
    return keys;
  }
  [[nodiscard]] PaintComp* find_paint_by_key(uint64_t key) const noexcept { return find_in(paint_plugins_, key); }
  [[nodiscard]] NativeComp* find_native_by_key(uint64_t key) const noexcept { return find_in(native_plugins_, key); }
  template <class Fn>
  void for_each_native(Fn&& fn) const { for (const auto& n : native_plugins_) fn(*n); }
  void clear_plugins() noexcept { for (auto& p : paint_plugins_) p->clear(); for (auto& n : native_plugins_) n->clear(); }
  void prune_resources() noexcept { for (auto& p : paint_plugins_) p->prune_resources(); for (auto& n : native_plugins_) n->prune_resources(); }
  void notify_memory_pressure(NvMemoryPressureLevel level) noexcept {
    for (auto& p : paint_plugins_) p->on_memory_pressure(level);
    for (auto& n : native_plugins_) n->on_memory_pressure(level);
  }
  /// Drains plugins whose decoded resource state invalidated intrinsic leaf measurements.
  [[nodiscard]] bool drain_leaf_measure_dirty(LeafMeasurerBinder& binder, RuntimeSession& session) noexcept {
    bool invalidated = false;
    const auto drain = [&](const auto& plugin) {
      if (plugin->take_leaf_measure_dirty() && binder.invalidate_key(session, plugin->table_key())) invalidated = true;
    };
    for (auto& p : paint_plugins_) drain(p);
    for (auto& n : native_plugins_) drain(n);
    return invalidated;
  }

  void reset_binding() noexcept {
    bound_epoch_ = kNoEpoch;
    bound_table_count_ = 0u; bound_layout_hash_ = 0u;
    reset_tables();
  }

 private:
  static constexpr uint32_t kNoEpoch = UINT32_MAX;

  [[nodiscard]] static uint64_t table_layout_hash(const SceneReader& scene) noexcept {
    uint64_t h = 0x9E3779B97F4A7C15ULL;
    for (uint32_t i = 0u, n = scene.table_count(); i < n; ++i) {
      if (const auto t = scene.table(i)) {
        const uint64_t pair = t->key().value ^ (static_cast<uint64_t>(t->slot()) * 0xBF58476D1CE4E5B9ULL);
        h ^= pair + 0x9E3779B97F4A7C15ULL + (h << 6u) + (h >> 2u);
      }
    }
    return h;
  }

  template <class T>
  static T* find_in(const std::vector<std::shared_ptr<T>>& list, uint64_t key) noexcept {
    for (const auto& p : list) { if (p->table_key() == key) return p.get(); }
    return nullptr;
  }

  template <class T>
  bool register_into(std::vector<std::shared_ptr<T>>& list, std::unique_ptr<T> comp,
                     LeafMeasurerBinder* binder, RuntimeSession* session, bool is_native) {
    if (!comp) return false;
    std::shared_ptr<T> sp(std::move(comp));
    const uint64_t key = sp->table_key();
    if (binder != nullptr && !binder->sync_source(session, key, is_native, make_leaf_measurer_source(sp))) {
      return false;
    }
    for (auto& existing : list) {
      if (existing->table_key() == key) { existing = std::move(sp); ++reg_gen_; return true; }
    }
    list.push_back(std::move(sp));
    ++reg_gen_;
    return true;
  }

  void reset_tables() noexcept {
    paint_by_slot_.fill(nullptr);
    native_by_slot_.fill(nullptr);
    modifier_count_ = 0u;
    paint_mask_ = realizing_paint_mask_ = modifier_paint_mask_ = paint_before_mask_ = paint_fg_mask_ =
        native_mask_ = children_watch_mask_ = typo_watch_mask_ = visual_watch_mask_ = interaction_watch_mask_ = {};
  }

  bool reduced_motion_ = false;
  std::vector<std::shared_ptr<PaintComp>> paint_plugins_;
  std::vector<std::shared_ptr<NativeComp>> native_plugins_;
  std::array<PaintComp*, kMaxBatchTableSlots> paint_by_slot_{};
  std::array<NativeComp*, kMaxBatchTableSlots> native_by_slot_{};
  std::array<uint8_t, kMaxBatchTableSlots> modifier_order_{};
  uint8_t modifier_count_ = 0u;
  SlotMask128 paint_mask_{}, realizing_paint_mask_{}, modifier_paint_mask_{};
  SlotMask128 paint_before_mask_{}, paint_fg_mask_{}, native_mask_{};
  SlotMask128 children_watch_mask_{}, typo_watch_mask_{}, visual_watch_mask_{}, interaction_watch_mask_{};
  uint32_t bound_epoch_ = kNoEpoch, bound_table_count_ = 0u;
  uint64_t reg_gen_ = 0u, bound_reg_gen_ = 0u, bound_layout_hash_ = 0u;
};

/// Shared CRTP `RetainedTree` batch-adapter base forwarding `ComponentRegistry` paint/native hooks
/// (reused by GTK, Qt Widgets, Qt Quick, and Windows adapters).
template <class Derived, class HandleT, class NativeHandle, class SyncCtx>
struct ComponentBatchAdapterBase {
  using Handle = HandleT;

  void begin_sync(const SceneReader& scene, bool incremental) {
    full_sync_ = !incremental;
    auto& d = derived();
    auto& pr = d.paint_registry();
    auto& nr = d.native_registry();
    pr.bind(scene, full_sync_);
    if (static_cast<const void*>(&nr) != static_cast<const void*>(&pr)) nr.bind(scene, full_sync_);
  }
  void finish_sync() noexcept {}

  [[nodiscard]] bool recreates_on_tag_change(uint32_t old_tag, uint32_t new_tag) const noexcept {
    return derived().native_registry().recreates_on_tag_change(old_tag, new_tag);
  }
  [[nodiscard]] bool handles_slot_batch(uint8_t slot) const noexcept {
    return derived().native_registry().handles_slot_batch(slot);
  }
  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept {
    return derived().native_registry().wants_table_sync(slot);
  }
  [[nodiscard]] bool wants_table_prepare(uint8_t slot) const noexcept {
    const auto& d = derived();
    return d.paint_registry().wants_table_prepare(slot) || d.native_registry().wants_table_prepare(slot);
  }
  [[nodiscard]] bool has_children_watchers() const noexcept {
    const auto& d = derived();
    return d.paint_registry().children_watch_mask().any() || d.native_registry().children_watch_mask().any();
  }
  [[nodiscard]] bool has_typography_watchers() const noexcept {
    const auto& d = derived();
    return d.paint_registry().typo_watch_mask().any() || d.native_registry().typo_watch_mask().any();
  }
  [[nodiscard]] bool has_visual_watchers() const noexcept {
    const auto& d = derived();
    return d.paint_registry().visual_watch_mask().any() || d.native_registry().visual_watch_mask().any();
  }
  [[nodiscard]] bool has_interaction_watchers() const noexcept {
    const auto& d = derived();
    return d.paint_registry().interaction_watch_mask().any() || d.native_registry().interaction_watch_mask().any();
  }
  template <class Fn>
  void for_each_children_watcher(const NvNodeRow& row, Fn&& fn) const {
    const auto& d = derived();
    (SlotMask128::from_row(row) & (d.paint_registry().children_watch_mask() | d.native_registry().children_watch_mask())).for_each_slot(fn);
  }
  template <class Fn>
  void for_each_typography_watcher(const NvNodeRow& row, Fn&& fn) const {
    const auto& d = derived();
    (SlotMask128::from_row(row) & (d.paint_registry().typo_watch_mask() | d.native_registry().typo_watch_mask())).for_each_slot(fn);
  }
  template <class Fn>
  void for_each_visual_watcher(const NvNodeRow& row, Fn&& fn) const {
    const auto& d = derived();
    (SlotMask128::from_row(row) & (d.paint_registry().visual_watch_mask() | d.native_registry().visual_watch_mask())).for_each_slot(fn);
  }
  template <class Fn>
  void for_each_interaction_watcher(const NvNodeRow& row, Fn&& fn) const {
    const auto& d = derived();
    (SlotMask128::from_row(row) & (d.paint_registry().interaction_watch_mask() | d.native_registry().interaction_watch_mask())).for_each_slot(fn);
  }

  void prepare_batch(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                     std::span<const uint32_t> dirty, std::span<const uint32_t> detached,
                     std::span<const uint32_t> res_dirty, ResourceBinder& binder) {
    auto& d = derived();
    const auto slot = static_cast<uint8_t>(table.slot());
    const auto res = ResourceLookup::from_guard(d.active_scene());
    const PaintInvalidator inv{
        [](void* ctx, uint32_t nid) noexcept { static_cast<Derived*>(ctx)->invalidate_paint_node(nid); }, &d};
    auto& pr = d.paint_registry();
    auto& nr = d.native_registry();
    if (static_cast<const void*>(&nr) == static_cast<const void*>(&pr)) {
      pr.prepare_table(scene, tables, table, dirty, detached, res_dirty, binder, res, inv, full_sync_);
      return;
    }
    if (pr.wants_table_prepare(slot)) {
      pr.prepare_table(scene, tables, table, dirty, detached, res_dirty, binder, res, inv, full_sync_);
    }
    if (nr.wants_table_prepare(slot)) {
      nr.prepare_table(scene, tables, table, dirty, detached, res_dirty, binder, res, {}, full_sync_);
    }
  }

  void mount_batch(const SceneReader& scene, const SceneTables& tables, uint8_t slot,
                   std::span<MountItem<Handle>> items) {
    auto& d = derived();
    auto* native = d.native_registry().native_for_slot(slot);
    if (native == nullptr || items.empty()) return;
    std::vector<NativeHandle> handles(items.size(), NativeHandle{});
    std::vector<MountItem<NativeHandle>> sub;
    sub.reserve(items.size());
    for (size_t i = 0u; i < items.size(); ++i) {
      sub.push_back(MountItem<NativeHandle>{items[i].id, items[i].index, items[i].tag, &handles[i]});
    }
    SyncCtx ctx = d.sync_ctx();
    const auto res = ResourceLookup::from_guard(d.active_scene());
    native->mount_batch(ctx, scene, tables, sub, res);
    for (size_t i = 0u; i < items.size(); ++i) {
      *items[i].handle = d.adopt_mounted(items[i].id, slot, handles[i], native);
      d.sync_node_chrome(scene, tables, *items[i].handle, items[i].index);
    }
  }

  void unmount_batch(uint8_t slot, std::span<UnmountItem<Handle>> items) {
    auto& d = derived();
    auto* native = d.native_registry().native_for_slot(slot);
    std::vector<UnmountItem<NativeHandle>> sub;
    sub.reserve(items.size());
    for (auto& it : items) {
      if (it.handle != nullptr) {
        sub.push_back(UnmountItem<NativeHandle>{it.id, it.index, it.tag, d.detach_unmounted(it.id, it.handle)});
      }
    }
    if (native != nullptr && !sub.empty()) {
      SyncCtx ctx = d.sync_ctx();
      native->unmount_batch(ctx, sub);
    }
    for (auto& s : sub) d.release_unmounted(s.handle);
  }

  void sync_batch(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                  std::span<const SyncItem<Handle>> items, std::span<const uint32_t> detached) {
    auto& d = derived();
    auto* native = d.native_registry().native_for_slot(static_cast<uint8_t>(table.slot()));
    if (native == nullptr) return;
    std::vector<SyncItem<NativeHandle>> sub;
    sub.reserve(items.size());
    for (const auto& it : items) {
      if (it.handle != nullptr && *it.handle != nullptr) {
        sub.push_back(SyncItem<NativeHandle>{it.id, it.index, it.tag, Derived::native_slot(*it.handle)});
      }
    }
    SyncCtx ctx = d.sync_ctx();
    native->sync_batch(ctx, scene, tables, table, sub, detached);
  }

  void release_unmounted(NativeHandle&) noexcept {}

 protected:
  bool full_sync_ = false;

 private:
  Derived& derived() noexcept { return *static_cast<Derived*>(this); }
  const Derived& derived() const noexcept { return *static_cast<const Derived*>(this); }
};

}  // namespace nv::host
