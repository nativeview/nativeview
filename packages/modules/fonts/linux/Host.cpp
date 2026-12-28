#include <nv/fonts/provider.hpp>
#if defined(__linux__)
#include <dlfcn.h>
#include <unistd.h>
#include <algorithm>
#include <filesystem>
#include <fstream>
#include <map>
#include <mutex>
#include <set>

namespace nv::fonts {
namespace {
struct FcConfig;
struct FcPattern;
struct FcObjectSet;
struct FcFontSet { int nfont; int sfont; FcPattern** fonts; };

struct FontconfigApi {
  void* lib = nullptr;
  int (*init)() = nullptr;
  FcConfig* (*current)() = nullptr;
  int (*add_file)(FcConfig*, const uint8_t*) = nullptr;
  void (*clear_app)(FcConfig*) = nullptr;
  FcPattern* (*pat_create)() = nullptr;
  void (*pat_destroy)(FcPattern*) = nullptr;
  FcObjectSet* (*os_build)(const char*, ...) = nullptr;
  void (*os_destroy)(FcObjectSet*) = nullptr;
  FcFontSet* (*font_list)(FcConfig*, FcPattern*, FcObjectSet*) = nullptr;
  void (*fs_destroy)(FcFontSet*) = nullptr;
  int (*pat_get_str)(const FcPattern*, const char*, int, uint8_t**) = nullptr;

  FontconfigApi() {
    lib = dlopen("libfontconfig.so.1", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return;
    init = reinterpret_cast<decltype(init)>(dlsym(lib, "FcInit"));
    current = reinterpret_cast<decltype(current)>(dlsym(lib, "FcConfigGetCurrent"));
    add_file = reinterpret_cast<decltype(add_file)>(dlsym(lib, "FcConfigAppFontAddFile"));
    clear_app = reinterpret_cast<decltype(clear_app)>(dlsym(lib, "FcConfigAppFontClear"));
    pat_create = reinterpret_cast<decltype(pat_create)>(dlsym(lib, "FcPatternCreate"));
    pat_destroy = reinterpret_cast<decltype(pat_destroy)>(dlsym(lib, "FcPatternDestroy"));
    os_build = reinterpret_cast<decltype(os_build)>(dlsym(lib, "FcObjectSetBuild"));
    os_destroy = reinterpret_cast<decltype(os_destroy)>(dlsym(lib, "FcObjectSetDestroy"));
    font_list = reinterpret_cast<decltype(font_list)>(dlsym(lib, "FcFontList"));
    fs_destroy = reinterpret_cast<decltype(fs_destroy)>(dlsym(lib, "FcFontSetDestroy"));
    pat_get_str = reinterpret_cast<decltype(pat_get_str)>(dlsym(lib, "FcPatternGetString"));
    if (!init || !current || !add_file || !clear_app || !pat_create || !pat_destroy ||
        !os_build || !os_destroy || !font_list || !fs_destroy || !pat_get_str || !init()) {
      dlclose(lib); lib = nullptr;
    }
  }
  ~FontconfigApi() { if (lib) dlclose(lib); }
  bool available() const noexcept { return lib != nullptr; }
};

class LinuxFontsHost final : public hybrid::FontsProvider {
  struct Entry { hybrid::RegisteredFont info; std::string path; bool temp_file = false; };
  FontconfigApi fc_;
  std::mutex mu_;
  uint32_t next_handle_ = 1;
  std::map<uint32_t, Entry> entries_;

  void rebuild_app_fonts_locked() {
    FcConfig* cfg = fc_.current();
    if (!cfg) return;
    fc_.clear_app(cfg);
    for (const auto& [_, e] : entries_) fc_.add_file(cfg, reinterpret_cast<const uint8_t*>(e.path.c_str()));
  }

 public:
  ~LinuxFontsHost() override {
    std::lock_guard lk(mu_);
    if (fc_.available()) {
      if (FcConfig* cfg = fc_.current()) fc_.clear_app(cfg);
    }
    for (const auto& [_, e] : entries_) {
      if (e.temp_file) { std::error_code ec; std::filesystem::remove(e.path, ec); }
    }
  }

  hybrid::FontCapabilities capabilities(NvSurfaceToken) override {
    const bool ok = fc_.available();
    return {ok, ok, ok, ok};
  }

  void registerBytes(NvSurfaceToken, uint64_t, std::string_view family, nv::host::ByteView data,
                     std::function<void(int32_t, hybrid::RegisteredFont)> done) override {
    if (!fc_.available()) { done(NV_MOD_UNSUPPORTED, {}); return; }
    if (!has_valid_font_magic({data.data(), data.size()})) { done(NV_MOD_CODEC, {}); return; }
    std::lock_guard lk(mu_);
    const uint32_t h = next_handle_++;
    const auto tmp = std::filesystem::temp_directory_path() / ("nv-font-" + std::to_string(getpid()) + "-" + std::to_string(h) + ".ttf");
    std::ofstream out(tmp, std::ios::binary);
    out.write(reinterpret_cast<const char*>(data.data()), static_cast<std::streamsize>(data.size()));
    out.close();
    if (!out || !fc_.add_file(fc_.current(), reinterpret_cast<const uint8_t*>(tmp.c_str()))) {
      std::error_code ec; std::filesystem::remove(tmp, ec);
      done(NV_MOD_IO_ERROR, {}); return;
    }
    hybrid::RegisteredFont info{h, family.empty() ? tmp.stem().string() : std::string(family), 400, hybrid::FontStyle::Normal, false};
    entries_[h] = Entry{info, tmp.string(), true};
    done(NV_MOD_OK, std::move(info));
  }

  void registerFile(NvSurfaceToken, uint64_t, std::string_view family, std::string_view path,
                    std::function<void(int32_t, hybrid::RegisteredFont)> done) override {
    if (!fc_.available()) { done(NV_MOD_UNSUPPORTED, {}); return; }
    if (path.empty()) { done(NV_MOD_INVALID_ARG, {}); return; }
    const std::string p(path);
    if (!std::filesystem::exists(p)) { done(NV_MOD_NOT_FOUND, {}); return; }
    std::lock_guard lk(mu_);
    if (!fc_.add_file(fc_.current(), reinterpret_cast<const uint8_t*>(p.c_str()))) { done(NV_MOD_CODEC, {}); return; }
    const uint32_t h = next_handle_++;
    hybrid::RegisteredFont info{h, family.empty() ? std::filesystem::path(p).stem().string() : std::string(family), 400, hybrid::FontStyle::Normal, false};
    entries_[h] = Entry{info, p, false};
    done(NV_MOD_OK, std::move(info));
  }

  void unregister(NvSurfaceToken, uint32_t handle) override {
    if (!fc_.available()) throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "fontconfig unavailable");
    std::lock_guard lk(mu_);
    auto it = entries_.find(handle);
    if (it == entries_.end()) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "font handle not found");
    const std::string remove_path = it->second.temp_file ? it->second.path : std::string{};
    entries_.erase(it);
    rebuild_app_fonts_locked();
    if (!remove_path.empty()) { std::error_code ec; std::filesystem::remove(remove_path, ec); }
  }

  std::vector<hybrid::RegisteredFont> listRegistered(NvSurfaceToken) override {
    std::lock_guard lk(mu_);
    std::vector<hybrid::RegisteredFont> out;
    out.reserve(entries_.size());
    for (const auto& [_, e] : entries_) out.push_back(e.info);
    return out;
  }

  std::vector<std::string> listSystemFamilies(NvSurfaceToken) override {
    if (!fc_.available()) throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "fontconfig unavailable");
    FcPattern* pat = fc_.pat_create();
    FcObjectSet* os = fc_.os_build("family", nullptr);
    FcFontSet* fs = (pat && os) ? fc_.font_list(fc_.current(), pat, os) : nullptr;
    std::set<std::string> uniq;
    if (fs) {
      for (int i = 0; i < fs->nfont; ++i) {
        uint8_t* fam = nullptr;
        if (fc_.pat_get_str(fs->fonts[i], "family", 0, &fam) == 0 && fam) uniq.emplace(reinterpret_cast<const char*>(fam));
      }
      fc_.fs_destroy(fs);
    }
    if (os) fc_.os_destroy(os);
    if (pat) fc_.pat_destroy(pat);
    return {uniq.begin(), uniq.end()};
  }
};
}  // namespace

std::unique_ptr<hybrid::FontsProvider> make_linux_host(NvDirectEventSink) {
  return std::make_unique<LinuxFontsHost>();
}
}  // namespace nv::fonts
#else
namespace nv::fonts {
class UnsupportedFonts final : public hybrid::FontsProvider {
 public:
  hybrid::FontCapabilities capabilities(NvSurfaceToken) override { return {}; }
  void registerBytes(NvSurfaceToken, uint64_t, std::string_view, nv::host::ByteView, std::function<void(int32_t, hybrid::RegisteredFont)> d) override { d(NV_MOD_UNSUPPORTED, {}); }
  void registerFile(NvSurfaceToken, uint64_t, std::string_view, std::string_view, std::function<void(int32_t, hybrid::RegisteredFont)> d) override { d(NV_MOD_UNSUPPORTED, {}); }
  void unregister(NvSurfaceToken, uint32_t) override { throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "unsupported"); }
  std::vector<hybrid::RegisteredFont> listRegistered(NvSurfaceToken) override { return {}; }
  std::vector<std::string> listSystemFamilies(NvSurfaceToken) override { throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "unsupported"); }
};
std::unique_ptr<hybrid::FontsProvider> make_linux_host(NvDirectEventSink) { return std::make_unique<UnsupportedFonts>(); }
}  // namespace nv::fonts
#endif
