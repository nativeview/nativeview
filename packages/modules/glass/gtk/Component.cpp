// `nv.glass` GTK4 `NativeViewComponent`: GSK backdrop blur + saturation tint wash + dual-angle
// linear-gradient specular rim highlight behind an unblurred `GtkFixed` child container.
#include <nv/glass/gtk/component.hpp>

#include <nv/host/core_resources.hpp>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::glass_gtk {

namespace {

[[nodiscard]] GdkRGBA to_gdk_rgba(host::Rgba c) noexcept {
  return GdkRGBA{
      static_cast<float>(c.r()) / 255.0f,
      static_cast<float>(c.g()) / 255.0f,
      static_cast<float>(c.b()) / 255.0f,
      static_cast<float>(c.a()) / 255.0f,
  };
}

struct PodGlassState {
  uint8_t variant;
  uint8_t glass_flags;
  uint8_t has_tint;
  uint32_t tint_packed;
  float refraction;
  float specular;
  float corner_radius;
  float visual_radius;
  uint8_t corner_curve;
  float opacity;
  uint8_t visible;
};

[[nodiscard]] PodGlassState to_pod(const glass_cxx::GlassSurfaceState& s) noexcept {
  return PodGlassState{
      .variant = static_cast<uint8_t>(s.row.variant),
      .glass_flags = s.row.glass_flags,
      .has_tint = s.row.tint.has_value() ? uint8_t{1u} : uint8_t{0u},
      .tint_packed = s.row.tint.has_value() ? s.row.tint->packed : 0u,
      .refraction = s.row.refraction,
      .specular = s.row.specular,
      .corner_radius = s.row.corner_radius,
      .visual_radius = s.visual_radius,
      .corner_curve = s.corner_curve,
      .opacity = s.opacity,
      .visible = s.visible ? uint8_t{1u} : uint8_t{0u},
  };
}

[[nodiscard]] glass_cxx::GlassSurfaceState from_pod(const PodGlassState& p) noexcept {
  glass_cxx::GlassSurfaceState s{};
  s.row.variant = glass_cxx::decode_variant(p.variant);
  s.row.glass_flags = p.glass_flags;
  if (p.has_tint != 0u) s.row.tint = host::Rgba{p.tint_packed};
  s.row.refraction = p.refraction;
  s.row.specular = p.specular;
  s.row.corner_radius = p.corner_radius;
  s.visual_radius = p.visual_radius;
  s.corner_curve = p.corner_curve;
  s.opacity = p.opacity;
  s.visible = p.visible != 0u;
  return s;
}

struct NvGtkGlassWidget {
  GtkWidget parent_instance;
  GtkWidget* child_fixed;
  PodGlassState state;
};

struct NvGtkGlassWidgetClass {
  GtkWidgetClass parent_class;
};

G_DEFINE_TYPE(NvGtkGlassWidget, nv_gtk_glass_widget, GTK_TYPE_WIDGET)

void nv_gtk_glass_widget_dispose(GObject* object) {
  auto* self = reinterpret_cast<NvGtkGlassWidget*>(object);
  g_clear_pointer(&self->child_fixed, gtk_widget_unparent);
  G_OBJECT_CLASS(nv_gtk_glass_widget_parent_class)->dispose(object);
}

void nv_gtk_glass_widget_measure(GtkWidget*, GtkOrientation, int, int* minimum, int* natural,
                                 int* minimum_baseline, int* natural_baseline) {
  if (minimum != nullptr) *minimum = 0;
  if (natural != nullptr) *natural = 0;
  if (minimum_baseline != nullptr) *minimum_baseline = -1;
  if (natural_baseline != nullptr) *natural_baseline = -1;
}

void nv_gtk_glass_widget_size_allocate(GtkWidget* widget, int width, int height, int baseline) {
  auto* self = reinterpret_cast<NvGtkGlassWidget*>(widget);
  if (self->child_fixed != nullptr && gtk_widget_should_layout(self->child_fixed)) {
    gtk_widget_allocate(self->child_fixed, width, height, baseline, nullptr);
  }
}

void nv_gtk_glass_widget_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
  auto* self = reinterpret_cast<NvGtkGlassWidget*>(widget);
  const int w = gtk_widget_get_width(widget);
  const int h = gtk_widget_get_height(widget);
  if (w > 0 && h > 0) {
    snapshot_glass_surface(snapshot, from_pod(self->state), static_cast<float>(w), static_cast<float>(h));
  }
  if (self->child_fixed != nullptr) {
    gtk_widget_snapshot_child(widget, self->child_fixed, snapshot);
  }
}

void nv_gtk_glass_widget_class_init(NvGtkGlassWidgetClass* klass) {
  G_OBJECT_CLASS(klass)->dispose = &nv_gtk_glass_widget_dispose;
  GTK_WIDGET_CLASS(klass)->measure = &nv_gtk_glass_widget_measure;
  GTK_WIDGET_CLASS(klass)->size_allocate = &nv_gtk_glass_widget_size_allocate;
  GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_glass_widget_snapshot;
}

void nv_gtk_glass_widget_init(NvGtkGlassWidget* self) {
  self->state = to_pod(glass_cxx::GlassSurfaceState{});
  self->child_fixed = gtk_fixed_new();
  gtk_widget_set_parent(self->child_fixed, GTK_WIDGET(self));
}

GtkWidget* nv_gtk_glass_widget_new() {
  return GTK_WIDGET(g_object_new(nv_gtk_glass_widget_get_type(), nullptr));
}

class GtkGlassComponent final : public nv::gtk::GtkNativeViewComponent {
 public:
  ~GtkGlassComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GLASS_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    if (widget == nullptr || !G_TYPE_CHECK_INSTANCE_TYPE(widget, nv_gtk_glass_widget_get_type())) return nullptr;
    return reinterpret_cast<NvGtkGlassWidget*>(widget)->child_fixed;
  }

  void mount_batch(nv::gtk::GtkNativeSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      GtkWidget* w = nv_gtk_glass_widget_new();
      entries_[it.id] = w;
      *it.handle = w;
    }
  }

  void sync_batch(nv::gtk::GtkNativeSyncContext&, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) entries_.erase(id);
    for (const auto& it : items) {
      GtkWidget* w = it.handle != nullptr ? *it.handle : nullptr;
      if (w == nullptr || !G_TYPE_CHECK_INSTANCE_TYPE(w, nv_gtk_glass_widget_get_type())) continue;
      const auto row_idx = table.row_of_node(it.index);
      if (!row_idx) continue;
      const auto next = glass_cxx::GlassSurfaceState::read_node(scene, tables, table, it.index, *row_idx);
      if (!next) continue;
      auto* gw = reinterpret_cast<NvGtkGlassWidget*>(w);
      if (!(from_pod(gw->state) == *next)) {
        gw->state = to_pod(*next);
        gtk_widget_set_opacity(w, static_cast<double>(next->opacity));
        gtk_widget_queue_draw(w);
      }
    }
  }

  void unmount_batch(nv::gtk::GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    for (const auto& it : items) entries_.erase(it.id);
  }

  void clear() noexcept override { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, GtkWidget*> entries_;
};

}  // namespace

void snapshot_glass_surface(GtkSnapshot* snapshot, const glass_cxx::GlassSurfaceState& state,
                            float width, float height) noexcept {
  if (snapshot == nullptr || !state.has_effect()) return;
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return;

  const glass_cxx::GlassOptics optics = state.row.optics();
  const graphene_rect_t bounds = GRAPHENE_RECT_INIT(0.0f, 0.0f, width, height);
  const float r = state.clamped_radius(width, height);
  GskRoundedRect rr{};
  gsk_rounded_rect_init_from_rect(&rr, &bounds, r);

  gtk_snapshot_push_rounded_clip(snapshot, &rr);
  if (optics.blur_sigma > 0.0f) {
    gtk_snapshot_push_blur(snapshot, static_cast<double>(optics.blur_sigma * 2.0f));
    const GdkRGBA wash{1.0f, 1.0f, 1.0f, std::clamp(optics.base_tint_alpha + 0.08f, 0.05f, 0.45f)};
    gtk_snapshot_append_color(snapshot, &wash, &bounds);
    gtk_snapshot_pop(snapshot);
  }
  if (const auto tint = state.row.effective_tint()) {
    const GdkRGBA tc = to_gdk_rgba(*tint);
    gtk_snapshot_append_color(snapshot, &tc, &bounds);
  }
  gtk_snapshot_pop(snapshot);

  // Dual-angle specular rim border highlight (top-left key, bottom-right fill).
  if (optics.specular > 0.01f) {
    const float border_w[4] = {1.25f, 1.25f, 1.25f, 1.25f};
    const GdkRGBA key_c{1.0f, 1.0f, 1.0f, std::clamp(0.72f * optics.specular, 0.0f, 0.95f)};
    const GdkRGBA fill_c{1.0f, 1.0f, 1.0f, std::clamp(0.42f * optics.specular, 0.0f, 0.72f)};
    const GdkRGBA border_colors[4] = {key_c, fill_c, fill_c, key_c};
    gtk_snapshot_append_border(snapshot, &rr, border_w, border_colors);
  }
}

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_glass_component() {
  return std::make_unique<GtkGlassComponent>();
}

GlassWidget::GlassWidget() : widget_(nv_gtk_glass_widget_new()) {
  if (widget_ != nullptr) {
    g_object_ref_sink(widget_);
  }
}

GlassWidget::~GlassWidget() {
  if (widget_ != nullptr) {
    g_object_unref(widget_);
    widget_ = nullptr;
  }
}

GtkWidget* GlassWidget::child_container() const noexcept {
  if (widget_ == nullptr) return nullptr;
  return reinterpret_cast<NvGtkGlassWidget*>(widget_)->child_fixed;
}

void GlassWidget::set_state(const glass_cxx::GlassSurfaceState& state) noexcept {
  if (widget_ == nullptr) return;
  auto* gw = reinterpret_cast<NvGtkGlassWidget*>(widget_);
  if (!(from_pod(gw->state) == state)) {
    gw->state = to_pod(state);
    gtk_widget_set_opacity(widget_, static_cast<double>(state.opacity));
    gtk_widget_set_visible(widget_, state.visible ? TRUE : FALSE);
    gtk_widget_queue_draw(widget_);
  }
}

}  // namespace nv::glass_gtk
