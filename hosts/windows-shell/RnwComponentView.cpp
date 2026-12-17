#include "RnwComponentView.hpp"

#if defined(_WIN32) && defined(NV_WITH_RNW_FABRIC) && NV_WITH_RNW_FABRIC

#include <nv/host/bin_codec.hpp>
#include <nv/host/utf8.h>

#include <winrt/Microsoft.UI.Dispatching.h>

#include <array>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::win {

namespace {

namespace rnw = winrt::Microsoft::ReactNative;
namespace rnw_comp = winrt::Microsoft::ReactNative::Composition;
namespace rnw_input = winrt::Microsoft::ReactNative::Composition::Input;

/// Owned copy of one app-emitted event (the runtime's batch is borrowed for the sink call only).
struct EmittedEvent {
  NvEvent ev{};
  std::string name;
  std::string text;
  std::vector<uint8_t> payload;  // custom event payload (`NvBinValue` or raw UTF-8 JSON)
};

struct ActivePointer {
  uint32_t id{0u};
  uint8_t type{NV_POINTER_TYPE_MOUSE};
};

struct NvRnwComponentUserData : winrt::implements<NvRnwComponentUserData, winrt::Windows::Foundation::IInspectable> {
  std::shared_ptr<NvWinHost> host;
  rnw::EventEmitter event_emitter{nullptr};
  std::array<ActivePointer, 16u> active_pointers{};
  size_t active_pointer_count{0u};
  rnw::ComponentView::PointerPressed_revoker pointer_pressed_revoker{};
  rnw::ComponentView::PointerMoved_revoker pointer_moved_revoker{};
  rnw::ComponentView::PointerReleased_revoker pointer_released_revoker{};
  rnw::ComponentView::PointerCaptureLost_revoker pointer_capture_lost_revoker{};
  rnw::ComponentView::PointerExited_revoker pointer_exited_revoker{};
  rnw::ComponentView::Destroying_revoker destroying_revoker{};

  void track_pointer_down(uint32_t id, uint8_t type) noexcept {
    for (size_t i = 0u; i < active_pointer_count; ++i) {
      if (active_pointers[i].id == id) {
        active_pointers[i].type = type;
        return;
      }
    }
    if (active_pointer_count < active_pointers.size()) {
      active_pointers[active_pointer_count++] = ActivePointer{id, type};
    }
  }

  void untrack_pointer(uint32_t id) noexcept {
    for (size_t i = 0u; i < active_pointer_count; ++i) {
      if (active_pointers[i].id == id) {
        active_pointers[i] = active_pointers[--active_pointer_count];
        return;
      }
    }
  }
};

/// `NV_POINTER_TYPE_*` of an RNW pointer device.
uint8_t pointer_type(rnw_input::PointerDeviceType t) {
  switch (t) {
    case rnw_input::PointerDeviceType::Touch: return NV_POINTER_TYPE_TOUCH;
    case rnw_input::PointerDeviceType::Pen: return NV_POINTER_TYPE_PEN;
    default: return NV_POINTER_TYPE_MOUSE;
  }
}

void write_event(rnw::IJSValueWriter const& writer, const EmittedEvent& e) {
  writer.WriteObjectBegin();
  writer.WritePropertyName(L"surfaceId");
  writer.WriteInt64(static_cast<int64_t>(e.ev.surface));
  writer.WritePropertyName(L"nodeId");
  writer.WriteInt64(static_cast<int64_t>(e.ev.node));
  writer.WritePropertyName(L"timestampUs");
  writer.WriteInt64(static_cast<int64_t>(e.ev.timestamp));
  writer.WritePropertyName(L"table");
  writer.WriteInt64(static_cast<int64_t>(e.ev.table));
  writer.WritePropertyName(L"event");
  writer.WriteInt64(static_cast<int64_t>(e.ev.event));
  writer.WritePropertyName(L"flags");
  writer.WriteInt64(static_cast<int64_t>(e.ev.flags));
  writer.WritePropertyName(L"name");
  writer.WriteString(winrt::to_hstring(e.name));
  const bool has_xywh = e.ev.table == NV_TABLE_SCROLL ||
                        host::is_layout_event(e.ev, NV_LAYOUT_EVENT_LAYOUT);
  const bool has_xy = e.ev.table == NV_TABLE_INTERACTION &&
                      e.ev.event != static_cast<uint32_t>(NV_INTERACTION_EVENT_FOCUS) &&
                      e.ev.event != static_cast<uint32_t>(NV_INTERACTION_EVENT_BLUR) &&
                      e.ev.event != static_cast<uint32_t>(NV_INTERACTION_EVENT_KEY_DOWN) &&
                      e.ev.event != static_cast<uint32_t>(NV_INTERACTION_EVENT_KEY_UP);
  const float x = (has_xywh || has_xy) ? host::event_payload_f32(e.ev, 0u) : 0.0f;
  const float y = (has_xywh || has_xy) ? host::event_payload_f32(e.ev, 1u) : 0.0f;
  const float w = has_xywh ? host::event_payload_f32(e.ev, 2u) : 0.0f;
  const float h = has_xywh ? host::event_payload_f32(e.ev, 3u) : 0.0f;
  for (const auto& [key, v] : {std::pair{L"x", x}, std::pair{L"y", y}, std::pair{L"width", w},
                               std::pair{L"height", h}}) {
    writer.WritePropertyName(key);
    writer.WriteDouble(static_cast<double>(v));
  }
  if (!e.text.empty()) {
    writer.WritePropertyName(L"text");
    writer.WriteString(winrt::to_hstring(e.text));
  }
  std::span<const uint8_t> raw_utf8;
  bool has_bin_value = false;
  if (!e.payload.empty()) {
    if (host::BinReader::validate(e.payload) == host::BinError::None) {
      has_bin_value = true;
      host::BinReader probe(e.payload);
      if (probe.peek_tag() == host::BinTag::Bytes) {
        const std::span<const uint8_t> b = probe.read_bytes();
        if (probe.ok() && !b.empty() && nv_utf8_valid(b.data(), b.size()) != 0) raw_utf8 = b;
      }
    } else if (nv_utf8_valid(e.payload.data(), e.payload.size()) != 0) {
      raw_utf8 = e.payload;
    }
  }
  if (!raw_utf8.empty()) {
    writer.WritePropertyName(L"payloadJson");
    writer.WriteString(winrt::to_hstring(
        std::string_view(reinterpret_cast<const char*>(raw_utf8.data()), raw_utf8.size())));
  }
  writer.WritePropertyName(L"value");
  if (has_bin_value) {
    host::BinReader r(e.payload);
    switch (r.peek_tag()) {
      case host::BinTag::Bool: writer.WriteBoolean(r.read_bool()); break;
      case host::BinTag::I64: writer.WriteInt64(r.read_i64()); break;
      case host::BinTag::F64: writer.WriteDouble(r.read_f64()); break;
      case host::BinTag::Str: writer.WriteString(winrt::to_hstring(r.read_str())); break;
      default: writer.WriteNull(); break;  // bytes travel as `payloadJson`; arrays / maps are not forwarded
    }
  } else {
    writer.WriteNull();
  }
  writer.WriteObjectEnd();
}

winrt::com_ptr<NvRnwComponentUserData> get_user_data(rnw::ComponentView const& view) {
  if (!view) return nullptr;
  auto raw = view.UserData();
  if (!raw) return nullptr;
  winrt::com_ptr<NvRnwComponentUserData> out;
  out.copy_from(winrt::get_self<NvRnwComponentUserData>(raw));
  return out;
}

winrt::com_ptr<NvRnwComponentUserData> initialize_view_host(rnw_comp::ViewComponentView const& view,
                                                             const NvRnwComponentRegistrationConfig& config) {
  auto user_data = winrt::make_self<NvRnwComponentUserData>();
  view.UserData(user_data.as<winrt::Windows::Foundation::IInspectable>());
  const rnw::LayoutMetrics metrics = view.LayoutMetrics();
  user_data->host = NvWinHost::create(WinHostConfig{
      .surface_id = view.Tag() > 0 ? static_cast<uint32_t>(view.Tag()) : 1u,
      .width = metrics.Frame.Width > 0.0f ? metrics.Frame.Width : 480.0f,
      .height = metrics.Frame.Height > 0.0f ? metrics.Frame.Height : 320.0f,
      .scale_factor = metrics.PointScaleFactor > 0.0f ? metrics.PointScaleFactor : 1.0f,
      .host_toolkit = NV_HOST_TOOLKIT_WINUI_FABRIC,
  });
  if (user_data->host == nullptr) return user_data;  // no runtime / DirectWrite: an empty view

  // Runtime wakes (timers, paired frames) arrive on any thread: pump on this view's UI thread.
  winrt::Microsoft::UI::Dispatching::DispatcherQueue queue{nullptr};
  try {
    queue = winrt::Microsoft::UI::Dispatching::DispatcherQueue::GetForCurrentThread();
  } catch (winrt::hresult_error const&) {
    queue = nullptr;
  }
  if (queue) {
    user_data->host->set_wake_poster([queue, host = std::weak_ptr<NvWinHost>(user_data->host)] {
      (void)queue.TryEnqueue([host] {
        if (const auto h = host.lock()) (void)h->pump();
      });
    });
  }

  auto weak = user_data->get_weak();
  user_data->host->set_event_callback([weak](NvEventBatch batch) {
    auto strong = weak.get();
    if (!strong || !strong->event_emitter) return;
    for (const NvEvent& ev : host::batch_events(batch)) {
      const std::span<const uint8_t> data =
          host::is_custom_event(ev) ? host::event_custom_data(ev, batch) : std::span<const uint8_t>();
      EmittedEvent e{ev,
                     std::string(host::event_custom_name(ev, batch)),
                     std::string(host::event_text(ev, batch)),
                     std::vector<uint8_t>(data.begin(), data.end())};
      e.ev.bytes = RawEventBytes{0u, 0u};  // borrowed: never touched after this call
      const std::wstring name = e.name.empty() ? std::wstring(L"nvEvent") : std::wstring(winrt::to_hstring(e.name));
      strong->event_emitter.DispatchEvent(name, [e = std::move(e)](rnw::IJSValueWriter const& w) { write_event(w, e); });
    }
  });

  if (!config.default_dylib_path.empty()) {
    (void)user_data->host->load_dylib(config.default_dylib_path);
  } else if (config.default_interface != nullptr) {
    (void)user_data->host->attach_interface(config.default_interface);
  }

  // Every pointer sample goes to the core pointer stage untargeted (`NvWinHost::pointer`): it runs
  // the top-layer press, hit testing, capture, `:hover` / `:active`, `Press` and the gesture
  // arena. A stream the scene keeps (claimed / consumed) is handled, so RN's responders skip it.
  const auto forward = [weak](NvInteractionEvent kind) {
    return [weak, kind](winrt::Windows::Foundation::IInspectable const& sender,
                        rnw_input::PointerRoutedEventArgs const& args) {
      auto strong = weak.get();
      auto comp_view = sender.try_as<rnw::ComponentView>();
      // A strong host copy: the press may make JS destroy the view (`Destroying` resets `host`).
      const std::shared_ptr<NvWinHost> host = strong ? strong->host : nullptr;
      if (!host || !comp_view) return;
      const auto point = args.GetCurrentPoint(comp_view.Tag());
      const auto props = point.Properties();
      const uint8_t type = pointer_type(args.Pointer().PointerDeviceType());
      const uint32_t id = type == NV_POINTER_TYPE_MOUSE ? 1u : args.Pointer().PointerId();
      const uint16_t buttons = static_cast<uint16_t>((props.IsLeftButtonPressed() ? 1u : 0u) |
                                                     (props.IsRightButtonPressed() ? 2u : 0u) |
                                                     (props.IsMiddleButtonPressed() ? 4u : 0u));
      const auto update_kind = props.PointerUpdateKind();
      using UpdateKind = decltype(update_kind);
      uint8_t button = 0u;
      switch (update_kind) {
        case UpdateKind::RightButtonPressed:
        case UpdateKind::RightButtonReleased:
          button = 2u;
          break;
        case UpdateKind::MiddleButtonPressed:
        case UpdateKind::MiddleButtonReleased:
          button = 1u;
          break;
        default:
          button = 0u;
          break;
      }
      const auto pos = point.Position();
      if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) {
        strong->track_pointer_down(id, type);
      } else if (kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) {
        strong->untrack_pointer(id);
      }
      const uint32_t outcome = host->pointer(kind, pos.X, pos.Y, id, type, button, buttons);
      if ((outcome & (NV_POINTER_OUTCOME_TARGETED | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED)) != 0u) {
        args.Handled(true);
      }
    };
  };
  user_data->pointer_pressed_revoker = view.PointerPressed(winrt::auto_revoke, forward(NV_INTERACTION_EVENT_POINTER_DOWN));
  user_data->pointer_moved_revoker = view.PointerMoved(winrt::auto_revoke, forward(NV_INTERACTION_EVENT_POINTER_MOVE));
  user_data->pointer_released_revoker = view.PointerReleased(winrt::auto_revoke, forward(NV_INTERACTION_EVENT_POINTER_UP));
  user_data->pointer_capture_lost_revoker = view.PointerCaptureLost(
      winrt::auto_revoke, [weak](winrt::Windows::Foundation::IInspectable const&, rnw::ComponentView const&) {
        auto strong = weak.get();
        const std::shared_ptr<NvWinHost> host = strong ? strong->host : nullptr;
        if (!host || strong->active_pointer_count == 0u) return;
        const auto pointers = strong->active_pointers;
        const size_t count = strong->active_pointer_count;
        strong->active_pointer_count = 0u;
        for (size_t i = 0u; i < count; ++i) {
          (void)host->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, pointers[i].id, pointers[i].type);
        }
      });
  user_data->pointer_exited_revoker = view.PointerExited(winrt::auto_revoke, forward(NV_INTERACTION_EVENT_POINTER_LEAVE));
  user_data->destroying_revoker = view.Destroying(
      winrt::auto_revoke, [weak](winrt::Windows::Foundation::IInspectable const&, rnw::ComponentView const&) {
        if (auto strong = weak.get()) {
          strong->active_pointer_count = 0u;
          strong->event_emitter = nullptr;
          if (strong->host != nullptr) strong->host->set_wake_poster({});
          strong->host.reset();
        }
      });
  return user_data;
}

}  // namespace

std::shared_ptr<NvWinHost> get_nv_host_from_component_view(rnw::ComponentView const& view) {
  auto user_data = get_user_data(view);
  return user_data ? user_data->host : nullptr;
}

bool register_nv_rnw_component(rnw::IReactPackageBuilder const& package_builder, NvRnwComponentRegistrationConfig config) {
  if (!package_builder) return false;
  auto fabric_builder = package_builder.try_as<rnw::IReactPackageBuilderFabric>();
  if (!fabric_builder) return false;

  const winrt::hstring component_name{config.component_name};
  fabric_builder.AddViewComponent(component_name, [config = std::move(config)](
                                                             rnw::IReactViewComponentBuilder const& builder) {
    auto comp_builder = builder.as<rnw_comp::IReactCompositionViewComponentBuilder>();
    if (config.use_content_island) {
      comp_builder.SetContentIslandComponentViewInitializer([config](rnw_comp::ContentIslandComponentView const& view) {
        auto user_data = initialize_view_host(view, config);
        if (config.create_content_island) {
          if (auto island = config.create_content_island(view, user_data->host)) view.Connect(island);
        }
        if (config.on_view_initialized) config.on_view_initialized(view, user_data->host);
      });
    } else {
      comp_builder.SetViewComponentViewInitializer([config](rnw_comp::ViewComponentView const& view) {
        auto user_data = initialize_view_host(view, config);
        if (config.on_view_initialized) config.on_view_initialized(view, user_data->host);
      });
    }
    comp_builder.SetUpdateLayoutMetricsHandler(
        [](rnw::ComponentView const& source, rnw::LayoutMetrics const& metrics, rnw::LayoutMetrics const&) {
          const auto user_data = get_user_data(source);
          if (const std::shared_ptr<NvWinHost> host = user_data ? user_data->host : nullptr) {
            host->set_surface_size(metrics.Frame.Width, metrics.Frame.Height, metrics.PointScaleFactor);
          }
        });
    builder.SetUpdateEventEmitterHandler([](rnw::ComponentView const& source, rnw::EventEmitter const& emitter) {
      if (auto user_data = get_user_data(source)) user_data->event_emitter = emitter;
    });
    builder.SetCustomCommandHandler([](rnw::ComponentView const& source, rnw::HandleCommandArgs const& args) {
      auto user_data = get_user_data(source);
      // A strong copy: the pump / reload may run app code that destroys the view.
      const std::shared_ptr<NvWinHost> host = user_data ? user_data->host : nullptr;
      if (!host) return;
      const auto cmd = args.CommandName();
      if (cmd == L"render") {
        (void)host->pump();
        args.Handled(true);
      } else if (cmd == L"reloadDylib") {
        auto reader = args.CommandArgs();
        if (reader && reader.ValueType() == rnw::JSValueType::Array && reader.GetNextArrayItem() &&
            reader.ValueType() == rnw::JSValueType::String) {
          (void)host->reload_dylib(winrt::to_string(reader.GetString()));
          args.Handled(true);
        }
      }
    });
  });
  return true;
}

}  // namespace nv::win

#endif  // defined(_WIN32) && defined(NV_WITH_RNW_FABRIC) && NV_WITH_RNW_FABRIC
