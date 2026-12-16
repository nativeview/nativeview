#include <nv/companion/windows/bridge.hpp>
#include <nv/linking/windows/ipc.hpp>

#include <cstdlib>
#include <cstring>
#include <utility>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <nv/host/utf16.hpp>
#endif

namespace nv::companion::windows {

namespace {

constexpr std::string_view kAppFolderName = "NativeViewCompanion";

[[nodiscard]] std::string read_env_utf8(const char* name) {
  if (name == nullptr || name[0] == '\0') return {};
#if defined(_WIN32)
  std::wstring wname;
  wname.reserve(std::strlen(name));
  for (const char* p = name; *p != '\0'; ++p) wname.push_back(static_cast<wchar_t>(*p));
  const DWORD needed = ::GetEnvironmentVariableW(wname.c_str(), nullptr, 0u);
  if (needed == 0u || needed > 32768u) return {};
  std::wstring wide(static_cast<size_t>(needed), L'\0');
  const DWORD got = ::GetEnvironmentVariableW(wname.c_str(), wide.data(), needed);
  if (got == 0u || got >= needed) return {};
  wide.resize(static_cast<size_t>(got));
  return nv::host::wstring_to_utf8_or_empty(wide);
#else
  const char* val = std::getenv(name);
  return (val != nullptr && val[0] != '\0') ? std::string(val) : std::string{};
#endif
}

[[nodiscard]] std::string join_win_path(std::string_view base, std::string_view suffix) {
  const std::string_view clean = nv::companion::detail::strip_trailing_separators(base);
  if (clean.empty()) return std::string(suffix);
  std::string out;
  out.reserve(clean.size() + 1u + suffix.size());
  out.append(clean);
  if (out.back() != '\\' && out.back() != '/') out.push_back('\\');
  out.append(suffix);
  return out;
}

}  // namespace

std::string resolve_data_root(
    std::string_view local_app_data_override,
    std::string_view user_profile_override) {
  if (!local_app_data_override.empty()) {
    return join_win_path(local_app_data_override, kAppFolderName);
  }
  if (!user_profile_override.empty()) {
    return join_win_path(join_win_path(user_profile_override, "AppData\\Local"), kAppFolderName);
  }
  if (std::string env_override = read_env_utf8("NV_COMPANION_DATA_ROOT"); !env_override.empty()) {
    return env_override;
  }
  if (std::string local_app = read_env_utf8("LOCALAPPDATA"); !local_app.empty()) {
    return join_win_path(local_app, kAppFolderName);
  }
  if (std::string profile = read_env_utf8("USERPROFILE"); !profile.empty()) {
    return join_win_path(join_win_path(profile, "AppData\\Local"), kAppFolderName);
  }
  return {};
}

std::string resolve_cache_root(std::string_view data_root) {
  if (data_root.empty()) return {};
  return join_win_path(data_root, "cache");
}

std::optional<std::string> decode_copydata_uri(
    uintptr_t dw_data, std::span<const uint8_t> payload, bool allow_local_dev) {
  const auto validated = nv::linking_win::validate_copydata_payload(dw_data, payload);
  if (!validated.has_value() || validated->size() > kMaxUriBytes) return std::nullopt;
  if (!is_routable_uri(*validated, allow_local_dev)) return std::nullopt;
  return std::string(*validated);
}

std::optional<std::string> select_initial_uri(
    std::string_view launch_url, std::string_view pair_uri, bool allow_local_dev) {
  const std::string_view trimmed_launch = nv::companion::detail::trim_ascii_ws(launch_url);
  if (!trimmed_launch.empty() && is_routable_uri(trimmed_launch, allow_local_dev)) {
    return std::string(trimmed_launch);
  }
  const std::string_view trimmed_pair = nv::companion::detail::trim_ascii_ws(pair_uri);
  if (!trimmed_pair.empty() && is_routable_uri(trimmed_pair, allow_local_dev)) {
    return std::string(trimmed_pair);
  }
  return std::nullopt;
}

std::optional<std::string> extract_cli_uri(
    std::span<const std::string_view> args, bool allow_local_dev) {
  for (std::string_view arg : args) {
    const std::string_view trimmed = nv::companion::detail::trim_ascii_ws(arg);
    if (trimmed.empty() || trimmed.front() == '-') continue;
    if (is_routable_uri(trimmed, allow_local_dev)) return std::string(trimmed);
  }
  return std::nullopt;
}

bool is_dev_sheet_shortcut(uint32_t vk_code, bool ctrl, bool shift, bool alt) noexcept {
  return (vk_code == static_cast<uint32_t>('K') || vk_code == static_cast<uint32_t>('k')) &&
         ctrl && shift && !alt;
}

std::optional<CompanionAction> action_for_command(uint16_t cmd_id) noexcept {
  switch (cmd_id) {
    case kCmdDevSheet: return CompanionAction::DevSheet;
    case kCmdReload: return CompanionAction::Reload;
    case kCmdReturnHome: return CompanionAction::ReturnHome;
    default: return std::nullopt;
  }
}

Bridge::Bridge(BridgeConfig config)
    : config_(std::move(config)),
      allow_local_dev_(resolve_allow_local_dev(config_.allow_local_dev, read_env_utf8)) {}

Bridge::~Bridge() noexcept { shutdown(); }

bool Bridge::initialize(NvRuntimeHandle primary_runtime, std::string* out_error) {
  if (primary_runtime == nullptr) {
    if (out_error != nullptr) *out_error = "null primary NvRuntimeHandle";
    return false;
  }
  shutdown();
  alive_ = std::make_shared<std::atomic<bool>>(true);
  data_root_ = config_.data_root_override.empty() ? resolve_data_root() : config_.data_root_override;
  auto created = Session::create(data_root_, allow_local_dev_, out_error);
  if (!created) return false;
  if (!created->attach_primary(primary_runtime, out_error)) return false;
  session_ = std::move(*created);
  return true;
}

void Bridge::shutdown() noexcept {
  if (alive_) alive_->store(false, std::memory_order_release);
  session_.set_wake_callback(nullptr, nullptr);
  {
    std::lock_guard<std::mutex> lock(wake_mu_);
    wake_fn_ = nullptr;
  }
#if defined(NV_COMPANION_WITH_WIN32)
  wake_hwnd_.store(nullptr, std::memory_order_release);
  ipc_listener_.reset();
  if (poll_hwnd_ != nullptr) {
    (void)::KillTimer(poll_hwnd_, 1u);
    ::SetWindowLongPtrW(poll_hwnd_, GWLP_USERDATA, 0);
    ::DestroyWindow(poll_hwnd_);
    poll_hwnd_ = nullptr;
  }
  if (accel_ != nullptr) {
    ::DestroyAcceleratorTable(accel_);
    accel_ = nullptr;
  }
#endif
  close_dev_sheet();
#if defined(NV_COMPANION_WITH_WIN32)
  wm_ = nullptr;
  hinst_ = nullptr;
#endif
  {
    std::lock_guard<std::mutex> lock(pending_mu_);
    pending_uris_.clear();
  }
  session_.reset();
}

bool Bridge::route_uri(std::string_view uri, std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return false;
  }
  const std::string_view trimmed = nv::companion::detail::trim_ascii_ws(uri);
  if (!is_routable_uri(trimmed, allow_local_dev_)) {
    if (out_error != nullptr) *out_error = "unsupported Companion URI scheme";
    return false;
  }
  return session_.open_url(trimmed, out_error);
}

bool Bridge::route_cli_args(std::span<const std::string_view> args, std::string* out_error) {
  const auto uri = extract_cli_uri(args, allow_local_dev_);
  if (!uri.has_value()) return false;
  return route_uri(*uri, out_error);
}

bool Bridge::enqueue_uri(std::string_view uri) {
  const std::string_view trimmed = nv::companion::detail::trim_ascii_ws(uri);
  if (!is_routable_uri(trimmed, allow_local_dev_)) return false;
  {
    std::lock_guard<std::mutex> lock(pending_mu_);
    pending_uris_.emplace_back(trimmed);
  }
  VoidFn wake;
  {
    std::lock_guard<std::mutex> lock(wake_mu_);
    wake = wake_fn_;
  }
  if (wake) wake();
  return true;
}

bool Bridge::handle_copydata_payload(uintptr_t dw_data, std::span<const uint8_t> payload) {
  const auto uri = decode_copydata_uri(dw_data, payload, allow_local_dev_);
  if (!uri.has_value()) return false;
  return enqueue_uri(*uri);
}

size_t Bridge::pending_uri_count() const {
  std::lock_guard<std::mutex> lock(pending_mu_);
  return pending_uris_.size();
}

int32_t Bridge::poll(std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return NV_RUNTIME_INVALID_ARG;
  }
  std::vector<std::string> queued;
  {
    std::lock_guard<std::mutex> lock(pending_mu_);
    queued.swap(pending_uris_);
  }
  int32_t handled = 0;
  std::string first_error;
  for (const auto& uri : queued) {
    std::string err;
    if (route_uri(uri, &err)) {
      ++handled;
    } else if (first_error.empty()) {
      first_error = std::move(err);
    }
  }
  std::string poll_err;
  const int32_t polled = session_.poll(&poll_err);
  if (polled < 0) {
    if (out_error != nullptr) *out_error = !poll_err.empty() ? poll_err : first_error;
    return polled;
  }
  if (!first_error.empty() && out_error != nullptr) *out_error = first_error;
  return handled + polled;
}

bool Bridge::handle_action(CompanionAction action, std::string* out_error) {
  switch (action) {
    case CompanionAction::DevSheet:
      return toggle_dev_sheet(out_error);
    case CompanionAction::Reload:
      return session_.valid() ? session_.reload(out_error) : false;
    case CompanionAction::ReturnHome:
      return session_.valid() ? session_.go_home(out_error) : false;
  }
  return false;
}

bool Bridge::handle_command(uint16_t cmd_id, std::string* out_error) {
  const auto action = action_for_command(cmd_id);
  if (!action.has_value()) return false;
  return handle_action(*action, out_error);
}

bool Bridge::attach_dev_sheet_runtime(NvRuntimeHandle dev_sheet_runtime, std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return false;
  }
  if (!session_.attach_dev_sheet(dev_sheet_runtime, out_error)) return false;
  dev_sheet_open_ = (dev_sheet_runtime != nullptr);
  return true;
}

bool Bridge::detach_dev_sheet_runtime(std::string* out_error) {
  dev_sheet_open_ = false;
  if (!session_.valid()) return true;
  return session_.detach_dev_sheet(out_error);
}

void Bridge::set_dev_sheet_factory(OpenDevSheetFn open_fn, VoidFn close_fn, VoidFn focus_fn) {
  open_dev_sheet_fn_ = std::move(open_fn);
  close_dev_sheet_fn_ = std::move(close_fn);
  focus_dev_sheet_fn_ = std::move(focus_fn);
}

void Bridge::on_session_wake(void* user_data) noexcept {
  auto* self = static_cast<Bridge*>(user_data);
  if (self == nullptr) return;
  VoidFn wake;
  {
    std::lock_guard<std::mutex> lock(self->wake_mu_);
    wake = self->wake_fn_;
  }
  if (wake) wake();
}

void Bridge::set_wake_callback(VoidFn wake_fn) {
  const bool has_cb = static_cast<bool>(wake_fn);
  {
    std::lock_guard<std::mutex> lock(wake_mu_);
    wake_fn_ = std::move(wake_fn);
  }
  if (session_.valid()) {
    session_.set_wake_callback(has_cb ? &Bridge::on_session_wake : nullptr, has_cb ? this : nullptr);
  }
}

bool Bridge::open_dev_sheet(std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return false;
  }
  if (dev_sheet_open_) {
    if (focus_dev_sheet_fn_) focus_dev_sheet_fn_();
    return true;
  }
  if (!open_dev_sheet_fn_) {
    if (out_error != nullptr) *out_error = "no Dev Sheet window factory registered";
    return false;
  }
  NvRuntimeHandle handle = open_dev_sheet_fn_();
  if (handle == nullptr) {
    if (out_error != nullptr) *out_error = "failed to create Dev Sheet surface";
    return false;
  }
  if (!attach_dev_sheet_runtime(handle, out_error)) {
    if (close_dev_sheet_fn_) close_dev_sheet_fn_();
    return false;
  }
  return true;
}

void Bridge::close_dev_sheet() {
  const bool was_open = dev_sheet_open_;
  dev_sheet_open_ = false;
  if (session_.valid()) (void)session_.detach_dev_sheet();
  if (was_open && close_dev_sheet_fn_) close_dev_sheet_fn_();
}

bool Bridge::toggle_dev_sheet(std::string* out_error) {
  if (dev_sheet_open_) {
    close_dev_sheet();
    return true;
  }
  return open_dev_sheet(out_error);
}

void Bridge::notify_dev_sheet_closed() noexcept {
  dev_sheet_open_ = false;
  if (session_.valid()) (void)session_.detach_dev_sheet();
}

#if defined(NV_COMPANION_WITH_WIN32)

nv::win::NvWinHost* Bridge::primary_host() noexcept {
  return wm_ != nullptr ? wm_->host_for_surface(1u) : nullptr;
}

HWND Bridge::primary_hwnd() noexcept {
  if (wm_ == nullptr) return nullptr;
  auto* win = wm_->window_for_surface(1u);
  return win != nullptr ? win->hwnd() : nullptr;
}

bool Bridge::try_forward_launch_options(
    const nv::host::LaunchOptions& opts, std::string_view channel) {
  const auto uri = select_initial_uri(
      opts.launch_url, opts.pair_uri, resolve_allow_local_dev(std::nullopt, read_env_utf8));
  if (!uri.has_value()) return false;
  return nv::linking_win::forward_url_to_instance(channel, *uri);
}

LRESULT CALLBACK Bridge::poll_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
  if (msg == kWmPoll || (msg == WM_TIMER && wp == 1u)) {
    if (auto* self = reinterpret_cast<Bridge*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
        self != nullptr) {
      const auto alive = self->alive_;
      if (!alive || !alive->load(std::memory_order_acquire)) return 0;
      const bool had_pending = self->pending_uri_count() > 0u;
      const int32_t processed = self->poll();
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (processed > 0) {
        if (auto* host = self->primary_host(); host != nullptr) (void)host->pump();
      }
      if (had_pending && alive->load(std::memory_order_acquire)) {
        if (HWND target = self->primary_hwnd(); target != nullptr) {
          if (::IsIconic(target)) (void)::ShowWindow(target, SW_RESTORE);
          (void)::SetForegroundWindow(target);
        }
      }
    }
    return 0;
  }
  return ::DefWindowProcW(hwnd, msg, wp, lp);
}

void Bridge::install_companion_menu(HWND hwnd) {
  if (hwnd == nullptr) return;
  HMENU bar = ::GetMenu(hwnd);
  if (bar == nullptr) {
    bar = ::CreateMenu();
    if (bar == nullptr) return;
    ::SetMenu(hwnd, bar);
  }
  HMENU popup = ::CreatePopupMenu();
  if (popup == nullptr) return;
  (void)::AppendMenuW(popup, MF_STRING, kCmdDevSheet, L"&Dev Sheet\tCtrl+Shift+K");
  (void)::AppendMenuW(popup, MF_SEPARATOR, 0u, nullptr);
  (void)::AppendMenuW(popup, MF_STRING, kCmdReload, L"&Reload");
  (void)::AppendMenuW(popup, MF_STRING, kCmdReturnHome, L"Return &Home");
  (void)::AppendMenuW(bar, MF_POPUP, reinterpret_cast<UINT_PTR>(popup), L"&Companion");
  (void)::DrawMenuBar(hwnd);
}

void Bridge::install_window_message_hook(
    nv::win::NvWinHostWindow& win, nv::desktop_menu::WinDesktopMenuHost& desktop_menu) {
  const uint32_t tb_msg = nv::desktop_menu::WinDesktopMenuHost::taskbar_created_message();
  const auto alive = alive_;
  win.set_message_hook(
      [this, alive, &desktop_menu, tb_msg](uint32_t sid, HWND hwnd, UINT msg, WPARAM wp, LPARAM lp,
                                           LRESULT* out_result) -> bool {
        if (msg == WM_COMMAND && alive->load(std::memory_order_acquire)) {
          const uint16_t cmd_id = static_cast<uint16_t>(LOWORD(wp));
          if (action_for_command(cmd_id).has_value()) {
            (void)handle_command(cmd_id);
            if (alive->load(std::memory_order_acquire)) {
              if (auto* host = primary_host(); host != nullptr) (void)host->pump();
            }
            if (out_result != nullptr) *out_result = 0;
            return true;
          }
        }
        const bool is_menu_msg =
            msg == WM_COMMAND || msg == nv::desktop_menu::kWmNvShowContextMenu ||
            msg == nv::desktop_menu::kWmNvTrayCallback || msg == nv::desktop_menu::kWmNvMenuInvoke;
        if (is_menu_msg) {
          if (desktop_menu.handle_window_message(sid, hwnd, msg, wp, lp)) {
            if (out_result != nullptr) *out_result = 0;
            return true;
          }
          return false;
        }
        if (tb_msg != 0u && msg == tb_msg) {
          (void)desktop_menu.handle_window_message(sid, hwnd, msg, wp, lp);
        }
        return false;
      });
}

bool Bridge::attach_to_shell(
    HINSTANCE hinst,
    nv::win::NvWinWindowManager& wm,
    nv::win::NvWinHostWindow* primary_window,
    nv::win::NvWinHost& primary_host,
    const nv::host::LaunchOptions& opts,
    nv::desktop_menu::WinDesktopMenuHost& desktop_menu) {
  if (!initialize(primary_host.session().runtime().handle())) return false;
  hinst_ = hinst;
  wm_ = &wm;

  WNDCLASSW wc{};
  wc.lpfnWndProc = &Bridge::poll_wnd_proc;
  wc.hInstance = hinst;
  wc.lpszClassName = L"NvCompanionPollWindow";
  (void)::RegisterClassW(&wc);
  poll_hwnd_ = ::CreateWindowExW(
      0, wc.lpszClassName, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, hinst, nullptr);
  if (poll_hwnd_ != nullptr) {
    ::SetWindowLongPtrW(poll_hwnd_, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(this));
    wake_hwnd_.store(poll_hwnd_, std::memory_order_release);
    (void)::SetTimer(poll_hwnd_, 1u, config_.poll_interval_ms, nullptr);
  }
  set_wake_callback([this]() {
    if (HWND hw = wake_hwnd_.load(std::memory_order_acquire); hw != nullptr) {
      (void)::PostMessageW(hw, kWmPoll, 0, 0);
    }
  });

  ipc_listener_ = nv::linking_win::InboundUrlListener::install(
      config_.ipc_channel, [this](std::string_view uri) { (void)enqueue_uri(uri); });

  ACCEL accel_entry{};
  accel_entry.fVirt = static_cast<BYTE>(FVIRTKEY | FCONTROL | FSHIFT);
  accel_entry.key = static_cast<WORD>('K');
  accel_entry.cmd = kCmdDevSheet;
  accel_ = ::CreateAcceleratorTableW(&accel_entry, 1);

  if (primary_window != nullptr) {
    primary_window->set_title("Native View Companion");
    install_companion_menu(primary_window->hwnd());
    install_window_message_hook(*primary_window, desktop_menu);
  }

  set_dev_sheet_factory(
      [this]() -> NvRuntimeHandle {
        if (wm_ == nullptr || hinst_ == nullptr) return nullptr;
        nv::win::WinManagedWindowSpec spec{};
        spec.surface_id = kDevSheetSurfaceId;
        spec.title = "Native View Dev Sheet";
        spec.width = config_.dev_sheet_width;
        spec.height = config_.dev_sheet_height;
        spec.parent_surface_id = 1u;
        spec.cascade_close = true;
        spec.tool_window = true;
        spec.always_on_top = true;
        auto* win = wm_->open_window(hinst_, spec, false, true);
        if (win == nullptr) return nullptr;
        const auto alive = alive_;
        win->set_on_hwnd_teardown([this, alive](uint32_t) {
          if (alive->load(std::memory_order_acquire)) notify_dev_sheet_closed();
        });
        win->show(SW_SHOW);
        return win->host().session().runtime().handle();
      },
      [this]() {
        if (wm_ != nullptr) (void)wm_->close_window(kDevSheetSurfaceId);
      },
      [this]() {
        if (wm_ != nullptr) (void)wm_->focus_window(kDevSheetSurfaceId, true);
      });

  if (const auto initial = select_initial_uri(opts.launch_url, opts.pair_uri, allow_local_dev_);
      initial.has_value()) {
    (void)route_uri(*initial);
  }
  if (auto* host = this->primary_host(); host != nullptr) (void)host->pump();
  return true;
}

nv::win::WinMessageTranslator Bridge::wrap_message_translator(
    nv::win::WinMessageTranslator inner) {
  const auto alive = alive_;
  return [this, alive, next = std::move(inner)](MSG& msg) -> bool {
    if (alive->load(std::memory_order_acquire) && accel_ != nullptr && msg.hwnd != nullptr) {
      if (HWND target = primary_hwnd();
          target != nullptr && ::TranslateAcceleratorW(target, accel_, &msg) != 0) {
        return true;
      }
    }
    return next ? next(msg) : false;
  };
}

#endif  // defined(NV_COMPANION_WITH_WIN32)

}  // namespace nv::companion::windows
