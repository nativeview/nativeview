/* `org.freedesktop.Notifications` (Desktop Notifications Specification 1.2) message builders. */
#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)

#include <nv/notifications/linux/core.h>
#include <nv/notifications/linux/dbus.h>

#include <string.h>

gchar* nv_linux_display_body(const NvNotifCShowRequest* req, int escape_markup) {
  GString* out = g_string_sized_new(req->subtitle.len + req->body.len + 1u);
  if (req->subtitle.len > 0u) {
    g_string_append_len(out, (const gchar*)req->subtitle.ptr, (gssize)req->subtitle.len);
    if (req->body.len > 0u) g_string_append_c(out, '\n');
  }
  if (req->body.len > 0u) g_string_append_len(out, (const gchar*)req->body.ptr, (gssize)req->body.len);
  if (!escape_markup) return g_string_free(out, FALSE);
  gchar* escaped = g_markup_escape_text(out->str, (gssize)out->len);
  g_string_free(out, TRUE);
  return escaped;
}

gchar* nv_linux_local_path(NvNotifCStr uri) {
  if (uri.len < 7u || memcmp(uri.ptr, "file://", 7u) != 0) return NULL;
  gchar* text = g_strndup((const gchar*)uri.ptr, (gsize)uri.len);
  gchar* host = NULL;
  gchar* path = g_filename_from_uri(text, &host, NULL);
  g_free(text);
  if (path != NULL && host != NULL && host[0] != '\0' && g_strcmp0(host, "localhost") != 0) {
    g_free(path);
    path = NULL;
  }
  g_free(host);
  return path;
}

GVariant* nv_linux_fdo_build_notify(const NvNotifCShowRequest* req, const NvLinuxFdoOptions* opts) {
  gchar* title = g_strndup((const gchar*)req->title.ptr, (gsize)req->title.len);
  gchar* body = nv_linux_display_body(req, opts->body_markup);

  GVariantBuilder actions;
  g_variant_builder_init(&actions, G_VARIANT_TYPE("as"));
  g_variant_builder_add(&actions, "s", NV_LINUX_DEFAULT_ACTION);
  g_variant_builder_add(&actions, "s", "");
  for (size_t i = 0u; i < req->action_count; ++i) {
    char key[32];
    if (nv_linux_action_key(i, key, sizeof(key)) == 0u) continue;
    gchar* label = g_strndup((const gchar*)req->actions[i].label.ptr,
                             (gsize)req->actions[i].label.len);
    g_variant_builder_add(&actions, "s", key);
    g_variant_builder_add(&actions, "s", label);
    g_free(label);
  }

  GVariantBuilder hints;
  g_variant_builder_init(&hints, G_VARIANT_TYPE("a{sv}"));
  const guchar urgency = (req->urgency <= 2u) ? (guchar)req->urgency : (guchar)1u;
  g_variant_builder_add(&hints, "{sv}", "urgency", g_variant_new_byte(urgency));
  if (req->silent != 0u || (req->live != NULL && opts->replaces_id != 0u)) {
    g_variant_builder_add(&hints, "{sv}", "suppress-sound", g_variant_new_boolean(TRUE));
  }
  if (req->live != NULL) {
    const NvNotifCLive* lv = req->live;
    if (lv->has_progress && !lv->progress_indeterminate &&
        lv->progress_value >= 0.0f && lv->progress_value <= 1.0f) {
      gint32 pct = (gint32)(lv->progress_value * 100.0f + 0.5f);
      if (pct < 0) pct = 0;
      if (pct > 100) pct = 100;
      g_variant_builder_add(&hints, "{sv}", "value", g_variant_new_int32(pct));
    }
    g_variant_builder_add(
        &hints, "{sv}", "resident",
        g_variant_new_boolean(lv->phase == NV_HYBRID_LIVE_PHASE_ACTIVE ? TRUE : FALSE));
  }
  if (req->tag.len > 0u) {
    gchar* tag = g_strndup((const gchar*)req->tag.ptr, (gsize)req->tag.len);
    g_variant_builder_add(&hints, "{sv}", "x-nv-tag", g_variant_new_take_string(tag));
  }
  if (opts->desktop_entry != NULL && opts->desktop_entry[0] != '\0') {
    g_variant_builder_add(&hints, "{sv}", "desktop-entry",
                          g_variant_new_string(opts->desktop_entry));
  }
  gchar* image_path = nv_linux_local_path(req->image_uri);
  if (image_path != NULL && !g_utf8_validate(image_path, -1, NULL)) {
    /* `%FF`-style escapes decode to bytes a D-Bus string cannot carry: drop the hint. */
    g_clear_pointer(&image_path, g_free);
  }
  if (image_path != NULL) {
    /* Spec 1.2 accepts a `file://` URI or an absolute path; send the decoded absolute path,
     * which every server (GNOME, KDE, dunst, mako, xfce4-notifyd) resolves. */
    g_variant_builder_add(&hints, "{sv}", "image-path", g_variant_new_take_string(image_path));
  }

  GVariant* params = g_variant_new(
      "(susssasa{sv}i)", opts->app_name != NULL ? opts->app_name : "NativeView",
      (guint32)opts->replaces_id, "", title, body, &actions, &hints, (gint32)-1);
  g_free(title);
  g_free(body);
  return params;
}

void nv_linux_fdo_parse_caps(GVariant* reply, int* actions, int* body_markup) {
  *actions = 0;
  *body_markup = 0;
  if (reply == NULL || !g_variant_is_of_type(reply, G_VARIANT_TYPE("(as)"))) return;
  GVariantIter* iter = NULL;
  const gchar* cap = NULL;
  g_variant_get(reply, "(as)", &iter);
  while (g_variant_iter_next(iter, "&s", &cap)) {
    if (g_strcmp0(cap, "actions") == 0) *actions = 1;
    if (g_strcmp0(cap, "body-markup") == 0) *body_markup = 1;
  }
  g_variant_iter_free(iter);
}

#endif /* NV_NOTIFICATIONS_LINUX_HAS_GIO */
