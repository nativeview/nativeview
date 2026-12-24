// `nv.video_player` GTK4 component: a `GtkSessionViewComponent` mounting a `GtkPicture` bound to
// the GStreamer session's `GdkPaintable`.
#include <nv/video/gtk/component.hpp>

#include <nv/gtk/session_view.hpp>
#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>

#include <memory>
#include <utility>

namespace nv::video_gtk {

namespace {

GtkContentFit to_gtk_fit(uint32_t fit) noexcept {
  switch (fit) {
    case NV_VIDEO_RESIZE_MODE_COVER: return GTK_CONTENT_FIT_COVER;
    case NV_VIDEO_RESIZE_MODE_FILL: return GTK_CONTENT_FIT_FILL;
    default: return GTK_CONTENT_FIT_CONTAIN;
  }
}

struct VideoViewTraits : nv::gtk::GtkSessionViewContainer {
  using Registry = GtkVideoRegistry;
  using Row = nv::video_cxx::VideoPlayerRowState;
  static constexpr uint64_t kTableKey = NV_TABLE_VIDEO_PLAYER_KEY;

  static std::shared_ptr<Registry> shared_registry() { return video_gtk::shared_registry(); }
  static GtkWidget* mount(View& view) noexcept {
    GtkWidget* pic = gtk_picture_new();
    gtk_picture_set_content_fit(GTK_PICTURE(pic), GTK_CONTENT_FIT_CONTAIN);
    gtk_picture_set_can_shrink(GTK_PICTURE(pic), TRUE);
    return track(view, pic);
  }
  static bool read_row(const host::SceneReader& scene, const host::TableReader& table,
                       uint32_t index, Row& row) {
    return nv::video_cxx::read_player_row(scene, table, index, row);
  }
  static void apply_row(GtkWidget* view, const Row& row) noexcept {
    gtk_picture_set_content_fit(GTK_PICTURE(view), to_gtk_fit(row.fit));
  }
  static bool attach(const std::shared_ptr<Registry>& registry, uint32_t session, GtkWidget* view,
                     const Row&) noexcept {
    return attach_session_picture(registry, session, view);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     GtkWidget* view) noexcept {
    detach_session_picture(registry, session, view);
  }
};

}  // namespace

NvVideo::NvVideo(std::shared_ptr<GtkVideoRegistry> registry)
    : registry_(registry ? std::move(registry) : shared_registry()) {
  picture_ = gtk_picture_new();
  if (picture_) {
    g_object_ref_sink(picture_);
    gtk_picture_set_content_fit(GTK_PICTURE(picture_), GTK_CONTENT_FIT_CONTAIN);
    gtk_picture_set_can_shrink(GTK_PICTURE(picture_), TRUE);
  }
}

NvVideo::~NvVideo() {
  detach();
  if (picture_) {
    g_object_unref(picture_);
    picture_ = nullptr;
  }
}

bool NvVideo::attach(uint32_t session_id, uint32_t fit) noexcept {
  set_fit(fit);
  if (session_id == session_id_) {
    return session_id_ != 0;
  }
  detach();
  if (session_id == 0 || !picture_) return false;
  if (attach_session_picture(registry_, session_id, picture_)) {
    session_id_ = session_id;
    return true;
  }
  return false;
}

void NvVideo::set_fit(uint32_t fit) noexcept {
  if (picture_) {
    gtk_picture_set_content_fit(GTK_PICTURE(picture_), to_gtk_fit(fit));
  }
}

void NvVideo::detach() noexcept {
  if (session_id_ != 0 && picture_) {
    detach_session_picture(registry_, session_id_, picture_);
  }
  session_id_ = 0;
}

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_video_component(
    std::shared_ptr<GtkVideoRegistry> registry) {
  return std::make_unique<nv::gtk::GtkSessionViewComponent<VideoViewTraits>>(std::move(registry));
}

}  // namespace nv::video_gtk
