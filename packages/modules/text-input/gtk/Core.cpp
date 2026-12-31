// `nv.text_input` GTK4 `NativeViewComponent` plugin (`GtkEntry` / `GtkTextView`).
#include <nv/text_input/gtk/component.hpp>
#include "CaretRect.hpp"
#include "Helpers.hpp"
#include "Spans.hpp"

#include <nv/text_input/controlled.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/hints.hpp>
#include <nv/text_input/state.hpp>

#include <algorithm>
#include <array>
#include <atomic>
#include <optional>
#include <memory>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace nv::text_input_gtk {

namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::text_input::ControlledAnswer;
using nv::text_input::ControlledSelection;
using nv::text_input::ControlledText;
using nv::text_input::SelectionRequest;
using nv::text_input::TextInputSnapshot;
using nv::text_input::TextSelection;

class GtkTextInputComponent final : public GtkNativeViewComponent {
 public:
  struct Field {
    GtkTextInputComponent* owner = nullptr;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkWidget* placeholder_label = nullptr;
    GtkCssProvider* placeholder_css = nullptr;
    std::optional<uint32_t> placeholder_color_rgba;
    bool multiline = false;
    bool secure = false;
    bool disabled = false;
    bool read_only = false;
    bool blur_on_submit = false;
    bool listens_selection_change = false;
    bool listens_selection_rect = false;
    uint32_t spans_res = 0u;
    AppliedGtkSpans spans;
    GtkSignal changed, activate, cursor, bound, realize;
    GtkSignal inserted, deleted;  // on the `GtkEntry`'s delegate `GtkText`
    GtkEventController* key_ctrl = nullptr;
    GtkIMContext* im_context = nullptr;
    ControlledText text;
    ControlledSelection selection;
    nv::text_input::ControlledSelectionRect selection_rect;
    uint32_t current_rect_query_gen = 0u;
    EntryEditTrack edit;
    std::string preedit;
    bool composing = false;
    bool pending_change_after_compose = false;
    bool preedit_ended_awaiting_commit = false;
  };

  ~GtkTextInputComponent() override {
    comp_alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TEXT_INPUT_KEY; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::text_input::text_input_subtag(scene, index);
    bool is_search = false;
    if (const auto tbl = scene.find_table(host::Key64{NV_TABLE_TEXT_INPUT_KEY})) {
      if (const auto row = tbl->row_of_node(index)) {
        const host::RowRef r(&*tbl, *row, &NV_TABLE_TEXT_INPUT_DESC);
        is_search = r.bits(NV_TABLE_TEXT_INPUT_INPUT_KIND) == NV_INPUT_KIND_SEARCH;
      }
    }
    const GtkAccessibleRole role = resolve_role(scene, tables, index, is_search);
    return static_cast<uint16_t>(base | (static_cast<uint16_t>(role) << 8u));
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    spans_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                               full);
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      const bool multiline = (host::tag_subtag(it.tag) & 1u) != 0u;
      const auto role = static_cast<GtkAccessibleRole>((host::tag_subtag(it.tag) >> 8u) & 0xFFu);
      GtkWidget* w = nullptr;
      if (multiline) {
        w = GTK_WIDGET(g_object_new(GTK_TYPE_TEXT_VIEW, "accessible-role", role, nullptr));
        gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(w), GTK_WRAP_WORD_CHAR);
      } else {
        w = GTK_WIDGET(g_object_new(GTK_TYPE_ENTRY, "accessible-role", role, nullptr));
      }
      auto field = std::make_unique<Field>();
      field->owner = this;
      field->host = ctx.host;
      field->id = it.id;
      field->widget = w;
      field->multiline = multiline;
      if (multiline) {
        GtkWidget* ph = gtk_label_new("");
        gtk_widget_set_can_target(ph, FALSE);
        gtk_widget_set_halign(ph, GTK_ALIGN_START);
        gtk_widget_set_valign(ph, GTK_ALIGN_START);
        gtk_label_set_wrap(GTK_LABEL(ph), TRUE);
        gtk_widget_set_opacity(ph, 0.45);
        gtk_widget_set_visible(ph, FALSE);
        gtk_text_view_add_overlay(GTK_TEXT_VIEW(w), ph, 0, 0);
        field->placeholder_label = ph;
        GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(w));
        field->changed.connect(buf, "changed", host::to_gcallback(&on_buffer_changed), field.get());
        field->cursor.connect(buf, "mark-set", host::to_gcallback(&on_buffer_mark_set), field.get());
      } else {
        field->changed.connect(w, "changed", host::to_gcallback(&on_entry_changed), field.get());
        field->activate.connect(w, "activate", host::to_gcallback(&on_entry_activate), field.get());
        field->cursor.connect(w, "notify::cursor-position", host::to_gcallback(&on_entry_selection), field.get());
        field->bound.connect(w, "notify::selection-bound", host::to_gcallback(&on_entry_selection), field.get());
        // User edits run on the delegate `GtkText` (typing, paste, IME commit) or are forwarded
        // to it (`gtk_editable_insert_text` on the entry), so it sees every insert/delete.
        if (GtkEditable* del = gtk_editable_get_delegate(GTK_EDITABLE(w)); del != nullptr) {
          field->inserted.connect(del, "insert-text", host::to_gcallback(&on_delegate_insert), field.get());
          field->deleted.connect(del, "delete-text", host::to_gcallback(&on_delegate_delete), field.get());
        }
      }
      field->key_ctrl = gtk_event_controller_key_new();
      gtk_event_controller_set_propagation_phase(field->key_ctrl, GTK_PHASE_CAPTURE);
      g_signal_connect(field->key_ctrl, "key-pressed", host::to_gcallback(&on_key_pressed), field.get());
      g_signal_connect(field->key_ctrl, "key-released", host::to_gcallback(&on_key_released), field.get());
      gtk_widget_add_controller(w, field->key_ctrl);
      attach_im_context(*field);
      by_widget_[w] = field.get();
      fields_[it.id] = std::move(field);
      *it.handle = w;
      (void)scene; (void)tables;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_field(id);
    TextInputSnapshot snap;
    for (const auto& it : items) {
      auto fit = fields_.find(it.id);
      if (fit == fields_.end() || !fit->second) continue;
      Field& f = *fit->second;
      f.host = ctx.host;
      if (!nv::text_input::read_text_input_snapshot(scene, table, it.index, snap)) continue;

      bool disabled = false;
      if (const NvNodeRow* row = scene.row(it.index)) {
        if (const host::RowRef ir = tables.interaction.at(it.index, *row); ir.present()) {
          disabled = ir.boolean(NV_TABLE_INTERACTION_DISABLED);
        }
      }
      f.disabled = disabled;
      f.read_only = snap.read_only;
      f.blur_on_submit = snap.blur_on_submit;
      f.secure = snap.effective_secure();
      f.listens_selection_change = snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
      const bool wants_rect = snap.wants(NV_TEXT_INPUT_EVENT_SELECTION_RECT);
      if (!wants_rect && f.listens_selection_rect) f.selection_rect.on_unsubscribed();
      f.listens_selection_rect = wants_rect;
      f.spans_res = snap.spans_res;

      const GtkInputPurpose purpose = resolve_input_purpose(snap);
      if (!f.multiline) {
        GtkEntry* e = GTK_ENTRY(f.widget);
        gtk_entry_set_placeholder_text(e, snap.placeholder.empty() ? nullptr : snap.placeholder.c_str());
        gtk_entry_set_visibility(e, snap.effective_secure() ? FALSE : TRUE);
        gtk_entry_set_input_purpose(e, purpose);
        {
          // Shrinking max_length truncates and emits "changed": host write, not user edit.
          const auto write = f.text.host_write();
          gtk_entry_set_max_length(
              e, static_cast<int>(std::min<uint32_t>(snap.max_length, GTK_ENTRY_BUFFER_MAX_SIZE)));
        }
        gtk_editable_set_editable(GTK_EDITABLE(e), snap.read_only ? FALSE : TRUE);
      } else {
        gtk_text_view_set_input_purpose(GTK_TEXT_VIEW(f.widget), purpose);
        gtk_text_view_set_editable(GTK_TEXT_VIEW(f.widget), snap.read_only ? FALSE : TRUE);
        if (f.placeholder_label != nullptr) {
          gtk_label_set_text(GTK_LABEL(f.placeholder_label), snap.placeholder.c_str());
          update_gtk_multiline_placeholder(f.widget, f.placeholder_label);
        }
      }
      sync_gtk_placeholder_color(f.widget, f.placeholder_label, f.multiline, f.placeholder_css,
                                 f.placeholder_color_rgba, snap.placeholder_color_rgba);

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, snap.is_search());
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          s.placeholder = snap.placeholder;
          s.secure = snap.effective_secure();
          s.multiline = snap.effective_multiline();
          s.read_only = snap.read_only;
        });
      }

      if (disabled || snap.read_only) {
        if (std::exchange(f.composing, false) || std::exchange(f.preedit_ended_awaiting_commit, false)) {
          f.pending_change_after_compose = false;
          f.preedit.clear();
          if (ctx.host != nullptr) {
            const uint32_t id = f.id;
            NvGtkHost* h = ctx.host;
            h->defer_post_sync([h, id] {
              (void)h->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id,
                                                 NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
            });
          }
        }
      }

      const bool composing = f.composing || f.preedit_ended_awaiting_commit;
      bool written = false;
      if (!composing && f.text.app_published_with_gen_lazy(snap.value, snap.value_gen, [&] {
            return read_widget_text(f.widget, f.multiline);
          })) {
        const auto write = f.text.host_write();
        write_widget_text(f.widget, f.multiline, snap.value);
        written = true;
      }
      nv::text_input::sync_controlled_selection(
          f.selection, SelectionRequest{snap.selection_gen, {snap.selection_start, snap.selection_end}},
          composing, written, selection_io(f));
      if (!composing) sync_field_spans(f);
      if (written && f.multiline) update_gtk_multiline_placeholder(f.widget, f.placeholder_label);
      if (ctx.host != nullptr) {
        f.current_rect_query_gen = snap.rect_query_gen;
        const bool run_query = f.selection_rect.has_pending_query(snap.rect_query_gen);
        const bool run_live = wants_rect && gtk_widget_has_focus(f.widget);
        if (run_query || run_live) {
          const uint32_t id = f.id, qs = snap.rect_query_start, qe = snap.rect_query_end, qg = snap.rect_query_gen;
          const auto comp_alive = comp_alive_;
          ctx.host->defer_post_sync([this, comp_alive, id, run_query, run_live, qs, qe, qg] {
            if (!comp_alive->load(std::memory_order_acquire)) return;
            if (run_query) if (Field* cur = find_by_id(id)) emit_selection_rect(*cur, qs, qe, qg);
            if (run_live && comp_alive->load(std::memory_order_acquire)) emit_live_rect(id);
          });
        }
      }
    }
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    for (const auto& it : items) teardown_field(it.id);
  }

  bool focus(GtkNativeSyncContext&, GtkWidget*& widget) override {
    if (widget == nullptr) return false;
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void blur(GtkNativeSyncContext& ctx, GtkWidget*& widget) override {
    Field* f = find_by_widget(widget);
    if (f == nullptr) return;
    const uint32_t id = f->id;
    const bool was_composing =
        std::exchange(f->composing, false) || std::exchange(f->preedit_ended_awaiting_commit, false);
    const bool flush_edit = std::exchange(f->pending_change_after_compose, false);
    f->preedit.clear();
    if (was_composing && !flush_edit) nv::text_input::replay_pending_selection(f->selection, selection_io(*f));
    if (!was_composing || ctx.host == nullptr) return;
    if (ctx.host->is_syncing()) {
      NvGtkHost* h = ctx.host;
      h->defer_post_sync([h, id] {
        (void)h->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id,
                                           NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
      });
      return;
    }
    const auto alive = ctx.host->alive_token();
    (void)ctx.host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id,
                                              NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (!alive->load(std::memory_order_acquire)) return;
    if (Field* cur = find_by_id(id)) {
      if (flush_edit) edit_text(*cur, std::nullopt);
      if (alive->load(std::memory_order_acquire)) {
        if (Field* cur2 = find_by_id(id)) sync_field_spans(*cur2);
      }
    }
  }

  [[nodiscard]] bool captures_text_keys(GtkWidget* const& widget) const noexcept override { return widget != nullptr; }

  [[nodiscard]] bool is_composing(GtkWidget* const& widget) const noexcept override {
    const Field* f = find_by_widget(widget);
    return f != nullptr && f->composing;
  }

  void on_before_key(GtkNativeSyncContext&, GtkWidget*& widget) override {
    if (Field* f = find_by_widget(widget); f != nullptr && f->preedit_ended_awaiting_commit) {
      flush_pending_preedit_end(f->id);
    }
  }

  void clear() noexcept override {
    for (auto& [id, f] : fields_) {
      if (f) {
        clear_gtk_spans(f->widget, f->multiline, f->spans);
        disconnect_signals(*f);
      }
    }
    spans_cache_.clear();
    by_widget_.clear();
    fields_.clear();
  }

  [[nodiscard]] GtkIMContext* im_context_for(uint32_t node_id) const noexcept {
    const auto it = fields_.find(node_id);
    return it != fields_.end() && it->second ? it->second->im_context : nullptr;
  }

 private:
  [[nodiscard]] Field* find_by_id(uint32_t id) noexcept {
    return nv::text_input::find_unique_ptr(fields_, id);
  }

  [[nodiscard]] Field* find_by_widget(const GtkWidget* w) const noexcept {
    if (w == nullptr) return nullptr;
    const auto it = by_widget_.find(const_cast<GtkWidget*>(w));
    return it != by_widget_.end() ? it->second : nullptr;
  }

  void disconnect_signals(Field& f) noexcept {
    if (f.key_ctrl != nullptr) {
      g_signal_handlers_disconnect_by_data(f.key_ctrl, &f);
      if (f.widget != nullptr) gtk_widget_remove_controller(f.widget, f.key_ctrl);
      f.key_ctrl = nullptr;
    }
    if (f.im_context != nullptr) {
      g_signal_handlers_disconnect_by_data(f.im_context, &f);
      g_object_unref(f.im_context);
      f.im_context = nullptr;
    }
    for (GtkSignal* sig : {&f.changed, &f.activate, &f.cursor, &f.bound, &f.realize, &f.inserted, &f.deleted}) sig->disconnect();
    f.edit.reset(); f.composing = false; f.pending_change_after_compose = false; f.preedit_ended_awaiting_commit = false; f.preedit.clear();
  }

  void teardown_field(uint32_t id) {
    spans_cache_.erase(id);
    const auto it = fields_.find(id);
    if (it == fields_.end()) return;
    if (it->second) {
      if (it->second->placeholder_css != nullptr) {
        GtkWidget* target = it->second->multiline ? it->second->placeholder_label : it->second->widget;
        clear_gtk_placeholder_css(target, it->second->placeholder_css);
      }
      clear_gtk_spans(it->second->widget, it->second->multiline, it->second->spans);
      by_widget_.erase(it->second->widget);
      disconnect_signals(*it->second);
    }
    fields_.erase(it);
  }

  void sync_field_spans(Field& f) {
    if (f.spans_res == 0u && !f.spans.active) return;
    const std::string displayed = read_widget_text(f.widget, f.multiline);
    apply_gtk_spans(f.widget, f.multiline, f.secure, f.composing || f.preedit_ended_awaiting_commit, f.spans_res,
                    spans_cache_.find(f.id), displayed, f.spans);
  }

  void attach_im_context(Field& f) {
    if (f.im_context != nullptr || f.widget == nullptr) return;
    GtkIMContext* im = find_widget_im_context(f.widget, f.multiline);
    if (im == nullptr) {
      if (!f.realize.connected()) f.realize.connect(f.widget, "realize", host::to_gcallback(&on_realize), &f);
      return;
    }
    f.realize.disconnect();
    f.im_context = GTK_IM_CONTEXT(g_object_ref(im));
    g_signal_connect(f.im_context, "preedit-start", host::to_gcallback(&on_im_preedit_start), &f);
    g_signal_connect(f.im_context, "preedit-changed", host::to_gcallback(&on_im_preedit_changed), &f);
    g_signal_connect(f.im_context, "preedit-end", host::to_gcallback(&on_im_preedit_end), &f);
    g_signal_connect(f.im_context, "commit", host::to_gcallback(&on_im_commit), &f);
  }

  [[nodiscard]] static GtkSelectionIo selection_io(Field& f) noexcept {
    return GtkSelectionIo{f.widget, f.multiline, f.text};
  }

  /// Dispatches `Change` for the widget's text with the post-edit selection (`caret_chars`: the
  /// caret an insertion leaves, known before `GtkText` moves it).
  void edit_text(Field& f, std::optional<int> caret_chars) {
    if (f.host == nullptr) return;
    const std::string current = read_widget_text(f.widget, f.multiline);
    TextSelection sel = read_gtk_selection(f.widget, f.multiline, current);
    if (caret_chars) {
      const auto caret = static_cast<uint32_t>(
          nv::text_input::char_index_to_utf8_byte(current, static_cast<size_t>(*caret_chars)));
      sel = TextSelection{caret, caret};
    }
    const uint32_t id = f.id;
    NvGtkHost* host = f.host;
    const auto alive = host->alive_token();
    (void)nv::text_input::dispatch_controlled_edit<Field>(
        f, f.text, f.selection, current, sel,
        [&](std::string_view sent, const std::array<uint32_t, 6>& payload) {
          return host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_CHANGE, sent, 0u,
                                                 payload);
        },
        [&]() -> ControlledAnswer<Field> {
          if (!alive->load(std::memory_order_acquire) || host->is_paired()) return {};
          Field* cur = find_by_id(id);
          if (cur == nullptr) return {};
          return {cur, &cur->text, &cur->selection, cur->text.app_value()};
        },
        [](Field& dst, std::string_view value) { write_widget_text(dst.widget, dst.multiline, value); },
        &selection_io);
    if (alive->load(std::memory_order_acquire) && comp_alive_->load(std::memory_order_acquire)) emit_live_rect(id);
  }
  void emit_live_rect(uint32_t id) {
    if (Field* cur = find_by_id(id); cur != nullptr && cur->listens_selection_rect)
      emit_selection_rect(*cur, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
  }

  void emit_selection_rect(Field& f, uint32_t qstart, uint32_t qend, uint32_t qgen) {
    if (f.host == nullptr || f.widget == nullptr) return;
    if (qgen == 0u ? !f.listens_selection_rect : (qgen != f.current_rect_query_gen || !f.selection_rect.has_pending_query(qgen))) return;
    const std::string displayed = read_widget_text(f.widget, f.multiline);
    const auto live_sel = read_gtk_selection(f.widget, f.multiline, displayed);
    const auto q = nv::text_input::resolve_rect_query(displayed, qstart, qend, qgen, live_sel);
    const auto rect = measure_gtk_selection_rect(f.widget, f.host->root_widget(), f.multiline, displayed, q.lo, q.hi, f.composing, qgen);
    if (!rect || !f.selection_rect.should_emit(*rect)) return;
    const uint32_t id = f.id, prev_gen = f.selection_rect.last_query_gen();
    if (qgen != 0u) f.selection_rect.ack_query(qgen);
    const auto host_alive = f.host->alive_token(), comp_alive = comp_alive_;
    const bool ok = f.host->dispatch_table_event_ok(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SELECTION_RECT,
                                                    nv::text_input::encode_selection_rect_payload(*rect));
    if (!ok && host_alive->load(std::memory_order_acquire) && comp_alive->load(std::memory_order_acquire)) {
      if (Field* cur = find_by_id(id)) {
        if (qgen != 0u && cur->selection_rect.last_query_gen() == qgen) cur->selection_rect.restore_query_gen(prev_gen);
        else if (qgen == 0u) cur->selection_rect.on_unsubscribed();
      }
    }
  }

  void handle_selection_changed(Field& f) {
    if (f.text.writing() || f.composing || f.preedit_ended_awaiting_commit || f.host == nullptr ||
        f.host->is_syncing()) {
      return;
    }
    const std::string displayed = read_widget_text(f.widget, f.multiline);
    if (f.edit.edit_unreported(displayed)) return;  // the coming `Change` carries this selection
    const uint32_t id = f.id;
    const auto host_alive = f.host->alive_token();
    const auto comp_alive = comp_alive_;
    if (f.listens_selection_change) {
      const auto sel = read_gtk_selection(f.widget, f.multiline, displayed);
      if (f.selection.on_host_selection(sel)) {
        (void)f.host->dispatch_table_event(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE,
                                           nv::text_input::encode_selection_payload(sel));
        if (!host_alive->load(std::memory_order_acquire) || !comp_alive->load(std::memory_order_acquire)) return;
      }
    }
    emit_live_rect(id);
  }

  void flush_pending_preedit_end(uint32_t id) {
    Field* f = find_by_id(id);
    if (f == nullptr || !std::exchange(f->preedit_ended_awaiting_commit, false)) return;
    const bool flush_edit = std::exchange(f->pending_change_after_compose, false);
    if (!flush_edit) nv::text_input::replay_pending_selection(f->selection, selection_io(*f));  // cancelled
    NvGtkHost* host = f->host;
    if (host == nullptr) return;
    const auto alive = host->alive_token();
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (!alive->load(std::memory_order_acquire)) return;
    if (Field* cur = find_by_id(id)) {
      if (flush_edit) edit_text(*cur, std::nullopt);
      if (alive->load(std::memory_order_acquire)) {
        if (Field* cur2 = find_by_id(id)) sync_field_spans(*cur2);
      }
    }
  }

  void handle_changed(Field& f) {
    const std::optional<int> caret = f.multiline ? std::nullopt : f.edit.take_caret(read_widget_text(f.widget, f.multiline));
    if (f.text.writing()) return;
    if (f.composing || f.preedit_ended_awaiting_commit) { f.pending_change_after_compose = true; return; }
    edit_text(f, caret);
  }

  void handle_activate(Field& f) {
    if (f.host == nullptr) return;
    const uint32_t id = f.id;
    const auto alive = f.host->alive_token(), comp = comp_alive_;
    (void)f.host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_SUBMIT, read_widget_text(f.widget, f.multiline));
    if (!alive->load(std::memory_order_acquire) || !comp->load(std::memory_order_acquire)) return;
    if (Field* cur = find_by_id(id); cur != nullptr && !cur->multiline && cur->blur_on_submit && cur->widget != nullptr && gtk_widget_has_focus(cur->widget)) {
      if (GtkRoot* root = gtk_widget_get_root(cur->widget); root != nullptr && GTK_IS_WINDOW(root)) gtk_window_set_focus(GTK_WINDOW(root), nullptr);
    }
  }

  void handle_im_preedit_start(Field& f) {
    if (f.composing || f.disabled || f.read_only || f.host == nullptr) return;
    const uint32_t id = f.id;
    NvGtkHost* host = f.host;
    const auto alive = host->alive_token();
    Field* target = &f;
    if (f.preedit_ended_awaiting_commit) {
      flush_pending_preedit_end(id);
      if (!alive->load(std::memory_order_acquire)) return;
      target = find_by_id(id);
      if (target == nullptr) return;
    }
    target->composing = true; target->pending_change_after_compose = false; target->preedit.clear();
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_START, {});
  }

  void handle_im_preedit_changed(Field& f) {
    if (f.im_context == nullptr || f.disabled || f.read_only || f.host == nullptr) return;
    gchar* raw = nullptr;
    gtk_im_context_get_preedit_string(f.im_context, &raw, nullptr, nullptr);
    const std::string preedit = raw != nullptr ? raw : "";
    g_free(raw);
    const uint32_t id = f.id;
    NvGtkHost* host = f.host;
    const auto alive = host->alive_token();
    if (!preedit.empty() && !f.composing) {
      Field* cur0 = &f;
      if (f.preedit_ended_awaiting_commit) {
        flush_pending_preedit_end(id);
        if (!alive->load(std::memory_order_acquire)) return;
        cur0 = find_by_id(id);
        if (cur0 == nullptr) return;
      }
      cur0->composing = true; cur0->pending_change_after_compose = false;
      (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_START, {});
      if (!alive->load(std::memory_order_acquire)) return;
      Field* cur = find_by_id(id);
      if (cur == nullptr) return;
      cur->preedit = preedit;
      (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit);
      if (alive->load(std::memory_order_acquire) && comp_alive_->load(std::memory_order_acquire)) emit_live_rect(id);
      return;
    }
    if (f.composing) {
      f.preedit = preedit;
      (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit);
      if (alive->load(std::memory_order_acquire) && comp_alive_->load(std::memory_order_acquire)) emit_live_rect(id);
    }
  }

  void handle_im_preedit_end(Field& f) {
    if (!f.composing || f.host == nullptr) return;
    const uint32_t id = f.id;
    f.composing = false; f.preedit_ended_awaiting_commit = true; f.preedit.clear();
    struct PendingCancel { std::shared_ptr<std::atomic<bool>> alive, comp_alive; GtkTextInputComponent* self; uint32_t node_id; };
    auto* pending = new PendingCancel{f.host->alive_token(), comp_alive_, this, id};
    g_idle_add_full(G_PRIORITY_HIGH_IDLE, [](gpointer data) -> gboolean {
      auto* p = static_cast<PendingCancel*>(data);
      if (p->alive->load(std::memory_order_acquire) && p->comp_alive->load(std::memory_order_acquire)) p->self->flush_pending_preedit_end(p->node_id);
      return G_SOURCE_REMOVE;
    }, pending, [](gpointer data) { delete static_cast<PendingCancel*>(data); });
  }

  void handle_im_commit(Field& f, const char* text) {
    const bool was_composing = std::exchange(f.composing, false);
    const bool after_preedit_end = std::exchange(f.preedit_ended_awaiting_commit, false);
    if (!was_composing && !after_preedit_end) return;
    const uint32_t id = f.id;
    const bool flush_edit = std::exchange(f.pending_change_after_compose, false);
    f.preedit.clear();
    if (!flush_edit) nv::text_input::replay_pending_selection(f.selection, selection_io(f));  // nothing committed
    NvGtkHost* host = f.host;
    if (host == nullptr) return;
    const auto alive = host->alive_token();
    (void)host->dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, id, NV_TEXT_INPUT_EVENT_COMPOSITION_END, text != nullptr ? text : "");
    if (!alive->load(std::memory_order_acquire)) return;
    if (Field* cur = find_by_id(id)) {
      if (flush_edit) edit_text(*cur, std::nullopt);
      if (alive->load(std::memory_order_acquire)) if (Field* cur2 = find_by_id(id)) sync_field_spans(*cur2);
    }
  }

  static gboolean on_key_pressed(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state, gpointer d) {
    auto* f = static_cast<Field*>(d);
    if (f == nullptr || f->host == nullptr) return FALSE;
    const auto alive = f->host->alive_token(), comp = f->owner->comp_alive_;
    const uint32_t id = f->id;
    if (f->preedit_ended_awaiting_commit) {
      f->owner->flush_pending_preedit_end(id);
      if (!alive->load(std::memory_order_acquire) || !comp->load(std::memory_order_acquire)) return TRUE;
      if ((f = f->owner->find_by_id(id)) == nullptr || f->host == nullptr) return TRUE;
    }
    return f->host->dispatch_native_text_key(id, true, keyval, keycode, state, f->composing,
                                             ctrl ? gtk_event_controller_get_current_event(GTK_EVENT_CONTROLLER(ctrl)) : nullptr) ? TRUE : FALSE;
  }
  static void on_key_released(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state, gpointer d) {
    auto* f = static_cast<Field*>(d);
    if (f == nullptr || f->host == nullptr) return;
    (void)f->host->dispatch_native_text_key(f->id, false, keyval, keycode, state, f->composing,
                                            ctrl ? gtk_event_controller_get_current_event(GTK_EVENT_CONTROLLER(ctrl)) : nullptr);
  }
  static void on_entry_changed(GtkEditable*, gpointer d) { static_cast<Field*>(d)->owner->handle_changed(*static_cast<Field*>(d)); }
  static void on_buffer_changed(GtkTextBuffer*, gpointer d) { auto* f = static_cast<Field*>(d); update_gtk_multiline_placeholder(f->widget, f->placeholder_label); f->owner->handle_changed(*f); }
  static void on_delegate_insert(GtkEditable* ed, const char*, int, int* pos, gpointer d) { if (auto* f = static_cast<Field*>(d); !f->text.writing() && pos) f->edit.on_insert(ed, *pos); }
  static void on_delegate_delete(GtkEditable* ed, int, int, gpointer d) { if (auto* f = static_cast<Field*>(d); !f->text.writing()) f->edit.on_delete(ed); }
  static void on_entry_activate(GtkEntry*, gpointer d) { static_cast<Field*>(d)->owner->handle_activate(*static_cast<Field*>(d)); }
  static void on_entry_selection(GObject*, GParamSpec*, gpointer d) { static_cast<Field*>(d)->owner->handle_selection_changed(*static_cast<Field*>(d)); }
  static void on_buffer_mark_set(GtkTextBuffer* buf, const GtkTextIter*, GtkTextMark* mark, gpointer d) {
    if (mark == gtk_text_buffer_get_insert(buf) || mark == gtk_text_buffer_get_selection_bound(buf)) static_cast<Field*>(d)->owner->handle_selection_changed(*static_cast<Field*>(d));
  }
  static void on_realize(GtkWidget*, gpointer d) { static_cast<Field*>(d)->owner->attach_im_context(*static_cast<Field*>(d)); }
  static void on_im_preedit_start(GtkIMContext*, gpointer d) { static_cast<Field*>(d)->owner->handle_im_preedit_start(*static_cast<Field*>(d)); }
  static void on_im_preedit_changed(GtkIMContext*, gpointer d) { static_cast<Field*>(d)->owner->handle_im_preedit_changed(*static_cast<Field*>(d)); }
  static void on_im_preedit_end(GtkIMContext*, gpointer d) { static_cast<Field*>(d)->owner->handle_im_preedit_end(*static_cast<Field*>(d)); }
  static void on_im_commit(GtkIMContext*, const char* t, gpointer d) { static_cast<Field*>(d)->owner->handle_im_commit(*static_cast<Field*>(d), t); }

  std::shared_ptr<std::atomic<bool>> comp_alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::text_input::TextInputSpansCache spans_cache_;
  std::unordered_map<uint32_t, std::unique_ptr<Field>> fields_;
  std::unordered_map<GtkWidget*, Field*> by_widget_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_text_input_component() {
  return std::make_unique<GtkTextInputComponent>();
}

GtkIMContext* im_context_for_node(const NvGtkHost& host, uint32_t node_id) noexcept {
  auto* comp = dynamic_cast<const GtkTextInputComponent*>(
      host.components().find_native_by_key(NV_TABLE_TEXT_INPUT_KEY));
  return comp != nullptr ? comp->im_context_for(node_id) : nullptr;
}

}  // namespace nv::text_input_gtk
