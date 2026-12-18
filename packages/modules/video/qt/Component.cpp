// `nv.video_player` Qt 6 Widgets component: a `QtSessionViewComponent` whose container hosts the
// session's `QVideoWidget`.
#include <nv/video/qt/component.hpp>

#include <nv/qt/session_view.hpp>
#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>

#include <memory>
#include <utility>

namespace nv::video_qt {

namespace {

struct VideoViewTraits : nv::qt::QtSessionViewContainer {
  using Registry = QtVideoRegistry;
  using Row = nv::video_cxx::VideoPlayerRowState;
  static constexpr uint64_t kTableKey = NV_TABLE_VIDEO_PLAYER_KEY;

  static std::shared_ptr<Registry> shared_registry() { return video_qt::shared_registry(); }
  static bool read_row(const host::SceneReader& scene, const host::TableReader& table,
                       uint32_t index, Row& row) {
    return nv::video_cxx::read_player_row(scene, table, index, row);
  }
  static bool attach(const std::shared_ptr<Registry>& registry, uint32_t session, QWidget* view,
                     const Row& row) noexcept {
    return attach_session_widget(registry, session, view, row.fit);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     QWidget* view) noexcept {
    detach_session_widget(registry, session, view);
  }
};

}  // namespace

std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_video_component(
    std::shared_ptr<QtVideoRegistry> registry) {
  return std::make_unique<nv::qt::QtSessionViewComponent<VideoViewTraits>>(std::move(registry));
}

}  // namespace nv::video_qt
