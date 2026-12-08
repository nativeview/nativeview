// Standalone GTK4 showcase for `nativeview-text-input` (`nv::text_input_gtk` on `NvGtkHost`).
#include <nv/gtk/host.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/text_input/gtk/component.hpp>
#include "../scenes.hpp"

#include <gtk/gtk.h>
#include <pango/pango.h>

#include <array>
#include <cstring>
#include <iostream>
#include <memory>
#include <string>

namespace {

namespace sc = nv::text_input::showcase;
using nv::host::testing::RecordedEvent;
using nv::host::testing::ScriptedApp;

void drain_main_context(int rounds = 8) {
  for (int i = 0; i < rounds; ++i) {
    while (g_main_context_pending(nullptr)) {
      g_main_context_iteration(nullptr, FALSE);
    }
  }
}

void flush_host(nv::gtk::NvGtkHost& host) {
  (void)host.session().dispatch(ScriptedApp::flush_event(host.surface_id()));
  (void)host.pump();
}

size_t count_entry_pango_attrs(GtkEntry* entry) {
  PangoAttrList* list = gtk_entry_get_attributes(entry);
  if (list == nullptr) return 0u;
  size_t count = 0u;
  PangoAttrIterator* it = pango_attr_list_get_iterator(list);
  do {
    GSList* attrs = pango_attr_iterator_get_attrs(it);
    for (GSList* n = attrs; n != nullptr; n = n->next) {
      ++count;
      pango_attribute_destroy(static_cast<PangoAttribute*>(n->data));
    }
    g_slist_free(attrs);
  } while (pango_attr_iterator_next(it));
  pango_attr_iterator_destroy(it);
  return count;
}

int run_self_test() {
  if (!sc::run_portable_core_self_test()) return 1;

  // Component descriptor check works even without a live GDK display (`GDK_BACKEND=none`).
  {
    auto comp = nv::text_input_gtk::make_text_input_component();
    if (!comp || comp->table_key() != NV_TABLE_TEXT_INPUT_KEY) {
      std::cerr << "FAIL: make_text_input_component() returned invalid descriptor\n";
      return 1;
    }
  }

  if (!gtk_init_check()) {
    std::cout << "PASS: text-input GTK4 self-test (no GDK display; portable core + plugin descriptor verified)\n";
    return 0;
  }

  sc::ShowcaseState st;
  ScriptedApp scripted;
  sc::write_showcase_scene(scripted.w, st, /*create_nodes=*/true, 460.0f);

  scripted.on_event = [&](ScriptedApp& self, const RecordedEvent& rec) {
    if (rec.ev.table != NV_TABLE_TEXT_INPUT_KEY || rec.ev.node != sc::kInputNodeId) return;
    if (rec.ev.event == NV_TEXT_INPUT_EVENT_CHANGE) {
      ++st.change_count;
      st.value = rec.text;
      sc::write_showcase_scene(self.w, st, /*create_nodes=*/false, 460.0f);
    } else if (rec.ev.event == NV_TEXT_INPUT_EVENT_SUBMIT) {
      ++st.submit_count;
      st.last_submitted = rec.text;
    }
  };

  nv::gtk::NvGtkHost host(nv::gtk::GtkHostConfig{.width = 480.0f, .height = 180.0f});
  if (!host.register_component(nv::text_input_gtk::make_text_input_component())) {
    std::cerr << "FAIL: register_component(make_text_input_component) returned false\n";
    return 1;
  }
  if (!host.attach_interface(&ScriptedApp::get_interface)) {
    std::cerr << "FAIL: attach_interface failed: " << host.last_error() << "\n";
    return 1;
  }
  drain_main_context();

  // 1. Plain Text preset mounts GtkEntry, emits Change on user edit and Submit on activate.
  GtkWidget* w = host.widget_for_node_id(sc::kInputNodeId);
  if (w == nullptr || !GTK_IS_ENTRY(w) ||
      std::strcmp(gtk_editable_get_text(GTK_EDITABLE(w)), "Ada Lovelace") != 0 ||
      !gtk_entry_get_visibility(GTK_ENTRY(w))) {
    std::cerr << "FAIL: Plain Text preset did not mount expected GtkEntry\n";
    return 1;
  }
  const uint32_t changes_before = st.change_count;
  gtk_editable_set_text(GTK_EDITABLE(w), "Grace Hopper");
  drain_main_context();
  // GTK4's `gtk_editable_set_text` emits `changed` for delete + insert (1 or 2 signals).
  if (st.change_count <= changes_before || st.value != "Grace Hopper") {
    std::cerr << "FAIL: GtkEntry user edit did not round-trip NV_TEXT_INPUT_EVENT_CHANGE "
              << "(changes=" << st.change_count << ", value='" << st.value << "')\n";
    return 1;
  }
  g_signal_emit_by_name(w, "activate");
  drain_main_context();
  if (st.submit_count != 1u || st.last_submitted != "Grace Hopper") {
    std::cerr << "FAIL: GtkEntry activate did not emit NV_TEXT_INPUT_EVENT_SUBMIT\n";
    return 1;
  }

  // 2. Email preset applies GTK_INPUT_PURPOSE_EMAIL.
  st.apply_preset(sc::FieldPreset::Email);
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(host);
  drain_main_context();
  w = host.widget_for_node_id(sc::kInputNodeId);
  if (w == nullptr || !GTK_IS_ENTRY(w) ||
      gtk_entry_get_input_purpose(GTK_ENTRY(w)) != GTK_INPUT_PURPOSE_EMAIL) {
    std::cerr << "FAIL: Email preset missing GTK_INPUT_PURPOSE_EMAIL\n";
    return 1;
  }

  // 3. Password preset (secure=true, multiline=true) stays single-line GtkEntry with visibility=FALSE
  //    and suppresses Pango span attributes even when spans are enabled.
  st.apply_preset(sc::FieldPreset::Password);
  st.enable_spans = true;
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(host);
  drain_main_context();
  w = host.widget_for_node_id(sc::kInputNodeId);
  if (w == nullptr || !GTK_IS_ENTRY(w) || gtk_entry_get_visibility(GTK_ENTRY(w)) ||
      count_entry_pango_attrs(GTK_ENTRY(w)) != 0u) {
    std::cerr << "FAIL: Password preset did not mask GtkEntry or suppress Pango spans\n";
    return 1;
  }

  // 4. Multiline preset switches natively from GtkEntry to GtkTextView and applies managed GtkTextTags.
  st.apply_preset(sc::FieldPreset::Multiline);
  st.value = "deploy \xF0\x9F\x9A\x80\n@urgent old_api";
  st.enable_spans = true;
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(host);
  drain_main_context();
  w = host.widget_for_node_id(sc::kInputNodeId);
  if (w == nullptr || !GTK_IS_TEXT_VIEW(w)) {
    std::cerr << "FAIL: Multiline preset did not switch to GtkTextView\n";
    return 1;
  }
  GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(w));
  GtkTextTagTable* tag_table = gtk_text_buffer_get_tag_table(buf);
  if (gtk_text_tag_table_get_size(tag_table) < 3) {
    std::cerr << "FAIL: Multiline GtkTextView did not attach managed span GtkTextTags\n";
    return 1;
  }

  // 5. Styled Spans single-line GtkEntry attaches PangoAttrList attributes, and read-only + controlled
  //    clear sync cleanly without emitting spurious Change events.
  st.apply_preset(sc::FieldPreset::StyledSpans);
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(host);
  drain_main_context();
  w = host.widget_for_node_id(sc::kInputNodeId);
  if (w == nullptr || !GTK_IS_ENTRY(w) || count_entry_pango_attrs(GTK_ENTRY(w)) < 4u) {
    std::cerr << "FAIL: Styled Spans GtkEntry did not apply PangoAttrList attributes\n";
    return 1;
  }

  const uint32_t changes_pre_reset = st.change_count;
  st.read_only = true;
  st.clear_value();
  sc::write_showcase_scene(scripted.w, st, false, 460.0f);
  flush_host(host);
  drain_main_context();
  if (gtk_editable_get_editable(GTK_EDITABLE(w)) ||
      std::strlen(gtk_editable_get_text(GTK_EDITABLE(w))) != 0u ||
      st.change_count != changes_pre_reset) {
    std::cerr << "FAIL: Read-only controlled clear failed or emitted spurious Change event\n";
    return 1;
  }

  std::cout << "PASS: text-input GTK4 self-test (5 presets, GtkEntry/GtkTextView, Pango/GtkTextTag "
               "spans, password suppression, controlled Change/Submit)\n";
  return 0;
}

struct InteractiveCtx {
  sc::ShowcaseState st;
  ScriptedApp scripted;
  std::unique_ptr<nv::gtk::NvGtkHost> host;
  GtkWidget* window = nullptr;
  GtkLabel* status_lbl = nullptr;
  GtkCheckButton* chk_secure = nullptr;
  GtkCheckButton* chk_multiline = nullptr;
  GtkCheckButton* chk_readonly = nullptr;
  GtkCheckButton* chk_spans = nullptr;
  bool active = false;
  bool updating_ui = false;

  void refresh_chrome() {
    if (!active || status_lbl == nullptr) return;
    updating_ui = true;
    if (chk_secure != nullptr) gtk_check_button_set_active(chk_secure, st.secure);
    if (chk_multiline != nullptr) gtk_check_button_set_active(chk_multiline, st.multiline);
    if (chk_readonly != nullptr) gtk_check_button_set_active(chk_readonly, st.read_only);
    if (chk_spans != nullptr) gtk_check_button_set_active(chk_spans, st.enable_spans);
    const std::string line =
        std::string("Mode: ") + sc::effective_mode_label(st.secure, st.input_kind, st.multiline) +
        " | Changes: " + std::to_string(st.change_count) +
        " | Submits: " + std::to_string(st.submit_count) +
        " | value_gen: " + std::to_string(st.value_gen) +
        " | Last submit: \"" + st.last_submitted + "\"";
    gtk_label_set_text(status_lbl, line.c_str());
    updating_ui = false;
  }

  void push_scene() {
    if (!active || status_lbl == nullptr || !host) return;
    sc::write_showcase_scene(scripted.w, st, false, 560.0f);
    flush_host(*host);
    refresh_chrome();
  }

  void teardown() noexcept {
    active = false;
    scripted.on_event = {};
    host.reset();
    window = nullptr;
    status_lbl = nullptr;
    chk_secure = nullptr;
    chk_multiline = nullptr;
    chk_readonly = nullptr;
    chk_spans = nullptr;
  }
};

void on_activate(GtkApplication* app, gpointer user_data) {
  auto* ctx = static_cast<InteractiveCtx*>(user_data);
  if (ctx == nullptr) return;
  if (ctx->window != nullptr) {
    gtk_window_present(GTK_WINDOW(ctx->window));
    return;
  }
  sc::write_showcase_scene(ctx->scripted.w, ctx->st, /*create_nodes=*/true, 560.0f);

  ctx->host = std::make_unique<nv::gtk::NvGtkHost>(nv::gtk::GtkHostConfig{.width = 580.0f, .height = 160.0f});
  (void)ctx->host->register_component(nv::text_input_gtk::make_text_input_component());

  ctx->scripted.on_event = [ctx](ScriptedApp& self, const RecordedEvent& rec) {
    if (!ctx->active) return;
    if (rec.ev.table != NV_TABLE_TEXT_INPUT_KEY || rec.ev.node != sc::kInputNodeId) return;
    if (rec.ev.event == NV_TEXT_INPUT_EVENT_CHANGE) {
      ++ctx->st.change_count;
      ctx->st.value = rec.text;
      sc::write_showcase_scene(self.w, ctx->st, false, 560.0f);
    } else if (rec.ev.event == NV_TEXT_INPUT_EVENT_SUBMIT) {
      ++ctx->st.submit_count;
      ctx->st.last_submitted = rec.text;
    }
    ctx->refresh_chrome();
  };

  (void)ctx->host->attach_interface(&ScriptedApp::get_interface);

  GtkWidget* win = gtk_application_window_new(app);
  ctx->window = win;
  gtk_window_set_title(GTK_WINDOW(win), "NativeView TextInput Showcase — GTK4");
  gtk_window_set_default_size(GTK_WINDOW(win), 680, 400);

  GtkWidget* vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
  gtk_widget_set_margin_start(vbox, 16);
  gtk_widget_set_margin_end(vbox, 16);
  gtk_widget_set_margin_top(vbox, 16);
  gtk_widget_set_margin_bottom(vbox, 16);
  gtk_window_set_child(GTK_WINDOW(win), vbox);

  GtkWidget* preset_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
  for (const sc::FieldPreset p : sc::kAllPresets) {
    GtkWidget* btn = gtk_button_new_with_label(sc::preset_spec(p).label);
    g_object_set_data(G_OBJECT(btn), "nv-preset", GINT_TO_POINTER(static_cast<int>(p)));
    g_signal_connect(btn, "clicked", G_CALLBACK(+[](GtkButton* b, gpointer data) {
                       auto* c = static_cast<InteractiveCtx*>(data);
                       const auto preset = static_cast<sc::FieldPreset>(
                           GPOINTER_TO_INT(g_object_get_data(G_OBJECT(b), "nv-preset")));
                       c->st.apply_preset(preset);
                       c->push_scene();
                     }),
                     ctx);
    gtk_box_append(GTK_BOX(preset_row), btn);
  }
  gtk_box_append(GTK_BOX(vbox), preset_row);

  GtkWidget* toggle_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
  ctx->chk_secure = GTK_CHECK_BUTTON(gtk_check_button_new_with_label("Secure"));
  ctx->chk_multiline = GTK_CHECK_BUTTON(gtk_check_button_new_with_label("Multiline"));
  ctx->chk_readonly = GTK_CHECK_BUTTON(gtk_check_button_new_with_label("Read Only"));
  ctx->chk_spans = GTK_CHECK_BUTTON(gtk_check_button_new_with_label("Styled Spans"));
  GtkWidget* btn_reset = gtk_button_new_with_label("Reset (value_gen++)");
  GtkWidget* btn_clear = gtk_button_new_with_label("Clear");

  g_signal_connect(ctx->chk_secure, "toggled", G_CALLBACK(+[](GtkCheckButton* b, gpointer data) {
                     auto* c = static_cast<InteractiveCtx*>(data);
                     if (c->updating_ui) return;
                     c->st.secure = gtk_check_button_get_active(b);
                     c->st.input_kind = c->st.secure ? NV_INPUT_KIND_PASSWORD : NV_INPUT_KIND_TEXT;
                     c->push_scene();
                   }),
                   ctx);
  g_signal_connect(ctx->chk_multiline, "toggled", G_CALLBACK(+[](GtkCheckButton* b, gpointer data) {
                     auto* c = static_cast<InteractiveCtx*>(data);
                     if (c->updating_ui) return;
                     c->st.multiline = gtk_check_button_get_active(b);
                     c->push_scene();
                   }),
                   ctx);
  g_signal_connect(ctx->chk_readonly, "toggled", G_CALLBACK(+[](GtkCheckButton* b, gpointer data) {
                     auto* c = static_cast<InteractiveCtx*>(data);
                     if (c->updating_ui) return;
                     c->st.read_only = gtk_check_button_get_active(b);
                     c->push_scene();
                   }),
                   ctx);
  g_signal_connect(ctx->chk_spans, "toggled", G_CALLBACK(+[](GtkCheckButton* b, gpointer data) {
                     auto* c = static_cast<InteractiveCtx*>(data);
                     if (c->updating_ui) return;
                     c->st.enable_spans = gtk_check_button_get_active(b);
                     c->push_scene();
                   }),
                   ctx);
  g_signal_connect(btn_reset, "clicked", G_CALLBACK(+[](GtkButton*, gpointer data) {
                     auto* c = static_cast<InteractiveCtx*>(data);
                     c->st.reset_value();
                     c->push_scene();
                   }),
                   ctx);
  g_signal_connect(btn_clear, "clicked", G_CALLBACK(+[](GtkButton*, gpointer data) {
                     auto* c = static_cast<InteractiveCtx*>(data);
                     c->st.clear_value();
                     c->push_scene();
                   }),
                   ctx);

  gtk_box_append(GTK_BOX(toggle_row), GTK_WIDGET(ctx->chk_secure));
  gtk_box_append(GTK_BOX(toggle_row), GTK_WIDGET(ctx->chk_multiline));
  gtk_box_append(GTK_BOX(toggle_row), GTK_WIDGET(ctx->chk_readonly));
  gtk_box_append(GTK_BOX(toggle_row), GTK_WIDGET(ctx->chk_spans));
  gtk_box_append(GTK_BOX(toggle_row), btn_reset);
  gtk_box_append(GTK_BOX(toggle_row), btn_clear);
  gtk_box_append(GTK_BOX(vbox), toggle_row);

  GtkWidget* host_w = ctx->host->host_widget();
  gtk_widget_set_size_request(host_w, 580, 160);
  gtk_box_append(GTK_BOX(vbox), host_w);

  ctx->status_lbl = GTK_LABEL(gtk_label_new(""));
  gtk_label_set_wrap(ctx->status_lbl, TRUE);
  gtk_box_append(GTK_BOX(vbox), GTK_WIDGET(ctx->status_lbl));
  ctx->active = true;
  ctx->refresh_chrome();

  g_signal_connect(
      win, "destroy",
      G_CALLBACK(+[](GtkWidget*, gpointer data) { static_cast<InteractiveCtx*>(data)->teardown(); }),
      ctx);

  gtk_window_present(GTK_WINDOW(win));
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) return run_self_test();
  }
  InteractiveCtx ctx;
  GtkApplication* app = gtk_application_new("dev.nativeview.TextInputShowcase", G_APPLICATION_DEFAULT_FLAGS);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &ctx);
  const int status = g_application_run(G_APPLICATION(app), argc, argv);
  ctx.teardown();
  g_object_unref(app);
  return status;
}
