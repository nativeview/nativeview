#include <nv/clipboard/gtk/host.hpp>

#include "async_io.hpp"

namespace nv::clipboard_gtk {

using detail::AsyncReadCtx;
using detail::dispatch_mime_read_async;
using detail::formats_have_format;
using detail::formats_have_text;
using detail::on_gdk_read_text_ready;
using detail::register_pending_op;
using detail::set_gdk_rich_content;
using detail::validate_rich_no_nul;

GtkClipboardHost::GtkClipboardHost(
    GdkDisplay* display, std::shared_ptr<nv::os_modules::UiDispatchGate> gate)
    : display_(display),
      gate_(gate != nullptr ? std::move(gate) : std::make_shared<nv::os_modules::UiDispatchGate>()),
      state_(std::make_shared<State>()) {
  if (display_ != nullptr) g_object_ref(display_);
}

void GtkClipboardHost::set_dispatch_gate(
    std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

GtkClipboardHost::~GtkClipboardHost() {
  std::vector<std::shared_ptr<State::PendingOp>> active;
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
    if (entry->cancellable != nullptr) {
      nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, entry->cancellable);
    }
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

std::optional<std::string> GtkClipboardHost::readText(NvSurfaceToken /*surface*/) {
  return nv::os_modules::run_sync_on_gtk_main(gate_, [this]() -> std::optional<std::string> {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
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
      throw nv::host::DirectError(
          NV_MOD_UNSUPPORTED,
          "local GDK clipboard provider does not expose synchronous G_TYPE_STRING");
    }

    if (!formats_have_text(gdk_clipboard_get_formats(cb))) {
      return std::nullopt;
    }
    throw nv::host::DirectError(
        NV_MOD_UNSUPPORTED,
        "remote GDK clipboard cannot be read synchronously; use read_text_async");
  });
}

void GtkClipboardHost::writeText(NvSurfaceToken /*surface*/, std::string_view text) {
  if (text.find('\0') != std::string_view::npos) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "GTK4 clipboard text must not contain NUL bytes");
  }
  std::string owned(text);
  nv::os_modules::run_sync_on_gtk_main(gate_, [this, owned = std::move(owned)]() {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
    }
    gdk_clipboard_set_text(cb, owned.c_str());
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->clear_local_unlocked();
    state_->local_rich = nv::hybrid::RichClipboardPayload{owned, std::nullopt, std::nullopt};
    state_->track_local_provider_unlocked(cb);
  });
}

bool GtkClipboardHost::hasText(NvSurfaceToken /*surface*/) {
  return nv::os_modules::run_sync_on_gtk_main(gate_, [this]() -> bool {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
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
    }
    return formats_have_text(gdk_clipboard_get_formats(cb));
  });
}

void GtkClipboardHost::clear(NvSurfaceToken /*surface*/) {
  nv::os_modules::run_sync_on_gtk_main(gate_, [this]() {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
    }
    gdk_clipboard_set_content(cb, nullptr);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->clear_local_unlocked();
  });
}

void GtkClipboardHost::readTextAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  auto entry = std::make_shared<State::PendingOp>();
  entry->cancellable = g_cancellable_new();
  entry->on_read_done = std::move(on_done);
  if (!register_pending_op(state_, gate_, request_id, entry)) return;

  const auto state = state_;
  GdkDisplay* disp = display_;
  if (disp != nullptr) g_object_ref(disp);

  auto abort_fn = [state, entry, request_id, disp]() mutable {
    if (disp != nullptr) {
      g_object_unref(disp);
      disp = nullptr;
    }
    state->erase_if_match(request_id, entry);
    entry->complete_cancelled();
  };

  nv::os_modules::post_to_gtk_main(
      gate_,
      [state, entry, request_id, disp]() mutable {
        GdkDisplay* d = disp != nullptr ? disp : gdk_display_get_default();
        GdkClipboard* cb = d != nullptr ? gdk_display_get_clipboard(d) : nullptr;
        if (disp != nullptr) {
          g_object_unref(disp);
          disp = nullptr;
        }
        if (entry->completed.load(std::memory_order_acquire)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          state->erase_if_match(request_id, entry);
          entry->complete_cancelled();
          return;
        }
        if (cb == nullptr) {
          state->erase_if_match(request_id, entry);
          if (!entry->completed.exchange(true, std::memory_order_acq_rel)) {
            if (auto done = std::move(entry->on_read_done)) done(NV_MOD_UNSUPPORTED, std::nullopt);
          }
          return;
        }
        auto* ctx = new AsyncReadCtx{request_id, state, entry};
        gdk_clipboard_read_text_async(cb, entry->cancellable, &on_gdk_read_text_ready, ctx);
      },
      std::move(abort_fn));
}

void GtkClipboardHost::writeTextAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::string_view text,
    std::function<void(int32_t)> on_done) {
  auto entry = std::make_shared<State::PendingOp>();
  entry->on_write_done = std::move(on_done);
  if (text.find('\0') != std::string_view::npos) {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      entry->complete_cancelled();
    } else if (auto cb = std::move(entry->on_write_done)) {
      cb(NV_MOD_INVALID_ARG);
    }
    return;
  }
  if (!register_pending_op(state_, gate_, request_id, entry)) return;

  const auto state = state_;
  GdkDisplay* disp = display_;
  if (disp != nullptr) g_object_ref(disp);
  std::string owned(text);

  auto abort_fn = [state, entry, request_id, disp]() mutable {
    if (disp != nullptr) {
      g_object_unref(disp);
      disp = nullptr;
    }
    state->erase_if_match(request_id, entry);
    entry->complete_cancelled();
  };

  nv::os_modules::post_to_gtk_main(
      gate_,
      [state, entry, request_id, disp, owned = std::move(owned)]() mutable {
        GdkDisplay* d = disp != nullptr ? disp : gdk_display_get_default();
        GdkClipboard* cb = d != nullptr ? gdk_display_get_clipboard(d) : nullptr;
        if (disp != nullptr) {
          g_object_unref(disp);
          disp = nullptr;
        }
        state->erase_if_match(request_id, entry);
        if (entry->completed.load(std::memory_order_acquire)) return;
        if (entry->cancelled.load(std::memory_order_acquire)) {
          entry->complete_cancelled();
          return;
        }
        if (cb == nullptr) {
          if (!entry->completed.exchange(true, std::memory_order_acq_rel)) {
            if (auto done = std::move(entry->on_write_done)) done(NV_MOD_UNSUPPORTED);
          }
          return;
        }
        gdk_clipboard_set_text(cb, owned.c_str());
        {
          std::lock_guard<std::mutex> lock(state->mu);
          state->clear_local_unlocked();
          state->local_rich = nv::hybrid::RichClipboardPayload{owned, std::nullopt, std::nullopt};
          state->track_local_provider_unlocked(cb);
        }
        if (!entry->completed.exchange(true, std::memory_order_acq_rel)) {
          if (auto done = std::move(entry->on_write_done)) done(NV_MOD_OK);
        }
      },
      std::move(abort_fn));
}

std::optional<nv::hybrid::RichClipboardPayload> GtkClipboardHost::readRich(
    NvSurfaceToken surface) {
  return nv::os_modules::run_sync_on_gtk_main(
      gate_, [this, surface]() -> std::optional<nv::hybrid::RichClipboardPayload> {
        GdkClipboard* cb = clipboard();
        if (cb == nullptr) {
          throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
        }
        if (state_->owns_local_content(cb)) {
          std::lock_guard<std::mutex> lock(state_->mu);
          if (state_->local_rich.has_value()) return state_->local_rich;
        } else {
          std::lock_guard<std::mutex> lock(state_->mu);
          state_->clear_local_unlocked();
        }
        auto text = readText(surface);
        if (!text.has_value()) return std::nullopt;
        return nv::hybrid::RichClipboardPayload{std::move(text), std::nullopt, std::nullopt};
      });
}

void GtkClipboardHost::writeRich(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::RichClipboardPayload& payload) {
  validate_rich_no_nul(payload);
  nv::hybrid::RichClipboardPayload owned = payload;
  nv::os_modules::run_sync_on_gtk_main(gate_, [this, owned = std::move(owned)]() {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
    }
    set_gdk_rich_content(cb, owned);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->clear_local_unlocked();
    state_->local_rich = owned;
    state_->track_local_provider_unlocked(cb);
  });
}

bool GtkClipboardHost::hasFormat(NvSurfaceToken surface, nv::hybrid::ClipboardFormat format) {
  if (format == nv::hybrid::ClipboardFormat::PlainText) {
    return hasText(surface);
  }
  return nv::os_modules::run_sync_on_gtk_main(gate_, [this, format]() -> bool {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
    }
    return formats_have_format(gdk_clipboard_get_formats(cb), format);
  });
}

void GtkClipboardHost::readRichAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<nv::hybrid::RichClipboardPayload>)> on_done) {
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      if (on_done) on_done(NV_MOD_CANCELLED, std::nullopt);
      return;
    }
  }
  try {
    auto rich = readRich(surface);
    if (on_done) on_done(NV_MOD_OK, std::move(rich));
  } catch (const nv::host::DirectError& e) {
    if (e.code() == NV_MOD_UNSUPPORTED) {
      readTextAsync(
          surface,
          request_id,
          [on_done = std::move(on_done)](int32_t status, std::optional<std::string> text) {
            if (!on_done) return;
            if (status != NV_MOD_OK || !text.has_value()) {
              on_done(status, std::nullopt);
            } else {
              on_done(
                  NV_MOD_OK,
                  nv::hybrid::RichClipboardPayload{std::move(text), std::nullopt, std::nullopt});
            }
          });
      return;
    }
    if (on_done) on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

void GtkClipboardHost::writeRichAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    const nv::hybrid::RichClipboardPayload& payload,
    std::function<void(int32_t)> on_done) {
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      if (on_done) on_done(NV_MOD_CANCELLED);
      return;
    }
  }
  try {
    writeRich(surface, payload);
    if (on_done) on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    if (on_done) on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR);
  }
}

void GtkClipboardHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  std::shared_ptr<State::PendingOp> entry;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    const auto it = state_->pending.find(request_id);
    if (it != state_->pending.end()) {
      entry = std::move(it->second);
      state_->pending.erase(it);
    } else {
      state_->tombstones.record_unlocked(request_id);
    }
  }
  if (entry != nullptr) {
    entry->cancelled.store(true, std::memory_order_release);
    if (entry->cancellable != nullptr) {
      nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, entry->cancellable);
    } else {
      entry->complete_cancelled();
    }
  }
}

std::optional<std::vector<uint8_t>> GtkClipboardHost::readImagePng(NvSurfaceToken /*surface*/) {
  return nv::os_modules::run_sync_on_gtk_main(gate_, [this]() -> std::optional<std::vector<uint8_t>> {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
    }
    if (state_->owns_local_content(cb)) {
      std::lock_guard<std::mutex> lock(state_->mu);
      if (state_->local_png.has_value()) return state_->local_png;
    } else {
      std::lock_guard<std::mutex> lock(state_->mu);
      state_->clear_local_unlocked();
    }
    if (!formats_have_format(gdk_clipboard_get_formats(cb), nv::hybrid::ClipboardFormat::ImagePng)) {
      return std::nullopt;
    }
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "remote GDK PNG clipboard requires read_image_png_async");
  });
}

void GtkClipboardHost::writeImagePng(NvSurfaceToken /*surface*/, std::span<const uint8_t> png) {
  nv::clipboard_detail::validate_png_bytes(png);
  std::vector<uint8_t> owned(png.begin(), png.end());
  nv::os_modules::run_sync_on_gtk_main(gate_, [this, owned = std::move(owned)]() mutable {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
    }
    GBytes* bytes = g_bytes_new(owned.data(), owned.size());
    GdkContentProvider* provider = gdk_content_provider_new_for_bytes("image/png", bytes);
    g_bytes_unref(bytes);
    gdk_clipboard_set_content(cb, provider);
    g_object_unref(provider);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->clear_local_unlocked();
    state_->local_png = std::move(owned);
    state_->track_local_provider_unlocked(cb);
  });
}

void GtkClipboardHost::readImagePngAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::vector<uint8_t>>)> on_done) {
  static const char* const kPngMimes[] = {"image/png", nullptr};
  dispatch_mime_read_async(
      state_, gate_, display_, request_id, nv::hybrid::ClipboardFormat::ImagePng, kPngMimes,
      nv::clipboard_detail::kMaxImagePngBytes,
      [](State& s) { return s.local_png; },
      [on_done = std::move(on_done)](int32_t status, std::optional<std::vector<uint8_t>> data) {
        if (!on_done) return;
        if (status != NV_MOD_OK || !data.has_value()) {
          on_done(status, std::nullopt);
          return;
        }
        try {
          nv::clipboard_detail::validate_png_bytes(*data);
          on_done(NV_MOD_OK, std::move(data));
        } catch (...) {
          on_done(NV_MOD_CODEC, std::nullopt);
        }
      });
}

void GtkClipboardHost::writeImagePngAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    std::span<const uint8_t> png,
    std::function<void(int32_t)> on_done) {
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      if (on_done) on_done(NV_MOD_CANCELLED);
      return;
    }
  }
  try {
    writeImagePng(surface, png);
    if (on_done) on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    if (on_done) on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR);
  }
}

std::optional<std::vector<std::string>> GtkClipboardHost::readFiles(NvSurfaceToken /*surface*/) {
  return nv::os_modules::run_sync_on_gtk_main(gate_, [this]() -> std::optional<std::vector<std::string>> {
    GdkClipboard* cb = clipboard();
    if (cb == nullptr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
    }
    if (state_->owns_local_content(cb)) {
      std::lock_guard<std::mutex> lock(state_->mu);
      if (state_->local_files.has_value()) return state_->local_files;
    } else {
      std::lock_guard<std::mutex> lock(state_->mu);
      state_->clear_local_unlocked();
    }
    if (!formats_have_format(gdk_clipboard_get_formats(cb), nv::hybrid::ClipboardFormat::FileList)) {
      return std::nullopt;
    }
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "remote GDK file-list clipboard requires read_files_async");
  });
}

void GtkClipboardHost::writeFiles(NvSurfaceToken /*surface*/, const std::vector<std::string>& paths) {
  std::string uri_list = nv::clipboard_detail::encode_uri_list_utf8(paths);
  std::vector<std::string> owned = paths;
  nv::os_modules::run_sync_on_gtk_main(
      gate_, [this, uri_list = std::move(uri_list), owned = std::move(owned)]() mutable {
        GdkClipboard* cb = clipboard();
        if (cb == nullptr) {
          throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "GDK clipboard unavailable (no display)");
        }
        GBytes* bytes = g_bytes_new(uri_list.data(), uri_list.size());
        GdkContentProvider* provider = gdk_content_provider_new_for_bytes("text/uri-list", bytes);
        g_bytes_unref(bytes);
        gdk_clipboard_set_content(cb, provider);
        g_object_unref(provider);
        std::lock_guard<std::mutex> lock(state_->mu);
        state_->clear_local_unlocked();
        state_->local_files = std::move(owned);
        state_->track_local_provider_unlocked(cb);
      });
}

void GtkClipboardHost::readFilesAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::vector<std::string>>)> on_done) {
  static const char* const kUriMimes[] = {"text/uri-list", nullptr};
  dispatch_mime_read_async(
      state_, gate_, display_, request_id, nv::hybrid::ClipboardFormat::FileList, kUriMimes,
      4u * 1024u * 1024u,
      [](State& s) -> std::optional<std::vector<uint8_t>> {
        if (!s.local_files.has_value()) return std::nullopt;
        const std::string encoded = nv::clipboard_detail::encode_uri_list_utf8(*s.local_files);
        return std::vector<uint8_t>(encoded.begin(), encoded.end());
      },
      [on_done = std::move(on_done)](int32_t status, std::optional<std::vector<uint8_t>> data) {
        if (!on_done) return;
        if (status != NV_MOD_OK || !data.has_value()) {
          on_done(status, std::nullopt);
          return;
        }
        try {
          on_done(NV_MOD_OK, nv::clipboard_detail::decode_uri_list_utf8(*data));
        } catch (const nv::host::DirectError& e) {
          on_done(e.code() < 0 ? e.code() : NV_MOD_CODEC, std::nullopt);
        } catch (...) {
          on_done(NV_MOD_CODEC, std::nullopt);
        }
      });
}

void GtkClipboardHost::writeFilesAsync(
    NvSurfaceToken surface,
    uint64_t request_id,
    const std::vector<std::string>& paths,
    std::function<void(int32_t)> on_done) {
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      if (on_done) on_done(NV_MOD_CANCELLED);
      return;
    }
  }
  try {
    writeFiles(surface, paths);
    if (on_done) on_done(NV_MOD_OK);
  } catch (const nv::host::DirectError& e) {
    if (on_done) on_done(e.code() < 0 ? e.code() : NV_MOD_INTERNAL_ERROR);
  } catch (...) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR);
  }
}

namespace {
struct ClipboardGtkAutoRegister {
  ClipboardGtkAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::ClipboardProvider>(
        nv::hybrid::ClipboardClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::ClipboardProvider> {
          return std::make_shared<GtkClipboardHost>();
        });
  }
};
const ClipboardGtkAutoRegister g_clipboard_gtk_autoregister{};
}  // namespace

}  // namespace nv::clipboard_gtk

extern "C" void nv_clipboard_gtk_autoregister_anchor() noexcept {}
