#include <nv/splash/gtk/overlay.hpp>

#if NV_HAVE_GTK4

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

GtkSplashOverlay::GtkSplashOverlay(
    NvSplashLinuxHost* core, GtkOverlay* overlay, const GtkSplashConfig& config)
    : core_(core), overlay_(overlay), config_(config) {
  if (core_ == nullptr || overlay_ == nullptr) return;

  (void)nv_splash_linux_configure(
      core_,
      config_.background_rgba,
      config_.dark_background_rgba,
      config_.image_width_dp,
      config_.hold_manual ? 1u : 0u);

  update_reduced_motion();

  if (GtkSettings* settings = gtk_settings_get_default(); settings != nullptr) {
    gboolean prefer_dark = FALSE;
    g_object_get(settings, "gtk-application-prefer-dark-theme", &prefer_dark, nullptr);
    dark_mode_ = (prefer_dark != FALSE);
  }

  container_ = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  gtk_widget_set_hexpand(container_, TRUE);
  gtk_widget_set_vexpand(container_, TRUE);
  gtk_widget_set_halign(container_, GTK_ALIGN_FILL);
  gtk_widget_set_valign(container_, GTK_ALIGN_FILL);
  gtk_widget_add_css_class(container_, "nv-splash-overlay");

  const std::string& chosen_image =
      (dark_mode_ && !config_.dark_image_path.empty()) ? config_.dark_image_path : config_.image_path;
  if (!chosen_image.empty()) {
    icon_widget_ = gtk_picture_new_for_filename(chosen_image.c_str());
    gtk_picture_set_content_fit(GTK_PICTURE(icon_widget_), GTK_CONTENT_FIT_CONTAIN);
    gtk_widget_set_size_request(
        icon_widget_, static_cast<int>(config_.image_width_dp), static_cast<int>(config_.image_width_dp));
    gtk_widget_set_halign(icon_widget_, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(icon_widget_, GTK_ALIGN_CENTER);
    gtk_widget_set_hexpand(icon_widget_, TRUE);
    gtk_widget_set_vexpand(icon_widget_, TRUE);
    gtk_widget_add_css_class(icon_widget_, "nv-splash-icon");
    gtk_box_append(GTK_BOX(container_), icon_widget_);
  }

  css_provider_ = gtk_css_provider_new();
  if (GdkDisplay* display = gtk_widget_get_display(GTK_WIDGET(overlay_)); display != nullptr) {
    gtk_style_context_add_provider_for_display(
        display, GTK_STYLE_PROVIDER(css_provider_), GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  }
  apply_css(1.0);

  gtk_overlay_add_overlay(overlay_, container_);
  attached_ = true;

  NvSplashLinuxPresenter presenter{};
  presenter.user_data = this;
  presenter.on_hide_start = &GtkSplashOverlay::on_hide_start_cb;
  presenter.on_hide_complete = &GtkSplashOverlay::on_hide_complete_cb;
  presenter.on_query_metrics = &GtkSplashOverlay::on_query_metrics_cb;
  nv_splash_linux_set_presenter(core_, &presenter);
}

GtkSplashOverlay::~GtkSplashOverlay() {
  if (core_ != nullptr) {
    nv_splash_linux_set_presenter(core_, nullptr);
  }
  detach_widgets();
}

void GtkSplashOverlay::dismiss_immediately() noexcept {
  detach_widgets();
  if (core_ != nullptr) {
    (void)nv_splash_linux_complete_hide(core_);
  }
}

void GtkSplashOverlay::update_reduced_motion() noexcept {
  if (core_ == nullptr) return;
  bool animations_enabled = true;
  if (GtkSettings* settings = gtk_settings_get_default(); settings != nullptr) {
    gboolean enabled = TRUE;
    g_object_get(settings, "gtk-enable-animations", &enabled, nullptr);
    animations_enabled = (enabled != FALSE);
  }
  nv_splash_linux_set_reduced_motion(core_, animations_enabled ? 0u : 1u);
}

void GtkSplashOverlay::apply_css(double scale) {
  if (css_provider_ == nullptr) return;
  char bg[64];
  format_rgba_css(dark_mode_ ? config_.dark_background_rgba : config_.background_rgba, bg, sizeof(bg));
  char css[384];
  std::snprintf(
      css,
      sizeof(css),
      ".nv-splash-overlay { background-color: %s; }\n"
      ".nv-splash-icon { transform: scale(%.4f); }\n",
      bg,
      scale);
  gtk_css_provider_load_from_string(css_provider_, css);
}

void GtkSplashOverlay::detach_widgets() noexcept {
  if (tick_id_ != 0u && container_ != nullptr) {
    gtk_widget_remove_tick_callback(container_, tick_id_);
    tick_id_ = 0u;
  }
  if (attached_ && overlay_ != nullptr && container_ != nullptr) {
    gtk_overlay_remove_overlay(overlay_, container_);
    attached_ = false;
  }
  container_ = nullptr;
  icon_widget_ = nullptr;
  if (css_provider_ != nullptr) {
    if (overlay_ != nullptr) {
      if (GdkDisplay* display = gtk_widget_get_display(GTK_WIDGET(overlay_)); display != nullptr) {
        gtk_style_context_remove_provider_for_display(display, GTK_STYLE_PROVIDER(css_provider_));
      }
    }
    g_object_unref(css_provider_);
    css_provider_ = nullptr;
  }
}

void GtkSplashOverlay::apply_sample(const NvSplashExitSample& sample) {
  if (container_ == nullptr) return;
  gtk_widget_set_opacity(container_, static_cast<double>(sample.opacity));
  if (icon_widget_ != nullptr) {
    apply_css(static_cast<double>(sample.scale));
  }
}

void GtkSplashOverlay::start_animation(uint8_t /*kind*/, uint32_t /*duration_ms*/, uint32_t /*scale_x1000*/) {
  if (!attached_ || container_ == nullptr) return;
  if (tick_id_ != 0u) {
    gtk_widget_remove_tick_callback(container_, tick_id_);
    tick_id_ = 0u;
  }
  tick_id_ = gtk_widget_add_tick_callback(container_, &GtkSplashOverlay::on_tick_cb, this, nullptr);
}

void GtkSplashOverlay::on_hide_start_cb(
    void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  auto* self = static_cast<GtkSplashOverlay*>(user_data);
  if (self != nullptr) {
    self->start_animation(kind, duration_ms, scale_x1000);
  }
}

void GtkSplashOverlay::on_hide_complete_cb(void* user_data) {
  auto* self = static_cast<GtkSplashOverlay*>(user_data);
  if (self != nullptr) {
    self->detach_widgets();
  }
}

int GtkSplashOverlay::on_query_metrics_cb(void* user_data, NvSplashMetricsData* out_metrics) {
  auto* self = static_cast<GtkSplashOverlay*>(user_data);
  if (self == nullptr || out_metrics == nullptr || self->overlay_ == nullptr) return 0;

  out_metrics->viewport_width = static_cast<float>(gtk_widget_get_width(GTK_WIDGET(self->overlay_)));
  out_metrics->viewport_height = static_cast<float>(gtk_widget_get_height(GTK_WIDGET(self->overlay_)));
  out_metrics->has_icon_rect = 0u;
  out_metrics->icon_x = 0.0f;
  out_metrics->icon_y = 0.0f;
  out_metrics->icon_width = 0.0f;
  out_metrics->icon_height = 0.0f;

  if (self->attached_ && self->icon_widget_ != nullptr) {
    graphene_rect_t bounds{};
    if (gtk_widget_compute_bounds(self->icon_widget_, GTK_WIDGET(self->overlay_), &bounds) != FALSE) {
      out_metrics->has_icon_rect = 1u;
      out_metrics->icon_x = bounds.origin.x;
      out_metrics->icon_y = bounds.origin.y;
      out_metrics->icon_width = bounds.size.width;
      out_metrics->icon_height = bounds.size.height;
    }
  }
  return 1;
}

gboolean GtkSplashOverlay::on_tick_cb(GtkWidget* /*widget*/, GdkFrameClock* /*clock*/, gpointer user_data) {
  auto* self = static_cast<GtkSplashOverlay*>(user_data);
  if (self == nullptr || self->core_ == nullptr) return G_SOURCE_REMOVE;

  NvSplashExitSample sample{};
  if (nv_splash_linux_tick(self->core_, &sample) != NV_SPLASH_OK) {
    self->tick_id_ = 0u;
    self->detach_widgets();
    return G_SOURCE_REMOVE;
  }
  self->apply_sample(sample);
  if (sample.finished != 0u) {
    self->tick_id_ = 0u;
    self->detach_widgets();
    return G_SOURCE_REMOVE;
  }
  return G_SOURCE_CONTINUE;
}

}  // namespace nv::splash::gtk_host

#endif  // NV_HAVE_GTK4
