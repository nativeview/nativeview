// Server certificate checks beyond those of WinHTTP, and client certificates.
#pragma once

#include <windows.h>

#include <wincrypt.h>

#include <nv/http/nv_transport_abi.generated.h>

#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::http::windows {

/// Owns a Windows handle that `Close` releases.
template <typename T, auto Close>
class Owned {
 public:
  Owned() = default;
  explicit Owned(T handle) : handle_(handle) {}
  Owned(Owned&& other) noexcept : handle_(std::exchange(other.handle_, T{})) {}
  Owned& operator=(Owned&& other) noexcept {
    std::swap(handle_, other.handle_);
    return *this;
  }
  ~Owned() {
    if (handle_ != T{}) Close(handle_);
  }
  T get() const { return handle_; }
  explicit operator bool() const { return handle_ != T{}; }

 private:
  T handle_{};
};

inline void close_store(HCERTSTORE store) { CertCloseStore(store, 0); }
inline void free_certificate(PCCERT_CONTEXT certificate) { CertFreeCertificateContext(certificate); }

using Store = Owned<HCERTSTORE, close_store>;
using Certificate = Owned<PCCERT_CONTEXT, free_certificate>;

/// A client certificate. Schannel cannot use keys that exist only in memory, so imported keys are
/// stored in the user's profile and deleted again with this object.
class Identity {
 public:
  Identity() = default;
  Identity(Identity&& other) noexcept = default;
  Identity& operator=(Identity&& other) noexcept {
    std::swap(store_, other.store_);
    std::swap(certificate_, other.certificate_);
    std::swap(imported_, other.imported_);
    return *this;
  }
  ~Identity();

  /// Returns an `NvModStatus`.
  int32_t load(const NvHttpIdentity& source);
  PCCERT_CONTEXT certificate() const { return certificate_.get(); }

 private:
  int32_t find(const std::wstring& alias);
  int32_t import_archive(NvStrSlice archive, const std::wstring& passphrase);
  int32_t import_key(NvStrSlice key, const NvStrSlice* chain, size_t chain_len);

  struct StoredKey {
    std::wstring provider;
    std::wstring name;
  };

  // Destroyed before the store that holds it.
  Store store_;
  Certificate certificate_;
  std::vector<StoredKey> imported_;
};

/// Puts DER certificates into a store of their own; empty when one of them is malformed.
Store collect(const NvStrSlice* certificates, size_t len);

enum class Verdict { trusted, untrusted, unpinned };

/// Verifies `leaf`, received with its intermediates in `leaf->hCertStore`, for `host`. `authorities`
/// may be null; certificates in it are trusted like the system's. When there are `pins` (32 bytes
/// each), a certificate on the verified path must have one of these keys.
Verdict verify(PCCERT_CONTEXT leaf, const std::wstring& host, HCERTSTORE authorities,
               std::string_view pins);

}  // namespace nv::http::windows
