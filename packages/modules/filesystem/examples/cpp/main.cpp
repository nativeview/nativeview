#include <nv/filesystem/FilesystemHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

using nv::hybrid::AccessMode;
using nv::hybrid::FilePickerOptions;
using nv::hybrid::FilesystemCapabilities;
using nv::hybrid::FilesystemClient;
using nv::hybrid::FilesystemProvider;
using nv::hybrid::GrantState;
using nv::hybrid::SaveFileOptions;
using nv::hybrid::StandardPathKind;

class DemoFilesystemProvider final : public FilesystemProvider {
 public:
  FilesystemCapabilities capabilities(NvSurfaceToken) override {
    return FilesystemCapabilities{true, true, true, true, true, true, true, true};
  }
  std::string standardPath(NvSurfaceToken, StandardPathKind) override { return "/mem/documents"; }
  void pickFiles(NvSurfaceToken, uint64_t, const FilePickerOptions&,
                 std::function<void(int32_t, std::vector<std::string>)> on_done) override {
    on_done(NV_MOD_OK, {"/mem/documents/notes.txt"});
  }
  void saveFile(NvSurfaceToken, uint64_t, const SaveFileOptions& opts,
                std::function<void(int32_t, std::optional<std::string>)> on_done) override {
    on_done(NV_MOD_OK, "/mem/documents/" + opts.defaultName.value_or("export.txt"));
  }
  void readFile(NvSurfaceToken, uint64_t, std::string_view,
                std::function<void(int32_t, std::vector<uint8_t>)> on_done) override {
    on_done(NV_MOD_OK, {'o', 'k'});
  }
  void writeFile(NvSurfaceToken, uint64_t, std::string_view, std::span<const uint8_t>,
                 std::function<void(int32_t)> on_done) override {
    on_done(NV_MOD_OK);
  }
  void deleteFile(NvSurfaceToken, uint64_t, std::string_view,
                  std::function<void(int32_t)> on_done) override {
    on_done(NV_MOD_OK);
  }
  void persistGrant(NvSurfaceToken, uint64_t, std::string_view uri, AccessMode,
                    std::function<void(int32_t, std::string)> on_done) override {
    on_done(NV_MOD_OK, std::string(uri));
  }
  void resolveGrant(NvSurfaceToken, uint64_t, std::string_view token,
                    std::function<void(int32_t, std::string)> on_done) override {
    on_done(NV_MOD_OK, std::string(token));
  }
  void checkGrant(NvSurfaceToken, uint64_t, std::string_view, AccessMode,
                  std::function<void(int32_t, GrantState)> on_done) override {
    on_done(NV_MOD_OK, GrantState::Granted);
  }
  void requestGrant(NvSurfaceToken, uint64_t, std::string_view, AccessMode,
                    std::function<void(int32_t, GrantState)> on_done) override {
    on_done(NV_MOD_OK, GrantState::Granted);
  }
  void releaseGrant(NvSurfaceToken, uint64_t, std::string_view,
                    std::function<void(int32_t)> on_done) override {
    on_done(NV_MOD_OK);
  }
};

std::string run_quickstart() {
  // #region quickstart
  FilesystemClient fs;
  auto docs = fs.standard_path(StandardPathKind::Documents);
  // #endregion quickstart
  assert(docs.has_value());
  return *docs;
}

}  // namespace

int main() {
  auto provider = std::make_shared<DemoFilesystemProvider>();
  FilesystemClient::register_provider(provider);
  const auto docs = run_quickstart();
  assert(docs == "/mem/documents");
  nv::host::ServiceRegistry::unregister_provider(FilesystemClient::kServiceId);
  std::cout << "C++ FilesystemClient example passed: " << docs << "\n";
  return 0;
}
