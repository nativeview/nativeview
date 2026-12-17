// `GdkPaintable` drawing one texture under a shared `nv::media_fit::Framing`: the whole texture at
// `compute_placement`'s `image_*` rect, clipped to its `dst_*` rect (GtkPicture's own content fits
// cannot crop or align).
#include <nv/image/gtk/paintable.hpp>

struct _NvFramedPaintable {
  GObject parent_instance;
  GdkTexture* texture;
  nv::media_fit::Framing framing;
  bool nearest;
};

G_DECLARE_FINAL_TYPE(NvFramedPaintable, nv_framed_paintable, NV, FRAMED_PAINTABLE, GObject)

namespace {

void snapshot(GdkPaintable* paintable, GdkSnapshot* gdk_snapshot, double width, double height) {
  auto* self = NV_FRAMED_PAINTABLE(paintable);
  if (self->texture == nullptr) return;
  const auto placed = nv::media_fit::compute_placement(
      0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height),
      static_cast<float>(gdk_texture_get_width(self->texture)),
      static_cast<float>(gdk_texture_get_height(self->texture)), self->framing);
  if (!placed) return;
  GtkSnapshot* snap = GTK_SNAPSHOT(gdk_snapshot);
  const graphene_rect_t clip = GRAPHENE_RECT_INIT(placed->dst_x, placed->dst_y, placed->dst_w, placed->dst_h);
  const graphene_rect_t bounds =
      GRAPHENE_RECT_INIT(placed->image_x, placed->image_y, placed->image_w, placed->image_h);
  gtk_snapshot_push_clip(snap, &clip);
#if GTK_CHECK_VERSION(4, 10, 0)
  gtk_snapshot_append_scaled_texture(
      snap, self->texture, self->nearest ? GSK_SCALING_FILTER_NEAREST : GSK_SCALING_FILTER_LINEAR, &bounds);
#else
  gtk_snapshot_append_texture(snap, self->texture, &bounds);
#endif
  gtk_snapshot_pop(snap);
}

int intrinsic_width(GdkPaintable* paintable) {
  auto* self = NV_FRAMED_PAINTABLE(paintable);
  return self->texture != nullptr ? gdk_texture_get_width(self->texture) : 0;
}

int intrinsic_height(GdkPaintable* paintable) {
  auto* self = NV_FRAMED_PAINTABLE(paintable);
  return self->texture != nullptr ? gdk_texture_get_height(self->texture) : 0;
}

void paintable_init(GdkPaintableInterface* iface) {
  iface->snapshot = snapshot;
  iface->get_intrinsic_width = intrinsic_width;
  iface->get_intrinsic_height = intrinsic_height;
}

}  // namespace

G_DEFINE_FINAL_TYPE_WITH_CODE(NvFramedPaintable, nv_framed_paintable, G_TYPE_OBJECT,
                              G_IMPLEMENT_INTERFACE(GDK_TYPE_PAINTABLE, paintable_init))

static void nv_framed_paintable_finalize(GObject* object) {
  g_clear_object(&NV_FRAMED_PAINTABLE(object)->texture);
  G_OBJECT_CLASS(nv_framed_paintable_parent_class)->finalize(object);
}

static void nv_framed_paintable_class_init(NvFramedPaintableClass* klass) {
  G_OBJECT_CLASS(klass)->finalize = nv_framed_paintable_finalize;
}

static void nv_framed_paintable_init(NvFramedPaintable* self) {
  self->texture = nullptr;
  self->framing = nv::media_fit::Framing{};
  self->nearest = false;
}

namespace nv::image_gtk {

GdkPaintable* framed_paintable_new(GdkTexture* texture, const nv::media_fit::Framing& framing, bool nearest) {
  auto* self = NV_FRAMED_PAINTABLE(g_object_new(nv_framed_paintable_get_type(), nullptr));
  self->texture = texture != nullptr ? GDK_TEXTURE(g_object_ref(texture)) : nullptr;
  self->framing = framing;
  self->nearest = nearest;
  return GDK_PAINTABLE(self);
}

bool is_framed_paintable(GdkPaintable* paintable) noexcept {
  return paintable != nullptr && NV_IS_FRAMED_PAINTABLE(paintable);
}

GdkTexture* framed_paintable_texture(GdkPaintable* paintable) noexcept {
  return is_framed_paintable(paintable) ? NV_FRAMED_PAINTABLE(paintable)->texture : nullptr;
}

void framed_paintable_set(GdkPaintable* paintable, const nv::media_fit::Framing& framing, bool nearest) noexcept {
  if (!is_framed_paintable(paintable)) return;
  auto* self = NV_FRAMED_PAINTABLE(paintable);
  if (self->framing == framing && self->nearest == nearest) return;
  self->framing = framing;
  self->nearest = nearest;
  gdk_paintable_invalidate_contents(paintable);
}

}  // namespace nv::image_gtk
