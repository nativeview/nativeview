/* Portable (pure C11, OS-independent) toast helpers shared by the WinRT engine and unit tests:
 * XML payload building, activation-argument encoding/decoding, history XML extraction, and
 * one-shot trigger resolution. */
#ifndef NV_NOTIFICATIONS_WIN_TOAST_XML_H
#define NV_NOTIFICATIONS_WIN_TOAST_XML_H

#include "core.h"
#include <nv/notifications/validation.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Input id of the shared inline-reply box; its text arrives as COM activator user input. */
#define NV_TOAST_REPLY_INPUT_ID "nv_reply"

/* Growable heap byte buffer; `failed` latches on allocation failure or invalid input. */
typedef struct NvToastBuf {
  char* data;
  size_t len;
  size_t cap;
  int failed;
} NvToastBuf;

void nv_toast_buf_free(NvToastBuf* buf);
void nv_toast_buf_append(NvToastBuf* buf, const void* bytes, size_t len);

/* Builds the `<toast>` XML document for `req` into `out` (NUL-terminated UTF-8). `urgent_scenario`
 * adds `scenario="urgent"` for `URGENCY_CRITICAL` (Windows 11 22H2+). Returns 1 on success. */
int nv_toast_xml_build(const NvNotificationsWinShowRequest* req, int urgent_scenario,
                       NvToastBuf* out);

/* Appends the percent-encoded activation arguments for `req` (body click when
 * `action_index == NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX`). */
int nv_toast_args_encode(const NvNotificationsWinShowRequest* req, uint32_t action_index,
                         NvToastBuf* out);

/* Decoded activation arguments; slices point into `scratch`. */
typedef struct NvToastArgs {
  NvNotificationsWinStr id;
  NvNotificationsWinStr action_id;
  NvNotificationsWinStr url;
  NvNotificationsWinData data[NV_MAX_NOTIFICATION_DATA_ENTRIES];
  size_t data_count;
  uint32_t action_index;
  uint8_t text_input;
  size_t scratch_len;
  uint8_t scratch[NV_MAX_NOTIFICATION_ID_BYTES + NV_MAX_NOTIFICATION_ACTION_ID_BYTES +
                  NV_MAX_NOTIFICATION_URL_BYTES +
                  NV_MAX_NOTIFICATION_DATA_ENTRIES * (NV_MAX_NOTIFICATION_DATA_KEY_BYTES +
                                                      NV_MAX_NOTIFICATION_DATA_VALUE_BYTES)];
} NvToastArgs;

/* Decodes and validates `args`; returns 1 when a valid notification id was found. */
int nv_toast_args_decode(const uint8_t* args, size_t len, NvToastArgs* out);

/* Extracts the XML-unescaped `<toast launch>` attribute and the first `<text>` element (title)
 * from a serialized toast document. `launch`/`title` must hold `cap` bytes each. */
int nv_toast_xml_extract(const uint8_t* xml, size_t len, uint8_t* launch, size_t launch_cap,
                         size_t* launch_len, uint8_t* title, size_t title_cap, size_t* title_len);

/* Builds the 16-hex-digit toast `Tag` (XXH64 of the notification id): fits every Windows 10/11
 * tag limit and keeps arbitrary 128-byte ids addressable. `out` receives 17 bytes. */
void nv_toast_tag_for_id(const uint8_t* id, size_t id_len, char out[17]);

#define NV_TOAST_TRIGGER_NOW 0
#define NV_TOAST_TRIGGER_SCHEDULED 1
#define NV_TOAST_TRIGGER_UNSUPPORTED -1
#define NV_TOAST_TRIGGER_INVALID -2

/* Resolves a one-shot trigger to an absolute Unix ms delivery time (calendar kinds use local
 * time). Repeating triggers return `UNSUPPORTED`: Windows schedules only one-shot toasts. */
int nv_toast_trigger_resolve(const NvHybridNotificationTrigger* trigger, int64_t now_ms,
                             int64_t* out_fire_ms);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_WIN_TOAST_XML_H */
