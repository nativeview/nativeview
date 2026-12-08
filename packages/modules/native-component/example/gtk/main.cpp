// Standalone GTK4 showcase for `packages/modules/native-component/gtk`.
//
// Mounts a registered `RatingCard` GtkWidget factory decoding `NvBinValue` props and emitting
// `onRate`/`onReset` custom events back to `ScriptedApp` alongside an unregistered
// `LegacyUnregisteredBanner` node showing the shared GTK4 placeholder label.

#include <nv/gtk/host.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/native_component/gtk/core.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>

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

constexpr uint32_t kRatingNodeId = 2u;
constexpr uint32_t kPlaceholderNodeId = 3u;
constexpr uint32_t kPropsResourceId = 10u;

struct CardViewState {
  nc::Emit emit;
  nct::RatingCardProps props{};
  GtkWidget* title_label = nullptr;
  GtkWidget* summary_label = nullptr;
  std::vector<GtkWidget*> star_buttons;
  GtkWidget* reset_button = nullptr;
};

struct StarClickCtx {
  CardViewState* state = nullptr;
  int star = 1;
};

void on_star_clicked(GtkButton*, gpointer user_data) {
  auto* ctx = static_cast<StarClickCtx*>(user_data);
  if (ctx == nullptr || ctx->state == nullptr) return;
  auto* st = ctx->state;
  if (!st->props.interactive || !st->emit) return;
  const auto payload = nct::encode_rate_event(ctx->star, st->props.rating, "gtk-star-" + std::to_string(ctx->star));
  (void)st->emit("onRate", payload);
}

void on_reset_clicked(GtkButton*, gpointer user_data) {
  auto* st = static_cast<CardViewState*>(user_data);
  if (st == nullptr || !st->props.interactive || !st->emit) return;
  (void)st->emit("onReset", {});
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
    auto st = std::make_unique<CardViewState>();
    st->emit = std::move(emit_fn);
    st->title_label = gtk_label_new("");
    st->summary_label = gtk_label_new("");
    gtk_box_append(GTK_BOX(root), st->title_label);
    gtk_box_append(GTK_BOX(root), st->summary_label);

    GtkWidget* row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    for (int i = 1; i <= 5; ++i) {
      GtkWidget* btn = gtk_button_new_with_label(std::to_string(i).c_str());
      auto* ctx = new StarClickCtx{st.get(), i};
      g_signal_connect_data(
          btn, "clicked", G_CALLBACK(on_star_clicked), ctx,
          [](gpointer data, GClosure*) { delete static_cast<StarClickCtx*>(data); },
          static_cast<GConnectFlags>(0));
      st->star_buttons.push_back(btn);
      gtk_box_append(GTK_BOX(row), btn);
    }

    st->reset_button = gtk_button_new_with_label("Reset");
    g_signal_connect(st->reset_button, "clicked", G_CALLBACK(on_reset_clicked), st.get());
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
    views_.erase(view);
  }

  CardViewState* state_of(GtkWidget* view) const noexcept {
    const auto it = views_.find(view);
    return it == views_.end() ? nullptr : it->second.get();
  }

  int create_count = 0;
  int update_count = 0;
  int release_count = 0;

 private:
  std::unordered_map<GtkWidget*, std::unique_ptr<CardViewState>> views_;
};

struct ShowcaseState {
  nct::RatingCardProps props{};
  std::string secondary_component = "LegacyUnregisteredBanner";
  uint32_t next_res_id = kPropsResourceId;
  int rate_events = 0;
  int reset_events = 0;
  nct::RatingCardRateEvent last_rate{};
};

void push_rating_props(nv::host::Nv02Writer& w, ShowcaseState& st) {
  const uint32_t res_id = st.next_res_id++;
  const auto raw_props = nct::encode_rating_card_props(st.props);
  w.define_resource(res_id, nc::kPropsKind, nc::encode_props_words(raw_props));
  (void)w.set(kRatingNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, res_id);
}

void init_scene(nv::host::Nv02Writer& w, ShowcaseState& st) {
  w.create(1u);
  w.create(kRatingNodeId);
  w.create(kPlaceholderNodeId);

  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(640.0f));
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(340.0f));
  w.set(kRatingNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(608.0f));
  w.set(kRatingNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(150.0f));
  w.set(kPlaceholderNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(608.0f));
  w.set(kPlaceholderNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(96.0f));

  (void)w.set_str(kRatingNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT,
                  nct::kRatingCardComponent);
  push_rating_props(w, st);

  (void)w.set_str(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT,
                  st.secondary_component);
  (void)w.set(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);

  const uint32_t kids[] = {kRatingNodeId, kPlaceholderNodeId};
  w.set_children(1u, kids);
}

int run_self_test() {
  if (!gtk_init_check()) {
    std::printf("native_component_gtk_showcase --self-test: SKIP (no GTK4 display)\n");
    return 0;
  }

  ShowcaseState state{};
  auto factory = std::make_shared<RatingCardGtkFactory>();
  nv::native_component_gtk::registry().add(std::string(nct::kRatingCardComponent), factory);

  nv::host::testing::ScriptedApp app;
  init_scene(app.w, state);
  app.on_event = [&](nv::host::testing::ScriptedApp& a, const nv::host::testing::RecordedEvent& rec) {
    if (rec.ev.table != NV_TABLE_CUSTOM || rec.ev.node != kRatingNodeId) return;
    const std::string_view name = rec.custom_name();
    if (name == "onRate") {
      if (const auto ev = nct::decode_rate_event(rec.custom_data())) {
        state.rate_events += 1;
        state.last_rate = *ev;
        state.props.rating = ev->rating;
        push_rating_props(a.w, state);
      }
    } else if (name == "onReset") {
      state.reset_events += 1;
      state.props.rating = 0;
      push_rating_props(a.w, state);
    }
  };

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
      (void)host.session().dispatch(nv::host::testing::ScriptedApp::flush_event(host.surface_id()));
      (void)host.pump();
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
    push_rating_props(app.w, state);
    flush();
    if (gtk_widget_get_sensitive(card->star_buttons[0]) || gtk_widget_get_sensitive(card->reset_button) ||
        factory->create_count != 1) {
      std::fprintf(stderr, "interactive=false did not disable buttons in-place\n");
      return 8;
    }
  }

  if (factory->release_count != 1) {
    std::fprintf(stderr, "expected release_count == 1 after unmount, got %d\n", factory->release_count);
    return 9;
  }

  std::printf("native_component_gtk_showcase --self-test: PASS (create=%d update=%d release=%d rate=%d reset=%d)\n",
              factory->create_count, factory->update_count, factory->release_count, state.rate_events,
              state.reset_events);
  return 0;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_self_test();
    }
  }
  return run_self_test();
}
