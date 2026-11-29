#include "NveLinkingGtk.hpp"

#include <nve/linking/linking_validate.hpp>
#include <nve/os_modules/ui_dispatch_gtk.hpp>

#include <utility>

namespace nve::linking_gtk {

namespace {

#if GTK_CHECK_VERSION(4, 10, 0)
bool is_sandboxed_portal_env() noexcept {
  if (g_file_test("/.flatpak-info", G_FILE_TEST_EXISTS) != FALSE) return true;
  if (const char* p = g_getenv("GTK_USE_PORTAL"); p != nullptr && p[0] == '1') return true;
  return false;
}

void on_uri_launch_done(GObject* source, GAsyncResult* res, gpointer /*user_data*/) {
  GError* err = nullptr;
  if (gtk_uri_launcher_launch_finish(GTK_URI_LAUNCHER(source), res, &err) == FALSE && err != nullptr) {
    g_warning("nve-linking-gtk: GtkUriLauncher failed: %s", err->message ? err->message : "unknown");
    g_error_free(err);
  }
}
#endif

}  // namespace

GtkLinkingHost::GtkLinkingHost(
    GtkWindow* parent, std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()) {
  g_weak_ref_init(&parent_ref_, parent);
}

GtkLinkingHost::~GtkLinkingHost() { g_weak_ref_clear(&parent_ref_); }

void GtkLinkingHost::set_dispatch_gate(
    std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

void GtkLinkingHost::set_parent_window(GtkWindow* parent) noexcept {
  g_weak_ref_set(&parent_ref_, parent);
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

void GtkLinkingHost::handle_gapplication_open(GFile** files, gint n_files) noexcept {
  if (files == nullptr || n_files <= 0) return;
  for (gint i = 0; i < n_files; ++i) {
    if (files[i] == nullptr) continue;
    char* uri = g_file_get_uri(files[i]);
    if (uri == nullptr) continue;
    (void)incoming_.deliver(uri);
    g_free(uri);
  }
}

void GtkLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  std::string valid(nve::linking_cxx::validate_linking_url(url));
  nve::os_modules::run_sync_on_gtk_main(gate_, [this, valid = std::move(valid)]() {
#if GTK_CHECK_VERSION(4, 10, 0)
    // Outside Flatpak/portal sandboxes, fail synchronously with `NVE_MOD_IO_ERROR` when no
    // desktop handler is registered for the URI scheme (instead of silently succeeding).
    if (!is_sandboxed_portal_env()) {
      const std::string scheme(nve::linking_cxx::extract_url_scheme(valid));
      GAppInfo* handler = g_app_info_get_default_for_uri_scheme(scheme.c_str());
      if (handler == nullptr) {
        throw nve::host::DirectError(
            NVE_MOD_IO_ERROR, "no desktop handler registered for URL scheme '" + scheme + "'");
      }
      g_object_unref(handler);
    }
    GtkUriLauncher* launcher = gtk_uri_launcher_new(valid.c_str());
    GtkWindow* parent = ref_parent_window();
    gtk_uri_launcher_launch(launcher, parent, nullptr, &on_uri_launch_done, nullptr);
    if (parent != nullptr) g_object_unref(parent);
    g_object_unref(launcher);
#else
    GError* err = nullptr;
    const gboolean ok = g_app_info_launch_default_for_uri(valid.c_str(), nullptr, &err);
    if (ok == FALSE) {
      const std::string msg =
          err && err->message ? err->message : "g_app_info_launch_default_for_uri failed";
      if (err != nullptr) g_error_free(err);
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, msg);
    }
#endif
  });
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

}  // namespace nve::linking_gtk
