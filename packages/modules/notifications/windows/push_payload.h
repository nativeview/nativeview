/* Portable C11 decoder for WNS raw push payloads (`IRawNotification::Content`, UTF-8).
 *
 * A payload whose first non-whitespace byte is `{` and that parses as one strict RFC 8259 JSON
 * object is read as `{ "id", "title", "body", "url", "data" }`:
 * - `id` (string or number): message id when it passes the notification id policy, else
 *   `wns-<seq>`.
 * - `title` / `body` (strings): control/Bidi-stripped (body keeps line breaks and tabs), cut on a
 *   UTF-8 boundary at the title/body caps, and dropped when nothing visible remains.
 * - `url` (string): kept only when it passes the deep-link URL policy (no `javascript:` / `data:`).
 * - `data` (object): its string / number / boolean members become data entries (first
 *   occurrence of a key wins; nested values, `null`, and entries failing the key/value policy are
 *   skipped; at most `NV_MAX_NOTIFICATION_DATA_ENTRIES`). Without a `data` object, the other
 *   top-level scalar members (except `nv_*` keys) are used instead.
 * - The message is silent unless it carries a title or a body.
 * Every other payload (plain text, malformed JSON, arrays) is delivered verbatim as a sanitized,
 * cut-to-cap silent `body`. */
#ifndef NV_NOTIFICATIONS_WIN_PUSH_PAYLOAD_H
#define NV_NOTIFICATIONS_WIN_PUSH_PAYLOAD_H

#include <nv/notifications/nv_notifications_core_abi.generated.h>
#include <nv/notifications/validation.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* WNS rejects raw notifications larger than 5 KB; larger content is never decoded. */
#define NV_WIN_PUSH_MAX_PAYLOAD_BYTES 5120u
/* Maximum nesting depth of skipped JSON objects / arrays. */
#define NV_WIN_PUSH_MAX_JSON_DEPTH 16

/* Decoded message; every slice in `msg` borrows this struct. */
typedef struct NvWinPushPayload {
  NvNotifCPushMessage msg;
  NvNotifCDataEntry data[NV_MAX_NOTIFICATION_DATA_ENTRIES];
  char fallback_id[32];
  /* Decoded strings never outgrow their JSON source spans, so both buffers fit the payload cap. */
  uint8_t arena[NV_WIN_PUSH_MAX_PAYLOAD_BYTES];
  uint8_t scratch[NV_WIN_PUSH_MAX_PAYLOAD_BYTES];
  size_t arena_len;
} NvWinPushPayload;

/* Decodes `utf8[0..len)` into `out` (`seq` names the `wns-<seq>` fallback id). Returns 0 and
 * leaves `out` unusable when the payload exceeds `NV_WIN_PUSH_MAX_PAYLOAD_BYTES` or is not
 * NUL-free UTF-8. `msg.received_unix_ms` is left at 0 for the caller. */
int nv_win_push_payload_decode(const uint8_t* utf8, size_t len, uint64_t seq,
                               NvWinPushPayload* out);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_WIN_PUSH_PAYLOAD_H */
