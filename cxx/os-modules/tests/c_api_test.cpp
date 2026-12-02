#include "nve/os_modules/c_api.h"

#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>

#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#if defined(__APPLE__)
#include <unistd.h>
#endif

#define CHECK(expr)                                                                  \
  do {                                                                               \
    if (!(expr)) {                                                                   \
      std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
      std::exit(1);                                                                  \
    }                                                                                \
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

struct EventProbe {
  std::atomic<int> url_events{0};
  std::atomic<int> theme_events{0};
  std::atomic<int> locale_events{0};
};

int32_t on_event(
    void* ctx,
    NveSurfaceToken /*target*/,
    NveHostServiceId service_id,
    uint32_t event_id,
    uint32_t /*flags*/,
    const uint8_t* /*ptr*/,
    size_t /*len*/) noexcept {
  auto* p = static_cast<EventProbe*>(ctx);
  if (service_id == NVE_MOD_LINKING_SERVICE_ID &&
      event_id == NVE_MOD_LINKING_EVENT_URL_RECEIVED) {
    p->url_events.fetch_add(1, std::memory_order_relaxed);
  } else if (service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID &&
             event_id == NVE_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED) {
    p->theme_events.fetch_add(1, std::memory_order_relaxed);
  } else if (service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID &&
             event_id == NVE_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED) {
    p->locale_events.fetch_add(1, std::memory_order_relaxed);
  }
  return NVE_MOD_OK;
}

}  // namespace

int main() {
  CHECK(nve_os_modules_abi_version() == NVE_OS_MODULES_C_ABI_VERSION);

  const NveSurfaceToken surf{1u, 1u};

  // Null destroys / calls are safe no-ops.
  nve_os_modules_clipboard_destroy(nullptr);
  nve_os_modules_filesystem_destroy(nullptr);
  nve_os_modules_haptics_destroy(nullptr);
  nve_os_modules_secure_store_destroy(nullptr);
  nve_os_modules_linking_destroy(nullptr);
  nve_os_modules_system_env_destroy(nullptr);
  nve_os_modules_system_env_stop_watching(nullptr);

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
#endif
  nve_os_modules_clipboard_destroy(clip);

  // Filesystem ops table validation + all 6 standard paths + cancel-before-present picker safety.
  const NveModFilesystemHostOps* fs = nve_os_modules_filesystem_create();
  CHECK(fs != nullptr);
  CHECK(fs->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(fs->struct_size == sizeof(NveModFilesystemHostOps));
  CHECK(fs->interface_id == NVE_MOD_FILESYSTEM_SERVICE_ID);
  CHECK(fs->schema_hash == NVE_MOD_FILESYSTEM_SCHEMA_HASH);
  static constexpr NveHybridStandardPathKind kStandardPaths[] = {
      NVE_HYBRID_STANDARD_PATH_KIND_DATA,      NVE_HYBRID_STANDARD_PATH_KIND_CACHE,
      NVE_HYBRID_STANDARD_PATH_KIND_CONFIG,    NVE_HYBRID_STANDARD_PATH_KIND_TEMP,
      NVE_HYBRID_STANDARD_PATH_KIND_DOCUMENTS, NVE_HYBRID_STANDARD_PATH_KIND_DOWNLOADS,
  };
  for (const NveHybridStandardPathKind kind : kStandardPaths) {
    std::string std_path;
    CHECK(fs->standard_path(fs->host_ctx, surf, kind, &collect_str, &std_path) == NVE_MOD_OK);
    CHECK(!std_path.empty());
  }
  {
    struct PickCancelProbe {
      std::atomic<int> calls{0};
      std::atomic<int32_t> status{0};
    } pick_probe;
    auto on_pick = +[](void* ctx, uint64_t /*req_id*/, int32_t st, const uint8_t* /*ptr*/,
                       size_t /*len*/) noexcept {
      auto* p = static_cast<PickCancelProbe*>(ctx);
      p->status.store(st, std::memory_order_release);
      p->calls.fetch_add(1, std::memory_order_acq_rel);
    };
    nve::host::WireWriter ww;
    nve::hybrid::FilePickerOptions{}.encode_wire(ww);
    CHECK(fs->pick_files(fs->host_ctx, surf, 808u, ww.bytes().data(), ww.bytes().size(), on_pick,
                         &pick_probe) == NVE_MOD_OK);
    fs->cancel(fs->host_ctx, surf, 808u);
#if defined(__APPLE__)
    CHECK(pick_probe.calls.load(std::memory_order_acquire) == 1);
    CHECK(pick_probe.status.load(std::memory_order_acquire) == NVE_MOD_CANCELLED);
#endif
  }
  nve_os_modules_filesystem_destroy(fs);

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

  // Linking ops table validation + inbound queue & wake-up + OS can_open_url.
  EventProbe probe;
  const NveDirectEventSink sink{&probe, &on_event};
  const NveModLinkingHostOps* link = nve_os_modules_linking_create();
  CHECK(link != nullptr);
  CHECK(link->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(link->struct_size == sizeof(NveModLinkingHostOps));
  CHECK(link->interface_id == NVE_MOD_LINKING_SERVICE_ID);
  CHECK(link->schema_hash == NVE_MOD_LINKING_SCHEMA_HASH);
  uint8_t can = 0u;
  const std::string bad_url = "not a url";
  CHECK(link->can_open_url(
            link->host_ctx, surf, reinterpret_cast<const uint8_t*>(bad_url.data()),
            bad_url.size(), &can) == NVE_MOD_INVALID_ARG);
#if defined(__APPLE__)
  const std::string https_url = "https://example.com";
  CHECK(link->can_open_url(
            link->host_ctx, surf, reinterpret_cast<const uint8_t*>(https_url.data()),
            https_url.size(), &can) == NVE_MOD_OK &&
        can == 1u);
  const std::string bogus_url = "nve-bogus-scheme-capi-xyz://open";
  CHECK(link->can_open_url(
            link->host_ctx, surf, reinterpret_cast<const uint8_t*>(bogus_url.data()),
            bogus_url.size(), &can) == NVE_MOD_OK &&
        can == 0u);
#endif
  nve_os_modules_linking_set_event_sink(link, sink);
  const std::string deep = "  nve://os-modules/deep?ok=1\n";
  CHECK(nve_os_modules_linking_on_url_opened(
            link, reinterpret_cast<const uint8_t*>(deep.data()), deep.size(),
            NveSurfaceToken{0u, 0u}) == NVE_MOD_OK);
  CHECK(probe.url_events.load(std::memory_order_relaxed) == 1);
  CHECK(nve_os_modules_linking_on_url_opened(
            link, reinterpret_cast<const uint8_t*>(bad_url.data()), bad_url.size(),
            NveSurfaceToken{0u, 0u}) == NVE_MOD_INVALID_ARG);
  CHECK(probe.url_events.load(std::memory_order_relaxed) == 1);
  std::string popped;
  CHECK(link->take_pending_url(link->host_ctx, surf, &collect_str, &popped) == NVE_MOD_OK);
  CHECK(popped == "nve://os-modules/deep?ok=1");
  CHECK(link->take_pending_url(link->host_ctx, surf, &collect_str, &popped) == NVE_MOD_OK_NONE);
  nve_os_modules_linking_set_event_sink(link, NveDirectEventSink{nullptr, nullptr});
  nve_os_modules_linking_destroy(link);

  // SystemEnv ops table validation + live get_theme / get_locale + retained seed watching.
  const NveModSystemEnvHostOps* sys = nve_os_modules_system_env_create();
  CHECK(sys != nullptr);
  CHECK(sys->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(sys->struct_size == sizeof(NveModSystemEnvHostOps));
  CHECK(sys->interface_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID);
  CHECK(sys->schema_hash == NVE_MOD_SYSTEM_ENV_SCHEMA_HASH);
  NveHybridRawThemeSnapshot theme{};
  CHECK(sys->get_theme(sys->host_ctx, surf, &theme) == NVE_MOD_OK);
  CHECK(theme.font_scale_x1000 >= 500u && theme.font_scale_x1000 <= 3500u);
  CHECK(theme.scale_factor_x100 >= 50u && theme.scale_factor_x100 <= 800u);
  CHECK(theme.accent_rgba != 0u);
  std::vector<uint8_t> locale_wire;
  CHECK(sys->get_locale(sys->host_ctx, surf, &collect_bytes, &locale_wire) == NVE_MOD_OK);
  CHECK(!locale_wire.empty());
  CHECK(nve_os_modules_system_env_start_watching(sys, sink, 1u, NveSurfaceToken{0u, 0u}) ==
        NVE_MOD_OK);
  CHECK(probe.theme_events.load(std::memory_order_relaxed) >= 1);
  CHECK(probe.locale_events.load(std::memory_order_relaxed) >= 1);
  nve_os_modules_system_env_stop_watching(sys);
  nve_os_modules_system_env_destroy(sys);

  // AppScene ops table validation (Apple).
  nve_os_modules_app_scene_destroy(nullptr);
#if defined(__APPLE__)
  const NveModAppSceneHostOps* scene = nve_os_modules_app_scene_create();
  CHECK(scene != nullptr);
  CHECK(scene->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(scene->struct_size == sizeof(NveModAppSceneHostOps));
  CHECK(scene->interface_id == NVE_MOD_APP_SCENE_SERVICE_ID);
  CHECK(scene->schema_hash == NVE_MOD_APP_SCENE_SCHEMA_HASH);
  NveHybridAppSceneCapabilities scene_caps{};
  CHECK(scene->capabilities(scene->host_ctx, surf, &scene_caps) == NVE_MOD_OK);
  CHECK(scene_caps.supports_multi_surface && scene_caps.supports_accessory_mode &&
        scene_caps.supports_anchored_flyout && scene_caps.supports_app_badge);
  nve_os_modules_app_scene_set_event_sink(scene, sink);
  nve_os_modules_app_scene_destroy(scene);
#endif

  std::puts("nve_os_modules_c_api_test: PASS");
  return 0;
}
