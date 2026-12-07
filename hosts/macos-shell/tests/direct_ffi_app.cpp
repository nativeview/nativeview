// Fixture `cdylib` implementing `NV_IFACE_SURFACE`, `NV_IFACE_DEV`, `NV_IFACE_COMPONENT`, and
// `NV_IFACE_DIRECT_HOST` to exercise all 6 Direct-FFI OS modules + retained event hot-reload
// replay end-to-end against real `libnv_runtime` v8.
#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/generated/nv_abi.generated.h>
#include <nv/haptics/HapticsHybridSpec.generated.hpp>
#include <nv/host/bin_codec.hpp>
#include <nv/host/direct_hybrid.hpp>
#include <nv/host/nv02_builder.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/linking/LinkingHybridSpec.generated.hpp>
#include <nv/secure_store/SecureStoreHybridSpec.generated.hpp>
#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

namespace {

using nv::host::BytesSinkCollector;
using nv::host::Key64;
using nv::host::Nv02FrameBuilder;
using nv::host::WireReader;
using nv::host::WireWriter;

struct DirectApp {
  uint32_t surface_id = 1u;
  bool dirty = true;
  bool built = false;
  std::vector<uint8_t> frame_buf;
  NvDirectHostEnv env{};
  bool has_env = false;
  uint32_t theme_events = 0u;
  uint32_t locale_events = 0u;
  uint32_t url_events = 0u;
  nv::hybrid::RawThemeSnapshot last_theme{};
  std::string last_url;
  uint32_t async_completions = 0u;
  int32_t last_async_status = 0;
  std::string last_async_text;
  std::string state_marker = "v1";
  std::string last_summary;
  nv::host::OwnedEvents emitted;
  nv::host::OwnedEvents drained;

  void rebuild_label() {
    char buf[256];
    std::snprintf(
        buf,
        sizeof(buf),
        "state=%s theme_ev=%u scheme=%u accent=%08X url_ev=%u url=%s async=%u",
        state_marker.c_str(),
        theme_events,
        static_cast<unsigned>(last_theme.colorScheme),
        static_cast<unsigned>(last_theme.accentRgba),
        url_events,
        last_url.c_str(),
        async_completions);
    last_summary = buf;
    dirty = true;
  }
};

template <typename Ops>
const Ops *resolve_ops(const DirectApp &app, uint32_t iface_id, uint64_t schema_hash) noexcept {
  if (!app.has_env || app.env.get_host_ops == nullptr) return nullptr;
  return static_cast<const Ops *>(app.env.get_host_ops(app.env.env_ctx, iface_id, schema_hash, sizeof(Ops)));
}

/// Drains every pending deep link for this surface, keeping the last (`url_received` is a wake-up).
bool drain_pending_urls(DirectApp &app) {
  const auto *lnk = resolve_ops<NvModLinkingHostOps>(app, NV_MOD_LINKING_SERVICE_ID, NV_MOD_LINKING_SCHEMA_HASH);
  if (lnk == nullptr || lnk->take_pending_url == nullptr) return false;
  bool drained = false;
  for (;;) {
    BytesSinkCollector sink;
    if (lnk->take_pending_url(lnk->host_ctx, app.env.surface, &BytesSinkCollector::callback, &sink) != NV_MOD_OK ||
        !sink.called() || sink.violated()) {
      return drained;
    }
    app.last_url = sink.take_string();
    drained = true;
  }
}

void emit_result(DirectApp &app, std::string_view name, bool ok, std::string_view detail) {
  nv::host::BinWriter w;
  const auto m = w.begin_map(2u);
  w.write_map_key("ok");
  w.write_bool(ok);
  w.write_map_key("detail");
  w.write_str(detail);
  w.end(m);
  (void)app.emitted.push_custom(app.surface_id, 1u, 1u, name, w.bytes());
}

NvAppHandle create_app(uint32_t surface_id) {
  auto *app = new DirectApp();
  app->surface_id = surface_id;
  app->rebuild_label();
  return app;
}

void destroy_app(NvAppHandle h) {
  delete static_cast<DirectApp *>(h);
}

NvBufferSlice render_app(NvAppHandle h, uint64_t frame_id) {
  auto *app = static_cast<DirectApp *>(h);
  if (!app->dirty) return NvBufferSlice{nullptr, 0u};
  app->dirty = false;
  auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
  Nv02FrameBuilder b(frame_id == 0u ? 1u : frame_id);
  if (!app->built) {
    b.declare_core_tables().create_nodes({1u, 2u});
    b.set_children(1u, {2u});
    app->built = true;
  }
  b.set_string(slot(NV_TABLE_TEXT_KEY), 2u, NV_TABLE_TEXT_TEXT.word, app->last_summary);
  app->frame_buf = b.finish();
  return NvBufferSlice{app->frame_buf.data(), app->frame_buf.size()};
}

uint32_t dispatch_app(NvAppHandle h, NvEventBatch batch) {
  auto *app = static_cast<DirectApp *>(h);
  bool changed = false;
  for (uint32_t i = 0u; i < batch.event_count; ++i) {
    const NvEvent &ev = batch.events[i];
    if (!nv::host::is_custom_event(ev)) continue;
    const std::string_view name = nv::host::event_custom_name(ev, batch);
    if (name == "exercise_all") {
      bool all_ok = true;
      std::string detail;
      const auto *clip = resolve_ops<NvModClipboardHostOps>(
          *app, NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH);
      if (clip == nullptr) {
        all_ok = false;
        detail += "clip_null;";
      } else {
        std::string large(20000u, 'A');
        large.append("-nv-direct-ffi-🚀");
        int32_t st = clip->write_text(
            clip->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(large.data()), large.size());
        uint8_t has = 0u;
        int32_t st_has = clip->has_text(clip->host_ctx, app->env.surface, &has);
        BytesSinkCollector read_sink;
        int32_t st_read = clip->read_text(clip->host_ctx, app->env.surface, &BytesSinkCollector::callback, &read_sink);
        std::string got = read_sink.take_string();
        if (st != NV_MOD_OK || st_has != NV_MOD_OK || has != 1u || st_read != NV_MOD_OK || got != large) {
          all_ok = false;
          detail += "clip_roundtrip_fail;";
        }
        // Async clipboard read completes inline through runtime DirectAsyncSlab.
        if (app->env.alloc_async_slot != nullptr && app->env.async_done != nullptr) {
          const uint64_t req_id = app->env.alloc_async_slot(
              app->env.env_ctx, app->env.surface, 42u, clip->cancel, clip->host_ctx);
          if (req_id == 0u) {
            all_ok = false;
            detail += "clip_alloc_async_zero;";
          } else {
            int32_t st_async = clip->read_text_async(
                clip->host_ctx, app->env.surface, req_id, app->env.async_done, app->env.env_ctx);
            if (st_async != NV_MOD_OK) {
              all_ok = false;
              detail += "clip_async_fail;";
            }
          }
        }
        int32_t st_clr = clip->clear(clip->host_ctx, app->env.surface);
        uint8_t has_after = 1u;
        (void)clip->has_text(clip->host_ctx, app->env.surface, &has_after);
        if (st_clr != NV_MOD_OK || has_after != 0u) {
          all_ok = false;
          detail += "clip_clear_fail;";
        }
      }

      const auto *fs = resolve_ops<NvModFilesystemHostOps>(
          *app, NV_MOD_FILESYSTEM_SERVICE_ID, NV_MOD_FILESYSTEM_SCHEMA_HASH);
      if (fs == nullptr) {
        all_ok = false;
        detail += "fs_null;";
      } else {
        for (uint8_t k = 1u; k <= 6u; ++k) {
          BytesSinkCollector sink;
          int32_t st = fs->standard_path(fs->host_ctx, app->env.surface, k, &BytesSinkCollector::callback, &sink);
          std::string p = sink.take_string();
          if (st != NV_MOD_OK || p.empty() || p[0] != '/') {
            all_ok = false;
            detail += "fs_path_" + std::to_string(k) + ";";
          }
        }
      }

      const auto *sec = resolve_ops<NvModSecureStoreHostOps>(
          *app, NV_MOD_SECURE_STORE_SERVICE_ID, NV_MOD_SECURE_STORE_SCHEMA_HASH);
      if (sec == nullptr) {
        all_ok = false;
        detail += "sec_null;";
      } else {
        const std::string svc = "io.github.nativeview.test.direct." + std::to_string(static_cast<unsigned long long>(app->surface_id));
        const std::string acc = "token";
        // Invalid empty key check.
        int32_t bad_st = sec->set(
            sec->host_ctx, app->env.surface, nullptr, 0u, reinterpret_cast<const uint8_t *>(acc.data()), acc.size(),
            nullptr, 0u);
        if (bad_st != NV_MOD_INVALID_ARG) {
          all_ok = false;
          detail += "sec_empty_key;";
        }
        std::vector<uint8_t> payload(18000u);
        for (size_t idx = 0u; idx < payload.size(); ++idx) payload[idx] = static_cast<uint8_t>((idx * 31u + 7u) & 0xFFu);
        int32_t st_set = sec->set(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t *>(acc.data()), acc.size(), payload.data(), payload.size());
        BytesSinkCollector get_sink;
        int32_t st_get = sec->get(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t *>(acc.data()), acc.size(), &BytesSinkCollector::callback, &get_sink);
        uint8_t deleted = 0u;
        int32_t st_del = sec->delete_(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t *>(acc.data()), acc.size(), &deleted);
        uint8_t deleted_again = 1u;
        int32_t st_del2 = sec->delete_(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t *>(acc.data()), acc.size(), &deleted_again);
        if (st_set != NV_MOD_OK || st_get != NV_MOD_OK || get_sink.take_bytes() != payload ||
            st_del != NV_MOD_OK || deleted != 1u || st_del2 != NV_MOD_OK || deleted_again != 0u) {
          all_ok = false;
          detail += "sec_roundtrip_fail;";
        }
      }

      const auto *lnk = resolve_ops<NvModLinkingHostOps>(
          *app, NV_MOD_LINKING_SERVICE_ID, NV_MOD_LINKING_SCHEMA_HASH);
      if (lnk == nullptr) {
        all_ok = false;
        detail += "lnk_null;";
      } else {
        const std::string https = "https://example.com";
        const std::string bogus = "nv-definitely-bogus-scheme-999://x";
        const std::string invalid = "not a url";
        uint8_t can_https = 0u, can_bogus = 1u, can_invalid = 0u;
        int32_t s1 = lnk->can_open_url(
            lnk->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(https.data()), https.size(), &can_https);
        int32_t s2 = lnk->can_open_url(
            lnk->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(bogus.data()), bogus.size(), &can_bogus);
        int32_t s3 = lnk->can_open_url(
            lnk->host_ctx, app->env.surface, reinterpret_cast<const uint8_t *>(invalid.data()), invalid.size(), &can_invalid);
        if (s1 != NV_MOD_OK || can_https != 1u || s2 != NV_MOD_OK || can_bogus != 0u || s3 != NV_MOD_INVALID_ARG) {
          all_ok = false;
          detail += "lnk_can_open_fail;";
        }
      }

      const auto *sys = resolve_ops<NvModSystemEnvHostOps>(
          *app, NV_MOD_SYSTEM_ENV_SERVICE_ID, NV_MOD_SYSTEM_ENV_SCHEMA_HASH);
      if (sys == nullptr) {
        all_ok = false;
        detail += "sys_null;";
      } else {
        NvHybridRawThemeSnapshot raw_theme{};
        int32_t st_t = sys->get_theme(sys->host_ctx, app->env.surface, &raw_theme);
        BytesSinkCollector loc_sink;
        int32_t st_l = sys->get_locale(sys->host_ctx, app->env.surface, &BytesSinkCollector::callback, &loc_sink);
        auto loc_bytes = loc_sink.take_bytes();
        WireReader lr(loc_bytes);
        auto loc = nv::hybrid::LocaleSnapshot::decode_wire(lr);
        if (st_t != NV_MOD_OK || raw_theme.font_scale_x1000 == 0u || raw_theme.scale_factor_x100 == 0u ||
            st_l != NV_MOD_OK || !lr.require_end() || loc.language.empty() || loc.timezone.empty()) {
          all_ok = false;
          detail += "sys_snapshot_fail;";
        }
      }

      const auto *hap = resolve_ops<NvModHapticsHostOps>(
          *app, NV_MOD_HAPTICS_SERVICE_ID, NV_MOD_HAPTICS_SCHEMA_HASH);
      if (hap == nullptr) {
        all_ok = false;
        detail += "hap_null;";
      } else {
        if (hap->impact(hap->host_ctx, app->env.surface, static_cast<uint8_t>(nv::hybrid::ImpactStyle::Light)) != NV_MOD_OK ||
            hap->notification(hap->host_ctx, app->env.surface, static_cast<uint8_t>(nv::hybrid::NotificationHaptic::Success)) != NV_MOD_OK ||
            hap->selection(hap->host_ctx, app->env.surface) != NV_MOD_OK) {
          all_ok = false;
          detail += "hap_fail;";
        }
      }

      emit_result(*app, "onExerciseAll", all_ok, all_ok ? "ok" : detail);
      changed = true;
    } else if (name == "mark_state") {
      app->state_marker = "reloaded_ok";
      app->rebuild_label();
      changed = true;
    }
  }
  return changed ? 1u : 0u;
}

uint32_t set_props_app(NvAppHandle, const NvMapEntry *, uint32_t) {
  return 0u;
}

NvEventBatch drain_emitted_app(NvAppHandle h) {
  auto *app = static_cast<DirectApp *>(h);
  app->drained.clear();
  app->drained.swap(app->emitted);
  return app->drained.batch();
}

uint32_t apply_hot_patch_app(NvAppHandle, NvBufferSlice) {
  return 0u;
}

NvBufferSlice snapshot_state_app(NvAppHandle h) {
  auto *app = static_cast<DirectApp *>(h);
  return NvBufferSlice{reinterpret_cast<const uint8_t *>(app->state_marker.data()), app->state_marker.size()};
}

void restore_state_app(NvAppHandle h, NvBufferSlice state) {
  auto *app = static_cast<DirectApp *>(h);
  if (state.ptr != nullptr && state.len > 0u) {
    app->state_marker.assign(reinterpret_cast<const char *>(state.ptr), state.len);
  }
  app->rebuild_label();
}

void bind_direct_host_app(NvAppHandle h, const NvDirectHostEnv *env) {
  auto *app = static_cast<DirectApp *>(h);
  if (env == nullptr) {
    app->env = NvDirectHostEnv{};
    app->has_env = false;
  } else {
    app->env = *env;
    app->has_env = true;
  }
}

uint32_t dispatch_direct_completion_app(
    NvAppHandle h, uint64_t /*local_req_id*/, int32_t status, const uint8_t *ptr, size_t len) {
  auto *app = static_cast<DirectApp *>(h);
  app->async_completions += 1u;
  app->last_async_status = status;
  if (ptr != nullptr && len > 0u) {
    app->last_async_text.assign(reinterpret_cast<const char *>(ptr), len);
  } else {
    app->last_async_text.clear();
  }
  app->rebuild_label();
  return 1u;
}

uint32_t dispatch_direct_event_app(
    NvAppHandle h, NvHostServiceId service_id, uint32_t event_id, uint32_t /*flags*/, const uint8_t *ptr, size_t len) {
  auto *app = static_cast<DirectApp *>(h);
  const std::span<const uint8_t> sp(len > 0u ? ptr : nullptr, len);
  if (service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID && event_id == NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED) {
    WireReader r(sp);
    auto snap = nv::hybrid::RawThemeSnapshot::decode_wire(r);
    if (r.require_end()) {
      app->theme_events += 1u;
      app->last_theme = snap;
      app->rebuild_label();
      return 1u;
    }
  } else if (service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID && event_id == NV_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED) {
    app->locale_events += 1u;
    app->rebuild_label();
    return 1u;
  } else if (service_id == NV_MOD_LINKING_SERVICE_ID && event_id == NV_MOD_LINKING_EVENT_URL_RECEIVED) {
    if (len != 0u) return 0u;
    app->url_events += 1u;
    (void)drain_pending_urls(*app);
    app->rebuild_label();
    return 1u;
  }
  return 0u;
}

constexpr NvSurfaceApi kSurface{&create_app, &destroy_app, &render_app, &dispatch_app, nullptr, nullptr};
constexpr NvComponentApi kComponent{&set_props_app, &drain_emitted_app};
constexpr NvDevApi kDev{&apply_hot_patch_app, &snapshot_state_app, &restore_state_app};
constexpr NvDirectHostApi kDirectHost{
    &bind_direct_host_app, &dispatch_direct_completion_app, &dispatch_direct_event_app};

}  // namespace

extern "C" __attribute__((visibility("default"))) const void *nv_get_interface(uint32_t id) {
  if (id == NV_IFACE_SURFACE) return &kSurface;
  if (id == NV_IFACE_COMPONENT) return &kComponent;
  if (id == NV_IFACE_DEV) return &kDev;
  if (id == NV_IFACE_DIRECT_HOST) return &kDirectHost;
  return nullptr;
}
