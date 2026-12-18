// NV host runtime: value-semantic indirect pointer (`nv::host::Box<T>`) for recursive
// `#[nv_hybrid_tagged_enum]` variants (EXT-5). Supports incomplete `T` and zero-allocation
// default construction.
#pragma once

#include <memory>
#include <utility>

namespace nv::host {

template <typename T>
class Box final {
 public:
  Box() noexcept = default;
  explicit Box(T value) : ptr_(std::make_unique<T>(std::move(value))) {}

  Box(const Box& other)
      : ptr_(other.ptr_ ? std::make_unique<T>(*other.ptr_) : nullptr) {}

  Box& operator=(const Box& other) {
    if (this != &other) {
      ptr_ = other.ptr_ ? std::make_unique<T>(*other.ptr_) : nullptr;
    }
    return *this;
  }

  Box(Box&&) noexcept = default;
  Box& operator=(Box&&) noexcept = default;
  ~Box() = default;

  [[nodiscard]] bool has_value() const noexcept { return ptr_ != nullptr; }
  [[nodiscard]] explicit operator bool() const noexcept { return ptr_ != nullptr; }

  [[nodiscard]] T& operator*() noexcept { return *ptr_; }
  [[nodiscard]] const T& operator*() const noexcept { return *ptr_; }
  [[nodiscard]] T* operator->() noexcept { return ptr_.get(); }
  [[nodiscard]] const T* operator->() const noexcept { return ptr_.get(); }
  [[nodiscard]] T* get() noexcept { return ptr_.get(); }
  [[nodiscard]] const T* get() const noexcept { return ptr_.get(); }

  void reset() noexcept { ptr_.reset(); }
  void emplace(T value) { ptr_ = std::make_unique<T>(std::move(value)); }

  template <typename... Args>
  [[nodiscard]] static Box make(Args&&... args) {
    Box b;
    b.ptr_ = std::make_unique<T>(std::forward<Args>(args)...);
    return b;
  }

  [[nodiscard]] bool operator==(const Box& other) const {
    if (ptr_ == other.ptr_) return true;
    if (!ptr_ || !other.ptr_) return false;
    return *ptr_ == *other.ptr_;
  }

 private:
  std::unique_ptr<T> ptr_;
};

}  // namespace nv::host
