/* HTTP requests through WinHTTP, one exchange per request and origin.
 *
 * An exchange belongs to one thread at a time. Operations start with `send`, `write`, `receive` or
 * `query` and end when `wait` no longer answers `NV_HTTP_WAIT_PENDING`; only `nv_http_win_exchange_abort`
 * may be called in between. Memory passed to `write` stays borrowed until then. */
#ifndef NV_HTTP_WINDOWS_TRANSPORT_H
#define NV_HTTP_WINDOWS_TRANSPORT_H

#include <nv/http/nv_transport_abi.generated.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvHttpWinSession NvHttpWinSession;
typedef struct NvHttpWinExchange NvHttpWinExchange;

/* Bits of the newer protocols this system can speak: 1 for HTTP/2, 2 for HTTP/3. */
uint8_t nv_http_win_protocols(void);

/* Return an `NvModStatus`. `UNSUPPORTED` means that the system lacks a requested protection. */
int32_t nv_http_win_session_open(const NvHttpTransportConfig* config, NvHttpWinSession** out);
void nv_http_win_session_close(NvHttpWinSession* session);

int32_t nv_http_win_exchange_open(NvHttpWinSession* session, const NvHttpHop* hop,
                                  NvHttpWinExchange** out);
/* Aborts what is running and frees the exchange. */
void nv_http_win_exchange_close(NvHttpWinExchange* exchange);
/* Ends the request. Memory borrowed by a running operation is released on return. */
void nv_http_win_exchange_abort(NvHttpWinExchange* exchange);

void nv_http_win_exchange_send(NvHttpWinExchange* exchange);
void nv_http_win_exchange_write(NvHttpWinExchange* exchange, const uint8_t* data, uint32_t len);
void nv_http_win_exchange_receive(NvHttpWinExchange* exchange);
/* Asks how many response bytes can be read without waiting for the network. */
void nv_http_win_exchange_query(NvHttpWinExchange* exchange);
/* Reads at most as many bytes as the last query reported into `buffer`, which stays borrowed. */
void nv_http_win_exchange_read(NvHttpWinExchange* exchange, uint8_t* buffer, uint32_t len);

/* Returns an `NvHttpWait`; `count` receives the bytes written, available, or read. */
uint8_t nv_http_win_exchange_wait(NvHttpWinExchange* exchange, uint32_t timeout_ms, uint32_t* count);

/* The response's status line and header lines, valid until the next operation. */
NvStrSlice nv_http_win_exchange_head(NvHttpWinExchange* exchange);
/* The name resolved to connect for the last `send`: the proxy's when the settings chose one. Empty when
 * an open connection was used or there was nothing to resolve. Valid until the next operation. */
NvStrSlice nv_http_win_exchange_resolved(NvHttpWinExchange* exchange);
void nv_http_win_exchange_connection(NvHttpWinExchange* exchange, NvHttpConnection* out);

/* Answers a challenge of the origin or the proxy; `scheme` is an `HttpAuthChallengeKind`. The hop must
 * have been opened with `NV_HTTP_HOP_AUTHENTICATE`. */
int32_t nv_http_win_exchange_authenticate(NvHttpWinExchange* exchange, bool proxy, uint8_t scheme,
                                          NvStrSlice username, NvStrSlice password);
/* Replaces the session's client certificate for this exchange. */
int32_t nv_http_win_exchange_identify(NvHttpWinExchange* exchange, const NvHttpIdentity* identity);

#ifdef __cplusplus
}
#endif

#endif
