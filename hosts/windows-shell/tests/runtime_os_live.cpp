// Windows-only live OS runtime verification:
//   - Media Foundation (`mfplay.dll`) live COM `IMFPMediaPlayer` lifecycle on a real Win32 HWND
//   - Microsoft Edge WebView2 (`WebView2Loader.dll`) live `ICoreWebView2` init, pre- and
//     post-attach `loadHtml`, JS eval, and rejection of script-initiated `data:text/html` navigation
//   - RFC 8252 Winsock2 loopback HTTP callback & cancel (`nv_web_auth_win_*`)
//   - `Shell_NotifyIconW` over `HWND_MESSAGE` (`WindowsNotificationsHost`)
//   - COM STA `IFileOpenDialog` + `IFileDialogEvents` + deterministic `WM_CLOSE` cancel
//   - `combase.dll` / `AssocQueryStringW` (`ASSOCF_IS_PROTOCOL`, `ASSOCSTR_APPID` = 21) share probe
#include <winsock2.h>
#include <ws2tcpip.h>

#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/filesystem/windows/host.hpp>
#include <nv/windows/host_window.hpp>

#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
#include <nv/notifications/windows/host.h>
#endif
#if defined(NV_MOD_SHARE) && NV_MOD_SHARE
#include <nv/share/windows/core.h>
#endif
#if defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/windows/host.hpp>
#endif
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW
#include <nv/webview/windows/host.hpp>
#endif

#include <objbase.h>
#include <shlwapi.h>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#if defined(NV_MOD_WEB_AUTH) && NV_MOD_WEB_AUTH
extern "C" {
struct NvWebAuthWinHost;
using nv_web_auth_win_done_cb = void (*)(void*, int32_t, uint8_t, const uint8_t*, size_t);
using nv_web_auth_win_launcher_cb = int32_t (*)(void*, const char*, uint16_t);
NvWebAuthWinHost* nv_web_auth_win_create(void);
void nv_web_auth_win_destroy(NvWebAuthWinHost*);
uint8_t nv_web_auth_win_can_authenticate(NvWebAuthWinHost*);
int32_t nv_web_auth_win_authenticate(NvWebAuthWinHost*, const uint8_t*, size_t, const uint8_t*,
                                     size_t, uint8_t, nv_web_auth_win_done_cb, void*);
int32_t nv_web_auth_win_cancel(NvWebAuthWinHost*);
void nv_web_auth_win_set_launcher(NvWebAuthWinHost*, nv_web_auth_win_launcher_cb, void*);
}
#endif

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace hy = nv::hybrid;

constexpr NvSurfaceToken kLiveSurf{410u, 1u};

void pump_msgs_brief() {
  MSG msg{};
  for (int i = 0; i < 200 && ::PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
}

bool is_interactive_winsta() noexcept {
  HWINSTA station = ::GetProcessWindowStation();
  if (station == nullptr) return false;
  USEROBJECTFLAGS flags{};
  DWORD needed = 0u;
  if (!::GetUserObjectInformationW(station, UOI_FLAGS, &flags, sizeof(flags), &needed)) {
    return false;
  }
  return (flags.dwFlags & WSF_VISIBLE) != 0u;
}

#if defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
void test_live_mfplay_video_com() {
  const HRESULT com_hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  NvWinHostWindow window(
      WinHostWindowOptions{.title = "nv-mfplay-live", .width = 320, .height = 240, .quit_on_destroy = false});
  std::string err;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &err));
  pump_msgs_brief();

  auto reg = nv::video_windows::create_isolated_registry();
  nv::video_windows::WinVideoHost host(reg);
  const hy::VideoCapabilities caps = host.capabilities(kLiveSurf);
  NV_CHECK(caps.supported);

  hy::VideoPlayerConfig cfg{};
  cfg.sourceUri = "https://example.com/sample.mp4";
  cfg.volume = 0.75f;
  cfg.playbackRate = 1.0f;
  cfg.progressIntervalMs = 0u;
  const uint32_t sid = host.createSession(kLiveSurf, cfg);
  NV_CHECK(sid != 0u && nv::video_windows::registry_session_count(reg) == 1u);
  NV_CHECK(!nv::video_windows::session_has_live_player(reg, sid));

  // Attach to the real Win32 HWND -> instantiates live COM `IMFPMediaPlayer` via `MFPCreateMediaPlayer`.
  NV_CHECK(nv::video_windows::attach_session_hwnd(reg, sid, window.hwnd(), NV_VIDEO_RESIZE_MODE_CONTAIN));
  pump_msgs_brief();
  NV_CHECK(nv::video_windows::session_has_live_player(reg, sid));

  host.setVolume(kLiveSurf, sid, 0.4f);
  host.setMuted(kLiveSurf, sid, true);
  host.setPlaybackRate(kLiveSurf, sid, 1.25f);
  host.pause(kLiveSurf, sid);
  nv::video_windows::update_session_video(reg, sid, NV_VIDEO_RESIZE_MODE_COVER);
  pump_msgs_brief();

  const hy::VideoPlaybackSnapshot snap = host.playbackState(kLiveSurf, sid);
  NV_CHECK(snap.muted && snap.volume >= 0.39f && snap.volume <= 0.41f);
  NV_CHECK(snap.playbackRate >= 1.24f && snap.playbackRate <= 1.26f);

  nv::video_windows::detach_session_hwnd(reg, sid, window.hwnd());
  host.onSurfaceTeardown(kLiveSurf);
  NV_CHECK(nv::video_windows::registry_session_count(reg) == 0u);
  NV_CHECK(!nv::video_windows::session_has_live_player(reg, sid));

  window.close();
  pump_msgs_brief();
  if (SUCCEEDED(com_hr)) ::CoUninitialize();
}
#endif

#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW
void test_live_webview2_com() {
  const HRESULT com_hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  // Declare sink state BEFORE `WinWebViewHost` so it outlives `~WinWebViewHost()`.
  struct Wv2SinkState {
    std::atomic<uint32_t> load_ends{0u};
    std::atomic<uint32_t> errors{0u};
  } sink_state;

  auto reg = nv::webview_windows::create_isolated_registry();
  nv::webview_windows::WinWebViewHost host(reg);
  const hy::WebViewCapabilities caps = host.capabilities(kLiveSurf);
  if (!caps.supported) {
    std::fprintf(stderr, "runtime_os_live: WebView2Loader.dll unavailable on PATH; skipping live WebView2 COM branch\n");
    if (SUCCEEDED(com_hr)) ::CoUninitialize();
    return;
  }

  const auto on_event = [](void* ctx, NvSurfaceToken, NvHostServiceId, uint32_t event_id,
                           uint32_t, const uint8_t*, size_t) noexcept -> int32_t {
    auto* st = static_cast<Wv2SinkState*>(ctx);
    if (event_id == NV_MOD_WEB_VIEW_EVENT_LOAD_END) {
      st->load_ends.fetch_add(1u, std::memory_order_release);
    } else if (event_id == NV_MOD_WEB_VIEW_EVENT_ERROR) {
      st->errors.fetch_add(1u, std::memory_order_release);
    }
    return NV_MOD_OK;
  };
  host.set_event_sink(NvDirectEventSink{&sink_state, on_event});

  NvWinHostWindow window(
      WinHostWindowOptions{.title = "nv-wv2-live", .width = 360, .height = 240, .quit_on_destroy = false});
  std::string err;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &err));
  pump_msgs_brief();

  auto wait_load_count = [&](uint32_t target, int seconds) {
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(seconds);
    while (sink_state.load_ends.load(std::memory_order_acquire) < target &&
           std::chrono::steady_clock::now() < deadline) {
      pump_msgs_brief();
      ::Sleep(15u);
    }
    return sink_state.load_ends.load(std::memory_order_acquire) >= target;
  };

  auto eval_js = [&](uint32_t sid, uint64_t req_id, std::string_view script) -> std::string {
    std::mutex mu;
    bool done = false;
    int32_t st = -999;
    std::string out;
    host.evaluateScript(kLiveSurf, req_id, sid, script, [&](int32_t code, std::string json) {
      std::lock_guard<std::mutex> lock(mu);
      st = code;
      out = std::move(json);
      done = true;
    });
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(10);
    while (std::chrono::steady_clock::now() < deadline) {
      pump_msgs_brief();
      {
        std::lock_guard<std::mutex> lock(mu);
        if (done) break;
      }
      ::Sleep(15u);
    }
    std::lock_guard<std::mutex> lock(mu);
    NV_CHECK(done && st == NV_MOD_OK);
    return out;
  };

  hy::WebViewConfig cfg{};
  cfg.initialUrl = "https://example.com";
  cfg.allowsBackForward = true;
  cfg.javascriptEnabled = true;
  const uint32_t sid = host.createSession(kLiveSurf, cfg);
  NV_CHECK(sid != 0u);

  // 1. Pre-attach `loadHtml` (exercises `Handlers.cpp::ctrl_invoke` `NavigateToString`).
  host.loadHtml(kLiveSurf, sid, "<!doctype html><html><body><p id='nv'>pre</p></body></html>",
                std::nullopt);
  NV_CHECK(nv::webview_windows::attach_session_hwnd(reg, sid, window.hwnd(), 360, 240, true));
  NV_CHECK(wait_load_count(1u, 15));
  NV_CHECK(eval_js(sid, 77u, "1 + 1") == "2");

  // 2. Post-attach `loadHtml` (exercises `Host.cpp::loadHtml` live `wv2 != nullptr` path).
  host.loadHtml(kLiveSurf, sid, "<!doctype html><html><body><p id='nv2'>post-attach</p></body></html>",
                std::nullopt);
  NV_CHECK(wait_load_count(2u, 10));
  NV_CHECK(eval_js(sid, 78u, "document.getElementById('nv2').textContent") == "\"post-attach\"");

  // 3. Untrusted script-initiated `data:text/html` navigation must be canceled by `nav_start_invoke`.
  (void)eval_js(sid, 79u, "window.location.href = 'data:text/html,<p id=\"pwn\">bad</p>'; 'sent'");
  for (int i = 0; i < 20; ++i) {
    pump_msgs_brief();
    ::Sleep(15u);
  }
  NV_CHECK(sink_state.load_ends.load(std::memory_order_acquire) == 2u);
  NV_CHECK(eval_js(sid, 80u, "document.getElementById('nv2') ? document.getElementById('nv2').textContent : 'missing'") ==
           "\"post-attach\"");

  nv::webview_windows::update_session_bounds(reg, sid, 400, 300, true);
  nv::webview_windows::detach_session_hwnd(reg, sid, window.hwnd());
  host.onSurfaceTeardown(kLiveSurf);
  NV_CHECK(nv::webview_windows::registry_session_count(reg) == 0u);

  window.close();
  pump_msgs_brief();
  if (SUCCEEDED(com_hr)) ::CoUninitialize();
  std::printf("live Edge WebView2 COM + pre/post-attach loadHtml + data:text/html block: ok\n");
}
#endif

#if defined(NV_MOD_WEB_AUTH) && NV_MOD_WEB_AUTH
void test_live_web_auth_loopback() {
  NvWebAuthWinHost* host = nv_web_auth_win_create();
  NV_CHECK(host != nullptr);
  NV_CHECK(nv_web_auth_win_can_authenticate(host) == 1u);

  struct DoneState {
    std::mutex mu;
    std::condition_variable cv;
    bool done = false;
    int32_t status = -999;
    uint8_t outcome = 0u;
    std::string callback_url;
  } st;

  const auto on_done = [](void* ctx, int32_t status, uint8_t outcome, const uint8_t* url,
                          size_t url_len) noexcept {
    auto* s = static_cast<DoneState*>(ctx);
    {
      std::lock_guard<std::mutex> lock(s->mu);
      s->status = status;
      s->outcome = outcome;
      if (url != nullptr && url_len > 0u) {
        s->callback_url.assign(reinterpret_cast<const char*>(url), url_len);
      }
      s->done = true;
    }
    s->cv.notify_all();
  };

  struct LauncherCtx {
    std::atomic<bool> http_200{false};
    std::thread client_thread;
  } lctx;

  const auto launcher = [](void* ctx, const char*, uint16_t port) noexcept -> int32_t {
    auto* lc = static_cast<LauncherCtx*>(ctx);
    lc->client_thread = std::thread([lc, port]() {
      SOCKET s = ::socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
      if (s == INVALID_SOCKET) return;
      sockaddr_in addr{};
      addr.sin_family = AF_INET;
      addr.sin_port = htons(port);
      addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
      if (::connect(s, reinterpret_cast<const sockaddr*>(&addr), sizeof(addr)) == 0) {
        static constexpr char kReq[] =
            "GET /callback?code=win11_live&state=s42 HTTP/1.1\r\n"
            "Host: 127.0.0.1\r\n"
            "Connection: close\r\n\r\n";
        (void)::send(s, kReq, static_cast<int>(sizeof(kReq) - 1u), 0);
        char buf[512]{};
        const int n = ::recv(s, buf, static_cast<int>(sizeof(buf) - 1u), 0);
        if (n > 0 && std::strstr(buf, "200 OK") != nullptr) {
          lc->http_200.store(true, std::memory_order_release);
        }
      }
      ::closesocket(s);
    });
    return NV_MOD_OK;
  };

  nv_web_auth_win_set_launcher(host, launcher, &lctx);
  static constexpr char kAuthUrl[] =
      "https://auth.example.com/authorize?client_id=nv&redirect_uri=http%3A%2F%2F127.0.0.1%2Fcallback";
  static constexpr char kScheme[] = "http";
  static constexpr char kCustomScheme[] = "nvapp";
  NV_CHECK(nv_web_auth_win_authenticate(
               host, reinterpret_cast<const uint8_t*>(kAuthUrl), sizeof(kAuthUrl) - 1u,
               reinterpret_cast<const uint8_t*>(kCustomScheme), sizeof(kCustomScheme) - 1u, 1u,
               on_done, &st) == NV_MOD_UNSUPPORTED);
  const int32_t rc = nv_web_auth_win_authenticate(
      host, reinterpret_cast<const uint8_t*>(kAuthUrl), sizeof(kAuthUrl) - 1u,
      reinterpret_cast<const uint8_t*>(kScheme), sizeof(kScheme) - 1u, 1u, on_done, &st);
  NV_CHECK(rc == NV_MOD_OK);

  {
    std::unique_lock<std::mutex> lock(st.mu);
    NV_CHECK(st.cv.wait_for(lock, std::chrono::seconds(5), [&] { return st.done; }));
    NV_CHECK(st.status == NV_MOD_OK && st.outcome == 1u);
    NV_CHECK(st.callback_url.find("code=win11_live") != std::string::npos);
    NV_CHECK(st.callback_url.find("state=s42") != std::string::npos);
  }
  if (lctx.client_thread.joinable()) lctx.client_thread.join();
  NV_CHECK(lctx.http_200.load(std::memory_order_acquire));

  // Verify live `nv_web_auth_win_cancel` wakes the Winsock2 worker and reports Cancelled (2).
  DoneState cancel_st;
  const auto noop_launcher = [](void*, const char*, uint16_t) noexcept -> int32_t { return NV_MOD_OK; };
  nv_web_auth_win_set_launcher(host, noop_launcher, nullptr);
  NV_CHECK(nv_web_auth_win_authenticate(
               host, reinterpret_cast<const uint8_t*>(kAuthUrl), sizeof(kAuthUrl) - 1u,
               reinterpret_cast<const uint8_t*>(kScheme), sizeof(kScheme) - 1u, 0u, on_done,
               &cancel_st) == NV_MOD_OK);
  NV_CHECK(nv_web_auth_win_cancel(host) == NV_MOD_OK);
  {
    std::unique_lock<std::mutex> lock(cancel_st.mu);
    NV_CHECK(cancel_st.cv.wait_for(lock, std::chrono::seconds(5), [&] { return cancel_st.done; }));
    NV_CHECK((cancel_st.status == NV_MOD_OK || cancel_st.status == NV_MOD_CANCELLED) &&
             cancel_st.outcome == 2u);
  }

  nv_web_auth_win_destroy(host);
}
#endif

#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
template <class Fn>
int32_t notification_error_code(Fn&& fn) {
  try {
    fn();
  } catch (const nv::host::DirectError& err) {
    return err.code();
  }
  return NV_MOD_OK;
}

void test_live_notifications_shell_notify_icon() {
  nv::notifications::windows::WindowsNotificationsHost host;
  const hy::NotificationPermission perm = host.checkPermission(kLiveSurf);
  NV_CHECK(hy::is_valid_NotificationPermission(static_cast<uint8_t>(perm)));

  // Balloon mode (no toast registration): honest capabilities, no schedules.
  const hy::NotificationsCapabilities caps = host.capabilities(kLiveSurf);
  NV_CHECK(!caps.supportsScheduling && !caps.supportsActionButtons && caps.maxActions == 0u);
  NV_CHECK(caps.pushTransport == hy::PushTransportKind::None);
  NV_CHECK(host.listPending(kLiveSurf).empty());

  hy::NotificationRequest req{};
  req.id = "nv-win11-live-qa";
  req.title = "NativeView QA";
  req.body = "Live Shell_NotifyIconW verification";
  req.urgency = hy::NotificationUrgency::Low;
  req.silent = true;
  host.scheduleOrShow(kLiveSurf, req);
  const auto delivered = host.listDelivered(kLiveSurf);
  NV_CHECK(delivered.size() == 1u && delivered[0] == "nv-win11-live-qa");
  host.cancelNotification(kLiveSurf, "nv-win11-live-qa");
  NV_CHECK(host.listDelivered(kLiveSurf).empty());

  hy::NotificationTrigger later{};
  later.kind = hy::NotificationTriggerKind::DelaySeconds;
  later.valueI64 = 60;
  req.trigger = later;
  NV_CHECK(notification_error_code([&] { host.scheduleOrShow(kLiveSurf, req); }) ==
           NV_MOD_UNSUPPORTED);
  NV_CHECK(notification_error_code([&] { host.setBadgeCount(kLiveSurf, 3u); }) ==
           NV_MOD_UNSUPPORTED);

  // Invalid toast registrations are rejected before touching the registry; the host keeps
  // working in balloon mode.
  nv::notifications::windows::ToastConfig bad{};
  bad.aumid = "has space";
  bad.displayName = "NativeView QA";
  bad.activatorClsid = "{6F0D6A1E-8C3B-4E0B-9B53-2B1C1F1E2A10}";
  NV_CHECK(notification_error_code([&] { host.configureToasts(bad); }) == NV_MOD_INVALID_ARG);
  bad.aumid = "NativeView.LiveQa";
  bad.activatorClsid = "not-a-guid";
  NV_CHECK(notification_error_code([&] { host.configureToasts(bad); }) == NV_MOD_INVALID_ARG);
  NV_CHECK(!host.capabilities(kLiveSurf).supportsScheduling);
  host.cancelAll(kLiveSurf);
}
#endif

void test_live_filesystem_com_dialog_cancel() {
  if (!is_interactive_winsta()) {
    std::fprintf(stderr, "runtime_os_live: non-interactive window station; skipping live IFileOpenDialog COM test\n");
    return;
  }
  nv::filesystem_win::WinFilesystemHost fs;
  std::mutex mu;
  std::condition_variable cv;
  bool done = false;
  int32_t status = -999;

  const std::string title = "NV Live COM Cancel QA " + std::to_string(::GetCurrentProcessId());
  const std::wstring wtitle(title.begin(), title.end());
  hy::FilePickerOptions opts{};
  opts.title = title;
  fs.pickFiles(kLiveSurf, 9001u, opts, [&](int32_t st, std::vector<std::string>) {
    {
      std::lock_guard<std::mutex> lock(mu);
      status = st;
      done = true;
    }
    cv.notify_all();
  });

  // Wait deterministically for the real Win32 COM `IFileOpenDialog` HWND before cancelling.
  const auto dlg_deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  HWND dlg_hwnd = nullptr;
  while (dlg_hwnd == nullptr && std::chrono::steady_clock::now() < dlg_deadline) {
    {
      std::lock_guard<std::mutex> lock(mu);
      if (done) break;
    }
    dlg_hwnd = ::FindWindowW(L"#32770", wtitle.c_str());
    if (dlg_hwnd == nullptr) ::Sleep(15u);
  }
  NV_CHECK(dlg_hwnd != nullptr && ::IsWindow(dlg_hwnd));
  fs.cancel(kLiveSurf, 9001u);

  std::unique_lock<std::mutex> lock(mu);
  NV_CHECK(cv.wait_for(lock, std::chrono::seconds(5), [&] { return done; }));
  NV_CHECK(status == NV_MOD_CANCELLED);
}

#if defined(NV_MOD_SHARE) && NV_MOD_SHARE
bool probe_mailto_assoc_expected() noexcept {
  HMODULE shlwapi = ::LoadLibraryW(L"shlwapi.dll");
  if (shlwapi == nullptr) return false;
  using AssocFn = HRESULT(WINAPI*)(DWORD, DWORD, LPCWSTR, LPCWSTR, LPWSTR, DWORD*);
  FARPROC raw = ::GetProcAddress(shlwapi, "AssocQueryStringW");
  bool found = false;
  if (raw != nullptr) {
    AssocFn fn = nullptr;
    std::memcpy(&fn, &raw, sizeof(raw));
    const DWORD flags = ASSOCF_IS_PROTOCOL | ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOFIXUPS;
    const DWORD queries[4] = {
        static_cast<DWORD>(ASSOCSTR_COMMAND),
        static_cast<DWORD>(ASSOCSTR_APPID),
        static_cast<DWORD>(ASSOCSTR_DELEGATEEXECUTE),
        static_cast<DWORD>(ASSOCSTR_EXECUTABLE),
    };
    for (DWORD q : queries) {
      DWORD len = 0u;
      const HRESULT hr = fn(flags, q, L"mailto", L"open", nullptr, &len);
      if ((hr == S_OK || hr == S_FALSE) && len > 1u) {
        found = true;
        break;
      }
    }
  }
  ::FreeLibrary(shlwapi);
  return found;
}

void test_live_share_probe() {
  // Verify Windows SDK `ASSOCSTR_APPID == 21` (not 17 = `ASSOCSTR_DROPTARGET`).
  static_assert(static_cast<DWORD>(ASSOCSTR_COMMAND) == 1u);
  static_assert(static_cast<DWORD>(ASSOCSTR_EXECUTABLE) == 2u);
  static_assert(static_cast<DWORD>(ASSOCSTR_DELEGATEEXECUTE) == 18u);
  static_assert(static_cast<DWORD>(ASSOCSTR_APPID) == 21u);

  NvShareWinHost* host = nv_share_win_create();
  NV_CHECK(host != nullptr);

  // Without a visible thread HWND, `can_share` must match `mailto:` protocol availability exactly.
  uint8_t can_headless = 99u;
  NV_CHECK(nv_share_win_can_share(host, &can_headless) == NV_SHARE_WIN_OK);
  const bool expected_mailto = is_interactive_winsta() && probe_mailto_assoc_expected();
  NV_CHECK((can_headless != 0u) == expected_mailto);
  if (!expected_mailto) {
    // When `can_share` is false (no visible HWND and no mailto handler), `share` must fail closed.
    NvShareWinPayload txt{};
    static constexpr char kMsg[] = "hello";
    txt.text = reinterpret_cast<const uint8_t*>(kMsg);
    txt.text_len = sizeof(kMsg) - 1u;
    NvShareWinResult res{};
    NV_CHECK(nv_share_win_share(host, &txt, &res) == NV_SHARE_WIN_UNSUPPORTED);
  }

  // With a visible active HWND on the current thread + interactive desktop, `combase.dll`
  // WinRT `DataTransferManagerInterop` reports `can_share == 1`.
  if (is_interactive_winsta()) {
    NvWinHostWindow window(
        WinHostWindowOptions{.title = "nv-share-live", .width = 240, .height = 160, .quit_on_destroy = false});
    std::string err;
    NV_CHECK(window.create(::GetModuleHandleW(nullptr), &err));
    ::ShowWindow(window.hwnd(), SW_SHOWNOACTIVATE);
    ::SetActiveWindow(window.hwnd());
    pump_msgs_brief();
    uint8_t can_win = 0u;
    NV_CHECK(nv_share_win_can_share(host, &can_win) == NV_SHARE_WIN_OK);
    if (::GetActiveWindow() == window.hwnd() || ::GetForegroundWindow() == window.hwnd()) {
      NV_CHECK(can_win == 1u);
    } else {
      std::fprintf(stderr, "runtime_os_live: share test window did not acquire foreground activation\n");
    }
    window.close();
    pump_msgs_brief();
  } else {
    std::fprintf(stderr, "runtime_os_live: non-interactive window station; skipping active-HWND share check\n");
  }

  NvShareWinPayload bad{};
  static constexpr char kBadUrl[] = "javascript:alert(1)";
  bad.url = reinterpret_cast<const uint8_t*>(kBadUrl);
  bad.url_len = sizeof(kBadUrl) - 1u;
  NvShareWinResult res{};
  NV_CHECK(nv_share_win_share(host, &bad, &res) == NV_SHARE_WIN_INVALID_ARG);

  NvShareWinPayload file_payload{};
  static constexpr char kPath[] = "C:\\Temp\\sample.txt";
  const uint8_t* ptrs[1] = {reinterpret_cast<const uint8_t*>(kPath)};
  const size_t lens[1] = {sizeof(kPath) - 1u};
  file_payload.file_ptrs = ptrs;
  file_payload.file_lens = lens;
  file_payload.file_count = 1u;
  NV_CHECK(nv_share_win_share(host, &file_payload, &res) == NV_SHARE_WIN_UNSUPPORTED);
  nv_share_win_destroy(host);
}
#endif

}  // namespace

void nv_test_win_runtime_os_live() {
#if defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
  test_live_mfplay_video_com();
#endif
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW
  test_live_webview2_com();
#endif
#if defined(NV_MOD_WEB_AUTH) && NV_MOD_WEB_AUTH
  test_live_web_auth_loopback();
#endif
#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
  test_live_notifications_shell_notify_icon();
#endif
  test_live_filesystem_com_dialog_cancel();
#if defined(NV_MOD_SHARE) && NV_MOD_SHARE
  test_live_share_probe();
#endif
}
