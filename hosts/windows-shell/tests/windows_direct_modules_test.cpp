// Win32 Direct-FFI OS module tests (portable parity suite runs on macOS/Linux/Windows;
// `#if defined(_WIN32)` section exercises live Win32 Clipboard, Known Folders, CredMan, and AssocQuery).
#include "NveWinDirectModules.hpp"
#include "windows_test_helpers.hpp"

#include <nve/filesystem/filesystem_helpers.hpp>
#include <nve/linking/linking_validate.hpp>
#include <nve/secure_store/secure_store_validate.hpp>
#include <nve/system_env/locale_parser.hpp>

#include <string>
#include <vector>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace h = nve::host;
namespace hy = nve::hybrid;

constexpr NveSurfaceToken kSurf{1u, 1u};

void test_win_clipboard_utf16_codec_parity() {
  // >16 KiB UTF-8 + non-BMP emoji (surrogate pairs) round-trip through CF_UNICODETEXT codec.
  const std::string input = std::string(18000u, 'W') + "-\xF0\x9F\x8E\xAF-\xE2\x9C\x93";
  const std::vector<char16_t> wide = nve::clipboard_win::encode_cf_unicodetext(input);
  NVE_CHECK(!wide.empty() && wide.back() == u'\0');
  NVE_CHECK(nve::clipboard_win::decode_cf_unicodetext(wide) == input);

  // Embedded NUL terminates `CF_UNICODETEXT` cleanly without reading past NUL.
  const char16_t trailing[] = {u'h', u'i', u'\0', u'X', u'Y'};
  NVE_CHECK(nve::clipboard_win::decode_cf_unicodetext(trailing) == "hi");

  // Ill-formed UTF-8 rejected with `NVE_MOD_INVALID_ARG`.
  int32_t bad_utf8 = 0;
  try {
    const std::string invalid("\xFF\xFE", 2u);
    (void)nve::clipboard_win::encode_cf_unicodetext(invalid);
  } catch (const h::DirectError& e) {
    bad_utf8 = e.code();
  }
  NVE_CHECK(bad_utf8 == NVE_MOD_INVALID_ARG);

  // Unpaired UTF-16 surrogate rejected with `NVE_MOD_CODEC`.
  int32_t bad_surrogate = 0;
  try {
    const char16_t lone[] = {0xD800u, u'\0'};
    (void)nve::clipboard_win::decode_cf_unicodetext(lone);
  } catch (const h::DirectError& e) {
    bad_surrogate = e.code();
  }
  NVE_CHECK(bad_surrogate == NVE_MOD_CODEC);
}

void test_win_validation_and_helpers_parity(NveWinDirectModules& mods) {
  // 1. SecureStore key & `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 B) boundary checks.
  NVE_CHECK(nve::secure_store_cxx::format_win32_cred_target("svc", "acct") == "nve:svc/acct");
  int32_t empty_key_code = 0;
  try {
    (void)mods.secure_store().get(kSurf, "", "acct");
  } catch (const h::DirectError& e) {
    empty_key_code = e.code();
  }
  NVE_CHECK(empty_key_code == NVE_MOD_INVALID_ARG);

  int32_t oversized_code = 0;
  try {
    const std::vector<uint8_t> too_big(nve::secure_store_cxx::kWin32CredMaxBlobBytes + 1u, 0xABu);
    mods.secure_store().set(kSurf, "svc", "acct", too_big);
  } catch (const h::DirectError& e) {
    oversized_code = e.code();
  }
  NVE_CHECK(oversized_code == NVE_MOD_INVALID_ARG);

  // 2. Linking strict Win32 `ShellExecuteW` policy blocks drive letters, file://, javascript:, UNC.
  NVE_CHECK(nve::linking_cxx::is_win32_safe_open_url("https://example.com/path?a=1"));
  NVE_CHECK(nve::linking_cxx::is_win32_safe_open_url("mailto:hello@example.com"));
  NVE_CHECK(nve::linking_cxx::is_win32_safe_open_url("nve://open/doc"));
  NVE_CHECK(!nve::linking_cxx::is_win32_safe_open_url("C:\\Windows\\System32\\cmd.exe"));
  NVE_CHECK(!nve::linking_cxx::is_win32_safe_open_url("file:///C:/Windows/win.ini"));
  NVE_CHECK(!nve::linking_cxx::is_win32_safe_open_url("javascript:alert(1)"));
  NVE_CHECK(!nve::linking_cxx::is_win32_safe_open_url("ms-msdt:/id"));
  NVE_CHECK(!nve::linking_cxx::is_win32_safe_open_url("nve://\\\\evil\\share"));

  int32_t blocked_open = 0;
  try {
    mods.linking().openUrl(kSurf, "C:\\Windows\\System32\\cmd.exe");
  } catch (const h::DirectError& e) {
    blocked_open = e.code();
  }
  NVE_CHECK(blocked_open == NVE_MOD_PERMISSION_DENIED);
  NVE_CHECK(!mods.linking().canOpenUrl(kSurf, "file:///etc/passwd"));
  NVE_CHECK(!mods.linking().canOpenUrl(kSurf, "javascript:void(0)"));

  // Launch-arg URI extraction skips flags and values, captures deep link.
  const std::string_view args[] = {
      "nve_windows_shell.exe", "--width", "800", "--dylib", "app.dll", "nve://win/launch?x=1"};
  const auto extracted = nve::linking_cxx::extract_initial_url_from_args(args);
  NVE_CHECK(extracted.has_value() && *extracted == "nve://win/launch?x=1");

  // 3. Filesystem filter normalization.
  const std::vector<hy::FileFilter> filters = {
      hy::FileFilter{.name = "Images", .extensions = {".png", "*.jpg", "bad/ext", "webp"}},
      hy::FileFilter{.name = "Any", .extensions = {"*.*"}},
  };
  const auto win_filters = nve::filesystem_cxx::build_win32_filter_entries(filters);
  NVE_CHECK(win_filters.size() == 2u);
  NVE_CHECK(win_filters[0].pattern == u"*.png;*.jpg;*.webp");
  NVE_CHECK(win_filters[1].pattern == u"*.*");

  // 4. SystemEnv DWM ARGB -> RGBA, DPI scaling, and BCP-47 / POSIX locale parser.
  NVE_CHECK(nve::system_env_cxx::argb_to_rgba(0xC40078D4u, true) == 0x0078D4FFu);
  NVE_CHECK(nve::system_env_win::dpi_to_scale_factor_x100(96u) == 100u);
  NVE_CHECK(nve::system_env_win::dpi_to_scale_factor_x100(144u) == 150u);
  NVE_CHECK(nve::system_env_win::dpi_to_scale_factor_x100(192u) == 200u);
  const hy::LocaleSnapshot ar = nve::system_env_cxx::parse_locale_tag("ar_EG.UTF-8", "Africa/Cairo", true);
  NVE_CHECK(ar.tag == "ar-EG" && ar.language == "ar" && ar.region == "EG" &&
            ar.textDirection == hy::TextDirection::Rtl && ar.uses24hClock && ar.timezone == "Africa/Cairo");

  // 5. Haptics honestly reports `NVE_MOD_UNSUPPORTED`.
  int32_t hap_st = 0;
  try {
    mods.haptics().impact(kSurf, hy::ImpactStyle::Heavy);
  } catch (const h::DirectError& e) {
    hap_st = e.code();
  }
  NVE_CHECK(hap_st == NVE_MOD_UNSUPPORTED);
}

#if defined(_WIN32)
void test_win_live_os_apis(NveWinDirectModules& mods) {
  // Real Win32 `SHGetKnownFolderPath` + `GetTempPathW`.
  for (const hy::StandardPathKind kind :
       {hy::StandardPathKind::Data, hy::StandardPathKind::Cache, hy::StandardPathKind::Config,
        hy::StandardPathKind::Temp, hy::StandardPathKind::Documents, hy::StandardPathKind::Downloads}) {
    NVE_CHECK(!mods.filesystem().standardPath(kSurf, kind).empty());
  }

  // Real Win32 Clipboard round-trip (preserving prior text if any).
  const auto prev = mods.clipboard().readText(kSurf);
  const std::string sample = std::string(18000u, 'V') + "-win32-unicode-\xE2\x9C\x93";
  mods.clipboard().writeText(kSurf, sample);
  NVE_CHECK(mods.clipboard().hasText(kSurf));
  const auto got = mods.clipboard().readText(kSurf);
  NVE_CHECK(got.has_value() && *got == sample);
  if (prev.has_value()) {
    mods.clipboard().writeText(kSurf, *prev);
  } else {
    mods.clipboard().clear(kSurf);
  }

  // Real Win32 Credential Manager round-trip under ephemeral service name.
  const std::string svc = "dev.nve.win.direct.test";
  const std::string acct = "probe";
  const std::vector<uint8_t> sec = {'w', 'i', 'n', '3', '2', 0x00u, 0x42u};
  (void)mods.secure_store().delete_(kSurf, svc, acct);
  mods.secure_store().set(kSurf, svc, acct, sec);
  const auto read_sec = mods.secure_store().get(kSurf, svc, acct);
  NVE_CHECK(read_sec.has_value() && *read_sec == sec);
  NVE_CHECK(mods.secure_store().delete_(kSurf, svc, acct));
  NVE_CHECK(!mods.secure_store().delete_(kSurf, svc, acct));

  // Real Win32 `AssocQueryStringW`.
  NVE_CHECK(mods.linking().canOpenUrl(kSurf, "https://example.com"));
  NVE_CHECK(!mods.linking().canOpenUrl(kSurf, "nve-bogus-scheme-4c-xyz://open"));
}
#endif

void test_win_direct_cdylib_e2e_and_teardown() {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  NVE_CHECK(api != nullptr);

  test_win_clipboard_utf16_codec_parity();

  // Declared BEFORE `NveWinHost` so `HostSession` drops ops leases before unregistering.
  NveWinDirectModules mods;
  mods.linking().set_initial_url(std::string("nve://win/startup"));
  NVE_CHECK(mods.register_all(api, &nve_runtime_register_wire_bridge));

  NVE_CHECK(api->get_host_ops(NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NveModClipboardHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_FILESYSTEM_SERVICE_ID, NVE_MOD_FILESYSTEM_SCHEMA_HASH,
                              sizeof(NveModFilesystemHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_SECURE_STORE_SERVICE_ID, NVE_MOD_SECURE_STORE_SCHEMA_HASH,
                              sizeof(NveModSecureStoreHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_LINKING_SERVICE_ID, NVE_MOD_LINKING_SCHEMA_HASH,
                              sizeof(NveModLinkingHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_SYSTEM_ENV_SERVICE_ID, NVE_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NveModSystemEnvHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_HAPTICS_SERVICE_ID, NVE_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NveModHapticsHostOps)) != nullptr);

  test_win_validation_and_helpers_parity(mods);
#if defined(_WIN32)
  test_win_live_os_apis(mods);
#endif

  {
    const auto host_owner = make_host(WinHostConfig{.surface_id = 43u, .width = 400.0f, .height = 240.0f});
    NveWinHost& host = *host_owner;
    h::ModuleError err = h::ModuleError::None;
    std::string msg;
    NVE_CHECK(host.load_dylib(NVE_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    (void)host.pump();

    const std::string status0 = node(host, 3u).text;
    NVE_CHECK(status0.find("hap=" + std::to_string(NVE_MOD_UNSUPPORTED) + ";") != std::string::npos);
    NVE_CHECK(status0.find("thm=0;") != std::string::npos);
    NVE_CHECK(status0.find("init=nve://win/startup;") != std::string::npos);

    // Retained `theme_changed` & `locale_changed` seeded on registration.
    const std::string events0 = node(host, 4u).text;
    NVE_CHECK(events0.find("tev=1;") != std::string::npos);
    NVE_CHECK(events0.find("lev=1;") != std::string::npos);

    // `WM_DPICHANGED` (144 DPI = 150%) pushes a retained `theme_changed` event across `DirectEventHub`.
    mods.system_env().on_dpi_changed(144u);
    (void)host.pump();
    const std::string events1 = node(host, 4u).text;
    NVE_CHECK(events1.find("esc=150;") != std::string::npos);

    // Retained DPI snapshot survives a real Tier-2 `cdylib` hot reload!
    NVE_CHECK(host.reload_dylib(NVE_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    (void)host.pump();
    const std::string events_reload = node(host, 4u).text;
    NVE_CHECK(events_reload.find("tev=1;") != std::string::npos);
    NVE_CHECK(events_reload.find("esc=150;") != std::string::npos);

    // Deep-link push event reaches the reloaded cdylib.
    NVE_CHECK(mods.linking().deliver_incoming_url("nve://win/deeplink?ok=1") == NVE_MOD_OK);
    (void)host.pump();
    const std::string events_url = node(host, 4u).text;
    NVE_CHECK(events_url.find("uev=1;url=nve://win/deeplink?ok=1") != std::string::npos);
  }

  mods.unregister_all();
  NVE_CHECK(api->get_host_ops(NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NveModClipboardHostOps)) == nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_HAPTICS_SERVICE_ID, NVE_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NveModHapticsHostOps)) == nullptr);
}

}  // namespace

void nve_test_win_direct_modules() { test_win_direct_cdylib_e2e_and_teardown(); }
