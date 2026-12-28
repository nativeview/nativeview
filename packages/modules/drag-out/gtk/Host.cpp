#include <nv/drag_out/provider.hpp>

#include <gtk/gtk.h>

#include <cmath>
#include <mutex>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace nv::drag_out {
namespace {

GdkDragAction gdk_actions(uint8_t m) noexcept {
  unsigned b = 0;
  if (m & kAllowCopy) b |= GDK_ACTION_COPY;
  if (m & kAllowMove) b |= GDK_ACTION_MOVE;
  if (m & kAllowLink) b |= GDK_ACTION_LINK;
  return static_cast<GdkDragAction>(b);
}

hybrid::DragOperation from_gdk_action(GdkDragAction a) noexcept {
  if (a & GDK_ACTION_MOVE) return hybrid::DragOperation::Move;
  if (a & GDK_ACTION_COPY) return hybrid::DragOperation::Copy;
  if (a & GDK_ACTION_LINK) return hybrid::DragOperation::Link;
  return hybrid::DragOperation::None;
}

void drop_parts(std::vector<GdkContentProvider*>& parts, GSList* files) {
  for (GdkContentProvider* p : parts) g_object_unref(p);
  if (files) g_slist_free_full(files, g_object_unref);
}

GdkContentProvider* build_content_provider(const hybrid::DragOutRequest& req) {
  std::vector<GdkContentProvider*> parts;
  GSList* files = nullptr;
  std::string uris;
  for (const auto& item : req.items) {
    if (item.filename && !safe_filename(*item.filename)) { drop_parts(parts, files); return nullptr; }
    if (item.kind == hybrid::DragItemKind::Text && item.text && !item.text->empty()) {
      const std::string mime = item.mimeType.empty() ? "text/plain;charset=utf-8" : item.mimeType;
      GBytes* b = g_bytes_new(item.text->data(), item.text->size());
      parts.push_back(gdk_content_provider_new_for_bytes(mime.c_str(), b));
      if (mime != "text/plain;charset=utf-8") parts.push_back(gdk_content_provider_new_for_bytes("text/plain;charset=utf-8", b));
      g_bytes_unref(b);
    } else if (item.kind == hybrid::DragItemKind::Uri && item.text && allowed_drag_uri(*item.text)) {
      if (!uris.empty()) uris += "\r\n";
      uris += *item.text;
    } else if (item.kind == hybrid::DragItemKind::File && item.text) {
      const auto path = local_file_path(*item.text);
      if (!path) { drop_parts(parts, files); return nullptr; }
      if (GFile* gf = g_file_new_for_path(path->c_str())) {
        files = g_slist_append(files, gf);
        if (char* u = g_file_get_uri(gf)) { if (!uris.empty()) uris += "\r\n"; uris += u; g_free(u); }
      }
    } else if ((item.kind == hybrid::DragItemKind::Image || item.kind == hybrid::DragItemKind::Bytes) && !item.bytes.empty()) {
      const std::string mime = item.mimeType.empty() ? "application/octet-stream" : item.mimeType;
      GBytes* b = g_bytes_new(item.bytes.data(), item.bytes.size());
      parts.push_back(gdk_content_provider_new_for_bytes(mime.c_str(), b));
      g_bytes_unref(b);
    }
  }
  if (files) {
    GdkFileList* fl = gdk_file_list_new_from_list(files);
    parts.push_back(gdk_content_provider_new_typed(GDK_TYPE_FILE_LIST, fl));
    g_boxed_free(GDK_TYPE_FILE_LIST, fl);
    g_slist_free_full(files, g_object_unref);
  }
  if (!uris.empty()) {
    uris += "\r\n";
    GBytes* b = g_bytes_new(uris.data(), uris.size());
    parts.push_back(gdk_content_provider_new_for_bytes("text/uri-list", b));
    g_bytes_unref(b);
  }
  if (parts.empty()) return nullptr;
  if (parts.size() == 1) return parts[0];
  GdkContentProvider* merged = gdk_content_provider_new_union(parts.data(), parts.size());
  for (GdkContentProvider* p : parts) g_object_unref(p);
  return merged;
}

GdkPaintable* build_preview_paintable(const std::optional<hybrid::DragPreview>& p) {
  if (!p) return nullptr;
  if (p->kind == hybrid::DragPreviewKind::RgbaImage) {
    const auto expected = checked_rgba_bytes(p->width, p->height);
    if (!expected || p->bytes.size() != *expected) return nullptr;
    GBytes* b = g_bytes_new(p->bytes.data(), p->bytes.size());
    GdkTexture* t = gdk_memory_texture_new(static_cast<int>(p->width), static_cast<int>(p->height),
                                           GDK_MEMORY_R8G8B8A8, b, static_cast<size_t>(p->width) * 4u);
    g_bytes_unref(b);
    return t ? GDK_PAINTABLE(t) : nullptr;
  }
  if (p->kind == hybrid::DragPreviewKind::EncodedImage && !p->bytes.empty()) {
    GBytes* b = g_bytes_new(p->bytes.data(), p->bytes.size());
    GError* err = nullptr;
    GdkTexture* t = gdk_texture_new_from_bytes(b, &err);
    g_bytes_unref(b);
    if (err) g_error_free(err);
    return t ? GDK_PAINTABLE(t) : nullptr;
  }
  if (p->kind == hybrid::DragPreviewKind::LabelBadge && p->label && !p->label->empty()) {
    GtkWidget* lbl = gtk_label_new(p->label->c_str());
    g_object_ref_sink(lbl);
    GdkPaintable* out = gtk_widget_paintable_new(lbl);
    g_object_set_data_full(G_OBJECT(out), "nv-label", lbl, g_object_unref);
    return out;
  }
  return nullptr;
}

GtkWidget* active_toplevel() {
  GListModel* list = gtk_window_get_toplevels();
  if (!list) return nullptr;
  GtkWidget* fallback = nullptr;
  const guint n = g_list_model_get_n_items(list);
  for (guint i = 0; i < n; ++i) {
    gpointer obj = g_list_model_get_item(list, i);
    if (!obj) continue;
    auto* w = GTK_WINDOW(obj);
    if (gtk_window_is_active(w)) { g_object_unref(obj); return GTK_WIDGET(w); }
    if (!fallback) fallback = GTK_WIDGET(w);
    g_object_unref(obj);
  }
  return fallback;
}

}  // namespace

class GtkDragOutHost final : public DragOutBase {
 public:
  explicit GtkDragOutHost(NvDirectEventSink sink)
      : DragOutBase(sink, {true, true, true, true, true, true, 0, 0}) {}
  ~GtkDragOutHost() override {
    std::shared_ptr<ActiveCtx> ctx;
    { std::lock_guard lock(mu_); ctx = active_; if (ctx) { ctx->settled = true; ctx->host = nullptr; active_.reset(); } }
    if (!ctx) return;
    if (ctx->drag) {
      if (ctx->drop_id) g_signal_handler_disconnect(ctx->drag, ctx->drop_id);
      if (ctx->cancel_id) g_signal_handler_disconnect(ctx->drag, ctx->cancel_id);
      g_object_unref(ctx->drag); ctx->drag = nullptr;
    }
    if (ctx->on_done) ctx->on_done(NV_MOD_CANCELLED, make_result(ctx->sid, hybrid::DragOperation::None, true));
  }

  void startDrag(NvSurfaceToken, uint64_t, const hybrid::DragOutRequest& req,
                 std::function<void(int32_t, hybrid::DragOutResult)> on_done) override {
    GtkWidget* widget = active_toplevel();
    if (!widget) return on_done(NV_MOD_NOT_FOUND, {});
    GdkContentProvider* content = build_content_provider(req);
    if (!content) return on_done(NV_MOD_INVALID_ARG, {});
    const GdkDragAction actions = gdk_actions(req.allowedOperations);
    if (actions == static_cast<GdkDragAction>(0)) { g_object_unref(content); return on_done(NV_MOD_INVALID_ARG, {}); }

    GdkPaintable* icon = build_preview_paintable(req.preview);
    const int hx = req.preview ? static_cast<int>(std::lround(req.preview->hotspotX)) : 0;
    const int hy = req.preview ? static_cast<int>(std::lround(req.preview->hotspotY)) : 0;

    GtkNative* native = gtk_widget_get_native(widget);
    GdkSurface* surface = native ? gtk_native_get_surface(native) : nullptr;
    GdkDisplay* display = surface ? gdk_surface_get_display(surface) : gdk_display_get_default();
    GdkSeat* seat = display ? gdk_display_get_default_seat(display) : nullptr;
    GdkDevice* ptr = seat ? gdk_seat_get_pointer(seat) : nullptr;
    if (!surface || !ptr) {
      if (icon) g_object_unref(icon);
      g_object_unref(content);
      return on_done(NV_MOD_UNSUPPORTED, {});
    }

    bool busy = false;
    auto ctx = std::make_shared<ActiveCtx>(ActiveCtx{this, 0, req.originX, req.originY, nullptr, 0, 0, {}, false});
    {
      std::lock_guard lock(mu_);
      if (active_ != nullptr) { busy = true; }
      else { ctx->sid = allocate_session_id(); ctx->on_done = std::move(on_done); active_ = ctx; }
    }
    if (busy) {
      if (icon) g_object_unref(icon);
      g_object_unref(content);
      return on_done(NV_MOD_INVALID_ARG, {});
    }

    GdkDrag* drag = gdk_drag_begin(surface, ptr, content, actions, req.originX, req.originY);
    g_object_unref(content);
    if (!drag) {
      if (icon) g_object_unref(icon);
      std::function<void(int32_t, hybrid::DragOutResult)> cb;
      { std::lock_guard lock(mu_); if (active_ == ctx) active_.reset(); if (!ctx->settled) { ctx->settled = true; cb = std::move(ctx->on_done); } }
      if (cb) cb(NV_MOD_IO_ERROR, {});
      return;
    }
    if (icon) { gtk_drag_icon_set_from_paintable(drag, icon, hx, hy); g_object_unref(icon); }
    { std::lock_guard lock(mu_); if (ctx->settled) { g_object_unref(drag); return; } ctx->drag = drag; }
    emit_session(ctx->sid, hybrid::DragOutPhase::Started, hybrid::DragOperation::None, req.originX, req.originY);

    auto destroy = [](gpointer p, GClosure*) { delete static_cast<std::shared_ptr<ActiveCtx>*>(p); };
    ctx->drop_id = g_signal_connect_data(drag, "drop-performed", G_CALLBACK(on_drop), new std::shared_ptr<ActiveCtx>(ctx), destroy, static_cast<GConnectFlags>(0));
    ctx->cancel_id = g_signal_connect_data(drag, "cancel", G_CALLBACK(on_cancel), new std::shared_ptr<ActiveCtx>(ctx), destroy, static_cast<GConnectFlags>(0));
  }

  bool cancelDrag(NvSurfaceToken) override { return false; }

 private:
  struct ActiveCtx {
    GtkDragOutHost* host;
    uint32_t sid;
    float ox, oy;
    GdkDrag* drag;
    gulong drop_id, cancel_id;
    std::function<void(int32_t, hybrid::DragOutResult)> on_done;
    bool settled;
  };

  static void on_drop(GdkDrag* d, gpointer p) {
    auto* sp = static_cast<std::shared_ptr<ActiveCtx>*>(p);
    if (sp && *sp && (*sp)->host) (*sp)->host->finish(*sp, from_gdk_action(gdk_drag_get_selected_action(d)), false);
  }
  static void on_cancel(GdkDrag*, GdkDragCancelReason, gpointer p) {
    auto* sp = static_cast<std::shared_ptr<ActiveCtx>*>(p);
    if (sp && *sp && (*sp)->host) (*sp)->host->finish(*sp, hybrid::DragOperation::None, true);
  }
  void finish(const std::shared_ptr<ActiveCtx>& ctx, hybrid::DragOperation op, bool cancelled) {
    GdkDrag* drag = nullptr; gulong drop_id = 0, cancel_id = 0;
    std::function<void(int32_t, hybrid::DragOutResult)> cb;
    {
      std::lock_guard lock(mu_);
      if (ctx->settled) return;
      ctx->settled = true;
      if (active_ == ctx) active_.reset();
      drag = ctx->drag; ctx->drag = nullptr; drop_id = ctx->drop_id; cancel_id = ctx->cancel_id;
      ctx->drop_id = 0; ctx->cancel_id = 0; cb = std::move(ctx->on_done);
    }
    if (drag) {
      if (drop_id) g_signal_handler_disconnect(drag, drop_id);
      if (cancel_id) g_signal_handler_disconnect(drag, cancel_id);
      g_object_unref(drag);
    }
    emit_session(ctx->sid, cancelled ? hybrid::DragOutPhase::Cancelled : hybrid::DragOutPhase::Ended,
                 cancelled ? hybrid::DragOperation::None : op, ctx->ox, ctx->oy);
    if (cb) cb(NV_MOD_OK, make_result(ctx->sid, op, cancelled));
  }

  std::mutex mu_;
  std::shared_ptr<ActiveCtx> active_;
};

std::unique_ptr<hybrid::DragOutProvider> make_gtk_host(NvDirectEventSink sink) {
  return std::make_unique<GtkDragOutHost>(sink);
}

}  // namespace nv::drag_out
