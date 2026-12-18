// `nv.video_player` Windows component: a `WinSessionViewComponent` whose child HWND hosts the
// session's MFPlay renderer.
#include <nv/video/windows/component.hpp>

#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>
#include <nv/windows/session_view.hpp>

#include <memory>
#include <utility>

namespace nv::video_windows {

namespace {

struct VideoViewTraits {
  using Registry = WinVideoRegistry;
  using Row = nv::video_cxx::VideoPlayerRowState;
  static constexpr uint64_t kTableKey = NV_TABLE_VIDEO_PLAYER_KEY;

  static std::shared_ptr<Registry> shared_registry() { return video_windows::shared_registry(); }
  static bool read_row(const host::SceneReader& scene, const host::TableReader& table,
                       uint32_t index, Row& row) {
    return nv::video_cxx::read_player_row(scene, table, index, row);
  }
  static bool attach(const std::shared_ptr<Registry>& registry, uint32_t session, void* hwnd,
                     const Row& row, const nv::win::WinSessionViewBounds&) noexcept {
    return attach_session_hwnd(registry, session, hwnd, row.fit);
  }
  static void update(const std::shared_ptr<Registry>& registry, uint32_t session, const Row& row,
                     const nv::win::WinSessionViewBounds&) noexcept {
    update_session_video(registry, session, row.fit);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     void* hwnd) noexcept {
    detach_session_hwnd(registry, session, hwnd);
  }
};

}  // namespace

std::unique_ptr<nv::win::WinNativeViewComponent> make_video_component(
    std::shared_ptr<WinVideoRegistry> registry) {
  return std::make_unique<nv::win::WinSessionViewComponent<VideoViewTraits>>(std::move(registry));
}

}  // namespace nv::video_windows
