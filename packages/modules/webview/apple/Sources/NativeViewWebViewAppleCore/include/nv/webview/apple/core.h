#ifndef NV_WEBVIEW_APPLE_CORE_H
#define NV_WEBVIEW_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_TV && !TARGET_OS_WATCH
#import <WebKit/WebKit.h>
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

enum {
  NV_WEBVIEW_APPLE_OK = 0,
  NV_WEBVIEW_APPLE_UNSUPPORTED = -2,
  NV_WEBVIEW_APPLE_PERMISSION_DENIED = -3,
  NV_WEBVIEW_APPLE_INVALID_ARG = -4,
  NV_WEBVIEW_APPLE_NOT_FOUND = -5,
  NV_WEBVIEW_APPLE_CANCELLED = -6,
  NV_WEBVIEW_APPLE_INTERNAL = -8,
};

typedef struct NvWebViewAppleRegistry NvWebViewAppleRegistry;

typedef struct NvWebViewAppleCapabilities {
  bool supported;
  bool supports_evaluate_script;
  bool supports_post_message;
  bool supports_history_query;
  bool supports_load_html;
} NvWebViewAppleCapabilities;

typedef struct NvWebViewAppleNavState {
  uint32_t progress_bps;
  bool can_go_back;
  bool can_go_forward;
  bool is_loading;
  bool attached;
} NvWebViewAppleNavState;

typedef void (*NvWebViewAppleBytesFn)(void * _Nullable ctx, const char * _Nullable utf8, size_t len);
typedef void (*NvWebViewAppleEvalDoneFn)(
    void * _Nullable ctx, int32_t status, const char * _Nullable utf8, size_t len);

typedef struct NvWebViewAppleEventCallbacks {
  void * _Nullable ctx;
  void (* _Nullable on_load_start)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id,
      const char * _Nullable url, size_t url_len);
  void (* _Nullable on_load_end)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id,
      const char * _Nullable url, size_t url_len, bool can_go_back, bool can_go_forward);
  void (* _Nullable on_error)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id,
      int32_t code, const char * _Nullable msg, size_t msg_len);
  void (* _Nullable on_message)(
      void * _Nullable ctx, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id,
      const char * _Nullable body, size_t body_len);
} NvWebViewAppleEventCallbacks;

/// Returns `true` if `url` has raw length `<= NV_WEBVIEW_MAX_URL_BYTES`, zero ASCII control
/// characters (`< 0x20` or `0x7F`), and (after optional leading ASCII spaces) uses a safe scheme
/// (`https://<authority>`, `http://<authority>` with non-empty, space-free authority, or exact
/// `about:blank`).
bool nv_apple_webview_is_safe_url(const char * _Nullable url, size_t len);

/// Returns `true` if `partition` is a valid `WebViewConfig::data_partition` (`1..=128` ASCII
/// `[A-Za-z0-9._-]`, never `"."` and never containing `".."`).
bool nv_apple_webview_is_valid_data_partition(const char * _Nullable partition, size_t len);

/// Returns the process-wide default registry shared by Direct-FFI hosts and `WebViewTablePlugin`.
NvWebViewAppleRegistry * _Nonnull nv_webview_apple_registry_shared(void);

/// Creates an isolated registry (for unit tests); release with `nv_webview_apple_registry_destroy`.
NvWebViewAppleRegistry * _Nonnull nv_webview_apple_registry_create(void);

/// Retains a non-shared registry handle so view containers outliving the host never UAF.
/// No-op on the process-wide shared registry or NULL.
void nv_webview_apple_registry_retain(NvWebViewAppleRegistry * _Nullable reg);

/// Releases a previously retained registry handle, freeing storage when the last ref drops.
/// No-op on the process-wide shared registry or NULL.
void nv_webview_apple_registry_release(NvWebViewAppleRegistry * _Nullable reg);

/// Tears down all sessions, cancels pending evaluations, and releases the owner's reference
/// to an isolated registry.
void nv_webview_apple_registry_destroy(NvWebViewAppleRegistry * _Nullable reg);

/// Installs or replaces event callbacks for push events emitted by `reg`.
/// Mutates callbacks on the main thread so any in-flight `WKWebView` delegate callback completes
/// before returning.
void nv_webview_apple_set_event_callbacks(
    NvWebViewAppleRegistry * _Nonnull reg, NvWebViewAppleEventCallbacks callbacks);

/// Clears event callbacks on `reg` iff the currently installed `ctx` equals `expected_ctx`
/// (or unconditionally when `expected_ctx == NULL`). Synchronizes on the main thread so any
/// in-flight `WKWebView` delegate callback completes before returning.
void nv_webview_apple_clear_callbacks(
    NvWebViewAppleRegistry * _Nonnull reg, void * _Nullable expected_ctx);

/// Queries platform WebView capabilities.
NvWebViewAppleCapabilities nv_webview_apple_capabilities(void);

/// Synchronously creates a surface-owned `WKWebView` session and writes its non-zero ID to `out_id`.
int32_t nv_webview_apple_create_session(
    NvWebViewAppleRegistry * _Nonnull reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    const char * _Nullable initial_url,
    size_t initial_url_len,
    bool allows_back_forward,
    bool javascript_enabled,
    const char * _Nullable user_agent,
    size_t user_agent_len,
    bool has_data_partition,
    const char * _Nullable data_partition,
    size_t data_partition_len,
    bool ephemeral,
    uint32_t * _Nonnull out_session_id);

/// Closes and releases `session_id`, cancelling any in-flight script evaluations.
int32_t nv_webview_apple_close_session(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

/// Closes every session owned by `(surface_id, reload_gen)` (no-op when `surface_id == 0`).
void nv_webview_apple_on_surface_teardown(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen);

int32_t nv_webview_apple_navigate(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable url, size_t url_len);

int32_t nv_webview_apple_load_html(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable html, size_t html_len,
    const char * _Nullable base_url, size_t base_url_len);

int32_t nv_webview_apple_reload(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nv_webview_apple_stop_loading(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nv_webview_apple_go_back(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nv_webview_apple_go_forward(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nv_webview_apple_set_allows_back_forward(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, bool enabled);

int32_t nv_webview_apple_navigation_state(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NvWebViewAppleNavState * _Nonnull out_state);

int32_t nv_webview_apple_current_url(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NvWebViewAppleBytesFn _Nonnull sink, void * _Nullable sink_ctx);

int32_t nv_webview_apple_post_message(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable message, size_t message_len);

void nv_webview_apple_evaluate_script(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint64_t request_id, uint32_t session_id, const char * _Nullable script, size_t script_len,
    NvWebViewAppleEvalDoneFn _Nonnull done_fn, void * _Nullable done_ctx);

void nv_webview_apple_cancel(NvWebViewAppleRegistry * _Nonnull reg, uint64_t request_id);

/// Returns active session count in `reg` (for tests and diagnostics).
size_t nv_webview_apple_session_count(NvWebViewAppleRegistry * _Nonnull reg);

#if defined(__OBJC__) && !TARGET_OS_TV && !TARGET_OS_WATCH
/// Attaches `session_id`'s `WKWebView` into `containerView` with a strict 1-to-1 mount lock:
/// refuses to steal a session already mounted in another live container view.
bool nv_webview_apple_attach_view(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t session_id, id _Nonnull containerView, bool scrollEnabled);

/// Detaches `session_id`'s `WKWebView` from `containerView` iff `containerView` holds the mount lock.
void nv_webview_apple_detach_view(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t session_id, id _Nonnull containerView);

/// Returns the live `WKWebView` for `session_id`, or `nil` if not found (tests & host inspection).
WKWebView * _Nullable nv_webview_apple_session_webview(
    NvWebViewAppleRegistry * _Nonnull reg, uint32_t session_id);
#endif

#ifdef __cplusplus
}
#endif

#endif /* NV_WEBVIEW_APPLE_CORE_H */
