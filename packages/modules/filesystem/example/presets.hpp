// Shared standard-path descriptors, filter sanitization probes, generated C-ABI/wire checks,
// and isolated temp-directory file round-trip helpers for the Qt 6 and GTK4
// `nativeview-filesystem` standalone showcases.
#pragma once

#include <array>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <optional>
#include <random>
#include <sstream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

#if defined(_WIN32)
#include <process.h>
#else
#include <unistd.h>
#endif

#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>
#include <nv/filesystem/helpers.hpp>
#include <nv/filesystem/helpers_c.h>

namespace nv::filesystem::showcase {

inline constexpr NvSurfaceToken kSurface{1u, 1u};

struct StandardPathEntry {
  nv::hybrid::StandardPathKind kind;
  const char* label;
};

inline constexpr std::array<StandardPathEntry, 6> kStandardPaths{{
    {nv::hybrid::StandardPathKind::Data, "Data"},
    {nv::hybrid::StandardPathKind::Cache, "Cache"},
    {nv::hybrid::StandardPathKind::Config, "Config"},
    {nv::hybrid::StandardPathKind::Temp, "Temp"},
    {nv::hybrid::StandardPathKind::Documents, "Documents"},
    {nv::hybrid::StandardPathKind::Downloads, "Downloads"},
}};

template <typename Fn>
inline bool expect_status(Fn&& fn, int32_t expected_status, const char* label) {
  try {
    fn();
    std::cerr << "FAIL: probe '" << label << "' unexpectedly succeeded\n";
    return false;
  } catch (const nv::host::DirectError& err) {
    if (err.code() != expected_status) {
      std::cerr << "FAIL: probe '" << label << "' returned status=" << err.code()
                << " (expected " << expected_status << ")\n";
      return false;
    }
    return true;
  }
}

inline std::vector<nv::hybrid::FileFilter> make_sample_filters() {
  return {
      nv::hybrid::FileFilter{.name = "Documents", .extensions = {".txt", "*.md", "pdf"}},
      nv::hybrid::FileFilter{.name = "Images", .extensions = {"png", ".jpg", "*.webp"}},
      nv::hybrid::FileFilter{.name = "All Files", .extensions = {"*"}},
  };
}

inline nv::hybrid::FilePickerOptions make_pick_options(
    const std::string& initial_dir, bool allow_multiple = true, bool pick_directories = false) {
  nv::hybrid::FilePickerOptions opts{};
  opts.title = pick_directories ? "Choose Workspace Folder" : "Open Showcase Files";
  if (!initial_dir.empty()) opts.initialDir = initial_dir;
  if (!pick_directories) opts.filters = make_sample_filters();
  opts.allowMultiple = allow_multiple;
  opts.pickDirectories = pick_directories;
  return opts;
}

inline nv::hybrid::SaveFileOptions make_save_options(
    const std::string& initial_dir, const std::string& default_name = "nv_showcase_note.txt") {
  nv::hybrid::SaveFileOptions opts{};
  opts.title = "Save Showcase File";
  opts.defaultName = default_name;
  if (!initial_dir.empty()) opts.initialDir = initial_dir;
  opts.filters = {
      nv::hybrid::FileFilter{.name = "Text Files", .extensions = {"txt", "md"}},
      nv::hybrid::FileFilter{.name = "All Files", .extensions = {"*"}},
  };
  return opts;
}

inline std::string format_standard_paths(nv::hybrid::HybridFilesystemHost& host) {
  std::string out;
  for (size_t i = 0; i < kStandardPaths.size(); ++i) {
    const auto& entry = kStandardPaths[i];
    std::string resolved;
    try {
      resolved = host.standardPath(kSurface, entry.kind);
    } catch (const nv::host::DirectError& err) {
      resolved = "(error status=" + std::to_string(err.code()) + ")";
    }
    if (i > 0u) out.push_back('\n');
    out += std::string(entry.label) + ": " + resolved;
  }
  return out;
}

/// RAII temporary directory inside `temp_root` that always deletes itself on scope exit.
class ScopedTempWorkspace final {
 public:
  ScopedTempWorkspace(const std::filesystem::path& temp_root, const char* tag) {
    if (temp_root.empty()) {
      throw std::invalid_argument("ScopedTempWorkspace: temp_root must not be empty");
    }
    static std::atomic<uint64_t> seq{0u};
    const char* safe_tag = (tag != nullptr && tag[0] != '\0') ? tag : "ws";
#if defined(_WIN32)
    const auto pid = static_cast<uint64_t>(_getpid());
#else
    const auto pid = static_cast<uint64_t>(::getpid());
#endif
    std::random_device rd;
    std::mt19937_64 rng(
        (static_cast<uint64_t>(rd()) << 32u) ^ static_cast<uint64_t>(rd()) ^
        static_cast<uint64_t>(std::chrono::steady_clock::now().time_since_epoch().count()) ^
        (pid << 16u));

    for (int attempt = 0; attempt < 64; ++attempt) {
      const auto ticks = std::chrono::steady_clock::now().time_since_epoch().count();
      const uint64_t id = seq.fetch_add(1u, std::memory_order_relaxed);
      const uint64_t rnd = rng();
      std::filesystem::path candidate =
          temp_root / (std::string("nv_fs_showcase_") + safe_tag + "_" + std::to_string(pid) +
                       "_" + std::to_string(ticks) + "_" + std::to_string(rnd) + "_" +
                       std::to_string(id));
      std::error_code ec;
      if (std::filesystem::create_directory(candidate, ec)) {
        root_ = std::move(candidate);
        created_ = true;
        return;
      }
      if (ec && ec != std::errc::file_exists) {
        throw std::filesystem::filesystem_error(
            "ScopedTempWorkspace: create_directory failed", candidate, ec);
      }
    }
    throw std::runtime_error("ScopedTempWorkspace: failed to create unique temp directory");
  }

  ScopedTempWorkspace(const ScopedTempWorkspace&) = delete;
  ScopedTempWorkspace& operator=(const ScopedTempWorkspace&) = delete;

  ~ScopedTempWorkspace() {
    if (created_ && !root_.empty()) {
      std::error_code ec;
      std::filesystem::remove_all(root_, ec);
    }
  }

  [[nodiscard]] const std::filesystem::path& path() const noexcept { return root_; }

 private:
  std::filesystem::path root_;
  bool created_ = false;
};

/// Exercises write / stat / read / list / delete inside an isolated temp directory cleaned on exit.
inline bool run_sandbox_file_roundtrip(
    const std::filesystem::path& temp_root, const char* tag, std::string* detail) {
  try {
    ScopedTempWorkspace ws(temp_root, tag);
    const std::filesystem::path file = ws.path() / "sample_utf8.txt";
    const std::string payload = "NativeView Filesystem Showcase — UTF-8 round-trip\n";

    {
      std::ofstream out(file, std::ios::binary | std::ios::trunc);
      if (!out.is_open()) {
        if (detail != nullptr) *detail = "failed to open temp file for write";
        return false;
      }
      out.write(payload.data(), static_cast<std::streamsize>(payload.size()));
      out.flush();
      if (!out.good()) {
        if (detail != nullptr) *detail = "write stream failed";
        return false;
      }
    }

    if (!std::filesystem::exists(file) || std::filesystem::file_size(file) != payload.size()) {
      if (detail != nullptr) *detail = "written temp file missing or size mismatch";
      return false;
    }

    std::string read_back;
    {
      std::ifstream in(file, std::ios::binary);
      std::ostringstream ss;
      ss << in.rdbuf();
      read_back = ss.str();
    }
    if (read_back != payload) {
      if (detail != nullptr) *detail = "read-back content mismatch";
      return false;
    }

    size_t entries = 0u;
    for (const auto& entry : std::filesystem::directory_iterator(ws.path())) {
      if (entry.path().filename() == "sample_utf8.txt") ++entries;
    }
    if (entries != 1u) {
      if (detail != nullptr) *detail = "directory listing did not find written file";
      return false;
    }

    if (!std::filesystem::remove(file) || std::filesystem::exists(file)) {
      if (detail != nullptr) *detail = "failed to delete temp file";
      return false;
    }

    if (detail != nullptr) {
      *detail = "wrote/read/listed/deleted " + std::to_string(payload.size()) +
                " bytes in cleaned temp sandbox";
    }
    return true;
  } catch (const std::exception& ex) {
    if (detail != nullptr) *detail = ex.what();
    return false;
  } catch (...) {
    if (detail != nullptr) *detail = "unknown error";
    return false;
  }
}

/// Verifies shared C11/C++20 filter extension sanitization and wildcard helpers.
inline bool verify_extension_sanitization_probes(std::string* err = nullptr) {
  using nv::filesystem_cxx::format_qt_name_filters;
  using nv::filesystem_cxx::sanitize_extension;

  if (sanitize_extension(".png") != "png" || sanitize_extension("*.jpg") != "jpg" ||
      sanitize_extension("  txt  ") != "txt") {
    if (err != nullptr) *err = "valid extension normalization failed";
    return false;
  }
  if (nv_fs_c_is_wildcard_ext("*", 1u) != 1u || nv_fs_c_is_wildcard_ext("*.*", 3u) != 1u ||
      nv_fs_c_is_wildcard_ext("png", 3u) != 0u) {
    if (err != nullptr) *err = "wildcard extension classification failed";
    return false;
  }

  const std::string nul_ext("p\0ng", 4u);
  const std::vector<std::string> invalid_exts = {
      "",
      "...",
      "../png",
      "a/b",
      "a\\b",
      "png;exe",
      "a:b",
      "a*b",
      "a?b",
      "\x01png",
      nul_ext,
  };
  for (const auto& bad : invalid_exts) {
    if (!sanitize_extension(bad).empty()) {
      if (err != nullptr) *err = "invalid extension unexpectedly accepted";
      return false;
    }
  }

  const std::vector<nv::hybrid::FileFilter> mixed = {
      nv::hybrid::FileFilter{.name = "Mixed", .extensions = {".png", "../evil", "*.jpg"}},
      nv::hybrid::FileFilter{.name = "InvalidOnly", .extensions = {"", "a/b", "bad;ext"}},
      nv::hybrid::FileFilter{.name = "Any", .extensions = {"*.*"}},
  };
  const auto qt_filters = format_qt_name_filters(mixed);
  if (qt_filters.size() != 2u || qt_filters[0] != "Mixed (*.png *.jpg)" ||
      qt_filters[1] != "Any (*)") {
    if (err != nullptr) *err = "format_qt_name_filters did not drop invalid extensions";
    return false;
  }

  if (nv_fs_c_strip_trailing_slash_len("/tmp/a///", 9u) != 6u ||
      nv_fs_c_strip_trailing_slash_len("/", 1u) != 1u) {
    if (err != nullptr) *err = "strip_trailing_slash_len mismatch";
    return false;
  }
  return true;
}

/// Verifies generated C-ABI thunks and wire bridge reject invalid enum/codec/method inputs.
inline bool verify_wire_and_enum_probes(
    nv::hybrid::HybridFilesystemHost& host, std::string* err = nullptr) {
  if (nv::hybrid::is_valid_StandardPathKind(0u) || nv::hybrid::is_valid_StandardPathKind(99u)) {
    if (err != nullptr) *err = "invalid StandardPathKind accepted";
    return false;
  }
  if (!expect_status([] { (void)nv::hybrid::decode_StandardPathKind(99u); }, NV_MOD_CODEC,
                     "decode_StandardPathKind(99)")) {
    if (err != nullptr) *err = "decode_StandardPathKind(99) did not throw NV_MOD_CODEC";
    return false;
  }

  nv::hybrid::FilesystemHostRegistration reg(host);
  const NvModFilesystemHostOps* ops = reg.ops();

  // Invalid enum through Direct-FFI C thunk -> NV_MOD_INVALID_ARG.
  nv::host::BytesSinkCollector sink_collect;
  const int32_t bad_enum_rc = ops->standard_path(
      ops->host_ctx, kSurface, static_cast<NvHybridStandardPathKind>(99u),
      &nv::host::BytesSinkCollector::callback, &sink_collect);
  if (bad_enum_rc != NV_MOD_INVALID_ARG) {
    if (err != nullptr) *err = "thunk standard_path(99) did not return NV_MOD_INVALID_ARG";
    return false;
  }

  // Truncated options payload through Direct-FFI C thunks -> NV_MOD_INVALID_ARG.
  const auto noop_async = [](void*, uint64_t, int32_t, const uint8_t*, size_t) noexcept {};
  const uint8_t truncated[1] = {0x01u};
  if (ops->pick_files(ops->host_ctx, kSurface, 901u, truncated, sizeof(truncated), noop_async,
                      nullptr) != NV_MOD_INVALID_ARG) {
    if (err != nullptr) *err = "thunk pick_files(truncated) did not return NV_MOD_INVALID_ARG";
    return false;
  }
  if (ops->save_file(ops->host_ctx, kSurface, 902u, truncated, sizeof(truncated), noop_async,
                     nullptr) != NV_MOD_INVALID_ARG) {
    if (err != nullptr) *err = "thunk save_file(truncated) did not return NV_MOD_INVALID_ARG";
    return false;
  }

  // Wire bridge: valid STANDARD_PATH(Temp) succeeds, invalid enum/payload -> NV_MOD_CODEC,
  // unknown method -> NV_MOD_UNSUPPORTED.
  struct WireCap {
    bool done = false;
    int32_t status = -999;
    std::string value;
  } wire_cap{};
  const auto on_done = [](void* ctx, uint64_t, int32_t status, const uint8_t* ptr,
                          size_t len) noexcept {
    auto* c = static_cast<WireCap*>(ctx);
    if (c == nullptr) return;
    try {
      c->done = true;
      c->status = status;
      c->value.clear();
      if (ptr != nullptr && len > 0u) {
        c->value.assign(reinterpret_cast<const char*>(ptr), len);
      }
    } catch (...) {
      c->done = true;
      c->status = NV_MOD_INTERNAL_ERROR;
      c->value.clear();
    }
  };

  const uint8_t temp_kind = static_cast<uint8_t>(nv::hybrid::StandardPathKind::Temp);
  if (nv::hybrid::FilesystemHostRegistration::wire_to_direct_filesystem(
          ops, kSurface, 910u, NV_MOD_FILESYSTEM_METHOD_STANDARD_PATH, &temp_kind, 1u, on_done,
          &wire_cap) != NV_MOD_OK ||
      !wire_cap.done || wire_cap.status != NV_MOD_OK || wire_cap.value.empty()) {
    if (err != nullptr) *err = "wire STANDARD_PATH(Temp) failed";
    return false;
  }

  const uint8_t bad_kind = 99u;
  if (nv::hybrid::FilesystemHostRegistration::wire_to_direct_filesystem(
          ops, kSurface, 911u, NV_MOD_FILESYSTEM_METHOD_STANDARD_PATH, &bad_kind, 1u, on_done,
          &wire_cap) != NV_MOD_CODEC) {
    if (err != nullptr) *err = "wire STANDARD_PATH(99) did not return NV_MOD_CODEC";
    return false;
  }
  if (nv::hybrid::FilesystemHostRegistration::wire_to_direct_filesystem(
          ops, kSurface, 912u, NV_MOD_FILESYSTEM_METHOD_PICK_FILES, truncated, sizeof(truncated),
          on_done, &wire_cap) != NV_MOD_CODEC) {
    if (err != nullptr) *err = "wire PICK_FILES(truncated) did not return NV_MOD_CODEC";
    return false;
  }
  if (nv::hybrid::FilesystemHostRegistration::wire_to_direct_filesystem(
          ops, kSurface, 913u, 9999u, nullptr, 0u, on_done, &wire_cap) != NV_MOD_UNSUPPORTED) {
    if (err != nullptr) *err = "wire unknown method did not return NV_MOD_UNSUPPORTED";
    return false;
  }
  return true;
}

}  // namespace nv::filesystem::showcase
