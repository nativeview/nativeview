#include <nv/charts/ChartsHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

class LocalChartsTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_CHARTS_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_CHARTS_METHOD_RENDER_STANDALONE_SVG_THEMED) {
      nv::hybrid::WireReader r(request);
      auto spec = nv::hybrid::ChartSpec::decode_wire(r);
      (void)r.read_u32();
      (void)r.read_f32();
      (void)r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const std::string title = spec.series.empty() ? "Chart" : spec.series[0].name;
      const std::string svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>" + title + "</text></svg>";
      return std::vector<uint8_t>(svg.begin(), svg.end());
    }
    if (method_id == NV_MOD_CHARTS_METHOD_LAYOUT_TREEMAP) {
      nv::hybrid::WireReader r(request);
      const uint32_t gn = r.read_u32();
      std::vector<nv::hybrid::TreemapGroupInput> groups;
      for (uint32_t i = 0; i < gn; ++i) groups.push_back(nv::hybrid::TreemapGroupInput::decode_wire(r));
      const uint32_t tn = r.read_u32();
      std::vector<nv::hybrid::TreemapTileInput> tiles;
      for (uint32_t i = 0; i < tn; ++i) tiles.push_back(nv::hybrid::TreemapTileInput::decode_wire(r));
      (void)r.read_u32();
      (void)r.read_f32();
      (void)r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::TreemapLayout out{};
      for (const auto& g : groups) {
        out.groups.push_back({g.groupIdx, {0.0f, 0.0f, 1.0f, 1.0f}, {0.0f, 0.0f, 1.0f, 0.1f},
                              {0.0f, 0.1f, 1.0f, 0.9f}, g.colorSlot, true, 0, static_cast<uint32_t>(tiles.size())});
      }
      for (const auto& t : tiles) {
        out.tiles.push_back({t.groupIdx, t.itemIdx, {0.0f, 0.1f, 0.5f, 0.9f}, t.colorSlot, t.hatched, true, true});
      }
      out.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_CHARTS_METHOD_FORMAT_AXIS_VALUE) {
      nv::hybrid::WireReader r(request);
      (void)r.read_f64();
      (void)r.read_u32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const std::string out = "2KB";
      return std::vector<uint8_t>(out.begin(), out.end());
    }
    return nv::host::Unexpected<nv::hybrid::DirectError>(
        nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalChartsTransport>());

  // #region quickstart
  nv::hybrid::ChartsClient charts;

  nv::hybrid::ChartSpec spec{};
  spec.kind = nv::hybrid::ChartKind::Bar;
  spec.showGrid = true;
  spec.showAxes = true;
  spec.showLegend = true;
  spec.yScale = nv::hybrid::AxisScale::Linear;
  spec.yFormat = nv::hybrid::AxisFormat::Number;
  spec.weighting = nv::hybrid::TreemapWeighting::Sqrt;
  spec.xLabels = {"Q1", "Q2", "Q3", "Q4"};
  spec.series.push_back({
      "Revenue",
      nv::hybrid::ChartColorSlot::Series0,
      false,
      false,
      {{0.0f, 42.0f, ""}, {1.0f, 58.0f, ""}, {2.0f, 71.0f, ""}, {3.0f, 84.0f, ""}},
  });

  const std::string svg = charts.render_standalone_svg_themed(spec, nv::hybrid::ChartTheme::Dark, 640.0f, 320.0f).value();
  assert(svg.starts_with("<svg ") && svg.find("Revenue") != std::string::npos);

  const auto treemap = charts.layout_treemap(
      {{0, nv::hybrid::ChartColorSlot::Series0, "Core"}},
      {{0, 0, 60.0f, nv::hybrid::ChartColorSlot::Series0, false, "runtime", "60 KB"}},
      nv::hybrid::TreemapWeighting::Sqrt,
      640.0f,
      360.0f).value();
  assert(treemap.tiles.size() == 1);

  const std::string label = charts.format_axis_value(2048.0, nv::hybrid::AxisFormat::Bytes).value();
  assert(label == "2KB");
  // #endregion quickstart

  std::cout << "C++ ChartsClient example passed (" << svg.size() << " B SVG)\n";
  return 0;
}
