// NV host runtime: C++20/C++23 `Expected<T, E>`, `Unexpected<E>`, and `BadExpectedAccess<E>`
// (aliases `std::expected` / `std::unexpected` / `std::bad_expected_access` on C++23 and provides
// an exception-compatible drop-in on C++20 so `.value()` throws the same exception hierarchy).
#pragma once

#include <exception>
#include <optional>
#include <utility>
#include <variant>

#if defined(__cpp_lib_expected) && __cpp_lib_expected >= 202202L
#include <expected>
#endif

namespace nv::host {

#if defined(__cpp_lib_expected) && __cpp_lib_expected >= 202202L
template <typename T, typename E>
using Expected = std::expected<T, E>;

template <typename E>
using Unexpected = std::unexpected<E>;

template <typename E>
using BadExpectedAccess = std::bad_expected_access<E>;
#else
/// Standard-compatible C++20 `std::bad_expected_access<E>` drop-in (aliases `std::bad_expected_access` on C++23).
template <typename E>
class BadExpectedAccess : public std::exception {
 public:
  explicit BadExpectedAccess(const E& err) : err_(err) {}
  explicit BadExpectedAccess(E&& err) : err_(std::move(err)) {}

  [[nodiscard]] const E& error() const& noexcept { return err_; }
  [[nodiscard]] E& error() & noexcept { return err_; }
  [[nodiscard]] const E&& error() const&& noexcept { return std::move(err_); }
  [[nodiscard]] E&& error() && noexcept { return std::move(err_); }
  [[nodiscard]] const char* what() const noexcept override { return "bad expected access"; }

 private:
  E err_;
};

/// Standard-compatible C++20 `std::unexpected` drop-in (aliases `std::unexpected` on C++23).
template <typename E>
class Unexpected {
 public:
  constexpr explicit Unexpected(const E& err) : err_(err) {}
  constexpr explicit Unexpected(E&& err) : err_(std::move(err)) {}

  [[nodiscard]] constexpr const E& error() const& noexcept { return err_; }
  [[nodiscard]] constexpr E& error() & noexcept { return err_; }
  [[nodiscard]] constexpr E&& error() && noexcept { return std::move(err_); }

 private:
  E err_;
};

/// Standard-compatible C++20 `std::expected<T, E>` drop-in (aliases `std::expected` on C++23).
template <typename T, typename E>
class Expected {
 public:
  constexpr Expected(const T& val) : storage_(std::in_place_index<0>, val) {}
  constexpr Expected(T&& val) : storage_(std::in_place_index<0>, std::move(val)) {}
  constexpr Expected(const Unexpected<E>& unexp) : storage_(std::in_place_index<1>, unexp.error()) {}
  constexpr Expected(Unexpected<E>&& unexp)
      : storage_(std::in_place_index<1>, std::move(unexp).error()) {}

  [[nodiscard]] constexpr bool has_value() const noexcept { return storage_.index() == 0u; }
  [[nodiscard]] constexpr explicit operator bool() const noexcept { return has_value(); }

  [[nodiscard]] constexpr T& value() & {
    if (!has_value()) throw BadExpectedAccess<E>(*std::get_if<1>(&storage_));
    return *std::get_if<0>(&storage_);
  }
  [[nodiscard]] constexpr const T& value() const& {
    if (!has_value()) throw BadExpectedAccess<E>(*std::get_if<1>(&storage_));
    return *std::get_if<0>(&storage_);
  }
  [[nodiscard]] constexpr T&& value() && {
    if (!has_value()) throw BadExpectedAccess<E>(std::move(*std::get_if<1>(&storage_)));
    return std::move(*std::get_if<0>(&storage_));
  }

  [[nodiscard]] constexpr T& operator*() & noexcept { return *std::get_if<0>(&storage_); }
  [[nodiscard]] constexpr const T& operator*() const& noexcept { return *std::get_if<0>(&storage_); }
  [[nodiscard]] constexpr T&& operator*() && noexcept { return std::move(*std::get_if<0>(&storage_)); }
  [[nodiscard]] constexpr T* operator->() noexcept { return std::get_if<0>(&storage_); }
  [[nodiscard]] constexpr const T* operator->() const noexcept { return std::get_if<0>(&storage_); }

  [[nodiscard]] constexpr E& error() & noexcept { return *std::get_if<1>(&storage_); }
  [[nodiscard]] constexpr const E& error() const& noexcept { return *std::get_if<1>(&storage_); }
  [[nodiscard]] constexpr E&& error() && noexcept { return std::move(*std::get_if<1>(&storage_)); }

  template <typename U>
  [[nodiscard]] constexpr T value_or(U&& fallback) const& {
    return has_value() ? **this : static_cast<T>(std::forward<U>(fallback));
  }

 private:
  std::variant<T, E> storage_;
};

/// Specialization of `Expected<void, E>`.
template <typename E>
class Expected<void, E> {
 public:
  constexpr Expected() noexcept : err_(std::nullopt) {}
  constexpr Expected(const Unexpected<E>& unexp) : err_(unexp.error()) {}
  constexpr Expected(Unexpected<E>&& unexp) : err_(std::move(unexp).error()) {}

  [[nodiscard]] constexpr bool has_value() const noexcept { return !err_.has_value(); }
  [[nodiscard]] constexpr explicit operator bool() const noexcept { return has_value(); }

  constexpr void value() const {
    if (err_.has_value()) throw BadExpectedAccess<E>(*err_);
  }
  [[nodiscard]] constexpr E& error() & noexcept { return *err_; }
  [[nodiscard]] constexpr const E& error() const& noexcept { return *err_; }
  [[nodiscard]] constexpr E&& error() && noexcept { return std::move(*err_); }

 private:
  std::optional<E> err_;
};
#endif

}  // namespace nv::host
