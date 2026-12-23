// Verifies `nv::hybrid::MdxClient` over `nv::host::RuntimeRouterTransport` backed by the shared
// `libnv_runtime` and dynamically loaded `libnativeview_mdx`, exercising recursive EXT-5
// `std::variant` AST nodes (`Block`, `Inline`, `DirectiveBlock`, `PropValue`) and EXT-4 handles.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/mdx/MdxHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <variant>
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
  const std::string mod_path = resolve_lib("NV_MDX_DYLIB", "nativeview_mdx");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build mdx` to execute live C++ MdxClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_mdx)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_mdx_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_mdx)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_mdx_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::MdxClient client(router);

  const std::string src =
      "---\ntitle: Guide\norder: 2\n---\n\n"
      "# Hello **World**\n\n"
      "See [NativeView](https://nativeview.org) and `code`.\n\n"
      ":::callout{kind=\"tip\" title=\"Note\"}\nNested **tip**.\n:::\n\n"
      "<Badge label=\"Beta\" count={3} active={true} />\n\n"
      "```rust\nfn main() {}\n```\n";

  // 1. Recursive tagged-union AST compilation
  auto doc = client.compile_document("/guide", "guide.mdx", src);
  require(doc.has_value() && doc->route == "/guide" && doc->title == "Guide", "compile_document metadata");
  require(!doc->blocks.empty(), "compiled blocks non-empty");
  const auto* heading = std::get_if<nv::hybrid::Block::Heading>(&doc->blocks[0].value);
  require(heading != nullptr && heading->level == 1u, "first block is H1 Heading");

  bool saw_link = false;
  bool saw_callout = false;
  bool saw_badge = false;
  for (const auto& b : doc->blocks) {
    if (const auto* p = std::get_if<nv::hybrid::Block::Paragraph>(&b.value)) {
      for (const auto& inl : p->content) {
        if (const auto* l = std::get_if<nv::hybrid::Inline::Link>(&inl.value)) {
          if (l->url == "https://nativeview.org") saw_link = true;
        }
      }
    } else if (const auto* d = std::get_if<nv::hybrid::Block::Directive>(&b.value)) {
      if (d->value && std::holds_alternative<nv::hybrid::DirectiveBlock::Callout>(d->value->value)) {
        saw_callout = true;
      }
    } else if (const auto* c = std::get_if<nv::hybrid::Block::Component>(&b.value)) {
      if (c->value && c->value->name == "Badge") {
        for (const auto& prop : c->value->props) {
          if (prop.name == "count") {
            const auto* iv = std::get_if<nv::hybrid::PropValue::Integer>(&prop.value.value);
            require(iv != nullptr && iv->value == 3, "Badge count prop == 3");
            saw_badge = true;
          }
        }
      }
    }
  }
  require(saw_link && saw_callout && saw_badge, "saw Link, Callout directive, and Badge component");

  // 2. Frontmatter, URL safety, slugify, highlight
  auto fm = client.parse_frontmatter(src);
  require(fm.has_value() && !fm->empty(), "parse_frontmatter");
  auto safe = client.is_safe_url("https://nativeview.org");
  auto unsafe_u = client.is_safe_url("javascript:alert(1)");
  require(safe.has_value() && *safe && unsafe_u.has_value() && !*unsafe_u, "is_safe_url");
  auto slug = client.slugify("Hello, World!");
  require(slug.has_value() && *slug == "hello-world", "slugify");

  auto hl = client.highlight_code("rust", "fn main() {}");
  require(hl.has_value() && hl->size() == 1u, "highlight_code");

  // 3. Streaming parser RAII handle lifecycle
  {
    auto stream = client.stream_create(nv::hybrid::StreamOptions{true, true});
    require(stream.has_value(), "stream_create");
    auto live = client.live_stream_count();
    require(live.has_value() && *live == 1u, "1 live stream");
    auto u1 = client.stream_push_chunk(*stream, "# Title\n\nStreaming **text");
    require(u1.has_value() && !u1->finished, "stream_push_chunk");
    auto fin = client.stream_finish(*stream);
    require(fin.has_value() && fin->finished, "stream_finish");
  }
  require(client.live_stream_count().value() == 0u, "RAII closed stream");

  // 4. Search index build, encode, decode, query, RAII cleanup
  {
    std::vector<nv::hybrid::SearchDocInput> docs;
    docs.push_back(nv::hybrid::SearchDocInput{"/routing", "routing.mdx", "# Routing\n\nNested stack navigation."});
    auto idx = client.search_build(docs);
    require(idx.has_value(), "search_build");
    auto bytes = client.search_encode(*idx);
    require(bytes.has_value() && !bytes->empty(), "search_encode");
    auto dec = client.search_decode(*bytes);
    require(dec.has_value(), "search_decode");
    auto hits = client.search_query(*dec, "navigation", 5u);
    require(hits.has_value() && hits->size() == 1u && (*hits)[0].route == "/routing", "search_query");
  }
  require(client.live_search_count().value() == 0u, "RAII closed search handles");

  // 5. Corrupt search index rejected
  auto bad = client.search_decode(std::vector<uint8_t>{1u, 2u, 3u});
  require(!bad.has_value(), "corrupt search index rejected");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "mdx C++ MdxClient live libnv_runtime tests passed\n";
  return 0;
}
