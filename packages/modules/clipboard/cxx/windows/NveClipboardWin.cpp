#include "NveClipboardWin.hpp"

#include <nve/host/utf16.hpp>

#include <cstring>

#if defined(_WIN32)
#include <windows.h>
#endif

namespace nve::clipboard_win {

std::vector<char16_t> encode_cf_unicodetext(std::string_view utf8) {
  if (utf8.find('\0') != std::string_view::npos) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "clipboard text must not contain NUL bytes");
  }
  const std::optional<std::u16string> wide = nve::host::utf8_to_utf16(utf8);
  if (!wide.has_value()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "clipboard text is not valid UTF-8");
  }
  std::vector<char16_t> out;
  out.reserve(wide->size() + 1u);
  out.insert(out.end(), wide->begin(), wide->end());
  out.push_back(u'\0');
  return out;
}

std::string decode_cf_unicodetext(std::span<const char16_t> wide) {
  size_t len = 0u;
  while (len < wide.size() && wide[len] != u'\0') ++len;
  const std::optional<std::string> utf8 =
      nve::host::utf16_to_utf8(std::u16string_view(wide.data(), len));
  if (!utf8.has_value()) {
    throw nve::host::DirectError(NVE_MOD_CODEC, "Win32 CF_UNICODETEXT contained unpaired surrogate");
  }
  return *utf8;
}

#if defined(_WIN32)

namespace {

constexpr int kClipboardOpenAttempts = 10;
constexpr DWORD kClipboardRetryDelayMs = 5u;

class ClipboardGuard final {
 public:
  explicit ClipboardGuard(HWND owner) noexcept {
    for (int i = 0; i < kClipboardOpenAttempts; ++i) {
      if (::OpenClipboard(owner) != FALSE) {
        open_ = true;
        return;
      }
      ::Sleep(kClipboardRetryDelayMs);
    }
  }
  ~ClipboardGuard() noexcept {
    if (open_) ::CloseClipboard();
  }
  ClipboardGuard(const ClipboardGuard&) = delete;
  ClipboardGuard& operator=(const ClipboardGuard&) = delete;
  [[nodiscard]] bool ok() const noexcept { return open_; }

 private:
  bool open_ = false;
};

class GlobalLockGuard final {
 public:
  explicit GlobalLockGuard(HGLOBAL handle) noexcept : handle_(handle) {
    if (handle_ != nullptr) ptr_ = ::GlobalLock(handle_);
  }
  ~GlobalLockGuard() noexcept {
    if (ptr_ != nullptr && handle_ != nullptr) ::GlobalUnlock(handle_);
  }
  GlobalLockGuard(const GlobalLockGuard&) = delete;
  GlobalLockGuard& operator=(const GlobalLockGuard&) = delete;
  [[nodiscard]] void* ptr() const noexcept { return ptr_; }

 private:
  HGLOBAL handle_ = nullptr;
  void* ptr_ = nullptr;
};

class GlobalAllocGuard final {
 public:
  explicit GlobalAllocGuard(size_t bytes) noexcept : handle_(::GlobalAlloc(GMEM_MOVEABLE, bytes)) {}
  ~GlobalAllocGuard() noexcept {
    if (handle_ != nullptr) ::GlobalFree(handle_);
  }
  GlobalAllocGuard(const GlobalAllocGuard&) = delete;
  GlobalAllocGuard& operator=(const GlobalAllocGuard&) = delete;
  [[nodiscard]] HGLOBAL get() const noexcept { return handle_; }
  HGLOBAL release() noexcept {
    HGLOBAL h = handle_;
    handle_ = nullptr;
    return h;
  }

 private:
  HGLOBAL handle_ = nullptr;
};

}  // namespace

std::optional<std::string> WinClipboardHost::readText(NveSurfaceToken /*surface*/) {
  if (::IsClipboardFormatAvailable(CF_UNICODETEXT) == FALSE) {
    return std::nullopt;
  }
  ClipboardGuard guard(static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire)));
  if (!guard.ok()) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 OpenClipboard failed after retries");
  }
  HANDLE handle = ::GetClipboardData(CF_UNICODETEXT);
  if (handle == nullptr) return std::nullopt;
  const SIZE_T byte_size = ::GlobalSize(handle);
  if (byte_size < sizeof(char16_t)) return std::nullopt;
  GlobalLockGuard lock(static_cast<HGLOBAL>(handle));
  if (lock.ptr() == nullptr) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 GlobalLock failed on CF_UNICODETEXT");
  }
  const auto* wide = static_cast<const char16_t*>(lock.ptr());
  const size_t code_units = static_cast<size_t>(byte_size / sizeof(char16_t));
  return decode_cf_unicodetext(std::span<const char16_t>(wide, code_units));
}

void WinClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  const std::vector<char16_t> wide = encode_cf_unicodetext(text);
  const size_t bytes = wide.size() * sizeof(char16_t);
  ClipboardGuard guard(static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire)));
  if (!guard.ok()) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 OpenClipboard failed after retries");
  }
  if (::EmptyClipboard() == FALSE) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 EmptyClipboard failed");
  }
  GlobalAllocGuard mem(bytes);
  if (mem.get() == nullptr) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 GlobalAlloc failed");
  }
  {
    GlobalLockGuard lock(mem.get());
    if (lock.ptr() == nullptr) {
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 GlobalLock failed");
    }
    std::memcpy(lock.ptr(), wide.data(), bytes);
  }
  if (::SetClipboardData(CF_UNICODETEXT, mem.get()) == nullptr) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 SetClipboardData failed");
  }
  (void)mem.release();  // OS owns HGLOBAL after successful SetClipboardData
}

bool WinClipboardHost::hasText(NveSurfaceToken /*surface*/) {
  if (::IsClipboardFormatAvailable(CF_UNICODETEXT) == FALSE) {
    return false;
  }
  ClipboardGuard guard(static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire)));
  if (!guard.ok()) return true;  // format advertised even under transient contention
  HANDLE handle = ::GetClipboardData(CF_UNICODETEXT);
  if (handle == nullptr) return false;
  const SIZE_T byte_size = ::GlobalSize(handle);
  if (byte_size < sizeof(char16_t)) return false;
  GlobalLockGuard lock(static_cast<HGLOBAL>(handle));
  if (lock.ptr() == nullptr) return false;
  const auto* wide = static_cast<const char16_t*>(lock.ptr());
  return wide[0] != u'\0';
}

void WinClipboardHost::clear(NveSurfaceToken /*surface*/) {
  ClipboardGuard guard(static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire)));
  if (!guard.ok()) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 OpenClipboard failed after retries");
  }
  if (::EmptyClipboard() == FALSE) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 EmptyClipboard failed");
  }
}

void WinClipboardHost::readTextAsync(
    NveSurfaceToken surface,
    uint64_t /*request_id*/,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  try {
    on_done(NVE_MOD_OK, readText(surface));
  } catch (const nve::host::DirectError& e) {
    on_done(e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NVE_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

#else

std::optional<std::string> WinClipboardHost::readText(NveSurfaceToken /*surface*/) {
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 clipboard requires Windows");
}

void WinClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  (void)encode_cf_unicodetext(text);  // still validate UTF-8 portably
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 clipboard requires Windows");
}

bool WinClipboardHost::hasText(NveSurfaceToken /*surface*/) {
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 clipboard requires Windows");
}

void WinClipboardHost::clear(NveSurfaceToken /*surface*/) {
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 clipboard requires Windows");
}

void WinClipboardHost::readTextAsync(
    NveSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  on_done(NVE_MOD_UNSUPPORTED, std::nullopt);
}

#endif

}  // namespace nve::clipboard_win
