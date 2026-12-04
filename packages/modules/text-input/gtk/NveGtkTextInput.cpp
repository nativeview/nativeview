// `nve.text_input` GTK4 `NativeViewComponent` plugin (`GtkEntry` / `GtkTextView`).
#include <nve/text_input/gtk/text_input_component.hpp>

#include <nve/text_input/controlled_text.hpp>
#include <nve/text_input/nve_text_input_tables.generated.h>
#include <nve/text_input/text_input_hints.hpp>
#include <nve/text_input/text_input_state.hpp>

#include <algorithm>
#include <atomic>
#include <memory>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace nve::text_input_gtk {

namespace {

using nve::gtk::GtkNativeSyncContext;
using nve::gtk::GtkNativeViewComponent;
using nve::gtk::GtkNodeSemantics;
using nve::gtk::NveGtkHost;
using nve::text_input::ControlledAnswer;
using nve::text_input::ControlledText;
using nve::text_input::TextInputSnapshot;

GtkAccessibleRole resolve_role(const host::SceneReader& scene, const host::SceneTables& tables,
                               uint32_t index, bool is_search) noexcept {
  if (const NveNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      if (const auto r = a.opt_bits(NVE_TABLE_ACCESSIBILITY_ROLE)) {
        return nve::gtk::aria_role_to_gtk(static_cast<uint8_t>(*r));
      }
    }
  }
  return is_search ? GTK_ACCESSIBLE_ROLE_SEARCH_BOX : GTK_ACCESSIBLE_ROLE_TEXT_BOX;
}

GtkIMContext* find_widget_im_context(GtkWidget* widget, bool multiline) noexcept {
  if (widget == nullptr) return nullptr;
  GtkWidget* owner = widget;
  if (!multiline) {
    if (GtkEditable* del = gtk_editable_get_delegate(GTK_EDITABLE(widget)); del != nullptr && GTK_IS_WIDGET(del)) {
      owner = GTK_WIDGET(del);
    }
  }
  GListModel* controllers = gtk_widget_observe_controllers(owner);
  if (controllers == nullptr) return nullptr;
  GtkIMContext* found = nullptr;
  const guint n = g_list_model_get_n_items(controllers);
  for (guint i = 0u; i < n; ++i) {
    gpointer item = g_list_model_get_item(controllers, i);
    if (item != nullptr) {
      if (GTK_IS_EVENT_CONTROLLER_KEY(item)) {
        if (GtkIMContext* im = gtk_event_controller_key_get_im_context(GTK_EVENT_CONTROLLER_KEY(item))) {
          found = im;
        }
      }
      g_object_unref(item);
      if (found != nullptr) break;
    }
  }
  g_object_unref(controllers);
  return found;
}

std::string read_widget_text(GtkWidget* widget, bool multiline) {
  if (widget == nullptr) return {};
  if (multiline) {
    GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(widget));
    GtkTextIter start, end;
    gtk_text_buffer_get_bounds(buf, &start, &end);
    gchar* raw = gtk_text_buffer_get_text(buf, &start, &end, FALSE);
    std::string out = raw != nullptr ? raw : "";
    g_free(raw);
    return out;
  }
  const char* raw = gtk_editable_get_text(GTK_EDITABLE(widget));
  return raw != nullptr ? raw : "";
}

void write_widget_text(GtkWidget* widget, bool multiline, std::string_view text) {
  if (widget == nullptr) return;
  const std::string value(text);
  if (multiline) {
    gtk_text_buffer_set_text(gtk_text_view_get_buffer(GTK_TEXT_VIEW(widget)), value.c_str(), -1);
  } else {
    gtk_editable_set_text(GTK_EDITABLE(widget), value.c_str());
  }
}

class GtkTextInputComponent final : public GtkNativeViewComponent {
 public:
  struct Field {
    GtkTextInputComponent* owner = nullptr;
    NveGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    bool multiline = false;
    bool disabled = false;
    bool read_only = false;
    gulong changed_handler = 0u;
    gulong activate_handler = 0u;
    gulong realize_handler = 0u;
    GtkIMContext* im_context = nullptr;
    ControlledText text;
    std::string preedit;
    bool composing = false;
    bool pending_change_after_compose = false;
    bool preedit_ended_awaiting_commit = false;
  };

  ~GtkTextInputComponent() override {
    comp_alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_TEXT_INPUT_KEY; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nve::text_input::text_input_subtag(scene, index, false);
    bool is_search = false;
    if (const auto tbl = scene.find_table(host::Key64{NVE_TABLE_TEXT_INPUT_KEY})) {
      if (const auto row = tbl->row_of_node(index)) {
        const host::RowRef r(&*tbl, *row, &NVE_TABLE_TEXT_INPUT_DESC);
        is_search = r.bits(NVE_TABLE_TEXT_INPUT_INPUT_KIND) == NVE_INPUT_KIND_SEARCH;
      }
    }
    const GtkAccessibleRole role = resolve_role(scene, tables, index, is_search);
    return static_cast<uint16_t>(base | (static_cast<uint16_t>(role) << 8u));
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                   std::span<host::MountItem<GtkWidget*>> items) override {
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
        field->changed_handler = g_signal_connect(gtk_text_view_get_buffer(GTK_TEXT_VIEW(w)), "changed",
                                                  host::to_gcallback(&on_buffer_changed), field.get());
      } else {
        field->changed_handler = g_signal_connect(w, "changed", host::to_gcallback(&on_entry_changed), field.get());
        field->activate_handler = g_signal_connect(w, "activate", host::to_gcallback(&on_entry_activate), field.get());
      }
      attach_im_context(*field);
      by_widget_[w] = field.get();
      fields_[it.id] = std::move(field);
      *it.handle = w;
      (void)scene;
      (void)tables;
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
      if (!nve::text_input::read_text_input_snapshot(scene, table, it.index, snap)) continue;

      bool disabled = false;
      if (const NveNodeRow* row = scene.row(it.index)) {
        if (const host::RowRef ir = tables.interaction.at(it.index, *row); ir.present()) {
          disabled = ir.boolean(NVE_TABLE_INTERACTION_DISABLED);
        }
      }
      f.disabled = disabled;
      f.read_only = snap.read_only;

      if (!f.multiline) {
        GtkEntry* e = GTK_ENTRY(f.widget);
        gtk_entry_set_placeholder_text(e, snap.placeholder.empty() ? nullptr : snap.placeholder.c_str());
        gtk_entry_set_visibility(e, snap.effective_secure() ? FALSE : TRUE);
        {
          // Shrinking max_length truncates and emits "changed": host write, not user edit.
          const auto write = f.text.host_write();
          gtk_entry_set_max_length(
              e, static_cast<int>(std::min<uint32_t>(snap.max_length, GTK_ENTRY_BUFFER_MAX_SIZE)));
        }
        gtk_editable_set_editable(GTK_EDITABLE(e), snap.read_only ? FALSE : TRUE);
      } else {
        gtk_text_view_set_editable(GTK_TEXT_VIEW(f.widget), snap.read_only ? FALSE : TRUE);
      }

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
            NveGtkHost* h = ctx.host;
            h->defer_post_sync([h, id] {
              (void)h->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                                 NVE_TEXT_INPUT_EVENT_COMPOSITION_END, {});
            });
          }
        }
      }

      if (!f.composing && !f.preedit_ended_awaiting_commit) {
        if (f.text.app_published_with_gen_lazy(snap.value, snap.value_gen,
                                               [&] { return read_widget_text(f.widget, f.multiline); })) {
          const auto write = f.text.host_write();
          write_widget_text(f.widget, f.multiline, snap.value);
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
    if (!was_composing || ctx.host == nullptr) return;
    if (ctx.host->is_syncing()) {
      NveGtkHost* h = ctx.host;
      h->defer_post_sync([h, id] {
        (void)h->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                           NVE_TEXT_INPUT_EVENT_COMPOSITION_END, {});
      });
      return;
    }
    const auto alive = ctx.host->alive_token();
    (void)ctx.host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                              NVE_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (!flush_edit || !alive->load(std::memory_order_acquire)) return;
    if (Field* cur = find_by_id(id)) edit_text(*cur);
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
      if (f) disconnect_signals(*f);
    }
    by_widget_.clear();
    fields_.clear();
  }

  [[nodiscard]] GtkIMContext* im_context_for(uint32_t node_id) const noexcept {
    const auto it = fields_.find(node_id);
    return it != fields_.end() && it->second ? it->second->im_context : nullptr;
  }

 private:
  [[nodiscard]] Field* find_by_id(uint32_t id) noexcept {
    const auto it = fields_.find(id);
    return it != fields_.end() ? it->second.get() : nullptr;
  }

  [[nodiscard]] Field* find_by_widget(const GtkWidget* w) const noexcept {
    if (w == nullptr) return nullptr;
    const auto it = by_widget_.find(const_cast<GtkWidget*>(w));
    return it != by_widget_.end() ? it->second : nullptr;
  }

  void disconnect_signals(Field& f) noexcept {
    if (f.realize_handler != 0u && f.widget != nullptr) {
      g_signal_handler_disconnect(f.widget, f.realize_handler);
      f.realize_handler = 0u;
    }
    if (f.im_context != nullptr) {
      g_signal_handlers_disconnect_by_data(f.im_context, &f);
      g_object_unref(f.im_context);
      f.im_context = nullptr;
    }
    if (f.changed_handler != 0u && f.widget != nullptr) {
      GObject* source = f.multiline ? G_OBJECT(gtk_text_view_get_buffer(GTK_TEXT_VIEW(f.widget))) : G_OBJECT(f.widget);
      g_signal_handler_disconnect(source, f.changed_handler);
      f.changed_handler = 0u;
    }
    if (f.activate_handler != 0u && f.widget != nullptr) {
      g_signal_handler_disconnect(f.widget, f.activate_handler);
      f.activate_handler = 0u;
    }
    f.composing = false;
    f.pending_change_after_compose = false;
    f.preedit_ended_awaiting_commit = false;
    f.preedit.clear();
  }

  void teardown_field(uint32_t id) {
    const auto it = fields_.find(id);
    if (it == fields_.end()) return;
    if (it->second) {
      by_widget_.erase(it->second->widget);
      disconnect_signals(*it->second);
    }
    fields_.erase(it);
  }

  void attach_im_context(Field& f) {
    if (f.im_context != nullptr || f.widget == nullptr) return;
    GtkIMContext* im = find_widget_im_context(f.widget, f.multiline);
    if (im == nullptr) {
      if (f.realize_handler == 0u) {
        f.realize_handler = g_signal_connect(f.widget, "realize", host::to_gcallback(&on_realize), &f);
      }
      return;
    }
    if (f.realize_handler != 0u) {
      g_signal_handler_disconnect(f.widget, f.realize_handler);
      f.realize_handler = 0u;
    }
    f.im_context = GTK_IM_CONTEXT(g_object_ref(im));
    g_signal_connect(f.im_context, "preedit-start", host::to_gcallback(&on_im_preedit_start), &f);
    g_signal_connect(f.im_context, "preedit-changed", host::to_gcallback(&on_im_preedit_changed), &f);
    g_signal_connect(f.im_context, "preedit-end", host::to_gcallback(&on_im_preedit_end), &f);
    g_signal_connect(f.im_context, "commit", host::to_gcallback(&on_im_commit), &f);
  }

  void edit_text(Field& f) {
    if (f.host == nullptr) return;
    const std::string current = read_widget_text(f.widget, f.multiline);
    const uint32_t id = f.id;
    NveGtkHost* host = f.host;
    const auto alive = host->alive_token();
    (void)nve::text_input::dispatch_controlled_edit<Field>(
        f.text, current,
        [&](std::string_view sent) {
          return host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                                 NVE_TEXT_INPUT_EVENT_CHANGE, sent);
        },
        [&]() -> ControlledAnswer<Field> {
          if (!alive->load(std::memory_order_acquire) || host->is_paired()) return {};
          Field* cur = find_by_id(id);
          if (cur == nullptr) return {};
          return {cur, &cur->text, cur->text.app_value()};
        },
        [](Field& dst, std::string_view value) { write_widget_text(dst.widget, dst.multiline, value); });
  }

  void flush_pending_preedit_end(uint32_t id) {
    Field* f = find_by_id(id);
    if (f == nullptr || !std::exchange(f->preedit_ended_awaiting_commit, false)) return;
    const bool flush_edit = std::exchange(f->pending_change_after_compose, false);
    NveGtkHost* host = f->host;
    if (host == nullptr) return;
    const auto alive = host->alive_token();
    (void)host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id, NVE_TEXT_INPUT_EVENT_COMPOSITION_END, {});
    if (!flush_edit || !alive->load(std::memory_order_acquire)) return;
    if (Field* cur = find_by_id(id)) edit_text(*cur);
  }

  void handle_changed(Field& f) {
    if (f.text.writing()) return;
    if (f.composing || f.preedit_ended_awaiting_commit) {
      f.pending_change_after_compose = true;
      return;
    }
    edit_text(f);
  }

  void handle_activate(Field& f) {
    if (f.host == nullptr) return;
    (void)f.host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, f.id, NVE_TEXT_INPUT_EVENT_SUBMIT,
                                            read_widget_text(f.widget, f.multiline));
  }

  void handle_im_preedit_start(Field& f) {
    if (f.composing || f.disabled || f.read_only || f.host == nullptr) return;
    const uint32_t id = f.id;
    NveGtkHost* host = f.host;
    const auto alive = host->alive_token();
    if (f.preedit_ended_awaiting_commit) {
      flush_pending_preedit_end(id);
      if (!alive->load(std::memory_order_acquire)) return;
      Field* cur = find_by_id(id);
      if (cur == nullptr) return;
      cur->composing = true;
      cur->pending_change_after_compose = false;
      cur->preedit.clear();
      (void)host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                            NVE_TEXT_INPUT_EVENT_COMPOSITION_START, {});
      return;
    }
    f.composing = true;
    f.pending_change_after_compose = false;
    f.preedit.clear();
    (void)host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                          NVE_TEXT_INPUT_EVENT_COMPOSITION_START, {});
  }

  void handle_im_preedit_changed(Field& f) {
    if (f.im_context == nullptr || f.disabled || f.read_only || f.host == nullptr) return;
    gchar* raw = nullptr;
    gtk_im_context_get_preedit_string(f.im_context, &raw, nullptr, nullptr);
    const std::string preedit = raw != nullptr ? raw : "";
    g_free(raw);

    const uint32_t id = f.id;
    NveGtkHost* host = f.host;
    const auto alive = host->alive_token();
    if (!preedit.empty() && !f.composing) {
      if (f.preedit_ended_awaiting_commit) {
        flush_pending_preedit_end(id);
        if (!alive->load(std::memory_order_acquire)) return;
        Field* cur0 = find_by_id(id);
        if (cur0 == nullptr) return;
        cur0->composing = true;
        cur0->pending_change_after_compose = false;
      } else {
        f.composing = true;
        f.pending_change_after_compose = false;
      }
      (void)host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                            NVE_TEXT_INPUT_EVENT_COMPOSITION_START, {});
      if (!alive->load(std::memory_order_acquire)) return;
      Field* cur = find_by_id(id);
      if (cur == nullptr) return;
      cur->preedit = preedit;
      (void)host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                            NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit);
      return;
    }
    if (f.composing) {
      f.preedit = preedit;
      (void)host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                            NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, preedit);
    }
  }

  void handle_im_preedit_end(Field& f) {
    if (!f.composing || f.host == nullptr) return;
    const uint32_t id = f.id;
    f.composing = false;
    f.preedit_ended_awaiting_commit = true;
    f.preedit.clear();
    struct PendingCancel {
      std::shared_ptr<std::atomic<bool>> alive;
      std::shared_ptr<std::atomic<bool>> comp_alive;
      GtkTextInputComponent* self = nullptr;
      uint32_t node_id = 0u;
    };
    auto* pending = new PendingCancel{f.host->alive_token(), comp_alive_, this, id};
    g_idle_add_full(
        G_PRIORITY_HIGH_IDLE,
        [](gpointer data) -> gboolean {
          auto* p = static_cast<PendingCancel*>(data);
          if (p->alive->load(std::memory_order_acquire) && p->comp_alive->load(std::memory_order_acquire)) {
            p->self->flush_pending_preedit_end(p->node_id);
          }
          return G_SOURCE_REMOVE;
        },
        pending, [](gpointer data) { delete static_cast<PendingCancel*>(data); });
  }

  void handle_im_commit(Field& f, const char* text) {
    const bool was_composing = std::exchange(f.composing, false);
    const bool after_preedit_end = std::exchange(f.preedit_ended_awaiting_commit, false);
    if (!was_composing && !after_preedit_end) return;
    const uint32_t id = f.id;
    const bool flush_edit = std::exchange(f.pending_change_after_compose, false);
    f.preedit.clear();
    NveGtkHost* host = f.host;
    if (host == nullptr) return;
    const auto alive = host->alive_token();
    const std::string committed = text != nullptr ? text : "";
    (void)host->dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, id,
                                          NVE_TEXT_INPUT_EVENT_COMPOSITION_END, committed);
    if (!flush_edit || !alive->load(std::memory_order_acquire)) return;
    if (Field* cur = find_by_id(id)) edit_text(*cur);
  }

  static void on_entry_changed(GtkEditable*, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->handle_changed(*f);
  }
  static void on_buffer_changed(GtkTextBuffer*, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->handle_changed(*f);
  }
  static void on_entry_activate(GtkEntry*, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->handle_activate(*f);
  }
  static void on_realize(GtkWidget*, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->attach_im_context(*f);
  }
  static void on_im_preedit_start(GtkIMContext*, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->handle_im_preedit_start(*f);
  }
  static void on_im_preedit_changed(GtkIMContext*, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->handle_im_preedit_changed(*f);
  }
  static void on_im_preedit_end(GtkIMContext*, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->handle_im_preedit_end(*f);
  }
  static void on_im_commit(GtkIMContext*, const char* text, gpointer data) {
    auto* f = static_cast<Field*>(data);
    f->owner->handle_im_commit(*f, text);
  }

  std::shared_ptr<std::atomic<bool>> comp_alive_ = std::make_shared<std::atomic<bool>>(true);
  std::unordered_map<uint32_t, std::unique_ptr<Field>> fields_;
  std::unordered_map<GtkWidget*, Field*> by_widget_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_text_input_component() {
  return std::make_unique<GtkTextInputComponent>();
}

GtkIMContext* im_context_for_node(const NveGtkHost& host, uint32_t node_id) noexcept {
  auto* comp = dynamic_cast<const GtkTextInputComponent*>(
      host.components().find_native_by_key(NVE_TABLE_TEXT_INPUT_KEY));
  return comp != nullptr ? comp->im_context_for(node_id) : nullptr;
}

}  // namespace nve::text_input_gtk
