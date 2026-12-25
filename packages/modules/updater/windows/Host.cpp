#include <nv/updater/windows/host.hpp>

#if defined(_WIN32)
#include <windows.h>
#include <appmodel.h>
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
#include <future>
#include <string>
#include <vector>

namespace nv::updater_win {
namespace {

bool is_https_uri(std::string_view uri) noexcept {
  if (uri.size() <= 8u) return false;
  auto eq_icase = [](char a, char b) { return (a >= 'A' && a <= 'Z' ? a + 32 : a) == b; };
  const char kPrefix[] = "https://";
  for (size_t i = 0u; i < 8u; ++i) {
    if (!eq_icase(uri[i], kPrefix[i])) return false;
  }
  for (unsigned char c : uri) {
    if (c <= 0x20u || c == 0x7fu) return false;
  }
  const std::string_view rest = uri.substr(8u);
  const size_t sep = rest.find_first_of("/?#");
  return sep != 0u && !rest.empty();
}

#if defined(_WIN32)
std::wstring utf8_to_wide(std::string_view utf8) {
  if (utf8.empty()) return {};
  const int n = ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(), static_cast<int>(utf8.size()), nullptr, 0);
  if (n <= 0) return {};
  std::wstring out(static_cast<size_t>(n), L'\0');
  ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(), static_cast<int>(utf8.size()), out.data(), n);
  return out;
}

std::string wide_to_utf8(std::wstring_view wide) {
  if (wide.empty()) return {};
  const int n = ::WideCharToMultiByte(CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()), nullptr, 0, nullptr, nullptr);
  if (n <= 0) return {};
  std::string out(static_cast<size_t>(n), '\0');
  ::WideCharToMultiByte(CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()), out.data(), n, nullptr, nullptr);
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

bool verify_and_thumbprint(const std::wstring& wpath, std::array<uint8_t, 20>& thumb) noexcept {
  if (wpath.empty()) return false;
  WINTRUST_FILE_INFO fi{};
  fi.cbStruct = sizeof(WINTRUST_FILE_INFO);
  fi.pcwszFilePath = wpath.c_str();
  GUID policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
  WINTRUST_DATA d{};
  d.cbStruct = sizeof(WINTRUST_DATA);
  d.dwUIChoice = WTD_UI_NONE;
  d.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN;
  d.dwUnionChoice = WTD_CHOICE_FILE;
  d.pFile = &fi;
  d.dwStateAction = WTD_STATEACTION_VERIFY;
  d.dwProvFlags = WTD_SAFER_FLAG;
  const LONG st = ::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &d);
  bool ok = false;
  if (st == ERROR_SUCCESS && d.hWVTStateData != nullptr) {
    if (auto* prov = ::WTHelperProvDataFromStateData(d.hWVTStateData)) {
      if (auto* signer = ::WTHelperGetProvSignerFromChain(prov, 0u, FALSE, 0u)) {
        if (auto* cert = ::WTHelperGetProvCertFromChain(signer, 0u); cert != nullptr && cert->pCert != nullptr) {
          DWORD cb = static_cast<DWORD>(thumb.size());
          ok = ::CertGetCertificateContextProperty(cert->pCert, CERT_SHA1_HASH_PROP_ID, thumb.data(), &cb) != FALSE && cb == 20u;
        }
      }
    }
  }
  d.dwStateAction = WTD_STATEACTION_CLOSE;
  (void)::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &d);
  return ok;
}

template <typename Fn>
Fn resolve_sym(const char* name) noexcept {
  if (auto* p = reinterpret_cast<Fn>(::GetProcAddress(::GetModuleHandleW(nullptr), name))) return p;
  HMODULE dll = ::GetModuleHandleW(L"nativeview_updater.dll");
  return dll ? reinterpret_cast<Fn>(::GetProcAddress(dll, name)) : nullptr;
}
#endif

#if defined(NV_UPDATER_WIN_HAS_WINRT)
template <typename Fn>
int32_t run_mta(Fn&& fn) noexcept {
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
#endif

int32_t bridge_check_store_update(void*) { return check_store_updates(); }
int32_t bridge_present_store_sheet(void*) { return request_store_update(); }
int32_t bridge_verify_os_signature(void*, const uint8_t* ptr, size_t len) {
  return (ptr != nullptr && len > 0u) ? verify_authenticode(std::string_view(reinterpret_cast<const char*>(ptr), len)) : -1;
}

}  // namespace

std::string current_msix_package_full_name() {
#if defined(_WIN32)
  UINT32 len = 0u;
  if (::GetCurrentPackageFullName(&len, nullptr) != ERROR_INSUFFICIENT_BUFFER || len == 0u) return {};
  std::vector<wchar_t> buf(len, L'\0');
  if (::GetCurrentPackageFullName(&len, buf.data()) != ERROR_SUCCESS) return {};
  return wide_to_utf8(std::wstring_view(buf.data()));
#else
  return {};
#endif
}

uint8_t detect_origin() noexcept {
  if (current_msix_package_full_name().empty()) return 0u;  // Standalone
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  try {
    using Kind = winrt::Windows::ApplicationModel::PackageSignatureKind;
    return winrt::Windows::ApplicationModel::Package::Current().SignatureKind() == Kind::Store ? 4u : 5u;
  } catch (...) { return 5u; }  // MsixSideload
#else
  return 5u;  // MsixSideload
#endif
}

int32_t verify_authenticode(std::string_view file_path_utf8) noexcept {
#if defined(_WIN32)
  std::array<uint8_t, 20> staged_thumb{};
  std::array<uint8_t, 20> self_thumb{};
  if (!verify_and_thumbprint(utf8_to_wide(file_path_utf8), staged_thumb)) return -1;
  if (!verify_and_thumbprint(current_exe_wide(), self_thumb)) return -1;
  return staged_thumb == self_thumb ? 0 : -1;
#else
  (void)file_path_utf8;
  return -1;
#endif
}

int32_t check_store_updates() noexcept {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  if (current_msix_package_full_name().empty()) return 0;
  return run_mta([]() {
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    return ctx.GetAppAndOptionalStorePackageUpdatesAsync().get().Size() > 0u ? 1 : 0;
  });
#else
  return -1;
#endif
}

int32_t request_store_update() noexcept {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  if (current_msix_package_full_name().empty()) return -1;
  return run_mta([]() {
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    auto updates = ctx.GetAppAndOptionalStorePackageUpdatesAsync().get();
    if (updates.Size() == 0u) return 0;
    auto res = ctx.RequestDownloadAndInstallStorePackageUpdatesAsync(updates).get();
    return res.OverallState() == winrt::Windows::Services::Store::StorePackageUpdateState::Completed ? 0 : -1;
  });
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
    auto res = pm.AddPackageByAppInstallerFileAsync(
        uri, winrt::Windows::Management::Deployment::AddPackageByAppInstallerOptions::ForceTargetAppShutdown, nullptr).get();
    return res.ExtendedErrorCode().value == 0 ? 0 : -1;
  });
#else
  return -1;
#endif
}

int32_t register_bridge() noexcept {
#if defined(_WIN32)
  auto* fn = resolve_sym<int32_t (*)(const NvUpdatePlatformBridge*)>("nv_updater_register_platform_bridge");
  if (fn == nullptr) return 0;
  NvUpdatePlatformBridge bridge{nullptr, &bridge_check_store_update, &bridge_present_store_sheet, &bridge_verify_os_signature};
  return fn(&bridge);
#else
  return 0;
#endif
}

int32_t unregister_bridge() noexcept {
#if defined(_WIN32)
  auto* fn = resolve_sym<int32_t (*)()>("nv_updater_unregister_platform_bridge");
  return fn != nullptr ? fn() : 0;
#else
  return 0;
#endif
}

}  // namespace nv::updater_win

extern "C" void nv_updater_win_autoregister_anchor() noexcept {}
