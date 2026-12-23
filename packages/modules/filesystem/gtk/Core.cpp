#include <nv/filesystem/gtk/host.hpp>

#include <nv/filesystem/helpers.hpp>
#include <nv/os_modules/ui_dispatch_gtk.hpp>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::filesystem_gtk {

struct GtkFilesystemHost::State {
  struct PendingDialog {
    GCancellable* cancellable = nullptr;
    std::atomic<bool> cancelled{false};
    std::atomic<bool> completed{false};

    ~PendingDialog() {
      if (cancellable != nullptr) g_object_unref(cancellable);
    }
  };

  explicit State(GtkWindow* parent) { g_weak_ref_init(&parent_ref, parent); }

  ~State() { g_weak_ref_clear(&parent_ref); }

  [[nodiscard]] GtkWindow* ref_parent_window() noexcept {
    gpointer obj = g_weak_ref_get(&parent_ref);
    if (obj == nullptr) return nullptr;
    if (!GTK_IS_WINDOW(obj)) {
      g_object_unref(obj);
      return nullptr;
    }
    return GTK_WINDOW(obj);
  }

  GWeakRef parent_ref{};
  std::mutex mu;
  std::unordered_map<uint64_t, std::shared_ptr<PendingDialog>> pending;
};

namespace {

#if GTK_CHECK_VERSION(4, 10, 0)

std::string gfile_to_utf8(GFile* file) {
  if (file == nullptr) return {};
  if (char* path = g_file_get_path(file); path != nullptr) {
    std::string out(path);
    g_free(path);
    return out;
  }
  if (char* uri = g_file_get_uri(file); uri != nullptr) {
    std::string out(uri);
    g_free(uri);
    return out;
  }
  return {};
}

void apply_filters(GtkFileDialog* dialog, const std::vector<nv::hybrid::FileFilter>& filters) {
  if (filters.empty()) return;
  GListStore* store = g_list_store_new(GTK_TYPE_FILE_FILTER);
  GtkFileFilter* first = nullptr;
  for (const auto& f : filters) {
    GtkFileFilter* gf = gtk_file_filter_new();
    if (!f.name.empty()) gtk_file_filter_set_name(gf, f.name.c_str());
    bool added_any = false;
    for (const auto& raw_ext : f.extensions) {
      if (raw_ext == "*" || raw_ext == "*.*") {
        gtk_file_filter_add_pattern(gf, "*");
        added_any = true;
        continue;
      }
      const std::string ext = nv::filesystem_cxx::sanitize_extension(raw_ext);
      if (ext.empty()) continue;
      gtk_file_filter_add_suffix(gf, ext.c_str());
      added_any = true;
    }
    if (added_any) {
      if (first == nullptr) first = gf;
      g_list_store_append(store, gf);
    }
    g_object_unref(gf);
  }
  if (g_list_model_get_n_items(G_LIST_MODEL(store)) > 0u) {
    gtk_file_dialog_set_filters(dialog, G_LIST_MODEL(store));
    if (first != nullptr) gtk_file_dialog_set_default_filter(dialog, first);
  }
  g_object_unref(store);
}

void apply_initial_dir(GtkFileDialog* dialog, const std::optional<std::string>& initial_dir) {
  if (!initial_dir.has_value() || initial_dir->empty()) return;
  GFile* folder = g_file_new_for_path(initial_dir->c_str());
  if (folder != nullptr) {
    gtk_file_dialog_set_initial_folder(dialog, folder);
    g_object_unref(folder);
  }
}

bool is_dialog_cancelled_error(
    const GError* err, const GtkFilesystemHost::State::PendingDialog& entry) noexcept {
  if (entry.cancelled.load(std::memory_order_acquire)) return true;
  if (err == nullptr) return false;
  return g_error_matches(err, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_CANCELLED) != FALSE ||
         g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
}

struct PickCtx {
  uint64_t request_id = 0u;
  bool allow_multiple = false;
  bool pick_directories = false;
  std::shared_ptr<GtkFilesystemHost::State> state;
  std::shared_ptr<GtkFilesystemHost::State::PendingDialog> entry;
  std::function<void(int32_t, std::vector<std::string>)> on_done;
};

void on_pick_dialog_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<PickCtx> ctx(static_cast<PickCtx*>(user_data));
  nv::filesystem_cxx::untrack_pending(ctx->state, ctx->request_id, ctx->entry);
  auto* dialog = GTK_FILE_DIALOG(source);
  GError* err = nullptr;
  std::vector<std::string> paths;

  if (ctx->allow_multiple) {
    GListModel* model = ctx->pick_directories
                            ? gtk_file_dialog_select_multiple_folders_finish(dialog, res, &err)
                            : gtk_file_dialog_open_multiple_finish(dialog, res, &err);
    if (model != nullptr) {
      const guint n = g_list_model_get_n_items(model);
      paths.reserve(n);
      for (guint i = 0u; i < n; ++i) {
        GFile* f = G_FILE(g_list_model_get_item(model, i));
        if (f != nullptr) {
          std::string p = gfile_to_utf8(f);
          if (!p.empty()) paths.push_back(std::move(p));
          g_object_unref(f);
        }
      }
      g_object_unref(model);
    }
  } else {
    GFile* f = ctx->pick_directories ? gtk_file_dialog_select_folder_finish(dialog, res, &err)
                                     : gtk_file_dialog_open_finish(dialog, res, &err);
    if (f != nullptr) {
      std::string p = gfile_to_utf8(f);
      if (!p.empty()) paths.push_back(std::move(p));
      g_object_unref(f);
    }
  }

  if (ctx->entry->completed.exchange(true, std::memory_order_acq_rel)) {
    if (err != nullptr) g_error_free(err);
    return;
  }

  if (err != nullptr) {
    const bool cancelled = is_dialog_cancelled_error(err, *ctx->entry);
    const bool dismissed = g_error_matches(err, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_DISMISSED) != FALSE;
    g_error_free(err);
    if (cancelled) {
      ctx->on_done(NV_MOD_CANCELLED, {});
    } else if (dismissed) {
      ctx->on_done(NV_MOD_OK, {});
    } else {
      ctx->on_done(NV_MOD_IO_ERROR, {});
    }
    return;
  }
  ctx->on_done(NV_MOD_OK, std::move(paths));
}

struct SaveCtx {
  uint64_t request_id = 0u;
  std::shared_ptr<GtkFilesystemHost::State> state;
  std::shared_ptr<GtkFilesystemHost::State::PendingDialog> entry;
  std::function<void(int32_t, std::optional<std::string>)> on_done;
};

void on_save_dialog_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<SaveCtx> ctx(static_cast<SaveCtx*>(user_data));
  nv::filesystem_cxx::untrack_pending(ctx->state, ctx->request_id, ctx->entry);
  GError* err = nullptr;
  GFile* f = gtk_file_dialog_save_finish(GTK_FILE_DIALOG(source), res, &err);

  if (ctx->entry->completed.exchange(true, std::memory_order_acq_rel)) {
    if (f != nullptr) g_object_unref(f);
    if (err != nullptr) g_error_free(err);
    return;
  }

  if (err != nullptr) {
    const bool cancelled = is_dialog_cancelled_error(err, *ctx->entry);
    const bool dismissed = g_error_matches(err, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_DISMISSED) != FALSE;
    g_error_free(err);
    if (f != nullptr) g_object_unref(f);
    if (cancelled) {
      ctx->on_done(NV_MOD_CANCELLED, std::nullopt);
    } else if (dismissed) {
      ctx->on_done(NV_MOD_OK, std::nullopt);
    } else {
      ctx->on_done(NV_MOD_IO_ERROR, std::nullopt);
    }
    return;
  }
  if (f == nullptr) {
    ctx->on_done(NV_MOD_OK, std::nullopt);
    return;
  }
  std::string p = gfile_to_utf8(f);
  g_object_unref(f);
  ctx->on_done(NV_MOD_OK, p.empty() ? std::nullopt : std::optional<std::string>(std::move(p)));
}

#endif  // GTK_CHECK_VERSION(4, 10, 0)

}  // namespace

GtkFilesystemHost::GtkFilesystemHost(
    GtkWindow* parent, std::shared_ptr<nv::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nv::os_modules::UiDispatchGate>()),
      state_(std::make_shared<State>(parent)) {}

void GtkFilesystemHost::set_dispatch_gate(
    std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

GtkFilesystemHost::~GtkFilesystemHost() {
  std::vector<std::shared_ptr<State::PendingDialog>> active;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    active.reserve(state_->pending.size());
    for (auto& [id, entry] : state_->pending) {
      (void)id;
      entry->cancelled.store(true, std::memory_order_release);
      entry->completed.store(true, std::memory_order_release);
      active.push_back(std::move(entry));
    }
    state_->pending.clear();
  }
  for (const auto& entry : active) {
    nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, entry->cancellable);
  }
}

void GtkFilesystemHost::set_parent_window(GtkWindow* parent) noexcept {
  g_weak_ref_set(&state_->parent_ref, parent);
}

nv::hybrid::FilesystemCapabilities GtkFilesystemHost::capabilities(NvSurfaceToken /*surface*/) {
#if GTK_CHECK_VERSION(4, 10, 0)
  return nv::filesystem_cxx::make_desktop_capabilities(true, true, true);
#else
  return nv::filesystem_cxx::make_desktop_capabilities(false, false, false);
#endif
}

std::string GtkFilesystemHost::standardPath(
    NvSurfaceToken /*surface*/, nv::hybrid::StandardPathKind kind) {
  const char* raw = nullptr;
  std::string fallback;
  switch (kind) {
    case nv::hybrid::StandardPathKind::Data: raw = g_get_user_data_dir(); break;
    case nv::hybrid::StandardPathKind::Cache: raw = g_get_user_cache_dir(); break;
    case nv::hybrid::StandardPathKind::Config: raw = g_get_user_config_dir(); break;
    case nv::hybrid::StandardPathKind::Temp: raw = g_get_tmp_dir(); break;
    case nv::hybrid::StandardPathKind::Documents:
      raw = g_get_user_special_dir(G_USER_DIRECTORY_DOCUMENTS);
      if (raw == nullptr || raw[0] == '\0') {
        if (const char* home = g_get_home_dir(); home != nullptr && home[0] != '\0') {
          fallback = std::string(home) + "/Documents";
          raw = fallback.c_str();
        }
      }
      break;
    case nv::hybrid::StandardPathKind::Downloads:
      raw = g_get_user_special_dir(G_USER_DIRECTORY_DOWNLOAD);
      if (raw == nullptr || raw[0] == '\0') {
        if (const char* home = g_get_home_dir(); home != nullptr && home[0] != '\0') {
          fallback = std::string(home) + "/Downloads";
          raw = fallback.c_str();
        }
      }
      break;
  }
  if (raw == nullptr || raw[0] == '\0') {
    throw nv::host::DirectError(NV_MOD_IO_ERROR, "GLib standard path unavailable");
  }
  return std::string(raw);
}

void GtkFilesystemHost::pickFiles(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
#if GTK_CHECK_VERSION(4, 10, 0)
  auto entry = std::make_shared<State::PendingDialog>();
  entry->cancellable = g_cancellable_new();
  std::shared_ptr<State::PendingDialog> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      displaced = std::move(it->second);
      it->second = entry;
    } else {
      state_->pending.emplace(request_id, entry);
    }
  }
  if (displaced != nullptr) {
    displaced->cancelled.store(true, std::memory_order_release);
    nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, displaced->cancellable);
  }

  auto shared_cb =
      std::make_shared<std::function<void(int32_t, std::vector<std::string>)>>(std::move(on_done));
  const auto state = state_;
  auto abort_fn = [state, entry, request_id, shared_cb]() {
    nv::filesystem_cxx::untrack_pending(state, request_id, entry);
    if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
      (*shared_cb)(NV_MOD_CANCELLED, {});
    }
  };

  nv::os_modules::post_to_gtk_main(
      gate_,
      [state, entry, request_id, opts, shared_cb]() mutable {
        if (entry->completed.load(std::memory_order_acquire)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          nv::filesystem_cxx::untrack_pending(state, request_id, entry);
          if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
            (*shared_cb)(NV_MOD_CANCELLED, {});
          }
          return;
        }
        GtkFileDialog* dialog = gtk_file_dialog_new();
        gtk_file_dialog_set_modal(dialog, TRUE);
        if (opts.title.has_value() && !opts.title->empty()) {
          gtk_file_dialog_set_title(dialog, opts.title->c_str());
        }
        apply_initial_dir(dialog, opts.initialDir);
        if (!opts.pickDirectories) apply_filters(dialog, opts.filters);

        GtkWindow* parent = state->ref_parent_window();
        auto* ctx = new PickCtx{
            .request_id = request_id,
            .allow_multiple = opts.allowMultiple,
            .pick_directories = opts.pickDirectories,
            .state = state,
            .entry = entry,
            .on_done = std::move(*shared_cb),
        };
        // `entry` stays pinned locally across the GTK call so `entry->cancellable` cannot be freed
        // even if `cancel()` runs concurrently on another thread.
        if (opts.pickDirectories && opts.allowMultiple) {
          gtk_file_dialog_select_multiple_folders(
              dialog, parent, entry->cancellable, &on_pick_dialog_ready, ctx);
        } else if (opts.pickDirectories) {
          gtk_file_dialog_select_folder(
              dialog, parent, entry->cancellable, &on_pick_dialog_ready, ctx);
        } else if (opts.allowMultiple) {
          gtk_file_dialog_open_multiple(
              dialog, parent, entry->cancellable, &on_pick_dialog_ready, ctx);
        } else {
          gtk_file_dialog_open(dialog, parent, entry->cancellable, &on_pick_dialog_ready, ctx);
        }
        if (parent != nullptr) g_object_unref(parent);
        g_object_unref(dialog);
      },
      std::move(abort_fn));
#else
  (void)request_id;
  (void)opts;
  on_done(NV_MOD_UNSUPPORTED, {});
#endif
}

void GtkFilesystemHost::saveFile(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
#if GTK_CHECK_VERSION(4, 10, 0)
  auto entry = std::make_shared<State::PendingDialog>();
  entry->cancellable = g_cancellable_new();
  std::shared_ptr<State::PendingDialog> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      displaced = std::move(it->second);
      it->second = entry;
    } else {
      state_->pending.emplace(request_id, entry);
    }
  }
  if (displaced != nullptr) {
    displaced->cancelled.store(true, std::memory_order_release);
    nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, displaced->cancellable);
  }

  auto shared_cb =
      std::make_shared<std::function<void(int32_t, std::optional<std::string>)>>(std::move(on_done));
  const auto state = state_;
  auto abort_fn = [state, entry, request_id, shared_cb]() {
    nv::filesystem_cxx::untrack_pending(state, request_id, entry);
    if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
      (*shared_cb)(NV_MOD_CANCELLED, std::nullopt);
    }
  };

  nv::os_modules::post_to_gtk_main(
      gate_,
      [state, entry, request_id, opts, shared_cb]() mutable {
        if (entry->completed.load(std::memory_order_acquire)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          nv::filesystem_cxx::untrack_pending(state, request_id, entry);
          if (!entry->completed.exchange(true, std::memory_order_acq_rel) && *shared_cb) {
            (*shared_cb)(NV_MOD_CANCELLED, std::nullopt);
          }
          return;
        }
        GtkFileDialog* dialog = gtk_file_dialog_new();
        gtk_file_dialog_set_modal(dialog, TRUE);
        if (opts.title.has_value() && !opts.title->empty()) {
          gtk_file_dialog_set_title(dialog, opts.title->c_str());
        }
        if (opts.defaultName.has_value() && !opts.defaultName->empty()) {
          gtk_file_dialog_set_initial_name(dialog, opts.defaultName->c_str());
        }
        apply_initial_dir(dialog, opts.initialDir);
        apply_filters(dialog, opts.filters);

        GtkWindow* parent = state->ref_parent_window();
        auto* ctx = new SaveCtx{
            .request_id = request_id,
            .state = state,
            .entry = entry,
            .on_done = std::move(*shared_cb),
        };
        gtk_file_dialog_save(dialog, parent, entry->cancellable, &on_save_dialog_ready, ctx);
        if (parent != nullptr) g_object_unref(parent);
        g_object_unref(dialog);
      },
      std::move(abort_fn));
#else
  (void)request_id;
  (void)opts;
  on_done(NV_MOD_UNSUPPORTED, std::nullopt);
#endif
}

void GtkFilesystemHost::readFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t, std::vector<uint8_t>)> on_done) {
  nv::filesystem_cxx::dispatch_local_read_file(uri, on_done);
}

void GtkFilesystemHost::writeFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::span<const uint8_t> data,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_write_file(uri, data, on_done);
}

void GtkFilesystemHost::deleteFile(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_delete_file(uri, on_done);
}

void GtkFilesystemHost::persistGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_persist_grant(uri, mode, on_done);
}

void GtkFilesystemHost::resolveGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t, std::string)> on_done) {
  nv::filesystem_cxx::dispatch_local_resolve_grant(token, on_done);
}

void GtkFilesystemHost::checkGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void GtkFilesystemHost::requestGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view uri,
    nv::hybrid::AccessMode mode,
    std::function<void(int32_t, nv::hybrid::GrantState)> on_done) {
  nv::filesystem_cxx::dispatch_local_check_grant(uri, mode, on_done);
}

void GtkFilesystemHost::releaseGrant(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    std::string_view token,
    std::function<void(int32_t)> on_done) {
  nv::filesystem_cxx::dispatch_local_release_grant(token, on_done);
}

void GtkFilesystemHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  std::shared_ptr<State::PendingDialog> entry;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      entry = std::move(it->second);
      state_->pending.erase(it);
    }
  }
  if (entry != nullptr) {
    entry->cancelled.store(true, std::memory_order_release);
    nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, entry->cancellable);
  }
}

namespace {
struct FilesystemGtkAutoRegister {
  FilesystemGtkAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::FilesystemProvider>(
        nv::hybrid::FilesystemClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::FilesystemProvider> {
          return std::make_shared<GtkFilesystemHost>();
        });
  }
};
const FilesystemGtkAutoRegister g_filesystem_gtk_autoregister{};
}  // namespace

}  // namespace nv::filesystem_gtk

extern "C" void nv_filesystem_gtk_autoregister_anchor() noexcept {}
