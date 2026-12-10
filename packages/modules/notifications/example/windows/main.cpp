// Standalone Win32 showcase for `nativeview-notifications`
// (`nv::notifications::windows::WindowsNotificationsHost`).
//
//   notifications_windows_showcase.exe               interactive window (balloon mode until
//                                                    "Register toasts" is pressed)
//   notifications_windows_showcase.exe --self-test   headless checks in balloon mode; no registry
//   notifications_windows_showcase.exe --unregister  removes the showcase's toast registration
//   notifications_windows_showcase.exe -Embedding    COM relaunch after a toast was activated from
//                                                    Action Center: registers toasts at startup
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#include <nv/notifications/nv_notifications_policy.generated.h>
#include <nv/notifications/windows/host.h>

#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <exception>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace {

namespace hy = nv::hybrid;
using nv::notifications::windows::ToastConfig;
using nv::notifications::windows::WindowsNotificationsHost;

constexpr NvSurfaceToken kSurface{1u, 1u};

// The showcase owns this AppUserModelID and activator CLSID; real apps generate their own GUID.
ToastConfig showcase_toast_config() {
  ToastConfig config{};
  config.aumid = "NativeView.NotificationsShowcase";
  config.displayName = "NativeView Notifications Showcase";
  config.activatorClsid = "{5B0D3C8E-3F0A-4D7B-9E21-6C4A1B7F2D90}";
  return config;
}

template <class Fn>
int32_t error_code(Fn&& fn) {
  try {
    fn();
  } catch (const nv::host::DirectError& err) {
    return err.code();
  }
  return NV_MOD_OK;
}

const char* permission_name(hy::NotificationPermission perm) noexcept {
  switch (perm) {
    case hy::NotificationPermission::NotDetermined: return "NotDetermined";
    case hy::NotificationPermission::Denied: return "Denied";
    case hy::NotificationPermission::Granted: return "Granted";
    case hy::NotificationPermission::Provisional: return "Provisional";
  }
  return "Unknown";
}

std::string describe(const hy::NotificationsCapabilities& c) {
  std::string out = "capabilities:";
  out += c.supportsScheduling ? " scheduling" : "";
  out += c.supportsActionButtons ? " actions(max " + std::to_string(c.maxActions) + ")" : "";
  out += c.supportsInlineReply ? " inline-reply" : "";
  out += c.supportsAttachments ? " hero-image" : "";
  out += c.supportsAppBadge ? " badge" : "";
  out += c.pushTransport == hy::PushTransportKind::Wns ? " wns" : "";
  out += c.supportsSilentPush ? " silent-push" : "";
  if (out == "capabilities:") out += " plain balloons only";
  return out;
}

std::string describe(const hy::NotificationEventRecord& ev) {
  std::string out = ev.kind == hy::NotificationEventKind::Clicked     ? "clicked"
                    : ev.kind == hy::NotificationEventKind::Replied   ? "replied"
                                                                      : "dismissed";
  out += " id=" + ev.id;
  if (ev.actionId) out += " action=" + *ev.actionId;
  if (ev.actionIndex) out += " index=" + std::to_string(*ev.actionIndex);
  if (ev.replyText) out += " reply=\"" + *ev.replyText + "\"";
  if (ev.url) out += " url=" + *ev.url;
  for (const auto& entry : ev.data) out += " " + entry.key + "=" + entry.value;
  out += ev.foreground ? " foreground" : " background";
  return out;
}

std::string describe(const hy::PushMessageRecord& msg) {
  std::string out = "push id=" + msg.id + (msg.silent ? " silent" : "");
  if (msg.title) out += " title=\"" + *msg.title + "\"";
  if (msg.body) out += " body=\"" + *msg.body + "\"";
  if (msg.url) out += " url=" + *msg.url;
  for (const auto& entry : msg.data) out += " " + entry.key + "=" + entry.value;
  return out;
}

hy::NotificationAction make_action(std::string id, std::string label,
                                   hy::NotificationActionKind kind = hy::NotificationActionKind::Button,
                                   bool destructive = false) {
  hy::NotificationAction action{};
  action.id = std::move(id);
  action.label = std::move(label);
  action.kind = kind;
  action.foreground = kind == hy::NotificationActionKind::Button && !destructive;
  action.destructive = destructive;
  if (kind == hy::NotificationActionKind::TextInput) {
    action.inputPlaceholder = "Type a reply";
    action.submitLabel = "Send";
  }
  return action;
}

hy::NotificationRequest make_request(std::string id, std::string title, std::string body) {
  hy::NotificationRequest req{};
  req.id = std::move(id);
  req.title = std::move(title);
  req.body = std::move(body);
  req.urgency = hy::NotificationUrgency::Normal;
  req.url = "nvshowcase://inbox";
  req.data = {{"source", "windows-showcase"}};
  return req;
}

hy::NotificationRequest message_request() {
  auto req = make_request("message-1", "Ada Lovelace", "Are we still on for the review at 3?");
  req.subtitle = "Team chat";
  req.actions = {make_action("reply", "Reply", hy::NotificationActionKind::TextInput),
                 make_action("open", "Open"),
                 make_action("delete", "Delete", hy::NotificationActionKind::Button, true)};
  return req;
}

// ---- Headless self-test (balloon mode; touches no registry keys) ----

struct SelfTest {
  int failures = 0;
  void check(bool ok, const char* label) {
    std::printf("[%s] %s\n", ok ? "PASS" : "FAIL", label);
    if (!ok) ++failures;
  }
};

void self_test_policy_probes(WindowsNotificationsHost& host, SelfTest& t) {
  const auto rejects = [&](const char* label, auto mutate) {
    auto req = make_request("probe", "Probe", "Body");
    mutate(req);
    t.check(error_code([&] { host.scheduleOrShow(kSurface, req); }) == NV_MOD_INVALID_ARG, label);
  };
  rejects("rejects empty id", [](auto& r) { r.id.clear(); });
  rejects("rejects id with whitespace", [](auto& r) { r.id = "two words"; });
  rejects("rejects blank title", [](auto& r) { r.title = " \t "; });
  rejects("rejects NUL in body", [](auto& r) { r.body.assign("a\0b", 3u); });
  rejects("rejects oversized id",
          [](auto& r) { r.id.assign(NV_MAX_NOTIFICATION_ID_BYTES + 1u, 'i'); });
  rejects("rejects oversized title",
          [](auto& r) { r.title.assign(NV_MAX_NOTIFICATION_TITLE_BYTES + 1u, 't'); });
  rejects("rejects oversized body",
          [](auto& r) { r.body.assign(NV_MAX_NOTIFICATION_BODY_BYTES + 1u, 'b'); });
  rejects("rejects too many actions", [](auto& r) {
    for (size_t i = 0; i <= NV_MAX_NOTIFICATION_ACTIONS; ++i) {
      r.actions.push_back(make_action("a" + std::to_string(i), "Act"));
    }
  });
  rejects("rejects invalid action id", [](auto& r) { r.actions = {make_action("bad id", "Act")}; });
  rejects("rejects duplicate action ids",
          [](auto& r) { r.actions = {make_action("x", "One"), make_action("x", "Two")}; });
  rejects("rejects oversized url",
          [](auto& r) { r.url = std::string(NV_MAX_NOTIFICATION_URL_BYTES + 1u, 'u'); });
  rejects("rejects too many data entries", [](auto& r) {
    r.data.clear();
    for (size_t i = 0; i <= NV_MAX_NOTIFICATION_DATA_ENTRIES; ++i) {
      r.data.push_back({"k" + std::to_string(i), "v"});
    }
  });
  t.check(error_code([&] { host.cancelNotification(kSurface, ""); }) == NV_MOD_INVALID_ARG,
          "cancel rejects empty id");
}

int run_self_test() {
  SelfTest t;
  WindowsNotificationsHost host;
  const auto caps = host.capabilities(kSurface);
  std::printf("%s\n", describe(caps).c_str());
  t.check(!caps.supportsScheduling && !caps.supportsActionButtons && caps.maxActions == 0u &&
              caps.pushTransport == hy::PushTransportKind::None,
          "balloon mode reports no scheduling/actions/push");
  const auto perm = host.checkPermission(kSurface);
  std::printf("permission: %s\n", permission_name(perm));
  t.check(hy::is_valid_NotificationPermission(static_cast<uint8_t>(perm)), "permission is valid");
  self_test_policy_probes(host, t);

  auto later = make_request("later", "Later", "Scheduled");
  later.trigger = hy::NotificationTrigger{hy::NotificationTriggerKind::DelaySeconds, 60, 0, 0, 0,
                                          false, false};
  t.check(error_code([&] { host.scheduleOrShow(kSurface, later); }) == NV_MOD_UNSUPPORTED,
          "balloons cannot be scheduled");
  t.check(host.listPending(kSurface).empty(), "no pending schedules in balloon mode");
  t.check(error_code([&] { host.setBadgeCount(kSurface, 2u); }) == NV_MOD_UNSUPPORTED,
          "badge unsupported in balloon mode");
  t.check(error_code([&] { host.upsertChannel(kSurface, hy::NotificationChannelSpec{}); }) ==
              NV_MOD_UNSUPPORTED,
          "channels unsupported on Windows");

  std::mutex mu;
  std::condition_variable cv;
  std::optional<int32_t> push_rc;
  host.registerPush(kSurface, 7u, hy::PushRegisterConfig{}, [&](int32_t rc, hy::PushRegistration) {
    std::lock_guard<std::mutex> lock(mu);
    push_rc = rc;
    cv.notify_all();
  });
  {
    std::unique_lock<std::mutex> lock(mu);
    cv.wait_for(lock, std::chrono::seconds(5), [&] { return push_rc.has_value(); });
  }
  t.check(push_rc == NV_MOD_UNSUPPORTED, "WNS unsupported without toast registration");

  auto bad = showcase_toast_config();
  bad.aumid = "has space";
  t.check(error_code([&] { host.configureToasts(bad); }) == NV_MOD_INVALID_ARG,
          "toast config rejects AUMID with whitespace");
  bad = showcase_toast_config();
  bad.activatorClsid = "not-a-guid";
  t.check(error_code([&] { host.configureToasts(bad); }) == NV_MOD_INVALID_ARG,
          "toast config rejects malformed CLSID");
  bad = showcase_toast_config();
  bad.displayName.clear();
  t.check(error_code([&] { host.configureToasts(bad); }) == NV_MOD_INVALID_ARG,
          "toast config rejects empty display name");

  auto hello = make_request("self-test", "NativeView self-test", "Balloon fallback");
  hello.silent = true;
  const int32_t show_rc = error_code([&] { host.scheduleOrShow(kSurface, hello); });
  t.check(show_rc == NV_MOD_OK, "balloon shows");
  if (show_rc == NV_MOD_OK) {
    const auto delivered = host.listDelivered(kSurface);
    t.check(delivered.size() == 1u && delivered[0] == "self-test", "active balloon is listed");
    host.cancelNotification(kSurface, "self-test");
    t.check(host.listDelivered(kSurface).empty(), "cancel removes the balloon");
  }
  host.cancelAll(kSurface);
  t.check(host.pollEvents(kSurface).empty(), "no spurious events");
  std::printf("%s (%d failure(s))\n", t.failures == 0 ? "SELF-TEST PASSED" : "SELF-TEST FAILED",
              t.failures);
  return t.failures == 0 ? 0 : 1;
}

// ---- Interactive window ----

enum Command : int {
  kRegister = 100,
  kUnregister,
  kShow,
  kMessage,
  kSchedule,
  kImage,
  kListPending,
  kListDelivered,
  kCancelMessage,
  kCancelAll,
  kBadge,
  kClearBadge,
  kPush,
};

struct Button {
  Command id;
  const wchar_t* label;
};

constexpr Button kButtons[] = {
    {kRegister, L"Register toasts"},  {kUnregister, L"Unregister"},
    {kShow, L"Simple"},               {kMessage, L"Actions + reply"},
    {kSchedule, L"Schedule in 10 s"}, {kImage, L"Hero image"},
    {kListPending, L"List pending"},  {kListDelivered, L"List delivered"},
    {kCancelMessage, L"Cancel message"}, {kCancelAll, L"Cancel all"},
    {kBadge, L"Badge +1"},            {kClearBadge, L"Clear badge"},
    {kPush, L"Register WNS"},
};

struct App {
  // Declared before `host`: the host joins its WNS worker on destruction, and that worker's
  // callback writes into `worker_lines`.
  std::mutex worker_mu;
  std::vector<std::string> worker_lines;
  WindowsNotificationsHost host;
  HWND log = nullptr;
  uint32_t badge = 0u;
  uint64_t push_requests = 0u;
  int shown = 0;
};

App* g_app = nullptr;

std::wstring widen(std::string_view s) {
  if (s.empty()) return {};
  const int n = MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0);
  std::wstring out(static_cast<size_t>(n), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), out.data(), n);
  return out;
}

void log_line(const std::string& line) {
  std::printf("%s\n", line.c_str());
  if (g_app == nullptr || g_app->log == nullptr) return;
  const std::wstring text = widen(line) + L"\r\n";
  const LRESULT end = SendMessageW(g_app->log, WM_GETTEXTLENGTH, 0, 0);
  SendMessageW(g_app->log, EM_SETSEL, static_cast<WPARAM>(end), end);
  SendMessageW(g_app->log, EM_REPLACESEL, FALSE, reinterpret_cast<LPARAM>(text.c_str()));
}

void report(const char* what, int32_t rc) {
  log_line(std::string(what) + (rc == NV_MOD_OK ? ": ok" : ": error " + std::to_string(rc)));
}

void run_command(App& app, Command cmd) {
  auto& host = app.host;
  switch (cmd) {
    case kRegister:
      report("register toasts", error_code([&] { host.configureToasts(showcase_toast_config()); }));
      log_line(describe(host.capabilities(kSurface)));
      break;
    case kUnregister:
      report("unregister toasts", error_code([&] { host.unregisterToasts(); }));
      log_line(describe(host.capabilities(kSurface)));
      break;
    case kShow: {
      auto req = make_request("simple-" + std::to_string(++app.shown), "Build finished",
                              "All 214 tests passed");
      report("show", error_code([&] { host.scheduleOrShow(kSurface, req); }));
      break;
    }
    case kMessage:
      report("show message", error_code([&] { host.scheduleOrShow(kSurface, message_request()); }));
      break;
    case kSchedule: {
      auto req = make_request("reminder", "Stand-up", "Starts in 5 minutes");
      req.trigger = hy::NotificationTrigger{hy::NotificationTriggerKind::DelaySeconds, 10, 0, 0, 0,
                                            false, false};
      report("schedule", error_code([&] { host.scheduleOrShow(kSurface, req); }));
      break;
    }
    case kImage: {
      char dir[MAX_PATH];
      const UINT n = GetWindowsDirectoryA(dir, MAX_PATH);
      std::string path(dir, n < MAX_PATH ? n : 0u);
      for (auto& ch : path) ch = ch == '\\' ? '/' : ch;
      auto req = make_request("photo", "New photo", "Shared with you");
      req.attachments = {{"file:///" + path + "/Web/Screen/img100.jpg",
                          hy::NotificationAttachmentKind::Image, std::string("image/jpeg")}};
      report("show hero image", error_code([&] { host.scheduleOrShow(kSurface, req); }));
      break;
    }
    case kListPending:
      try {
        const auto pending = host.listPending(kSurface);
        log_line("pending: " + std::to_string(pending.size()));
        for (const auto& p : pending) {
          log_line("  " + p.id + " \"" + p.title + "\" at unix ms " +
                   std::to_string(p.nextFireUnixMs.value_or(0)));
        }
      } catch (const nv::host::DirectError& err) {
        report("list pending", err.code());
      }
      break;
    case kListDelivered:
      try {
        const auto ids = host.listDelivered(kSurface);
        log_line("delivered: " + std::to_string(ids.size()));
        for (const auto& id : ids) log_line("  " + id);
      } catch (const nv::host::DirectError& err) {
        report("list delivered", err.code());
      }
      break;
    case kCancelMessage:
      report("cancel message-1", error_code([&] { host.cancelNotification(kSurface, "message-1"); }));
      break;
    case kCancelAll:
      report("cancel all", error_code([&] { host.cancelAll(kSurface); }));
      break;
    case kBadge:
      report("badge +1", error_code([&] { host.setBadgeCount(kSurface, ++app.badge); }));
      break;
    case kClearBadge:
      app.badge = 0u;
      report("clear badge", error_code([&] { host.setBadgeCount(kSurface, std::nullopt); }));
      break;
    case kPush:
      // Completes on a worker thread; the UI timer drains `worker_lines` (nothing is lost or
      // leaked if the window closes first).
      host.registerPush(kSurface, ++app.push_requests, hy::PushRegisterConfig{},
                        [&app](int32_t rc, hy::PushRegistration reg) {
                          std::lock_guard<std::mutex> lock(app.worker_mu);
                          app.worker_lines.push_back(rc == NV_MOD_OK
                                                         ? "WNS channel: " + reg.token
                                                         : "WNS: error " + std::to_string(rc));
                        });
      break;
  }
}

LRESULT CALLBACK wndproc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  switch (msg) {
    case WM_CREATE: {
      int x = 8, y = 8;
      for (const auto& b : kButtons) {
        CreateWindowExW(0, L"BUTTON", b.label, WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON, x, y, 150, 28,
                        hwnd, reinterpret_cast<HMENU>(static_cast<INT_PTR>(b.id)), nullptr, nullptr);
        x += 158;
        if (x > 8 + 158 * 3) {
          x = 8;
          y += 34;
        }
      }
      g_app->log = CreateWindowExW(
          WS_EX_CLIENTEDGE, L"EDIT", L"",
          WS_CHILD | WS_VISIBLE | WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY, 8,
          y + 40, 624, 300, hwnd, nullptr, nullptr, nullptr);
      log_line(describe(g_app->host.capabilities(kSurface)));
      log_line(std::string("permission: ") +
               permission_name(g_app->host.checkPermission(kSurface)));
      SetTimer(hwnd, 1, 250, nullptr);
      return 0;
    }
    case WM_COMMAND:
      if (HIWORD(wparam) == BN_CLICKED) run_command(*g_app, static_cast<Command>(LOWORD(wparam)));
      return 0;
    case WM_TIMER: {
      for (const auto& ev : g_app->host.pollEvents(kSurface)) log_line("event: " + describe(ev));
      for (const auto& push : g_app->host.pollPushMessages(kSurface)) log_line(describe(push));
      std::vector<std::string> lines;
      {
        std::lock_guard<std::mutex> lock(g_app->worker_mu);
        lines.swap(g_app->worker_lines);
      }
      for (const auto& line : lines) log_line(line);
      return 0;
    }
    case WM_DESTROY:
      KillTimer(hwnd, 1);
      PostQuitMessage(0);
      return 0;
    default:
      return DefWindowProcW(hwnd, msg, wparam, lparam);
  }
}

int run_window(bool register_at_start) {
  App app;
  g_app = &app;
  if (register_at_start) run_command(app, kRegister);
  WNDCLASSEXW wc{};
  wc.cbSize = sizeof(wc);
  wc.lpfnWndProc = wndproc;
  wc.hInstance = GetModuleHandleW(nullptr);
  wc.hCursor = LoadCursorW(nullptr, MAKEINTRESOURCEW(32512));
  wc.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_WINDOW + 1);
  wc.lpszClassName = L"NvNotificationsShowcase";
  RegisterClassExW(&wc);
  HWND hwnd = CreateWindowExW(0, wc.lpszClassName, L"NativeView Notifications (Windows)",
                              WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, CW_USEDEFAULT, 660,
                              520, nullptr, nullptr, wc.hInstance, nullptr);
  if (hwnd == nullptr) return 1;
  MSG msg;
  while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
    TranslateMessage(&msg);
    DispatchMessageW(&msg);
  }
  g_app = nullptr;
  return 0;
}

}  // namespace

int main(int argc, char** argv) {
  bool embedding = false;
  for (int i = 1; i < argc; ++i) {
    const std::string_view arg(argv[i]);
    if (arg == "--self-test") return run_self_test();
    if (arg == "--unregister") {
      // Deletes the HKCU keys directly; works even where WinRT toasts are unavailable.
      WindowsNotificationsHost host;
      const ToastConfig config = showcase_toast_config();
      try {
        host.unregisterToasts(&config);
      } catch (const std::exception& err) {
        std::fprintf(stderr, "unregister failed: %s\n", err.what());
        return 1;
      }
      std::printf("toast registration removed\n");
      return 0;
    }
    embedding = embedding || arg == "-Embedding" || arg == "/Embedding";
  }
  return run_window(embedding);
}
