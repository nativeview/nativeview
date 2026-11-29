#include "NveFilesystemGtk.hpp"

#include <nve/filesystem/filesystem_helpers.hpp>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nve::filesystem_gtk {

struct GtkFilesystemHost::State {
  std::mutex mu;
  std::unordered_map<uint64_t, GCancellable*> pending;

  ~State() {
    for (auto& [id, c] : pending) {
      (void)id;
      if (c != nullptr) g_object_unref(c);
    }
    pending.clear();
  }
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

void apply_filters(GtkFileDialog* dialog, const std::vector<nve::hybrid::FileFilter>& filters) {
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
      const std::string ext = nve::filesystem_cxx::sanitize_extension(raw_ext);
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

void untrack_request(const std::shared_ptr<GtkFilesystemHost::State>& state, uint64_t request_id) {
  GCancellable* old = nullptr;
  {
    std::lock_guard<std::mutex> lock(state->mu);
    const auto it = state->pending.find(request_id);
    if (it != state->pending.end()) {
      old = it->second;
      state->pending.erase(it);
    }
  }
  if (old != nullptr) g_object_unref(old);
}

struct PickCtx {
  uint64_t request_id = 0u;
  bool allow_multiple = false;
  bool pick_directories = false;
  std::shared_ptr<GtkFilesystemHost::State> state;
  std::function<void(int32_t, std::vector<std::string>)> on_done;
};

void on_pick_dialog_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<PickCtx> ctx(static_cast<PickCtx*>(user_data));
  untrack_request(ctx->state, ctx->request_id);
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

  if (err != nullptr) {
    const bool cancelled = g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    const bool dismissed = g_error_matches(err, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_DISMISSED) != FALSE;
    g_error_free(err);
    if (cancelled) {
      ctx->on_done(NVE_MOD_CANCELLED, {});
    } else if (dismissed) {
      ctx->on_done(NVE_MOD_OK, {});
    } else {
      ctx->on_done(NVE_MOD_IO_ERROR, {});
    }
    return;
  }
  ctx->on_done(NVE_MOD_OK, std::move(paths));
}

struct SaveCtx {
  uint64_t request_id = 0u;
  std::shared_ptr<GtkFilesystemHost::State> state;
  std::function<void(int32_t, std::optional<std::string>)> on_done;
};

void on_save_dialog_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<SaveCtx> ctx(static_cast<SaveCtx*>(user_data));
  untrack_request(ctx->state, ctx->request_id);
  GError* err = nullptr;
  GFile* f = gtk_file_dialog_save_finish(GTK_FILE_DIALOG(source), res, &err);
  if (err != nullptr) {
    const bool cancelled = g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    const bool dismissed = g_error_matches(err, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_DISMISSED) != FALSE;
    g_error_free(err);
    if (f != nullptr) g_object_unref(f);
    if (cancelled) {
      ctx->on_done(NVE_MOD_CANCELLED, std::nullopt);
    } else if (dismissed) {
      ctx->on_done(NVE_MOD_OK, std::nullopt);
    } else {
      ctx->on_done(NVE_MOD_IO_ERROR, std::nullopt);
    }
    return;
  }
  if (f == nullptr) {
    ctx->on_done(NVE_MOD_OK, std::nullopt);
    return;
  }
  std::string p = gfile_to_utf8(f);
  g_object_unref(f);
  ctx->on_done(NVE_MOD_OK, p.empty() ? std::nullopt : std::optional<std::string>(std::move(p)));
}

#endif  // GTK_CHECK_VERSION(4, 10, 0)

}  // namespace

GtkFilesystemHost::GtkFilesystemHost(GtkWindow* parent) : state_(std::make_shared<State>()) {
  g_weak_ref_init(&parent_ref_, parent);
}

GtkFilesystemHost::~GtkFilesystemHost() {
  std::vector<GCancellable*> to_cancel;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    to_cancel.reserve(state_->pending.size());
    for (auto& [id, c] : state_->pending) {
      (void)id;
      if (c != nullptr) to_cancel.push_back(c);
    }
    state_->pending.clear();
  }
  for (GCancellable* c : to_cancel) {
    g_cancellable_cancel(c);
    g_object_unref(c);
  }
  g_weak_ref_clear(&parent_ref_);
}

void GtkFilesystemHost::set_parent_window(GtkWindow* parent) noexcept {
  g_weak_ref_set(&parent_ref_, parent);
}

GtkWindow* GtkFilesystemHost::ref_parent_window() noexcept {
  gpointer obj = g_weak_ref_get(&parent_ref_);
  if (obj == nullptr) return nullptr;
  if (!GTK_IS_WINDOW(obj)) {
    g_object_unref(obj);
    return nullptr;
  }
  return GTK_WINDOW(obj);
}

std::string GtkFilesystemHost::standardPath(
    NveSurfaceToken /*surface*/, nve::hybrid::StandardPathKind kind) {
  const char* raw = nullptr;
  std::string fallback;
  switch (kind) {
    case nve::hybrid::StandardPathKind::Data: raw = g_get_user_data_dir(); break;
    case nve::hybrid::StandardPathKind::Cache: raw = g_get_user_cache_dir(); break;
    case nve::hybrid::StandardPathKind::Config: raw = g_get_user_config_dir(); break;
    case nve::hybrid::StandardPathKind::Temp: raw = g_get_tmp_dir(); break;
    case nve::hybrid::StandardPathKind::Documents:
      raw = g_get_user_special_dir(G_USER_DIRECTORY_DOCUMENTS);
      if (raw == nullptr || raw[0] == '\0') {
        if (const char* home = g_get_home_dir(); home != nullptr && home[0] != '\0') {
          fallback = std::string(home) + "/Documents";
          raw = fallback.c_str();
        }
      }
      break;
    case nve::hybrid::StandardPathKind::Downloads:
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
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "GLib standard path unavailable");
  }
  return std::string(raw);
}

void GtkFilesystemHost::pickFiles(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::FilePickerOptions& opts,
    std::function<void(int32_t, std::vector<std::string>)> on_done) {
#if GTK_CHECK_VERSION(4, 10, 0)
  GtkFileDialog* dialog = gtk_file_dialog_new();
  gtk_file_dialog_set_modal(dialog, TRUE);
  if (opts.title.has_value() && !opts.title->empty()) {
    gtk_file_dialog_set_title(dialog, opts.title->c_str());
  }
  apply_initial_dir(dialog, opts.initialDir);
  if (!opts.pickDirectories) apply_filters(dialog, opts.filters);

  GCancellable* cancellable = g_cancellable_new();
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->pending[request_id] = cancellable;  // owns initial ref
  }

  GtkWindow* parent = ref_parent_window();
  auto* ctx = new PickCtx{
      .request_id = request_id,
      .allow_multiple = opts.allowMultiple,
      .pick_directories = opts.pickDirectories,
      .state = state_,
      .on_done = std::move(on_done),
  };

  if (opts.pickDirectories && opts.allowMultiple) {
    gtk_file_dialog_select_multiple_folders(dialog, parent, cancellable, &on_pick_dialog_ready, ctx);
  } else if (opts.pickDirectories) {
    gtk_file_dialog_select_folder(dialog, parent, cancellable, &on_pick_dialog_ready, ctx);
  } else if (opts.allowMultiple) {
    gtk_file_dialog_open_multiple(dialog, parent, cancellable, &on_pick_dialog_ready, ctx);
  } else {
    gtk_file_dialog_open(dialog, parent, cancellable, &on_pick_dialog_ready, ctx);
  }

  if (parent != nullptr) g_object_unref(parent);
  g_object_unref(dialog);
#else
  (void)request_id;
  (void)opts;
  on_done(NVE_MOD_UNSUPPORTED, {});
#endif
}

void GtkFilesystemHost::saveFile(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    const nve::hybrid::SaveFileOptions& opts,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
#if GTK_CHECK_VERSION(4, 10, 0)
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

  GCancellable* cancellable = g_cancellable_new();
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->pending[request_id] = cancellable;
  }

  GtkWindow* parent = ref_parent_window();
  auto* ctx = new SaveCtx{
      .request_id = request_id,
      .state = state_,
      .on_done = std::move(on_done),
  };
  gtk_file_dialog_save(dialog, parent, cancellable, &on_save_dialog_ready, ctx);

  if (parent != nullptr) g_object_unref(parent);
  g_object_unref(dialog);
#else
  (void)request_id;
  (void)opts;
  on_done(NVE_MOD_UNSUPPORTED, std::nullopt);
#endif
}

void GtkFilesystemHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  GCancellable* cancellable = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      cancellable = it->second;
      state_->pending.erase(it);
    }
  }
  if (cancellable != nullptr) {
    g_cancellable_cancel(cancellable);
    g_object_unref(cancellable);
  }
}

}  // namespace nve::filesystem_gtk
