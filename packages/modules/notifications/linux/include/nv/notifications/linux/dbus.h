/* GVariant builders/parsers for every D-Bus protocol the Linux notifications core speaks:
 * `org.freedesktop.Notifications`, `org.freedesktop.portal.Notification`,
 * `com.canonical.Unity.LauncherEntry`, and UnifiedPush `Distributor2`/`Connector2`. Pure
 * functions over GLib (no connection), so they are unit-tested without a bus. */
#ifndef NV_NOTIFICATIONS_LINUX_DBUS_H
#define NV_NOTIFICATIONS_LINUX_DBUS_H

#include <nv/notifications/linux/model.h>

#include <gio/gio.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_LINUX_FDO_BUS "org.freedesktop.Notifications"
#define NV_LINUX_FDO_PATH "/org/freedesktop/Notifications"
#define NV_LINUX_FDO_IFACE "org.freedesktop.Notifications"
#define NV_LINUX_FDO_CLOSED_DISMISSED 2u
#define NV_LINUX_PORTAL_BUS "org.freedesktop.portal.Desktop"
#define NV_LINUX_PORTAL_PATH "/org/freedesktop/portal/desktop"
#define NV_LINUX_PORTAL_IFACE "org.freedesktop.portal.Notification"
#define NV_LINUX_LAUNCHER_IFACE "com.canonical.Unity.LauncherEntry"
#define NV_LINUX_UP_DISTRIBUTOR_PREFIX "org.unifiedpush.Distributor."
#define NV_LINUX_UP_DISTRIBUTOR_PATH "/org/unifiedpush/Distributor"
#define NV_LINUX_UP_DISTRIBUTOR_IFACE "org.unifiedpush.Distributor2"
#define NV_LINUX_UP_CONNECTOR_PATH "/org/unifiedpush/Connector"
#define NV_LINUX_UP_CONNECTOR_IFACE "org.unifiedpush.Connector2"
/* Largest local image forwarded to the portal as an inline icon. */
#define NV_LINUX_PORTAL_ICON_MAX_BYTES (4u * 1024u * 1024u)

/* ---- Shared text helpers (freedesktop.c) ---- */

/* `subtitle + "\n" + body` (either may be absent); markup-escaped when `escape_markup`. */
gchar* nv_linux_display_body(const NvNotifCShowRequest* req, int escape_markup);
/* Local filesystem path of a `file://` URI, or NULL for any other scheme / remote host. */
gchar* nv_linux_local_path(NvNotifCStr uri);

/* ---- org.freedesktop.Notifications (freedesktop.c) ---- */

typedef struct NvLinuxFdoOptions {
  const char* app_name;
  const char* desktop_entry; /* NULL when undiscoverable. */
  uint32_t replaces_id;
  int body_markup;           /* Server advertises `body-markup`: escape the body. */
} NvLinuxFdoOptions;

/* Floating `(susssasa{sv}i)` `Notify` parameters. */
GVariant* nv_linux_fdo_build_notify(const NvNotifCShowRequest* req, const NvLinuxFdoOptions* opts);
/* Parses `GetCapabilities` `(as)`: sets `*actions` / `*body_markup`. */
void nv_linux_fdo_parse_caps(GVariant* reply, int* actions, int* body_markup);

/* ---- org.freedesktop.portal.Notification (portal.c) ---- */

/* 1 inside Flatpak (`/.flatpak-info`) or Snap (`$SNAP`). */
int nv_linux_is_sandboxed(void);
/* Reads a local image attachment (bounded by `NV_LINUX_PORTAL_ICON_MAX_BYTES`), or NULL. */
GBytes* nv_linux_load_icon(NvNotifCStr uri);
/* `button-purpose` of inline replies (portal version 2, category `im.received`). */
#define NV_LINUX_PORTAL_REPLY "im.reply-with-text"

/* Portal facts probed once at startup. */
typedef struct NvLinuxPortalInfo {
  uint32_t version;  /* `version` property (0 when absent). */
  int inline_reply;  /* `SupportedOptions.button-purpose` lists `im.reply-with-text`. */
} NvLinuxPortalInfo;

/* Floating `(sa{sv})` `AddNotification` parameters. Version-2-only keys (`sound`, `purpose`,
 * `category`) are only emitted when `portal->version >= 2`, since v1 portals reject unknown keys;
 * `TextInput` actions become `im.reply-with-text` buttons when `portal->inline_reply`, else plain
 * buttons. */
GVariant* nv_linux_portal_build_add(const NvNotifCShowRequest* req, const NvLinuxPortalInfo* portal,
                                    GBytes* icon);
/* 1 when the `SupportedOptions` vardict advertises the `im.reply-with-text` button purpose. */
int nv_linux_portal_parse_supported(GVariant* options);
/* Parses `ActionInvoked` `(ssav)`; borrowed strings live as long as `params`. `*out_reply` is a
 * new reference to the reply string (`s`) carried in `parameter`, or NULL when there is none.
 * Returns 0 (outputs NULL) for NULL outputs or any other signature. */
int nv_linux_portal_parse_action(GVariant* params, const char** out_id, const char** out_action,
                                 GVariant** out_reply);

/* ---- Desktop entry + launcher badge (desktop.c) ---- */

/* Desktop-file id (without `.desktop`) of this process, or NULL: `$GIO_LAUNCHED_DESKTOP_FILE`,
 * `$FLATPAK_ID`, the default `GApplication` id, then `g_get_prgname()`, each accepted only when a
 * matching `.desktop` file exists in the XDG data dirs (Flatpak ids are always accepted). */
gchar* nv_linux_desktop_id(void);
/* Floating `(sa{sv})` `com.canonical.Unity.LauncherEntry.Update` signal body. */
GVariant* nv_linux_launcher_build_update(const char* desktop_id, uint32_t count, int visible);
/* Stable per-app object path the launcher signal is emitted from. */
gchar* nv_linux_launcher_path(const char* desktop_id);

/* ---- UnifiedPush (unified_push.c) ---- */

/* Floating `(a{sv})` `Distributor2.Register` parameters (`vapid` may be NULL). */
GVariant* nv_linux_up_build_register(const char* service, const char* token,
                                     const char* description, const char* vapid);
/* Parses the `Register` reply `(a{sv})`: OK on `REGISTRATION_SUCCEEDED`, otherwise the
 * `NV_NOTIFICATIONS_LINUX_*` status mapped from `reason`. */
int32_t nv_linux_up_parse_register_reply(GVariant* reply);
/* Picks the distributor from `names` (all owned or activatable bus names): the only one, else
 * `$UNIFIEDPUSH_DISTRIBUTOR`, else `preferred`, else the lexicographically first. NULL if none. */
gchar* nv_linux_up_pick_distributor(const gchar* const* names, const char* env_choice,
                                    const char* preferred);
/* Strict checks for UnifiedPush values received over D-Bus or read back from the state file:
 * token (identifier, <= 100 bytes), endpoint (`http(s)://host...`, URL policy, <= 1000 bytes),
 * distributor (`org.unifiedpush.Distributor.<name>` well-known bus name). */
int nv_linux_up_token_valid(const char* token);
int nv_linux_up_endpoint_valid(const char* endpoint);
int nv_linux_up_distributor_valid(const char* name);
/* Looks up `key` (`s` / `ay`) in an `a{sv}` dictionary (strings borrowed, bytes a new ref). */
const gchar* nv_linux_dict_str(GVariant* dict, const char* key);
GBytes* nv_linux_dict_bytes(GVariant* dict, const char* key);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_LINUX_DBUS_H */
