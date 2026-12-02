// Mock Direct-FFI `cdylib` app for desktop JVM `-Xcheck:jni` end-to-end testing of all 6
// generated Kotlin `*HostBridge` JNI implementations against live `libnve_runtime` v8.
#include <nve/camera/CameraHybridSpec.generated.hpp>
#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nve/generated/nve_abi.generated.h>
#include <nve/haptics/HapticsHybridSpec.generated.hpp>
#include <nve/host/bin_codec.hpp>
#include <nve/host/direct_hybrid.hpp>
#include <nve/host/nve2_builder.hpp>
#include <nve/host/owned_events.hpp>
#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/secure_store/SecureStoreHybridSpec.generated.hpp>
#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <optional>
#include <string>
#include <vector>

namespace {

using nve::host::BytesSinkCollector;
using nve::host::Key64;
using nve::host::Nve2FrameBuilder;
using nve::host::WireReader;
using nve::host::WireWriter;

struct DirectJniApp {
  uint32_t surface_id = 1u;
  bool dirty = true;
  bool built = false;
  std::vector<uint8_t> frame_buf;
  NveDirectHostEnv env{};
  bool has_env = false;
  uint32_t theme_events = 0u;
  uint32_t locale_events = 0u;
  uint32_t url_events = 0u;
  nve::hybrid::RawThemeSnapshot last_theme{};
  std::string last_url;
  uint32_t launch_count = 0u;  // Deep links drained on bind (a fresh runtime's launch URL).
  std::string launch_url;
  uint32_t async_completions = 0u;
  int32_t last_async_status = 0;
  std::string last_async_text;
  bool pick_dismiss_ok = false;
  bool pick_null_codec_ok = false;
  std::string state_marker = "v1";
  std::string last_summary;
  nve::host::OwnedEvents emitted;
  nve::host::OwnedEvents drained;

  void rebuild_label() {
    char buf[512];
    std::snprintf(
        buf,
        sizeof(buf),
        "launch_n=%u launch=%s state=%s theme_ev=%u scheme=%u accent=%08X locale_ev=%u url_ev=%u url=%s async=%u async_len=%zu pick_dismiss=%u pick_null_codec=%u",
        launch_count,
        launch_url.c_str(),
        state_marker.c_str(),
        theme_events,
        static_cast<unsigned>(last_theme.colorScheme),
        static_cast<unsigned>(last_theme.accentRgba),
        locale_events,
        url_events,
        last_url.c_str(),
        async_completions,
        last_async_text.size(),
        pick_dismiss_ok ? 1u : 0u,
        pick_null_codec_ok ? 1u : 0u);
    last_summary = buf;
    dirty = true;
  }
};

template <typename Ops>
const Ops* resolve_ops(const DirectJniApp& app, uint32_t iface_id, uint64_t schema_hash) noexcept {
  if (!app.has_env || app.env.get_host_ops == nullptr) return nullptr;
  return static_cast<const Ops*>(app.env.get_host_ops(app.env.env_ctx, iface_id, schema_hash, sizeof(Ops)));
}

/// Pops one pending deep link for this surface (`std::nullopt` when the queue is empty).
std::optional<std::string> take_pending_url(const DirectJniApp& app) {
  const auto* lnk = resolve_ops<NveModLinkingHostOps>(app, NVE_MOD_LINKING_SERVICE_ID, NVE_MOD_LINKING_SCHEMA_HASH);
  if (lnk == nullptr || lnk->take_pending_url == nullptr) return std::nullopt;
  BytesSinkCollector sink;
  if (lnk->take_pending_url(lnk->host_ctx, app.env.surface, &BytesSinkCollector::callback, &sink) != NVE_MOD_OK ||
      !sink.called() || sink.violated()) {
    return std::nullopt;
  }
  return sink.take_string();
}

void emit_result(DirectJniApp& app, std::string_view name, bool ok, std::string_view detail) {
  nve::host::BinWriter w;
  const auto m = w.begin_map(2u);
  w.write_map_key("ok");
  w.write_bool(ok);
  w.write_map_key("detail");
  w.write_str(detail);
  w.end(m);
  (void)app.emitted.push_custom(app.surface_id, 1u, 1u, name, w.bytes());
}

NveAppHandle create_app(uint32_t surface_id) {
  auto* app = new DirectJniApp();
  app->surface_id = surface_id;
  app->rebuild_label();
  return app;
}

void destroy_app(NveAppHandle h) { delete static_cast<DirectJniApp*>(h); }

NveBufferSlice render_app(NveAppHandle h, uint64_t frame_id) {
  auto* app = static_cast<DirectJniApp*>(h);
  if (!app->dirty) return NveBufferSlice{nullptr, 0u};
  app->dirty = false;
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  Nve2FrameBuilder b(frame_id == 0u ? 1u : frame_id);
  if (!app->built) {
    b.declare_core_tables().create_nodes({1u, 2u});
    b.set_children(1u, {2u});
    app->built = true;
  }
  b.set_string(slot(NVE_TABLE_TEXT_KEY), 2u, NVE_TABLE_TEXT_TEXT.word, app->last_summary);
  app->frame_buf = b.finish();
  return NveBufferSlice{app->frame_buf.data(), app->frame_buf.size()};
}

uint32_t dispatch_app(NveAppHandle h, NveEventBatch batch) {
  auto* app = static_cast<DirectJniApp*>(h);
  bool changed = false;
  for (uint32_t i = 0u; i < batch.event_count; ++i) {
    const NveEvent& ev = batch.events[i];
    if (!nve::host::is_custom_event(ev)) continue;
    const std::string_view name = nve::host::event_custom_name(ev, batch);
    if (name == "exercise_all") {
      bool all_ok = true;
      std::string detail;

      // 1. Clipboard (>20 KiB UTF-8 + emoji + async read + clear + error check)
      const auto* clip = resolve_ops<NveModClipboardHostOps>(
          *app, NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH);
      if (clip == nullptr) {
        all_ok = false;
        detail += "clip_null;";
      } else {
        std::string large(20480u, 'K');
        large.append("-jni-utf8-🚀");
        int32_t st_w = clip->write_text(
            clip->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(large.data()), large.size());
        uint8_t has = 0u;
        int32_t st_h = clip->has_text(clip->host_ctx, app->env.surface, &has);
        BytesSinkCollector read_sink;
        int32_t st_r = clip->read_text(clip->host_ctx, app->env.surface, &BytesSinkCollector::callback, &read_sink);
        if (st_w != NVE_MOD_OK || st_h != NVE_MOD_OK || has != 1u || st_r != NVE_MOD_OK ||
            read_sink.take_string() != large) {
          all_ok = false;
          detail += "clip_roundtrip;";
        }
        if (app->env.alloc_async_slot != nullptr && app->env.async_done != nullptr) {
          const uint64_t req_id = app->env.alloc_async_slot(
              app->env.env_ctx, app->env.surface, 101u, clip->cancel, clip->host_ctx);
          if (req_id == 0u ||
              clip->read_text_async(clip->host_ctx, app->env.surface, req_id, app->env.async_done, app->env.env_ctx) !=
                  NVE_MOD_OK) {
            all_ok = false;
            detail += "clip_async;";
          }
        }
        int32_t st_c = clip->clear(clip->host_ctx, app->env.surface);
        uint8_t has_after = 1u;
        (void)clip->has_text(clip->host_ctx, app->env.surface, &has_after);
        if (st_c != NVE_MOD_OK || has_after != 0u) {
          all_ok = false;
          detail += "clip_clear;";
        }
      }

      // 2. Filesystem (all 6 standard paths + pending pick_files left open for cancel-on-reload test)
      const auto* fs = resolve_ops<NveModFilesystemHostOps>(
          *app, NVE_MOD_FILESYSTEM_SERVICE_ID, NVE_MOD_FILESYSTEM_SCHEMA_HASH);
      if (fs == nullptr) {
        all_ok = false;
        detail += "fs_null;";
      } else {
        for (uint8_t k = 1u; k <= 6u; ++k) {
          BytesSinkCollector sink;
          int32_t st = fs->standard_path(fs->host_ctx, app->env.surface, k, &BytesSinkCollector::callback, &sink);
          std::string p = sink.take_string();
          if (st != NVE_MOD_OK || p.empty() || p[0] != '/') {
            all_ok = false;
            detail += "fs_path_" + std::to_string(k) + ";";
          }
        }
      }

      // 3. SecureStore (>18 KiB binary + empty key INVALID_ARG + delete + double delete)
      const auto* sec = resolve_ops<NveModSecureStoreHostOps>(
          *app, NVE_MOD_SECURE_STORE_SERVICE_ID, NVE_MOD_SECURE_STORE_SCHEMA_HASH);
      if (sec == nullptr) {
        all_ok = false;
        detail += "sec_null;";
      } else {
        const std::string svc = "dev.nve.jni.test";
        const std::string acc = "secret-token";
        int32_t bad_st = sec->set(
            sec->host_ctx, app->env.surface, nullptr, 0u, reinterpret_cast<const uint8_t*>(acc.data()), acc.size(),
            nullptr, 0u);
        if (bad_st != NVE_MOD_INVALID_ARG) {
          all_ok = false;
          detail += "sec_invalid_arg;";
        }
        std::vector<uint8_t> payload(18432u);
        for (size_t idx = 0u; idx < payload.size(); ++idx) payload[idx] = static_cast<uint8_t>((idx * 37u + 11u) & 0xFFu);
        int32_t st_s = sec->set(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t*>(acc.data()), acc.size(), payload.data(), payload.size());
        BytesSinkCollector g_sink;
        int32_t st_g = sec->get(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t*>(acc.data()), acc.size(), &BytesSinkCollector::callback, &g_sink);
        uint8_t del1 = 0u, del2 = 1u;
        int32_t st_d1 = sec->delete_(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t*>(acc.data()), acc.size(), &del1);
        int32_t st_d2 = sec->delete_(
            sec->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(svc.data()), svc.size(),
            reinterpret_cast<const uint8_t*>(acc.data()), acc.size(), &del2);
        if (st_s != NVE_MOD_OK || st_g != NVE_MOD_OK || g_sink.take_bytes() != payload ||
            st_d1 != NVE_MOD_OK || del1 != 1u || st_d2 != NVE_MOD_OK || del2 != 0u) {
          all_ok = false;
          detail += "sec_roundtrip;";
        }
      }

      // 4. Linking (`canOpenUrl` via the Java opener, contract validation, `take_pending_url`)
      const auto* lnk = resolve_ops<NveModLinkingHostOps>(
          *app, NVE_MOD_LINKING_SERVICE_ID, NVE_MOD_LINKING_SCHEMA_HASH);
      if (lnk == nullptr) {
        all_ok = false;
        detail += "lnk_null;";
      } else {
        const std::string ok_u = "https://example.com";
        const std::string bad_u = "bad url";
        uint8_t can_ok = 0u, can_bad = 0u;
        int32_t s1 = lnk->can_open_url(
            lnk->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(ok_u.data()), ok_u.size(), &can_ok);
        int32_t s2 = lnk->can_open_url(
            lnk->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(bad_u.data()), bad_u.size(), &can_bad);
        const std::string other_u = "nve://unhandled";
        uint8_t can_other = 1u;
        int32_t s3 = lnk->can_open_url(
            lnk->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(other_u.data()), other_u.size(), &can_other);
        // Bind already drained the launch URL: the queue is empty (`OK_NONE`, sink never called).
        BytesSinkCollector empty_sink;
        int32_t s4 = lnk->take_pending_url(lnk->host_ctx, app->env.surface, &BytesSinkCollector::callback, &empty_sink);
        if (s1 != NVE_MOD_OK || can_ok != 1u || s2 != NVE_MOD_INVALID_ARG || s3 != NVE_MOD_OK || can_other != 0u ||
            s4 != NVE_MOD_OK_NONE || empty_sink.called()) {
          all_ok = false;
          detail += "lnk_fail;";
        }
      }

      // 5. SystemEnv (`getTheme` + `getLocale`)
      const auto* sys = resolve_ops<NveModSystemEnvHostOps>(
          *app, NVE_MOD_SYSTEM_ENV_SERVICE_ID, NVE_MOD_SYSTEM_ENV_SCHEMA_HASH);
      if (sys == nullptr) {
        all_ok = false;
        detail += "sys_null;";
      } else {
        NveHybridRawThemeSnapshot t{};
        int32_t st_t = sys->get_theme(sys->host_ctx, app->env.surface, &t);
        BytesSinkCollector loc_sink;
        int32_t st_l = sys->get_locale(sys->host_ctx, app->env.surface, &BytesSinkCollector::callback, &loc_sink);
        auto loc_bytes = loc_sink.take_bytes();
        WireReader lr(loc_bytes);
        auto loc = nve::hybrid::LocaleSnapshot::decode_wire(lr);
        if (st_t != NVE_MOD_OK || t.color_scheme != static_cast<uint8_t>(nve::hybrid::RawColorScheme::Dark) ||
            t.accent_rgba != 0xAABBCCFFu || st_l != NVE_MOD_OK || !lr.require_end() || loc.tag != "en-US") {
          all_ok = false;
          detail += "sys_fail;";
        }
      }

      // 6. Haptics (`impact` OK + `notification` OK + `selection` UNSUPPORTED propagation)
      const auto* hap = resolve_ops<NveModHapticsHostOps>(
          *app, NVE_MOD_HAPTICS_SERVICE_ID, NVE_MOD_HAPTICS_SCHEMA_HASH);
      if (hap == nullptr) {
        all_ok = false;
        detail += "hap_null;";
      } else {
        int32_t s1 = hap->impact(hap->host_ctx, app->env.surface, static_cast<uint8_t>(nve::hybrid::ImpactStyle::Heavy));
        int32_t s2 = hap->notification(
            hap->host_ctx, app->env.surface, static_cast<uint8_t>(nve::hybrid::NotificationHaptic::Warning));
        int32_t s3 = hap->selection(hap->host_ctx, app->env.surface);
        if (s1 != NVE_MOD_OK || s2 != NVE_MOD_OK || s3 != NVE_MOD_UNSUPPORTED) {
          all_ok = false;
          detail += "hap_fail;";
        }
      }

      // 7. Camera (POD capabilities/permission/controls + wire list_devices/list_formats + UNSUPPORTED)
      const auto* cam = resolve_ops<NveModCameraHostOps>(
          *app, NVE_MOD_CAMERA_SERVICE_ID, NVE_MOD_CAMERA_SCHEMA_HASH);
      if (cam == nullptr) {
        all_ok = false;
        detail += "cam_null;";
      } else {
        NveHybridCameraCapabilities cc{};
        uint8_t perm = 0u;
        int32_t c_cap = cam->capabilities(cam->host_ctx, app->env.surface, &cc);
        int32_t c_perm = cam->check_permission(cam->host_ctx, app->env.surface, 1u, &perm);
        BytesSinkCollector dev_sink;
        int32_t c_devs = cam->list_devices(cam->host_ctx, app->env.surface, &BytesSinkCollector::callback, &dev_sink);
        auto dev_bytes = dev_sink.take_bytes();
        WireReader dr(dev_bytes);
        const uint32_t dev_n = (c_devs == NVE_MOD_OK && dev_bytes.size() >= 4u) ? dr.read_u32() : 0u;
        bool dev_ok = false;
        if (dev_n == 1u) {
          auto d0 = nve::hybrid::CameraDeviceInfo::decode_wire(dr);
          dev_ok = dr.require_end() && d0.id == "jni-back" && d0.supportsManual3a && d0.virtualSwitchOverZoomFactors.size() == 2u;
        }
        int32_t c_zoom = cam->set_zoom(cam->host_ctx, app->env.surface, 1u, 2.5f);
        int32_t c_ramp = cam->ramp_zoom(cam->host_ctx, app->env.surface, 1u, 4.0f, 8.0f);
        int32_t c_cancel_ramp = cam->cancel_zoom_ramp(cam->host_ctx, app->env.surface, 1u);
        int32_t c_man = cam->set_manual_exposure(cam->host_ctx, app->env.surface, 1u, 400.0f, 10000000ull);
        int32_t c_wb = cam->set_white_balance(
            cam->host_ctx, app->env.surface, 1u, static_cast<uint8_t>(nve::hybrid::CameraWhiteBalanceMode::Manual), 5200.0f, -10.0f);
        int32_t c_lock = cam->set_3a_lock(cam->host_ctx, app->env.surface, 1u, 1u, 1u, 0u);
        int32_t c_torch = cam->set_torch(cam->host_ctx, app->env.surface, 99u, static_cast<uint8_t>(nve::hybrid::CameraTorchMode::On));

        // Exercise list_formats + all 6 async camera JNI thunks + cancel under -Xcheck:jni.
        BytesSinkCollector fmt_sink;
        const char* fmt_dev = "jni-back";
        int32_t c_fmts = cam->list_formats(
            cam->host_ctx, app->env.surface, reinterpret_cast<const uint8_t*>(fmt_dev), 8u,
            &BytesSinkCollector::callback, &fmt_sink);
        auto fmt_bytes = fmt_sink.take_bytes();
        WireReader fr(fmt_bytes);
        const bool fmt_ok = c_fmts == NVE_MOD_OK && fmt_bytes.size() >= 4u && fr.read_u32() == 1u;

        struct AsyncBox {
          int32_t status = -999;
          std::vector<uint8_t> bytes;
          static void done(void* ctx, uint64_t, int32_t st, const uint8_t* p, size_t n) {
            auto* b = static_cast<AsyncBox*>(ctx);
            b->status = st;
            if (p != nullptr && n > 0u) b->bytes.assign(p, p + n);
          }
        };
        AsyncBox perm_box{}, open_box{}, cfg_box{}, photo_box{}, start_rec_box{}, stop_rec_box{};
        int32_t c_reqp = cam->request_permission(cam->host_ctx, app->env.surface, 901u, 1u, &AsyncBox::done, &perm_box);

        nve::hybrid::CameraSessionConfig scfg{};
        scfg.deviceId = "jni-back";
        scfg.active = true;
        WireWriter scw;
        scfg.encode_wire(scw);
        const auto scbytes = scw.bytes();
        int32_t c_open = cam->open_session(cam->host_ctx, app->env.surface, 902u, scbytes.data(), scbytes.size(), &AsyncBox::done, &open_box);
        int32_t c_cfg = cam->configure_session(cam->host_ctx, app->env.surface, 903u, 1u, scbytes.data(), scbytes.size(), &AsyncBox::done, &cfg_box);

        nve::hybrid::PhotoCaptureOptions popts{};
        popts.quality = 90u;
        WireWriter pw;
        popts.encode_wire(pw);
        const auto pbytes = pw.bytes();
        int32_t c_photo = cam->take_photo(cam->host_ctx, app->env.surface, 904u, 1u, pbytes.data(), pbytes.size(), &AsyncBox::done, &photo_box);

        nve::hybrid::RecordingOptions ropts{};
        ropts.outputPath = "/tmp/jni_rec.mp4";
        WireWriter rw;
        ropts.encode_wire(rw);
        const auto rbytes = rw.bytes();
        int32_t c_srec = cam->start_recording(cam->host_ctx, app->env.surface, 905u, 1u, rbytes.data(), rbytes.size(), &AsyncBox::done, &start_rec_box);
        int32_t c_erec = cam->stop_recording(cam->host_ctx, app->env.surface, 906u, 1u, &AsyncBox::done, &stop_rec_box);
        if (cam->cancel != nullptr) cam->cancel(cam->host_ctx, app->env.surface, 907u);

        const bool async_ok =
            c_reqp == NVE_MOD_OK && perm_box.status == NVE_MOD_OK &&
            c_open == NVE_MOD_OK && open_box.status == NVE_MOD_OK && open_box.bytes.size() == 4u &&
            c_cfg == NVE_MOD_OK && cfg_box.status == NVE_MOD_OK &&
            c_photo == NVE_MOD_OK && photo_box.status == NVE_MOD_OK && !photo_box.bytes.empty() &&
            c_srec == NVE_MOD_OK && start_rec_box.status == NVE_MOD_OK &&
            c_erec == NVE_MOD_OK && stop_rec_box.status == NVE_MOD_OK && !stop_rec_box.bytes.empty();

        if (c_cap != NVE_MOD_OK || !cc.has_camera || !cc.supports_hdr || cc.max_concurrent_sessions != 2u ||
            c_perm != NVE_MOD_OK || perm != static_cast<uint8_t>(nve::hybrid::CameraPermissionState::Granted) ||
            !dev_ok || !fmt_ok || !async_ok || c_zoom != NVE_MOD_OK || c_ramp != NVE_MOD_OK ||
            c_cancel_ramp != NVE_MOD_OK || c_man != NVE_MOD_OK || c_wb != NVE_MOD_OK || c_lock != NVE_MOD_OK ||
            c_torch != NVE_MOD_NOT_FOUND) {
          all_ok = false;
          detail += "cam_fail;";
        }
      }

      emit_result(*app, "onExerciseAll", all_ok, all_ok ? "ok" : detail);
      changed = true;
    } else if (name == "start_pending_pick") {
      // Starts a long-lived async filesystem picker request so hot-reload/detach proves `cancel()` runs.
      const auto* fs = resolve_ops<NveModFilesystemHostOps>(
          *app, NVE_MOD_FILESYSTEM_SERVICE_ID, NVE_MOD_FILESYSTEM_SCHEMA_HASH);
      if (fs != nullptr && app->env.alloc_async_slot != nullptr && app->env.async_done != nullptr) {
        const uint64_t req_id = app->env.alloc_async_slot(
            app->env.env_ctx, app->env.surface, 777u, fs->cancel, fs->host_ctx);
        nve::hybrid::FilePickerOptions opts{};
        opts.allowMultiple = true;
        WireWriter w;
        opts.encode_wire(w);
        const auto bytes = w.bytes();
        (void)fs->pick_files(
            fs->host_ctx, app->env.surface, req_id, bytes.data(), bytes.size(), app->env.async_done, app->env.env_ctx);
      }
      changed = true;
    } else if (name == "test_pick_dismiss" || name == "test_pick_null_guard") {
      const auto* fs = resolve_ops<NveModFilesystemHostOps>(
          *app, NVE_MOD_FILESYSTEM_SERVICE_ID, NVE_MOD_FILESYSTEM_SCHEMA_HASH);
      if (fs != nullptr && app->env.alloc_async_slot != nullptr && app->env.async_done != nullptr) {
        const bool is_dismiss = (name == "test_pick_dismiss");
        const uint64_t local_id = is_dismiss ? 801u : 802u;
        const uint64_t req_id = app->env.alloc_async_slot(
            app->env.env_ctx, app->env.surface, local_id, fs->cancel, fs->host_ctx);
        nve::hybrid::FilePickerOptions opts{};
        opts.title = is_dismiss ? "dismiss" : "null_bug";
        WireWriter w;
        opts.encode_wire(w);
        const auto bytes = w.bytes();
        (void)fs->pick_files(
            fs->host_ctx, app->env.surface, req_id, bytes.data(), bytes.size(), app->env.async_done, app->env.env_ctx);
      }
      changed = true;
    } else if (name == "mark_state") {
      app->state_marker = "reloaded_ok";
      app->rebuild_label();
      changed = true;
    }
  }
  return changed ? 1u : 0u;
}

uint32_t set_props_app(NveAppHandle, const NveMapEntry*, uint32_t) { return 0u; }

NveEventBatch drain_emitted_app(NveAppHandle h) {
  auto* app = static_cast<DirectJniApp*>(h);
  app->drained.clear();
  app->drained.swap(app->emitted);
  return app->drained.batch();
}

uint32_t apply_hot_patch_app(NveAppHandle, NveBufferSlice) { return 0u; }

NveBufferSlice snapshot_state_app(NveAppHandle h) {
  auto* app = static_cast<DirectJniApp*>(h);
  return NveBufferSlice{reinterpret_cast<const uint8_t*>(app->state_marker.data()), app->state_marker.size()};
}

void restore_state_app(NveAppHandle h, NveBufferSlice state) {
  auto* app = static_cast<DirectJniApp*>(h);
  if (state.ptr != nullptr && state.len > 0u) {
    app->state_marker.assign(reinterpret_cast<const char*>(state.ptr), state.len);
  }
  app->rebuild_label();
}

void bind_direct_host_app(NveAppHandle h, const NveDirectHostEnv* env) {
  auto* app = static_cast<DirectJniApp*>(h);
  if (env == nullptr) {
    app->env = NveDirectHostEnv{};
    app->has_env = false;
  } else {
    app->env = *env;
    app->has_env = true;
    // A freshly bound runtime drains everything queued while it was unbound.
    while (auto url = take_pending_url(*app)) {
      app->launch_count += 1u;
      app->launch_url = std::move(*url);
    }
    app->rebuild_label();
  }
}

uint32_t dispatch_direct_completion_app(
    NveAppHandle h, uint64_t local_req_id, int32_t status, const uint8_t* ptr, size_t len) {
  auto* app = static_cast<DirectJniApp*>(h);
  if (local_req_id == 801u) {
    // Non-optional `pick_files` dismissal must deliver `NVE_MOD_OK` with wire-encoded empty Vec (4-byte count 0).
    if (status == NVE_MOD_OK && ptr != nullptr && len == 4u) {
      WireReader r(std::span<const uint8_t>(ptr, len));
      const uint32_t count = r.read_u32();
      app->pick_dismiss_ok = (count == 0u && r.require_end());
    }
    app->rebuild_label();
    return 1u;
  }
  if (local_req_id == 802u) {
    // Buggy null payload for non-optional `pick_files` must be rejected by the generated Kotlin bridge with CODEC.
    app->pick_null_codec_ok = (status == NVE_MOD_CODEC);
    app->rebuild_label();
    return 1u;
  }
  app->async_completions += 1u;
  app->last_async_status = status;
  if (ptr != nullptr && len > 0u) {
    app->last_async_text.assign(reinterpret_cast<const char*>(ptr), len);
  } else {
    app->last_async_text.clear();
  }
  app->rebuild_label();
  return 1u;
}

uint32_t dispatch_direct_event_app(
    NveAppHandle h, NveHostServiceId service_id, uint32_t event_id, uint32_t /*flags*/, const uint8_t* ptr, size_t len) {
  auto* app = static_cast<DirectJniApp*>(h);
  const std::span<const uint8_t> sp(len > 0u ? ptr : nullptr, len);
  if (service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID && event_id == NVE_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED) {
    WireReader r(sp);
    auto snap = nve::hybrid::RawThemeSnapshot::decode_wire(r);
    if (r.require_end()) {
      app->theme_events += 1u;
      app->last_theme = snap;
      app->rebuild_label();
      return 1u;
    }
  } else if (service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID && event_id == NVE_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED) {
    app->locale_events += 1u;
    app->rebuild_label();
    return 1u;
  } else if (service_id == NVE_MOD_LINKING_SERVICE_ID && event_id == NVE_MOD_LINKING_EVENT_URL_RECEIVED) {
    if (len != 0u) return 0u;  // `url_received` is a payload-free wake-up.
    app->url_events += 1u;
    while (auto url = take_pending_url(*app)) app->last_url = std::move(*url);
    app->rebuild_label();
    return 1u;
  }
  return 0u;
}

constexpr NveSurfaceApi kSurface{&create_app, &destroy_app, &render_app, &dispatch_app};
constexpr NveComponentApi kComponent{&set_props_app, &drain_emitted_app};
constexpr NveDevApi kDev{&apply_hot_patch_app, &snapshot_state_app, &restore_state_app};
constexpr NveDirectHostApi kDirectHost{
    &bind_direct_host_app, &dispatch_direct_completion_app, &dispatch_direct_event_app};

}  // namespace

extern "C" __attribute__((visibility("default"))) const void* nve_get_interface(uint32_t id) {
  if (id == NVE_IFACE_SURFACE) return &kSurface;
  if (id == NVE_IFACE_COMPONENT) return &kComponent;
  if (id == NVE_IFACE_DEV) return &kDev;
  if (id == NVE_IFACE_DIRECT_HOST) return &kDirectHost;
  return nullptr;
}
