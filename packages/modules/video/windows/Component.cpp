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
    return attach_session_hwnd(registry, session, hwnd, row.framing);
  }
  static void update(const std::shared_ptr<Registry>& registry, uint32_t session, const Row& row,
                     const nv::win::WinSessionViewBounds&) noexcept {
    update_session_video(registry, session, row.framing);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     void* hwnd) noexcept {
    detach_session_hwnd(registry, session, hwnd);
  }
};

}  // namespace

NvVideo::NvVideo(void* host_hwnd, std::shared_ptr<WinVideoRegistry> registry)
    : registry_(registry ? std::move(registry) : shared_registry()), hwnd_(host_hwnd) {}

NvVideo::~NvVideo() { detach(); }

bool NvVideo::attach(uint32_t session_id, uint32_t fit) noexcept {
  if (session_id == session_id_) {
    if (session_id_ != 0) update(fit);
    return session_id_ != 0;
  }
  detach();
  if (session_id == 0 || !hwnd_) return false;
  if (attach_session_hwnd(registry_, session_id, hwnd_, fit)) {
    session_id_ = session_id;
    return true;
  }
  return false;
}

void NvVideo::update(uint32_t fit) noexcept {
  if (session_id_ != 0) {
    update_session_video(registry_, session_id_, fit);
  }
}

void NvVideo::detach() noexcept {
  if (session_id_ != 0 && hwnd_) {
    detach_session_hwnd(registry_, session_id_, hwnd_);
  }
  session_id_ = 0;
}

std::unique_ptr<nv::win::WinNativeViewComponent> make_video_component(
    std::shared_ptr<WinVideoRegistry> registry) {
  return std::make_unique<nv::win::WinSessionViewComponent<VideoViewTraits>>(std::move(registry));
}

}  // namespace nv::video_windows
