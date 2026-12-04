#include "nv/os_modules/c_api.h"

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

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
    NvSurfaceToken /*target*/,
    NvHostServiceId service_id,
    uint32_t event_id,
    uint32_t /*flags*/,
    const uint8_t* /*ptr*/,
    size_t /*len*/) noexcept {
  auto* p = static_cast<EventProbe*>(ctx);
  if (service_id == NV_MOD_LINKING_SERVICE_ID &&
      event_id == NV_MOD_LINKING_EVENT_URL_RECEIVED) {
    p->url_events.fetch_add(1, std::memory_order_relaxed);
  } else if (service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID &&
             event_id == NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED) {
    p->theme_events.fetch_add(1, std::memory_order_relaxed);
  } else if (service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID &&
             event_id == NV_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED) {
    p->locale_events.fetch_add(1, std::memory_order_relaxed);
  }
  return NV_MOD_OK;
}

}  // namespace

int main() {
  CHECK(nv_os_modules_abi_version() == NV_OS_MODULES_C_ABI_VERSION);

  const NvSurfaceToken surf{1u, 1u};

  // Null destroys / calls are safe no-ops.
  nv_os_modules_clipboard_destroy(nullptr);
  nv_os_modules_filesystem_destroy(nullptr);
  nv_os_modules_haptics_destroy(nullptr);
  nv_os_modules_secure_store_destroy(nullptr);
  nv_os_modules_linking_destroy(nullptr);
  nv_os_modules_system_env_destroy(nullptr);
  nv_os_modules_system_env_stop_watching(nullptr);

  // Clipboard ops table validation + live named pasteboard round-trip on Apple.
#if defined(__APPLE__)
  const std::string pb = "io.github.nativeview.os_modules.capi.test." + std::to_string(static_cast<long>(::getpid()));
  const NvModClipboardHostOps* clip = nv_os_modules_clipboard_create_named(pb.c_str());
#else
  const NvModClipboardHostOps* clip = nv_os_modules_clipboard_create();
#endif
  CHECK(clip != nullptr);
  CHECK(clip->abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(clip->struct_size == sizeof(NvModClipboardHostOps));
  CHECK(clip->interface_id == NV_MOD_CLIPBOARD_SERVICE_ID);
  CHECK(clip->schema_hash == NV_MOD_CLIPBOARD_SCHEMA_HASH);

#if defined(__APPLE__)
  const std::string sample = "nv-os-modules-capi-utf8-\xF0\x9F\x9A\x80";
  CHECK(clip->write_text(
            clip->host_ctx, surf, reinterpret_cast<const uint8_t*>(sample.data()), sample.size()) ==
        NV_MOD_OK);
  uint8_t has = 0u;
  CHECK(clip->has_text(clip->host_ctx, surf, &has) == NV_MOD_OK && has == 1u);
  std::string got;
  CHECK(clip->read_text(clip->host_ctx, surf, &collect_str, &got) == NV_MOD_OK && got == sample);
  CHECK(clip->clear(clip->host_ctx, surf) == NV_MOD_OK);
  CHECK(clip->read_text(clip->host_ctx, surf, &collect_str, &got) == NV_MOD_OK_NONE);
#endif
  nv_os_modules_clipboard_destroy(clip);

  // Filesystem ops table validation + all 6 standard paths + cancel-before-present picker safety.
  const NvModFilesystemHostOps* fs = nv_os_modules_filesystem_create();
  CHECK(fs != nullptr);
  CHECK(fs->abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(fs->struct_size == sizeof(NvModFilesystemHostOps));
  CHECK(fs->interface_id == NV_MOD_FILESYSTEM_SERVICE_ID);
  CHECK(fs->schema_hash == NV_MOD_FILESYSTEM_SCHEMA_HASH);
  static constexpr NvHybridStandardPathKind kStandardPaths[] = {
      NV_HYBRID_STANDARD_PATH_KIND_DATA,      NV_HYBRID_STANDARD_PATH_KIND_CACHE,
      NV_HYBRID_STANDARD_PATH_KIND_CONFIG,    NV_HYBRID_STANDARD_PATH_KIND_TEMP,
      NV_HYBRID_STANDARD_PATH_KIND_DOCUMENTS, NV_HYBRID_STANDARD_PATH_KIND_DOWNLOADS,
  };
  for (const NvHybridStandardPathKind kind : kStandardPaths) {
    std::string std_path;
    CHECK(fs->standard_path(fs->host_ctx, surf, kind, &collect_str, &std_path) == NV_MOD_OK);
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
    nv::host::WireWriter ww;
    nv::hybrid::FilePickerOptions{}.encode_wire(ww);
    CHECK(fs->pick_files(fs->host_ctx, surf, 808u, ww.bytes().data(), ww.bytes().size(), on_pick,
                         &pick_probe) == NV_MOD_OK);
    fs->cancel(fs->host_ctx, surf, 808u);
#if defined(__APPLE__)
    CHECK(pick_probe.calls.load(std::memory_order_acquire) == 1);
    CHECK(pick_probe.status.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
#endif
  }
  nv_os_modules_filesystem_destroy(fs);

  // Haptics ops table validation.
  const NvModHapticsHostOps* hap = nv_os_modules_haptics_create();
  CHECK(hap != nullptr);
  CHECK(hap->abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(hap->struct_size == sizeof(NvModHapticsHostOps));
  CHECK(hap->interface_id == NV_MOD_HAPTICS_SERVICE_ID);
  CHECK(hap->schema_hash == NV_MOD_HAPTICS_SCHEMA_HASH);
#if defined(__APPLE__)
  CHECK(hap->impact(hap->host_ctx, surf, NV_HYBRID_IMPACT_STYLE_LIGHT) == NV_MOD_OK);
  CHECK(hap->notification(hap->host_ctx, surf, NV_HYBRID_NOTIFICATION_HAPTIC_SUCCESS) == NV_MOD_OK);
  CHECK(hap->selection(hap->host_ctx, surf) == NV_MOD_OK);
#else
  CHECK(hap->selection(hap->host_ctx, surf) == NV_MOD_UNSUPPORTED);
#endif
  nv_os_modules_haptics_destroy(hap);

  // SecureStore ops table validation + key check (+ Apple Keychain round-trip).
  const NvModSecureStoreHostOps* sec = nv_os_modules_secure_store_create();
  CHECK(sec != nullptr);
  CHECK(sec->abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(sec->struct_size == sizeof(NvModSecureStoreHostOps));
  CHECK(sec->interface_id == NV_MOD_SECURE_STORE_SERVICE_ID);
  CHECK(sec->schema_hash == NV_MOD_SECURE_STORE_SCHEMA_HASH);
  std::vector<uint8_t> sec_out;
  CHECK(sec->get(sec->host_ctx, surf, nullptr, 0u, reinterpret_cast<const uint8_t*>("a"), 1u,
                 &collect_bytes, &sec_out) == NV_MOD_INVALID_ARG);
#if defined(__APPLE__)
  const std::string svc = "io.github.nativeview.os_modules.sec.test." + std::to_string(static_cast<long>(::getpid()));
  const std::string acct = "probe";
  const std::vector<uint8_t> payload = {'o', 's', 0x00u, 0xFFu};
  uint8_t del = 0u;
  (void)sec->delete_(
      sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
      reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), &del);
  const int32_t set_rc = sec->set(
      sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
      reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), payload.data(), payload.size());
  if (set_rc == NV_MOD_OK) {
    CHECK(sec->get(sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
                   reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), &collect_bytes,
                   &sec_out) == NV_MOD_OK);
    CHECK(sec_out == payload);
    CHECK(sec->delete_(
              sec->host_ctx, surf, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
              reinterpret_cast<const uint8_t*>(acct.data()), acct.size(), &del) == NV_MOD_OK &&
          del == 1u);
  } else {
    CHECK(set_rc == NV_MOD_PERMISSION_DENIED || set_rc == NV_MOD_IO_ERROR);
  }
#endif
  nv_os_modules_secure_store_destroy(sec);

  // Linking ops table validation + inbound queue & wake-up + OS can_open_url.
  EventProbe probe;
  const NvDirectEventSink sink{&probe, &on_event};
  const NvModLinkingHostOps* link = nv_os_modules_linking_create();
  CHECK(link != nullptr);
  CHECK(link->abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(link->struct_size == sizeof(NvModLinkingHostOps));
  CHECK(link->interface_id == NV_MOD_LINKING_SERVICE_ID);
  CHECK(link->schema_hash == NV_MOD_LINKING_SCHEMA_HASH);
  uint8_t can = 0u;
  const std::string bad_url = "not a url";
  CHECK(link->can_open_url(
            link->host_ctx, surf, reinterpret_cast<const uint8_t*>(bad_url.data()),
            bad_url.size(), &can) == NV_MOD_INVALID_ARG);
#if defined(__APPLE__)
  const std::string https_url = "https://example.com";
  CHECK(link->can_open_url(
            link->host_ctx, surf, reinterpret_cast<const uint8_t*>(https_url.data()),
            https_url.size(), &can) == NV_MOD_OK &&
        can == 1u);
  const std::string bogus_url = "nv-bogus-scheme-capi-xyz://open";
  CHECK(link->can_open_url(
            link->host_ctx, surf, reinterpret_cast<const uint8_t*>(bogus_url.data()),
            bogus_url.size(), &can) == NV_MOD_OK &&
        can == 0u);
#endif
  nv_os_modules_linking_set_event_sink(link, sink);
  const std::string deep = "  nv://os-modules/deep?ok=1\n";
  CHECK(nv_os_modules_linking_on_url_opened(
            link, reinterpret_cast<const uint8_t*>(deep.data()), deep.size(),
            NvSurfaceToken{0u, 0u}) == NV_MOD_OK);
  CHECK(probe.url_events.load(std::memory_order_relaxed) == 1);
  CHECK(nv_os_modules_linking_on_url_opened(
            link, reinterpret_cast<const uint8_t*>(bad_url.data()), bad_url.size(),
            NvSurfaceToken{0u, 0u}) == NV_MOD_INVALID_ARG);
  CHECK(probe.url_events.load(std::memory_order_relaxed) == 1);
  std::string popped;
  CHECK(link->take_pending_url(link->host_ctx, surf, &collect_str, &popped) == NV_MOD_OK);
  CHECK(popped == "nv://os-modules/deep?ok=1");
  CHECK(link->take_pending_url(link->host_ctx, surf, &collect_str, &popped) == NV_MOD_OK_NONE);
  nv_os_modules_linking_set_event_sink(link, NvDirectEventSink{nullptr, nullptr});
  nv_os_modules_linking_destroy(link);

  // SystemEnv ops table validation + live get_theme / get_locale + retained seed watching.
  const NvModSystemEnvHostOps* sys = nv_os_modules_system_env_create();
  CHECK(sys != nullptr);
  CHECK(sys->abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(sys->struct_size == sizeof(NvModSystemEnvHostOps));
  CHECK(sys->interface_id == NV_MOD_SYSTEM_ENV_SERVICE_ID);
  CHECK(sys->schema_hash == NV_MOD_SYSTEM_ENV_SCHEMA_HASH);
  NvHybridRawThemeSnapshot theme{};
  CHECK(sys->get_theme(sys->host_ctx, surf, &theme) == NV_MOD_OK);
  CHECK(theme.font_scale_x1000 >= 500u && theme.font_scale_x1000 <= 3500u);
  CHECK(theme.scale_factor_x100 >= 50u && theme.scale_factor_x100 <= 800u);
  CHECK(theme.accent_rgba != 0u);
  std::vector<uint8_t> locale_wire;
  CHECK(sys->get_locale(sys->host_ctx, surf, &collect_bytes, &locale_wire) == NV_MOD_OK);
  CHECK(!locale_wire.empty());
  CHECK(nv_os_modules_system_env_start_watching(sys, sink, 1u, NvSurfaceToken{0u, 0u}) ==
        NV_MOD_OK);
  CHECK(probe.theme_events.load(std::memory_order_relaxed) >= 1);
  CHECK(probe.locale_events.load(std::memory_order_relaxed) >= 1);
  nv_os_modules_system_env_stop_watching(sys);
  nv_os_modules_system_env_destroy(sys);

  // AppScene ops table validation (Apple).
  nv_os_modules_app_scene_destroy(nullptr);
#if defined(__APPLE__)
  const NvModAppSceneHostOps* scene = nv_os_modules_app_scene_create();
  CHECK(scene != nullptr);
  CHECK(scene->abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(scene->struct_size == sizeof(NvModAppSceneHostOps));
  CHECK(scene->interface_id == NV_MOD_APP_SCENE_SERVICE_ID);
  CHECK(scene->schema_hash == NV_MOD_APP_SCENE_SCHEMA_HASH);
  NvHybridAppSceneCapabilities scene_caps{};
  CHECK(scene->capabilities(scene->host_ctx, surf, &scene_caps) == NV_MOD_OK);
  CHECK(scene_caps.supports_multi_surface && scene_caps.supports_accessory_mode &&
        scene_caps.supports_anchored_flyout && scene_caps.supports_app_badge);
  nv_os_modules_app_scene_set_event_sink(scene, sink);
  nv_os_modules_app_scene_destroy(scene);
#endif

  std::puts("nv_os_modules_c_api_test: PASS");
  return 0;
}
