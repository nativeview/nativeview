#include <nv/fonts/provider.hpp>
#if defined(_WIN32)
#include <windows.h>
#include <dwrite_3.h>
#include <wrl/client.h>
#include <map>
#include <mutex>
#include <set>
#include <vector>

namespace nv::fonts {
using Microsoft::WRL::ComPtr;
namespace {
std::wstring utf8_to_wide(std::string_view s) {
  if (s.empty()) return {};
  const int len = MultiByteToWideChar(CP_UTF8, 0, s.data(), int(s.size()), nullptr, 0);
  std::wstring out(size_t(std::max(0, len)), L'\0');
  if (len > 0) MultiByteToWideChar(CP_UTF8, 0, s.data(), int(s.size()), out.data(), len);
  return out;
}

std::string wide_to_utf8(std::wstring_view w) {
  if (w.empty()) return {};
  const int len = WideCharToMultiByte(CP_UTF8, 0, w.data(), int(w.size()), nullptr, 0, nullptr, nullptr);
  std::string out(size_t(std::max(0, len)), '\0');
  if (len > 0) WideCharToMultiByte(CP_UTF8, 0, w.data(), int(w.size()), out.data(), len, nullptr, nullptr);
  return out;
}

class WindowsFontsHost final : public hybrid::FontsProvider {
  struct Entry {
    hybrid::RegisteredFont info;
    std::shared_ptr<std::vector<uint8_t>> owned_bytes;
    HANDLE mem_handle = nullptr;
    std::wstring file_path;
    ComPtr<IDWriteFontFile> dw_file;
    void release_resources() {
      dw_file.Reset();
      if (mem_handle) { RemoveFontMemResourceEx(mem_handle); mem_handle = nullptr; }
      if (!file_path.empty()) { RemoveFontResourceExW(file_path.c_str(), FR_PRIVATE, nullptr); file_path.clear(); }
      owned_bytes.reset();
    }
  };
  std::mutex mu_;
  uint32_t next_handle_ = 1;
  std::map<uint32_t, Entry> entries_;
  ComPtr<IDWriteFactory5> dw_factory_;
  ComPtr<IDWriteInMemoryFontFileLoader> dw_loader_;

  void ensure_dwrite_locked() {
    if (dw_factory_) return;
    ComPtr<IDWriteFactory> base;
    if (SUCCEEDED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory), reinterpret_cast<IUnknown**>(base.GetAddressOf())))) {
      if (SUCCEEDED(base.As(&dw_factory_)) && SUCCEEDED(dw_factory_->CreateInMemoryFontFileLoader(&dw_loader_))) {
        dw_factory_->RegisterFontFileLoader(dw_loader_.Get());
      }
    }
  }

 public:
  ~WindowsFontsHost() override {
    std::lock_guard lk(mu_);
    for (auto& [_, e] : entries_) e.release_resources();
    entries_.clear();
    if (dw_factory_ && dw_loader_) dw_factory_->UnregisterFontFileLoader(dw_loader_.Get());
  }

  hybrid::FontCapabilities capabilities(NvSurfaceToken) override { return {true, true, true, true}; }

  void registerBytes(NvSurfaceToken, uint64_t, std::string_view family, nv::host::ByteView data,
                     std::function<void(int32_t, hybrid::RegisteredFont)> done) override {
    if (!has_valid_font_magic({data.data(), data.size()})) { done(NV_MOD_CODEC, {}); return; }
    // Copy into an owned heap buffer whose address stays stable until RemoveFontMemResourceEx.
    auto owned = std::make_shared<std::vector<uint8_t>>(data.data(), data.data() + data.size());
    DWORD installed = 0;
    HANDLE hmem = AddFontMemResourceEx(owned->data(), DWORD(owned->size()), nullptr, &installed);
    if (!hmem || installed == 0) {
      if (hmem) RemoveFontMemResourceEx(hmem);
      done(NV_MOD_CODEC, {}); return;
    }
    std::lock_guard lk(mu_);
    ensure_dwrite_locked();
    ComPtr<IDWriteFontFile> dw_file;
    if (dw_factory_ && dw_loader_) {
      dw_loader_->CreateInMemoryFontFileReference(dw_factory_.Get(), owned->data(), UINT32(owned->size()), nullptr, &dw_file);
    }
    const uint32_t id = next_handle_++;
    hybrid::RegisteredFont info{id, family.empty() ? "RegisteredFont" : std::string(family), 400, hybrid::FontStyle::Normal, false};
    entries_[id] = Entry{info, std::move(owned), hmem, {}, dw_file};
    done(NV_MOD_OK, std::move(info));
  }

  void registerFile(NvSurfaceToken, uint64_t, std::string_view family, std::string_view path,
                    std::function<void(int32_t, hybrid::RegisteredFont)> done) override {
    if (path.empty()) { done(NV_MOD_INVALID_ARG, {}); return; }
    const std::wstring wpath = utf8_to_wide(path);
    if (GetFileAttributesW(wpath.c_str()) == INVALID_FILE_ATTRIBUTES) { done(NV_MOD_NOT_FOUND, {}); return; }
    if (AddFontResourceExW(wpath.c_str(), FR_PRIVATE, nullptr) <= 0) { done(NV_MOD_CODEC, {}); return; }
    std::lock_guard lk(mu_);
    ensure_dwrite_locked();
    ComPtr<IDWriteFontFile> dw_file;
    if (dw_factory_) dw_factory_->CreateFontFileReference(wpath.c_str(), nullptr, &dw_file);
    const uint32_t id = next_handle_++;
    hybrid::RegisteredFont info{id, family.empty() ? std::string(path) : std::string(family), 400, hybrid::FontStyle::Normal, false};
    entries_[id] = Entry{info, {}, nullptr, wpath, dw_file};
    done(NV_MOD_OK, std::move(info));
  }

  void unregister(NvSurfaceToken, uint32_t handle) override {
    std::lock_guard lk(mu_);
    auto it = entries_.find(handle);
    if (it == entries_.end()) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "font handle not found");
    it->second.release_resources();
    entries_.erase(it);
  }

  std::vector<hybrid::RegisteredFont> listRegistered(NvSurfaceToken) override {
    std::lock_guard lk(mu_);
    std::vector<hybrid::RegisteredFont> out;
    out.reserve(entries_.size());
    for (const auto& [_, e] : entries_) out.push_back(e.info);
    return out;
  }

  std::vector<std::string> listSystemFamilies(NvSurfaceToken) override {
    std::set<std::string> uniq;
    ComPtr<IDWriteFactory> factory;
    ComPtr<IDWriteFontCollection> coll;
    if (SUCCEEDED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory), reinterpret_cast<IUnknown**>(factory.GetAddressOf()))) &&
        SUCCEEDED(factory->GetSystemFontCollection(&coll))) {
      const UINT32 count = coll->GetFontFamilyCount();
      for (UINT32 i = 0; i < count; ++i) {
        ComPtr<IDWriteFontFamily> fam;
        ComPtr<IDWriteLocalizedStrings> names;
        if (FAILED(coll->GetFontFamily(i, &fam)) || FAILED(fam->GetFamilyNames(&names))) continue;
        UINT32 idx = 0; BOOL exists = FALSE;
        if (FAILED(names->FindLocaleName(L"en-us", &idx, &exists)) || !exists) idx = 0;
        UINT32 len = 0;
        if (SUCCEEDED(names->GetStringLength(idx, &len)) && len > 0) {
          std::wstring buf(len + 1, L'\0');
          if (SUCCEEDED(names->GetString(idx, buf.data(), len + 1))) {
            buf.resize(len);
            uniq.insert(wide_to_utf8(buf));
          }
        }
      }
    }
    return {uniq.begin(), uniq.end()};
  }
};
}  // namespace

std::unique_ptr<hybrid::FontsProvider> make_windows_host(NvDirectEventSink) {
  return std::make_unique<WindowsFontsHost>();
}
}  // namespace nv::fonts
#endif
