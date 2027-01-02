#include "keys.hpp"

#include <bcrypt.h>

#include <array>
#include <atomic>
#include <cwchar>
#include <mutex>
#include <vector>

#include "handle.hpp"

namespace nv::http::windows {
namespace {

constexpr std::wstring_view kPrefix = L"nativeview-http-";

void free_ncrypt(NCRYPT_HANDLE handle) { NCryptFreeObject(handle); }
void free_buffer(void* buffer) { NCryptFreeBuffer(buffer); }

using Handle = Owned<NCRYPT_HANDLE, free_ncrypt>;

Handle open_storage() {
  NCRYPT_PROV_HANDLE storage = 0;
  return NCryptOpenStorageProvider(&storage, MS_KEY_STORAGE_PROVIDER, 0) == ERROR_SUCCESS ? Handle(storage)
                                                                                         : Handle();
}

uint64_t created_at(HANDLE process) {
  FILETIME created{};
  FILETIME unused{};
  if (!GetProcessTimes(process, &created, &unused, &unused, &unused)) return 0;
  return (static_cast<uint64_t>(created.dwHighDateTime) << 32) | created.dwLowDateTime;
}

/// Roaming profiles carry keys between computers, whose processes have nothing to do with each other.
const std::wstring& this_computer() {
  static const std::wstring name = [] {
    std::array<wchar_t, MAX_COMPUTERNAME_LENGTH + 1> buffer{};
    DWORD len = static_cast<DWORD>(buffer.size());
    return GetComputerNameW(buffer.data(), &len) ? std::wstring(buffer.data(), len) : std::wstring();
  }();
  return name;
}

void delete_key(NCRYPT_PROV_HANDLE storage, const wchar_t* name) {
  NCRYPT_KEY_HANDLE key = 0;
  if (NCryptOpenKey(storage, &key, name, 0, NCRYPT_SILENT_FLAG) != ERROR_SUCCESS) return;
  // Deleting also frees the handle, unless it fails.
  if (NCryptDeleteKey(key, NCRYPT_SILENT_FLAG) != ERROR_SUCCESS) NCryptFreeObject(key);
}

/// Reads the hexadecimal number at the end of `text` and removes it with the dash before it.
bool take_number(std::wstring_view& text, uint64_t& out) {
  const size_t dash = text.rfind(L'-');
  if (dash == std::wstring_view::npos) return false;
  const std::wstring_view digits = text.substr(dash + 1);
  if (digits.empty() || digits.size() > 16) return false;
  out = 0;
  for (const wchar_t c : digits) {
    const int digit = c >= L'0' && c <= L'9' ? c - L'0' : c >= L'a' && c <= L'f' ? c - L'a' + 10 : -1;
    if (digit < 0) return false;
    out = out * 16 + static_cast<uint64_t>(digit);
  }
  text.remove_suffix(digits.size() + 1);
  return true;
}

std::wstring hex(uint64_t value) {
  std::array<wchar_t, 17> buffer{};
  const int len = std::swprintf(buffer.data(), buffer.size(), L"%llx", static_cast<unsigned long long>(value));
  return std::wstring(buffer.data(), len > 0 ? static_cast<size_t>(len) : 0);
}

}  // namespace

std::wstring key_name(std::wstring_view computer, KeyOwner owner, uint32_t number) {
  std::wstring name(kPrefix);
  name += computer;
  for (const uint64_t part : {static_cast<uint64_t>(owner.process), owner.created, static_cast<uint64_t>(number)}) {
    name += L'-';
    name += hex(part);
  }
  return name;
}

std::optional<KeyOwner> key_owner(std::wstring_view name, std::wstring_view computer) {
  uint64_t process = 0;
  KeyOwner owner;
  uint64_t number = 0;
  if (!name.starts_with(kPrefix)) return std::nullopt;
  name.remove_prefix(kPrefix.size());
  // Names of computers may contain dashes, so the numbers are read from the end.
  if (!take_number(name, number) || !take_number(name, owner.created) || !take_number(name, process)) {
    return std::nullopt;
  }
  if (computer.empty() || name != computer || process == 0 || process > MAXDWORD || owner.created == 0) {
    return std::nullopt;
  }
  owner.process = static_cast<DWORD>(process);
  return owner;
}

bool has_ended(KeyOwner owner) {
  const HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, owner.process);
  // Any other error, such as a denied access, means that there is a process we cannot tell apart.
  if (process == nullptr) return GetLastError() == ERROR_INVALID_PARAMETER;
  const uint64_t created = created_at(process);
  DWORD exit_code = STILL_ACTIVE;
  const bool exited = GetExitCodeProcess(process, &exit_code) && exit_code != STILL_ACTIVE;
  CloseHandle(process);
  return created != 0 && (created != owner.created || exited);
}

void sweep_keys() {
  static std::once_flag once;
  std::call_once(once, [] {
    const Handle storage = open_storage();
    if (!storage) return;
    std::vector<std::wstring> abandoned;
    void* position = nullptr;
    NCryptKeyName* key = nullptr;
    // Lists the keys of this user only.
    while (NCryptEnumKeys(storage.get(), nullptr, &key, &position, NCRYPT_SILENT_FLAG) == ERROR_SUCCESS) {
      const std::optional<KeyOwner> owner = key_owner(key->pszName, this_computer());
      if (owner && has_ended(*owner)) abandoned.emplace_back(key->pszName);
      free_buffer(key);
    }
    if (position != nullptr) free_buffer(position);
    for (const std::wstring& name : abandoned) delete_key(storage.get(), name.c_str());
  });
}

StoredKey::~StoredKey() {
  if (name_.empty()) return;
  if (const Handle storage = open_storage()) delete_key(storage.get(), name_.c_str());
}

int32_t StoredKey::store(const uint8_t* pkcs8, size_t len, const std::wstring* passphrase) {
  static std::atomic<uint32_t> next{1};
  const Handle storage = open_storage();
  const KeyOwner self{GetCurrentProcessId(), created_at(GetCurrentProcess())};
  if (!storage || self.created == 0) return NV_MOD_UNSUPPORTED;
  std::wstring name = key_name(this_computer(), self, next.fetch_add(1));
  std::array<NCryptBuffer, 2> buffers{};
  buffers[0] = {static_cast<ULONG>((name.size() + 1) * sizeof(wchar_t)), NCRYPTBUFFER_PKCS_KEY_NAME, name.data()};
  if (passphrase != nullptr) {
    buffers[1] = {static_cast<ULONG>((passphrase->size() + 1) * sizeof(wchar_t)), NCRYPTBUFFER_PKCS_SECRET,
                  const_cast<wchar_t*>(passphrase->c_str())};
  }
  NCryptBufferDesc parameters{NCRYPTBUFFER_VERSION, passphrase != nullptr ? 2UL : 1UL, buffers.data()};
  NCRYPT_KEY_HANDLE key = 0;
  if (NCryptImportKey(storage.get(), 0, NCRYPT_PKCS8_PRIVATE_KEY_BLOB, &parameters, &key, const_cast<BYTE*>(pkcs8),
                      static_cast<DWORD>(len), NCRYPT_SILENT_FLAG) != ERROR_SUCCESS) {
    return NV_MOD_INVALID_ARG;
  }
  NCryptFreeObject(key);
  *this = StoredKey();
  name_ = std::move(name);
  return NV_MOD_OK;
}

bool StoredKey::attach_to(PCCERT_CONTEXT certificate) const {
  std::wstring name = name_;
  std::wstring provider = MS_KEY_STORAGE_PROVIDER;
  CRYPT_KEY_PROV_INFO info{};
  info.pwszProvName = provider.data();
  info.pwszContainerName = name.data();
  return CertSetCertificateContextProperty(certificate, CERT_KEY_PROV_INFO_PROP_ID, 0, &info) != FALSE;
}

int32_t store_copy(NCRYPT_KEY_HANDLE key, StoredKey& out) {
  // Windows gives out keys from PKCS#12 archives only encrypted, so they travel under a passphrase
  // that lives as long as this call.
  std::array<uint8_t, 32> random{};
  struct {
    CRYPT_PKCS12_PBE_PARAMS header;
    std::array<uint8_t, 8> salt;
  } encryption{};
  if (!BCRYPT_SUCCESS(BCryptGenRandom(nullptr, random.data(), static_cast<ULONG>(random.size()),
                                      BCRYPT_USE_SYSTEM_PREFERRED_RNG)) ||
      !BCRYPT_SUCCESS(BCryptGenRandom(nullptr, encryption.salt.data(), static_cast<ULONG>(encryption.salt.size()),
                                      BCRYPT_USE_SYSTEM_PREFERRED_RNG))) {
    return NV_MOD_INTERNAL_ERROR;
  }
  std::wstring passphrase;
  passphrase.reserve(random.size() * 2);
  for (const uint8_t byte : random) {
    passphrase += L"0123456789abcdef"[byte >> 4];
    passphrase += L"0123456789abcdef"[byte & 15];
  }
  encryption.header.iIterations = 1;
  encryption.header.cbSalt = static_cast<ULONG>(encryption.salt.size());
  char algorithm[] = szOID_PKCS_12_pbeWithSHA1And3KeyTripleDES;
  std::array<NCryptBuffer, 3> buffers{{
      {static_cast<ULONG>((passphrase.size() + 1) * sizeof(wchar_t)), NCRYPTBUFFER_PKCS_SECRET, passphrase.data()},
      {sizeof(algorithm), NCRYPTBUFFER_PKCS_ALG_OID, algorithm},
      {sizeof(encryption), NCRYPTBUFFER_PKCS_ALG_PARAM, &encryption},
  }};
  NCryptBufferDesc parameters{NCRYPTBUFFER_VERSION, static_cast<ULONG>(buffers.size()), buffers.data()};
  DWORD len = 0;
  int32_t status = NV_MOD_UNSUPPORTED;
  if (NCryptExportKey(key, 0, NCRYPT_PKCS8_PRIVATE_KEY_BLOB, &parameters, nullptr, 0, &len, 0) == ERROR_SUCCESS) {
    std::vector<uint8_t> blob(len);
    if (NCryptExportKey(key, 0, NCRYPT_PKCS8_PRIVATE_KEY_BLOB, &parameters, blob.data(), len, &len, 0) ==
        ERROR_SUCCESS) {
      // The archive was fine: what goes wrong with our own copy is not the caller's mistake.
      if (out.store(blob.data(), len, &passphrase) == NV_MOD_OK) status = NV_MOD_OK;
    }
  }
  SecureZeroMemory(random.data(), random.size());
  SecureZeroMemory(passphrase.data(), passphrase.size() * sizeof(wchar_t));
  return status;
}

}  // namespace nv::http::windows
