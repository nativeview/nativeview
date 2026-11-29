#include "NveClipboardGtk.hpp"

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nve::clipboard_gtk {

namespace {

bool formats_have_text(GdkContentFormats* formats) noexcept {
  if (formats == nullptr) return false;
  return gdk_content_formats_contain_gtype(formats, G_TYPE_STRING) != FALSE ||
         gdk_content_formats_contain_mime_type(formats, "text/plain;charset=utf-8") != FALSE ||
         gdk_content_formats_contain_mime_type(formats, "text/plain") != FALSE;
}

}  // namespace

struct GtkClipboardHost::State {
  struct PendingRead {
    GCancellable* cancellable = nullptr;
    std::function<void(int32_t, std::optional<std::string>)> on_done;
    std::atomic<bool> completed{false};

    ~PendingRead() {
      if (cancellable != nullptr) g_object_unref(cancellable);
    }
  };

  std::mutex mu;
  std::unordered_map<uint64_t, std::shared_ptr<PendingRead>> pending;
};

namespace {

struct AsyncReadCtx {
  uint64_t request_id = 0u;
  std::shared_ptr<GtkClipboardHost::State> state;
  std::shared_ptr<GtkClipboardHost::State::PendingRead> entry;
};

void on_gdk_read_text_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<AsyncReadCtx> ctx(static_cast<AsyncReadCtx*>(user_data));
  {
    std::lock_guard<std::mutex> lock(ctx->state->mu);
    ctx->state->pending.erase(ctx->request_id);
  }

  GError* err = nullptr;
  char* text = gdk_clipboard_read_text_finish(GDK_CLIPBOARD(source), res, &err);

  if (ctx->entry->completed.exchange(true, std::memory_order_acq_rel)) {
    if (text != nullptr) g_free(text);
    if (err != nullptr) g_error_free(err);
    return;
  }

  auto cb = std::move(ctx->entry->on_done);
  if (!cb) {
    if (text != nullptr) g_free(text);
    if (err != nullptr) g_error_free(err);
    return;
  }

  if (err != nullptr) {
    const bool cancelled = g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    const bool no_text =
        g_error_matches(err, G_IO_ERROR, G_IO_ERROR_NOT_FOUND) != FALSE ||
        !formats_have_text(gdk_clipboard_get_formats(GDK_CLIPBOARD(source)));
    g_error_free(err);
    if (text != nullptr) g_free(text);
    if (cancelled) {
      cb(NVE_MOD_CANCELLED, std::nullopt);
    } else if (no_text) {
      cb(NVE_MOD_OK, std::nullopt);
    } else {
      cb(NVE_MOD_IO_ERROR, std::nullopt);
    }
    return;
  }

  if (text == nullptr) {
    cb(NVE_MOD_OK, std::nullopt);
    return;
  }

  std::string out(text);
  g_free(text);
  cb(NVE_MOD_OK, std::move(out));
}

}  // namespace

GtkClipboardHost::GtkClipboardHost(GdkDisplay* display)
    : display_(display), state_(std::make_shared<State>()) {
  if (display_ != nullptr) g_object_ref(display_);
}

GtkClipboardHost::~GtkClipboardHost() {
  std::vector<GCancellable*> to_cancel;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    to_cancel.reserve(state_->pending.size());
    for (auto& [id, entry] : state_->pending) {
      (void)id;
      if (entry->cancellable != nullptr) {
        g_object_ref(entry->cancellable);
        to_cancel.push_back(entry->cancellable);
      }
      entry->completed.store(true, std::memory_order_release);
    }
    state_->pending.clear();
  }
  for (GCancellable* c : to_cancel) {
    g_cancellable_cancel(c);
    g_object_unref(c);
  }
  if (display_ != nullptr) {
    g_object_unref(display_);
    display_ = nullptr;
  }
}

GdkClipboard* GtkClipboardHost::clipboard() const noexcept {
  GdkDisplay* d = display_ != nullptr ? display_ : gdk_display_get_default();
  return d != nullptr ? gdk_display_get_clipboard(d) : nullptr;
}

std::optional<std::string> GtkClipboardHost::readText(NveSurfaceToken /*surface*/) {
  GdkClipboard* cb = clipboard();
  if (cb == nullptr) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
  }

  if (gdk_clipboard_is_local(cb) != FALSE) {
    GdkContentProvider* provider = gdk_clipboard_get_content(cb);
    if (provider == nullptr) return std::nullopt;
    GValue value = G_VALUE_INIT;
    g_value_init(&value, G_TYPE_STRING);
    GError* err = nullptr;
    const gboolean ok = gdk_content_provider_get_value(provider, &value, &err);
    if (ok != FALSE) {
      const char* s = g_value_get_string(&value);
      std::optional<std::string> out = s != nullptr ? std::optional<std::string>(s) : std::nullopt;
      g_value_unset(&value);
      return out;
    }
    g_value_unset(&value);
    if (err != nullptr) g_error_free(err);
    if (!formats_have_text(gdk_clipboard_get_formats(cb))) return std::nullopt;
    throw nve::host::DirectError(
        NVE_MOD_UNSUPPORTED, "local GDK clipboard provider does not expose synchronous G_TYPE_STRING");
  }

  if (!formats_have_text(gdk_clipboard_get_formats(cb))) {
    return std::nullopt;
  }
  throw nve::host::DirectError(
      NVE_MOD_UNSUPPORTED,
      "remote GDK clipboard cannot be read synchronously; use read_text_async");
}

void GtkClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  GdkClipboard* cb = clipboard();
  if (cb == nullptr) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
  }
  if (text.find('\0') != std::string_view::npos) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "GTK4 clipboard text must not contain NUL bytes");
  }
  const std::string owned(text);
  gdk_clipboard_set_text(cb, owned.c_str());
}

bool GtkClipboardHost::hasText(NveSurfaceToken surface) {
  GdkClipboard* cb = clipboard();
  if (cb == nullptr) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
  }
  if (gdk_clipboard_is_local(cb) != FALSE) {
    GdkContentProvider* provider = gdk_clipboard_get_content(cb);
    if (provider == nullptr) return false;
    GValue value = G_VALUE_INIT;
    g_value_init(&value, G_TYPE_STRING);
    const gboolean ok = gdk_content_provider_get_value(provider, &value, nullptr);
    if (ok != FALSE) {
      const char* s = g_value_get_string(&value);
      const bool non_empty = s != nullptr && s[0] != '\0';
      g_value_unset(&value);
      return non_empty;
    }
    g_value_unset(&value);
    (void)surface;
  }
  return formats_have_text(gdk_clipboard_get_formats(cb));
}

void GtkClipboardHost::clear(NveSurfaceToken /*surface*/) {
  GdkClipboard* cb = clipboard();
  if (cb == nullptr) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
  }
#if defined(__APPLE__)
  // Upstream GTK 4.24.x macOS GDK backend (`_gdk_macos_clipboard_claim`) dereferences NULL when
  // `gdk_clipboard_set_content(cb, nullptr)` is called (see `docs/UPSTREAM.md`). An empty union
  // `GdkContentProvider` has zero formats/types so `hasText()` returns false, `readText()` returns
  // `nullopt`, and `readTextAsync()` resolves to `(OK, nullopt)` without crashing GDK-macOS.
  GdkContentProvider* empty = gdk_content_provider_new_union(nullptr, 0);
  if (empty != nullptr) {
    gdk_clipboard_set_content(cb, empty);
    g_object_unref(empty);
    return;
  }
#endif
  gdk_clipboard_set_content(cb, nullptr);
}

void GtkClipboardHost::readTextAsync(
    NveSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  GdkClipboard* cb = clipboard();
  if (cb == nullptr) {
    on_done(NVE_MOD_UNSUPPORTED, std::nullopt);
    return;
  }

  auto entry = std::make_shared<State::PendingRead>();
  entry->cancellable = g_cancellable_new();
  entry->on_done = std::move(on_done);
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->pending[request_id] = entry;
  }

  auto* ctx = new AsyncReadCtx{request_id, state_, entry};
  gdk_clipboard_read_text_async(cb, entry->cancellable, &on_gdk_read_text_ready, ctx);
}

void GtkClipboardHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  GCancellable* cancellable = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      cancellable = it->second->cancellable;
      if (cancellable != nullptr) g_object_ref(cancellable);
      state_->pending.erase(it);
    }
  }
  if (cancellable != nullptr) {
    g_cancellable_cancel(cancellable);
    g_object_unref(cancellable);
  }
}

}  // namespace nve::clipboard_gtk
