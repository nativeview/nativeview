// Verifies `nv::hybrid::I18nClient` over `nv::host::RuntimeRouterTransport` backed by the shared
// `libnv_runtime` and dynamically loaded `libnativeview_i18n`, exercising EXT-5 `MessageArg`
// `std::variant` tagged unions and EXT-4 `TranslatorHandle` RAII.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/i18n/I18nHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 5 && !src.empty(); ++i) {
    if (std::filesystem::is_regular_file(src / "Cargo.lock", ec)) return src;
    src = src.parent_path();
  }
  return {};
}

std::string dylib_name(const char* stem) {
#if defined(_WIN32)
  return std::string(stem) + ".dll";
#elif defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_I18N_DYLIB", "nativeview_i18n");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build i18n` to execute live C++ I18nClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_i18n)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_i18n_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_i18n)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_i18n_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::I18nClient client(router);

  // 1. Locale parsing, negotiation, and RTL mirroring
  auto info = client.parse_locale("ar_EG");
  require(info.has_value() && info->canonicalTag == "ar-EG" && info->isRtl, "parse_locale ar-EG");
  auto chain = client.fallback_chain("zh-Hans-CN", std::string("en"));
  require(chain.has_value() && chain->size() == 4u && (*chain)[3] == "en", "fallback_chain");
  auto match = client.best_match("de-AT", std::vector<std::string>{"en-US", "de-DE"});
  require(match.has_value() && match->has_value() && **match == "de-DE", "best_match");
  auto mirror = client.should_mirror_icon(nv::hybrid::LocaleDirection::Rtl, nv::hybrid::IconMirrorPolicy::Directional);
  require(mirror.has_value() && *mirror, "should_mirror_icon");

  // 2. Translator RAII lifecycle + EXT-5 MessageArg tagged-union variants
  {
    auto tr = client.create_translator("en-US", "en-US");
    require(tr.has_value(), "create_translator");
    require(client.live_translator_count().value() == 1u, "1 live translator");
    auto ins = client.insert_messages(
        *tr, "en-US",
        {nv::hybrid::MessageEntry{"items", "Hi {user}, {count, plural, one {# item} other {# items}} ({ratio})"}});
    require(ins.has_value(), "insert_messages");

    std::vector<nv::hybrid::MessageArg> args;
    args.push_back(nv::hybrid::MessageArg{nv::hybrid::MessageArg::Text{"user", "Ada"}});
    args.push_back(nv::hybrid::MessageArg{nv::hybrid::MessageArg::Integer{"count", 3}});
    args.push_back(nv::hybrid::MessageArg{nv::hybrid::MessageArg::FixedDecimal{"ratio", 1.5, 2u}});
    auto rendered = client.translate(*tr, "items", args);
    require(rendered.has_value() && *rendered == "Hi Ada, 3 items (1.50)", "translate tagged MessageArg");

    auto missing = client.translate(*tr, "missing.key", {});
    require(missing.has_value() && *missing == "missing.key", "missing key fallback");
    auto diags = client.take_missing_diagnostics(*tr);
    require(diags.has_value() && diags->size() == 1u && (*diags)[0].key == "missing.key", "missing diagnostics");
  }
  require(client.live_translator_count().value() == 0u, "RAII closed translator");

  // 3. Formatting, plurals, metadata, and pseudo-localization
  nv::hybrid::NumberFormatOptions opts{nv::hybrid::NumberStyle::Decimal, nv::hybrid::RoundingMode::HalfAwayFromZero, 2u, 2u, true};
  auto num = client.format_number("en-US", 1234.5, opts);
  require(num.has_value() && *num == "1,234.50", "format_number");
  auto cur = client.format_currency("en-US", 12.5, "USD");
  require(cur.has_value() && cur->find("12.50") != std::string::npos, "format_currency");
  auto dt = client.format_date("en-US", nv::hybrid::CalendarDate{2026, 3u, 15u}, nv::hybrid::DateStyle::Short);
  require(dt.has_value() && !dt->empty(), "format_date");
  auto tm = client.format_time("de-DE", nv::hybrid::CalendarTime{14u, 30u, 5u}, nv::hybrid::TimeStyle::Short);
  require(tm.has_value() && tm->find("14:30") != std::string::npos, "format_time");
  auto rel = client.format_relative_time("en-US", -2, nv::hybrid::RelativeUnit::Hour);
  require(rel.has_value() && rel->find("2") != std::string::npos, "format_relative_time");
  auto pl = client.plural_category_int("pl-PL", nv::hybrid::PluralKind::Cardinal, 3);
  require(pl.has_value() && *pl == nv::hybrid::PluralCategory::Few, "plural_category_int");
  auto dow = client.first_day_of_week("de-DE");
  require(dow.has_value() && *dow == nv::hybrid::Weekday::Monday, "first_day_of_week");
  auto meta = client.locale_metadata("en-US");
  require(meta.has_value() && meta->decimalSeparator == ".", "locale_metadata");
  auto pseudo = client.pseudo_localize("Hello {name}");
  require(pseudo.has_value() && pseudo->find("{name}") != std::string::npos, "pseudo_localize");

  // 4. Invalid locale rejected
  require(!client.parse_locale("").has_value(), "empty locale rejected");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "i18n C++ I18nClient live libnv_runtime tests passed\n";
  return 0;
}
