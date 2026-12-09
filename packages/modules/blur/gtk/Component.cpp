// `nv.blur_surface` GTK4 `NativeViewComponent` plugin: custom `GtkWidget` emitting native GSK
// `gtk_snapshot_push_blur` + rounded/squircle clip + tint backdrop behind an unblurred child
// `GtkFixed` container so foreground children stay sharp.
#include <nv/blur/gtk/component.hpp>

#include <nv/host/core_resources.hpp>
#include <nv/paint_helpers.hpp>

#include <bit>
#include <cmath>
#include <memory>
#include <type_traits>
#include <unordered_map>

namespace nv::blur_gtk {

namespace {

[[nodiscard]] GdkRGBA to_gdk_rgba(host::Rgba c) noexcept {
  return GdkRGBA{
      static_cast<float>(c.r()) / 255.0f,
      static_cast<float>(c.g()) / 255.0f,
      static_cast<float>(c.b()) / 255.0f,
      static_cast<float>(c.a()) / 255.0f,
  };
}

#if GTK_CHECK_VERSION(4, 14, 0)
[[nodiscard]] GskPath* build_squircle_path(float width, float height, float radius) noexcept {
  GskPathBuilder* pb = gsk_path_builder_new();
  host::emit_continuous_rrect(
      0.0f, 0.0f, width, height, radius,
      [pb](float x, float y) { gsk_path_builder_move_to(pb, x, y); },
      [pb](float x, float y) { gsk_path_builder_line_to(pb, x, y); },
      [pb](float c1x, float c1y, float c2x, float c2y, float x, float y) {
        gsk_path_builder_cubic_to(pb, c1x, c1y, c2x, c2y, x, y);
      },
      [pb]() { gsk_path_builder_close(pb); });
  return gsk_path_builder_free_to_path(pb);
}
#endif

struct PodBlurState {
  uint8_t material;
  float intensity;
  uint8_t has_tint;
  uint32_t tint_packed;
  float border_radius;
  uint8_t corner_curve;
  float opacity;
  uint8_t visible;
};
static_assert(std::is_trivially_copyable_v<PodBlurState>);
static_assert(std::is_trivially_destructible_v<PodBlurState>);

[[nodiscard]] PodBlurState to_pod(const blur_cxx::BlurSurfaceState& s) noexcept {
  return PodBlurState{
      .material = static_cast<uint8_t>(s.row.material),
      .intensity = s.row.intensity,
      .has_tint = s.row.tint.has_value() ? uint8_t{1u} : uint8_t{0u},
      .tint_packed = s.row.tint.has_value() ? s.row.tint->packed : 0u,
      .border_radius = s.border_radius,
      .corner_curve = s.corner_curve,
      .opacity = s.opacity,
      .visible = s.visible ? uint8_t{1u} : uint8_t{0u},
  };
}

[[nodiscard]] blur_cxx::BlurSurfaceState from_pod(const PodBlurState& p) noexcept {
  blur_cxx::BlurSurfaceState s{};
  s.row.material = blur_cxx::decode_material(p.material);
  s.row.intensity = p.intensity;
  if (p.has_tint != 0u) {
    s.row.tint = host::Rgba{p.tint_packed};
  }
  s.border_radius = p.border_radius;
  s.corner_curve = p.corner_curve;
  s.opacity = p.opacity;
  s.visible = p.visible != 0u;
  return s;
}

struct NvGtkBlurWidget {
  GtkWidget parent_instance;
  GtkWidget* child_fixed;
  PodBlurState state;
};

struct NvGtkBlurWidgetClass {
  GtkWidgetClass parent_class;
};

G_DEFINE_TYPE(NvGtkBlurWidget, nv_gtk_blur_widget, GTK_TYPE_WIDGET)

void nv_gtk_blur_widget_dispose(GObject* object) {
  auto* self = reinterpret_cast<NvGtkBlurWidget*>(object);
  g_clear_pointer(&self->child_fixed, gtk_widget_unparent);
  G_OBJECT_CLASS(nv_gtk_blur_widget_parent_class)->dispose(object);
}

void nv_gtk_blur_widget_measure(GtkWidget*, GtkOrientation, int, int* minimum, int* natural,
                                int* minimum_baseline, int* natural_baseline) {
  if (minimum != nullptr) *minimum = 0;
  if (natural != nullptr) *natural = 0;
  if (minimum_baseline != nullptr) *minimum_baseline = -1;
  if (natural_baseline != nullptr) *natural_baseline = -1;
}

void nv_gtk_blur_widget_size_allocate(GtkWidget* widget, int width, int height, int baseline) {
  auto* self = reinterpret_cast<NvGtkBlurWidget*>(widget);
  if (self->child_fixed != nullptr && gtk_widget_should_layout(self->child_fixed)) {
    gtk_widget_allocate(self->child_fixed, width, height, baseline, nullptr);
  }
}

void nv_gtk_blur_widget_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
  auto* self = reinterpret_cast<NvGtkBlurWidget*>(widget);
  const int w = gtk_widget_get_width(widget);
  const int h = gtk_widget_get_height(widget);
  if (w > 0 && h > 0) {
    snapshot_blur_surface(snapshot, from_pod(self->state), static_cast<float>(w), static_cast<float>(h));
  }
  if (self->child_fixed != nullptr) {
    gtk_widget_snapshot_child(widget, self->child_fixed, snapshot);
  }
}

void nv_gtk_blur_widget_class_init(NvGtkBlurWidgetClass* klass) {
  G_OBJECT_CLASS(klass)->dispose = &nv_gtk_blur_widget_dispose;
  GTK_WIDGET_CLASS(klass)->measure = &nv_gtk_blur_widget_measure;
  GTK_WIDGET_CLASS(klass)->size_allocate = &nv_gtk_blur_widget_size_allocate;
  GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_blur_widget_snapshot;
}

void nv_gtk_blur_widget_init(NvGtkBlurWidget* self) {
  self->state = to_pod(blur_cxx::BlurSurfaceState{});
  self->child_fixed = gtk_fixed_new();
  gtk_widget_set_parent(self->child_fixed, GTK_WIDGET(self));
}

GtkWidget* nv_gtk_blur_widget_new() {
  return GTK_WIDGET(g_object_new(nv_gtk_blur_widget_get_type(), nullptr));
}

class GtkBlurComponent final : public nv::gtk::GtkNativeViewComponent {
 public:
  ~GtkBlurComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BLUR_SURFACE_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    if (widget == nullptr || !G_TYPE_CHECK_INSTANCE_TYPE(widget, nv_gtk_blur_widget_get_type())) {
      return nullptr;
    }
    return reinterpret_cast<NvGtkBlurWidget*>(widget)->child_fixed;
  }

  void mount_batch(nv::gtk::GtkNativeSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      // Detach any prior weak pointer for `it.id` before overwriting to prevent write-after-free.
      remove_entry(it.id);
      GtkWidget* w = nv_gtk_blur_widget_new();
      auto entry = std::make_unique<Entry>();
      entry->id = it.id;
      entry->attach_weak(w);
      entries_.insert_or_assign(it.id, std::move(entry));
      *it.handle = w;
    }
  }

  void sync_batch(nv::gtk::GtkNativeSyncContext&, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) remove_entry(id);
    for (const auto& it : items) {
      GtkWidget* w = it.handle != nullptr ? *it.handle : nullptr;
      if (w == nullptr || !G_TYPE_CHECK_INSTANCE_TYPE(w, nv_gtk_blur_widget_get_type())) continue;
      const auto row_idx = table.row_of_node(it.index);
      if (!row_idx) continue;
      const auto next = blur_cxx::BlurSurfaceState::read_node(scene, tables, table, it.index, *row_idx);
      if (!next) continue;
      auto* blur_w = reinterpret_cast<NvGtkBlurWidget*>(w);
      if (!(from_pod(blur_w->state) == *next)) {
        blur_w->state = to_pod(*next);
        // Apply node opacity once at the GtkWidget level (idempotent with `NvGtkHost::apply_node`).
        gtk_widget_set_opacity(w, static_cast<double>(next->opacity));
        gtk_widget_queue_draw(w);
      }
    }
  }

  void unmount_batch(nv::gtk::GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    for (const auto& it : items) remove_entry(it.id);
  }

  void clear() noexcept override {
    entries_.clear();
  }

 private:
  struct Entry {
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;

    Entry() = default;
    Entry(const Entry&) = delete;
    Entry& operator=(const Entry&) = delete;
    ~Entry() noexcept { detach_weak(); }

    void attach_weak(GtkWidget* w) noexcept {
      detach_weak();
      widget = w;
      if (widget != nullptr) {
        g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&widget));
      }
    }

    void detach_weak() noexcept {
      if (widget != nullptr) {
        g_object_remove_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&widget));
        widget = nullptr;
      }
    }
  };

  void remove_entry(uint32_t id) noexcept {
    entries_.erase(id);
  }

  std::unordered_map<uint32_t, std::unique_ptr<Entry>> entries_;
};

}  // namespace

void snapshot_blur_surface(GtkSnapshot* snapshot, const blur_cxx::BlurSurfaceState& state,
                           float width, float height) noexcept {
  if (snapshot == nullptr || !state.has_effect()) return;
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return;

  const float blur_radius = state.blur_radius_px();
  const auto tint = state.effective_tint();
  if (blur_radius <= 0.0f && !tint.has_value()) return;

  const graphene_rect_t bounds = GRAPHENE_RECT_INIT(0.0f, 0.0f, width, height);
  const float corner_radius = state.clamped_radius(width, height);

  bool used_mask = false;
  if (corner_radius > 0.0f) {
#if GTK_CHECK_VERSION(4, 14, 0)
    if (state.is_continuous_corners()) {
      GskPath* path = build_squircle_path(width, height, corner_radius);
      if (path != nullptr) {
        const GdkRGBA opaque{1.0f, 1.0f, 1.0f, 1.0f};
        gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
        gtk_snapshot_append_fill(snapshot, path, GSK_FILL_RULE_WINDING, &opaque);
        gtk_snapshot_pop(snapshot);
        gsk_path_unref(path);
        used_mask = true;
      }
    }
#endif
    if (!used_mask) {
      GskRoundedRect rrect;
      gsk_rounded_rect_init_from_rect(&rrect, &bounds, corner_radius);
      gtk_snapshot_push_rounded_clip(snapshot, &rrect);
    }
  } else {
    gtk_snapshot_push_clip(snapshot, &bounds);
  }

  if (blur_radius > 0.0f) {
    // Emit a genuine GSK blur node (`GskBlurNode`) with the frosted material plate inside.
    // Node opacity is applied once on the `GtkWidget` via `gtk_widget_set_opacity`, so do not
    // multiply color alpha by `state.opacity` here.
    gtk_snapshot_push_blur(snapshot, static_cast<double>(blur_radius));
    const host::Rgba frost = blur_cxx::material_frost_tint(state.row.material, state.row.intensity);
    if (frost.a() > 0u) {
      const GdkRGBA gdk_frost = to_gdk_rgba(frost);
      gtk_snapshot_append_color(snapshot, &gdk_frost, &bounds);
    }
    gtk_snapshot_pop(snapshot);
  }

  if (tint.has_value()) {
    const GdkRGBA gdk_tint = to_gdk_rgba(*tint);
    gtk_snapshot_append_color(snapshot, &gdk_tint, &bounds);
  }

  gtk_snapshot_pop(snapshot);
}

std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_blur_component() {
  return std::make_unique<GtkBlurComponent>();
}

}  // namespace nv::blur_gtk
