// Standalone GTK4 showcase for `packages/modules/native-component/gtk`.
//
// Mounts a registered `RatingCard` GtkWidget factory decoding `NvBinValue` props and emitting
// `onRate`/`onReset` custom events back to `ScriptedApp` alongside an unregistered
// `LegacyUnregisteredBanner` node showing the shared GTK4 placeholder label.

#include <nv/gtk/host.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/native_component/gtk/core.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>
#include <nv/native_component/testing/rating_card_scene.hpp>

#include <gtk/gtk.h>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace {

namespace nc = nv::native_component;
namespace nct = nv::native_component::testing;

using nct::kPlaceholderNodeId;
using nct::kRatingNodeId;

struct CardViewState {
  nc::Emit emit;
  nct::RatingCardProps props{};
  GtkWidget* title_label = nullptr;
  GtkWidget* summary_label = nullptr;
  std::vector<GtkWidget*> star_buttons;
  std::vector<gulong> star_handler_ids;
  GtkWidget* reset_button = nullptr;
  gulong reset_handler_id = 0;
};

struct StarClickCtx {
  std::weak_ptr<CardViewState> state;
  int star = 1;
};

struct ResetClickCtx {
  std::weak_ptr<CardViewState> state;
};

void on_star_clicked(GtkButton*, gpointer user_data) {
  auto* ctx = static_cast<StarClickCtx*>(user_data);
  if (ctx == nullptr) return;
  const auto st = ctx->state.lock();
  if (!st || !st->props.interactive || !st->emit) return;
  const auto emit = st->emit;
  const auto payload = nct::encode_rate_event(ctx->star, st->props.rating, "gtk-star-" + std::to_string(ctx->star));
  (void)emit("onRate", payload);
}

void on_reset_clicked(GtkButton*, gpointer user_data) {
  auto* ctx = static_cast<ResetClickCtx*>(user_data);
  if (ctx == nullptr) return;
  const auto st = ctx->state.lock();
  if (!st || !st->props.interactive || !st->emit) return;
  const auto emit = st->emit;
  (void)emit("onReset", {});
}

void apply_card_props(CardViewState& st, std::span<const uint8_t> raw_bytes) {
  st.props = nct::decode_rating_card_props(raw_bytes);
  gtk_label_set_text(GTK_LABEL(st.title_label), st.props.title.c_str());
  const std::string summary = nct::format_rating_card_summary(st.props);
  gtk_label_set_text(GTK_LABEL(st.summary_label), summary.c_str());

  const int max_r = std::clamp(st.props.max_rating, 1, 5);
  for (int i = 0; i < 5; ++i) {
    GtkWidget* btn = st.star_buttons[static_cast<size_t>(i)];
    gtk_widget_set_visible(btn, i < max_r);
    gtk_widget_set_sensitive(btn, st.props.interactive);
    const std::string lbl = i < st.props.rating ? ("[" + std::to_string(i + 1) + "]")
                                                : (" " + std::to_string(i + 1) + " ");
    gtk_button_set_label(GTK_BUTTON(btn), lbl.c_str());
  }
  gtk_widget_set_sensitive(st.reset_button, st.props.interactive);
}

class RatingCardGtkFactory final : public nv::native_component_gtk::Factory {
 public:
  GtkWidget* create(GtkWidget*, std::span<const uint8_t> props, nc::Emit emit_fn) override {
    ++create_count;
    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
    auto st = std::make_shared<CardViewState>();
    st->emit = std::move(emit_fn);
    st->title_label = gtk_label_new("");
    st->summary_label = gtk_label_new("");
    gtk_box_append(GTK_BOX(root), st->title_label);
    gtk_box_append(GTK_BOX(root), st->summary_label);

    GtkWidget* row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    for (int i = 1; i <= 5; ++i) {
      GtkWidget* btn = gtk_button_new_with_label(std::to_string(i).c_str());
      auto* ctx = new StarClickCtx{st, i};
      const gulong hid = g_signal_connect_data(
          btn, "clicked", G_CALLBACK(on_star_clicked), ctx,
          [](gpointer data, GClosure*) { delete static_cast<StarClickCtx*>(data); },
          static_cast<GConnectFlags>(0));
      st->star_buttons.push_back(btn);
      st->star_handler_ids.push_back(hid);
      gtk_box_append(GTK_BOX(row), btn);
    }

    st->reset_button = gtk_button_new_with_label("Reset");
    auto* reset_ctx = new ResetClickCtx{st};
    st->reset_handler_id = g_signal_connect_data(
        st->reset_button, "clicked", G_CALLBACK(on_reset_clicked), reset_ctx,
        [](gpointer data, GClosure*) { delete static_cast<ResetClickCtx*>(data); },
        static_cast<GConnectFlags>(0));
    gtk_box_append(GTK_BOX(row), st->reset_button);
    gtk_box_append(GTK_BOX(root), row);

    apply_card_props(*st, props);
    views_.emplace(root, std::move(st));
    return root;
  }

  void update(GtkWidget* view, std::span<const uint8_t> props) override {
    ++update_count;
    if (const auto it = views_.find(view); it != views_.end()) {
      apply_card_props(*it->second, props);
    }
  }

  void release(GtkWidget* view) noexcept override {
    ++release_count;
    const auto it = views_.find(view);
    if (it == views_.end()) return;
    auto& st = *it->second;
    st.emit = {};
    for (size_t i = 0; i < st.star_buttons.size() && i < st.star_handler_ids.size(); ++i) {
      GtkWidget* btn = st.star_buttons[i];
      const gulong hid = st.star_handler_ids[i];
      if (btn != nullptr && hid != 0 && g_signal_handler_is_connected(btn, hid)) {
        g_signal_handler_disconnect(btn, hid);
      }
    }
    st.star_handler_ids.clear();
    if (st.reset_button != nullptr && st.reset_handler_id != 0 &&
        g_signal_handler_is_connected(st.reset_button, st.reset_handler_id)) {
      g_signal_handler_disconnect(st.reset_button, st.reset_handler_id);
    }
    st.reset_handler_id = 0;
    views_.erase(it);
  }

  CardViewState* state_of(GtkWidget* view) const noexcept {
    const auto it = views_.find(view);
    return it == views_.end() ? nullptr : it->second.get();
  }

  int create_count = 0;
  int update_count = 0;
  int release_count = 0;

 private:
  std::unordered_map<GtkWidget*, std::shared_ptr<CardViewState>> views_;
};

int run_self_test() {
  if (!gtk_init_check()) {
    std::printf("native_component_gtk_showcase --self-test: SKIP (no GTK4 display)\n");
    return 77;
  }

  nct::RatingCardScene state{};
  auto factory = std::make_shared<RatingCardGtkFactory>();
  nv::native_component_gtk::registry().add(std::string(nct::kRatingCardComponent), factory);

  nv::host::testing::ScriptedApp app;
  state.init(app.w);
  state.wire(app);

  GtkWidget* retained_card = nullptr;
  GtkWidget* retained_star = nullptr;
  GtkWidget* retained_reset = nullptr;

  {
    nv::gtk::NvGtkHost host;
    if (!host.register_component(nv::native_component_gtk::make_native_component())) {
      std::fprintf(stderr, "register_component failed\n");
      return 1;
    }
    if (!host.attach_interface(&nv::host::testing::ScriptedApp::get_interface)) {
      std::fprintf(stderr, "attach_interface failed\n");
      return 1;
    }

    auto flush = [&]() {
      nv::host::testing::ScriptedApp::flush(host);
    };
    flush();

    GtkWidget* card_widget = host.widget_for_node_id(kRatingNodeId);
    CardViewState* card = factory->state_of(card_widget);
    if (card_widget == nullptr || card == nullptr || factory->create_count != 1) {
      std::fprintf(stderr, "expected RatingCard GtkWidget mounted once (create=%d)\n", factory->create_count);
      return 2;
    }
    if (std::string_view(gtk_label_get_text(GTK_LABEL(card->title_label))) != "RatingCard" ||
        card->props.rating != 3) {
      std::fprintf(stderr, "initial props mismatch\n");
      return 3;
    }

    GtkWidget* placeholder = host.widget_for_node_id(kPlaceholderNodeId);
    const std::string expected_placeholder = nc::placeholder_label("LegacyUnregisteredBanner");
    if (placeholder == nullptr || !GTK_IS_LABEL(placeholder) ||
        !gtk_widget_has_css_class(placeholder, "nv-native-component-placeholder") ||
        std::string_view(gtk_label_get_text(GTK_LABEL(placeholder))) != expected_placeholder) {
      std::fprintf(stderr, "placeholder label or CSS class mismatch\n");
      return 4;
    }

    // Trigger star 5 click -> emits onRate -> updates scene props in-place.
    g_signal_emit_by_name(card->star_buttons[4], "clicked");
    flush();
    if (state.rate_events != 1 || state.last_rate.rating != 5 || state.last_rate.previous_rating != 3 ||
        state.last_rate.source != "gtk-star-5") {
      std::fprintf(stderr, "onRate payload mismatch\n");
      return 5;
    }
    if (factory->create_count != 1 || factory->update_count < 1 || card->props.rating != 5) {
      std::fprintf(stderr, "expected in-place prop update (create=%d update=%d rating=%d)\n",
                   factory->create_count, factory->update_count, card->props.rating);
      return 6;
    }

    // Trigger Reset click -> emits onReset -> rating becomes 0.
    g_signal_emit_by_name(card->reset_button, "clicked");
    flush();
    if (state.reset_events != 1 || card->props.rating != 0) {
      std::fprintf(stderr, "onReset failed\n");
      return 7;
    }

    // Toggle interactive=false -> buttons disabled in-place.
    state.props.interactive = false;
    state.props.variant = "compact";
    state.push_props(app.w);
    flush();
    if (gtk_widget_get_sensitive(card->star_buttons[0]) || gtk_widget_get_sensitive(card->reset_button) ||
        factory->create_count != 1) {
      std::fprintf(stderr, "interactive=false did not disable buttons in-place\n");
      return 8;
    }

    // Keep an extra ref on the card and its buttons across host teardown / release()
    // so we can verify post-release button clicks neither UAF nor emit stale events.
    state.props.interactive = true;
    state.push_props(app.w);
    flush();
    retained_card = GTK_WIDGET(g_object_ref(card_widget));
    retained_star = GTK_WIDGET(g_object_ref(card->star_buttons[0]));
    retained_reset = GTK_WIDGET(g_object_ref(card->reset_button));
  }

  if (factory->release_count != 1) {
    g_object_unref(retained_reset);
    g_object_unref(retained_star);
    g_object_unref(retained_card);
    std::fprintf(stderr, "expected release_count == 1 after unmount, got %d\n", factory->release_count);
    return 9;
  }

  const int rate_before = state.rate_events;
  const int reset_before = state.reset_events;
  g_signal_emit_by_name(retained_star, "clicked");
  g_signal_emit_by_name(retained_reset, "clicked");
  g_object_unref(retained_reset);
  g_object_unref(retained_star);
  g_object_unref(retained_card);
  if (state.rate_events != rate_before || state.reset_events != reset_before) {
    std::fprintf(stderr, "post-release button click fired stale emit (rate=%d->%d reset=%d->%d)\n",
                 rate_before, state.rate_events, reset_before, state.reset_events);
    return 10;
  }

  std::printf("native_component_gtk_showcase --self-test: PASS (create=%d update=%d release=%d rate=%d reset=%d)\n",
              factory->create_count, factory->update_count, factory->release_count, state.rate_events,
              state.reset_events);
  return 0;
}

struct InteractiveApp {
  nct::RatingCardScene state{};
  std::shared_ptr<RatingCardGtkFactory> factory;
  nv::host::testing::ScriptedApp scripted;
  std::unique_ptr<nv::gtk::NvGtkHost> host;
  GtkWindow* window = nullptr;
  int exit_code = 0;
};

void on_app_activate(GtkApplication* gapp, gpointer user_data) {
  auto* ctx = static_cast<InteractiveApp*>(user_data);
  if (ctx->window != nullptr) {
    gtk_window_present(ctx->window);
    return;
  }

  ctx->factory = std::make_shared<RatingCardGtkFactory>();
  nv::native_component_gtk::registry().add(std::string(nct::kRatingCardComponent), ctx->factory);
  ctx->state.init(ctx->scripted.w);
  ctx->state.wire(ctx->scripted);

  ctx->host = std::make_unique<nv::gtk::NvGtkHost>(nv::gtk::GtkHostConfig{
      .surface_id = 1u,
      .width = 640.0f,
      .height = 340.0f,
      .scale_factor = 1.0f,
  });
  if (!ctx->host->register_component(nv::native_component_gtk::make_native_component())) {
    std::fprintf(stderr, "register_component failed\n");
    ctx->exit_code = 1;
    ctx->host.reset();
    g_application_quit(G_APPLICATION(gapp));
    return;
  }
  if (!ctx->host->attach_interface(&nv::host::testing::ScriptedApp::get_interface)) {
    std::fprintf(stderr, "attach_interface failed\n");
    ctx->exit_code = 1;
    ctx->host.reset();
    g_application_quit(G_APPLICATION(gapp));
    return;
  }

  GtkWidget* win = gtk_application_window_new(gapp);
  ctx->window = GTK_WINDOW(win);
  g_object_add_weak_pointer(G_OBJECT(win), reinterpret_cast<gpointer*>(&ctx->window));
  gtk_window_set_title(ctx->window, "NativeView Native Component — GTK4 Showcase");
  gtk_window_set_default_size(ctx->window, 640, 340);
  ctx->host->attach_window_resize(ctx->window);
  gtk_window_set_child(ctx->window, ctx->host->host_widget());

  nv::host::testing::ScriptedApp::flush(*ctx->host);
  gtk_window_present(ctx->window);
}

void detach_window(InteractiveApp& ctx) {
  if (ctx.window == nullptr) return;
  GtkWindow* win = ctx.window;
  g_object_remove_weak_pointer(G_OBJECT(win), reinterpret_cast<gpointer*>(&ctx.window));
  ctx.window = nullptr;
  gtk_window_set_child(win, nullptr);
}

void on_app_shutdown(GApplication*, gpointer user_data) {
  auto* ctx = static_cast<InteractiveApp*>(user_data);
  detach_window(*ctx);
  ctx->host.reset();
}

int run_interactive(int argc, char** argv) {
  InteractiveApp ctx{};
  GtkApplication* app =
      gtk_application_new("io.github.nativeview.NativeComponentShowcase", G_APPLICATION_NON_UNIQUE);
  g_signal_connect(app, "activate", G_CALLBACK(on_app_activate), &ctx);
  g_signal_connect(app, "shutdown", G_CALLBACK(on_app_shutdown), &ctx);
  const int status = g_application_run(G_APPLICATION(app), argc, argv);
  detach_window(ctx);
  ctx.host.reset();
  g_object_unref(app);
  return ctx.exit_code != 0 ? ctx.exit_code : status;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_self_test();
    }
  }
  return run_interactive(argc, argv);
}
