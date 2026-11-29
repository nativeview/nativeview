#include "NveFilesystemWin.hpp"

#include <nve/filesystem/filesystem_helpers.hpp>
#include <nve/host/utf16.hpp>

#include <cwchar>
#include <mutex>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#include <shlobj.h>
#include <shobjidl.h>
#endif

namespace nve::filesystem_win {

struct WinFilesystemHost::State {
  struct PendingRequest {
    std::atomic<bool> cancelled{false};
    std::atomic<void*> dialog_hwnd{nullptr};
    std::thread worker;
  };

  std::mutex mu;
  bool closing = false;
  std::unordered_map<uint64_t, std::shared_ptr<PendingRequest>> pending;
  std::vector<std::thread> finished_workers;
};

namespace {

void reap_finished_workers(WinFilesystemHost::State& st) {
  std::vector<std::thread> to_join;
  {
    std::lock_guard<std::mutex> lock(st.mu);
    to_join.swap(st.finished_workers);
  }
  for (std::thread& t : to_join) {
    if (t.joinable()) t.join();
  }
}

}  // namespace

WinFilesystemHost::WinFilesystemHost(void* owner_hwnd)
    : owner_hwnd_(owner_hwnd), state_(std::make_shared<State>()) {}

WinFilesystemHost::~WinFilesystemHost() {
  std::vector<std::shared_ptr<State::PendingRequest>> active;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->closing = true;
    active.reserve(state_->pending.size());
    for (auto& [id, req] : state_->pending) {
      (void)id;
      active.push_back(req);
    }
    state_->pending.clear();
  }
  for (const auto& req : active) {
    req->cancelled.store(true, std::memory_order_release);
#if defined(_WIN32)
    if (HWND dlg = static_cast<HWND>(req->dialog_hwnd.load(std::memory_order_acquire));
        dlg != nullptr) {
      ::PostMessageW(dlg, WM_CLOSE, 0, 0);
    }
#endif
  }
  for (const auto& req : active) {
    if (req->worker.joinable()) req->worker.join();
  }
  reap_finished_workers(*state_);
}

#if defined(_WIN32)

namespace {

template <typename T>
class ComPtr final {
 public:
  ComPtr() = default;
  explicit ComPtr(T* ptr) noexcept : ptr_(ptr) {}
  ~ComPtr() noexcept { reset(); }
  ComPtr(const ComPtr&) = delete;
  ComPtr& operator=(const ComPtr&) = delete;
  ComPtr(ComPtr&& o) noexcept : ptr_(std::exchange(o.ptr_, nullptr)) {}
  ComPtr& operator=(ComPtr&& o) noexcept {
    if (this != &o) {
      reset();
      ptr_ = std::exchange(o.ptr_, nullptr);
    }
    return *this;
  }
  void reset() noexcept {
    if (ptr_ != nullptr) {
      ptr_->Release();
      ptr_ = nullptr;
    }
  }
  [[nodiscard]] T* get() const noexcept { return ptr_; }
  [[nodiscard]] T** put() noexcept {
    reset();
    return &ptr_;
  }
  T* operator->() const noexcept { return ptr_; }
  explicit operator bool() const noexcept { return ptr_ != nullptr; }

 private:
  T* ptr_ = nullptr;
};

struct CoTaskMemGuard final {
  PWSTR ptr = nullptr;
  ~CoTaskMemGuard() noexcept {
    if (ptr != nullptr) ::CoTaskMemFree(ptr);
  }
  CoTaskMemGuard() = default;
  CoTaskMemGuard(const CoTaskMemGuard&) = delete;
  CoTaskMemGuard& operator=(const CoTaskMemGuard&) = delete;
};

struct ComStaGuard final {
  bool active = false;
  ComStaGuard() noexcept {
    const HRESULT hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    active = SUCCEEDED(hr);
  }
  ~ComStaGuard() noexcept {
    if (active) ::CoUninitialize();
  }
  ComStaGuard(const ComStaGuard&) = delete;
  ComStaGuard& operator=(const ComStaGuard&) = delete;
};

std::wstring utf8_to_wstring(std::string_view utf8) {
  const std::u16string u16 = nve::host::utf8_to_utf16_lossy(utf8);
  return std::wstring(reinterpret_cast<const wchar_t*>(u16.data()), u16.size());
}

std::string pwstr_to_utf8(PCWSTR raw) {
  if (raw == nullptr) return {};
  const size_t len = std::wcslen(raw);
  const auto opt = nve::host::utf16_to_utf8(
      std::u16string_view(reinterpret_cast<const char16_t*>(raw), len));
  return opt.value_or(std::string{});
}

/// Lightweight COM `IFileDialogEvents` listener capturing the live dialog HWND so `cancel()`
/// can close the modal dialog immediately from another thread via `PostMessageW(WM_CLOSE)`.
class DialogCancelListener final : public IFileDialogEvents {
 public:
  explicit DialogCancelListener(std::shared_ptr<WinFilesystemHost::State::PendingRequest> req)
      : req_(std::move(req)) {}

  IFACEMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
    if (ppv == nullptr) return E_POINTER;
    if (riid == IID_IUnknown || riid == IID_IFileDialogEvents) {
      *ppv = static_cast<IFileDialogEvents*>(this);
      AddRef();
      return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
  }
  IFACEMETHODIMP_(ULONG) AddRef() override { return static_cast<ULONG>(++ref_count_); }
  IFACEMETHODIMP_(ULONG) Release() override {
    const ULONG c = static_cast<ULONG>(--ref_count_);
    if (c == 0u) delete this;
    return c;
  }

  IFACEMETHODIMP OnFileOk(IFileDialog*) override { return S_OK; }
  IFACEMETHODIMP OnFolderChanging(IFileDialog*, IShellItem*) override { return S_OK; }
  IFACEMETHODIMP OnFolderChange(IFileDialog* dlg) override {
    capture_hwnd(dlg);
    return S_OK;
  }
  IFACEMETHODIMP OnSelectionChange(IFileDialog* dlg) override {
    capture_hwnd(dlg);
    return S_OK;
  }
  IFACEMETHODIMP OnShareViolation(
      IFileDialog*, IShellItem*, FDE_SHAREVIOLATION_RESPONSE*) override {
    return E_NOTIMPL;
  }
  IFACEMETHODIMP OnTypeChange(IFileDialog* dlg) override {
    capture_hwnd(dlg);
    return S_OK;
  }
  IFACEMETHODIMP OnOverwrite(IFileDialog*, IShellItem*, FDE_OVERWRITE_RESPONSE*) override {
    return E_NOTIMPL;
  }

 private:
  void capture_hwnd(IFileDialog* dlg) {
    if (dlg == nullptr) return;
    ComPtr<IOleWindow> win;
    if (SUCCEEDED(dlg->QueryInterface(IID_PPV_ARGS(win.put()))) && win) {
      HWND hwnd = nullptr;
      if (SUCCEEDED(win->GetWindow(&hwnd)) && hwnd != nullptr) {
        req_->dialog_hwnd.store(hwnd, std::memory_order_release);
        if (req_->cancelled.load(std::memory_order_acquire)) {
          ::PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
      }
    }
  }

  std::atomic<ULONG> ref_count_{1u};
  std::shared_ptr<WinFilesystemHost::State::PendingRequest> req_;
};

void apply_common_dialog_options(
    IFileDialog* dlg,
    const std::optional<std::string>& title,
    const std::optional<std::string>& initial_dir,
    const std::vector<nve::hybrid::FileFilter>& filters,
    bool apply_filters) {
  if (title.has_value() && !title->empty()) {
    const std::wstring wtitle = utf8_to_wstring(*title);
    (void)dlg->SetTitle(wtitle.c_str());
  }
  if (initial_dir.has_value() && !initial_dir->empty()) {
    const std::wstring wdir = utf8_to_wstring(*initial_dir);
    ComPtr<IShellItem> folder;
    if (SUCCEEDED(::SHCreateItemFromParsingName(wdir.c_str(), nullptr, IID_PPV_ARGS(folder.put()))) &&
        folder) {
      (void)dlg->SetFolder(folder.get());
    }
  }
  if (apply_filters && !filters.empty()) {
    const auto entries = nve::filesystem_cxx::build_win32_filter_entries(filters);
    if (!entries.empty()) {
      std::vector<COMDLG_FILTERSPEC> specs;
      specs.reserve(entries.size());
      for (const auto& e : entries) {
        specs.push_back(COMDLG_FILTERSPEC{
            reinterpret_cast<LPCWSTR>(e.name.c_str()),
            reinterpret_cast<LPCWSTR>(e.pattern.c_str()),
        });
      }
      (void)dlg->SetFileTypes(static_cast<UINT>(specs.size()), specs.data());
    }
  }
}

void archive_worker(const std::shared_ptr<WinFilesystemHost::State>& state, uint64_t request_id) {
  std::lock_guard<std::mutex> lock(state->mu);
  const auto it = state->pending.find(request_id);
  if (it != state->pending.end()) {
    if (it->second->worker.joinable()) {
      state->finished_workers.push_back(std::move(it->second->worker));
    }
    state->pending.erase(it);
  }
}

}  // namespace

std::string WinFilesystemHost::standardPath(
    NveSurfaceToken /*surface*/, nve::hybrid::StandardPathKind kind) {
  if (kind == nve::hybrid::StandardPathKind::Temp) {
    wchar_t buf[MAX_PATH + 2u]{};
    const DWORD n = ::GetTempPathW(static_cast<DWORD>(MAX_PATH + 2u), buf);
    if (n == 0u || n > MAX_PATH + 1u) {
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 GetTempPathW failed");
    }
    return pwstr_to_utf8(buf);
  }

  KNOWNFOLDERID folder_id = FOLDERID_RoamingAppData;
  switch (kind) {
    case nve::hybrid::StandardPathKind::Data:
    case nve::hybrid::StandardPathKind::Config: folder_id = FOLDERID_RoamingAppData; break;
    case nve::hybrid::StandardPathKind::Cache: folder_id = FOLDERID_LocalAppData; break;
    case nve::hybrid::StandardPathKind::Documents: folder_id = FOLDERID_Documents; break;
    case nve::hybrid::StandardPathKind::Downloads: folder_id = FOLDERID_Downloads; break;
    case nve::hybrid::StandardPathKind::Temp: break;
  }
  CoTaskMemGuard path_guard;
  const HRESULT hr = ::SHGetKnownFolderPath(folder_id, 0u, nullptr, &path_guard.ptr);
  if (FAILED(hr) || path_guard.ptr == nullptr) {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "Win32 SHGetKnownFolderPath failed");
  }
  return pwstr_to_utf8(path_guard.ptr);
}

void WinFilesystemHost::pickFiles(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  reap_finished_workers(*state_);
  auto req = std::make_shared<State::PendingRequest>();
  const HWND owner = static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire));
  const auto state = state_;
  int32_t reject_status = 0;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->closing) {
      reject_status = NVE_MOD_CANCELLED;
    } else if (state_->pending.find(request_id) != state_->pending.end()) {
      reject_status = NVE_MOD_INVALID_ARG;
    } else {
      // Insert before spawning and construct `req->worker` strictly while holding `state_->mu` so
      // neither `archive_worker` nor `~WinFilesystemHost` can observe an uninitialized `std::thread`,
      // and OOM on map insert never leaves an orphaned joinable thread.
      try {
        auto [it, inserted] = state_->pending.emplace(request_id, req);
        (void)inserted;
        try {
          req->worker = std::thread([state, req, request_id, owner, opts, cb = on_done]() mutable {
          if (req->cancelled.load(std::memory_order_acquire)) {
            archive_worker(state, request_id);
            cb(NVE_MOD_CANCELLED, {});
            return;
          }
          ComStaGuard sta;
          if (!sta.active) {
            archive_worker(state, request_id);
            cb(NVE_MOD_IO_ERROR, {});
            return;
          }
          ComPtr<IFileOpenDialog> dlg;
          if (FAILED(::CoCreateInstance(CLSID_FileOpenDialog, nullptr, CLSCTX_INPROC_SERVER,
                                        IID_PPV_ARGS(dlg.put()))) ||
              !dlg) {
            archive_worker(state, request_id);
            cb(NVE_MOD_IO_ERROR, {});
            return;
          }

          FILEOPENDIALOGOPTIONS flags = 0u;
          (void)dlg->GetOptions(&flags);
          flags |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
          if (opts.pickDirectories) flags |= FOS_PICKFOLDERS;
          if (opts.allowMultiple) flags |= FOS_ALLOWMULTISELECT;
          (void)dlg->SetOptions(flags);
          apply_common_dialog_options(
              dlg.get(), opts.title, opts.initialDir, opts.filters, !opts.pickDirectories);

          ComPtr<DialogCancelListener> listener(new DialogCancelListener(req));
          DWORD cookie = 0u;
          const bool advised = SUCCEEDED(dlg->Advise(listener.get(), &cookie));
          if (req->cancelled.load(std::memory_order_acquire)) {
            if (advised) (void)dlg->Unadvise(cookie);
            archive_worker(state, request_id);
            cb(NVE_MOD_CANCELLED, {});
            return;
          }
          const HRESULT hr = dlg->Show(owner);
          if (advised) (void)dlg->Unadvise(cookie);
          req->dialog_hwnd.store(nullptr, std::memory_order_release);

          std::vector<std::string> results;
          int32_t status = NVE_MOD_OK;
          if (req->cancelled.load(std::memory_order_acquire)) {
            status = NVE_MOD_CANCELLED;
          } else if (hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) {
            status = NVE_MOD_OK;
          } else if (FAILED(hr)) {
            status = NVE_MOD_IO_ERROR;
          } else {
            ComPtr<IShellItemArray> items;
            if (SUCCEEDED(dlg->GetResults(items.put())) && items) {
              DWORD count = 0u;
              (void)items->GetCount(&count);
              results.reserve(count);
              for (DWORD i = 0u; i < count; ++i) {
                ComPtr<IShellItem> item;
                if (SUCCEEDED(items->GetItemAt(i, item.put())) && item) {
                  CoTaskMemGuard p;
                  if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &p.ptr)) &&
                      p.ptr != nullptr) {
                    std::string utf8 = pwstr_to_utf8(p.ptr);
                    if (!utf8.empty()) results.push_back(std::move(utf8));
                  }
                }
              }
            }
          }
          archive_worker(state, request_id);
          cb(status, std::move(results));
        });
        } catch (...) {
          state_->pending.erase(it);
          throw;
        }
      } catch (...) {
        reject_status = NVE_MOD_IO_ERROR;
      }
    }
  }
  if (reject_status != 0) {
    on_done(reject_status, {});
  }
}

void WinFilesystemHost::saveFile(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  reap_finished_workers(*state_);
  auto req = std::make_shared<State::PendingRequest>();
  const HWND owner = static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire));
  const auto state = state_;
  int32_t reject_status = 0;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->closing) {
      reject_status = NVE_MOD_CANCELLED;
    } else if (state_->pending.find(request_id) != state_->pending.end()) {
      reject_status = NVE_MOD_INVALID_ARG;
    } else {
      try {
        auto [it, inserted] = state_->pending.emplace(request_id, req);
        (void)inserted;
        try {
          req->worker = std::thread([state, req, request_id, owner, opts, cb = on_done]() mutable {
            if (req->cancelled.load(std::memory_order_acquire)) {
              archive_worker(state, request_id);
              cb(NVE_MOD_CANCELLED, std::nullopt);
              return;
            }
          ComStaGuard sta;
          if (!sta.active) {
            archive_worker(state, request_id);
            cb(NVE_MOD_IO_ERROR, std::nullopt);
            return;
          }
          ComPtr<IFileSaveDialog> dlg;
          if (FAILED(::CoCreateInstance(CLSID_FileSaveDialog, nullptr, CLSCTX_INPROC_SERVER,
                                        IID_PPV_ARGS(dlg.put()))) ||
              !dlg) {
            archive_worker(state, request_id);
            cb(NVE_MOD_IO_ERROR, std::nullopt);
            return;
          }

          FILEOPENDIALOGOPTIONS flags = 0u;
          (void)dlg->GetOptions(&flags);
          flags |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_OVERWRITEPROMPT;
          (void)dlg->SetOptions(flags);
          apply_common_dialog_options(dlg.get(), opts.title, opts.initialDir, opts.filters, true);
          if (opts.defaultName.has_value() && !opts.defaultName->empty()) {
            const std::wstring wname = utf8_to_wstring(*opts.defaultName);
            (void)dlg->SetFileName(wname.c_str());
          }

          ComPtr<DialogCancelListener> listener(new DialogCancelListener(req));
          DWORD cookie = 0u;
          const bool advised = SUCCEEDED(dlg->Advise(listener.get(), &cookie));
          if (req->cancelled.load(std::memory_order_acquire)) {
            if (advised) (void)dlg->Unadvise(cookie);
            archive_worker(state, request_id);
            cb(NVE_MOD_CANCELLED, std::nullopt);
            return;
          }
          const HRESULT hr = dlg->Show(owner);
          if (advised) (void)dlg->Unadvise(cookie);
          req->dialog_hwnd.store(nullptr, std::memory_order_release);

          std::optional<std::string> out;
          int32_t status = NVE_MOD_OK;
          if (req->cancelled.load(std::memory_order_acquire)) {
            status = NVE_MOD_CANCELLED;
          } else if (hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) {
            status = NVE_MOD_OK;
          } else if (FAILED(hr)) {
            status = NVE_MOD_IO_ERROR;
          } else {
            ComPtr<IShellItem> item;
            if (SUCCEEDED(dlg->GetResult(item.put())) && item) {
              CoTaskMemGuard p;
              if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &p.ptr)) && p.ptr != nullptr) {
                std::string utf8 = pwstr_to_utf8(p.ptr);
                if (!utf8.empty()) out = std::move(utf8);
              }
            }
          }
          archive_worker(state, request_id);
          cb(status, std::move(out));
        });
        } catch (...) {
          state_->pending.erase(it);
          throw;
        }
      } catch (...) {
        reject_status = NVE_MOD_IO_ERROR;
      }
    }
  }
  if (reject_status != 0) {
    on_done(reject_status, std::nullopt);
  }
}

void WinFilesystemHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  std::shared_ptr<State::PendingRequest> req;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) req = it->second;
  }
  if (req != nullptr) {
    req->cancelled.store(true, std::memory_order_release);
    if (HWND dlg = static_cast<HWND>(req->dialog_hwnd.load(std::memory_order_acquire));
        dlg != nullptr) {
      ::PostMessageW(dlg, WM_CLOSE, 0, 0);
    }
  }
}

#else

std::string WinFilesystemHost::standardPath(
    NveSurfaceToken /*surface*/, nve::hybrid::StandardPathKind /*kind*/) {
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 SHGetKnownFolderPath requires Windows");
}

void WinFilesystemHost::pickFiles(
    NveSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nve::hybrid::FilePickerOptions& /*opts*/,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
  on_done(NVE_MOD_UNSUPPORTED, {});
}

void WinFilesystemHost::saveFile(
    NveSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nve::hybrid::SaveFileOptions& /*opts*/,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  on_done(NVE_MOD_UNSUPPORTED, std::nullopt);
}

void WinFilesystemHost::cancel(NveSurfaceToken /*surface*/, uint64_t /*request_id*/) {}

#endif

}  // namespace nve::filesystem_win
