// `nv.native_component` on native C++ hosts (GTK4, Qt, Windows, Apple): the app-facing factory
// registry and one generic `NativeViewComponent` that every toolkit adapter instantiates.
//
// An app registers a `Factory<Handle>` per component name (the RN `codegenNativeComponent` name)
// in `registry<Handle>()`, before or after the host starts. The component creates each node's view
// through its factory, re-feeds it on props changes (verbatim `NvBinValue` map bytes the factory
// decodes) and hands it an `Emit` that reports component events to the runtime as custom named
// events (name = the RN event prop, e.g. `onChange`; data = its `NvBinValue` payload). The name's
// hash is the node's `subtag`, so a name change remounts the node through the retained tree. On
// GTK and Qt the host adapter owns the returned views (it parents, places, detaches and frees
// them); on Windows the toolkit adapter parents, places and destroys the child HWNDs. Factories
// only release their own per-view state. Unregistered (or oversized) names get the toolkit's
// placeholder view and one diagnostic per name.
#pragma once

#include <nv/host/api.h>
#include <nv/host/component_registry.hpp>
#include <nv/host/xxh64.hpp>

#include "nv_native_component_policy.generated.h"
#include "nv_native_component_tables.generated.h"

#include <algorithm>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::native_component {

inline constexpr host::Key64 kTableKey{NV_TABLE_NATIVE_COMPONENT_KEY};
inline constexpr host::Key64 kPropsKind{NV_TABLE_NATIVE_COMPONENT_PROPS_RESOURCE_KIND};

/// Reports a component event: custom event `name` with `NvBinValue` payload `data` on the node.
using Emit = std::function<bool(std::string_view name, std::span<const uint8_t> data)>;

/// Text every host shows (and logs once per name) for a component no factory is registered for.
[[nodiscard]] inline std::string placeholder_label(std::string_view name) {
  std::string label = "Unregistered native component: ";
  label.append(name);
  return label;
}

/// An unpacked policy color (`r | g << 8 | b << 16 | a << 24`).
struct Rgba8 {
  uint8_t r, g, b, a;
};
[[nodiscard]] constexpr Rgba8 unpack_rgba(uint32_t packed) noexcept {
  return {static_cast<uint8_t>(packed), static_cast<uint8_t>(packed >> 8u), static_cast<uint8_t>(packed >> 16u),
          static_cast<uint8_t>(packed >> 24u)};
}
inline constexpr Rgba8 kPlaceholderFill = unpack_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA);
inline constexpr Rgba8 kPlaceholderStroke = unpack_rgba(NV_NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA);

/// The component name of the node at scene index `index` (empty when absent).
[[nodiscard]] inline std::string_view component_name(const host::SceneReader& scene, const host::TableReader& table,
                                                     uint32_t index) noexcept {
  const auto row = table.row_of_node(index);
  if (!row) return {};
  const auto span = table.str(*row, NV_TABLE_NATIVE_COMPONENT_COMPONENT);
  return span ? scene.text(span->offset, span->len).value_or(std::string_view()) : std::string_view();
}

/// Unwraps a `NativeComponentProps` `FlatResource` blob (`[u32 byte_len, payload, 0-pad to 4 B]`)
/// matching Rust `NativeComponentProps::validate` + `view` byte-for-byte.
[[nodiscard]] inline std::span<const uint8_t> decode_props_words(std::span<const uint8_t> blob) noexcept {
  if (blob.size() < 4u || (blob.size() & 3u) != 0u) return {};
  const uint32_t len = nv_load_u32_le(blob.data());
  if (len > NV_NATIVE_COMPONENT_MAX_PROPS_BYTES) return {};
  const size_t padded = (static_cast<size_t>(len) + 3u) & ~size_t{3u};
  if (blob.size() != 4u + padded) return {};
  for (size_t i = 4u + len; i < blob.size(); ++i) {
    if (blob[i] != 0u) return {};
  }
  return blob.subspan(4u, len);
}

/// Wraps raw `NvBinValue` props bytes into the 4-byte-aligned `FlatResource` wire layout
/// (`[u32 byte_len, payload, 0-pad to 4 B]`) produced by Rust `NativeComponentProps::write_words`.
[[nodiscard]] inline std::vector<uint8_t> encode_props_words(std::span<const uint8_t> raw) {
  if (raw.size() > NV_NATIVE_COMPONENT_MAX_PROPS_BYTES) return {};
  const size_t padded = (raw.size() + 3u) & ~size_t{3u};
  std::vector<uint8_t> out(4u + padded, 0u);
  nv_store_u32_le(out.data(), static_cast<uint32_t>(raw.size()));
  if (!raw.empty()) std::copy(raw.begin(), raw.end(), out.begin() + 4);
  return out;
}

/// Creates and updates the native views of one component name. `Parent` is the toolkit's parent
/// view (the root widget on GTK / Qt, the host `HWND` on Windows).
template <class Handle, class Parent = Handle>
class Factory {
 public:
  virtual ~Factory() = default;
  /// Creates the view for `props` under `parent`; `emit_fn` stays valid until `release`.
  [[nodiscard]] virtual Handle create(Parent parent, std::span<const uint8_t> props, Emit emit_fn) = 0;
  virtual void update(Handle view, std::span<const uint8_t> props) = 0;
  /// Drops per-view state before the host detaches and frees `view` (default: nothing).
  virtual void release(Handle) noexcept {}
  /// Where the node's NV children mount (default `Handle{}`: the host's own container).
  [[nodiscard]] virtual Handle child_container(Handle) const noexcept { return Handle{}; }
};

/// Thread-safe name → factory map.
template <class Handle, class Parent = Handle>
class Registry {
 public:
  using FactoryT = Factory<Handle, Parent>;

  /// Registers (or replaces) the factory of `name`; nodes mounted afterwards use it.
  void add(std::string name, std::shared_ptr<FactoryT> factory) {
    const std::lock_guard lock(mutex_);
    factories_.insert_or_assign(std::move(name), std::move(factory));
  }

  [[nodiscard]] std::shared_ptr<FactoryT> find(std::string_view name) const {
    if (name.empty() || name.size() > NV_NATIVE_COMPONENT_MAX_NAME_BYTES) return nullptr;
    const std::lock_guard lock(mutex_);
    const auto it = factories_.find(std::string(name));
    return it == factories_.end() ? nullptr : it->second;
  }

 private:
  mutable std::mutex mutex_;
  std::unordered_map<std::string, std::shared_ptr<FactoryT>> factories_;
};

/// The process-wide registry of a toolkit's view handle type.
template <class Handle, class Parent = Handle>
[[nodiscard]] Registry<Handle, Parent>& registry() {
  static Registry<Handle, Parent> instance;
  return instance;
}

/// `NativeViewComponent` of `nv.native_component` over toolkit adapter `Toolkit`, which provides:
///   using Host = …;    // copyable, outlives the views (e.g. the host pointer)
///   using Parent = …;  // what factories create views under
///   static Host host(SyncContext&) noexcept;
///   static Parent parent(SyncContext&) noexcept;
///   static bool send_event(Host, uint32_t node_id, std::string_view name, std::span<const uint8_t> data);
///   static Handle make_placeholder(SyncContext&, std::string_view label);
///   static void unmounted(Handle) noexcept;  // after `release` (destroy what the host does not own)
///   static void warn(std::string_view message) noexcept;
template <class Handle, class SyncContext, class Toolkit>
class Component : public host::NativeViewComponent<Handle, SyncContext> {
 public:
  using Parent = typename Toolkit::Parent;
  using RegistryT = Registry<Handle, Parent>;

  explicit Component(RegistryT& factories = registry<Handle, Parent>()) : factories_(factories) {}
  ~Component() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_NATIVE_COMPONENT_KEY; }

  /// The name's hash: a node whose component name changes is unmounted and remounted.
  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    const auto table = scene.find_table(kTableKey);
    return table ? static_cast<uint16_t>(host::xxh64(component_name(scene, *table, index))) : uint16_t{0};
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    for (const uint32_t nid : detached_owners) {
      binder.clear(nid);
      rows_.erase(nid);
    }
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, [&](uint32_t nid, bool) {
      const uint32_t idx = host::node_index(nid);
      const auto props_id = load_row(scene, table, nid, idx, resources);
      if (!props_id) {
        binder.clear(nid);
        return;
      }
      binder.set_one(nid, *props_id);
    });
  }

  void mount_batch(SyncContext& ctx, const host::SceneReader& scene, const host::SceneTables&,
                   std::span<host::MountItem<Handle>> items, host::ResourceLookup resources) override {
    const auto table = scene.find_table(kTableKey);
    for (auto& item : items) {
      if (table) (void)load_row(scene, *table, item.id, item.index, resources);
      if (item.handle != nullptr) *item.handle = create(ctx, item.id);
    }
  }

  void sync_batch(SyncContext&, const host::SceneReader&, const host::SceneTables&, const host::TableReader&,
                  std::span<const host::SyncItem<Handle>> items, std::span<const uint32_t>) override {
    for (const auto& item : items) {
      const auto live = views_.find(item.id);
      const auto row = rows_.find(item.id);
      if (live == views_.end() || row == rows_.end()) continue;
      View& v = live->second;
      if (v.name != row->second.name) {
        // A 16-bit subtag collision kept the node mounted across a rename.
        const std::string message = "nv.native_component: renamed node kept its view: " + row->second.name;
        if (warned_.insert(message).second) Toolkit::warn(message);
      } else if (v.factory && v.props != row->second.props) {
        v.props = row->second.props;
        v.factory->update(v.handle, v.props);
      }
    }
  }

  void unmount_batch(SyncContext&, std::span<host::UnmountItem<Handle>> items) override {
    for (const auto& item : items) release(item.id);
  }

  [[nodiscard]] Handle child_container(const Handle& view) const noexcept override {
    for (const auto& [_, v] : views_) {
      if (v.handle == view) return v.factory ? v.factory->child_container(view) : Handle{};
    }
    return Handle{};
  }

  void clear() noexcept override {
    while (!views_.empty()) release(views_.begin()->first);
    rows_.clear();
  }

  /// Number of live views (tests, diagnostics).
  [[nodiscard]] size_t live_views() const noexcept { return views_.size(); }

  /// Visits `fn(node_id, view)` for every live view (toolkits that place their own views).
  template <class Fn>
  void for_each_view(Fn&& fn) const {
    for (const auto& [nid, v] : views_) fn(nid, v.handle);
  }

 private:
  struct Row {
    std::string name;
    std::vector<uint8_t> props;
  };
  struct View {
    std::string name;
    std::vector<uint8_t> props;
    std::shared_ptr<Factory<Handle, Parent>> factory;  // null: placeholder
    Handle handle{};
  };

  std::optional<uint32_t> load_row(const host::SceneReader& scene, const host::TableReader& table, uint32_t nid,
                                   uint32_t idx, host::ResourceLookup resources) {
    const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
    if (!row) {
      rows_.erase(nid);
      return std::nullopt;
    }
    Row& r = rows_[nid];
    r.name = std::string(component_name(scene, table, idx));
    const uint32_t props_id = table.resource(*row, NV_TABLE_NATIVE_COMPONENT_PROPS).value_or(0u);
    const auto bytes = decode_props_words(resources.get(props_id, kPropsKind));
    r.props.assign(bytes.begin(), bytes.end());
    return props_id;
  }

  Handle create(SyncContext& ctx, uint32_t nid) {
    release(nid);
    const Row& row = rows_[nid];
    View v{row.name, row.props, factories_.find(row.name), Handle{}};
    if (v.factory) {
      const typename Toolkit::Host host = Toolkit::host(ctx);
      v.handle = v.factory->create(Toolkit::parent(ctx), v.props,
                                   [host, nid](std::string_view name, std::span<const uint8_t> data) {
                                     return Toolkit::send_event(host, nid, name, data);
                                   });
    } else {
      const std::string label = placeholder_label(row.name);
      if (warned_.insert(row.name).second) Toolkit::warn(label);
      v.handle = Toolkit::make_placeholder(ctx, label);
    }
    const Handle handle = v.handle;
    views_.insert_or_assign(nid, std::move(v));
    return handle;
  }

  void release(uint32_t nid) noexcept {
    const auto it = views_.find(nid);
    if (it == views_.end()) return;
    View v = std::move(it->second);
    views_.erase(it);
    if (v.factory) v.factory->release(v.handle);
    Toolkit::unmounted(v.handle);
  }

  RegistryT& factories_;
  std::unordered_map<uint32_t, Row> rows_;
  std::unordered_map<uint32_t, View> views_;
  std::unordered_set<std::string> warned_;
};

}  // namespace nv::native_component
