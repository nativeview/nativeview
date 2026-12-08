// `nv.web_view` Windows `WinNativeViewComponent` + `WinNativeChildHook` HWND host plugin.
#include <nv/webview/windows/component.hpp>

#include <nv/webview/helpers.hpp>
#include <nv/webview/nv_webview_tables.generated.h>
#include <nv/windows/visual_tree.hpp>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>
#include <utility>

namespace nv::webview_windows {

namespace {

using nv::webview_cxx::WebViewRowState;
using nv::win::NvWinVisualTree;
using nv::win::WinNativeChildHook;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;

class WinWebViewComponent final : public WinNativeViewComponent, public WinNativeChildHook {
 public:
  struct Entry {
    WebViewRowState row{};
    uint32_t bound_session = 0u;
    void* hwnd = nullptr;
  };

  explicit WinWebViewComponent(std::shared_ptr<WinWebViewRegistry> registry)
      : registry_(registry ? std::move(registry) : shared_registry()) {}

  ~WinWebViewComponent() override {
    detach_native_children();
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_WEB_VIEW_KEY; }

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
    for (const auto& it : items) {
      Entry& e = entries_[it.id];
      (void)nv::webview_cxx::read_view_row(scene, table, it.index, e.row);
    }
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
      const int w = std::max(0, static_cast<int>(std::lround(frame->rect.width * scale)));
      const int h = std::max(0, static_cast<int>(std::lround(frame->rect.height * scale)));
      const bool vis = frame->visible && frame->opacity > 0.0f && w > 0 && h > 0;
      ::MoveWindow(child, x, y, w, h, TRUE);
      ::ShowWindow(child, vis ? SW_SHOWNA : SW_HIDE);
      tree.set_native_view_handle(id, WinNativeViewHandle{e.hwnd});

      if (e.bound_session != 0u && e.bound_session != e.row.session_id) {
        detach_session_hwnd(registry_, e.bound_session, e.hwnd);
        e.bound_session = 0u;
      }
      if (e.row.session_id != 0u) {
        if (e.bound_session != e.row.session_id) {
          if (attach_session_hwnd(registry_, e.row.session_id, e.hwnd, w, h, vis)) {
            e.bound_session = e.row.session_id;
          }
        } else {
          update_session_bounds(registry_, e.bound_session, w, h, vis);
        }
      }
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
  void teardown_hwnd(Entry& e) noexcept {
    if (e.bound_session != 0u) {
      if (e.hwnd != nullptr) {
        detach_session_hwnd(registry_, e.bound_session, e.hwnd);
      }
      e.bound_session = 0u;
    }
#if defined(_WIN32)
    if (e.hwnd != nullptr) {
      HWND w = static_cast<HWND>(e.hwnd);
      if (::IsWindow(w)) ::DestroyWindow(w);
      e.hwnd = nullptr;
    }
#else
    e.hwnd = nullptr;
#endif
  }

  void erase_entry(uint32_t id) noexcept {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    teardown_hwnd(it->second);
    entries_.erase(it);
  }

  std::shared_ptr<WinWebViewRegistry> registry_;
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace

std::unique_ptr<WinNativeViewComponent> make_webview_component(
    std::shared_ptr<WinWebViewRegistry> registry) {
  return std::make_unique<WinWebViewComponent>(std::move(registry));
}

}  // namespace nv::webview_windows
