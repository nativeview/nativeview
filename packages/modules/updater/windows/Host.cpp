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
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>
namespace nv::updater_win {
namespace {
std::mutex g_cfg_mu; std::string g_appinstaller_uri;
bool is_https_uri(std::string_view uri) noexcept {
  if (uri.size() <= 8u) return false;
  auto lc = [](char c) { return (c >= 'A' && c <= 'Z') ? static_cast<char>(c + 32) : c; };
  for (size_t i = 0u; i < 8u; ++i) if (lc(uri[i]) != "https://"[i]) return false;
  for (unsigned char c : uri) if (c <= 0x20u || c == 0x7fu) return false;
  const std::string_view rest = uri.substr(8u); return !rest.empty() && rest.find_first_of("/?#") != 0u;
}
#if defined(_WIN32)
constexpr UINT kWmStoreUpdate = WM_APP + 0x55u;
std::atomic<uint64_t> g_bridge_gen{0u}, g_ui_token{1u}; std::atomic<HWND> g_owner_hwnd{nullptr}, g_msg_hwnd{nullptr};
template <typename Fn> Fn resolve_sym(const char* name) noexcept {
  if (auto* p = reinterpret_cast<Fn>(::GetProcAddress(::GetModuleHandleW(nullptr), name))) return p;
  HMODULE dll = ::GetModuleHandleW(L"nativeview_updater.dll"); return dll ? reinterpret_cast<Fn>(::GetProcAddress(dll, name)) : nullptr;
}
void report_progress(std::string_view id, uint64_t done, uint64_t total) noexcept {
  if (auto* fn = resolve_sym<int32_t (*)(const uint8_t*, size_t, uint64_t, uint64_t, uint8_t, uint8_t)>("nv_updater_report_platform_progress")) (void)fn(reinterpret_cast<const uint8_t*>(id.data()), id.size(), done, total, total > 0u ? 1u : 0u, 0u);
}
void report_completion(std::string_view id, int32_t status, std::string_view err) noexcept {
  if (auto* fn = resolve_sym<int32_t (*)(const uint8_t*, size_t, int32_t, const uint8_t*, size_t)>("nv_updater_report_platform_completion")) (void)fn(reinterpret_cast<const uint8_t*>(id.data()), id.size(), status, reinterpret_cast<const uint8_t*>(err.data()), err.size());
}
#endif
std::string configured_appinstaller_uri() {
  { std::lock_guard<std::mutex> lk(g_cfg_mu); if (!g_appinstaller_uri.empty()) return g_appinstaller_uri; }
#if defined(_WIN32)
  if (auto* fn = resolve_sym<int32_t (*)(uint8_t*, size_t, size_t*)>("nv_updater_get_msix_appinstaller_uri")) { char buf[1024]{}; size_t len = 0u; if (fn(reinterpret_cast<uint8_t*>(buf), sizeof(buf), &len) == 0 && len > 0u && len <= sizeof(buf)) return {buf, len}; }
  if (const DWORD n = ::GetEnvironmentVariableA("NV_UPDATER_APPINSTALLER_URI", nullptr, 0); n > 1u) { std::string out(n - 1u, '\0'); out.resize(::GetEnvironmentVariableA("NV_UPDATER_APPINSTALLER_URI", out.data(), n)); return out; }
#endif
  return {};
}
#if defined(_WIN32)
std::wstring utf8_to_wide(std::string_view s) { const int n = s.empty() ? 0 : ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), static_cast<int>(s.size()), nullptr, 0); if (n <= 0) return {}; std::wstring out(static_cast<size_t>(n), L'\0'); ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), static_cast<int>(s.size()), out.data(), n); return out; }
std::string wide_to_utf8(std::wstring_view w) { const int n = w.empty() ? 0 : ::WideCharToMultiByte(CP_UTF8, 0, w.data(), static_cast<int>(w.size()), nullptr, 0, nullptr, nullptr); if (n <= 0) return {}; std::string out(static_cast<size_t>(n), '\0'); ::WideCharToMultiByte(CP_UTF8, 0, w.data(), static_cast<int>(w.size()), out.data(), n, nullptr, nullptr); return out; }
std::wstring current_exe_wide() {
  for (std::vector<wchar_t> buf(MAX_PATH, L'\0');;) { const DWORD n = ::GetModuleFileNameW(nullptr, buf.data(), static_cast<DWORD>(buf.size())); if (n == 0u || (n >= buf.size() && buf.size() >= 32768u)) return {}; else if (n < buf.size()) return {buf.data(), n}; else buf.resize(buf.size() * 2u, L'\0'); }
}
HWND resolve_owner_hwnd() noexcept { if (HWND h = g_owner_hwnd.load(std::memory_order_acquire); h && ::IsWindow(h)) return h; else if (HWND a = ::GetActiveWindow()) return a; else return ::GetForegroundWindow(); }
bool verify_and_thumbprint(const std::wstring& wpath, std::array<uint8_t, 20>& thumb) noexcept {
  if (wpath.empty()) return false;
  WINTRUST_FILE_INFO fi{sizeof(WINTRUST_FILE_INFO), wpath.c_str(), nullptr, nullptr}; GUID policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
  WINTRUST_DATA d{}; d.cbStruct = sizeof(d); d.dwUIChoice = WTD_UI_NONE; d.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN; d.dwUnionChoice = WTD_CHOICE_FILE; d.pFile = &fi; d.dwStateAction = WTD_STATEACTION_VERIFY; d.dwProvFlags = WTD_SAFER_FLAG;
  bool ok = false;
  if (::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &d) == ERROR_SUCCESS && d.hWVTStateData)
    if (auto* prov = ::WTHelperProvDataFromStateData(d.hWVTStateData)) if (auto* signer = ::WTHelperGetProvSignerFromChain(prov, 0u, FALSE, 0u)) if (auto* cert = ::WTHelperGetProvCertFromChain(signer, 0u); cert && cert->pCert) { DWORD cb = static_cast<DWORD>(thumb.size()); ok = ::CertGetCertificateContextProperty(cert->pCert, CERT_SHA1_HASH_PROP_ID, thumb.data(), &cb) != FALSE && cb == 20u; }
  d.dwStateAction = WTD_STATEACTION_CLOSE; (void)::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &d); return ok;
}
#if defined(NV_UPDATER_WIN_HAS_WINRT)
template <typename Fn> int32_t run_mta(Fn&& fn) noexcept {
  try { return std::async(std::launch::async, [f = std::forward<Fn>(fn)]() mutable noexcept -> int32_t { try { winrt::init_apartment(winrt::apartment_type::multi_threaded); struct U { ~U() { winrt::uninit_apartment(); } } g; return f(); } catch (...) { return -1; } }).get(); } catch (...) { return -1; }
}
struct StoreUiRequest { HWND owner; uint64_t token; winrt::Windows::Foundation::Collections::IVectorView<winrt::Windows::Services::Store::StorePackageUpdate> updates; };
std::mutex g_req_mu; uint64_t g_next_req_id{1u}; std::unordered_map<uint64_t, StoreUiRequest> g_pending_reqs;
void drain_pending_requests(std::string_view reason) noexcept {
  std::unordered_map<uint64_t, StoreUiRequest> stale; { std::lock_guard<std::mutex> lk(g_req_mu); stale.swap(g_pending_reqs); }
  for (size_t i = 0u; i < stale.size(); ++i) report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_CANCELLED, reason);
}
void wire_install_op(auto const& op, uint64_t tok) noexcept {
  op.Progress([tok](auto const&, auto const& st) { if (g_ui_token.load(std::memory_order_acquire) == tok) { const uint64_t pct = static_cast<uint64_t>(st.TotalDownloadProgress * 100.0); report_progress("ms-store", pct > 100u ? 100u : pct, 100u); } });
  op.Completed([tok](auto const& ao, winrt::Windows::Foundation::AsyncStatus st) {
    if (g_ui_token.load(std::memory_order_acquire) != tok) return;
    using S = winrt::Windows::Services::Store::StorePackageUpdateState;
    if (st == winrt::Windows::Foundation::AsyncStatus::Canceled) { report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_CANCELLED, "Microsoft Store update cancelled"); return; }
    if (st == winrt::Windows::Foundation::AsyncStatus::Completed) { try { const auto ov = ao.GetResults().OverallState(); if (ov == S::Completed) { report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_OK, {}); return; } if (ov == S::Canceled) { report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_CANCELLED, "Microsoft Store update cancelled"); return; } } catch (...) {} }
    report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_FAILED, "Microsoft Store package install failed");
  });
}
int32_t invoke_store_on_ui(StoreUiRequest& req) noexcept {
  if (req.token != g_ui_token.load(std::memory_order_acquire) || !req.owner || !::IsWindow(req.owner) || !req.updates || req.updates.Size() == 0u) { report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_CANCELLED, "store request superseded or window closed"); return -1; }
  try {
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    if (auto init = ctx.try_as<::IInitializeWithWindow>(); !init || FAILED(init->Initialize(req.owner))) { report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_FAILED, "IInitializeWithWindow failed"); return -1; }
    auto op = ctx.RequestDownloadAndInstallStorePackageUpdatesAsync(req.updates); if (!op) { report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_FAILED, "StoreContext install returned null"); return -1; }
    wire_install_op(op, req.token); return 0;
  } catch (...) { report_completion("ms-store", NV_UPDATER_PLATFORM_COMPLETION_FAILED, "StoreContext install threw"); return -1; }
}
int32_t enqueue_store_on_ui(HWND msg, StoreUiRequest req) noexcept {
  if (!msg || !::IsWindow(msg)) return -1;
  uint64_t id = 0u; { std::lock_guard<std::mutex> lk(g_req_mu); id = g_next_req_id++; g_pending_reqs.emplace(id, std::move(req)); }
  if (::PostMessageW(msg, kWmStoreUpdate, static_cast<WPARAM>(id), 0) == FALSE) { std::lock_guard<std::mutex> lk(g_req_mu); g_pending_reqs.erase(id); return -1; }
  return 0;
}
#endif
LRESULT CALLBACK updater_msg_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  if (msg == kWmStoreUpdate) { std::unique_ptr<StoreUiRequest> req; { std::lock_guard<std::mutex> lk(g_req_mu); if (auto it = g_pending_reqs.find(static_cast<uint64_t>(wp)); it != g_pending_reqs.end()) { req = std::make_unique<StoreUiRequest>(std::move(it->second)); g_pending_reqs.erase(it); } } return req ? static_cast<LRESULT>(invoke_store_on_ui(*req)) : 0; }
  if (msg == WM_DESTROY) drain_pending_requests("updater dispatch window destroyed");
#endif
  return ::DefWindowProcW(hwnd, msg, wp, lp);
}
int32_t bridge_check(void*) { return check_store_updates(); }
int32_t bridge_sheet(void*) { return request_store_update(); }
int32_t bridge_sig(void*, const uint8_t* p, size_t n) { return (p && n > 0u) ? verify_authenticode({reinterpret_cast<const char*>(p), n}) : -1; }
#endif
}  // namespace
void set_owner_hwnd(void* raw_hwnd) noexcept {
#if defined(_WIN32)
  g_ui_token.fetch_add(1u, std::memory_order_acq_rel); HWND hwnd = static_cast<HWND>(raw_hwnd); g_owner_hwnd.store(hwnd, std::memory_order_release);
  if (hwnd && !g_msg_hwnd.load(std::memory_order_acquire) && ::GetWindowThreadProcessId(hwnd, nullptr) == ::GetCurrentThreadId()) {
    WNDCLASSW wc{}; wc.lpfnWndProc = &updater_msg_wnd_proc; wc.hInstance = ::GetModuleHandleW(nullptr); wc.lpszClassName = L"NvUpdaterUiDispatch"; (void)::RegisterClassW(&wc);
    if (HWND m = ::CreateWindowExW(0, wc.lpszClassName, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, wc.hInstance, nullptr)) { HWND exp = nullptr; if (!g_msg_hwnd.compare_exchange_strong(exp, m, std::memory_order_acq_rel)) ::DestroyWindow(m); }
  } else if (!hwnd) {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
    drain_pending_requests("owner window cleared");
#endif
    if (HWND m = g_msg_hwnd.exchange(nullptr, std::memory_order_acq_rel)) { if (::GetWindowThreadProcessId(m, nullptr) == ::GetCurrentThreadId()) ::DestroyWindow(m); else (void)::PostMessageW(m, WM_CLOSE, 0, 0); }
  }
#else
  (void)raw_hwnd;
#endif
}
void set_appinstaller_uri(std::string_view uri) { std::lock_guard<std::mutex> lk(g_cfg_mu); g_appinstaller_uri = (uri.empty() || is_https_uri(uri)) ? std::string(uri) : std::string{}; }
std::string current_msix_package_full_name() {
#if defined(_WIN32)
  UINT32 len = 0u; if (::GetCurrentPackageFullName(&len, nullptr) != ERROR_INSUFFICIENT_BUFFER || len == 0u) return {};
  std::vector<wchar_t> buf(len, L'\0'); return ::GetCurrentPackageFullName(&len, buf.data()) == ERROR_SUCCESS ? wide_to_utf8(buf.data()) : std::string{};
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
  std::array<uint8_t, 20> staged{}, self{}; return (verify_and_thumbprint(utf8_to_wide(file_path_utf8), staged) && verify_and_thumbprint(current_exe_wide(), self) && staged == self) ? 0 : -1;
#else
  (void)file_path_utf8; return -1;
#endif
}
int32_t check_store_updates() noexcept {
  const uint8_t origin = detect_origin(); if (origin == 0u) return 0;
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  if (origin == 5u) return run_mta([]() { using Av = winrt::Windows::ApplicationModel::PackageUpdateAvailability; const auto st = winrt::Windows::ApplicationModel::Package::Current().CheckUpdateAvailabilityAsync().get().Availability(); return (st == Av::Available || st == Av::Required) ? 1 : 0; });
  HWND owner = resolve_owner_hwnd();
  return run_mta([owner]() { auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault(); if (owner) if (auto init = ctx.try_as<::IInitializeWithWindow>()) (void)init->Initialize(owner); return ctx.GetAppAndOptionalStorePackageUpdatesAsync().get().Size() > 0u ? 1 : 0; });
#else
  return -1;
#endif
}
int32_t request_store_update() noexcept {
  const uint8_t origin = detect_origin(); if (origin == 5u) return request_msix_appinstaller_update(configured_appinstaller_uri()); if (origin != 4u) return -1;
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  HWND owner = resolve_owner_hwnd(); HWND msg = g_msg_hwnd.load(std::memory_order_acquire); if (!owner || !msg || !::IsWindow(msg)) return -1;
  const uint64_t tok = g_ui_token.load(std::memory_order_acquire);
  return run_mta([owner, msg, tok]() -> int32_t {
    if (g_ui_token.load(std::memory_order_acquire) != tok || !::IsWindow(msg) || !::IsWindow(owner)) return -1;
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    if (auto init = ctx.try_as<::IInitializeWithWindow>(); !init || FAILED(init->Initialize(owner))) return -1;
    auto u = ctx.GetAppAndOptionalStorePackageUpdatesAsync().get(); if (!u || u.Size() == 0u || g_ui_token.load(std::memory_order_acquire) != tok) return -1;
    return enqueue_store_on_ui(msg, StoreUiRequest{owner, tok, std::move(u)});
  });
#else
  return -1;
#endif
}
int32_t request_msix_appinstaller_update(std::string_view appinstaller_uri) noexcept {
  if (!is_https_uri(appinstaller_uri)) return -1;
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  std::string u(appinstaller_uri);
  return run_mta([u = std::move(u)]() {
    winrt::Windows::Management::Deployment::PackageManager pm;
    auto res = pm.UpdatePackageAsync(winrt::Windows::Foundation::Uri{utf8_to_wide(u)}, nullptr, winrt::Windows::Management::Deployment::DeploymentOptions::ForceTargetApplicationShutdown).get();
    const bool ok = res.ExtendedErrorCode().value == 0; report_completion("msix", ok ? NV_UPDATER_PLATFORM_COMPLETION_OK : NV_UPDATER_PLATFORM_COMPLETION_FAILED, ok ? std::string_view{} : "MSIX AppInstaller update failed"); return ok ? 0 : -1;
  });
#else
  return -1;
#endif
}
int32_t register_bridge() noexcept {
#if defined(_WIN32)
  auto* fn = resolve_sym<uint64_t (*)(const NvUpdatePlatformBridge*)>("nv_updater_register_platform_bridge"); if (!fn) return 0;
  NvUpdatePlatformBridge bridge{nullptr, &bridge_check, &bridge_sheet, &bridge_sig}; const uint64_t gen = fn(&bridge); if (gen == 0u) return -1; g_bridge_gen.store(gen, std::memory_order_release);
#endif
  return 0;
}
int32_t unregister_bridge() noexcept {
#if defined(_WIN32)
  g_ui_token.fetch_add(1u, std::memory_order_acq_rel);
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  drain_pending_requests("platform bridge unregistered");
#endif
  if (const uint64_t g = g_bridge_gen.exchange(0u, std::memory_order_acq_rel); g != 0u) if (auto* fn = resolve_sym<bool (*)(uint64_t)>("nv_updater_unregister_platform_bridge_gen")) (void)fn(g);
#endif
  return 0;
}
}  // namespace nv::updater_win
extern "C" void nv_updater_win_autoregister_anchor() noexcept {}
