#include <nv/splash/gtk/overlay.hpp>

#if NV_HAVE_GTK4

#include <atomic>
#include <cmath>
#include <cstdio>

namespace nv::splash::gtk_host {

namespace {

void format_rgba_css(uint32_t rgba, char* buf, size_t buf_size) {
  const unsigned r = (rgba >> 24u) & 0xFFu;
  const unsigned g = (rgba >> 16u) & 0xFFu;
  const unsigned b = (rgba >> 8u) & 0xFFu;
  const double a = static_cast<double>(rgba & 0xFFu) / 255.0;
  std::snprintf(buf, buf_size, "rgba(%u, %u, %u, %.4f)", r, g, b, a);
}

}  // namespace

struct GtkSplashOverlay::SharedState {
  std::atomic<bool> alive{true};
  NvSplashLinuxHost* core = nullptr;
  GtkOverlay* overlay = nullptr;
  GtkWidget* container = nullptr;
  GtkWidget* icon_widget = nullptr;
  GtkCssProvider* css_provider = nullptr;
  GtkSplashConfig config{};
  guint tick_id = 0u;
  bool attached = false;
  bool dark_mode = false;
  double last_css_scale = -1.0;

  void apply_css_if_needed(double scale) {
    if (css_provider == nullptr) return;
    if (last_css_scale >= 0.0 && std::fabs(scale - last_css_scale) < 1e-4) {
      return;
    }
    last_css_scale = scale;
    char bg[64];
    format_rgba_css(dark_mode ? config.dark_background_rgba : config.background_rgba, bg, sizeof(bg));
    char css[384];
    std::snprintf(
        css,
        sizeof(css),
        ".nv-splash-overlay { background-color: %s; }\n"
        ".nv-splash-icon { transform: scale(%.4f); }\n",
        bg,
        scale);
    gtk_css_provider_load_from_string(css_provider, css);
  }

  void push_geometry_on_main() noexcept {
    if (!alive.load(std::memory_order_acquire) || core == nullptr || overlay == nullptr) return;
    const float vw = static_cast<float>(gtk_widget_get_width(GTK_WIDGET(overlay)));
    const float vh = static_cast<float>(gtk_widget_get_height(GTK_WIDGET(overlay)));
    uint8_t has_rect = 0u;
    float ix = 0.0f;
    float iy = 0.0f;
    float iw = 0.0f;
    float ih = 0.0f;
    if (attached && icon_widget != nullptr) {
      graphene_rect_t bounds{};
      if (gtk_widget_compute_bounds(icon_widget, GTK_WIDGET(overlay), &bounds) != FALSE) {
        has_rect = 1u;
        ix = bounds.origin.x;
        iy = bounds.origin.y;
        iw = bounds.size.width;
        ih = bounds.size.height;
      }
    }
    (void)nv_splash_linux_set_geometry(core, vw, vh, has_rect, ix, iy, iw, ih);
  }

  void detach_widgets_on_main() noexcept {
    if (tick_id != 0u && container != nullptr) {
      gtk_widget_remove_tick_callback(container, tick_id);
      tick_id = 0u;
    }
    if (attached && overlay != nullptr && container != nullptr) {
      gtk_overlay_remove_overlay(overlay, container);
      attached = false;
    }
    container = nullptr;
    icon_widget = nullptr;
    if (css_provider != nullptr) {
      if (overlay != nullptr) {
        if (GdkDisplay* display = gtk_widget_get_display(GTK_WIDGET(overlay)); display != nullptr) {
          gtk_style_context_remove_provider_for_display(display, GTK_STYLE_PROVIDER(css_provider));
        }
      }
      g_object_unref(css_provider);
      css_provider = nullptr;
    }
  }

  void apply_sample_on_main(const NvSplashExitSample& sample) {
    if (container == nullptr) return;
    gtk_widget_set_opacity(container, static_cast<double>(sample.opacity));
    if (icon_widget != nullptr) {
      apply_css_if_needed(static_cast<double>(sample.scale));
    }
  }

  void start_animation_on_main() {
    if (!alive.load(std::memory_order_acquire) || !attached || container == nullptr) return;
    if (tick_id != 0u) {
      gtk_widget_remove_tick_callback(container, tick_id);
      tick_id = 0u;
    }
    tick_id = gtk_widget_add_tick_callback(container, &GtkSplashOverlay::on_tick_cb, this, nullptr);
  }
};

namespace {

struct IdleStatePayload {
  std::shared_ptr<GtkSplashOverlay::SharedState> state;
};

void destroy_idle_payload(gpointer data) {
  delete static_cast<IdleStatePayload*>(data);
}

}  // namespace

GtkSplashOverlay::GtkSplashOverlay(
    NvSplashLinuxHost* core, GtkOverlay* overlay, const GtkSplashConfig& config)
    : state_(std::make_shared<SharedState>()) {
  state_->core = core;
  state_->overlay = overlay;
  state_->config = config;
  if (core == nullptr || overlay == nullptr) return;

  (void)nv_splash_linux_configure(
      core,
      config.background_rgba,
      config.dark_background_rgba,
      config.image_width_dp,
      config.hold_manual ? 1u : 0u);

  if (GtkSettings* settings = gtk_settings_get_default(); settings != nullptr) {
    gboolean enabled = TRUE;
    g_object_get(settings, "gtk-enable-animations", &enabled, nullptr);
    nv_splash_linux_set_reduced_motion(core, enabled != FALSE ? 0u : 1u);

    gboolean prefer_dark = FALSE;
    g_object_get(settings, "gtk-application-prefer-dark-theme", &prefer_dark, nullptr);
    state_->dark_mode = (prefer_dark != FALSE);
  }

  state_->container = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  gtk_widget_set_hexpand(state_->container, TRUE);
  gtk_widget_set_vexpand(state_->container, TRUE);
  gtk_widget_set_halign(state_->container, GTK_ALIGN_FILL);
  gtk_widget_set_valign(state_->container, GTK_ALIGN_FILL);
  gtk_widget_add_css_class(state_->container, "nv-splash-overlay");

  const std::string& chosen_image =
      (state_->dark_mode && !config.dark_image_path.empty()) ? config.dark_image_path : config.image_path;
  if (!chosen_image.empty()) {
    state_->icon_widget = gtk_picture_new_for_filename(chosen_image.c_str());
    gtk_picture_set_content_fit(GTK_PICTURE(state_->icon_widget), GTK_CONTENT_FIT_CONTAIN);
    gtk_widget_set_size_request(
        state_->icon_widget,
        static_cast<int>(config.image_width_dp),
        static_cast<int>(config.image_width_dp));
    gtk_widget_set_halign(state_->icon_widget, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(state_->icon_widget, GTK_ALIGN_CENTER);
    gtk_widget_set_hexpand(state_->icon_widget, TRUE);
    gtk_widget_set_vexpand(state_->icon_widget, TRUE);
    gtk_widget_add_css_class(state_->icon_widget, "nv-splash-icon");
    gtk_box_append(GTK_BOX(state_->container), state_->icon_widget);
  }

  state_->css_provider = gtk_css_provider_new();
  if (GdkDisplay* display = gtk_widget_get_display(GTK_WIDGET(overlay)); display != nullptr) {
    gtk_style_context_add_provider_for_display(
        display, GTK_STYLE_PROVIDER(state_->css_provider), GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  }
  state_->apply_css_if_needed(1.0);

  gtk_overlay_add_overlay(overlay, state_->container);
  state_->attached = true;
  state_->push_geometry_on_main();

  g_idle_add_full(
      G_PRIORITY_DEFAULT_IDLE,
      &GtkSplashOverlay::on_idle_sync_geometry,
      new IdleStatePayload{state_},
      &destroy_idle_payload);

  NvSplashLinuxPresenter presenter{};
  presenter.user_data = this;
  presenter.on_hide_start = &GtkSplashOverlay::on_hide_start_cb;
  presenter.on_hide_complete = &GtkSplashOverlay::on_hide_complete_cb;
  presenter.on_query_metrics = nullptr;  // Geometry is pushed on the GTK main thread.
  nv_splash_linux_set_presenter(core, &presenter);
}

GtkSplashOverlay::~GtkSplashOverlay() {
  state_->alive.store(false, std::memory_order_release);
  if (state_->core != nullptr) {
    // Blocks until any in-flight off-thread callback returns before destroying `this`.
    nv_splash_linux_set_presenter(state_->core, nullptr);
  }
  state_->detach_widgets_on_main();
}

void GtkSplashOverlay::sync_geometry() noexcept {
  state_->push_geometry_on_main();
}

void GtkSplashOverlay::dismiss_immediately() noexcept {
  state_->detach_widgets_on_main();
  if (state_->core != nullptr) {
    (void)nv_splash_linux_complete_hide(state_->core);
  }
}

bool GtkSplashOverlay::is_attached() const noexcept {
  return state_->attached;
}

void GtkSplashOverlay::on_hide_start_cb(
    void* user_data, uint8_t /*kind*/, uint32_t /*duration_ms*/, uint32_t /*scale_x1000*/) {
  auto* self = static_cast<GtkSplashOverlay*>(user_data);
  if (self == nullptr || !self->state_->alive.load(std::memory_order_acquire)) return;
  g_idle_add_full(
      G_PRIORITY_HIGH_IDLE,
      &GtkSplashOverlay::on_idle_hide_start,
      new IdleStatePayload{self->state_},
      &destroy_idle_payload);
}

void GtkSplashOverlay::on_hide_complete_cb(void* user_data) {
  auto* self = static_cast<GtkSplashOverlay*>(user_data);
  if (self == nullptr || !self->state_->alive.load(std::memory_order_acquire)) return;
  g_idle_add_full(
      G_PRIORITY_HIGH_IDLE,
      &GtkSplashOverlay::on_idle_hide_complete,
      new IdleStatePayload{self->state_},
      &destroy_idle_payload);
}

gboolean GtkSplashOverlay::on_idle_hide_start(gpointer data) {
  auto* payload = static_cast<IdleStatePayload*>(data);
  if (payload != nullptr && payload->state != nullptr &&
      payload->state->alive.load(std::memory_order_acquire)) {
    payload->state->start_animation_on_main();
  }
  return G_SOURCE_REMOVE;
}

gboolean GtkSplashOverlay::on_idle_hide_complete(gpointer data) {
  auto* payload = static_cast<IdleStatePayload*>(data);
  if (payload != nullptr && payload->state != nullptr &&
      payload->state->alive.load(std::memory_order_acquire)) {
    payload->state->detach_widgets_on_main();
  }
  return G_SOURCE_REMOVE;
}

gboolean GtkSplashOverlay::on_idle_sync_geometry(gpointer data) {
  auto* payload = static_cast<IdleStatePayload*>(data);
  if (payload != nullptr && payload->state != nullptr &&
      payload->state->alive.load(std::memory_order_acquire)) {
    payload->state->push_geometry_on_main();
  }
  return G_SOURCE_REMOVE;
}

gboolean GtkSplashOverlay::on_tick_cb(GtkWidget* /*widget*/, GdkFrameClock* /*clock*/, gpointer user_data) {
  auto* st = static_cast<SharedState*>(user_data);
  if (st == nullptr || !st->alive.load(std::memory_order_acquire) || st->core == nullptr) {
    return G_SOURCE_REMOVE;
  }

  st->push_geometry_on_main();
  NvSplashExitSample sample{};
  if (nv_splash_linux_tick(st->core, &sample) != NV_SPLASH_OK) {
    st->tick_id = 0u;
    st->detach_widgets_on_main();
    return G_SOURCE_REMOVE;
  }
  st->apply_sample_on_main(sample);
  if (sample.finished != 0u) {
    st->tick_id = 0u;
    st->detach_widgets_on_main();
    return G_SOURCE_REMOVE;
  }
  return G_SOURCE_CONTINUE;
}

}  // namespace nv::splash::gtk_host

#endif  // NV_HAVE_GTK4
