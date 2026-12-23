// NV host runtime: zero-copy byte view (`nv::host::ByteView`) accepted by every generated C++
// `HybridType::Bytes` parameter and `WireWriter::put_bytes`. Trivially copyable (two registers by
// value), accepting both raw byte containers (`std::span`, `std::vector`, `std::array`, C arrays)
// and UTF-8 strings (`std::string_view`, `std::string`, string literals / `const char*`) with
// zero copies and zero allocations.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <span>
#include <string>
#include <string_view>
#include <type_traits>
#include <vector>

namespace nv::host {

class ByteView {
 public:
  constexpr ByteView() noexcept = default;
  constexpr ByteView(const uint8_t* ptr, size_t len) noexcept : ptr_(len ? ptr : nullptr), len_(len) {}
  template <size_t N>
  constexpr ByteView(std::span<const uint8_t, N> s) noexcept : ptr_(s.empty() ? nullptr : s.data()), len_(s.size()) {}
  template <size_t N>
  constexpr ByteView(std::span<uint8_t, N> s) noexcept : ptr_(s.empty() ? nullptr : s.data()), len_(s.size()) {}
  template <size_t N>
  constexpr ByteView(const std::array<uint8_t, N>& a) noexcept : ptr_(N ? a.data() : nullptr), len_(N) {}
  template <size_t N>
  constexpr ByteView(const uint8_t (&a)[N]) noexcept : ptr_(N ? a : nullptr), len_(N) {}
  ByteView(const std::vector<uint8_t>& v) noexcept : ptr_(v.empty() ? nullptr : v.data()), len_(v.size()) {}

  // Zero-copy views of UTF-8 strings. C++20 disallows `reinterpret_cast` during constant
  // evaluation, so these constructors are `inline noexcept`; `std::char_traits<char>::length`
  // still folds string-literal lengths at compile time.
  ByteView(std::string_view s) noexcept
      : ptr_(s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data())), len_(s.size()) {}
  ByteView(const std::string& s) noexcept
      : ptr_(s.empty() ? nullptr : reinterpret_cast<const uint8_t*>(s.data())), len_(s.size()) {}
  ByteView(const char* s) noexcept : ptr_(nullptr), len_(s != nullptr ? std::char_traits<char>::length(s) : 0u) {
    if (len_ != 0u) ptr_ = reinterpret_cast<const uint8_t*>(s);
  }
  ByteView(std::nullptr_t) = delete;
  // A mutable `char` buffer need not be NUL-terminated: pass `std::string_view(buf, len)`.
  template <size_t N>
  ByteView(char (&)[N]) = delete;

  [[nodiscard]] constexpr const uint8_t* data() const noexcept { return ptr_; }
  [[nodiscard]] constexpr size_t size() const noexcept { return len_; }
  [[nodiscard]] constexpr size_t size_bytes() const noexcept { return len_; }
  [[nodiscard]] constexpr bool empty() const noexcept { return len_ == 0u; }
  [[nodiscard]] constexpr const uint8_t* begin() const noexcept { return ptr_; }
  [[nodiscard]] constexpr const uint8_t* end() const noexcept { return ptr_ != nullptr ? ptr_ + len_ : nullptr; }
  [[nodiscard]] constexpr uint8_t operator[](size_t i) const noexcept { return ptr_[i]; }

  [[nodiscard]] constexpr ByteView subspan(size_t offset, size_t count = std::dynamic_extent) const noexcept {
    if (offset >= len_) return {};
    const size_t avail = len_ - offset;
    const size_t n = count < avail ? count : avail;
    return n != 0u ? ByteView(ptr_ + offset, n) : ByteView{};
  }

  [[nodiscard]] constexpr std::span<const uint8_t> as_span() const noexcept {
    return len_ != 0u ? std::span<const uint8_t>(ptr_, len_) : std::span<const uint8_t>{};
  }

  constexpr operator std::span<const uint8_t>() const noexcept { return as_span(); }

 private:
  const uint8_t* ptr_ = nullptr;
  size_t len_ = 0u;
};

static_assert(std::is_trivially_copyable_v<ByteView>);
static_assert(sizeof(ByteView) == 2u * sizeof(void*));

}  // namespace nv::host
