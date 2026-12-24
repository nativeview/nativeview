// Conversions between the UTF-8 of the transport ABI and the UTF-16 of Windows.
#pragma once

#include <windows.h>

#include <nv/http/nv_transport_abi.generated.h>

#include <string>
#include <string_view>

namespace nv::http::windows {

inline std::string_view view(NvStrSlice text) {
  return text.len == 0 ? std::string_view()
                       : std::string_view(reinterpret_cast<const char*>(text.ptr), text.len);
}

inline std::wstring widen(NvStrSlice text) {
  if (text.len == 0 || text.len > 0x7FFFFFFF) return {};
  const auto* bytes = reinterpret_cast<const char*>(text.ptr);
  const int len = static_cast<int>(text.len);
  std::wstring out(static_cast<size_t>(MultiByteToWideChar(CP_UTF8, 0, bytes, len, nullptr, 0)), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, bytes, len, out.data(), static_cast<int>(out.size()));
  return out;
}

inline std::string narrow(std::wstring_view text) {
  if (text.empty() || text.size() > 0x7FFFFFFF) return {};
  const int len = static_cast<int>(text.size());
  const int size = WideCharToMultiByte(CP_UTF8, 0, text.data(), len, nullptr, 0, nullptr, nullptr);
  std::string out(static_cast<size_t>(size), '\0');
  WideCharToMultiByte(CP_UTF8, 0, text.data(), len, out.data(), size, nullptr, nullptr);
  return out;
}

}  // namespace nv::http::windows
