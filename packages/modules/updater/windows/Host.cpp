#include <nv/updater/windows/host.hpp>
#if defined(_WIN32)
#include <windows.h>
#include <appmodel.h>
#include <shobjidl.h>
#include <softpub.h>
#include <wincrypt.h>
#include <wintrust.h>
#if __has_include(<winrt/Windows.Services.Store.h>) && __has_include(<winrt/Windows.Management.Deployment.h>)
#define NV_UPDATER_WIN_HAS_WINRT 1
#include <winrt/Windows.ApplicationModel.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Management.Deployment.h>
#include <winrt/Windows.Services.Store.h>
#endif
#endif
#include <array>
#include <atomic>
#include <future>
#include <mutex>
#include <string>
#include <vector>

namespace nv::updater_win {
namespace {

std::mutex g_cfg_mu;
std::string g_appinstaller_uri;
std::atomic<uint64_t> g_bridge_gen{0u};
#if defined(_WIN32)
constexpr UINT kWmStoreUpdate = WM_APP + 0x55u;
std::atomic<HWND> g_owner_hwnd{nullptr}, g_msg_hwnd{nullptr};
#endif

bool is_https_uri(std::string_view uri) noexcept {
  if (uri.size() <= 8u) return false;
  auto lc = [](char c) { return (c >= 'A' && c <= 'Z') ? static_cast<char>(c + 32) : c; };
  for (size_t i = 0u; i < 8u; ++i) if (lc(uri[i]) != "https://"[i]) return false;
  for (unsigned char c : uri) if (c <= 0x20u || c == 0x7fu) return false;
  const std::string_view rest = uri.substr(8u);
  return !rest.empty() && rest.find_first_of("/?#") != 0u;
}

std::string configured_appinstaller_uri() {
  std::lock_guard<std::mutex> lk(g_cfg_mu);
  if (!g_appinstaller_uri.empty()) return g_appinstaller_uri;
#if defined(_WIN32)
  if (const DWORD n = ::GetEnvironmentVariableA("NV_UPDATER_APPINSTALLER_URI", nullptr, 0); n > 1u) {
    std::string out(n - 1u, '\0');
    out.resize(::GetEnvironmentVariableA("NV_UPDATER_APPINSTALLER_URI", out.data(), n));
    return out;
  }
#endif
  return {};
}

#if defined(_WIN32)
std::wstring utf8_to_wide(std::string_view s) {
  if (s.empty()) return {};
  const int n = ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), static_cast<int>(s.size()), nullptr, 0);
  if (n <= 0) return {};
  std::wstring out(static_cast<size_t>(n), L'\0');
  ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), static_cast<int>(s.size()), out.data(), n);
  return out;
}

std::string wide_to_utf8(std::wstring_view w) {
  if (w.empty()) return {};
  const int n = ::WideCharToMultiByte(CP_UTF8, 0, w.data(), static_cast<int>(w.size()), nullptr, 0, nullptr, nullptr);
  if (n <= 0) return {};
  std::string out(static_cast<size_t>(n), '\0');
  ::WideCharToMultiByte(CP_UTF8, 0, w.data(), static_cast<int>(w.size()), out.data(), n, nullptr, nullptr);
  return out;
}

std::wstring current_exe_wide() {
  std::vector<wchar_t> buf(MAX_PATH, L'\0');
  for (;;) {
    const DWORD n = ::GetModuleFileNameW(nullptr, buf.data(), static_cast<DWORD>(buf.size()));
    if (n == 0u) return {};
    if (n < buf.size()) return std::wstring(buf.data(), n);
    if (buf.size() >= 32768u) return {};
    buf.resize(buf.size() * 2u, L'\0');
  }
}

HWND resolve_owner_hwnd() noexcept {
  if (HWND h = g_owner_hwnd.load(std::memory_order_acquire); h != nullptr && ::IsWindow(h)) return h;
  if (HWND h = ::GetActiveWindow(); h != nullptr) return h;
  return ::GetForegroundWindow();
}

bool verify_and_thumbprint(const std::wstring& wpath, std::array<uint8_t, 20>& thumb) noexcept {
  if (wpath.empty()) return false;
  WINTRUST_FILE_INFO fi{sizeof(WINTRUST_FILE_INFO), wpath.c_str(), nullptr, nullptr};
  GUID policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
  WINTRUST_DATA d{};
  d.cbStruct = sizeof(WINTRUST_DATA); d.dwUIChoice = WTD_UI_NONE; d.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN;
  d.dwUnionChoice = WTD_CHOICE_FILE; d.pFile = &fi; d.dwStateAction = WTD_STATEACTION_VERIFY; d.dwProvFlags = WTD_SAFER_FLAG;
  const LONG st = ::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &d);
  bool ok = false;
  if (st == ERROR_SUCCESS && d.hWVTStateData != nullptr) {
    if (auto* prov = ::WTHelperProvDataFromStateData(d.hWVTStateData))
      if (auto* signer = ::WTHelperGetProvSignerFromChain(prov, 0u, FALSE, 0u))
        if (auto* cert = ::WTHelperGetProvCertFromChain(signer, 0u); cert && cert->pCert) {
          DWORD cb = static_cast<DWORD>(thumb.size());
          ok = ::CertGetCertificateContextProperty(cert->pCert, CERT_SHA1_HASH_PROP_ID, thumb.data(), &cb) != FALSE && cb == 20u;
        }
  }
  d.dwStateAction = WTD_STATEACTION_CLOSE;
  (void)::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &d);
  return ok;
}

template <typename Fn> Fn resolve_sym(const char* name) noexcept {
  if (auto* p = reinterpret_cast<Fn>(::GetProcAddress(::GetModuleHandleW(nullptr), name))) return p;
  HMODULE dll = ::GetModuleHandleW(L"nativeview_updater.dll");
  return dll ? reinterpret_cast<Fn>(::GetProcAddress(dll, name)) : nullptr;
}

#if defined(NV_UPDATER_WIN_HAS_WINRT)
template <typename Fn> int32_t run_mta(Fn&& fn) noexcept {
  try {
    return std::async(std::launch::async, [f = std::forward<Fn>(fn)]() mutable noexcept -> int32_t {
      try {
        winrt::init_apartment(winrt::apartment_type::multi_threaded);
        struct Uninit { ~Uninit() { winrt::uninit_apartment(); } } guard;
        return f();
      } catch (...) { return -1; }
    }).get();
  } catch (...) { return -1; }
}

int32_t start_store_update_on_ui_thread(HWND owner) noexcept {
  if (owner == nullptr) return -1;
  try {
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    if (auto init = ctx.try_as<::IInitializeWithWindow>(); !init || FAILED(init->Initialize(owner))) return -1;
    auto query = ctx.GetAppAndOptionalStorePackageUpdatesAsync();
    query.Completed([ctx](auto const& op, winrt::Windows::Foundation::AsyncStatus st) {
      if (st != winrt::Windows::Foundation::AsyncStatus::Completed) return;
      try { if (auto u = op.GetResults(); u.Size() > 0u) (void)ctx.RequestDownloadAndInstallStorePackageUpdatesAsync(u); } catch (...) {}
    });
    return 0;
  } catch (...) { return -1; }
}
#endif

LRESULT CALLBACK updater_msg_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  if (msg == kWmStoreUpdate) { (void)start_store_update_on_ui_thread(resolve_owner_hwnd()); return 0; }
#endif
  return ::DefWindowProcW(hwnd, msg, wp, lp);
}
#endif

int32_t bridge_check(void*) { return check_store_updates(); }
int32_t bridge_sheet(void*) { return request_store_update(); }
int32_t bridge_sig(void*, const uint8_t* p, size_t n) { return (p && n > 0u) ? verify_authenticode({reinterpret_cast<const char*>(p), n}) : -1; }

}  // namespace

void set_owner_hwnd(void* raw_hwnd) noexcept {
#if defined(_WIN32)
  HWND hwnd = static_cast<HWND>(raw_hwnd);
  g_owner_hwnd.store(hwnd, std::memory_order_release);
  if (hwnd != nullptr && g_msg_hwnd.load(std::memory_order_acquire) == nullptr &&
      ::GetWindowThreadProcessId(hwnd, nullptr) == ::GetCurrentThreadId()) {
    WNDCLASSW wc{}; wc.lpfnWndProc = &updater_msg_wnd_proc; wc.hInstance = ::GetModuleHandleW(nullptr); wc.lpszClassName = L"NvUpdaterUiDispatch";
    (void)::RegisterClassW(&wc);
    if (HWND m = ::CreateWindowExW(0, wc.lpszClassName, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, wc.hInstance, nullptr)) {
      HWND exp = nullptr; if (!g_msg_hwnd.compare_exchange_strong(exp, m, std::memory_order_acq_rel)) ::DestroyWindow(m);
    }
  } else if (hwnd == nullptr) {
    if (HWND m = g_msg_hwnd.exchange(nullptr, std::memory_order_acq_rel); m != nullptr) {
      if (::GetWindowThreadProcessId(m, nullptr) == ::GetCurrentThreadId()) ::DestroyWindow(m); else (void)::PostMessageW(m, WM_CLOSE, 0, 0);
    }
  }
#else
  (void)raw_hwnd;
#endif
}

void set_appinstaller_uri(std::string_view uri) {
  std::lock_guard<std::mutex> lk(g_cfg_mu);
  g_appinstaller_uri = (uri.empty() || is_https_uri(uri)) ? std::string(uri) : std::string{};
}

std::string current_msix_package_full_name() {
#if defined(_WIN32)
  UINT32 len = 0u;
  if (::GetCurrentPackageFullName(&len, nullptr) != ERROR_INSUFFICIENT_BUFFER || len == 0u) return {};
  std::vector<wchar_t> buf(len, L'\0');
  return ::GetCurrentPackageFullName(&len, buf.data()) == ERROR_SUCCESS ? wide_to_utf8(std::wstring_view(buf.data())) : std::string{};
#else
  return {};
#endif
}

uint8_t detect_origin() noexcept {
  if (current_msix_package_full_name().empty()) return 0u;
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  try { return winrt::Windows::ApplicationModel::Package::Current().SignatureKind() == winrt::Windows::ApplicationModel::PackageSignatureKind::Store ? 4u : 5u; } catch (...) { return 5u; }
#else
  return 5u;
#endif
}

int32_t verify_authenticode(std::string_view file_path_utf8) noexcept {
#if defined(_WIN32)
  std::array<uint8_t, 20> staged{}, self{};
  return (verify_and_thumbprint(utf8_to_wide(file_path_utf8), staged) && verify_and_thumbprint(current_exe_wide(), self) && staged == self) ? 0 : -1;
#else
  (void)file_path_utf8; return -1;
#endif
}

int32_t check_store_updates() noexcept {
  const uint8_t origin = detect_origin();
  if (origin == 0u) return 0;
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  if (origin == 5u) return run_mta([]() {
    auto st = winrt::Windows::ApplicationModel::Package::Current().CheckUpdateAvailabilityAsync().get().Availability();
    using Av = winrt::Windows::ApplicationModel::PackageUpdateAvailability;
    return (st == Av::Available || st == Av::Required) ? 1 : 0;
  });
  HWND owner = resolve_owner_hwnd();
  return run_mta([owner]() {
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    if (owner != nullptr) if (auto init = ctx.try_as<::IInitializeWithWindow>()) (void)init->Initialize(owner);
    return ctx.GetAppAndOptionalStorePackageUpdatesAsync().get().Size() > 0u ? 1 : 0;
  });
#else
  return -1;
#endif
}

int32_t request_store_update() noexcept {
  const uint8_t origin = detect_origin();
  if (origin == 5u) return request_msix_appinstaller_update(configured_appinstaller_uri());
  if (origin != 4u) return -1;
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  HWND owner = resolve_owner_hwnd();
  if (owner == nullptr) return -1;
  if (::GetWindowThreadProcessId(owner, nullptr) == ::GetCurrentThreadId()) return start_store_update_on_ui_thread(owner);
  if (HWND msg = g_msg_hwnd.load(std::memory_order_acquire); msg != nullptr) return ::PostMessageW(msg, kWmStoreUpdate, 0, 0) != FALSE ? 0 : -1;
  return -1;
#else
  return -1;
#endif
}

int32_t request_msix_appinstaller_update(std::string_view appinstaller_uri) noexcept {
  if (!is_https_uri(appinstaller_uri)) return -1;
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  std::string uri_copy(appinstaller_uri);
  return run_mta([uri_copy = std::move(uri_copy)]() {
    winrt::Windows::Management::Deployment::PackageManager pm;
    winrt::Windows::Foundation::Uri uri{utf8_to_wide(uri_copy)};
    auto res = pm.UpdatePackageAsync(uri, nullptr, winrt::Windows::Management::Deployment::DeploymentOptions::ForceTargetApplicationShutdown).get();
    return res.ExtendedErrorCode().value == 0 ? 0 : -1;
  });
#else
  return -1;
#endif
}

int32_t register_bridge() noexcept {
#if defined(_WIN32)
  auto* fn = resolve_sym<uint64_t (*)(const NvUpdatePlatformBridge*)>("nv_updater_register_platform_bridge");
  if (fn == nullptr) return 0;
  NvUpdatePlatformBridge bridge{nullptr, &bridge_check, &bridge_sheet, &bridge_sig};
  const uint64_t gen = fn(&bridge);
  if (gen == 0u) return -1;
  g_bridge_gen.store(gen, std::memory_order_release);
  return 0;
#else
  return 0;
#endif
}

int32_t unregister_bridge() noexcept {
#if defined(_WIN32)
  const uint64_t gen = g_bridge_gen.exchange(0u, std::memory_order_acq_rel);
  if (gen == 0u) return 0;
  if (auto* fn = resolve_sym<bool (*)(uint64_t)>("nv_updater_unregister_platform_bridge_gen")) (void)fn(gen);
  return 0;
#else
  return 0;
#endif
}

}  // namespace nv::updater_win
extern "C" void nv_updater_win_autoregister_anchor() noexcept {}
