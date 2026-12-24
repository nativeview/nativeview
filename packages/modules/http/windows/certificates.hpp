// Server certificate checks beyond those of WinHTTP, and client certificates.
#pragma once

#include <windows.h>

#include <wincrypt.h>

#include <nv/http/nv_transport_abi.generated.h>

#include <string>
#include <string_view>

#include "handle.hpp"
#include "keys.hpp"

namespace nv::http::windows {

inline void close_store(HCERTSTORE store) { CertCloseStore(store, 0); }
inline void free_certificate(PCCERT_CONTEXT certificate) { CertFreeCertificateContext(certificate); }

using Store = Owned<HCERTSTORE, close_store>;
using Certificate = Owned<PCCERT_CONTEXT, free_certificate>;

/// A client certificate and, if it was imported, its key.
class Identity {
 public:
  /// Returns an `NvModStatus`.
  int32_t load(const NvHttpIdentity& source);
  PCCERT_CONTEXT certificate() const { return certificate_.get(); }

 private:
  int32_t find(const std::wstring& alias);
  int32_t import_archive(NvStrSlice archive, NvStrSlice secret);
  int32_t import_key(NvStrSlice key, const NvStrSlice* chain, size_t chain_len);

  StoredKey key_;
  Store store_;
  // Belongs to the store.
  Certificate certificate_;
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
