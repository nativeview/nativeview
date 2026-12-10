/* GVariant builder/parser tests for every D-Bus protocol of the Linux core (no bus needed). */
#include <nv/notifications/linux/core.h>
#include <nv/notifications/linux/dbus.h>

#include <glib/gstdio.h>

#include "check.h"

static NvNotifCShowRequest sample(NvNotifCAction* actions, size_t action_count) {
  NvNotifCShowRequest r;
  memset(&r, 0, sizeof(r));
  r.id = S("chat-7");
  r.title = S("Ada");
  r.subtitle = S("Team <dev>");
  r.body = S("Ship it & merge");
  r.tag = S("thread-1");
  r.urgency = 2u;
  r.silent = 1u;
  r.actions = actions;
  r.action_count = action_count;
  return r;
}

static int dict_has(GVariant* dict, const char* key) {
  GVariant* v = g_variant_lookup_value(dict, key, NULL);
  if (v != NULL) g_variant_unref(v);
  return v != NULL;
}

static void test_fdo_notify(void) {
  NvNotifCAction actions[2] = {ACTION("reply", "Reply", 0), ACTION("mute", "Mute", 0)};
  NvNotifCShowRequest r = sample(actions, 2u);
  r.image_uri = S("file:///tmp/avatar%20ada.png");
  NvLinuxFdoOptions opts = {"Chat", "io.github.nativeview.Chat", 41u, 1};
  GVariant* p = g_variant_ref_sink(nv_linux_fdo_build_notify(&r, &opts));
  CHECK(g_variant_is_of_type(p, G_VARIANT_TYPE("(susssasa{sv}i)")));

  const gchar *app = NULL, *icon = NULL, *summary = NULL, *body = NULL;
  guint32 replaces = 0u;
  gint32 timeout = 0;
  GVariant* acts = NULL;
  GVariant* hints = NULL;
  g_variant_get(p, "(&su&s&s&s@as@a{sv}i)", &app, &replaces, &icon, &summary, &body, &acts, &hints,
                &timeout);
  CHECK(strcmp(app, "Chat") == 0 && replaces == 41u && icon[0] == '\0' && timeout == -1);
  CHECK(strcmp(summary, "Ada") == 0);
  /* `body-markup` servers get an escaped subtitle + body. */
  CHECK(strcmp(body, "Team &lt;dev&gt;\nShip it &amp; merge") == 0);

  gsize n = 0u;
  const gchar** keys = g_variant_get_strv(acts, &n);
  CHECK(n == 6u);
  CHECK(strcmp(keys[0], "default") == 0 && strcmp(keys[1], "") == 0);
  CHECK(strcmp(keys[2], "nv.action.0") == 0 && strcmp(keys[3], "Reply") == 0);
  CHECK(strcmp(keys[4], "nv.action.1") == 0 && strcmp(keys[5], "Mute") == 0);
  g_free(keys);

  guchar urgency = 0u;
  gboolean quiet = FALSE;
  const gchar *tag = NULL, *entry = NULL, *image = NULL;
  CHECK(g_variant_lookup(hints, "urgency", "y", &urgency) && urgency == 2u);
  CHECK(g_variant_lookup(hints, "suppress-sound", "b", &quiet) && quiet);
  CHECK(g_variant_lookup(hints, "x-nv-tag", "&s", &tag) && strcmp(tag, "thread-1") == 0);
  CHECK(g_variant_lookup(hints, "desktop-entry", "&s", &entry) &&
        strcmp(entry, "io.github.nativeview.Chat") == 0);
  CHECK(g_variant_lookup(hints, "image-path", "&s", &image) &&
        strcmp(image, "/tmp/avatar ada.png") == 0);
  g_variant_unref(acts);
  g_variant_unref(hints);
  g_variant_unref(p);

  /* Plain-text servers get the raw text; remote images and missing desktop ids add no hints. */
  r.image_uri = S("https://cdn.example/a.png");
  r.silent = 0u;
  NvLinuxFdoOptions plain = {NULL, NULL, 0u, 0};
  p = g_variant_ref_sink(nv_linux_fdo_build_notify(&r, &plain));
  g_variant_get(p, "(&su&s&s&s@as@a{sv}i)", &app, &replaces, &icon, &summary, &body, &acts, &hints,
                &timeout);
  CHECK(strcmp(app, "NativeView") == 0);
  CHECK(strcmp(body, "Team <dev>\nShip it & merge") == 0);
  CHECK(!dict_has(hints, "image-path") && !dict_has(hints, "desktop-entry") &&
        !dict_has(hints, "suppress-sound"));
  g_variant_unref(acts);
  g_variant_unref(hints);
  g_variant_unref(p);
}

static void test_fdo_caps_and_paths(void) {
  int actions = -1, markup = -1;
  nv_linux_fdo_parse_caps(NULL, &actions, &markup);
  CHECK(actions == 0 && markup == 0);
  const gchar* caps[] = {"body", "actions", "body-markup", NULL};
  GVariant* reply = g_variant_ref_sink(g_variant_new("(^as)", caps));
  nv_linux_fdo_parse_caps(reply, &actions, &markup);
  CHECK(actions == 1 && markup == 1);
  g_variant_unref(reply);

  gchar* path = nv_linux_local_path(S("file:///opt/app/icon.png"));
  CHECK(path != NULL && strcmp(path, "/opt/app/icon.png") == 0);
  g_free(path);
  CHECK(nv_linux_local_path(S("file://otherhost/icon.png")) == NULL);
  CHECK(nv_linux_local_path(S("asset://icon.png")) == NULL);
  CHECK(nv_linux_local_path(S_NONE) == NULL);
  path = nv_linux_local_path(S("file://localhost/opt/x.png"));
  CHECK(path != NULL && strcmp(path, "/opt/x.png") == 0);
  g_free(path);

  NvNotifCShowRequest r;
  memset(&r, 0, sizeof(r));
  r.body = S("only body");
  gchar* body = nv_linux_display_body(&r, 0);
  CHECK(strcmp(body, "only body") == 0);
  g_free(body);
  r.body = S_NONE;
  r.subtitle = S("only subtitle");
  body = nv_linux_display_body(&r, 0);
  CHECK(strcmp(body, "only subtitle") == 0);
  g_free(body);
}

static void test_portal_add(void) {
  NvNotifCAction actions[1] = {ACTION("reply", "Reply", 0)};
  NvNotifCShowRequest r = sample(actions, 1u);
  const guint8 png[] = {0x89, 'P', 'N', 'G'};
  GBytes* icon = g_bytes_new(png, sizeof(png));

  const NvLinuxPortalInfo v2 = {2u, 0};
  GVariant* p = g_variant_ref_sink(nv_linux_portal_build_add(&r, &v2, icon));
  CHECK(g_variant_is_of_type(p, G_VARIANT_TYPE("(sa{sv})")));
  const gchar* id = NULL;
  GVariant* n = NULL;
  g_variant_get(p, "(&s@a{sv})", &id, &n);
  CHECK(strcmp(id, "chat-7") == 0);
  const gchar *title = NULL, *body = NULL, *prio = NULL, *def = NULL, *sound = NULL;
  CHECK(g_variant_lookup(n, "title", "&s", &title) && strcmp(title, "Ada") == 0);
  /* Portal bodies are plain text: never markup-escaped. */
  CHECK(g_variant_lookup(n, "body", "&s", &body) && strcmp(body, "Team <dev>\nShip it & merge") == 0);
  CHECK(g_variant_lookup(n, "priority", "&s", &prio) && strcmp(prio, "urgent") == 0);
  CHECK(g_variant_lookup(n, "default-action", "&s", &def) && strcmp(def, "default") == 0);
  CHECK(g_variant_lookup(n, "sound", "&s", &sound) && strcmp(sound, "silent") == 0);

  GVariant* icon_v = g_variant_lookup_value(n, "icon", G_VARIANT_TYPE("(sv)"));
  CHECK(icon_v != NULL);
  const gchar* icon_kind = NULL;
  GVariant* icon_data = NULL;
  g_variant_get(icon_v, "(&sv)", &icon_kind, &icon_data);
  CHECK(strcmp(icon_kind, "bytes") == 0 && g_variant_get_size(icon_data) == sizeof(png));
  g_variant_unref(icon_data);
  g_variant_unref(icon_v);

  GVariant* buttons = g_variant_lookup_value(n, "buttons", G_VARIANT_TYPE("aa{sv}"));
  CHECK(buttons != NULL && g_variant_n_children(buttons) == 1u);
  GVariant* b0 = g_variant_get_child_value(buttons, 0);
  const gchar *label = NULL, *action = NULL;
  CHECK(g_variant_lookup(b0, "label", "&s", &label) && strcmp(label, "Reply") == 0);
  CHECK(g_variant_lookup(b0, "action", "&s", &action) && strcmp(action, "nv.action.0") == 0);
  g_variant_unref(b0);
  g_variant_unref(buttons);
  g_variant_unref(n);
  g_variant_unref(p);

  /* Version 1 portals reject unknown keys: no `sound`, and no `buttons` without actions. */
  r.action_count = 0u;
  r.urgency = 0u;
  const NvLinuxPortalInfo v1 = {1u, 1};
  p = g_variant_ref_sink(nv_linux_portal_build_add(&r, &v1, NULL));
  g_variant_get(p, "(&s@a{sv})", &id, &n);
  CHECK(!dict_has(n, "sound") && !dict_has(n, "buttons") && !dict_has(n, "icon"));
  CHECK(g_variant_lookup(n, "priority", "&s", &prio) && strcmp(prio, "low") == 0);
  g_variant_unref(n);
  g_variant_unref(p);
  g_bytes_unref(icon);
}

/* `purpose` of button `i` in `AddNotification` params (NULL when absent); `*category` likewise. */
static gchar* button_purpose(GVariant* params, gsize i, gchar** category) {
  GVariant* n = g_variant_get_child_value(params, 1);
  *category = NULL;
  (void)g_variant_lookup(n, "category", "s", category);
  GVariant* buttons = g_variant_lookup_value(n, "buttons", G_VARIANT_TYPE("aa{sv}"));
  CHECK(buttons != NULL && i < g_variant_n_children(buttons));
  GVariant* b = g_variant_get_child_value(buttons, i);
  gchar* purpose = NULL;
  (void)g_variant_lookup(b, "purpose", "s", &purpose);
  const gchar* label = NULL;
  CHECK(g_variant_lookup(b, "label", "&s", &label) && label[0] != '\0'); /* Always labelled. */
  CHECK(!dict_has(b, "target"));
  g_variant_unref(b);
  g_variant_unref(buttons);
  g_variant_unref(n);
  return purpose;
}

static void test_portal_inline_reply(void) {
  NvNotifCAction actions[2] = {ACTION("like", "Like", 0), REPLY_ACTION("reply", "Reply", 0)};
  NvNotifCShowRequest r = sample(actions, 2u);
  gchar* category = NULL;

  /* Supported: the text action becomes an `im.reply-with-text` button in `im.received`. */
  const NvLinuxPortalInfo yes = {2u, 1};
  GVariant* p = g_variant_ref_sink(nv_linux_portal_build_add(&r, &yes, NULL));
  gchar* purpose = button_purpose(p, 0u, &category);
  CHECK(purpose == NULL);
  g_free(category);
  purpose = button_purpose(p, 1u, &category);
  CHECK(purpose != NULL && strcmp(purpose, "im.reply-with-text") == 0);
  CHECK(category != NULL && strcmp(category, "im.received") == 0);
  g_free(purpose);
  g_free(category);
  g_variant_unref(p);

  /* Unsupported (v2 without the purpose, or a v1 portal): plain buttons, no v2-only keys. */
  const NvLinuxPortalInfo no[2] = {{2u, 0}, {1u, 1}};
  for (int k = 0; k < 2; ++k) {
    p = g_variant_ref_sink(nv_linux_portal_build_add(&r, &no[k], NULL));
    purpose = button_purpose(p, 1u, &category);
    CHECK(purpose == NULL && category == NULL);
    g_variant_unref(p);
  }

  /* Only button actions: no category even when supported. */
  r.action_count = 1u;
  p = g_variant_ref_sink(nv_linux_portal_build_add(&r, &yes, NULL));
  purpose = button_purpose(p, 0u, &category);
  CHECK(purpose == NULL && category == NULL);
  g_variant_unref(p);
}

static GVariant* supported(const char* key, const gchar* const* values) {
  GVariantBuilder b;
  g_variant_builder_init(&b, G_VARIANT_TYPE_VARDICT);
  if (key != NULL) g_variant_builder_add(&b, "{sv}", key, g_variant_new_strv(values, -1));
  return g_variant_ref_sink(g_variant_builder_end(&b));
}

static void test_portal_supported_options(void) {
  const gchar* with[] = {"call.accept", "im.reply-with-text", NULL};
  const gchar* without[] = {"call.accept", "im.reply-with-text-x", "x-gnome.foo", NULL};
  const gchar* none[] = {NULL};
  GVariant* v = supported("button-purpose", with);
  CHECK(nv_linux_portal_parse_supported(v));
  g_variant_unref(v);
  v = supported("button-purpose", without);
  CHECK(!nv_linux_portal_parse_supported(v));
  g_variant_unref(v);
  v = supported("button-purpose", none);
  CHECK(!nv_linux_portal_parse_supported(v));
  g_variant_unref(v);
  v = supported("category", with); /* A category list is not a purpose list. */
  CHECK(!nv_linux_portal_parse_supported(v));
  g_variant_unref(v);
  v = supported(NULL, NULL);
  CHECK(!nv_linux_portal_parse_supported(v));
  g_variant_unref(v);
  v = g_variant_ref_sink(g_variant_new_parsed("{'button-purpose': <'im.reply-with-text'>}"));
  CHECK(!nv_linux_portal_parse_supported(v)); /* Wrong value type. */
  g_variant_unref(v);
  v = g_variant_ref_sink(g_variant_new_strv(with, -1));
  CHECK(!nv_linux_portal_parse_supported(v));
  g_variant_unref(v);
  CHECK(!nv_linux_portal_parse_supported(NULL));
}

/* Parses an `ActionInvoked` whose `parameter` is the GVariant text `av`; returns the reply. */
static gchar* parse_reply(const char* av) {
  gchar* text = g_strdup_printf("('chat-7', 'nv.action.1', %s)", av);
  GVariant* sig = g_variant_ref_sink(g_variant_new_parsed(text));
  g_free(text);
  const char *id = NULL, *action = NULL;
  GVariant* reply = NULL;
  CHECK(nv_linux_portal_parse_action(sig, &id, &action, &reply));
  CHECK(strcmp(id, "chat-7") == 0 && strcmp(action, "nv.action.1") == 0);
  gchar* out = reply != NULL ? g_variant_dup_string(reply, NULL) : NULL;
  if (reply != NULL) g_variant_unref(reply);
  g_variant_unref(sig);
  return out;
}

static void test_portal_action_and_icon(void) {
  GVariantBuilder params;
  g_variant_builder_init(&params, G_VARIANT_TYPE("av"));
  GVariant* sig = g_variant_ref_sink(g_variant_new("(ssav)", "chat-7", "nv.action.0", &params));
  const char *id = NULL, *action = NULL;
  GVariant* reply = NULL;
  CHECK(nv_linux_portal_parse_action(sig, &id, &action, &reply));
  CHECK(strcmp(id, "chat-7") == 0 && strcmp(action, "nv.action.0") == 0 && reply == NULL);
  g_variant_unref(sig);
  GVariant* wrong = g_variant_ref_sink(g_variant_new("(us)", 1u, "x"));
  CHECK(!nv_linux_portal_parse_action(wrong, &id, &action, &reply) && reply == NULL);
  CHECK(id == NULL && action == NULL); /* Outputs are reset on failure. */
  CHECK(!nv_linux_portal_parse_action(wrong, NULL, &action, &reply));
  CHECK(!nv_linux_portal_parse_action(wrong, &id, NULL, &reply));
  CHECK(!nv_linux_portal_parse_action(wrong, &id, &action, NULL));
  CHECK(!nv_linux_portal_parse_action(NULL, &id, &action, &reply) && reply == NULL);
  g_variant_unref(wrong);

  /* Every `parameter` layout seen in the wild: spec order (platform-data, response), a leading
   * target slot, a bare response, platform-data only, and no parameters. */
  gchar* got = parse_reply("[<{'activation-token': <'tok'>}>, <'On my way'>]");
  CHECK(got != NULL && strcmp(got, "On my way") == 0);
  g_free(got);
  got = parse_reply("[<uint32 0>, <@a{sv} {}>, <'late'>]");
  CHECK(got != NULL && strcmp(got, "late") == 0);
  g_free(got);
  got = parse_reply("[<'bare'>]");
  CHECK(got != NULL && strcmp(got, "bare") == 0);
  g_free(got);
  got = parse_reply("[<''>]");
  CHECK(got != NULL && got[0] == '\0');
  g_free(got);
  CHECK(parse_reply("[<{'activation-token': <'tok'>}>]") == NULL);
  CHECK(parse_reply("@av []") == NULL);
  CHECK(parse_reply("[<<'nested'>>, <int32 5>]") == NULL); /* Only direct strings count. */

  gchar* dir = g_dir_make_tmp("nv-notif-XXXXXX", NULL);
  gchar* file = g_build_filename(dir, "icon.png", NULL);
  CHECK(g_file_set_contents(file, "\x89PNG-data", 9, NULL));
  gchar* uri = g_filename_to_uri(file, NULL, NULL);
  GBytes* bytes = nv_linux_load_icon((NvNotifCStr){(const uint8_t*)uri, strlen(uri)});
  CHECK(bytes != NULL && g_bytes_get_size(bytes) == 9u);
  g_bytes_unref(bytes);
  gchar* missing = g_strconcat(uri, ".missing", NULL);
  CHECK(nv_linux_load_icon((NvNotifCStr){(const uint8_t*)missing, strlen(missing)}) == NULL);
  CHECK(nv_linux_load_icon(S("https://example.com/a.png")) == NULL);
  g_free(missing);
  g_free(uri);
  (void)g_remove(file);
  (void)g_rmdir(dir);
  g_free(file);
  g_free(dir);
}

static void test_launcher(void) {
  GVariant* body = g_variant_ref_sink(nv_linux_launcher_build_update("org.example.App", 7u, 1));
  const gchar* uri = NULL;
  GVariant* props = NULL;
  g_variant_get(body, "(&s@a{sv})", &uri, &props);
  CHECK(strcmp(uri, "application://org.example.App.desktop") == 0);
  gint64 count = 0;
  gboolean visible = FALSE;
  CHECK(g_variant_lookup(props, "count", "x", &count) && count == 7);
  CHECK(g_variant_lookup(props, "count-visible", "b", &visible) && visible);
  g_variant_unref(props);
  g_variant_unref(body);

  body = g_variant_ref_sink(nv_linux_launcher_build_update("org.example.App", 0u, 1));
  g_variant_get(body, "(&s@a{sv})", &uri, &props);
  CHECK(g_variant_lookup(props, "count-visible", "b", &visible) && !visible);
  g_variant_unref(props);
  g_variant_unref(body);

  gchar* a = nv_linux_launcher_path("org.example.App");
  gchar* b = nv_linux_launcher_path("org.example.App");
  CHECK(g_variant_is_object_path(a) && strcmp(a, b) == 0);
  g_free(a);
  g_free(b);
}

static GVariant* register_reply(const char* success, const char* reason) {
  GVariantBuilder d;
  g_variant_builder_init(&d, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&d, "{sv}", "success", g_variant_new_string(success));
  if (reason != NULL) g_variant_builder_add(&d, "{sv}", "reason", g_variant_new_string(reason));
  return g_variant_ref_sink(g_variant_new("(a{sv})", &d));
}

static void test_unified_push(void) {
  GVariant* p = g_variant_ref_sink(
      nv_linux_up_build_register("org.example.App", "tok-1", "Example", "BVapidKey"));
  GVariant* args = g_variant_get_child_value(p, 0);
  CHECK(strcmp(nv_linux_dict_str(args, "service"), "org.example.App") == 0);
  CHECK(strcmp(nv_linux_dict_str(args, "token"), "tok-1") == 0);
  CHECK(strcmp(nv_linux_dict_str(args, "description"), "Example") == 0);
  CHECK(strcmp(nv_linux_dict_str(args, "vapid"), "BVapidKey") == 0);
  CHECK(nv_linux_dict_str(args, "missing") == NULL);
  CHECK(nv_linux_dict_bytes(args, "token") == NULL); /* Wrong type. */
  g_variant_unref(args);
  g_variant_unref(p);
  p = g_variant_ref_sink(nv_linux_up_build_register("svc", "tok", NULL, NULL));
  args = g_variant_get_child_value(p, 0);
  CHECK(!dict_has(args, "vapid") && !dict_has(args, "description"));
  g_variant_unref(args);
  g_variant_unref(p);

  struct { const char* success; const char* reason; int32_t rc; } cases[] = {
      {"REGISTRATION_SUCCEEDED", NULL, NV_NOTIFICATIONS_LINUX_OK},
      {"REGISTRATION_FAILED", "VAPID_REQUIRED", NV_NOTIFICATIONS_LINUX_INVALID_ARG},
      {"REGISTRATION_FAILED", "UNAUTHORIZED", NV_NOTIFICATIONS_LINUX_PERMISSION_DENIED},
      {"REGISTRATION_FAILED", "ACTION_REQUIRED", NV_NOTIFICATIONS_LINUX_PERMISSION_DENIED},
      {"REGISTRATION_FAILED", "NETWORK", NV_NOTIFICATIONS_LINUX_IO_ERROR},
      {"REGISTRATION_FAILED", NULL, NV_NOTIFICATIONS_LINUX_IO_ERROR},
  };
  for (size_t i = 0u; i < G_N_ELEMENTS(cases); ++i) {
    GVariant* reply = register_reply(cases[i].success, cases[i].reason);
    CHECK_EQ_I64(nv_linux_up_parse_register_reply(reply), cases[i].rc);
    g_variant_unref(reply);
  }
  CHECK_EQ_I64(nv_linux_up_parse_register_reply(NULL), NV_NOTIFICATIONS_LINUX_IO_ERROR);

  const gchar* none[] = {"org.freedesktop.Notifications", NULL};
  CHECK(nv_linux_up_pick_distributor(none, NULL, NULL) == NULL);
  const gchar* one[] = {"org.unifiedpush.Distributor.ntfy", ":1.5", NULL};
  gchar* pick = nv_linux_up_pick_distributor(one, "org.unifiedpush.Distributor.other", NULL);
  CHECK(strcmp(pick, "org.unifiedpush.Distributor.ntfy") == 0);
  g_free(pick);
  const gchar* many[] = {"org.unifiedpush.Distributor.zeta", "org.unifiedpush.Distributor.kde",
                         "org.unifiedpush.Distributor.ntfy", NULL};
  pick = nv_linux_up_pick_distributor(many, NULL, NULL);
  CHECK(strcmp(pick, "org.unifiedpush.Distributor.kde") == 0);
  g_free(pick);
  pick = nv_linux_up_pick_distributor(many, "org.unifiedpush.Distributor.zeta",
                                      "org.unifiedpush.Distributor.ntfy");
  CHECK(strcmp(pick, "org.unifiedpush.Distributor.zeta") == 0);
  g_free(pick);
  pick = nv_linux_up_pick_distributor(many, "org.unifiedpush.Distributor.gone",
                                      "org.unifiedpush.Distributor.ntfy");
  CHECK(strcmp(pick, "org.unifiedpush.Distributor.ntfy") == 0);
  g_free(pick);

  GVariantBuilder d;
  g_variant_builder_init(&d, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&d, "{sv}", "message",
                        g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, "\x01\x02", 2u, 1u));
  GVariant* dict = g_variant_ref_sink(g_variant_builder_end(&d));
  GBytes* msg = nv_linux_dict_bytes(dict, "message");
  CHECK(msg != NULL && g_bytes_get_size(msg) == 2u);
  g_bytes_unref(msg);
  g_variant_unref(dict);
}

static void test_hostile_inputs(void) {
  /* `%FF` decodes to a byte a D-Bus string cannot carry: the hint is dropped, not crashed on. */
  NvNotifCShowRequest r = sample(NULL, 0u);
  r.image_uri = S("file:///tmp/%FF.png");
  NvLinuxFdoOptions opts = {"App", NULL, 0u, 0};
  GVariant* p = g_variant_ref_sink(nv_linux_fdo_build_notify(&r, &opts));
  GVariant* hints = g_variant_get_child_value(p, 6);
  CHECK(!dict_has(hints, "image-path"));
  g_variant_unref(hints);
  g_variant_unref(p);

  /* Desktop ids from the environment must be UTF-8 without `/` or control characters. */
  g_setenv("FLATPAK_ID", "../etc/passwd", TRUE);
  g_set_prgname("nv-no-such-desktop-entry");
  CHECK(nv_linux_desktop_id() == NULL);
  g_setenv("FLATPAK_ID", "org.example.Ok", TRUE);
  gchar* id = nv_linux_desktop_id();
  CHECK(id != NULL && strcmp(id, "org.example.Ok") == 0);
  g_free(id);
  g_unsetenv("FLATPAK_ID");

  /* UnifiedPush values are validated before they are stored, persisted, or emitted. */
  CHECK(nv_linux_up_endpoint_valid("https://push.example/ep/1"));
  CHECK(nv_linux_up_endpoint_valid("http://127.0.0.1:8080/x"));
  CHECK(!nv_linux_up_endpoint_valid("https://push.example/ep\n1"));
  CHECK(!nv_linux_up_endpoint_valid("javascript:alert(1)"));
  CHECK(!nv_linux_up_endpoint_valid("ftp://push.example/x"));
  CHECK(!nv_linux_up_endpoint_valid("https:///path-only"));
  CHECK(!nv_linux_up_endpoint_valid(NULL));
  CHECK(nv_linux_up_token_valid("0f6c2b1e-4c1a-4b9f-9a51-0c3c1f0e9a77"));
  CHECK(!nv_linux_up_token_valid("bad token"));
  CHECK(!nv_linux_up_token_valid(""));
  CHECK(nv_linux_up_distributor_valid("org.unifiedpush.Distributor.ntfy"));
  CHECK(!nv_linux_up_distributor_valid("org.unifiedpush.Distributor."));
  CHECK(!nv_linux_up_distributor_valid("org.example.Evil"));
  CHECK(!nv_linux_up_distributor_valid(":1.42"));
}

int main(void) {
  test_hostile_inputs();
  test_fdo_notify();
  test_fdo_caps_and_paths();
  test_portal_add();
  test_portal_inline_reply();
  test_portal_supported_options();
  test_portal_action_and_icon();
  test_launcher();
  test_unified_push();
  puts("PASS: notifications_linux_dbus");
  return 0;
}
