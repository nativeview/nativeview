/* UnifiedPush connector: exports `org.unifiedpush.Connector2` on the worker loop and drives
 * `Distributor2.Register` / `Unregister` asynchronously. */
#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)

#include "internal.h"

#include <string.h>

static const char kConnectorXml[] =
    "<node><interface name='" NV_LINUX_UP_CONNECTOR_IFACE "'>"
    "<method name='Message'><arg type='a{sv}' direction='in'/><arg type='a{sv}' direction='out'/></method>"
    "<method name='NewEndpoint'><arg type='a{sv}' direction='in'/><arg type='a{sv}' direction='out'/></method>"
    "<method name='Unregistered'><arg type='a{sv}' direction='in'/><arg type='a{sv}' direction='out'/></method>"
    "</interface></node>";

typedef struct NvLinuxPushJob {
  NvNotificationsLinuxHost* host;
  int op;
  int ran;
  gchar* distributor;
  gchar* vapid;
  NvNotifCPushEndpointCb cb;
  void* ctx;
} NvLinuxPushJob;

/* Finishes the in-flight operation exactly once and invokes its callback outside `mu`. */
static void nv_linux_push_complete(NvNotificationsLinuxHost* host, int32_t status) {
  NvLinuxPush* p = &host->push;
  if (p->op == NV_LINUX_PUSH_OP_NONE) return;
  NvNotifCPushEndpointCb cb = p->op_cb;
  void* ctx = p->op_ctx;
  if (p->op_timeout != NULL) {
    g_source_destroy(p->op_timeout);
    g_source_unref(p->op_timeout);
  }
  pthread_mutex_lock(&host->mu);
  gchar* endpoint = (status == NV_NOTIFICATIONS_LINUX_OK) ? g_strdup(p->endpoint) : NULL;
  pthread_mutex_unlock(&host->mu);
  p->op = NV_LINUX_PUSH_OP_NONE;
  p->op_registered = 0;
  p->op_cb = NULL;
  p->op_ctx = NULL;
  p->op_timeout = NULL;
  g_clear_pointer(&p->op_endpoint, g_free);
  g_clear_pointer(&p->op_distributor, g_free);
  if (cb != NULL) {
    cb(ctx, status, (const uint8_t*)endpoint, endpoint != NULL ? strlen(endpoint) : 0u);
  }
  g_free(endpoint);
}

static gboolean nv_linux_push_on_timeout(gpointer data) {
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)data;
  g_source_unref(host->push.op_timeout);
  host->push.op_timeout = NULL;
  nv_linux_push_complete(host, NV_NOTIFICATIONS_LINUX_IO_ERROR);
  return G_SOURCE_REMOVE;
}

/* Accepts connector calls only from the current owner of the distributor in use. */
static int nv_linux_push_sender_ok(NvNotificationsLinuxHost* host, GDBusConnection* bus,
                                   const gchar* sender) {
  pthread_mutex_lock(&host->mu);
  gchar* distributor = g_strdup(host->push.op_distributor != NULL ? host->push.op_distributor
                                                                  : host->push.distributor);
  pthread_mutex_unlock(&host->mu);
  if (distributor == NULL || sender == NULL) {
    g_free(distributor);
    return 0;
  }
  GVariant* reply = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetNameOwner",
      g_variant_new("(s)", distributor), G_VARIANT_TYPE("(s)"), G_DBUS_CALL_FLAGS_NONE, 1500,
      host->bus_cancel, NULL);
  g_free(distributor);
  if (reply == NULL) return 0;
  const gchar* owner = NULL;
  g_variant_get(reply, "(&s)", &owner);
  const int ok = g_strcmp0(owner, sender) == 0;
  g_variant_unref(reply);
  return ok;
}

/* Constant-time comparison of the received token with ours (equal lengths only). */
static int nv_linux_push_token_ok(NvNotificationsLinuxHost* host, const gchar* token) {
  pthread_mutex_lock(&host->mu);
  const gchar* ours = host->push.token;
  int ok = token != NULL && ours != NULL && strlen(token) == strlen(ours);
  if (ok) {
    unsigned char diff = 0u;
    for (size_t i = 0u; ours[i] != '\0'; ++i) diff |= (unsigned char)(ours[i] ^ token[i]);
    ok = diff == 0u;
  }
  pthread_mutex_unlock(&host->mu);
  return ok;
}

/* Delivers one `Message`. Text payloads are sanitized like notification bodies; binary payloads
 * (e.g. RFC 8291 ciphertext) are base64-encoded and flagged `encoding=base64`. Payloads whose body
 * would exceed `NV_MAX_NOTIFICATION_BODY_BYTES` are dropped. */
static void nv_linux_push_on_message(NvNotificationsLinuxHost* host, GVariant* dict) {
  GBytes* bytes = nv_linux_dict_bytes(dict, "message");
  if (bytes == NULL) return;
  gsize len = 0u;
  const guint8* data = (const guint8*)g_bytes_get_data(bytes, &len);
  const int text = len == 0u || (g_utf8_validate_len((const gchar*)data, len, NULL) &&
                                 memchr(data, 0, len) == NULL);
  gchar* body = NULL;
  size_t body_len = 0u;
  if (text && len <= (gsize)NV_MAX_NOTIFICATION_BODY_BYTES) {
    body = (gchar*)g_malloc(len + 1u);
    if (!nv_notif_sanitize_body(data, len, (uint8_t*)body, len, &body_len)) body_len = 0u;
  } else if (!text && (len + 2u) / 3u * 4u <= (gsize)NV_MAX_NOTIFICATION_BODY_BYTES) {
    body = g_base64_encode(data, len);
    body_len = strlen(body);
  } else {
    g_bytes_unref(bytes);
    return;
  }
  const gchar* msg_id = nv_linux_dict_str(dict, "id");
  gchar* id = (msg_id != NULL && nv_notif_validate_id((const uint8_t*)msg_id, strlen(msg_id)))
                  ? g_strdup(msg_id)
                  : g_strdup_printf("unifiedpush-%" G_GUINT64_FORMAT, ++host->push.message_seq);
  static const char kEncodingKey[] = "encoding";
  static const char kBase64[] = "base64";
  const NvNotifCDataEntry encoding = {{(const uint8_t*)kEncodingKey, sizeof(kEncodingKey) - 1u},
                                      {(const uint8_t*)kBase64, sizeof(kBase64) - 1u}};
  NvNotifCPushMessage m;
  memset(&m, 0, sizeof(m));
  m.id = (NvNotifCStr){(const uint8_t*)id, strlen(id)};
  if (body_len > 0u) m.body = (NvNotifCStr){(const uint8_t*)body, body_len};
  m.data = text ? NULL : &encoding;
  m.data_count = text ? 0u : 1u;
  m.received_unix_ms = g_get_real_time() / 1000;
  m.silent = 1u;
  pthread_mutex_lock(&host->mu);
  NvNotifCPushMessageCb cb = host->shutting_down ? NULL : host->cbs.on_push_message;
  void* ctx = host->cbs.ctx;
  pthread_mutex_unlock(&host->mu);
  if (cb != NULL) cb(ctx, &m);
  g_free(body);
  g_free(id);
  g_bytes_unref(bytes);
}

static void nv_linux_push_on_endpoint(NvNotificationsLinuxHost* host, const gchar* endpoint) {
  if (!nv_linux_up_endpoint_valid(endpoint)) return;
  NvLinuxPush* p = &host->push;
  pthread_mutex_lock(&host->mu);
  g_free(p->endpoint);
  p->endpoint = g_strdup(endpoint);
  if (p->op == NV_LINUX_PUSH_OP_REGISTER && p->op_distributor != NULL) {
    /* The distributor accepted this registration: commit it as the one in use. */
    g_free(p->distributor);
    p->distributor = g_strdup(p->op_distributor);
  }
  NvNotifCPushEndpointCb cb = host->shutting_down ? NULL : host->cbs.on_push_endpoint;
  void* ctx = host->cbs.ctx;
  pthread_mutex_unlock(&host->mu);
  nv_linux_push_save(host);
  if (cb != NULL) cb(ctx, NV_NOTIFICATIONS_LINUX_OK, (const uint8_t*)endpoint, strlen(endpoint));
  if (p->op == NV_LINUX_PUSH_OP_REGISTER) {
    g_free(p->op_endpoint);
    p->op_endpoint = g_strdup(endpoint);
    if (p->op_registered) nv_linux_push_complete(host, NV_NOTIFICATIONS_LINUX_OK);
  }
}

static void nv_linux_push_forget(NvNotificationsLinuxHost* host) {
  pthread_mutex_lock(&host->mu);
  g_clear_pointer(&host->push.token, g_free);
  g_clear_pointer(&host->push.endpoint, g_free);
  pthread_mutex_unlock(&host->mu);
  nv_linux_push_save(host);
}

static void nv_linux_connector_call(GDBusConnection* conn, const gchar* sender, const gchar* path,
                                    const gchar* iface, const gchar* method, GVariant* params,
                                    GDBusMethodInvocation* invocation, gpointer user_data) {
  (void)path; (void)iface;
  NvNotificationsLinuxHost* host = (NvNotificationsLinuxHost*)user_data;
  GVariantBuilder out;
  g_variant_builder_init(&out, G_VARIANT_TYPE("a{sv}"));
  GVariant* dict = g_variant_get_child_value(params, 0);
  /* Calls during shutdown, from anyone but the distributor, or with unknown tokens are ignored
   * (spec); the sender is checked first so token comparisons never run for strangers. */
  if (!nv_linux_stopping(host) && nv_linux_push_sender_ok(host, conn, sender) &&
      nv_linux_push_token_ok(host, nv_linux_dict_str(dict, "token"))) {
    if (strcmp(method, "Message") == 0) {
      const gchar* msg_id = nv_linux_dict_str(dict, "id");
      if (msg_id != NULL) g_variant_builder_add(&out, "{sv}", "id", g_variant_new_string(msg_id));
      nv_linux_push_on_message(host, dict);
    } else if (strcmp(method, "NewEndpoint") == 0) {
      nv_linux_push_on_endpoint(host, nv_linux_dict_str(dict, "endpoint"));
    } else if (strcmp(method, "Unregistered") == 0) {
      nv_linux_push_forget(host);
      if (host->push.op == NV_LINUX_PUSH_OP_UNREGISTER) {
        nv_linux_push_complete(host, NV_NOTIFICATIONS_LINUX_OK);
      }
    }
  }
  g_variant_unref(dict);
  g_dbus_method_invocation_return_value(invocation, g_variant_new("(a{sv})", &out));
}

static const GDBusInterfaceVTable kConnectorVTable = {nv_linux_connector_call, NULL, NULL, {0}};

/* Exports the connector object and claims the service name (worker thread). Returns 0 when no
 * service name can be used. */
static int nv_linux_push_export(NvNotificationsLinuxHost* host, GDBusConnection* bus) {
  NvLinuxPush* p = &host->push;
  if (p->object_id != 0u) return 1;
  pthread_mutex_lock(&host->mu);
  gchar* service = g_strdup(p->service);
  pthread_mutex_unlock(&host->mu);
  guint32 result = 0u;
  if (service != NULL) {
    GVariant* reply = g_dbus_connection_call_sync(
        bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "RequestName", g_variant_new("(su)", service, 4u /* DO_NOT_QUEUE */), G_VARIANT_TYPE("(u)"),
        G_DBUS_CALL_FLAGS_NONE, 1500, host->bus_cancel, NULL);
    if (reply != NULL) {
      g_variant_get(reply, "(u)", &result);
      g_variant_unref(reply);
    }
  }
  g_free(service);
  /* 1 = primary owner, 4 = already owned by this connection. Otherwise (e.g. the app's
   * `GApplication` owns its id on another connection) the distributor reaches us through our
   * unique name while the registration stays keyed by the app id. */
  p->owns_name = (result == 1u);
  if (result != 1u && result != 4u) {
    const gchar* unique = g_dbus_connection_get_unique_name(bus);
    if (unique == NULL) return 0;
    pthread_mutex_lock(&host->mu);
    g_free(p->service);
    p->service = g_strdup(unique);
    pthread_mutex_unlock(&host->mu);
  }
  GDBusNodeInfo* node = g_dbus_node_info_new_for_xml(kConnectorXml, NULL);
  if (node == NULL) return 0;
  p->object_id = g_dbus_connection_register_object(bus, NV_LINUX_UP_CONNECTOR_PATH,
                                                   node->interfaces[0], &kConnectorVTable, host,
                                                   NULL, NULL);
  g_dbus_node_info_unref(node);
  return p->object_id != 0u;
}

typedef struct NvLinuxPushCall {
  NvNotificationsLinuxHost* host;
  guint seq;
} NvLinuxPushCall;

static void nv_linux_push_on_reply(GObject* source, GAsyncResult* res, gpointer data) {
  NvLinuxPushCall* call = (NvLinuxPushCall*)data;
  NvNotificationsLinuxHost* host = call->host;
  const int current = call->seq == host->push.op_seq;
  g_free(call);
  host->push.calls_in_flight -= 1u;
  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_finish(G_DBUS_CONNECTION(source), res, &err);
  const int32_t failure = (err != NULL && g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED))
                              ? NV_NOTIFICATIONS_LINUX_CANCELLED : NV_NOTIFICATIONS_LINUX_IO_ERROR;
  if (err != NULL) g_error_free(err);
  NvLinuxPush* p = &host->push;
  if (!current) {
    /* Reply of a superseded operation. */
  } else if (p->op == NV_LINUX_PUSH_OP_REGISTER) {
    const int32_t rc = reply != NULL ? nv_linux_up_parse_register_reply(reply) : failure;
    if (rc != NV_NOTIFICATIONS_LINUX_OK) {
      nv_linux_push_complete(host, rc);
    } else {
      p->op_registered = 1;
      if (p->op_endpoint != NULL) nv_linux_push_complete(host, NV_NOTIFICATIONS_LINUX_OK);
    }
  } else if (p->op == NV_LINUX_PUSH_OP_UNREGISTER) {
    if (reply != NULL) nv_linux_push_forget(host);
    nv_linux_push_complete(host, reply != NULL ? NV_NOTIFICATIONS_LINUX_OK : failure);
  }
  if (reply != NULL) g_variant_unref(reply);
}

/* `Register` replies `(a{sv})`; `Unregister` replies are accepted with any signature (`()` or
 * `(a{sv})`, depending on the distributor). */
static void nv_linux_push_call(NvNotificationsLinuxHost* host, GDBusConnection* bus,
                               const char* distributor, const char* method, GVariant* params,
                               const GVariantType* reply_type) {
  NvLinuxPushCall* call = g_new0(NvLinuxPushCall, 1);
  call->host = host;
  call->seq = host->push.op_seq;
  host->push.calls_in_flight += 1u;
  g_dbus_connection_call(bus, distributor, NV_LINUX_UP_DISTRIBUTOR_PATH,
                         NV_LINUX_UP_DISTRIBUTOR_IFACE, method, params, reply_type,
                         G_DBUS_CALL_FLAGS_NONE, NV_LINUX_PUSH_TIMEOUT_MS, host->bus_cancel,
                         nv_linux_push_on_reply, call);
}

static gboolean nv_linux_push_job_run(gpointer data) {
  NvLinuxPushJob* job = (NvLinuxPushJob*)data;
  NvNotificationsLinuxHost* host = job->host;
  NvLinuxPush* p = &host->push;
  job->ran = 1;
  nv_linux_push_complete(host, NV_NOTIFICATIONS_LINUX_CANCELLED); /* Supersede any older op. */
  GDBusConnection* bus = host->bus;
  if (bus == NULL || nv_linux_stopping(host)) {
    job->cb(job->ctx, NV_NOTIFICATIONS_LINUX_CANCELLED, NULL, 0u);
    return G_SOURCE_REMOVE;
  }
  if (!nv_linux_push_export(host, bus)) {
    job->cb(job->ctx, NV_NOTIFICATIONS_LINUX_IO_ERROR, NULL, 0u);
    return G_SOURCE_REMOVE;
  }
  pthread_mutex_lock(&host->mu);
  if (job->op == NV_LINUX_PUSH_OP_REGISTER && p->token == NULL) p->token = g_uuid_string_random();
  gchar* token = g_strdup(p->token);
  gchar* service = g_strdup(p->service);
  /* Unregister from the distributor the token was registered with, if still known. */
  gchar* distributor = g_strdup(job->op == NV_LINUX_PUSH_OP_UNREGISTER && p->distributor != NULL
                                    ? p->distributor : job->distributor);
  pthread_mutex_unlock(&host->mu);
  if (job->op == NV_LINUX_PUSH_OP_UNREGISTER && token == NULL) {
    job->cb(job->ctx, NV_NOTIFICATIONS_LINUX_OK, NULL, 0u);
  } else {
    p->op = job->op;
    p->op_seq += 1u;
    p->op_cb = job->cb;
    p->op_ctx = job->ctx;
    p->op_distributor = g_strdup(distributor);
    p->op_timeout = g_timeout_source_new(NV_LINUX_PUSH_TIMEOUT_MS + 1000u);
    g_source_set_callback(p->op_timeout, nv_linux_push_on_timeout, host, NULL);
    g_source_attach(p->op_timeout, host->main_ctx);
    if (job->op == NV_LINUX_PUSH_OP_REGISTER) {
      nv_linux_push_call(host, bus, distributor, "Register",
                         nv_linux_up_build_register(service, token, host->app_name, job->vapid),
                         G_VARIANT_TYPE("(a{sv})"));
    } else {
      GVariantBuilder args;
      g_variant_builder_init(&args, G_VARIANT_TYPE("a{sv}"));
      g_variant_builder_add(&args, "{sv}", "token", g_variant_new_string(token));
      nv_linux_push_call(host, bus, distributor, "Unregister", g_variant_new("(a{sv})", &args),
                         NULL);
    }
  }
  g_free(distributor);
  g_free(token);
  g_free(service);
  return G_SOURCE_REMOVE;
}

/* Runs when the job source is destroyed; a job that never ran (host destroyed first) still
 * reports `CANCELLED` so `on_done` fires exactly once. */
static void nv_linux_push_job_free(gpointer data) {
  NvLinuxPushJob* job = (NvLinuxPushJob*)data;
  if (!job->ran) job->cb(job->ctx, NV_NOTIFICATIONS_LINUX_CANCELLED, NULL, 0u);
  g_free(job->distributor);
  g_free(job->vapid);
  g_free(job);
}

static int32_t nv_linux_push_enqueue(NvNotificationsLinuxHost* host, int op, const uint8_t* vapid,
                                     size_t vapid_len, NvNotifCPushEndpointCb cb, void* ctx) {
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  gchar* distributor = nv_linux_push_distributor(host, bus);
  g_object_unref(bus);
  if (distributor == NULL) return NV_NOTIFICATIONS_LINUX_UNSUPPORTED;
  NvLinuxPushJob* job = g_new0(NvLinuxPushJob, 1);
  job->host = host;
  job->op = op;
  job->distributor = distributor;
  job->vapid = vapid_len > 0u ? g_strndup((const gchar*)vapid, vapid_len) : NULL;
  job->cb = cb;
  job->ctx = ctx;
  g_main_context_invoke_full(host->main_ctx, G_PRIORITY_DEFAULT, nv_linux_push_job_run, job,
                             nv_linux_push_job_free);
  return NV_NOTIFICATIONS_LINUX_OK;
}

int32_t nv_notifications_linux_register_push(NvNotificationsLinuxHost* host, const uint8_t* vapid,
                                             size_t vapid_len, NvNotifCPushEndpointCb on_done,
                                             void* ctx) {
  if (host == NULL || on_done == NULL ||
      (vapid_len > 0u && !nv_notif_validate_push_key(vapid, vapid_len))) {
    return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  }
  return nv_linux_push_enqueue(host, NV_LINUX_PUSH_OP_REGISTER, vapid, vapid_len, on_done, ctx);
}

int32_t nv_notifications_linux_unregister_push(NvNotificationsLinuxHost* host,
                                               NvNotifCPushEndpointCb on_done, void* ctx) {
  if (host == NULL || on_done == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  return nv_linux_push_enqueue(host, NV_LINUX_PUSH_OP_UNREGISTER, NULL, 0u, on_done, ctx);
}

void nv_linux_push_shutdown(NvNotificationsLinuxHost* host, GDBusConnection* bus) {
  NvLinuxPush* p = &host->push;
  /* Stop accepting connector calls first, then drain in-flight distributor calls (`bus_cancel`
   * is already cancelled) so no reply outlives the host. */
  if (p->object_id != 0u) g_dbus_connection_unregister_object(bus, p->object_id);
  p->object_id = 0u;
  while (p->calls_in_flight > 0u) g_main_context_iteration(host->main_ctx, TRUE);
  nv_linux_push_complete(host, NV_NOTIFICATIONS_LINUX_CANCELLED);
  if (p->owns_name && p->service != NULL) {
    /* Not cancellable: `bus_cancel` is already cancelled and the name must be released. */
    GVariant* reply = g_dbus_connection_call_sync(
        bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "ReleaseName", g_variant_new("(s)", p->service), NULL, G_DBUS_CALL_FLAGS_NONE, 1500, NULL,
        NULL);
    if (reply != NULL) g_variant_unref(reply);
  }
  pthread_mutex_lock(&host->mu);
  g_clear_pointer(&p->app_id, g_free);
  g_clear_pointer(&p->service, g_free);
  g_clear_pointer(&p->token, g_free);
  g_clear_pointer(&p->endpoint, g_free);
  g_clear_pointer(&p->distributor, g_free);
  pthread_mutex_unlock(&host->mu);
}

#endif /* NV_NOTIFICATIONS_LINUX_HAS_GIO */
