// NV host runtime: `SessionViewComponent<Handle, Ctx, Traits>`, the `NativeViewComponent` for a
// table whose rows bind a Direct-FFI session (`row.session_id`) to a native container the session
// renders into (video player, web view) on toolkits that mount the container eagerly (GTK4, Qt 6
// Widgets). Each node owns one container; the component attaches the row's session to it,
// re-binds when the row names another session, and detaches on unmount or when the toolkit
// destroyed the container.
//
// `Traits` supplies:
//   using Registry; using Row;                       // `Row::session_id` (`uint32_t`)
//   using View;                                      // pinned weak holder of the container
//   static constexpr uint64_t kTableKey;
//   static std::shared_ptr<Registry> shared_registry();
//   static Handle mount(View&);                      // creates the container, tracks it in `View`
//   static Handle get(const View&) noexcept;         // the container, or null once destroyed
//   static void release(View&) noexcept;            // stops tracking the container
//   static bool read_row(const SceneReader&, const TableReader&, uint32_t index, Row&);
//   static void apply_row(Handle, const Row&) noexcept;   // row presentation on the container
//   static bool attach(const std::shared_ptr<Registry>&, uint32_t session, Handle, const Row&);
//   static void detach(const std::shared_ptr<Registry>&, uint32_t session, Handle) noexcept;
#pragma once

#include "component_registry.hpp"

#include <cstdint>
#include <memory>
#include <span>
#include <unordered_map>
#include <utility>

namespace nv::host {

template <class Handle, class Ctx, class Traits>
class SessionViewComponent final : public NativeViewComponent<Handle, Ctx> {
 public:
  using Registry = typename Traits::Registry;
  using Row = typename Traits::Row;

  explicit SessionViewComponent(std::shared_ptr<Registry> registry)
      : registry_(registry ? std::move(registry) : Traits::shared_registry()) {}

  ~SessionViewComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return Traits::kTableKey; }

  void mount_batch(Ctx&, const SceneReader&, const SceneTables&, std::span<MountItem<Handle>> items,
                   ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<Entry>();
      *it.handle = Traits::mount(entry->view);
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(Ctx&, const SceneReader& scene, const SceneTables&, const TableReader& table,
                  std::span<const SyncItem<Handle>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    Row row{};
    for (const auto& it : items) {
      const auto found = entries_.find(it.id);
      if (found == entries_.end() || !found->second) continue;
      Entry& e = *found->second;
      const Handle view = Traits::get(e.view);
      if (view == nullptr || !Traits::read_row(scene, table, it.index, row)) continue;
      Traits::apply_row(view, row);
      if (e.bound_session != 0u && e.bound_session != row.session_id) {
        Traits::detach(registry_, e.bound_session, view);
        e.bound_session = 0u;
      }
      if (row.session_id != 0u && Traits::attach(registry_, row.session_id, view, row)) {
        e.bound_session = row.session_id;
      }
    }
  }

  void unmount_batch(Ctx&, std::span<UnmountItem<Handle>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
  }

  void clear() noexcept override {
    for (auto& [_, e] : entries_) detach_entry(*e);
    entries_.clear();
  }

 private:
  struct Entry {
    typename Traits::View view{};
    uint32_t bound_session = 0u;
  };

  void detach_entry(Entry& e) noexcept {
    if (e.bound_session != 0u) {
      if (const Handle view = Traits::get(e.view); view != nullptr) {
        Traits::detach(registry_, e.bound_session, view);
      }
      e.bound_session = 0u;
    }
    Traits::release(e.view);
  }

  void teardown_entry(uint32_t id) noexcept {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    detach_entry(*it->second);
    entries_.erase(it);
  }

  std::shared_ptr<Registry> registry_;
  std::unordered_map<uint32_t, std::unique_ptr<Entry>> entries_;
};

}  // namespace nv::host
