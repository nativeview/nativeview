#include <nv/clipboard/gtk/host.hpp>

#include <nv/clipboard/host_helpers.hpp>
#include <nv/os_modules/ui_dispatch_gtk.hpp>

#include <atomic>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::clipboard_gtk {

namespace {

bool formats_have_text(GdkContentFormats* formats) noexcept {
  if (formats == nullptr) return false;
  return gdk_content_formats_contain_gtype(formats, G_TYPE_STRING) != FALSE ||
         gdk_content_formats_contain_mime_type(formats, "text/plain;charset=utf-8") != FALSE ||
         gdk_content_formats_contain_mime_type(formats, "text/plain") != FALSE;
}

bool formats_have_format(GdkContentFormats* formats, nv::hybrid::ClipboardFormat fmt) noexcept {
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
  }
  return false;
}

void validate_rich_no_nul(const nv::hybrid::RichClipboardPayload& payload) {
  if (!payload.plainText.has_value() && !payload.html.has_value() && !payload.rtf.has_value()) {
    throw nv::host::DirectError(
        NV_MOD_INVALID_ARG, "GTK4 rich clipboard payload must have at least one representation");
  }
  auto check = [](const std::optional<std::string>& opt) {
    if (opt.has_value() && opt->find('\0') != std::string::npos) {
      throw nv::host::DirectError(
          NV_MOD_INVALID_ARG, "GTK4 clipboard text must not contain NUL bytes");
    }
  };
  check(payload.plainText);
  check(payload.html);
  check(payload.rtf);
}

void set_gdk_rich_content(GdkClipboard* cb, const nv::hybrid::RichClipboardPayload& payload) {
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

}  // namespace

struct GtkClipboardHost::State {
  struct PendingOp {
    GCancellable* cancellable = nullptr;
    std::function<void(int32_t, std::optional<std::string>)> on_read_done;
    std::function<void(int32_t)> on_write_done;
    std::atomic<bool> cancelled{false};
    std::atomic<bool> completed{false};

    ~PendingOp() {
      if (cancellable != nullptr) g_object_unref(cancellable);
    }

    void complete_cancelled() { nv::clipboard_detail::complete_pending_cancelled(*this); }
  };

  std::mutex mu;
  std::unordered_map<uint64_t, std::shared_ptr<PendingOp>> pending;
  nv::clipboard_detail::CancelTombstones tombstones;
  std::optional<nv::hybrid::RichClipboardPayload> local_rich;

  void erase_if_match(uint64_t request_id, const std::shared_ptr<PendingOp>& entry) {
    nv::clipboard_detail::erase_pending_if_match(mu, pending, request_id, entry);
  }
};

namespace {

struct AsyncReadCtx {
  uint64_t request_id = 0u;
  std::shared_ptr<GtkClipboardHost::State> state;
  std::shared_ptr<GtkClipboardHost::State::PendingOp> entry;
};

void on_gdk_read_text_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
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

}  // namespace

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
    state_->local_rich = nv::hybrid::RichClipboardPayload{owned, std::nullopt, std::nullopt};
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
    state_->local_rich = std::nullopt;
  });
}

void GtkClipboardHost::readTextAsync(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  auto entry = std::make_shared<State::PendingOp>();
  entry->cancellable = g_cancellable_new();
  entry->on_read_done = std::move(on_done);
  std::shared_ptr<State::PendingOp> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      entry->complete_cancelled();
      return;
    }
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
    if (displaced->cancellable != nullptr) {
      nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, displaced->cancellable);
    }
    displaced->complete_cancelled();
  }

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
  std::shared_ptr<State::PendingOp> displaced;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->tombstones.consume_unlocked(request_id)) {
      entry->complete_cancelled();
      return;
    }
    if (text.find('\0') != std::string_view::npos) {
      if (auto cb = std::move(entry->on_write_done)) cb(NV_MOD_INVALID_ARG);
      return;
    }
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
    if (displaced->cancellable != nullptr) {
      nv::os_modules::cancel_g_cancellable_on_gtk_main(gate_, displaced->cancellable);
    }
    displaced->complete_cancelled();
  }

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
          state->local_rich = nv::hybrid::RichClipboardPayload{owned, std::nullopt, std::nullopt};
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
        if (gdk_clipboard_is_local(cb) != FALSE) {
          std::lock_guard<std::mutex> lock(state_->mu);
          if (state_->local_rich.has_value()) return state_->local_rich;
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
    state_->local_rich = owned;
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

bool formats_have_format(GdkContentFormats* formats, nv::hybrid::ClipboardFormat fmt) noexcept {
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
  }
  return false;
}

void validate_rich_no_nul(const nv::hybrid::RichClipboardPayload& payload) {
  if (!payload.plainText.has_value() && !payload.html.has_value() && !payload.rtf.has_value()) {
    throw nv::host::DirectError(
        NV_MOD_INVALID_ARG, "GTK4 rich clipboard payload must have at least one representation");
  }
  auto check = [](const std::optional<std::string>& opt) {
    if (opt.has_value() && opt->find('\0') != std::string::npos) {
      throw nv::host::DirectError(
          NV_MOD_INVALID_ARG, "GTK4 clipboard text must not contain NUL bytes");
    }
  };
  check(payload.plainText);
  check(payload.html);
  check(payload.rtf);
}

void set_gdk_rich_content(GdkClipboard* cb, const nv::hybrid::RichClipboardPayload& payload) {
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

}  // namespace nv::clipboard_gtk
