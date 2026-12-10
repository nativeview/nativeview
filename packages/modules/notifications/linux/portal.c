/* XDG Desktop Portal `org.freedesktop.portal.Notification` (v1 + v2) message builders. */
#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)

#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include "internal.h"

#include <unistd.h>

int nv_linux_is_sandboxed(void) {
  if (access("/.flatpak-info", F_OK) == 0) return 1;
  const char* snap = g_getenv("SNAP");
  return snap != NULL && snap[0] != '\0';
}

GBytes* nv_linux_load_icon(NvNotifCStr uri) {
  gchar* path = nv_linux_local_path(uri);
  GBytes* bytes = nv_linux_read_file(path, NV_LINUX_PORTAL_ICON_MAX_BYTES);
  g_free(path);
  return bytes;
}

static const char* nv_linux_portal_priority(uint8_t urgency) {
  switch (urgency) {
    case 0u: return "low";
    case 2u: return "urgent";
    default: return "normal";
  }
}

GVariant* nv_linux_portal_build_add(const NvNotifCShowRequest* req, uint32_t portal_version,
                                    GBytes* icon) {
  GVariantBuilder n;
  g_variant_builder_init(&n, G_VARIANT_TYPE("a{sv}"));
  gchar* title = g_strndup((const gchar*)req->title.ptr, (gsize)req->title.len);
  g_variant_builder_add(&n, "{sv}", "title", g_variant_new_take_string(title));
  gchar* body = nv_linux_display_body(req, 0);
  if (body[0] != '\0') {
    g_variant_builder_add(&n, "{sv}", "body", g_variant_new_take_string(body));
  } else {
    g_free(body);
  }
  g_variant_builder_add(&n, "{sv}", "priority",
                        g_variant_new_string(nv_linux_portal_priority(req->urgency)));
  g_variant_builder_add(&n, "{sv}", "default-action", g_variant_new_string(NV_LINUX_DEFAULT_ACTION));
  if (icon != NULL) {
    GVariant* data = g_variant_new_from_bytes(G_VARIANT_TYPE_BYTESTRING, icon, TRUE);
    g_variant_builder_add(&n, "{sv}", "icon", g_variant_new("(sv)", "bytes", data));
  }
  if (req->silent != 0u && portal_version >= 2u) {
    g_variant_builder_add(&n, "{sv}", "sound", g_variant_new_string("silent"));
  }
  if (req->action_count > 0u) {
    GVariantBuilder buttons;
    g_variant_builder_init(&buttons, G_VARIANT_TYPE("aa{sv}"));
    for (size_t i = 0u; i < req->action_count; ++i) {
      char key[32];
      if (nv_linux_action_key(i, key, sizeof(key)) == 0u) continue;
      GVariantBuilder b;
      g_variant_builder_init(&b, G_VARIANT_TYPE("a{sv}"));
      gchar* label = g_strndup((const gchar*)req->actions[i].label.ptr,
                               (gsize)req->actions[i].label.len);
      g_variant_builder_add(&b, "{sv}", "label", g_variant_new_take_string(label));
      g_variant_builder_add(&b, "{sv}", "action", g_variant_new_string(key));
      g_variant_builder_add(&buttons, "a{sv}", &b);
    }
    g_variant_builder_add(&n, "{sv}", "buttons", g_variant_builder_end(&buttons));
  }
  gchar* id = g_strndup((const gchar*)req->id.ptr, (gsize)req->id.len);
  GVariant* params = g_variant_new("(sa{sv})", id, &n);
  g_free(id);
  return params;
}

int nv_linux_portal_parse_action(GVariant* params, const char** out_id, const char** out_action) {
  if (params == NULL || !g_variant_is_of_type(params, G_VARIANT_TYPE("(ssav)"))) return 0;
  g_variant_get_child(params, 0, "&s", out_id);
  g_variant_get_child(params, 1, "&s", out_action);
  return *out_id != NULL && *out_action != NULL;
}

#endif /* NV_NOTIFICATIONS_LINUX_HAS_GIO */
