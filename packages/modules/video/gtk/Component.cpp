// `nv.video_player` GTK4 component: a `GtkSessionViewComponent` mounting a `GtkPicture` bound to
// the GStreamer session's `GdkPaintable` wrapped in `NvFramedVideoPaintable` for full `Framing`.
#include <nv/video/gtk/component.hpp>

#include <nv/gtk/session_view.hpp>
#include <nv/media_fit/placement.hpp>
#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>

#include <memory>
#include <utility>

struct _NvFramedVideoPaintable {
  GObject parent_instance;
  GdkPaintable* source;
  gulong inv_contents_id;
  gulong inv_size_id;
  nv::media_fit::Framing framing;
};

G_DECLARE_FINAL_TYPE(NvFramedVideoPaintable, nv_framed_video_paintable, NV, FRAMED_VIDEO_PAINTABLE,
                     GObject)

namespace {

void on_source_inv_contents(GdkPaintable*, gpointer data) {
  gdk_paintable_invalidate_contents(GDK_PAINTABLE(data));
}

void on_source_inv_size(GdkPaintable*, gpointer data) {
  gdk_paintable_invalidate_size(GDK_PAINTABLE(data));
}

void framed_video_snapshot(GdkPaintable* paintable, GdkSnapshot* gdk_snapshot, double width,
                           double height) {
  auto* self = NV_FRAMED_VIDEO_PAINTABLE(paintable);
  if (self->source == nullptr) return;
  const int nat_w = gdk_paintable_get_intrinsic_width(self->source);
  const int nat_h = gdk_paintable_get_intrinsic_height(self->source);
  if (nat_w <= 0 || nat_h <= 0) {
    gdk_paintable_snapshot(self->source, gdk_snapshot, width, height);
    return;
  }
  const auto placed = nv::media_fit::compute_placement(
      0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height), static_cast<float>(nat_w),
      static_cast<float>(nat_h), self->framing);
  if (!placed) return;
  GtkSnapshot* snap = GTK_SNAPSHOT(gdk_snapshot);
  const graphene_rect_t clip =
      GRAPHENE_RECT_INIT(placed->dst_x, placed->dst_y, placed->dst_w, placed->dst_h);
  const graphene_point_t origin = GRAPHENE_POINT_INIT(placed->image_x, placed->image_y);
  gtk_snapshot_push_clip(snap, &clip);
  gtk_snapshot_save(snap);
  gtk_snapshot_translate(snap, &origin);
  gdk_paintable_snapshot(self->source, gdk_snapshot, placed->image_w, placed->image_h);
  gtk_snapshot_restore(snap);
  gtk_snapshot_pop(snap);
}

int framed_video_intrinsic_w(GdkPaintable* p) {
  auto* self = NV_FRAMED_VIDEO_PAINTABLE(p);
  return self->source != nullptr ? gdk_paintable_get_intrinsic_width(self->source) : 0;
}

int framed_video_intrinsic_h(GdkPaintable* p) {
  auto* self = NV_FRAMED_VIDEO_PAINTABLE(p);
  return self->source != nullptr ? gdk_paintable_get_intrinsic_height(self->source) : 0;
}

void framed_video_paintable_init(GdkPaintableInterface* iface) {
  iface->snapshot = framed_video_snapshot;
  iface->get_intrinsic_width = framed_video_intrinsic_w;
  iface->get_intrinsic_height = framed_video_intrinsic_h;
}

}  // namespace

G_DEFINE_FINAL_TYPE_WITH_CODE(NvFramedVideoPaintable, nv_framed_video_paintable, G_TYPE_OBJECT,
                              G_IMPLEMENT_INTERFACE(GDK_TYPE_PAINTABLE,
                                                    framed_video_paintable_init))

static void nv_framed_video_paintable_finalize(GObject* object) {
  auto* self = NV_FRAMED_VIDEO_PAINTABLE(object);
  if (self->source != nullptr) {
    if (self->inv_contents_id != 0u) g_signal_handler_disconnect(self->source, self->inv_contents_id);
    if (self->inv_size_id != 0u) g_signal_handler_disconnect(self->source, self->inv_size_id);
    g_clear_object(&self->source);
  }
  G_OBJECT_CLASS(nv_framed_video_paintable_parent_class)->finalize(object);
}

static void nv_framed_video_paintable_class_init(NvFramedVideoPaintableClass* klass) {
  G_OBJECT_CLASS(klass)->finalize = nv_framed_video_paintable_finalize;
}

static void nv_framed_video_paintable_init(NvFramedVideoPaintable* self) {
  self->source = nullptr;
  self->inv_contents_id = 0u;
  self->inv_size_id = 0u;
  self->framing = nv::media_fit::Framing{NV_IMAGE_FIT_CONTAIN};
}

namespace nv::video_gtk {

namespace {

GtkContentFit to_gtk_fit(uint32_t fit) noexcept {
  switch (fit) {
    case NV_IMAGE_FIT_COVER: return GTK_CONTENT_FIT_COVER;
    case NV_IMAGE_FIT_FILL: return GTK_CONTENT_FIT_FILL;
    case NV_IMAGE_FIT_SCALE_DOWN: return GTK_CONTENT_FIT_SCALE_DOWN;
    default: return GTK_CONTENT_FIT_CONTAIN;
  }
}

bool needs_framed_paintable(const nv::media_fit::Framing& f) noexcept {
  return !f.is_plain() || f.fit == NV_IMAGE_FIT_NONE;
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
    update_picture_framing(view, row.framing);
  }
  static bool attach(const std::shared_ptr<Registry>& registry, uint32_t session, GtkWidget* view,
                     const Row& row) noexcept {
    return attach_session_picture(registry, session, view, row.framing);
  }
  static void detach(const std::shared_ptr<Registry>& registry, uint32_t session,
                     GtkWidget* view) noexcept {
    detach_session_picture(registry, session, view);
  }
};

}  // namespace

void update_picture_framing(GtkWidget* picture, const nv::media_fit::Framing& framing) noexcept {
  if (picture == nullptr || !GTK_IS_PICTURE(picture)) return;
  GdkPaintable* cur = gtk_picture_get_paintable(GTK_PICTURE(picture));
  if (needs_framed_paintable(framing)) {
    gtk_picture_set_content_fit(GTK_PICTURE(picture), GTK_CONTENT_FIT_FILL);
    if (cur == nullptr) return;
    if (NV_IS_FRAMED_VIDEO_PAINTABLE(cur)) {
      auto* fp = NV_FRAMED_VIDEO_PAINTABLE(cur);
      if (!(fp->framing == framing)) {
        fp->framing = framing;
        gdk_paintable_invalidate_contents(cur);
      }
      return;
    }
    auto* fp = NV_FRAMED_VIDEO_PAINTABLE(g_object_new(nv_framed_video_paintable_get_type(), nullptr));
    fp->source = GDK_PAINTABLE(g_object_ref(cur));
    fp->framing = framing;
    fp->inv_contents_id = g_signal_connect(fp->source, "invalidate-contents",
                                           G_CALLBACK(on_source_inv_contents), fp);
    fp->inv_size_id = g_signal_connect(fp->source, "invalidate-size",
                                       G_CALLBACK(on_source_inv_size), fp);
    gtk_picture_set_paintable(GTK_PICTURE(picture), GDK_PAINTABLE(fp));
    g_object_unref(fp);
  } else {
    if (cur != nullptr && NV_IS_FRAMED_VIDEO_PAINTABLE(cur)) {
      GdkPaintable* raw = NV_FRAMED_VIDEO_PAINTABLE(cur)->source;
      if (raw != nullptr) g_object_ref(raw);
      gtk_picture_set_paintable(GTK_PICTURE(picture), raw);
      if (raw != nullptr) g_object_unref(raw);
    }
    gtk_picture_set_content_fit(GTK_PICTURE(picture), to_gtk_fit(framing.fit));
  }
}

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
  if (attach_session_picture(registry_, session_id, picture_,
                             nv::media_fit::Framing{nv::video_cxx::video_fit_to_image_fit(fit)})) {
    session_id_ = session_id;
    return true;
  }
  return false;
}

void NvVideo::set_fit(uint32_t fit) noexcept {
  if (picture_) {
    update_picture_framing(picture_,
                           nv::media_fit::Framing{nv::video_cxx::video_fit_to_image_fit(fit)});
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
