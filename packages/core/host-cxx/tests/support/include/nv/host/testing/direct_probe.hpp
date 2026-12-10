// Self-test probe for Direct-FFI host methods: runs a call and checks it fails with one
// `NvModStatus` (`nv::host::DirectError`). Header-only, for module showcases and host tests.
#pragma once

#include <nv/host/direct_hybrid.hpp>

#include <cstdint>
#include <exception>
#include <string>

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

}  // namespace nv::host::testing
