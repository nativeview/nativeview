// Internal GTK4 GDK clipboard state and async GInputStream helpers for `Core.cpp`.
#pragma once

#include <nv/clipboard/gtk/host.hpp>

#include <nv/clipboard/host_helpers.hpp>
#include <nv/os_modules/ui_dispatch_gtk.hpp>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::clipboard_gtk {

struct GtkClipboardHost::State {
  struct PendingOp {
    GCancellable* cancellable = nullptr;
    std::function<void(int32_t, std::optional<std::string>)> on_read_done;
    std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_bytes_done;
    std::function<void(int32_t)> on_write_done;
    std::atomic<bool> cancelled{false};
    std::atomic<bool> completed{false};

    ~PendingOp() {
      if (cancellable != nullptr) g_object_unref(cancellable);
    }

    void complete_cancelled() {
      if (!completed.exchange(true, std::memory_order_acq_rel)) {
        if (auto cb = std::move(on_read_done)) cb(NV_MOD_CANCELLED, std::nullopt);
        if (auto cb = std::move(on_bytes_done)) cb(NV_MOD_CANCELLED, std::nullopt);
        if (auto cb = std::move(on_write_done)) cb(NV_MOD_CANCELLED);
      }
    }
  };

  std::mutex mu;
  std::unordered_map<uint64_t, std::shared_ptr<PendingOp>> pending;
  nv::clipboard_detail::CancelTombstones tombstones;
  GWeakRef local_provider_ref;
  std::optional<nv::hybrid::RichClipboardPayload> local_rich;
  std::optional<std::vector<uint8_t>> local_png;
  std::optional<std::vector<std::string>> local_files;

  State() { g_weak_ref_init(&local_provider_ref, nullptr); }
  ~State() { g_weak_ref_clear(&local_provider_ref); }

  void track_local_provider_unlocked(GdkClipboard* cb) noexcept {
    g_weak_ref_set(&local_provider_ref, cb != nullptr ? gdk_clipboard_get_content(cb) : nullptr);
  }

  bool owns_local_content(GdkClipboard* cb) noexcept {
    if (cb == nullptr || gdk_clipboard_is_local(cb) == FALSE) return false;
    GdkContentProvider* cur = gdk_clipboard_get_content(cb);
    if (cur == nullptr) return false;
    gpointer ours = g_weak_ref_get(&local_provider_ref);
    const bool match = (ours != nullptr && ours == cur);
    if (ours != nullptr) g_object_unref(ours);
    return match;
  }

  void clear_local_unlocked() noexcept {
    g_weak_ref_set(&local_provider_ref, nullptr);
    local_rich = std::nullopt;
    local_png = std::nullopt;
    local_files = std::nullopt;
  }

  void erase_if_match(uint64_t request_id, const std::shared_ptr<PendingOp>& entry) {
    nv::clipboard_detail::erase_pending_if_match(mu, pending, request_id, entry);
  }
};

namespace detail {

inline bool formats_have_text(GdkContentFormats* formats) noexcept {
  if (formats == nullptr) return false;
  return gdk_content_formats_contain_gtype(formats, G_TYPE_STRING) != FALSE ||
         gdk_content_formats_contain_mime_type(formats, "text/plain;charset=utf-8") != FALSE ||
         gdk_content_formats_contain_mime_type(formats, "text/plain") != FALSE;
}

inline bool formats_have_format(
    GdkContentFormats* formats, nv::hybrid::ClipboardFormat fmt) noexcept {
  if (formats == nullptr) return false;
  switch (fmt) {
    case nv::hybrid::ClipboardFormat::PlainText:
      return formats_have_text(formats);
    case nv::hybrid::ClipboardFormat::Html:
      return gdk_content_formats_contain_mime_type(formats, "text/html") != FALSE ||
             gdk_content_formats_contain_mime_type(formats, "text/html;charset=utf-8") != FALSE;
    case nv::hybrid::ClipboardFormat::Rtf:
      return gdk_content_formats_contain_mime_type(formats, "text/rtf") != FALSE ||
             gdk_content_formats_contain_mime_type(formats, "application/rtf") != FALSE;
    case nv::hybrid::ClipboardFormat::ImagePng:
      return gdk_content_formats_contain_mime_type(formats, "image/png") != FALSE;
    case nv::hybrid::ClipboardFormat::FileList:
      return gdk_content_formats_contain_mime_type(formats, "text/uri-list") != FALSE;
  }
  return false;
}

inline void validate_rich_no_nul(const nv::hybrid::RichClipboardPayload& payload) {
  nv::clipboard_detail::validate_rich_payload_no_nul(
      payload, "GTK4 rich clipboard payload must have at least one representation",
      "GTK4 clipboard text must not contain NUL bytes");
}

template <class WriteFn>
inline void run_sync_gtk_write_async(const std::shared_ptr<GtkClipboardHost::State>& state,
                                     uint64_t request_id, WriteFn&& write_fn,
                                     const std::function<void(int32_t)>& on_done) {
  {
    std::lock_guard<std::mutex> lock(state->mu);
    if (state->tombstones.consume_unlocked(request_id)) {
      if (on_done) on_done(NV_MOD_CANCELLED);
      return;
    }
  }
  try {
    write_fn();
    if (on_done) on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    if (on_done) on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR);
  }
}

inline void set_gdk_rich_content(
    GdkClipboard* cb, const nv::hybrid::RichClipboardPayload& payload) {
  std::vector<GdkContentProvider*> providers;
  providers.reserve(4u);
  if (payload.plainText.has_value()) {
    GValue val = G_VALUE_INIT;
    g_value_init(&val, G_TYPE_STRING);
    g_value_set_string(&val, payload.plainText->c_str());
    providers.push_back(gdk_content_provider_new_for_value(&val));
    g_value_unset(&val);
  }
  if (payload.html.has_value()) {
    GBytes* bytes = g_bytes_new(payload.html->data(), payload.html->size());
    providers.push_back(gdk_content_provider_new_for_bytes("text/html", bytes));
    g_bytes_unref(bytes);
  }
  if (payload.rtf.has_value()) {
    GBytes* bytes = g_bytes_new(payload.rtf->data(), payload.rtf->size());
    providers.push_back(gdk_content_provider_new_for_bytes("text/rtf", bytes));
    g_bytes_unref(bytes);
  }
  if (providers.size() == 1u) {
    gdk_clipboard_set_content(cb, providers[0]);
    g_object_unref(providers[0]);
  } else if (!providers.empty()) {
    // `gdk_content_provider_new_union` takes ownership of each element in the array.
    GdkContentProvider* uni = gdk_content_provider_new_union(providers.data(), providers.size());
    gdk_clipboard_set_content(cb, uni);
    g_object_unref(uni);
  }
}

inline bool register_pending_op(
    const std::shared_ptr<GtkClipboardHost::State>& state,
    const std::shared_ptr<nv::os_modules::UiDispatchGate>& gate,
    uint64_t request_id,
    const std::shared_ptr<GtkClipboardHost::State::PendingOp>& entry) {
  std::shared_ptr<GtkClipboardHost::State::PendingOp> displaced;
  {
    std::lock_guard<std::mutex> lock(state->mu);
    if (state->tombstones.consume_unlocked(request_id)) {
      entry->complete_cancelled();
      return false;
    }
    auto it = state->pending.find(request_id);
    if (it != state->pending.end()) {
      displaced = std::move(it->second);
      it->second = entry;
    } else {
      state->pending.emplace(request_id, entry);
    }
  }
  if (displaced != nullptr) {
    displaced->cancelled.store(true, std::memory_order_release);
    if (displaced->cancellable != nullptr) {
      nv::os_modules::cancel_g_cancellable_on_gtk_main(gate, displaced->cancellable);
    }
    displaced->complete_cancelled();
  }
  return true;
}

struct AsyncBytesCtx {
  uint64_t request_id = 0u;
  size_t max_bytes = 0u;
  nv::hybrid::ClipboardFormat format = nv::hybrid::ClipboardFormat::ImagePng;
  std::shared_ptr<GtkClipboardHost::State> state;
  std::shared_ptr<GtkClipboardHost::State::PendingOp> entry;
  GInputStream* stream = nullptr;
  std::vector<uint8_t> buf;
  ~AsyncBytesCtx() {
    if (stream != nullptr) g_object_unref(stream);
  }
};

inline void finish_async_bytes(
    std::unique_ptr<AsyncBytesCtx> ctx, int32_t status, std::optional<std::vector<uint8_t>> data) {
  ctx->state->erase_if_match(ctx->request_id, ctx->entry);
  if (ctx->entry->completed.exchange(true, std::memory_order_acq_rel)) return;
  if (auto cb = std::move(ctx->entry->on_bytes_done)) cb(status, std::move(data));
}

inline void on_gdk_stream_chunk(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<AsyncBytesCtx> ctx(static_cast<AsyncBytesCtx*>(user_data));
  GError* err = nullptr;
  GBytes* chunk = g_input_stream_read_bytes_finish(G_INPUT_STREAM(source), res, &err);
  if (err != nullptr) {
    const bool cancelled = ctx->entry->cancelled.load(std::memory_order_acquire) ||
                           g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    g_error_free(err);
    if (chunk != nullptr) g_bytes_unref(chunk);
    finish_async_bytes(std::move(ctx), cancelled ? NV_MOD_CANCELLED : NV_MOD_IO_ERROR, std::nullopt);
    return;
  }
  gsize n = 0u;
  const auto* ptr = chunk != nullptr ? static_cast<const uint8_t*>(g_bytes_get_data(chunk, &n)) : nullptr;
  if (n == 0u || ptr == nullptr) {
    if (chunk != nullptr) g_bytes_unref(chunk);
    auto out = std::move(ctx->buf);
    finish_async_bytes(std::move(ctx), NV_MOD_OK, out.empty() ? std::nullopt : std::optional(std::move(out)));
    return;
  }
  if (ctx->buf.size() + n > ctx->max_bytes) {
    g_bytes_unref(chunk);
    finish_async_bytes(std::move(ctx), NV_MOD_CODEC, std::nullopt);
    return;
  }
  ctx->buf.insert(ctx->buf.end(), ptr, ptr + n);
  g_bytes_unref(chunk);
  auto* raw = ctx.release();
  g_input_stream_read_bytes_async(
      raw->stream, 65536u, G_PRIORITY_DEFAULT, raw->entry->cancellable, &on_gdk_stream_chunk, raw);
}

inline void on_gdk_read_mime_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<AsyncBytesCtx> ctx(static_cast<AsyncBytesCtx*>(user_data));
  GError* err = nullptr;
  const char* out_mime = nullptr;
  GInputStream* stream = gdk_clipboard_read_finish(GDK_CLIPBOARD(source), res, &out_mime, &err);
  if (err != nullptr) {
    const bool cancelled = ctx->entry->cancelled.load(std::memory_order_acquire) ||
                           g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    const bool absent = g_error_matches(err, G_IO_ERROR, G_IO_ERROR_NOT_FOUND) != FALSE ||
                        !formats_have_format(gdk_clipboard_get_formats(GDK_CLIPBOARD(source)), ctx->format);
    g_error_free(err);
    if (stream != nullptr) g_object_unref(stream);
    finish_async_bytes(
        std::move(ctx), cancelled ? NV_MOD_CANCELLED : (absent ? NV_MOD_OK : NV_MOD_IO_ERROR), std::nullopt);
    return;
  }
  if (stream == nullptr) {
    finish_async_bytes(std::move(ctx), NV_MOD_OK, std::nullopt);
    return;
  }
  ctx->stream = stream;
  auto* raw = ctx.release();
  g_input_stream_read_bytes_async(
      raw->stream, 65536u, G_PRIORITY_DEFAULT, raw->entry->cancellable, &on_gdk_stream_chunk, raw);
}

inline void dispatch_mime_read_async(
    const std::shared_ptr<GtkClipboardHost::State>& state,
    const std::shared_ptr<nv::os_modules::UiDispatchGate>& gate,
    GdkDisplay* display,
    uint64_t request_id,
    nv::hybrid::ClipboardFormat format,
    const char* const* mimes,
    size_t max_bytes,
    std::function<std::optional<std::vector<uint8_t>>(GtkClipboardHost::State&)> local_reader,
    std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_bytes_done) {
  auto entry = std::make_shared<GtkClipboardHost::State::PendingOp>();
  entry->cancellable = g_cancellable_new();
  entry->on_bytes_done = std::move(on_bytes_done);
  if (!register_pending_op(state, gate, request_id, entry)) return;

  GdkDisplay* disp = display;
  if (disp != nullptr) g_object_ref(disp);
  auto abort_fn = [state, entry, request_id, disp]() mutable {
    if (disp != nullptr) g_object_unref(disp);
    state->erase_if_match(request_id, entry);
    entry->complete_cancelled();
  };
  nv::os_modules::post_to_gtk_main(
      gate,
      [state, entry, request_id, disp, format, mimes, max_bytes,
       local_reader = std::move(local_reader)]() mutable {
        GdkDisplay* d = disp != nullptr ? disp : gdk_display_get_default();
        GdkClipboard* cb = d != nullptr ? gdk_display_get_clipboard(d) : nullptr;
        if (disp != nullptr) g_object_unref(disp);
        if (entry->completed.load(std::memory_order_acquire)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          state->erase_if_match(request_id, entry);
          entry->complete_cancelled();
          return;
        }
        if (cb == nullptr) {
          state->erase_if_match(request_id, entry);
          if (!entry->completed.exchange(true, std::memory_order_acq_rel)) {
            if (auto done = std::move(entry->on_bytes_done)) done(NV_MOD_UNSUPPORTED, std::nullopt);
          }
          return;
        }
        if (state->owns_local_content(cb)) {
          std::optional<std::vector<uint8_t>> cached;
          {
            std::lock_guard<std::mutex> lock(state->mu);
            cached = local_reader(*state);
          }
          if (cached.has_value()) {
            state->erase_if_match(request_id, entry);
            if (!entry->completed.exchange(true, std::memory_order_acq_rel)) {
              if (auto done = std::move(entry->on_bytes_done)) done(NV_MOD_OK, std::move(cached));
            }
            return;
          }
        } else {
          std::lock_guard<std::mutex> lock(state->mu);
          state->clear_local_unlocked();
        }
        auto* ctx = new AsyncBytesCtx{request_id, max_bytes, format, state, entry, nullptr, {}};
        gdk_clipboard_read_async(
            cb, const_cast<const char**>(mimes), G_PRIORITY_DEFAULT, entry->cancellable,
            &on_gdk_read_mime_ready, ctx);
      },
      std::move(abort_fn));
}

struct AsyncReadCtx {
  uint64_t request_id = 0u;
  std::shared_ptr<GtkClipboardHost::State> state;
  std::shared_ptr<GtkClipboardHost::State::PendingOp> entry;
};

inline void on_gdk_read_text_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<AsyncReadCtx> ctx(static_cast<AsyncReadCtx*>(user_data));
  ctx->state->erase_if_match(ctx->request_id, ctx->entry);

  GError* err = nullptr;
  char* text = gdk_clipboard_read_text_finish(GDK_CLIPBOARD(source), res, &err);

  if (ctx->entry->completed.exchange(true, std::memory_order_acq_rel)) {
    if (text != nullptr) g_free(text);
    if (err != nullptr) g_error_free(err);
    return;
  }

  auto cb = std::move(ctx->entry->on_read_done);
  if (!cb) {
    if (text != nullptr) g_free(text);
    if (err != nullptr) g_error_free(err);
    return;
  }

  if (err != nullptr) {
    const bool cancelled =
        ctx->entry->cancelled.load(std::memory_order_acquire) ||
        g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    const bool no_text =
        g_error_matches(err, G_IO_ERROR, G_IO_ERROR_NOT_FOUND) != FALSE ||
        !formats_have_text(gdk_clipboard_get_formats(GDK_CLIPBOARD(source)));
    g_error_free(err);
    if (text != nullptr) g_free(text);
    if (cancelled) {
      cb(NV_MOD_CANCELLED, std::nullopt);
    } else if (no_text) {
      cb(NV_MOD_OK, std::nullopt);
    } else {
      cb(NV_MOD_IO_ERROR, std::nullopt);
    }
    return;
  }

  if (text == nullptr) {
    cb(NV_MOD_OK, std::nullopt);
    return;
  }

  std::string out(text);
  g_free(text);
  cb(NV_MOD_OK, std::move(out));
}

}  // namespace detail
}  // namespace nv::clipboard_gtk
