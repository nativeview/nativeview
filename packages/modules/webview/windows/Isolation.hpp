// Win32 WebView2 storage/cookie isolation helpers (profile naming, fail-closed userDataFolder,
// ICoreWebView2Environment10 / ICoreWebView2ControllerOptions wiring, and ICoreWebView2Profile8
// ephemeral profile deletion).
#pragma once

#if defined(_WIN32)

#include "Internal.hpp"

#include <nv/webview/validation.hpp>

#include <atomic>
#include <optional>
#include <string>
#include <string_view>

namespace nv::webview_windows::isolation {

namespace wv = nv::webview_cxx;

/// Formats a WebView2-compliant `ProfileName` (<= 64 ASCII chars, never ending in `.`,
/// case-distinct via 64-bit `nv_xxh64` suffix) for a validated `data_partition`.
[[nodiscard]] inline std::string format_partition_profile_name(std::string_view partition) {
  return wv::format_partition_key(partition);
}

[[nodiscard]] inline std::string format_ephemeral_profile_name(uint32_t session_id) {
  static std::atomic<uint64_t> g_ephemeral_seq{1u};
  const uint64_t seq = g_ephemeral_seq.fetch_add(1u, std::memory_order_relaxed);
  const uint64_t tick = static_cast<uint64_t>(::GetTickCount64());
  return "nv_eph_" + std::to_string(::GetCurrentProcessId()) + "_" + std::to_string(tick) + "_" +
         std::to_string(session_id) + "_" + std::to_string(seq);
}

[[nodiscard]] inline bool ensure_directory(const std::wstring& path) noexcept {
  if (::CreateDirectoryW(path.c_str(), nullptr) == FALSE &&
      ::GetLastError() != ERROR_ALREADY_EXISTS) {
    return false;
  }
  const DWORD attrs = ::GetFileAttributesW(path.c_str());
  return attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 &&
         (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0;
}

[[nodiscard]] inline std::wstring user_data_folder(
    const std::optional<std::string>& partition_folder) {
  std::wstring base;
  const DWORD len = ::GetEnvironmentVariableW(L"LOCALAPPDATA", nullptr, 0);
  if (len > 1u) {
    base.resize(static_cast<size_t>(len - 1u));
    const DWORD got = ::GetEnvironmentVariableW(L"LOCALAPPDATA", base.data(), len);
    base.resize(static_cast<size_t>(got));
  }
  if (base.empty()) {
    const DWORD tlen = ::GetTempPathW(0, nullptr);
    if (tlen > 1u) {
      base.resize(static_cast<size_t>(tlen - 1u));
      const DWORD got = ::GetTempPathW(tlen, base.data());
      base.resize(static_cast<size_t>(got));
    }
  }
  while (!base.empty() && (base.back() == L'\\' || base.back() == L'/')) base.pop_back();
  if (base.empty()) return {};
  const std::wstring parent = base + L"\\NativeView";
  const std::wstring leaf = parent + L"\\WebView2";
  if (!ensure_directory(parent) || !ensure_directory(leaf)) return {};
  if (partition_folder.has_value() && !partition_folder->empty()) {
    const std::wstring parts = leaf + L"\\partitions";
    const std::wstring wpart = nv::host::utf8_to_wstring_lossy(*partition_folder);
    if (wpart.empty() || !ensure_directory(parts)) return {};
    const std::wstring part_dir = parts + L"\\" + wpart;
    if (!ensure_directory(part_dir)) return {};
    return part_dir;
  }
  return leaf;
}

enum class ControllerCreateStatus {
  kStarted,
  kNeedPartitionUserDataFallback,
  kFailed,
};

struct ControllerCreateResult {
  ControllerCreateStatus status = ControllerCreateStatus::kFailed;
  HRESULT hr = E_FAIL;
};

[[nodiscard]] inline ControllerCreateResult create_controller_with_isolation(
    abi::ICoreWebView2Environment* env, HWND target, bool ephemeral,
    const std::optional<std::string>& data_partition, bool using_partition_user_data,
    uint32_t session_id, void* handler) {
  if ((!ephemeral && !data_partition.has_value()) || using_partition_user_data) {
    const HRESULT hr = env->lpVtbl->CreateCoreWebView2Controller(env, target, handler);
    return {SUCCEEDED(hr) ? ControllerCreateStatus::kStarted : ControllerCreateStatus::kFailed, hr};
  }
  abi::ICoreWebView2Environment10* env10 = nullptr;
  const HRESULT qhr = env->lpVtbl->QueryInterface(env, abi::kIidEnvironment10,
                                                  reinterpret_cast<void**>(&env10));
  if (FAILED(qhr) || env10 == nullptr) {
    if (!ephemeral && data_partition.has_value()) {
      return {ControllerCreateStatus::kNeedPartitionUserDataFallback, qhr};
    }
    // Fail closed: never fall back to persistent default profile when ephemeral was requested.
    return {ControllerCreateStatus::kFailed, FAILED(qhr) ? qhr : E_NOINTERFACE};
  }

  abi::ICoreWebView2ControllerOptions* opts = nullptr;
  const HRESULT ohr = env10->lpVtbl->CreateCoreWebView2ControllerOptions(env10, &opts);
  if (FAILED(ohr) || opts == nullptr) {
    env10->lpVtbl->base.Release(reinterpret_cast<abi::ICoreWebView2Environment*>(env10));
    return {ControllerCreateStatus::kFailed, FAILED(ohr) ? ohr : E_NOINTERFACE};
  }

  HRESULT cfg_hr = S_OK;
  if (ephemeral) {
    cfg_hr = opts->lpVtbl->put_IsInPrivateModeEnabled(opts, TRUE);
    if (SUCCEEDED(cfg_hr)) {
      const std::wstring wprof = nv::host::utf8_to_wstring_lossy(format_ephemeral_profile_name(session_id));
      cfg_hr = wprof.empty() ? E_INVALIDARG : opts->lpVtbl->put_ProfileName(opts, wprof.c_str());
    }
  } else {
    const std::wstring wprof = nv::host::utf8_to_wstring_lossy(format_partition_profile_name(*data_partition));
    cfg_hr = wprof.empty() ? E_INVALIDARG : opts->lpVtbl->put_ProfileName(opts, wprof.c_str());
  }
  if (FAILED(cfg_hr)) {
    opts->lpVtbl->Release(opts);
    env10->lpVtbl->base.Release(reinterpret_cast<abi::ICoreWebView2Environment*>(env10));
    return {ControllerCreateStatus::kFailed, cfg_hr};
  }

  const HRESULT chr =
      env10->lpVtbl->CreateCoreWebView2ControllerWithOptions(env10, target, opts, handler);
  opts->lpVtbl->Release(opts);
  env10->lpVtbl->base.Release(reinterpret_cast<abi::ICoreWebView2Environment*>(env10));
  return {SUCCEEDED(chr) ? ControllerCreateStatus::kStarted : ControllerCreateStatus::kFailed, chr};
}

/// Marks an ephemeral WebView2 profile for deletion via `ICoreWebView2_13::get_Profile` +
/// `ICoreWebView2Profile8::Delete` (best-effort on older runtimes lacking Profile8).
inline void delete_ephemeral_profile(abi::ICoreWebView2* wv2) noexcept {
  if (wv2 == nullptr) return;
  abi::ICoreWebView2_13* wv13 = nullptr;
  if (FAILED(wv2->lpVtbl->QueryInterface(wv2, abi::kIidCoreWebView2_13,
                                         reinterpret_cast<void**>(&wv13))) ||
      wv13 == nullptr) {
    return;
  }
  abi::ICoreWebView2Profile* prof = nullptr;
  const HRESULT phr = wv13->lpVtbl->get_Profile(wv13, &prof);
  wv13->lpVtbl->Release(wv13);
  if (FAILED(phr) || prof == nullptr) return;
  abi::ICoreWebView2Profile8* prof8 = nullptr;
  if (SUCCEEDED(prof->lpVtbl->QueryInterface(prof, abi::kIidProfile8,
                                             reinterpret_cast<void**>(&prof8))) &&
      prof8 != nullptr) {
    (void)prof8->lpVtbl->Delete(prof8);
    prof8->lpVtbl->Release(prof8);
  }
  prof->lpVtbl->Release(prof);
}

}  // namespace nv::webview_windows::isolation

#endif  // defined(_WIN32)
