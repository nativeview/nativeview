// Self-test probe for Direct-FFI host methods: runs a call and checks it fails with one
// `NvModStatus` (`nv::host::DirectError`). Header-only, for module showcases and host tests.
#pragma once

#include <nv/host/direct_hybrid.hpp>

#include <cstdint>
#include <exception>
#include <iostream>
#include <string>
#include <utility>
#include <vector>

namespace nv::host::testing {

/// True when `fn()` throws `DirectError` with `expected_code`; otherwise writes what happened
/// instead (another code, another exception, or success) to `detail` (when non-null).
template <class Fn>
[[nodiscard]] bool expect_direct_error(int32_t expected_code, Fn&& fn, const char* label,
                                       std::string* detail) {
  try {
    fn();
  } catch (const nv::host::DirectError& err) {
    if (err.code() == expected_code) return true;
    if (detail != nullptr) {
      *detail = std::string(label) + " threw code=" + std::to_string(err.code()) +
                ", expected=" + std::to_string(expected_code);
    }
    return false;
  } catch (const std::exception& err) {
    if (detail != nullptr) *detail = std::string(label) + " threw: " + err.what();
    return false;
  }
  if (detail != nullptr) *detail = std::string(label) + " succeeded unexpectedly";
  return false;
}

/// [`expect_direct_error`] that reports a mismatch as `FAIL: probe <detail>` on stderr.
template <class Fn>
[[nodiscard]] bool check_direct_error(int32_t expected_code, Fn&& fn, const char* label) {
  std::string detail;
  if (expect_direct_error(expected_code, std::forward<Fn>(fn), label, &detail)) return true;
  std::cerr << "FAIL: probe " << detail << "\n";
  return false;
}

/// Records one Direct-FFI wire completion (`wire_to_direct_*` callbacks): pass `&WireCapture::done`
/// with a `WireCapture*` context.
struct WireCapture {
  bool finished = false;
  uint64_t req_id = 0u;
  int32_t status = -999;
  std::vector<uint8_t> bytes;

  static void done(void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
    auto* cap = static_cast<WireCapture*>(ctx);
    if (cap == nullptr) return;
    cap->finished = true;
    cap->req_id = req_id;
    cap->status = status;
    cap->bytes.clear();
    try {
      if (ptr != nullptr && len > 0u) cap->bytes.assign(ptr, ptr + len);
    } catch (...) {
      cap->status = NV_MOD_INTERNAL_ERROR;
      cap->bytes.clear();
    }
  }
};

}  // namespace nv::host::testing
