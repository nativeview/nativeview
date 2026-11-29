#include "NveLinkingGtk.hpp"

#include <nve/linking/linking_validate.hpp>

#include <utility>

namespace nve::linking_gtk {

GtkLinkingHost::GtkLinkingHost(GtkWindow* parent) { g_weak_ref_init(&parent_ref_, parent); }

GtkLinkingHost::~GtkLinkingHost() { g_weak_ref_clear(&parent_ref_); }

void GtkLinkingHost::set_parent_window(GtkWindow* parent) noexcept {
  g_weak_ref_set(&parent_ref_, parent);
}

void GtkLinkingHost::set_event_sink(NveDirectEventSink sink, NveSurfaceToken target) noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  event_sink_ = sink;
  event_target_ = nve::host::canonicalize_surface_token(target);
}

void GtkLinkingHost::set_initial_url(std::optional<std::string> url) {
  std::lock_guard<std::mutex> lock(mu_);
  if (url.has_value()) {
    const std::string_view valid = nve::linking_cxx::validate_linking_url(*url);
    initial_url_ = std::string(valid);
  } else {
    initial_url_.reset();
  }
}

GtkWindow* GtkLinkingHost::ref_parent_window() noexcept {
  gpointer obj = g_weak_ref_get(&parent_ref_);
  if (obj == nullptr) return nullptr;
  if (!GTK_IS_WINDOW(obj)) {
    g_object_unref(obj);
    return nullptr;
  }
  return GTK_WINDOW(obj);
}

int32_t GtkLinkingHost::deliver_incoming_url(std::string_view url) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!initial_url_.has_value()) {
      initial_url_ = std::string(valid);
    }
    sink = event_sink_;
    target = event_target_;
  }
  return nve::hybrid::LinkingHostRegistration::pushUrlReceived(sink, target, valid);
}

void GtkLinkingHost::handle_gapplication_open(GFile** files, gint n_files) {
  if (files == nullptr || n_files <= 0) return;
  for (gint i = 0; i < n_files; ++i) {
    if (files[i] == nullptr) continue;
    char* uri = g_file_get_uri(files[i]);
    if (uri == nullptr) continue;
    try {
      (void)deliver_incoming_url(uri);
    } catch (...) {
    }
    g_free(uri);
  }
}

void GtkLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string valid(nve::linking_cxx::validate_linking_url(url));
#if GTK_CHECK_VERSION(4, 10, 0)
  GtkUriLauncher* launcher = gtk_uri_launcher_new(valid.c_str());
  GtkWindow* parent = ref_parent_window();
  gtk_uri_launcher_launch(launcher, parent, nullptr, nullptr, nullptr);
  if (parent != nullptr) g_object_unref(parent);
  g_object_unref(launcher);
#else
  GError* err = nullptr;
  const gboolean ok = g_app_info_launch_default_for_uri(valid.c_str(), nullptr, &err);
  if (ok == FALSE) {
    const std::string msg = err && err->message ? err->message : "g_app_info_launch_default_for_uri failed";
    if (err != nullptr) g_error_free(err);
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, msg);
  }
#endif
}

bool GtkLinkingHost::canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
  const std::string scheme(nve::linking_cxx::extract_url_scheme(valid));
  GAppInfo* app = g_app_info_get_default_for_uri_scheme(scheme.c_str());
  if (app != nullptr) {
    g_object_unref(app);
    return true;
  }
  return false;
}

std::optional<std::string> GtkLinkingHost::initialUrl(NveSurfaceToken /*surface*/) {
  std::lock_guard<std::mutex> lock(mu_);
  return initial_url_;
}

}  // namespace nve::linking_gtk
