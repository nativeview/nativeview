#include "nve/os_modules/c_api.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#if defined(__APPLE__)
#include <unistd.h>
#endif

#define CHECK(expr)                                                               \
  do {                                                                            \
    if (!(expr)) {                                                                \
      std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
      std::exit(1);                                                               \
    }                                                                             \
  } while (0)

namespace {

void collect_str(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  auto* out = static_cast<std::string*>(ctx);
  out->assign(reinterpret_cast<const char*>(ptr), len);
}

void collect_bytes(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  auto* out = static_cast<std::vector<uint8_t>*>(ctx);
  out->assign(ptr, ptr + len);
}

}  // namespace

int main() {
  CHECK(nve_os_modules_abi_version() == NVE_OS_MODULES_C_ABI_VERSION);

  const NveSurfaceToken surf{1u, 1u};

  // Null destroys are safe no-ops.
  nve_os_modules_clipboard_destroy(nullptr);
  nve_os_modules_haptics_destroy(nullptr);
  nve_os_modules_secure_store_destroy(nullptr);

  // Clipboard ops table validation + live named pasteboard round-trip on Apple.
#if defined(__APPLE__)
  const std::string pb = "dev.nve.os_modules.capi.test." + std::to_string(static_cast<long>(::getpid()));
  const NveModClipboardHostOps* clip = nve_os_modules_clipboard_create_named(pb.c_str());
#else
  const NveModClipboardHostOps* clip = nve_os_modules_clipboard_create();
#endif
  CHECK(clip != nullptr);
  CHECK(clip->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(clip->struct_size == sizeof(NveModClipboardHostOps));
  CHECK(clip->interface_id == NVE_MOD_CLIPBOARD_SERVICE_ID);
  CHECK(clip->schema_hash == NVE_MOD_CLIPBOARD_SCHEMA_HASH);

#if defined(__APPLE__)
  const std::string sample = "nve-os-modules-capi-utf8-\xF0\x9F\x9A\x80";
  CHECK(clip->write_text(
            clip->host_ctx, surf, reinterpret_cast<const uint8_t*>(sample.data()), sample.size()) ==
        NVE_MOD_OK);
  uint8_t has = 0u;
  CHECK(clip->has_text(clip->host_ctx, surf, &has) == NVE_MOD_OK && has == 1u);
  std::string got;
  CHECK(clip->read_text(clip->host_ctx, surf, &collect_str, &got) == NVE_MOD_OK && got == sample);
  CHECK(clip->clear(clip->host_ctx, surf) == NVE_MOD_OK);
  CHECK(clip->read_text(clip->host_ctx, surf, &collect_str, &got) == NVE_MOD_OK_NONE);
#else
  (void)&collect_str;
#endif
  nve_os_modules_clipboard_destroy(clip);

  // Haptics ops table validation.
  const NveModHapticsHostOps* hap = nve_os_modules_haptics_create();
  CHECK(hap != nullptr);
  CHECK(hap->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(hap->struct_size == sizeof(NveModHapticsHostOps));
  CHECK(hap->interface_id == NVE_MOD_HAPTICS_SERVICE_ID);
  CHECK(hap->schema_hash == NVE_MOD_HAPTICS_SCHEMA_HASH);
#if defined(__APPLE__)
  CHECK(hap->impact(hap->host_ctx, surf, NVE_HYBRID_IMPACT_STYLE_LIGHT) == NVE_MOD_OK);
  CHECK(hap->notification(hap->host_ctx, surf, NVE_HYBRID_NOTIFICATION_HAPTIC_SUCCESS) == NVE_MOD_OK);
  CHECK(hap->selection(hap->host_ctx, surf) == NVE_MOD_OK);
#else
  CHECK(hap->selection(hap->host_ctx, surf) == NVE_MOD_UNSUPPORTED);
#endif
  nve_os_modules_haptics_destroy(hap);

  // SecureStore ops table validation + key check (+ Apple Keychain round-trip).
  const NveModSecureStoreHostOps* sec = nve_os_modules_secure_store_create();
  CHECK(sec != nullptr);
  CHECK(sec->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(sec->struct_size == sizeof(NveModSecureStoreHostOps));
  CHECK(sec->interface_id == NVE_MOD_SECURE_STORE_SERVICE_ID);
  CHECK(sec->schema_hash == NVE_MOD_SECURE_STORE_SCHEMA_HASH);
  std::vector<uint8_t> sec_out;
  CHECK(sec->get(sec->host_ctx, surf, nullptr, 0u, reinterpret_cast<const uint8_t*>("a"), 1u,
                 &collect_bytes, &sec_out) == NVE_MOD_INVALID_ARG);
#if defined(__APPLE__)
  const std::string svc = "dev.nve.os_modules.sec.test." + std::to_string(static_cast<long>(::getpid()));
  const std::string acct = "probe";
  const std::vector<uint8_t> payload = {'o', 's', 0x00u, 0xFFu};
  uint8_t del = 0u;
  (void)sec->delete_(
      sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
      reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), &del);
  const int32_t set_rc = sec->set(
      sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
      reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), payload.data(), payload.size());
  if (set_rc == NVE_MOD_OK) {
    CHECK(sec->get(sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
                   reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), &collect_bytes,
                   &sec_out) == NVE_MOD_OK);
    CHECK(sec_out == payload);
    CHECK(sec->delete_(
              sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
              reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), &del) == NVE_MOD_OK &&
          del == 1u);
  } else {
    CHECK(set_rc == NVE_MOD_PERMISSION_DENIED || set_rc == NVE_MOD_IO_ERROR);
  }
#endif
  nve_os_modules_secure_store_destroy(sec);

  std::puts("nve_os_modules_c_api_test: PASS");
  return 0;
}
