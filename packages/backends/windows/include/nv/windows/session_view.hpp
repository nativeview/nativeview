// `WinSessionViewComponent<Traits>`: the Windows `WinNativeViewComponent` + `WinNativeChildHook`
// for a table whose rows bind a Direct-FFI session (`row.session_id`) to a child `STATIC` HWND the
// session renders into (video player, web view). The component owns the HWND per node, keeps it
// on the node's frame, and attaches / updates / detaches the session as the row changes.
//
// `Traits` supplies:
//   using Registry; using Row;                       // `Row::session_id` (`uint32_t`)
//   static constexpr uint64_t kTableKey;
//   static std::shared_ptr<Registry> shared_registry();
//   static bool read_row(const SceneReader&, const TableReader&, uint32_t index, Row&);
//   static bool attach(const std::shared_ptr<Registry>&, uint32_t session, void* hwnd,
//                      const Row&, const WinSessionViewBounds&);
//   static void update(const std::shared_ptr<Registry>&, uint32_t session, const Row&,
//                      const WinSessionViewBounds&);
//   static void detach(const std::shared_ptr<Registry>&, uint32_t session, void* hwnd);
#pragma once

#include <nv/windows/component.hpp>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <memory>
#include <span>
#include <unordered_map>
#include <utility>

namespace nv::win {

/// Device-pixel size and visibility of a session view's child HWND.
struct WinSessionViewBounds {
  int width = 0;
  int height = 0;
  bool visible = false;
};

template <class Traits>
class WinSessionViewComponent final : public WinNativeViewComponent, public WinNativeChildHook {
 public:
  using Registry = typename Traits::Registry;
  using Row = typename Traits::Row;

  explicit WinSessionViewComponent(std::shared_ptr<Registry> registry)
      : registry_(registry ? std::move(registry) : Traits::shared_registry()) {}

  ~WinSessionViewComponent() override {
    detach_native_children();
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return Traits::kTableKey; }

  void mount_batch(WinNativeSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<WinNativeViewHandle>> items,
                   host::ResourceLookup) override {
    for (auto& it : items) {
      entries_.try_emplace(it.id);
      if (it.handle != nullptr) *it.handle = WinNativeViewHandle{nullptr};
    }
  }

  void sync_batch(WinNativeSyncContext&, const host::SceneReader& scene, const host::SceneTables&,
                  const host::TableReader& table,
                  std::span<const host::SyncItem<WinNativeViewHandle>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) erase_entry(id);
    for (const auto& it : items) (void)Traits::read_row(scene, table, it.index, entries_[it.id].row);
  }

  void unmount_batch(WinNativeSyncContext&,
                     std::span<host::UnmountItem<WinNativeViewHandle>> items) override {
    for (const auto& it : items) erase_entry(it.id);
  }

  void clear() noexcept override {
    for (auto& [_, e] : entries_) teardown_hwnd(e);
    entries_.clear();
  }

  void sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree& tree) override {
#if defined(_WIN32)
    HWND parent = static_cast<HWND>(ctx.parent_hwnd);
    if (parent == nullptr || !::IsWindow(parent)) return;
    const float scale =
        (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? std::clamp(ctx.scale, 0.25f, 16.0f) : 1.0f;

    for (auto it = entries_.begin(); it != entries_.end();) {
      if (tree.find(it->first) == nullptr) {
        teardown_hwnd(it->second);
        it = entries_.erase(it);
      } else {
        ++it;
      }
    }

    for (auto& [id, e] : entries_) {
      const auto frame = tree.frame_of(id);
      if (!frame) continue;
      if (e.hwnd == nullptr) {
        HWND child = ::CreateWindowExW(0, L"STATIC", L"",
                                       WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 0, 0,
                                       parent, nullptr, ::GetModuleHandleW(nullptr), nullptr);
        if (child == nullptr) continue;
        e.hwnd = child;
      }
      HWND child = static_cast<HWND>(e.hwnd);
      const int x = static_cast<int>(std::lround(frame->rect.x * scale));
      const int y = static_cast<int>(std::lround(frame->rect.y * scale));
      WinSessionViewBounds bounds;
      bounds.width = std::max(0, static_cast<int>(std::lround(frame->rect.width * scale)));
      bounds.height = std::max(0, static_cast<int>(std::lround(frame->rect.height * scale)));
      bounds.visible = frame->visible && frame->opacity > 0.0f && bounds.width > 0 && bounds.height > 0;
      ::MoveWindow(child, x, y, bounds.width, bounds.height, TRUE);
      ::ShowWindow(child, bounds.visible ? SW_SHOWNA : SW_HIDE);
      tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});
      bind(e, bounds);
    }
#else
    (void)ctx;
    (void)tree;
#endif
  }

  void detach_native_children() noexcept override {
    for (auto& [_, e] : entries_) teardown_hwnd(e);
  }

 private:
  struct Entry {
    Row row{};
    uint32_t bound_session = 0u;
    void* hwnd = nullptr;
  };

  void bind(Entry& e, const WinSessionViewBounds& bounds) noexcept {
    if (e.bound_session != 0u && e.bound_session != e.row.session_id) {
      Traits::detach(registry_, e.bound_session, e.hwnd);
      e.bound_session = 0u;
    }
    if (e.row.session_id == 0u) return;
    if (e.bound_session == e.row.session_id) {
      Traits::update(registry_, e.bound_session, e.row, bounds);
    } else if (Traits::attach(registry_, e.row.session_id, e.hwnd, e.row, bounds)) {
      e.bound_session = e.row.session_id;
    }
  }

  void teardown_hwnd(Entry& e) noexcept {
    if (e.bound_session != 0u) {
      if (e.hwnd != nullptr) Traits::detach(registry_, e.bound_session, e.hwnd);
      e.bound_session = 0u;
    }
#if defined(_WIN32)
    if (e.hwnd != nullptr && ::IsWindow(static_cast<HWND>(e.hwnd))) {
      ::DestroyWindow(static_cast<HWND>(e.hwnd));
    }
#endif
    e.hwnd = nullptr;
  }

  void erase_entry(uint32_t id) noexcept {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    teardown_hwnd(it->second);
    entries_.erase(it);
  }

  std::shared_ptr<Registry> registry_;
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::win
