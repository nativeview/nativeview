// Win32 Direct-FFI OS module tests (portable parity suite runs on macOS/Linux/Windows;
// `#if defined(_WIN32)` section exercises live Win32 Clipboard, Known Folders, CredMan, and AssocQuery).
#include "../DirectModules.hpp"
#include "helpers.hpp"

#include <nv/filesystem/helpers.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/linking/validate.hpp>
#include <nv/secure_store/validate.hpp>
#include <nv/system_env/locale_parser.hpp>

#if defined(_WIN32)
#include <windows.h>
#endif

#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
namespace hy = nv::hybrid;

constexpr NvSurfaceToken kSurf{1u, 1u};

void test_win_clipboard_utf16_codec_parity() {
  // >16 KiB UTF-8 + non-BMP emoji (surrogate pairs) round-trip through CF_UNICODETEXT codec.
  const std::string input = std::string(18000u, 'W') + "-\xF0\x9F\x8E\xAF-\xE2\x9C\x93";
  const std::vector<char16_t> wide = nv::clipboard_win::encode_cf_unicodetext(input);
  NV_CHECK(!wide.empty() && wide.back() == u'\0');
  NV_CHECK(nv::clipboard_win::decode_cf_unicodetext(wide) == input);

  // Embedded NUL terminates `CF_UNICODETEXT` cleanly without reading past NUL.
  const char16_t trailing[] = {u'h', u'i', u'\0', u'X', u'Y'};
  NV_CHECK(nv::clipboard_win::decode_cf_unicodetext(trailing) == "hi");

  // Ill-formed UTF-8 rejected with `NV_MOD_INVALID_ARG`.
  int32_t bad_utf8 = 0;
  try {
    const std::string invalid("\xFF\xFE", 2u);
    (void)nv::clipboard_win::encode_cf_unicodetext(invalid);
  } catch (const h::DirectError& e) {
    bad_utf8 = e.code();
  }
  NV_CHECK(bad_utf8 == NV_MOD_INVALID_ARG);

  // P2 #4: Embedded NUL in UTF-8 rejected with `NV_MOD_INVALID_ARG` (matching GTK4).
  int32_t bad_nul = 0;
  try {
    const std::string with_nul("abc\0def", 7u);
    (void)nv::clipboard_win::encode_cf_unicodetext(with_nul);
  } catch (const h::DirectError& e) {
    bad_nul = e.code();
  }
  NV_CHECK(bad_nul == NV_MOD_INVALID_ARG);

  // Unpaired UTF-16 surrogate rejected with `NV_MOD_CODEC`.
  int32_t bad_surrogate = 0;
  try {
    const char16_t lone[] = {0xD800u, u'\0'};
    (void)nv::clipboard_win::decode_cf_unicodetext(lone);
  } catch (const h::DirectError& e) {
    bad_surrogate = e.code();
  }
  NV_CHECK(bad_surrogate == NV_MOD_CODEC);

  // Portable `writeTextAsync` rejects embedded NUL with `NV_MOD_INVALID_ARG` and honors cancel tombstones.
  nv::clipboard_win::WinClipboardHost host;
  int32_t async_nul_st = 0;
  const std::string with_nul_async("x\0y", 3u);
  host.writeTextAsync(kSurf, 501u, with_nul_async, [&](int32_t st) { async_nul_st = st; });
  NV_CHECK(async_nul_st == NV_MOD_INVALID_ARG);

  bool cancelled_fired = false;
  host.cancel(kSurf, 502u);
  host.writeTextAsync(kSurf, 502u, "ignored", [&](int32_t) { cancelled_fired = true; });
  NV_CHECK(!cancelled_fired);

  // Portable CF_HDROP (DROPFILES + UTF-16LE double-NUL) & PNG signature codec parity.
  const std::vector<std::string> sample_files = {
      "C:\\Users\\Alice\\hello world.txt",
      "C:\\Data\\caf\xC3\xA9\\\xF0\x9F\x9A\x80.png",
  };
  const std::vector<uint8_t> hdrop = nv::clipboard_win::encode_cf_hdrop(sample_files);
  NV_CHECK(hdrop.size() > 20u);
  NV_CHECK(nv::clipboard_win::decode_cf_hdrop(hdrop) == sample_files);

  const std::vector<uint8_t> valid_png = {
      0x89u, 'P', 'N', 'G', '\r', '\n', 0x1Au, '\n', 0x00u, 0x00u, 0x00u, 0x0Du};
  nv::clipboard_win::validate_png_bytes(valid_png);
  int32_t bad_png_code = 0;
  try {
    const std::vector<uint8_t> bad_png = {1u, 2u, 3u, 4u};
    nv::clipboard_win::validate_png_bytes(bad_png);
  } catch (const h::DirectError& e) {
    bad_png_code = e.code();
  }
  NV_CHECK(bad_png_code == NV_MOD_INVALID_ARG);
}

void test_win_validation_and_helpers_parity(NvWinDirectModules& mods) {
  // 1. SecureStore key & `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 B) boundary checks.
  NV_CHECK(nv::secure_store_cxx::format_win32_cred_target("svc", "acct") == "nv:svc/acct");
  int32_t empty_key_code = 0;
  try {
    (void)mods.secure_store().get(kSurf, "", "acct");
  } catch (const h::DirectError& e) {
    empty_key_code = e.code();
  }
  NV_CHECK(empty_key_code == NV_MOD_INVALID_ARG);

  int32_t oversized_code = 0;
  try {
    const std::vector<uint8_t> too_big(nv::secure_store_cxx::kWin32CredMaxBlobBytes + 1u, 0xABu);
    mods.secure_store().set(kSurf, "svc", "acct", too_big);
  } catch (const h::DirectError& e) {
    oversized_code = e.code();
  }
  NV_CHECK(oversized_code == NV_MOD_INVALID_ARG);

  // P2 #4: Username exceeding `CRED_MAX_USERNAME_LENGTH` (513) rejected with `NV_MOD_INVALID_ARG`.
  int32_t long_user_code = 0;
  try {
    const std::string long_acct(nv::secure_store_cxx::kWin32CredMaxUsernameChars + 1u, 'u');
    const std::vector<uint8_t> small_sec = {'o', 'k'};
    mods.secure_store().set(kSurf, "svc", long_acct, small_sec);
  } catch (const h::DirectError& e) {
    long_user_code = e.code();
  }
  NV_CHECK(long_user_code == NV_MOD_INVALID_ARG);

  // 2. Linking strict Win32 `ShellExecuteW` policy blocks drive letters, quotes/spaces, high-risk
  //    schemes (`search:`, `ms-officecmd:`, `ms-appinstaller:`), `file://`, `javascript:`, UNC.
  NV_CHECK(nv::linking_cxx::is_win32_safe_open_url("https://example.com/path?a=1"));
  NV_CHECK(nv::linking_cxx::is_win32_safe_open_url("mailto:hello@example.com"));
  NV_CHECK(nv::linking_cxx::is_win32_safe_open_url("nv://open/doc"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("C:\\Windows\\System32\\cmd.exe"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("file:///C:/Windows/win.ini"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("javascript:alert(1)"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("ms-msdt:/id"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("search:query=secret"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("ms-officecmd:ofe|u|https://evil"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("ms-appinstaller:?source=https://evil"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("https://example.com/\" --arg"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("https://example.com/with space"));
  NV_CHECK(!nv::linking_cxx::is_win32_safe_open_url("nv://\\\\evil\\share"));

  int32_t blocked_open = 0;
  try {
    mods.linking().openUrl(kSurf, "C:\\Windows\\System32\\cmd.exe");
  } catch (const h::DirectError& e) {
    blocked_open = e.code();
  }
  NV_CHECK(blocked_open == NV_MOD_PERMISSION_DENIED);
  NV_CHECK(!mods.linking().canOpenUrl(kSurf, "file:///etc/passwd"));
  NV_CHECK(!mods.linking().canOpenUrl(kSurf, "javascript:void(0)"));

  // P1 #1: `parse_launch_args` accepts positional deep-link URI alongside built-in and extra flags.
  {
    h::LaunchOptions lo;
    std::string extra_val;
    std::string parse_err;
    const h::LaunchExtraFlag extra = [&extra_val](std::string_view flag, const char* value) {
      if (flag == "--win-extra" && value != nullptr) {
        extra_val = value;
        return 2;
      }
      return 0;
    };
    const char* args[] = {"nv_windows_shell.exe", "--width",       "800",
                          "--screenshot",          "out.bmp",       "--win-extra",
                          "ok",                    "nv://win/launch?x=1"};
    NV_CHECK(h::parse_launch_args(8, args, lo, &parse_err, extra) == h::LaunchParse::Run);
    NV_CHECK(lo.width == 800 && lo.screenshot_path == "out.bmp" && extra_val == "ok" &&
             lo.launch_url == "nv://win/launch?x=1");
  }

  // 3. Filesystem filter normalization.
  const std::vector<hy::FileFilter> filters = {
      hy::FileFilter{.name = "Images", .extensions = {".png", "*.jpg", "bad/ext", "webp"}},
      hy::FileFilter{.name = "Any", .extensions = {"*.*"}},
  };
  const auto win_filters = nv::filesystem_cxx::build_win32_filter_entries(filters);
  NV_CHECK(win_filters.size() == 2u);
  NV_CHECK(win_filters[0].pattern == u"*.png;*.jpg;*.webp");
  NV_CHECK(win_filters[1].pattern == u"*.*");

  // 4. SystemEnv DWM ARGB -> RGBA, DPI scaling, and BCP-47 / POSIX locale parser.
  NV_CHECK(nv::system_env_cxx::argb_to_rgba(0xC40078D4u, true) == 0x0078D4FFu);
  NV_CHECK(nv::system_env_win::dpi_to_scale_factor_x100(96u) == 100u);
  NV_CHECK(nv::system_env_win::dpi_to_scale_factor_x100(144u) == 150u);
  NV_CHECK(nv::system_env_win::dpi_to_scale_factor_x100(192u) == 200u);
  const hy::LocaleSnapshot ar = nv::system_env_cxx::parse_locale_tag("ar_EG.UTF-8", "Africa/Cairo", true);
  NV_CHECK(ar.tag == "ar-EG" && ar.language == "ar" && ar.region == "EG" &&
            ar.textDirection == hy::TextDirection::Rtl && ar.uses24hClock && ar.timezone == "Africa/Cairo");

  // 5. Haptics honestly reports `NV_MOD_UNSUPPORTED`.
  int32_t hap_st = 0;
  try {
    mods.haptics().impact(kSurf, hy::ImpactStyle::Heavy);
  } catch (const h::DirectError& e) {
    hap_st = e.code();
  }
  NV_CHECK(hap_st == NV_MOD_UNSUPPORTED);
}

#if defined(_WIN32)
void test_win_live_os_apis(NvWinDirectModules& mods) {
  // Real Win32 `SHGetKnownFolderPath` + `GetTempPathW`.
  for (const hy::StandardPathKind kind :
       {hy::StandardPathKind::Data, hy::StandardPathKind::Cache, hy::StandardPathKind::Config,
        hy::StandardPathKind::Temp, hy::StandardPathKind::Documents, hy::StandardPathKind::Downloads}) {
    NV_CHECK(!mods.filesystem().standardPath(kSurf, kind).empty());
  }

  // Real Win32 Clipboard round-trip (preserving prior text if any).
  const auto prev = mods.clipboard().readText(kSurf);
  const std::string sample = std::string(18000u, 'V') + "-win32-unicode-\xE2\x9C\x93";
  mods.clipboard().writeText(kSurf, sample);
  NV_CHECK(mods.clipboard().hasText(kSurf));
  const auto got = mods.clipboard().readText(kSurf);
  NV_CHECK(got.has_value() && *got == sample);
  if (prev.has_value()) {
    mods.clipboard().writeText(kSurf, *prev);
  } else {
    mods.clipboard().clear(kSurf);
  }

  // Real Win32 Credential Manager round-trip under per-PID service name with RAII cleanup.
  const std::string svc =
      "io.github.nativeview.win.direct.test." + std::to_string(static_cast<unsigned long>(::GetCurrentProcessId()));
  const std::string acct = "probe";
  struct CredCleanup {
    nv::secure_store_win::WinSecureStoreHost& ss;
    std::string svc;
    std::string acct;
    ~CredCleanup() {
      try {
        (void)ss.delete_(kSurf, svc, acct);
      } catch (...) {
      }
    }
  } cleanup{mods.secure_store(), svc, acct};
  const std::vector<uint8_t> sec = {'w', 'i', 'n', '3', '2', 0x00u, 0x42u};
  (void)mods.secure_store().delete_(kSurf, svc, acct);
  mods.secure_store().set(kSurf, svc, acct, sec);
  const auto read_sec = mods.secure_store().get(kSurf, svc, acct);
  NV_CHECK(read_sec.has_value() && *read_sec == sec);
  NV_CHECK(mods.secure_store().delete_(kSurf, svc, acct));
  NV_CHECK(!mods.secure_store().delete_(kSurf, svc, acct));

  // Real Win32 `AssocQueryStringW` with `ASSOCF_IS_PROTOCOL` rejects non-URL ProgIDs like `txtfile`.
  NV_CHECK(mods.linking().canOpenUrl(kSurf, "https://example.com"));
  NV_CHECK(!mods.linking().canOpenUrl(kSurf, "txtfile:hello"));
  NV_CHECK(!mods.linking().canOpenUrl(kSurf, "nv-bogus-scheme-4c-xyz://open"));
}
#endif

void test_win_wire_bridge_offthread(const NvRuntimeApi* api, NvWinDirectModules& mods) {
  // P1 #6: Verify `wire_to_direct_*` bridge echoes caller `request_id` cleanly across threads.
  struct WireCapture {
    std::mutex mu;
    bool done = false;
    uint64_t req_id = 0u;
    int32_t status = -999;
    std::vector<uint8_t> payload;
  };
  const auto on_done = [](void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr,
                          size_t len) noexcept {
    auto* cap = static_cast<WireCapture*>(ctx);
    std::lock_guard<std::mutex> lock(cap->mu);
    cap->req_id = req_id;
    cap->status = status;
    if (ptr != nullptr && len > 0u) cap->payload.assign(ptr, ptr + len);
    cap->done = true;
  };

  const void* sys_ops = api->get_host_ops(
      NV_MOD_SYSTEM_ENV_SERVICE_ID, NV_MOD_SYSTEM_ENV_SCHEMA_HASH, sizeof(NvModSystemEnvHostOps));
  const void* link_ops = api->get_host_ops(
      NV_MOD_LINKING_SERVICE_ID, NV_MOD_LINKING_SCHEMA_HASH, sizeof(NvModLinkingHostOps));
  const void* hap_ops = api->get_host_ops(
      NV_MOD_HAPTICS_SERVICE_ID, NV_MOD_HAPTICS_SCHEMA_HASH, sizeof(NvModHapticsHostOps));
  NV_CHECK(sys_ops != nullptr && link_ops != nullptr && hap_ops != nullptr);

  WireCapture theme_cap, init_cap;
  int32_t hap_rc = 0;
  NV_CHECK(mods.linking().deliver_incoming_url("nv://win/wire") == NV_MOD_OK);
  std::thread worker([&]() {
    NV_CHECK(hy::SystemEnvHostRegistration::wire_to_direct_system_env(
                  sys_ops, kSurf, 8801u, NV_MOD_SYSTEM_ENV_METHOD_GET_THEME, nullptr, 0u, on_done,
                  &theme_cap) == NV_MOD_OK);
    NV_CHECK(hy::LinkingHostRegistration::wire_to_direct_linking(
                  link_ops, kSurf, 8802u, NV_MOD_LINKING_METHOD_TAKE_PENDING_URL, nullptr, 0u, on_done,
                  &init_cap) == NV_MOD_OK);
    hap_rc = hy::HapticsHostRegistration::wire_to_direct_haptics(
        hap_ops, kSurf, 8803u, NV_MOD_HAPTICS_METHOD_SELECTION, nullptr, 0u, on_done,
        &theme_cap);
  });
  worker.join();

  NV_CHECK(theme_cap.done && theme_cap.req_id == 8801u && theme_cap.status == NV_MOD_OK &&
            !theme_cap.payload.empty());
  NV_CHECK(init_cap.done && init_cap.req_id == 8802u && init_cap.status == NV_MOD_OK);
  NV_CHECK(init_cap.payload.size() > 1u && init_cap.payload[0] == 1u);
  NV_CHECK(std::string(reinterpret_cast<const char*>(init_cap.payload.data() + 1u),
                        init_cap.payload.size() - 1u) == "nv://win/wire");
  NV_CHECK(hap_rc == NV_MOD_UNSUPPORTED);
}

void test_win_haptics_waveform_and_unsupported_parity(NvWinDirectModules& mods) {
  // Verify every one of the 12 `HapticStyle` variants maps to a valid HID Haptic Usage Page 0x0E
  // waveform (`0x1003`..`0x1011`) and normalized intensity in `(0.0, 1.0]`.
  const hy::HapticStyle all_styles[] = {
      hy::HapticStyle::Selection,
      hy::HapticStyle::ImpactLight,
      hy::HapticStyle::ImpactMedium,
      hy::HapticStyle::ImpactHeavy,
      hy::HapticStyle::ImpactSoft,
      hy::HapticStyle::ImpactRigid,
      hy::HapticStyle::NotificationSuccess,
      hy::HapticStyle::NotificationWarning,
      hy::HapticStyle::NotificationError,
      hy::HapticStyle::ToggleOn,
      hy::HapticStyle::ToggleOff,
      hy::HapticStyle::LongPress,
  };
  for (const hy::HapticStyle s : all_styles) {
    const auto spec = nv::haptics_win::waveform_for_style(s);
    NV_CHECK(spec.has_value());
    NV_CHECK(spec->primary_waveform >= 0x1003u && spec->primary_waveform <= 0x1011u);
    NV_CHECK(spec->fallback_waveform >= 0x1003u && spec->fallback_waveform <= 0x1011u);
    NV_CHECK(spec->intensity > 0.0 && spec->intensity <= 1.0);
  }
  NV_CHECK(nv::haptics_win::waveform_for_style(hy::HapticStyle::Selection)->primary_waveform == 0x1003u);
  NV_CHECK(nv::haptics_win::waveform_for_style(hy::HapticStyle::ToggleOn)->primary_waveform == 0x1006u);
  NV_CHECK(nv::haptics_win::waveform_for_style(hy::HapticStyle::ToggleOff)->primary_waveform == 0x1007u);
  NV_CHECK(nv::haptics_win::waveform_for_style(hy::HapticStyle::NotificationSuccess)->primary_waveform == 0x1010u);
  NV_CHECK(nv::haptics_win::waveform_for_style(hy::HapticStyle::NotificationError)->primary_waveform == 0x1011u);
  NV_CHECK(!nv::haptics_win::waveform_for_style(static_cast<hy::HapticStyle>(0u)).has_value());
  NV_CHECK(!nv::haptics_win::waveform_for_style(static_cast<hy::HapticStyle>(99u)).has_value());

  // On portable builds (and Windows machines without a SimpleHapticsController), every op raises
  // honest `NV_MOD_UNSUPPORTED` (never crashing). On Windows hardware with a haptic controller,
  // `NV_MOD_OK` is also valid.
  auto check_op = [](auto&& fn) {
    try {
      fn();
#if !defined(_WIN32)
      NV_CHECK(false);
#endif
    } catch (const h::DirectError& e) {
      NV_CHECK(e.code() == NV_MOD_UNSUPPORTED);
    }
  };
  check_op([&] { mods.haptics().selection(kSurf); });
  check_op([&] { mods.haptics().impact(kSurf, hy::ImpactStyle::Medium); });
  check_op([&] { mods.haptics().notification(kSurf, hy::NotificationHaptic::Success); });
  check_op([&] { mods.haptics().interaction(kSurf, hy::InteractionHaptic::ToggleOn); });
  check_op([&] { mods.haptics().interaction(kSurf, hy::InteractionHaptic::ToggleOff); });
  check_op([&] { mods.haptics().interaction(kSurf, hy::InteractionHaptic::LongPress); });
  check_op([&] { mods.haptics().prepare(kSurf, hy::HapticStyle::Selection); });
}

void test_win_direct_cdylib_e2e_and_teardown() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NV_CHECK(api != nullptr);

  test_win_clipboard_utf16_codec_parity();

  // Declared BEFORE `NvWinHost` so `HostSession` drops ops leases before unregistering.
  NvWinDirectModules mods;
  NV_CHECK(mods.register_all(api, &nv_runtime_register_wire_bridge));

  NV_CHECK(api->get_host_ops(NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NvModClipboardHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_FILESYSTEM_SERVICE_ID, NV_MOD_FILESYSTEM_SCHEMA_HASH,
                              sizeof(NvModFilesystemHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_SECURE_STORE_SERVICE_ID, NV_MOD_SECURE_STORE_SCHEMA_HASH,
                              sizeof(NvModSecureStoreHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_LINKING_SERVICE_ID, NV_MOD_LINKING_SCHEMA_HASH,
                              sizeof(NvModLinkingHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_SYSTEM_ENV_SERVICE_ID, NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NvModSystemEnvHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_HAPTICS_SERVICE_ID, NV_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NvModHapticsHostOps)) != nullptr);
#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
  {
    const auto* notif_ops = static_cast<const NvModNotificationsHostOps*>(
        api->get_host_ops(NV_MOD_NOTIFICATIONS_SERVICE_ID, NV_MOD_NOTIFICATIONS_SCHEMA_HASH,
                          sizeof(NvModNotificationsHostOps)));
    NV_CHECK(notif_ops != nullptr);
    if (notif_ops != nullptr) {
      NvHybridNotificationPermission perm = 99u;
      const int32_t perm_rc = notif_ops->check_permission(notif_ops->host_ctx, kSurf, &perm);
      NV_CHECK(perm_rc == NV_MOD_OK || perm_rc == NV_MOD_UNSUPPORTED);
      if (perm_rc == NV_MOD_OK) {
        NV_CHECK(hy::is_valid_NotificationPermission(perm));
      }
      h::BytesSinkCollector ev_sink;
      NV_CHECK(notif_ops->poll_events(notif_ops->host_ctx, kSurf,
                                      &h::BytesSinkCollector::callback, &ev_sink) == NV_MOD_OK);
      NV_CHECK(ev_sink.called() && !ev_sink.violated());
      h::WireReader ev_reader(ev_sink.bytes());
      NV_CHECK(ev_reader.read_u32() == 0u && ev_reader.require_end());
    }
  }
#endif

  test_win_validation_and_helpers_parity(mods);
  test_win_haptics_waveform_and_unsupported_parity(mods);
  test_win_wire_bridge_offthread(api, mods);
#if defined(_WIN32)
  test_win_live_os_apis(mods);
#endif
  // Cold-start launch URL queued before the cdylib binds: drained exactly once on bind.
  NV_CHECK(mods.linking().deliver_incoming_url("nv://win/startup") == NV_MOD_OK);

  {
    const auto host_owner = make_host(WinHostConfig{.surface_id = 43u, .width = 400.0f, .height = 240.0f});
    NvWinHost& host = *host_owner;
    h::ModuleError err = h::ModuleError::None;
    std::string msg;
    NV_CHECK(host.load_dylib(NV_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    (void)host.pump();

    const std::string status0 = node(host, 3u).text;
    const bool hap_ok = status0.find("hap=" + std::to_string(NV_MOD_UNSUPPORTED) + ";") != std::string::npos
#if defined(_WIN32)
                        || status0.find("hap=" + std::to_string(NV_MOD_OK) + ";") != std::string::npos
#endif
        ;
    NV_CHECK(hap_ok);
    NV_CHECK(status0.find("thm=0;") != std::string::npos);
    NV_CHECK(status0.find("launch=nv://win/startup;") != std::string::npos);

    // Retained `theme_changed` & `locale_changed` seeded on registration.
    const std::string events0 = node(host, 4u).text;
    NV_CHECK(events0.find("tev=1;") != std::string::npos);
    NV_CHECK(events0.find("lev=1;") != std::string::npos);

    // `WM_DPICHANGED` (144 DPI = 150%) pushes a retained `theme_changed` event across `DirectEventHub`.
    mods.system_env().on_dpi_changed(144u);
    (void)host.pump();
    const std::string events1 = node(host, 4u).text;
    NV_CHECK(events1.find("esc=150;") != std::string::npos);

    // Retained DPI snapshot survives a real Tier-2 `cdylib` hot reload!
    NV_CHECK(host.reload_dylib(NV_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    (void)host.pump();
    const std::string events_reload = node(host, 4u).text;
    NV_CHECK(events_reload.find("tev=1;") != std::string::npos);
    NV_CHECK(events_reload.find("esc=150;") != std::string::npos);

    // Deep-link push event reaches the reloaded cdylib.
    NV_CHECK(mods.linking().deliver_incoming_url("nv://win/deeplink?ok=1") == NV_MOD_OK);
    (void)host.pump();
    const std::string events_url = node(host, 4u).text;
    NV_CHECK(events_url.find("uev=1;url=nv://win/deeplink?ok=1") != std::string::npos);
  }

  mods.unregister_all();
  NV_CHECK(api->get_host_ops(NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NvModClipboardHostOps)) == nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_HAPTICS_SERVICE_ID, NV_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NvModHapticsHostOps)) == nullptr);
}

}  // namespace

void nv_test_win_direct_modules() { test_win_direct_cdylib_e2e_and_teardown(); }
