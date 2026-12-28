// Verifies `nv::hybrid::ShortcutsClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_shortcuts` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/shortcuts/ShortcutsHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>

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
  for (int i = 0; i < 6 && !src.empty(); ++i) {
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

nv::hybrid::ShortcutInput make_input(std::string key, std::string code) {
  nv::hybrid::ShortcutInput inp{};
  inp.key = std::move(key);
  inp.code = std::move(code);
  return inp;
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_SHORTCUTS_DYLIB", "nativeview_shortcuts");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: build `cargo xtask module build shortcuts` to run live C++ ShortcutsClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  auto get_iface = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_shortcuts)");
  auto unreg_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_shortcuts_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, dlerror());
  auto get_iface = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, dlerror());
  auto unreg_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_shortcuts_unregister_runtime"));
#endif
  require(get_iface != nullptr, "resolve nv_runtime_get_interface");
  const NvRuntimeApi* api = get_iface(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION)");

  {
    auto session = nv::host::RuntimeSession::create(
        api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
    require(session.has_value(), "RuntimeSession::create");
    auto transport = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
    nv::hybrid::ShortcutsClient client(transport);
    require(client.clear().has_value(), "clear()");

    // 1. Scopes + EXT-5 KeyTrigger (Physical, LogicalChar, Named)
    auto global_scope = client.push_scope(0, true, false);
    require(global_scope.has_value() && *global_scope > 0, "push global scope");

    nv::hybrid::ShortcutSpec cmd_k{
        1u,  // PRIMARY
        nv::hybrid::KeyTrigger{nv::hybrid::KeyTrigger::Physical{nv::hybrid::PhysicalKeyCode::KeyK}},
        nv::hybrid::ShortcutInputPolicy::AllowInTextInput,
        nv::hybrid::ShortcutControlPolicy::BlockOnInteractiveControl,
        true,
        false,
    };
    auto b_cmd_k = client.register_(*global_scope, cmd_k);
    require(b_cmd_k.has_value() && *b_cmd_k > 0, "register PRIMARY+KeyK");

    nv::hybrid::ShortcutSpec help_q{
        0u,
        nv::hybrid::KeyTrigger{nv::hybrid::KeyTrigger::LogicalChar{static_cast<uint32_t>('?')}},
        nv::hybrid::ShortcutInputPolicy::BlockInTextInput,
        nv::hybrid::ShortcutControlPolicy::BlockOnInteractiveControl,
        true,
        false,
    };
    auto b_help = client.register_(*global_scope, help_q);
    require(b_help.has_value() && *b_help > 0, "register LogicalChar '?'");

    // Hint formatting
    auto apple_hint = client.format_hint(cmd_k, nv::hybrid::PlatformKeyStyle::Apple);
    require(apple_hint.has_value() && *apple_hint == "\xE2\x8C\x98K", "Apple hint ⌘K");
    auto std_hint = client.format_hint(cmd_k, nv::hybrid::PlatformKeyStyle::Standard);
    require(std_hint.has_value() && *std_hint == "Ctrl+K", "Standard hint Ctrl+K");

    // Physical match on Cyrillic layout inside text input (AllowInTextInput)
    auto inp_k = make_input("\xD0\xBB", "KeyK");
    inp_k.meta = true;
    inp_k.inTextInput = true;
    auto hit_k = client.resolve(inp_k, nv::hybrid::PlatformKeyStyle::Apple);
    require(hit_k.has_value() && *hit_k == *b_cmd_k, "resolve physical KeyK in text input");

    // LogicalChar blocked inside text input, matches outside
    auto inp_q = make_input("?", "Slash");
    inp_q.inTextInput = true;
    auto miss_q = client.resolve(inp_q, nv::hybrid::PlatformKeyStyle::Standard);
    require(miss_q.has_value() && !miss_q->has_value(), "blocked in text input");
    inp_q.inTextInput = false;
    auto hit_q = client.resolve(inp_q, nv::hybrid::PlatformKeyStyle::Standard);
    require(hit_q.has_value() && *hit_q == *b_help, "matches outside text input");

    // 2. Modal barrier + Named trigger
    auto modal_scope = client.push_scope(10, true, true);
    require(modal_scope.has_value(), "push modal scope");
    nv::hybrid::ShortcutSpec esc_spec{
        0u,
        nv::hybrid::KeyTrigger{nv::hybrid::KeyTrigger::Named{nv::hybrid::NamedShortcutKey::Escape}},
        nv::hybrid::ShortcutInputPolicy::AllowInTextInput,
        nv::hybrid::ShortcutControlPolicy::BlockOnInteractiveControl,
        true,
        false,
    };
    auto b_esc = client.register_(*modal_scope, esc_spec);
    require(b_esc.has_value(), "register Named Escape");

    auto blocked_global = client.resolve(inp_k, nv::hybrid::PlatformKeyStyle::Apple);
    require(blocked_global.has_value() && !blocked_global->has_value(), "modal barrier blocks global");
    auto hit_esc = client.resolve(make_input("Escape", "Escape"), nv::hybrid::PlatformKeyStyle::Apple);
    require(hit_esc.has_value() && *hit_esc == *b_esc, "modal Escape resolves");

    // Deactivating modal restores global scope
    auto toggled = client.set_scope_active(*modal_scope, false);
    require(toggled.has_value() && *toggled, "deactivate modal scope");
    auto restored = client.resolve(inp_k, nv::hybrid::PlatformKeyStyle::Apple);
    require(restored.has_value() && *restored == *b_cmd_k, "global scope restored");

    // 3. Conflict detection
    auto b_dup = client.register_(*global_scope, cmd_k);
    require(b_dup.has_value(), "register duplicate");
    auto conflicts = client.detect_conflicts();
    require(conflicts.has_value() && conflicts->size() == 1, "detect 1 conflict");
    require((*conflicts)[0].winnerBindingId == *b_dup && (*conflicts)[0].shadowedBindingId == *b_cmd_k,
            "newest binding wins conflict");

    // 4. Portability validation & key parsers
    require(client.validate_portable(cmd_k).has_value(), "cmd_k is portable");
    nv::hybrid::ShortcutSpec bad_alt{
        16u,  // ALT
        nv::hybrid::KeyTrigger{nv::hybrid::KeyTrigger::LogicalChar{static_cast<uint32_t>('a')}},
        nv::hybrid::ShortcutInputPolicy::BlockInTextInput,
        nv::hybrid::ShortcutControlPolicy::BlockOnInteractiveControl,
        true,
        false,
    };
    require(!client.validate_portable(bad_alt).has_value(), "ALT + ASCII letter rejected");

    auto parsed_phys = client.parse_physical_code("KeyK");
    require(parsed_phys.has_value() && *parsed_phys == nv::hybrid::PhysicalKeyCode::KeyK, "parse KeyK");
    auto parsed_named = client.parse_named_key("Esc");
    require(parsed_named.has_value() && *parsed_named == nv::hybrid::NamedShortcutKey::Escape, "parse Esc");
    auto browser_plat = client.detect_platform_from_browser("MacIntel", "Mozilla/5.0");
    require(browser_plat.has_value() && *browser_plat == nv::hybrid::PlatformKeyStyle::Apple, "detect Apple");

    // 5. Invalid scope error
    auto bad_reg = client.register_(99999u, cmd_k);
    require(!bad_reg.has_value() && bad_reg.error().code() == NV_MOD_INVALID_ARG, "invalid scope rejected");

    require(client.clear().has_value(), "final clear()");
  }

  if (unreg_fn != nullptr) unreg_fn();
  std::cout << "C++ ShortcutsClient live libnv_runtime test passed!\n";
  return 0;
}
