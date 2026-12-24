#include "certificates.hpp"

#include <bcrypt.h>
#include <ncrypt.h>

#include <array>
#include <atomic>
#include <cstring>
#include <optional>

#include "text.hpp"

namespace nv::http::windows {
namespace {

constexpr size_t kDigestLen = 32;
constexpr DWORD kEncoding = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;

void free_engine(HCERTCHAINENGINE engine) { CertFreeCertificateChainEngine(engine); }
void free_chain(PCCERT_CHAIN_CONTEXT chain) { CertFreeCertificateChain(chain); }
void free_ncrypt(NCRYPT_HANDLE handle) { NCryptFreeObject(handle); }

using Engine = Owned<HCERTCHAINENGINE, free_engine>;
using Chain = Owned<PCCERT_CHAIN_CONTEXT, free_chain>;
using KeyHandle = Owned<NCRYPT_HANDLE, free_ncrypt>;

/// Builds and checks the path from `leaf` to an anchor of `engine`; null when it is not trusted.
Chain trusted_chain(HCERTCHAINENGINE engine, PCCERT_CONTEXT leaf, const std::wstring& host) {
  char server_auth[] = szOID_PKIX_KP_SERVER_AUTH;
  LPSTR usages[] = {server_auth};
  CERT_CHAIN_PARA para{};
  para.cbSize = sizeof(para);
  para.RequestedUsage.dwType = USAGE_MATCH_TYPE_AND;
  para.RequestedUsage.Usage.cUsageIdentifier = 1;
  para.RequestedUsage.Usage.rgpszUsageIdentifier = usages;
  PCCERT_CHAIN_CONTEXT raw = nullptr;
  // Runs inside a WinHTTP callback, so it must not go to the network for missing certificates.
  if (!CertGetCertificateChain(engine, leaf, nullptr, leaf->hCertStore, &para,
                               CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL, nullptr, &raw)) {
    return {};
  }
  Chain chain(raw);
  std::wstring name = host;
  SSL_EXTRA_CERT_CHAIN_POLICY_PARA ssl{};
  ssl.cbSize = sizeof(ssl);
  ssl.dwAuthType = AUTHTYPE_SERVER;
  ssl.pwszServerName = name.data();
  CERT_CHAIN_POLICY_PARA policy{};
  policy.cbSize = sizeof(policy);
  policy.pvExtraPolicyPara = &ssl;
  CERT_CHAIN_POLICY_STATUS status{};
  status.cbSize = sizeof(status);
  const bool ok = chain.get()->cChain > 0 &&
                  chain.get()->TrustStatus.dwErrorStatus == CERT_TRUST_NO_ERROR &&
                  CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_SSL, chain.get(), &policy, &status) &&
                  status.dwError == 0;
  return ok ? std::move(chain) : Chain();
}

/// An engine that trusts nothing but `authorities`, which need not be self-signed.
Engine exclusive_engine(HCERTSTORE authorities) {
  CERT_CHAIN_ENGINE_CONFIG config{};
  config.cbSize = sizeof(config);
  config.hExclusiveRoot = authorities;
  config.dwExclusiveFlags = CERT_CHAIN_EXCLUSIVE_ENABLE_CA_FLAG;
  HCERTCHAINENGINE engine = nullptr;
  if (!CertCreateCertificateChainEngine(&config, &engine)) return {};
  return Engine(engine);
}

std::optional<std::array<uint8_t, kDigestLen>> key_digest(PCCERT_CONTEXT certificate) {
  std::array<uint8_t, kDigestLen> digest{};
  DWORD len = static_cast<DWORD>(digest.size());
  if (!CryptHashPublicKeyInfo(0, CALG_SHA_256, 0, X509_ASN_ENCODING,
                              &certificate->pCertInfo->SubjectPublicKeyInfo, digest.data(), &len) ||
      len != digest.size()) {
    return std::nullopt;
  }
  return digest;
}

bool has_pinned_key(PCCERT_CHAIN_CONTEXT chain, std::string_view pins) {
  const CERT_SIMPLE_CHAIN* path = chain->rgpChain[0];
  for (DWORD i = 0; i < path->cElement; ++i) {
    const auto digest = key_digest(path->rgpElement[i]->pCertContext);
    if (!digest) continue;
    for (size_t at = 0; at + kDigestLen <= pins.size(); at += kDigestLen) {
      if (std::memcmp(pins.data() + at, digest->data(), kDigestLen) == 0) return true;
    }
  }
  return false;
}

std::wstring unique_key_name() {
  static std::atomic<uint32_t> next{1};
  FILETIME now{};
  GetSystemTimeAsFileTime(&now);
  return L"nativeview-http-" + std::to_wstring(GetCurrentProcessId()) + L"-" +
         std::to_wstring((static_cast<uint64_t>(now.dwHighDateTime) << 32) | now.dwLowDateTime) + L"-" +
         std::to_wstring(next.fetch_add(1));
}

/// Reads where Windows keeps the private key of `certificate`.
std::vector<uint8_t> key_location(PCCERT_CONTEXT certificate) {
  DWORD len = 0;
  if (!CertGetCertificateContextProperty(certificate, CERT_KEY_PROV_INFO_PROP_ID, nullptr, &len)) return {};
  std::vector<uint8_t> out(len);
  if (!CertGetCertificateContextProperty(certificate, CERT_KEY_PROV_INFO_PROP_ID, out.data(), &len)) return {};
  return out;
}

void delete_key(const std::wstring& provider, const std::wstring& name) {
  NCRYPT_PROV_HANDLE storage = 0;
  if (NCryptOpenStorageProvider(&storage, provider.c_str(), 0) != ERROR_SUCCESS) return;
  const KeyHandle owner(storage);
  NCRYPT_KEY_HANDLE key = 0;
  if (NCryptOpenKey(storage, &key, name.c_str(), 0, NCRYPT_SILENT_FLAG) != ERROR_SUCCESS) return;
  // Deleting also frees the handle, unless it fails.
  if (NCryptDeleteKey(key, NCRYPT_SILENT_FLAG) != ERROR_SUCCESS) NCryptFreeObject(key);
}

/// Decodes a SHA-1 thumbprint, as certificate managers show it.
std::vector<uint8_t> thumbprint(const std::wstring& alias) {
  std::vector<uint8_t> out;
  int high = -1;
  for (const wchar_t c : alias) {
    if (c == L' ' || c == L':') continue;
    const int digit = c >= L'0' && c <= L'9'   ? c - L'0'
                      : c >= L'a' && c <= L'f' ? c - L'a' + 10
                      : c >= L'A' && c <= L'F' ? c - L'A' + 10
                                               : -1;
    if (digit < 0) return {};
    if (high < 0) {
      high = digit;
    } else {
      out.push_back(static_cast<uint8_t>(high * 16 + digit));
      high = -1;
    }
  }
  return high < 0 && out.size() == 20 ? out : std::vector<uint8_t>();
}

bool has_name(PCCERT_CONTEXT certificate, DWORD property, const std::wstring& name) {
  DWORD len = 0;
  if (!CertGetCertificateContextProperty(certificate, property, nullptr, &len)) return false;
  std::vector<wchar_t> value(len / sizeof(wchar_t) + 1, L'\0');
  return CertGetCertificateContextProperty(certificate, property, value.data(), &len) && name == value.data();
}

/// Finds the certificate with a usable key that `alias` names by thumbprint, friendly name, or
/// subject common name.
Certificate find_in(HCERTSTORE store, const std::wstring& alias) {
  std::vector<uint8_t> digest = thumbprint(alias);
  CRYPT_HASH_BLOB blob{static_cast<DWORD>(digest.size()), digest.data()};
  PCCERT_CONTEXT found = nullptr;
  while ((found = digest.empty() ? CertEnumCertificatesInStore(store, found)
                                 : CertFindCertificateInStore(store, kEncoding, 0, CERT_FIND_SHA1_HASH, &blob,
                                                              found)) != nullptr) {
    DWORD len = 0;
    if (!CertGetCertificateContextProperty(found, CERT_KEY_PROV_INFO_PROP_ID, nullptr, &len)) continue;
    if (!digest.empty() || has_name(found, CERT_FRIENDLY_NAME_PROP_ID, alias)) return Certificate(found);
    std::array<wchar_t, 256> common_name{};
    CertGetNameStringW(found, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, nullptr, common_name.data(),
                       static_cast<DWORD>(common_name.size()));
    if (alias == common_name.data()) return Certificate(found);
  }
  return {};
}

}  // namespace

Store collect(const NvStrSlice* certificates, size_t len) {
  Store store(CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, CERT_STORE_CREATE_NEW_FLAG, nullptr));
  for (size_t i = 0; store && i < len; ++i) {
    if (!CertAddEncodedCertificateToStore(store.get(), X509_ASN_ENCODING, certificates[i].ptr,
                                          static_cast<DWORD>(certificates[i].len), CERT_STORE_ADD_USE_EXISTING,
                                          nullptr)) {
      return {};
    }
  }
  return store;
}

Verdict verify(PCCERT_CONTEXT leaf, const std::wstring& host, HCERTSTORE authorities, std::string_view pins) {
  Chain chain = trusted_chain(nullptr, leaf, host);
  if (!chain && authorities != nullptr) {
    const Engine engine = exclusive_engine(authorities);
    if (engine) chain = trusted_chain(engine.get(), leaf, host);
  }
  if (!chain) return Verdict::untrusted;
  return pins.empty() || has_pinned_key(chain.get(), pins) ? Verdict::trusted : Verdict::unpinned;
}

Identity::~Identity() {
  for (const StoredKey& key : imported_) delete_key(key.provider, key.name);
}

int32_t Identity::load(const NvHttpIdentity& source) {
  switch (source.kind) {
    case NV_HTTP_IDENTITY_ABSENT:
      return NV_MOD_OK;
    case NV_HTTP_IDENTITY_STORE:
      return find(widen(source.data));
    case NV_HTTP_IDENTITY_PKCS12:
      return import_archive(source.data, widen(source.secret));
    case NV_HTTP_IDENTITY_KEY:
      return import_key(source.data, source.chain, source.chain_len);
    default:
      return NV_MOD_INVALID_ARG;
  }
}

int32_t Identity::find(const std::wstring& alias) {
  for (const DWORD location : {CERT_SYSTEM_STORE_CURRENT_USER, CERT_SYSTEM_STORE_LOCAL_MACHINE}) {
    Store store(CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, 0,
                              location | CERT_STORE_READONLY_FLAG | CERT_STORE_OPEN_EXISTING_FLAG, L"MY"));
    if (!store) continue;
    Certificate found = find_in(store.get(), alias);
    if (!found) continue;
    store_ = std::move(store);
    certificate_ = std::move(found);
    return NV_MOD_OK;
  }
  return NV_MOD_INVALID_ARG;
}

int32_t Identity::import_archive(NvStrSlice archive, const std::wstring& passphrase) {
  CRYPT_DATA_BLOB blob{static_cast<DWORD>(archive.len), const_cast<BYTE*>(archive.ptr)};
  store_ = Store(PFXImportCertStore(&blob, passphrase.c_str(), CRYPT_USER_KEYSET | PKCS12_ALWAYS_CNG_KSP));
  if (!store_) return NV_MOD_INVALID_ARG;
  PCCERT_CONTEXT next = nullptr;
  while ((next = CertEnumCertificatesInStore(store_.get(), next)) != nullptr) {
    const std::vector<uint8_t> location = key_location(next);
    if (location.empty()) continue;
    const auto* info = reinterpret_cast<const CRYPT_KEY_PROV_INFO*>(location.data());
    imported_.push_back({info->pwszProvName, info->pwszContainerName});
    if (!certificate_) certificate_ = Certificate(CertDuplicateCertificateContext(next));
  }
  return certificate_ ? NV_MOD_OK : NV_MOD_INVALID_ARG;
}

int32_t Identity::import_key(NvStrSlice key, const NvStrSlice* chain, size_t chain_len) {
  store_ = collect(chain, chain_len);
  if (!store_ || chain_len == 0) return NV_MOD_INVALID_ARG;
  PCCERT_CONTEXT added = nullptr;
  if (!CertAddEncodedCertificateToStore(store_.get(), X509_ASN_ENCODING, chain[0].ptr,
                                        static_cast<DWORD>(chain[0].len), CERT_STORE_ADD_USE_EXISTING, &added)) {
    return NV_MOD_INVALID_ARG;
  }
  certificate_ = Certificate(added);

  std::wstring provider = MS_KEY_STORAGE_PROVIDER;
  NCRYPT_PROV_HANDLE storage = 0;
  if (NCryptOpenStorageProvider(&storage, provider.c_str(), 0) != ERROR_SUCCESS) return NV_MOD_UNSUPPORTED;
  const KeyHandle storage_owner(storage);
  std::wstring name = unique_key_name();
  NCryptBuffer name_buffer{static_cast<ULONG>((name.size() + 1) * sizeof(wchar_t)), NCRYPTBUFFER_PKCS_KEY_NAME,
                           name.data()};
  NCryptBufferDesc parameters{NCRYPTBUFFER_VERSION, 1, &name_buffer};
  NCRYPT_KEY_HANDLE handle = 0;
  if (NCryptImportKey(storage, 0, NCRYPT_PKCS8_PRIVATE_KEY_BLOB, &parameters, &handle, const_cast<BYTE*>(key.ptr),
                      static_cast<DWORD>(key.len), NCRYPT_SILENT_FLAG) != ERROR_SUCCESS) {
    return NV_MOD_INVALID_ARG;
  }
  const KeyHandle key_owner(handle);
  imported_.push_back({provider, name});

  CRYPT_KEY_PROV_INFO info{};
  info.pwszProvName = provider.data();
  info.pwszContainerName = name.data();
  if (!CertSetCertificateContextProperty(certificate_.get(), CERT_KEY_PROV_INFO_PROP_ID, 0, &info)) {
    return NV_MOD_INVALID_ARG;
  }
  return NV_MOD_OK;
}

}  // namespace nv::http::windows
