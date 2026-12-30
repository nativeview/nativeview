#include <nv/print/provider.hpp>
#include <gtk/gtk.h>
#include <algorithm>
#include <mutex>
#include <optional>
#include <utility>
#include <vector>
#if defined(NV_PRINT_HAS_WEBKITGTK) && NV_PRINT_HAS_WEBKITGTK
#include <webkit/webkit.h>
#endif

namespace nv::print {
namespace {

GtkPaperSize* make_paper(const hybrid::PrintOptions& o) {
  switch (o.paperSize) {
    case hybrid::PaperSize::A4: return gtk_paper_size_new(GTK_PAPER_NAME_A4);
    case hybrid::PaperSize::Letter: return gtk_paper_size_new(GTK_PAPER_NAME_LETTER);
    case hybrid::PaperSize::Legal: return gtk_paper_size_new(GTK_PAPER_NAME_LEGAL);
    case hybrid::PaperSize::A5: return gtk_paper_size_new(GTK_PAPER_NAME_A5);
    case hybrid::PaperSize::Custom: break;
  }
  return gtk_paper_size_new_custom("nv-custom", "Custom", o.customWidthPt, o.customHeightPt, GTK_UNIT_POINTS);
}

GtkPrintSettings* make_settings(const hybrid::PrintOptions& o) {
  auto* s = gtk_print_settings_new();
  auto* paper = make_paper(o); gtk_print_settings_set_paper_size(s, paper); gtk_paper_size_free(paper);
  gtk_print_settings_set_use_color(s, o.colorMode == hybrid::ColorMode::Color);
  gtk_print_settings_set_n_copies(s, static_cast<int>(o.copies));
  gtk_print_settings_set_orientation(s, o.orientation == hybrid::Orientation::Landscape ? GTK_PAGE_ORIENTATION_LANDSCAPE : GTK_PAGE_ORIENTATION_PORTRAIT);
  gtk_print_settings_set_duplex(s, o.duplex == hybrid::DuplexMode::LongEdge ? GTK_PRINT_DUPLEX_HORIZONTAL
      : o.duplex == hybrid::DuplexMode::ShortEdge ? GTK_PRINT_DUPLEX_VERTICAL : GTK_PRINT_DUPLEX_SIMPLEX);
  return s;
}

GtkPageSetup* make_page_setup(const hybrid::PrintOptions& o) {
  auto* p = gtk_page_setup_new();
  auto* paper = make_paper(o); gtk_page_setup_set_paper_size(p, paper); gtk_paper_size_free(paper);
  gtk_page_setup_set_orientation(p, o.orientation == hybrid::Orientation::Landscape ? GTK_PAGE_ORIENTATION_LANDSCAPE : GTK_PAGE_ORIENTATION_PORTRAIT);
  gtk_page_setup_set_top_margin(p, o.margins.topPt, GTK_UNIT_POINTS); gtk_page_setup_set_right_margin(p, o.margins.rightPt, GTK_UNIT_POINTS);
  gtk_page_setup_set_bottom_margin(p, o.margins.bottomPt, GTK_UNIT_POINTS); gtk_page_setup_set_left_margin(p, o.margins.leftPt, GTK_UNIT_POINTS);
  return p;
}

struct CapturedWindow { int w = 0, h = 0, stride = 0; std::vector<uint8_t> px; };

GtkWindow* find_active_window() {
  GListModel* list = gtk_window_get_toplevels();
  if (!list) return nullptr;
  GtkWindow* fallback = nullptr;
  for (guint i = 0, n = g_list_model_get_n_items(list); i < n; ++i) {
    gpointer obj = g_list_model_get_item(list, i);
    if (!obj) continue;
    if (GTK_IS_WINDOW(obj) && gtk_widget_get_visible(GTK_WIDGET(obj))) {
      auto* w = GTK_WINDOW(obj);
      if (gtk_window_is_active(w)) { g_object_unref(obj); return w; }
      if (!fallback) fallback = w;
    }
    g_object_unref(obj);
  }
  return fallback;
}

bool capture_window_argb32(GtkWindow* win, CapturedWindow& out) {
  GskRenderer* ren = win ? gtk_native_get_renderer(GTK_NATIVE(win)) : nullptr;
  GdkPaintable* p = ren ? gtk_widget_paintable_new(GTK_WIDGET(win)) : nullptr;
  if (!p) return false;
  const double iw = gdk_paintable_get_intrinsic_width(p), ih = gdk_paintable_get_intrinsic_height(p);
  if (iw <= 0.0 || ih <= 0.0) { g_object_unref(p); return false; }
  GtkSnapshot* snap = gtk_snapshot_new(); gdk_paintable_snapshot(p, snap, iw, ih); g_object_unref(p);
  GskRenderNode* node = gtk_snapshot_free_to_node(snap);
  GdkTexture* tex = node ? gsk_renderer_render_texture(ren, node, nullptr) : nullptr;
  if (node) gsk_render_node_unref(node);
  if (!tex) return false;
  out.w = gdk_texture_get_width(tex); out.h = gdk_texture_get_height(tex);
  out.stride = cairo_format_stride_for_width(CAIRO_FORMAT_ARGB32, out.w);
  if (out.w <= 0 || out.h <= 0 || out.stride <= 0) { g_object_unref(tex); return false; }
  out.px.resize(static_cast<size_t>(out.stride) * static_cast<size_t>(out.h));
  gdk_texture_download(tex, out.px.data(), static_cast<gsize>(out.stride));
  g_object_unref(tex);
  return true;
}

#if defined(NV_PRINT_HAS_WEBKITGTK) && NV_PRINT_HAS_WEBKITGTK
struct CleanupBag {
  guint tid = 0; WebKitWebView* view = nullptr; WebKitPrintOperation* op = nullptr;
  gulong lsig = 0, fsig = 0, fin = 0, fail = 0;
};

void schedule_cleanup(CleanupBag* bag) {
  if (!bag) return;
  g_idle_add_full(G_PRIORITY_DEFAULT, +[](gpointer d) -> gboolean {
    auto* b = static_cast<CleanupBag*>(d);
    if (b->tid) g_source_remove(b->tid);
    if (b->op) { if (b->fin) g_signal_handler_disconnect(b->op, b->fin); if (b->fail) g_signal_handler_disconnect(b->op, b->fail); g_object_unref(b->op); }
    if (b->view) { if (b->lsig) g_signal_handler_disconnect(b->view, b->lsig); if (b->fsig) g_signal_handler_disconnect(b->view, b->fsig); g_object_unref(b->view); }
    delete b; return G_SOURCE_REMOVE;
  }, bag, nullptr);
}

struct HtmlJob;
struct HtmlSlot { std::mutex mu; std::shared_ptr<HtmlJob> active; };

struct HtmlJob {
  uint64_t id = 0; hybrid::PrintOptions opts{}; bool settled = false;
  CleanupBag live;
  std::shared_ptr<HtmlSlot> slot;
  std::function<void(int32_t, hybrid::PrintResult)> done;

  CleanupBag* detach_locked() {
    return live.tid || live.view || live.op ? new CleanupBag(std::exchange(live, {})) : nullptr;
  }
  void finish(int32_t st, hybrid::PrintResult res, bool invoke) {
    std::function<void(int32_t, hybrid::PrintResult)> cb; CleanupBag* bag = nullptr;
    {
      std::lock_guard lock(slot->mu);
      if (settled) return;
      settled = true; if (slot->active.get() == this) slot->active.reset();
      cb = std::move(done); bag = detach_locked();
    }
    schedule_cleanup(bag);
    if (invoke && cb) cb(st, std::move(res));
  }
  ~HtmlJob() {
    if (!slot) return;
    CleanupBag* bag = nullptr;
    { std::lock_guard lock(slot->mu); bag = detach_locked(); }
    schedule_cleanup(bag);
  }
};

void del_job_ref(gpointer d, GClosure*) { delete static_cast<std::shared_ptr<HtmlJob>*>(d); }

void on_html_load(WebKitWebView* view, WebKitLoadEvent ev, gpointer d) {
  if (ev != WEBKIT_LOAD_FINISHED) return;
  auto j = *static_cast<std::shared_ptr<HtmlJob>*>(d);
  guint tid = 0; gulong lsig = 0, fsig = 0;
  {
    std::lock_guard lock(j->slot->mu);
    if (j->settled || j->live.op) return;
    tid = std::exchange(j->live.tid, 0); lsig = std::exchange(j->live.lsig, 0); fsig = std::exchange(j->live.fsig, 0);
  }
  if (tid) g_source_remove(tid);
  if (lsig) g_signal_handler_disconnect(view, lsig);
  if (fsig) g_signal_handler_disconnect(view, fsig);
  auto* op = webkit_print_operation_new(view);
  auto* s = make_settings(j->opts); auto* p = make_page_setup(j->opts);
  webkit_print_operation_set_print_settings(op, s); webkit_print_operation_set_page_setup(op, p);
  g_object_unref(s); g_object_unref(p);
  gulong fin = g_signal_connect_data(op, "finished", G_CALLBACK(+[](WebKitPrintOperation*, gpointer q) {
    auto job = *static_cast<std::shared_ptr<HtmlJob>*>(q);
    job->finish(NV_MOD_OK, {hybrid::PrintOutcome::Completed, job->opts.jobName}, true);
  }), new std::shared_ptr<HtmlJob>(j), del_job_ref, static_cast<GConnectFlags>(0));
  gulong fail = g_signal_connect_data(op, "failed", G_CALLBACK(+[](WebKitPrintOperation*, GError*, gpointer q) {
    auto job = *static_cast<std::shared_ptr<HtmlJob>*>(q);
    job->finish(NV_MOD_IO_ERROR, {}, true);
  }), new std::shared_ptr<HtmlJob>(j), del_job_ref, static_cast<GConnectFlags>(0));
  {
    std::lock_guard lock(j->slot->mu);
    if (j->settled) { schedule_cleanup(new CleanupBag{0, nullptr, op, 0, 0, fin, fail}); return; }
    j->live.op = op; j->live.fin = fin; j->live.fail = fail;
  }
  g_object_ref(op);
  const auto r = webkit_print_operation_run_dialog(op, find_active_window());
  g_object_unref(op);
  if (r == WEBKIT_PRINT_OPERATION_RESPONSE_CANCEL) j->finish(NV_MOD_OK, {hybrid::PrintOutcome::Cancelled, std::nullopt}, true);
}
#endif

class GtkPrintHost final : public hybrid::PrintProvider {
  std::mutex mu_; GtkPrintOperation* active_op_ = nullptr; uint64_t active_id_ = 0;
#if defined(NV_PRINT_HAS_WEBKITGTK) && NV_PRINT_HAS_WEBKITGTK
  std::shared_ptr<HtmlSlot> html_slot_ = std::make_shared<HtmlSlot>();
#endif
  std::unique_ptr<hybrid::PrintProvider> portal_ = make_linux_host(NvDirectEventSink{});

  // Cancels the job `id` of this host, or whichever is active.
  void cancel_own(std::optional<uint64_t> id) {
    { std::lock_guard lock(mu_); if (active_op_ && active_id_ == id.value_or(active_id_)) gtk_print_operation_cancel(active_op_); }
#if defined(NV_PRINT_HAS_WEBKITGTK) && NV_PRINT_HAS_WEBKITGTK
    std::shared_ptr<HtmlJob> j;
    { std::lock_guard lock(html_slot_->mu); j = html_slot_->active; }
    if (j && j->id == id.value_or(j->id)) j->finish(NV_MOD_CANCELLED, {}, !id);
#endif
  }

 public:
  ~GtkPrintHost() override { cancelActive(NvSurfaceToken{0, 0}); portal_.reset(); }

  hybrid::PrintCapabilities capabilities(NvSurfaceToken token) override {
    const auto pc = portal_ ? portal_->capabilities(token) : hybrid::PrintCapabilities{};
    const bool has_win = find_active_window() != nullptr;
#if defined(NV_PRINT_HAS_WEBKITGTK) && NV_PRINT_HAS_WEBKITGTK
    constexpr bool has_html = true;
#else
    constexpr bool has_html = false;
#endif
    return {has_win || pc.supportsPdf || has_html, pc.supportsPdf, has_html, has_win, true, true};
  }

  void printCurrent(NvSurfaceToken, uint64_t id, const hybrid::PrintOptions& opts,
                    std::function<void(int32_t, hybrid::PrintResult)> done) override {
    if (!is_valid_options(opts)) { done(NV_MOD_INVALID_ARG, {}); return; }
    GtkWindow* win = find_active_window(); CapturedWindow cap{};
    if (!capture_window_argb32(win, cap)) { done(NV_MOD_UNSUPPORTED, {}); return; }
    auto* op = gtk_print_operation_new();
    { std::lock_guard lock(mu_); if (active_op_) { g_object_unref(op); done(NV_MOD_INVALID_ARG, {}); return; } active_op_ = op; active_id_ = id; }
    auto* s = make_settings(opts); auto* p = make_page_setup(opts);
    gtk_print_operation_set_print_settings(op, s); gtk_print_operation_set_default_page_setup(op, p);
    gtk_print_operation_set_job_name(op, opts.jobName.empty() ? "Document" : opts.jobName.c_str());
    gtk_print_operation_set_n_pages(op, 1); g_object_unref(s); g_object_unref(p);
    g_signal_connect(op, "draw-page", G_CALLBACK(+[](GtkPrintOperation*, GtkPrintContext* ctx, gint, gpointer data) {
      auto* img = static_cast<CapturedWindow*>(data); auto* cr = gtk_print_context_get_cairo_context(ctx);
      auto* surf = cairo_image_surface_create_for_data(img->px.data(), CAIRO_FORMAT_ARGB32, img->w, img->h, img->stride);
      const double sc = std::min(gtk_print_context_get_width(ctx) / img->w, gtk_print_context_get_height(ctx) / img->h);
      cairo_save(cr); cairo_scale(cr, sc, sc); cairo_set_source_surface(cr, surf, 0.0, 0.0); cairo_paint(cr);
      cairo_restore(cr); cairo_surface_destroy(surf);
    }), &cap);
    GError* err = nullptr;
    const auto res = gtk_print_operation_run(op, GTK_PRINT_OPERATION_ACTION_PRINT_DIALOG, win, &err);
    { std::lock_guard lock(mu_); if (active_op_ == op) { active_op_ = nullptr; active_id_ = 0; } }
    g_object_unref(op);
    if (err) { g_error_free(err); done(NV_MOD_IO_ERROR, {}); return; }
    if (res == GTK_PRINT_OPERATION_RESULT_CANCEL) done(NV_MOD_OK, {hybrid::PrintOutcome::Cancelled, std::nullopt});
    else if (res == GTK_PRINT_OPERATION_RESULT_APPLY) done(NV_MOD_OK, {hybrid::PrintOutcome::Completed, opts.jobName});
    else done(NV_MOD_IO_ERROR, {});
  }

  void printPdf(NvSurfaceToken token, uint64_t id, nv::host::ByteView pdf,
                const hybrid::PrintOptions& opts, std::function<void(int32_t, hybrid::PrintResult)> done) override {
    if (portal_) portal_->printPdf(token, id, pdf, opts, std::move(done)); else done(NV_MOD_UNSUPPORTED, {});
  }

  void printHtml(NvSurfaceToken, uint64_t id, std::string_view html, const hybrid::PrintOptions& opts,
                 std::function<void(int32_t, hybrid::PrintResult)> done) override {
    if (!is_valid_html(html) || !is_valid_options(opts)) { done(NV_MOD_INVALID_ARG, {}); return; }
#if defined(NV_PRINT_HAS_WEBKITGTK) && NV_PRINT_HAS_WEBKITGTK
    auto job = std::make_shared<HtmlJob>();
    { std::lock_guard lock(html_slot_->mu); if (html_slot_->active) { done(NV_MOD_INVALID_ARG, {}); return; }
      job->id = id; job->opts = opts; job->slot = html_slot_; job->done = std::move(done); html_slot_->active = job; }
    auto* view = WEBKIT_WEB_VIEW(g_object_ref_sink(webkit_web_view_new()));
    gulong lsig = g_signal_connect_data(view, "load-changed", G_CALLBACK(on_html_load), new std::shared_ptr<HtmlJob>(job), del_job_ref, static_cast<GConnectFlags>(0));
    gulong fsig = g_signal_connect_data(view, "load-failed", G_CALLBACK(+[](WebKitWebView*, WebKitLoadEvent, const gchar*, GError*, gpointer d) -> gboolean {
      auto j = *static_cast<std::shared_ptr<HtmlJob>*>(d); j->finish(NV_MOD_IO_ERROR, {}, true); return TRUE;
    }), new std::shared_ptr<HtmlJob>(job), del_job_ref, static_cast<GConnectFlags>(0));
    guint tid = g_timeout_add_seconds_full(G_PRIORITY_DEFAULT, 30, +[](gpointer d) -> gboolean {
      auto j = *static_cast<std::shared_ptr<HtmlJob>*>(d); { std::lock_guard lock(j->slot->mu); j->live.tid = 0; }
      j->finish(NV_MOD_IO_ERROR, {}, true); return G_SOURCE_REMOVE;
    }, new std::shared_ptr<HtmlJob>(job), +[](gpointer d) { delete static_cast<std::shared_ptr<HtmlJob>*>(d); });
    { std::lock_guard lock(html_slot_->mu);
      if (job->settled) { schedule_cleanup(new CleanupBag{tid, view, nullptr, lsig, fsig, 0, 0}); return; }
      job->live = {tid, view, nullptr, lsig, fsig, 0, 0}; }
    webkit_web_view_load_html(view, std::string(html).c_str(), nullptr);
#else
    (void)id; done(NV_MOD_UNSUPPORTED, {});
#endif
  }

  void cancelActive(NvSurfaceToken token) override {
    cancel_own(std::nullopt);
    if (portal_) portal_->cancelActive(token);
  }

  void cancel(NvSurfaceToken token, uint64_t id) override {
    cancel_own(id);
    if (portal_) portal_->cancel(token, id);
  }
};
}  // namespace
std::unique_ptr<hybrid::PrintProvider> make_gtk_host(NvDirectEventSink) { return std::make_unique<GtkPrintHost>(); }
}  // namespace nv::print
