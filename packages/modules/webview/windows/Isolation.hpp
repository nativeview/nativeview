// Win32 WebView2 storage/cookie isolation helpers (profile naming, per-partition userDataFolder,
// and ICoreWebView2Environment10 / ICoreWebView2ControllerOptions wiring).
#pragma once

#if defined(_WIN32)

#include "Internal.hpp"

#include <nv/host/xxh64.h>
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
  static constexpr char kHex[] = "0123456789abcdef";
  const uint64_t hash =
      nv_xxh64(reinterpret_cast<const uint8_t*>(partition.data()), partition.size(), 0u);
  std::string out = "nv_part_";
  const size_t prefix_len = partition.size() < 39u ? partition.size() : 39u;
  out.reserve(8u + prefix_len + 1u + 16u);
  for (size_t i = 0u; i < prefix_len; ++i) {
    out.push_back(static_cast<char>(wv::ascii_lower(static_cast<unsigned char>(partition[i]))));
  }
  out.push_back('_');
  for (int shift = 60; shift >= 0; shift -= 4) {
    out.push_back(kHex[(hash >> static_cast<unsigned>(shift)) & 0xFu]);
  }
  return out;
}

[[nodiscard]] inline std::string format_ephemeral_profile_name(uint32_t session_id) {
  static std::atomic<uint64_t> g_ephemeral_seq{1u};
  const uint64_t seq = g_ephemeral_seq.fetch_add(1u, std::memory_order_relaxed);
  return "nv_eph_" + std::to_string(::GetCurrentProcessId()) + "_" + std::to_string(session_id) +
         "_" + std::to_string(seq);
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
  (void)::CreateDirectoryW(parent.c_str(), nullptr);
  (void)::CreateDirectoryW(leaf.c_str(), nullptr);
  if (partition_folder.has_value() && !partition_folder->empty()) {
    const std::wstring parts = leaf + L"\\partitions";
    (void)::CreateDirectoryW(parts.c_str(), nullptr);
    const std::wstring part_dir = parts + L"\\" + utf8_to_wide(*partition_folder);
    (void)::CreateDirectoryW(part_dir.c_str(), nullptr);
    return part_dir;
  }
  return leaf;
}

[[nodiscard]] inline HRESULT create_controller_with_isolation(
    abi::ICoreWebView2Environment* env, HWND target, bool ephemeral,
    const std::optional<std::string>& data_partition, uint32_t session_id, void* handler) {
  if (!ephemeral && !data_partition.has_value()) {
    return env->lpVtbl->CreateCoreWebView2Controller(env, target, handler);
  }
  abi::ICoreWebView2Environment10* env10 = nullptr;
  const HRESULT qhr = env->lpVtbl->QueryInterface(env, abi::kIidEnvironment10,
                                                  reinterpret_cast<void**>(&env10));
  if (SUCCEEDED(qhr) && env10 != nullptr) {
    abi::ICoreWebView2ControllerOptions* opts = nullptr;
    const HRESULT ohr = env10->lpVtbl->CreateCoreWebView2ControllerOptions(env10, &opts);
    if (SUCCEEDED(ohr) && opts != nullptr) {
      if (ephemeral) {
        (void)opts->lpVtbl->put_IsInPrivateModeEnabled(opts, TRUE);
        const std::wstring wprof = utf8_to_wide(format_ephemeral_profile_name(session_id));
        (void)opts->lpVtbl->put_ProfileName(opts, wprof.c_str());
      } else if (data_partition.has_value()) {
        const std::wstring wprof = utf8_to_wide(format_partition_profile_name(*data_partition));
        (void)opts->lpVtbl->put_ProfileName(opts, wprof.c_str());
      }
      const HRESULT chr =
          env10->lpVtbl->CreateCoreWebView2ControllerWithOptions(env10, target, opts, handler);
      opts->lpVtbl->Release(opts);
      env10->lpVtbl->base.Release(reinterpret_cast<abi::ICoreWebView2Environment*>(env10));
      return chr;
    }
    env10->lpVtbl->base.Release(reinterpret_cast<abi::ICoreWebView2Environment*>(env10));
  }
  if (ephemeral) {
    // Never silently fall back to the persistent default profile when ephemeral was requested.
    return E_NOINTERFACE;
  }
  return env->lpVtbl->CreateCoreWebView2Controller(env, target, handler);
}

}  // namespace nv::webview_windows::isolation

#endif  // defined(_WIN32)
