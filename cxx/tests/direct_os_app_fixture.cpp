// Real `cdylib` app fixture exercising `NVE_IFACE_DIRECT_HOST` (`NveDirectHostApi`) end-to-end:
// resolves registered `NveMod*HostOps` tables via `NveDirectHostEnv`, invokes sync & async host
// capabilities, receives `DirectEventHub` retained/push events (`theme_changed`, `locale_changed`,
// `url_received`), and renders live diagnostic summary strings as NVE Text nodes.
#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nve/generated/nve_abi.generated.h>
#include <nve/generated/nve_tables.generated.h>
#include <nve/haptics/HapticsHybridSpec.generated.hpp>
#include <nve/host/nve2_writer.hpp>
#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <cstdint>
#include <cstring>
#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace {

using nve::host::BytesSinkCollector;
using nve::host::Nve2Writer;
using nve::host::WireReader;
using nve::hybrid::LocaleSnapshot;
using nve::hybrid::RawThemeSnapshot;

constexpr uint32_t kRootId = 1u;
constexpr uint32_t kBtnClipProbe = 2u;
constexpr uint32_t kTextStatus = 3u;
constexpr uint32_t kTextEvents = 4u;
constexpr uint32_t kTextAsync = 5u;

struct DirectOsApp {
  bool has_env = false;
  NveDirectHostEnv env{};
  bool dirty = true;
  bool frame_emitted = false;
  Nve2Writer writer;

  // Sync probe results (resolved directly via `env.get_host_ops`).
  std::string temp_path;
  int32_t temp_status = 0;
  int32_t haptics_status = 0;
  std::string launch_url;  // First deep link drained via `take_pending_url` on bind.
  int32_t theme_status = 0;
  uint8_t polled_scheme = 0u;
  uint16_t polled_scale = 0u;
  std::string polled_locale;

  // Clipboard probe results (triggered on pressing `kBtnClipProbe`).
  std::string clip_text;
  int32_t clip_status = 0;
  int32_t clip_has_text = -1;
  uint64_t pending_async_local_id = 0u;
  int32_t async_clip_status = 0;
  std::string async_clip_text;
  uint32_t async_completions = 0u;

  // Push / retained events delivered via `dispatch_direct_event`.
  uint32_t theme_event_count = 0u;
  uint8_t last_event_scheme = 0u;
  uint16_t last_event_scale = 0u;
  uint32_t last_event_accent = 0u;
  uint32_t locale_event_count = 0u;
  std::string last_event_locale;
  uint32_t url_event_count = 0u;
  std::string last_event_url;

  template <typename Ops>
  const Ops* resolve_ops(NveInterfaceId id, uint64_t hash) const noexcept {
    if (!has_env || env.get_host_ops == nullptr) return nullptr;
    const void* raw = env.get_host_ops(env.env_ctx, id, hash, sizeof(Ops));
    return static_cast<const Ops*>(raw);
  }

  /// Pops one pending deep link for this surface (`std::nullopt` when empty or unavailable).
  std::optional<std::string> take_pending_url() const {
    const auto* lnk = resolve_ops<NveModLinkingHostOps>(
        NVE_MOD_LINKING_SERVICE_ID, NVE_MOD_LINKING_SCHEMA_HASH);
    if (lnk == nullptr || lnk->take_pending_url == nullptr) return std::nullopt;
    BytesSinkCollector sink;
    const int32_t st =
        lnk->take_pending_url(lnk->host_ctx, env.surface, &BytesSinkCollector::callback, &sink);
    if (st != NVE_MOD_OK || !sink.called() || sink.violated()) return std::nullopt;
    return sink.take_string();
  }

  void run_initial_probes() {
    if (const auto* fs = resolve_ops<NveModFilesystemHostOps>(
            NVE_MOD_FILESYSTEM_SERVICE_ID, NVE_MOD_FILESYSTEM_SCHEMA_HASH);
        fs != nullptr && fs->standard_path != nullptr) {
      BytesSinkCollector sink;
      temp_status = fs->standard_path(
          fs->host_ctx, env.surface, NVE_HYBRID_STANDARD_PATH_KIND_TEMP,
          &BytesSinkCollector::callback, &sink);
      if (temp_status == NVE_MOD_OK && sink.called() && !sink.violated()) {
        temp_path = sink.take_string();
      }
    } else {
      temp_status = NVE_MOD_NOT_FOUND;
    }

    if (const auto* hap = resolve_ops<NveModHapticsHostOps>(
            NVE_MOD_HAPTICS_SERVICE_ID, NVE_MOD_HAPTICS_SCHEMA_HASH);
        hap != nullptr && hap->selection != nullptr) {
      haptics_status = hap->selection(hap->host_ctx, env.surface);
    } else {
      haptics_status = NVE_MOD_NOT_FOUND;
    }

    launch_url.clear();
    while (auto url = take_pending_url()) {
      if (launch_url.empty()) launch_url = std::move(*url);
    }

    if (const auto* se = resolve_ops<NveModSystemEnvHostOps>(
            NVE_MOD_SYSTEM_ENV_SERVICE_ID, NVE_MOD_SYSTEM_ENV_SCHEMA_HASH);
        se != nullptr) {
      if (se->get_theme != nullptr) {
        NveHybridRawThemeSnapshot raw{};
        theme_status = se->get_theme(se->host_ctx, env.surface, &raw);
        if (theme_status == NVE_MOD_OK) {
          polled_scheme = raw.color_scheme;
          polled_scale = raw.scale_factor_x100;
        }
      }
      if (se->get_locale != nullptr) {
        BytesSinkCollector sink;
        const int32_t lst = se->get_locale(
            se->host_ctx, env.surface, &BytesSinkCollector::callback, &sink);
        if (lst == NVE_MOD_OK && sink.called() && !sink.violated()) {
          WireReader wr(sink.bytes());
          const LocaleSnapshot loc = LocaleSnapshot::decode_wire(wr);
          if (wr.require_end()) polled_locale = loc.tag;
        }
      }
    } else {
      theme_status = NVE_MOD_NOT_FOUND;
    }
    dirty = true;
  }

  void run_clipboard_probe() {
    const auto* cb = resolve_ops<NveModClipboardHostOps>(
        NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH);
    if (cb == nullptr) {
      clip_status = NVE_MOD_NOT_FOUND;
      dirty = true;
      return;
    }
    constexpr std::string_view kProbe = "nve-direct-cdylib-probe";
    clip_status = cb->write_text(
        cb->host_ctx, env.surface, reinterpret_cast<const uint8_t*>(kProbe.data()), kProbe.size());
    if (clip_status == NVE_MOD_OK) {
      uint8_t has = 0u;
      if (cb->has_text(cb->host_ctx, env.surface, &has) == NVE_MOD_OK) {
        clip_has_text = static_cast<int32_t>(has);
      }
      BytesSinkCollector sink;
      const int32_t rst = cb->read_text(
          cb->host_ctx, env.surface, &BytesSinkCollector::callback, &sink);
      if (rst == NVE_MOD_OK && sink.called() && !sink.violated()) {
        clip_text = sink.take_string();
      }
      if (cb->read_text_async != nullptr && env.alloc_async_slot != nullptr && env.async_done != nullptr) {
        const uint64_t local_id = ++pending_async_local_id;
        const uint64_t slab_id = env.alloc_async_slot(
            env.env_ctx, env.surface, local_id, cb->cancel, cb->host_ctx);
        if (slab_id != 0u) {
          const int32_t ast = cb->read_text_async(
              cb->host_ctx, env.surface, slab_id, env.async_done, nullptr);
          if (ast != NVE_MOD_OK) {
            async_clip_status = ast;
          }
        }
      }
    }
    dirty = true;
  }

  std::string status_line() const {
    return "fs=" + std::to_string(temp_status) +
           ";has_temp=" + std::string(temp_path.empty() ? "0" : "1") +
           ";hap=" + std::to_string(haptics_status) +
           ";thm=" + std::to_string(theme_status) +
           ";sc=" + std::to_string(polled_scale) +
           ";loc=" + polled_locale +
           ";launch=" + launch_url +
           ";clip=" + std::to_string(clip_status) +
           ";has=" + std::to_string(clip_has_text) +
           ";ct=" + clip_text;
  }

  std::string events_line() const {
    return "tev=" + std::to_string(theme_event_count) +
           ";es=" + std::to_string(last_event_scheme) +
           ";esc=" + std::to_string(last_event_scale) +
           ";eacc=" + std::to_string(last_event_accent) +
           ";lev=" + std::to_string(locale_event_count) +
           ";eloc=" + last_event_locale +
           ";uev=" + std::to_string(url_event_count) +
           ";url=" + last_event_url;
  }

  std::string async_line() const {
    return "ac=" + std::to_string(async_completions) +
           ";ast=" + std::to_string(async_clip_status) +
           ";at=" + async_clip_text;
  }
};

NveAppHandle app_create(NveSurfaceId) { return new DirectOsApp(); }
void app_destroy(NveAppHandle h) { delete static_cast<DirectOsApp*>(h); }

void app_bind_direct_host(NveAppHandle h, const NveDirectHostEnv* env) {
  auto* app = static_cast<DirectOsApp*>(h);
  if (app == nullptr) return;
  if (env == nullptr) {
    app->has_env = false;
    app->env = NveDirectHostEnv{};
    return;
  }
  app->env = *env;
  app->has_env = true;
  app->run_initial_probes();
}

uint32_t app_dispatch_direct_completion(
    NveAppHandle h, uint64_t /*local_req_id*/, int32_t status, const uint8_t* ptr, size_t len) {
  auto* app = static_cast<DirectOsApp*>(h);
  if (app == nullptr) return 0u;
  app->async_completions += 1u;
  app->async_clip_status = status;
  if (status == NVE_MOD_OK && ptr != nullptr && len > 0u) {
    app->async_clip_text.assign(reinterpret_cast<const char*>(ptr), len);
  } else {
    app->async_clip_text.clear();
  }
  app->dirty = true;
  return 1u;
}

uint32_t app_dispatch_direct_event(
    NveAppHandle h,
    NveHostServiceId service_id,
    uint32_t event_id,
    uint32_t /*flags*/,
    const uint8_t* ptr,
    size_t len) {
  auto* app = static_cast<DirectOsApp*>(h);
  if (app == nullptr) return 0u;
  const std::span<const uint8_t> bytes(len > 0u ? ptr : nullptr, len);
  if (service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID &&
      event_id == NVE_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED) {
    WireReader wr(bytes);
    const RawThemeSnapshot snap = RawThemeSnapshot::decode_wire(wr);
    if (wr.require_end()) {
      app->theme_event_count += 1u;
      app->last_event_scheme = static_cast<uint8_t>(snap.colorScheme);
      app->last_event_scale = snap.scaleFactorX100;
      app->last_event_accent = snap.accentRgba;
      app->dirty = true;
      return 1u;
    }
  } else if (service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID &&
             event_id == NVE_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED) {
    WireReader wr(bytes);
    const LocaleSnapshot loc = LocaleSnapshot::decode_wire(wr);
    if (wr.require_end()) {
      app->locale_event_count += 1u;
      app->last_event_locale = loc.tag;
      app->dirty = true;
      return 1u;
    }
  } else if (service_id == NVE_MOD_LINKING_SERVICE_ID &&
             event_id == NVE_MOD_LINKING_EVENT_URL_RECEIVED) {
    // Payload-free wake-up: drain the host's pending queue (the single source of truth).
    if (len != 0u) return 0u;
    app->url_event_count += 1u;
    while (auto url = app->take_pending_url()) app->last_event_url = std::move(*url);
    app->dirty = true;
    return 1u;
  }
  return 0u;
}

NveBufferSlice app_render_frame(NveAppHandle h, uint64_t frame_id) {
  auto* app = static_cast<DirectOsApp*>(h);
  if (app == nullptr || !app->dirty) return NveBufferSlice{nullptr, 0u};
  app->dirty = false;
  if (!app->frame_emitted) {
    app->frame_emitted = true;
    app->writer.create(kRootId);
    app->writer.create(kBtnClipProbe);
    app->writer.create(kTextStatus);
    app->writer.create(kTextEvents);
    app->writer.create(kTextAsync);
    app->writer.set_events(
        kBtnClipProbe, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_EVENTS_WORD,
        NVE_INTERACTION_EVENT_SET_PRESS);
    (void)app->writer.set_str(kBtnClipProbe, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, "Probe");
    const uint32_t kids[] = {kBtnClipProbe, kTextStatus, kTextEvents, kTextAsync};
    app->writer.set_children(kRootId, kids);
  }
  (void)app->writer.set_str(kTextStatus, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, app->status_line());
  (void)app->writer.set_str(kTextEvents, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, app->events_line());
  (void)app->writer.set_str(kTextAsync, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, app->async_line());
  const auto bytes = app->writer.finish(frame_id);
  return NveBufferSlice{bytes.data(), bytes.size()};
}

uint32_t app_dispatch_events(NveAppHandle h, NveEventBatch batch) {
  auto* app = static_cast<DirectOsApp*>(h);
  if (app == nullptr || batch.events == nullptr) return 0u;
  bool changed = false;
  for (uint32_t i = 0u; i < batch.event_count; ++i) {
    const NveEvent& ev = batch.events[i];
    if (ev.table == NVE_TABLE_INTERACTION &&
        ev.event == static_cast<uint32_t>(NVE_INTERACTION_EVENT_PRESS) &&
        ev.node == kBtnClipProbe) {
      app->run_clipboard_probe();
      changed = true;
    }
  }
  return changed ? 1u : 0u;
}

const NveSurfaceApi kSurfaceApi{
    &app_create,
    &app_destroy,
    &app_render_frame,
    &app_dispatch_events,
};

const NveDirectHostApi kDirectHostApi{
    &app_bind_direct_host,
    &app_dispatch_direct_completion,
    &app_dispatch_direct_event,
};

}  // namespace

extern "C" NVE_API const void* nve_get_interface(uint32_t interface_id) {
  if (interface_id == NVE_IFACE_SURFACE) return &kSurfaceApi;
  if (interface_id == NVE_IFACE_DIRECT_HOST) return &kDirectHostApi;
  return nullptr;
}
