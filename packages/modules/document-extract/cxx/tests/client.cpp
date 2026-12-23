// Verifies `nv::hybrid::DocumentExtractClient` over `nv::host::RuntimeRouterTransport` backed by
// the shared `libnv_runtime` and dynamically loaded `libnativeview_document_extract`
// (auto-registered on load), covering sync methods and EXT-2 async dispatch.

#include <nv/document_extract/DocumentExtractHybridSpec.generated.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>

#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <future>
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

std::string resolve_lib(const char* env_var, const char* alt_env, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  if (alt_env != nullptr) {
    if (const char* v = std::getenv(alt_env); v != nullptr && v[0] != '\0') {
      return std::string(v);
    }
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

std::vector<uint8_t> to_bytes(std::string_view s) {
  return std::vector<uint8_t>(s.begin(), s.end());
}

nv::hybrid::ExtractOptions default_opts() {
  nv::hybrid::ExtractOptions opts{};
  opts.maxFileBytes = 32u * 1024u * 1024u;
  opts.maxOutputChars = 500000u;
  opts.ocrLanguages = {"en-US"};
  opts.enableOcr = false;
  return opts;
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", nullptr, "nv_runtime");
  const std::string mod_path = resolve_lib(
      "NV_DOCUMENT_EXTRACT_LIB", "NV_DOCUMENT_EXTRACT_DYLIB", "nativeview_document_extract");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build document-extract` to execute live C++ "
                 "DocumentExtractClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_document_extract)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(
      GetProcAddress(mod_lib, "nv_mod_document_extract_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_document_extract)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn =
      reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_document_extract_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::DocumentExtractClient client(router);

  const auto html = to_bytes("<h1>Lease Notice</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>");

  // 1. detect_kind & detect_mime
  auto kind = client.detect_kind("notice.html", html);
  require(kind.has_value() && *kind == nv::hybrid::DocumentKind::Html, "detect_kind HTML");
  auto mime = client.detect_mime(*kind, "notice.html", html);
  require(mime.has_value() && *mime == "text/html", "detect_mime text/html");

  const auto pdf_magic = to_bytes("%PDF-1.7\n");
  auto pdf_kind = client.detect_kind("upload.bin", pdf_magic);
  require(pdf_kind.has_value() && *pdf_kind == nv::hybrid::DocumentKind::Pdf, "detect_kind PDF magic");

  // 2. extract_bytes (sync)
  auto doc = client.extract_bytes("notice.html", html, default_opts());
  require(doc.has_value(), "extract_bytes ok");
  require(doc->kind == nv::hybrid::DocumentKind::Html, "doc kind HTML");
  require(doc->mime == "text/html", "doc mime");
  require(doc->text.find("1,500") != std::string::npos && doc->text.find("utilities.") != std::string::npos,
          "extracted HTML text");
  require(!doc->truncated, "not truncated");

  // 3. max_file_bytes limit enforced -> InvalidArg
  auto tiny_opts = default_opts();
  tiny_opts.maxFileBytes = 8u;
  auto too_big = client.extract_bytes("notice.html", html, tiny_opts);
  require(!too_big.has_value() && too_big.error().code() == NV_MOD_INVALID_ARG,
          "maxFileBytes rejected with InvalidArg");

  // 4. extract_bytes_async (EXT-2 async dispatch off caller thread)
  {
    auto prom = std::make_shared<
        std::promise<nv::host::Expected<nv::hybrid::ExtractedDocument, nv::hybrid::DirectError>>>();
    auto fut = prom->get_future();
    auto handle = client.extract_bytes_async(
        "notice.html", html, default_opts(),
        [prom](nv::host::Expected<nv::hybrid::ExtractedDocument, nv::hybrid::DirectError> res) {
          prom->set_value(std::move(res));
        });
    require(fut.wait_for(std::chrono::seconds(5)) == std::future_status::ready,
            "extract_bytes_async completed");
    auto async_doc = fut.get();
    require(async_doc.has_value() && async_doc->text == doc->text, "extract_bytes_async matches sync");
    (void)handle;
  }

  // 5. extract_file_async on a real temporary file + NotFound error
  {
    const auto tmp_path = std::filesystem::temp_directory_path() / "nv_doc_extract_cxx_test.md";
    {
      std::ofstream out(tmp_path, std::ios::binary);
      out << "# Notes\n\nExtracted from disk.\n";
    }
    auto prom = std::make_shared<
        std::promise<nv::host::Expected<nv::hybrid::ExtractedDocument, nv::hybrid::DirectError>>>();
    auto fut = prom->get_future();
    auto handle = client.extract_file_async(
        tmp_path.string(), default_opts(),
        [prom](nv::host::Expected<nv::hybrid::ExtractedDocument, nv::hybrid::DirectError> res) {
          prom->set_value(std::move(res));
        });
    require(fut.wait_for(std::chrono::seconds(5)) == std::future_status::ready,
            "extract_file_async completed");
    auto file_doc = fut.get();
    std::error_code ec;
    std::filesystem::remove(tmp_path, ec);
    require(file_doc.has_value() && file_doc->kind == nv::hybrid::DocumentKind::Markdown &&
                file_doc->text.find("Extracted from disk.") != std::string::npos,
            "extract_file_async markdown");
    (void)handle;

    auto missing_prom = std::make_shared<
        std::promise<nv::host::Expected<nv::hybrid::ExtractedDocument, nv::hybrid::DirectError>>>();
    auto missing_fut = missing_prom->get_future();
    auto missing_handle = client.extract_file_async(
        (std::filesystem::temp_directory_path() / "nv_doc_extract_does_not_exist_9999.txt").string(),
        default_opts(),
        [missing_prom](
            nv::host::Expected<nv::hybrid::ExtractedDocument, nv::hybrid::DirectError> res) {
          missing_prom->set_value(std::move(res));
        });
    require(missing_fut.wait_for(std::chrono::seconds(5)) == std::future_status::ready,
            "missing file async completed");
    auto missing = missing_fut.get();
    require(!missing.has_value() && missing.error().code() == NV_MOD_NOT_FOUND,
            "missing file returns NotFound");
    (void)missing_handle;
  }

  // 6. Malformed wire rejected cleanly by Rust dispatcher
  const std::vector<uint8_t> truncated{0xFFu, 0xFFu};
  auto bad_wire = router->invoke_sync(NV_MOD_DOCUMENT_EXTRACT_SERVICE_ID,
                                      NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND, truncated);
  require(!bad_wire.has_value(), "truncated wire rejected");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "document-extract C++ DocumentExtractClient live libnv_runtime tests passed\n";
  return 0;
}
