#include <nv/updater/windows/host.hpp>

#if defined(_WIN32)
#include <windows.h>
#include <appmodel.h>
#include <softpub.h>
#include <wincrypt.h>
#include <wintrust.h>
#if __has_include(<winrt/Windows.Services.Store.h>) && __has_include(<winrt/Windows.Management.Deployment.h>)
#define NV_UPDATER_WIN_HAS_WINRT 1
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Management.Deployment.h>
#include <winrt/Windows.Services.Store.h>
#endif
#endif

#include <string>
#include <vector>

namespace nv::updater_win {
namespace {

#if defined(_WIN32)
std::wstring utf8_to_wide(std::string_view utf8) {
  if (utf8.empty()) return {};
  const int needed = ::MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(), static_cast<int>(utf8.size()), nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  ::MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8.data(), static_cast<int>(utf8.size()), out.data(), needed);
  return out;
}

std::string wide_to_utf8(std::wstring_view wide) {
  if (wide.empty()) return {};
  const int needed = ::WideCharToMultiByte(
      CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()), nullptr, 0, nullptr, nullptr);
  if (needed <= 0) return {};
  std::string out(static_cast<size_t>(needed), '\0');
  ::WideCharToMultiByte(
      CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()), out.data(), needed, nullptr, nullptr);
  return out;
}

using RegisterBridgeFn = int32_t (*)(const NvUpdatePlatformBridge*);
using UnregisterBridgeFn = int32_t (*)();

RegisterBridgeFn resolve_register_fn() noexcept {
  HMODULE mod = ::GetModuleHandleW(nullptr);
  if (auto* p = reinterpret_cast<RegisterBridgeFn>(::GetProcAddress(mod, "nv_updater_register_platform_bridge"))) {
    return p;
  }
  HMODULE dll = ::GetModuleHandleW(L"nativeview_updater.dll");
  return dll ? reinterpret_cast<RegisterBridgeFn>(::GetProcAddress(dll, "nv_updater_register_platform_bridge")) : nullptr;
}

UnregisterBridgeFn resolve_unregister_fn() noexcept {
  HMODULE mod = ::GetModuleHandleW(nullptr);
  if (auto* p = reinterpret_cast<UnregisterBridgeFn>(::GetProcAddress(mod, "nv_updater_unregister_platform_bridge"))) {
    return p;
  }
  HMODULE dll = ::GetModuleHandleW(L"nativeview_updater.dll");
  return dll ? reinterpret_cast<UnregisterBridgeFn>(::GetProcAddress(dll, "nv_updater_unregister_platform_bridge")) : nullptr;
}
#endif

int32_t bridge_check_store_update(void* /*ctx*/) { return check_store_updates(); }
int32_t bridge_present_store_sheet(void* /*ctx*/) { return request_store_update(); }
int32_t bridge_verify_os_signature(void* /*ctx*/, const uint8_t* ptr, size_t len) {
  if (ptr == nullptr || len == 0u) return -1;
  return verify_authenticode(std::string_view(reinterpret_cast<const char*>(ptr), len));
}

}  // namespace

std::string current_msix_package_full_name() {
#if defined(_WIN32)
  UINT32 len = 0u;
  const LONG probe = ::GetCurrentPackageFullName(&len, nullptr);
  if (probe != ERROR_INSUFFICIENT_BUFFER || len == 0u) return {};
  std::vector<wchar_t> buf(len, L'\0');
  if (::GetCurrentPackageFullName(&len, buf.data()) != ERROR_SUCCESS) return {};
  return wide_to_utf8(std::wstring_view(buf.data()));
#else
  return {};
#endif
}

uint8_t detect_origin() noexcept {
  if (!current_msix_package_full_name().empty()) return 4u;  // InstallOrigin::MicrosoftStore
  return 0u;  // InstallOrigin::Standalone
}

int32_t verify_authenticode(std::string_view file_path_utf8) noexcept {
#if defined(_WIN32)
  const std::wstring wpath = utf8_to_wide(file_path_utf8);
  if (wpath.empty()) return -1;
  WINTRUST_FILE_INFO file_info{};
  file_info.cbStruct = sizeof(WINTRUST_FILE_INFO);
  file_info.pcwszFilePath = wpath.c_str();

  GUID policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
  WINTRUST_DATA data{};
  data.cbStruct = sizeof(WINTRUST_DATA);
  data.dwUIChoice = WTD_UI_NONE;
  data.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN;
  data.dwUnionChoice = WTD_CHOICE_FILE;
  data.pFile = &file_info;
  data.dwStateAction = WTD_STATEACTION_VERIFY;
  data.dwProvFlags = WTD_SAFER_FLAG;

  const LONG status = ::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &data);
  data.dwStateAction = WTD_STATEACTION_CLOSE;
  (void)::WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy, &data);
  return status == ERROR_SUCCESS ? 0 : -1;
#else
  (void)file_path_utf8;
  return -1;
#endif
}

int32_t check_store_updates() noexcept {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  try {
    if (current_msix_package_full_name().empty()) return 0;
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    auto updates = ctx.GetAppAndOptionalStorePackageUpdatesAsync().get();
    return updates.Size() > 0u ? 1 : 0;
  } catch (...) {
    return -1;
  }
#else
  return -1;
#endif
}

int32_t request_store_update() noexcept {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  try {
    if (current_msix_package_full_name().empty()) return -1;
    auto ctx = winrt::Windows::Services::Store::StoreContext::GetDefault();
    auto updates = ctx.GetAppAndOptionalStorePackageUpdatesAsync().get();
    if (updates.Size() > 0u) {
      auto result = ctx.RequestDownloadAndInstallStorePackageUpdatesAsync(updates).get();
      using State = winrt::Windows::Services::Store::StorePackageUpdateState;
      return result.OverallState() == State::Completed ? 0 : -1;
    }
    return 0;
  } catch (...) {
    return -1;
  }
#else
  return -1;
#endif
}

int32_t request_msix_appinstaller_update(std::string_view appinstaller_uri) noexcept {
#if defined(NV_UPDATER_WIN_HAS_WINRT)
  try {
    if (appinstaller_uri.empty()) return -1;
    winrt::Windows::Management::Deployment::PackageManager pm;
    winrt::Windows::Foundation::Uri uri{utf8_to_wide(appinstaller_uri)};
    auto res = pm.AddPackageByAppInstallerFileAsync(
        uri,
        winrt::Windows::Management::Deployment::AddPackageByAppInstallerOptions::ForceTargetAppShutdown,
        nullptr).get();
    return res.ExtendedErrorCode().value == 0 ? 0 : -1;
  } catch (...) {
    return -1;
  }
#else
  (void)appinstaller_uri;
  return -1;
#endif
}

int32_t register_bridge() noexcept {
#if defined(_WIN32)
  auto* fn = resolve_register_fn();
  if (fn == nullptr) return 0;
  NvUpdatePlatformBridge bridge{};
  bridge.check_store_update = &bridge_check_store_update;
  bridge.present_store_sheet = &bridge_present_store_sheet;
  bridge.verify_os_signature = &bridge_verify_os_signature;
  return fn(&bridge);
#else
  return 0;
#endif
}

int32_t unregister_bridge() noexcept {
#if defined(_WIN32)
  auto* fn = resolve_unregister_fn();
  return fn != nullptr ? fn() : 0;
#else
  return 0;
#endif
}

}  // namespace nv::updater_win

extern "C" void nv_updater_win_autoregister_anchor() noexcept {}
