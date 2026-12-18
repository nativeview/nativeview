// Shared pixel-verification and self-test runner helpers for standalone C++20 Qt 6 and GTK4
// module showcases. Header-only; zero toolkit dependencies.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <span>
#include <type_traits>
#include <vector>

namespace nv::host::testing {

/// Alpha encoding of extracted `RGBA8` pixels.
enum class Alpha : uint8_t { Straight, Premultiplied };

[[nodiscard]] inline bool has_non_uniform_pixels(std::span<const uint8_t> rgba) noexcept {
  if (rgba.size() < 8u || (rgba.size() % 4u) != 0u) return false;
  const uint8_t r0 = rgba[0], g0 = rgba[1], b0 = rgba[2], a0 = rgba[3];
  for (size_t i = 4u; i < rgba.size(); i += 4u) {
    if (rgba[i] != r0 || rgba[i + 1u] != g0 || rgba[i + 2u] != b0 || rgba[i + 3u] != a0) {
      return true;
    }
  }
  return false;
}

[[nodiscard]] inline size_t count_non_zero_bytes(std::span<const uint8_t> bytes) noexcept {
  size_t count = 0u;
  for (const uint8_t b : bytes) {
    if (b != 0u) ++count;
  }
  return count;
}

[[nodiscard]] inline size_t count_differing_pixels(std::span<const uint8_t> a, std::span<const uint8_t> b) noexcept {
  if (a.size() != b.size() || (a.size() % 4u) != 0u) return 0u;
  size_t diff = 0u;
  for (size_t i = 0u; i < a.size(); i += 4u) {
    if (a[i] != b[i] || a[i + 1u] != b[i + 1u] || a[i + 2u] != b[i + 2u] || a[i + 3u] != b[i + 3u]) {
      ++diff;
    }
  }
  return diff;
}

[[nodiscard]] inline std::array<uint8_t, 3u> sample_rgb(std::span<const uint8_t> rgba, int width, int height, int x,
                                                        int y) noexcept {
  if (width <= 0 || height <= 0 || x < 0 || y < 0 || x >= width || y >= height) return {0u, 0u, 0u};
  const size_t idx = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
  if (idx + 3u >= rgba.size()) return {0u, 0u, 0u};
  return {rgba[idx], rgba[idx + 1u], rgba[idx + 2u]};
}

[[nodiscard]] inline bool verify_non_blank(const char* label, const std::vector<uint8_t>& px, size_t expected_bytes) {
  if (px.empty() || px.size() != expected_bytes || !has_non_uniform_pixels(px)) {
    std::cerr << "FAIL: blank or malformed buffer for " << label << " (bytes=" << px.size()
              << ", expected=" << expected_bytes << ")\n";
    return false;
  }
  return true;
}

[[nodiscard]] inline bool verify_distinct(const char* label, const std::vector<uint8_t>& a,
                                          const std::vector<uint8_t>& b, size_t min_diff_pixels = 12u) {
  if (a.empty() || b.empty() || a.size() != b.size() || !has_non_uniform_pixels(a) || !has_non_uniform_pixels(b)) {
    std::cerr << "FAIL: empty, uniform, or mismatched buffer sizes for " << label << " (a=" << a.size()
              << ", b=" << b.size() << ")\n";
    return false;
  }
  const size_t diff = count_differing_pixels(a, b);
  if (diff < min_diff_pixels) {
    std::cerr << "FAIL: insufficient pixel diff for " << label << " (diff=" << diff
              << ", required>=" << min_diff_pixels << ")\n";
    return false;
  }
  return true;
}

template <class Fn>
[[nodiscard]] inline int run_caught_self_test(Fn&& fn) noexcept {
  try {
    return fn();
  } catch (const std::exception& err) {
    std::cerr << "FAIL: unexpected exception: " << err.what() << "\n";
    return 1;
  } catch (...) {
    std::cerr << "FAIL: unexpected unknown exception\n";
    return 1;
  }
}

/// Runs `self_test` (exceptions reported as `FAIL`) when `argv` holds `--self-test`, else `gui`.
/// `self_test` takes `(int& argc, char** argv)` (toolkits that need an application object) or
/// nothing.
template <class SelfTestFn, class GuiFn>
[[nodiscard]] inline int run_showcase_entry(int& argc, char** argv, SelfTestFn&& self_test, GuiFn&& gui) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_caught_self_test([&]() {
        if constexpr (std::is_invocable_v<SelfTestFn&, int&, char**>) {
          return self_test(argc, argv);
        } else {
          return self_test();
        }
      });
    }
  }
  return gui(argc, argv);
}

}  // namespace nv::host::testing

/// Defines a showcase's `main`: `--self-test` runs `self_test`, anything else `gui`
/// ([`nv::host::testing::run_showcase_entry`]).
#define NV_SHOWCASE_MAIN(self_test, gui)                                                \
  int main(int argc, char** argv) {                                                     \
    return ::nv::host::testing::run_showcase_entry(argc, argv, (self_test), (gui));     \
  }
