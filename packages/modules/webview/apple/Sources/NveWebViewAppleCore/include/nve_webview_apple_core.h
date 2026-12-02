#ifndef NVE_WEBVIEW_APPLE_CORE_H
#define NVE_WEBVIEW_APPLE_CORE_H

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
  NVE_WEBVIEW_APPLE_OK = 0,
  NVE_WEBVIEW_APPLE_UNSUPPORTED = -2,
  NVE_WEBVIEW_APPLE_PERMISSION_DENIED = -3,
  NVE_WEBVIEW_APPLE_INVALID_ARG = -4,
  NVE_WEBVIEW_APPLE_NOT_FOUND = -5,
  NVE_WEBVIEW_APPLE_CANCELLED = -6,
  NVE_WEBVIEW_APPLE_INTERNAL = -8,
};

typedef struct NveWebViewAppleRegistry NveWebViewAppleRegistry;

typedef struct NveWebViewAppleCapabilities {
  bool supported;
  bool supports_evaluate_script;
  bool supports_post_message;
  bool supports_history_query;
  bool supports_load_html;
} NveWebViewAppleCapabilities;

typedef struct NveWebViewAppleNavState {
  uint32_t progress_bps;
  bool can_go_back;
  bool can_go_forward;
  bool is_loading;
  bool attached;
} NveWebViewAppleNavState;

typedef void (*NveWebViewAppleBytesFn)(void * _Nullable ctx, const char * _Nullable utf8, size_t len);
typedef void (*NveWebViewAppleEvalDoneFn)(
    void * _Nullable ctx, int32_t status, const char * _Nullable utf8, size_t len);

typedef struct NveWebViewAppleEventCallbacks {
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
} NveWebViewAppleEventCallbacks;

/// Returns `true` if `url` has raw length `<= NVE_WEBVIEW_MAX_URL_BYTES`, zero ASCII control
/// characters (`< 0x20` or `0x7F`), and (after optional leading ASCII spaces) uses a safe scheme
/// (`https://<authority>`, `http://<authority>` with non-empty, space-free authority, or exact
/// `about:blank`).
bool nve_apple_webview_is_safe_url(const char * _Nullable url, size_t len);

/// Returns the process-wide default registry shared by Direct-FFI hosts and `WebViewTablePlugin`.
NveWebViewAppleRegistry * _Nonnull nve_webview_apple_registry_shared(void);

/// Creates an isolated registry (for unit tests); release with `nve_webview_apple_registry_destroy`.
NveWebViewAppleRegistry * _Nonnull nve_webview_apple_registry_create(void);

/// Retains a non-shared registry handle so view containers outliving the host never UAF.
/// No-op on the process-wide shared registry or NULL.
void nve_webview_apple_registry_retain(NveWebViewAppleRegistry * _Nullable reg);

/// Releases a previously retained registry handle, freeing storage when the last ref drops.
/// No-op on the process-wide shared registry or NULL.
void nve_webview_apple_registry_release(NveWebViewAppleRegistry * _Nullable reg);

/// Tears down all sessions, cancels pending evaluations, and releases the owner's reference
/// to an isolated registry.
void nve_webview_apple_registry_destroy(NveWebViewAppleRegistry * _Nullable reg);

/// Installs or replaces event callbacks for push events emitted by `reg`.
/// Mutates callbacks on the main thread so any in-flight `WKWebView` delegate callback completes
/// before returning.
void nve_webview_apple_set_event_callbacks(
    NveWebViewAppleRegistry * _Nonnull reg, NveWebViewAppleEventCallbacks callbacks);

/// Clears event callbacks on `reg` iff the currently installed `ctx` equals `expected_ctx`
/// (or unconditionally when `expected_ctx == NULL`). Synchronizes on the main thread so any
/// in-flight `WKWebView` delegate callback completes before returning.
void nve_webview_apple_clear_callbacks(
    NveWebViewAppleRegistry * _Nonnull reg, void * _Nullable expected_ctx);

/// Queries platform WebView capabilities.
NveWebViewAppleCapabilities nve_webview_apple_capabilities(void);

/// Synchronously creates a surface-owned `WKWebView` session and writes its non-zero ID to `out_id`.
int32_t nve_webview_apple_create_session(
    NveWebViewAppleRegistry * _Nonnull reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    const char * _Nullable initial_url,
    size_t initial_url_len,
    bool allows_back_forward,
    bool javascript_enabled,
    const char * _Nullable user_agent,
    size_t user_agent_len,
    uint32_t * _Nonnull out_session_id);

/// Closes and releases `session_id`, cancelling any in-flight script evaluations.
int32_t nve_webview_apple_close_session(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

/// Closes every session owned by `(surface_id, reload_gen)` (no-op when `surface_id == 0`).
void nve_webview_apple_on_surface_teardown(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen);

int32_t nve_webview_apple_navigate(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable url, size_t url_len);

int32_t nve_webview_apple_load_html(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable html, size_t html_len,
    const char * _Nullable base_url, size_t base_url_len);

int32_t nve_webview_apple_reload(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nve_webview_apple_stop_loading(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nve_webview_apple_go_back(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nve_webview_apple_go_forward(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen, uint32_t session_id);

int32_t nve_webview_apple_set_allows_back_forward(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, bool enabled);

int32_t nve_webview_apple_navigation_state(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NveWebViewAppleNavState * _Nonnull out_state);

int32_t nve_webview_apple_current_url(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, NveWebViewAppleBytesFn _Nonnull sink, void * _Nullable sink_ctx);

int32_t nve_webview_apple_post_message(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint32_t session_id, const char * _Nullable message, size_t message_len);

void nve_webview_apple_evaluate_script(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t surface_id, uint32_t reload_gen,
    uint64_t request_id, uint32_t session_id, const char * _Nullable script, size_t script_len,
    NveWebViewAppleEvalDoneFn _Nonnull done_fn, void * _Nullable done_ctx);

void nve_webview_apple_cancel(NveWebViewAppleRegistry * _Nonnull reg, uint64_t request_id);

/// Returns active session count in `reg` (for tests and diagnostics).
size_t nve_webview_apple_session_count(NveWebViewAppleRegistry * _Nonnull reg);

#if defined(__OBJC__) && !TARGET_OS_TV && !TARGET_OS_WATCH
/// Attaches `session_id`'s `WKWebView` into `containerView` with a strict 1-to-1 mount lock:
/// refuses to steal a session already mounted in another live container view.
bool nve_webview_apple_attach_view(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t session_id, id _Nonnull containerView, bool scrollEnabled);

/// Detaches `session_id`'s `WKWebView` from `containerView` iff `containerView` holds the mount lock.
void nve_webview_apple_detach_view(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t session_id, id _Nonnull containerView);

/// Returns the live `WKWebView` for `session_id`, or `nil` if not found (tests & host inspection).
WKWebView * _Nullable nve_webview_apple_session_webview(
    NveWebViewAppleRegistry * _Nonnull reg, uint32_t session_id);
#endif

#ifdef __cplusplus
}
#endif

#endif /* NVE_WEBVIEW_APPLE_CORE_H */
