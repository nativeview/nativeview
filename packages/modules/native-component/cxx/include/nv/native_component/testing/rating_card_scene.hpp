// The `RatingCard` showcase scene the GTK4, Qt 6 and AppKit examples mount on `ScriptedApp`: a root
// holding a registered `RatingCard` node and an unregistered placeholder node, with `onRate` /
// `onReset` custom events re-pushing the card's props.
#pragma once

#include <nv/host/nv02_writer.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/native_component/core.hpp>
#include <nv/native_component/testing/rating_card_codec.hpp>

#include <cstdint>
#include <string>
#include <string_view>

namespace nv::native_component::testing {

inline constexpr uint32_t kRatingNodeId = 2u;
inline constexpr uint32_t kPlaceholderNodeId = 3u;
inline constexpr uint32_t kPropsResourceId = 10u;

/// Props and event counters of the showcase `RatingCard`.
struct RatingCardScene {
  RatingCardProps props{};
  std::string secondary_component = "LegacyUnregisteredBanner";
  uint32_t next_res_id = kPropsResourceId;
  int rate_events = 0;
  int reset_events = 0;
  RatingCardRateEvent last_rate{};

  /// Defines a fresh props resource from `props` and points the card node at it.
  void push_props(nv::host::Nv02Writer& w) {
    const uint32_t res_id = next_res_id++;
    const auto raw_props = encode_rating_card_props(props);
    w.define_resource(res_id, kPropsKind, encode_props_words(raw_props));
    (void)w.set(kRatingNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, res_id);
  }

  /// Writes the first frame: a 640x340 root over a 608x150 card and a 608x96 placeholder.
  void init(nv::host::Nv02Writer& w) {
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
                    kRatingCardComponent);
    push_props(w);

    (void)w.set_str(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT,
                    secondary_component);
    (void)w.set(kPlaceholderNodeId, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, 0u);

    const uint32_t kids[] = {kRatingNodeId, kPlaceholderNodeId};
    w.set_children(1u, kids);
  }

  /// Routes the card's `onRate` / `onReset` events on `app` into this scene (which must outlive it).
  void wire(nv::host::testing::ScriptedApp& app) {
    app.on_event = [this](nv::host::testing::ScriptedApp& a, const nv::host::testing::RecordedEvent& rec) {
      if (rec.ev.table != NV_TABLE_CUSTOM || rec.ev.node != kRatingNodeId) return;
      const std::string_view name = rec.custom_name();
      if (name == "onRate") {
        if (const auto ev = decode_rate_event(rec.custom_data())) {
          rate_events += 1;
          last_rate = *ev;
          props.rating = ev->rating;
          push_props(a.w);
        }
      } else if (name == "onReset") {
        reset_events += 1;
        props.rating = 0;
        push_props(a.w);
      }
    };
  }
};

}  // namespace nv::native_component::testing
