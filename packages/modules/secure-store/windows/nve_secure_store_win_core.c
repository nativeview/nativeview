#include "nve_secure_store_win_core.h"

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <wincred.h>
#endif

/* Validates non-empty UTF-8 without embedded NUL bytes and computes its UTF-16 code-unit length. */
static int32_t validate_key_utf16_units(
    const uint8_t* bytes,
    size_t len,
    size_t* out_u16_units) {
  if (bytes == NULL || len == 0u || out_u16_units == NULL) {
    return NVE_SECURE_STORE_WIN_INVALID_ARG;
  }
  size_t units = 0u;
  size_t i = 0u;
  while (i < len) {
    const uint8_t c = bytes[i];
    if (c == 0u) return NVE_SECURE_STORE_WIN_INVALID_ARG;
    if (c < 0x80u) {
      ++units;
      ++i;
      continue;
    }
    if (c >= 0xC2u && c <= 0xDFu) {
      if (i + 1u >= len || (bytes[i + 1u] & 0xC0u) != 0x80u) {
        return NVE_SECURE_STORE_WIN_INVALID_ARG;
      }
      ++units;
      i += 2u;
      continue;
    }
    if (c >= 0xE0u && c <= 0xEFu) {
      if (i + 2u >= len) return NVE_SECURE_STORE_WIN_INVALID_ARG;
      const uint8_t b1 = bytes[i + 1u];
      const uint8_t b2 = bytes[i + 2u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u) return NVE_SECURE_STORE_WIN_INVALID_ARG;
      if (c == 0xE0u && b1 < 0xA0u) return NVE_SECURE_STORE_WIN_INVALID_ARG;
      if (c == 0xEDu && b1 > 0x9Fu) return NVE_SECURE_STORE_WIN_INVALID_ARG;
      ++units;
      i += 3u;
      continue;
    }
    if (c >= 0xF0u && c <= 0xF4u) {
      if (i + 3u >= len) return NVE_SECURE_STORE_WIN_INVALID_ARG;
      const uint8_t b1 = bytes[i + 1u];
      const uint8_t b2 = bytes[i + 2u];
      const uint8_t b3 = bytes[i + 3u];
      if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u || (b3 & 0xC0u) != 0x80u) {
        return NVE_SECURE_STORE_WIN_INVALID_ARG;
      }
      if (c == 0xF0u && b1 < 0x90u) return NVE_SECURE_STORE_WIN_INVALID_ARG;
      if (c == 0xF4u && b1 > 0x8Fu) return NVE_SECURE_STORE_WIN_INVALID_ARG;
      units += 2u;
      i += 4u;
      continue;
    }
    return NVE_SECURE_STORE_WIN_INVALID_ARG;
  }
  *out_u16_units = units;
  return NVE_SECURE_STORE_WIN_OK;
}

static int32_t validate_win_target_limits(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    size_t* out_account_u16) {
  size_t svc_u16 = 0u;
  size_t acc_u16 = 0u;
  int32_t st = validate_key_utf16_units(service, service_len, &svc_u16);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;
  st = validate_key_utf16_units(account, account_len, &acc_u16);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;
  /* Target format: "nve:<service>/<account>" (5 ASCII prefix/separator code units). */
  if (svc_u16 > NVE_SECURE_STORE_WIN_MAX_TARGET_CHARS ||
      acc_u16 > NVE_SECURE_STORE_WIN_MAX_TARGET_CHARS ||
      5u + svc_u16 + acc_u16 > NVE_SECURE_STORE_WIN_MAX_TARGET_CHARS) {
    return NVE_SECURE_STORE_WIN_INVALID_ARG;
  }
  if (out_account_u16 != NULL) {
    *out_account_u16 = acc_u16;
  }
  return NVE_SECURE_STORE_WIN_OK;
}

#if defined(_WIN32)

static int32_t map_win32_cred_error(DWORD err, uint32_t* out_win_err) {
  if (out_win_err != NULL) {
    *out_win_err = (uint32_t)err;
  }
  return (err == ERROR_ACCESS_DENIED)
             ? NVE_SECURE_STORE_WIN_PERMISSION_DENIED
             : NVE_SECURE_STORE_WIN_IO_ERROR;
}

static WCHAR* utf8_to_wide_alloc(const uint8_t* bytes, size_t len, int32_t* out_err) {
  if (len == 0u || len > (size_t)INT_MAX) {
    *out_err = NVE_SECURE_STORE_WIN_INVALID_ARG;
    return NULL;
  }
  const int needed = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)bytes, (int)len, NULL, 0);
  if (needed <= 0) {
    *out_err = NVE_SECURE_STORE_WIN_INVALID_ARG;
    return NULL;
  }
  WCHAR* out = (WCHAR*)malloc(((size_t)needed + 1u) * sizeof(WCHAR));
  if (out == NULL) {
    *out_err = NVE_SECURE_STORE_WIN_INTERNAL_ERROR;
    return NULL;
  }
  const int written = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)bytes, (int)len, out, needed);
  if (written <= 0) {
    free(out);
    *out_err = NVE_SECURE_STORE_WIN_INVALID_ARG;
    return NULL;
  }
  out[written] = L'\0';
  *out_err = NVE_SECURE_STORE_WIN_OK;
  return out;
}

static WCHAR* format_target_wide_alloc(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    int32_t* out_err) {
  if (service_len > SIZE_MAX - 5u || account_len > SIZE_MAX - 5u - service_len) {
    *out_err = NVE_SECURE_STORE_WIN_INVALID_ARG;
    return NULL;
  }
  const size_t total = 5u + service_len + account_len;
  uint8_t stack_buf[512];
  uint8_t* buf = stack_buf;
  uint8_t* heap_buf = NULL;
  if (total > sizeof(stack_buf)) {
    heap_buf = (uint8_t*)malloc(total);
    if (heap_buf == NULL) {
      *out_err = NVE_SECURE_STORE_WIN_INTERNAL_ERROR;
      return NULL;
    }
    buf = heap_buf;
  }
  memcpy(buf, "nve:", 4u);
  memcpy(buf + 4u, service, service_len);
  buf[4u + service_len] = (uint8_t)'/';
  memcpy(buf + 5u + service_len, account, account_len);
  WCHAR* wide = utf8_to_wide_alloc(buf, total, out_err);
  free(heap_buf);
  return wide;
}

int32_t nve_secure_store_win_get(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    nve_secure_store_win_bytes_cb on_bytes,
    void* ctx,
    uint32_t* out_win_err) {
  if (out_win_err != NULL) *out_win_err = 0u;
  if (on_bytes == NULL) return NVE_SECURE_STORE_WIN_INVALID_ARG;

  int32_t st = validate_win_target_limits(service, service_len, account, account_len, NULL);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;

  WCHAR* target = format_target_wide_alloc(service, service_len, account, account_len, &st);
  if (target == NULL) return st;

  PCREDENTIALW cred = NULL;
  const BOOL ok = CredReadW(target, CRED_TYPE_GENERIC, 0u, &cred);
  free(target);
  if (ok == FALSE) {
    const DWORD err = GetLastError();
    if (err == ERROR_NOT_FOUND) return NVE_SECURE_STORE_WIN_OK_NONE;
    return map_win32_cred_error(err, out_win_err);
  }

  static const uint8_t kEmpty = 0u;
  if (cred == NULL || cred->CredentialBlob == NULL || cred->CredentialBlobSize == 0u) {
    on_bytes(ctx, &kEmpty, 0u);
  } else {
    on_bytes(ctx, (const uint8_t*)cred->CredentialBlob, (size_t)cred->CredentialBlobSize);
  }
  if (cred != NULL) {
    CredFree(cred);
  }
  return NVE_SECURE_STORE_WIN_OK;
}

int32_t nve_secure_store_win_set(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    const uint8_t* secret,
    size_t secret_len,
    uint32_t* out_win_err) {
  if (out_win_err != NULL) *out_win_err = 0u;
  if ((secret == NULL && secret_len > 0u) || secret_len > NVE_SECURE_STORE_WIN_MAX_BLOB_BYTES) {
    return NVE_SECURE_STORE_WIN_INVALID_ARG;
  }

  size_t account_u16 = 0u;
  int32_t st = validate_win_target_limits(service, service_len, account, account_len, &account_u16);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;
  if (account_u16 > NVE_SECURE_STORE_WIN_MAX_USERNAME_CHARS) {
    return NVE_SECURE_STORE_WIN_INVALID_ARG;
  }

  WCHAR* target = format_target_wide_alloc(service, service_len, account, account_len, &st);
  if (target == NULL) return st;
  WCHAR* user = utf8_to_wide_alloc(account, account_len, &st);
  if (user == NULL) {
    free(target);
    return st;
  }

  uint8_t blob_buf[NVE_SECURE_STORE_WIN_MAX_BLOB_BYTES];
  if (secret_len > 0u) {
    memcpy(blob_buf, secret, secret_len);
  }

  CREDENTIALW cred;
  memset(&cred, 0, sizeof(cred));
  cred.Type = CRED_TYPE_GENERIC;
  cred.TargetName = target;
  cred.CredentialBlobSize = (DWORD)secret_len;
  cred.CredentialBlob = (secret_len > 0u) ? blob_buf : NULL;
  cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
  cred.UserName = user;

  const BOOL ok = CredWriteW(&cred, 0u);
  const DWORD err = (ok == FALSE) ? GetLastError() : 0u;
  if (secret_len > 0u) {
    SecureZeroMemory(blob_buf, secret_len);
  }
  free(user);
  free(target);

  if (ok == FALSE) {
    return map_win32_cred_error(err, out_win_err);
  }
  return NVE_SECURE_STORE_WIN_OK;
}

int32_t nve_secure_store_win_delete(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    uint8_t* out_deleted,
    uint32_t* out_win_err) {
  if (out_win_err != NULL) *out_win_err = 0u;
  if (out_deleted == NULL) return NVE_SECURE_STORE_WIN_INVALID_ARG;
  *out_deleted = 0u;

  int32_t st = validate_win_target_limits(service, service_len, account, account_len, NULL);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;

  WCHAR* target = format_target_wide_alloc(service, service_len, account, account_len, &st);
  if (target == NULL) return st;

  const BOOL ok = CredDeleteW(target, CRED_TYPE_GENERIC, 0u);
  free(target);
  if (ok != FALSE) {
    *out_deleted = 1u;
    return NVE_SECURE_STORE_WIN_OK;
  }
  const DWORD err = GetLastError();
  if (err == ERROR_NOT_FOUND) {
    *out_deleted = 0u;
    return NVE_SECURE_STORE_WIN_OK;
  }
  return map_win32_cred_error(err, out_win_err);
}

#else

int32_t nve_secure_store_win_get(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    nve_secure_store_win_bytes_cb on_bytes,
    void* ctx,
    uint32_t* out_win_err) {
  (void)ctx;
  if (out_win_err != NULL) *out_win_err = 0u;
  if (on_bytes == NULL) return NVE_SECURE_STORE_WIN_INVALID_ARG;
  const int32_t st = validate_win_target_limits(service, service_len, account, account_len, NULL);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;
  return NVE_SECURE_STORE_WIN_UNSUPPORTED;
}

int32_t nve_secure_store_win_set(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    const uint8_t* secret,
    size_t secret_len,
    uint32_t* out_win_err) {
  if (out_win_err != NULL) *out_win_err = 0u;
  if ((secret == NULL && secret_len > 0u) || secret_len > NVE_SECURE_STORE_WIN_MAX_BLOB_BYTES) {
    return NVE_SECURE_STORE_WIN_INVALID_ARG;
  }
  size_t account_u16 = 0u;
  const int32_t st =
      validate_win_target_limits(service, service_len, account, account_len, &account_u16);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;
  if (account_u16 > NVE_SECURE_STORE_WIN_MAX_USERNAME_CHARS) {
    return NVE_SECURE_STORE_WIN_INVALID_ARG;
  }
  return NVE_SECURE_STORE_WIN_UNSUPPORTED;
}

int32_t nve_secure_store_win_delete(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    uint8_t* out_deleted,
    uint32_t* out_win_err) {
  if (out_win_err != NULL) *out_win_err = 0u;
  if (out_deleted == NULL) return NVE_SECURE_STORE_WIN_INVALID_ARG;
  *out_deleted = 0u;
  const int32_t st = validate_win_target_limits(service, service_len, account, account_len, NULL);
  if (st != NVE_SECURE_STORE_WIN_OK) return st;
  return NVE_SECURE_STORE_WIN_UNSUPPORTED;
}

#endif
