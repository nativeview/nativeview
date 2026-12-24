// Private keys of client certificates in the user's key storage.
//
// Schannel cannot use keys that exist only in memory. A stored key carries the process it belongs to
// in its name, so that a later run can delete what a crashed one left behind.
#pragma once

#include <windows.h>

#include <ncrypt.h>
#include <wincrypt.h>

#include <nv/http/nv_transport_abi.generated.h>

#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace nv::http::windows {

/// A key of this process, deleted with this object.
class StoredKey {
 public:
  StoredKey() = default;
  StoredKey(StoredKey&& other) noexcept : name_(std::exchange(other.name_, {})) {}
  StoredKey& operator=(StoredKey&& other) noexcept {
    std::swap(name_, other.name_);
    return *this;
  }
  ~StoredKey();

  /// Stores a PKCS#8 key, which `passphrase` decrypts unless it is null. Returns an `NvModStatus`.
  int32_t store(const uint8_t* pkcs8, size_t len, const std::wstring* passphrase);
  /// Points `certificate` to this key.
  bool attach_to(PCCERT_CONTEXT certificate) const;

 private:
  std::wstring name_;
};

/// Copies a key that exists only in memory into `out`. Returns an `NvModStatus`.
int32_t store_copy(NCRYPT_KEY_HANDLE key, StoredKey& out);

/// Deletes the keys that ended processes of this user left on this computer. Does so once.
void sweep_keys();

/// The process a key belongs to, taken from its name.
struct KeyOwner {
  DWORD process = 0;
  /// Creation time, which tells a process from a later one with the same identifier.
  uint64_t created = 0;
};

/// Reads a name made for `computer`; empty for any other name.
std::optional<KeyOwner> key_owner(std::wstring_view name, std::wstring_view computer);
std::wstring key_name(std::wstring_view computer, KeyOwner owner, uint32_t number);
/// Whether the process is known to have ended.
bool has_ended(KeyOwner owner);

}  // namespace nv::http::windows
