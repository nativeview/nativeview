/* Desktop-entry discovery (freedesktop `desktop-entry` hint, launcher badge target) and the
 * `com.canonical.Unity.LauncherEntry` badge signal body (Dash to Dock, Plasma task manager,
 * Unity, Budgie, elementary Dock). */
#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)

#include <nv/notifications/linux/dbus.h>

#include <string.h>

/* Desktop ids end up in D-Bus strings and file names: UTF-8, no `/`, no control characters. */
static int nv_linux_desktop_id_valid(const char* id) {
  if (id == NULL || id[0] == '\0' || !g_utf8_validate(id, -1, NULL)) return 0;
  for (const char* p = id; *p != '\0'; ++p) {
    if (*p == '/' || (unsigned char)*p < 0x20u || *p == 0x7f) return 0;
  }
  return 1;
}

static int nv_linux_desktop_file_exists(const char* id) {
  if (!nv_linux_desktop_id_valid(id)) return 0;
  gchar* file = g_strconcat(id, ".desktop", NULL);
  int found = 0;
  gchar* user = g_build_filename(g_get_user_data_dir(), "applications", file, NULL);
  found = g_file_test(user, G_FILE_TEST_IS_REGULAR);
  g_free(user);
  for (const gchar* const* dir = g_get_system_data_dirs(); !found && *dir != NULL; ++dir) {
    gchar* path = g_build_filename(*dir, "applications", file, NULL);
    found = g_file_test(path, G_FILE_TEST_IS_REGULAR);
    g_free(path);
  }
  g_free(file);
  return found;
}

static gchar* nv_linux_strip_desktop_suffix(const char* name) {
  if (name == NULL) return NULL;
  gchar* base = g_path_get_basename(name);
  if (g_str_has_suffix(base, ".desktop")) base[strlen(base) - strlen(".desktop")] = '\0';
  return base;
}

gchar* nv_linux_desktop_id(void) {
  const char* flatpak = g_getenv("FLATPAK_ID");
  if (nv_linux_desktop_id_valid(flatpak)) return g_strdup(flatpak);

  gchar* launched = nv_linux_strip_desktop_suffix(g_getenv("GIO_LAUNCHED_DESKTOP_FILE"));
  if (nv_linux_desktop_file_exists(launched)) return launched;
  g_free(launched);

  GApplication* app = g_application_get_default();
  const char* app_id = app != NULL ? g_application_get_application_id(app) : NULL;
  if (nv_linux_desktop_file_exists(app_id)) return g_strdup(app_id);

  const char* prgname = g_get_prgname();
  if (nv_linux_desktop_file_exists(prgname)) return g_strdup(prgname);
  return NULL;
}

GVariant* nv_linux_launcher_build_update(const char* desktop_id, uint32_t count, int visible) {
  gchar* uri = g_strconcat("application://", desktop_id, ".desktop", NULL);
  GVariantBuilder props;
  g_variant_builder_init(&props, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&props, "{sv}", "count", g_variant_new_int64((gint64)count));
  g_variant_builder_add(&props, "{sv}", "count-visible",
                        g_variant_new_boolean(visible && count > 0u));
  GVariant* body = g_variant_new("(sa{sv})", uri, &props);
  g_free(uri);
  return body;
}

gchar* nv_linux_launcher_path(const char* desktop_id) {
  return g_strdup_printf("/com/canonical/unity/launcherentry/%u", g_str_hash(desktop_id));
}

#endif /* NV_NOTIFICATIONS_LINUX_HAS_GIO */
