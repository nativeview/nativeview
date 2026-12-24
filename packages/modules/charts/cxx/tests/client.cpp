// Verifies `nv::hybrid::ChartsClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_charts`.

#include <nv/charts/ChartsHybridSpec.generated.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 6 && !src.empty(); ++i) {
    if (std::filesystem::is_regular_file(src / "Cargo.lock", ec)) return src;
    src = src.parent_path();
  }
  return {};
}

std::string dylib_name(const char* stem) {
#if defined(_WIN32)
  return std::string(stem) + ".dll";
#elif defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

nv::hybrid::ChartSpec make_bar_spec() {
  nv::hybrid::ChartSpec spec{};
  spec.kind = nv::hybrid::ChartKind::Bar;
  spec.horizontal = false;
  spec.showGrid = true;
  spec.showAxes = true;
  spec.showLegend = true;
  spec.yScale = nv::hybrid::AxisScale::Linear;
  spec.yFormat = nv::hybrid::AxisFormat::Number;
  spec.weighting = nv::hybrid::TreemapWeighting::Sqrt;
  spec.xTitle = "Quarter";
  spec.yTitle = "USD";
  spec.xLabels = {"Q1", "Q2", "Q3", "Q4"};
  nv::hybrid::ChartSeries rev{};
  rev.name = "Revenue";
  rev.colorSlot = nv::hybrid::ChartColorSlot::Series0;
  rev.points = {{0.0f, 42.0f, ""}, {1.0f, 58.0f, ""}, {2.0f, 71.0f, ""}, {3.0f, 84.0f, ""}};
  spec.series.push_back(std::move(rev));
  spec.referenceLines.push_back(
      {nv::hybrid::ChartAxis::Y, 75.0f, nv::hybrid::ChartColorSlot::Threshold, true, "Goal"});
  return spec;
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_CHARTS_DYLIB", "nativeview_charts");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build charts` to execute live C++ ChartsClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_h = LoadLibraryA(rt_path.c_str());
  require(rt_h != nullptr, "LoadLibrary(nv_runtime) failed");
  HMODULE mod_h = LoadLibraryA(mod_path.c_str());
  require(mod_h != nullptr, "LoadLibrary(nativeview_charts) failed");
  auto get_iface = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_h, "nv_runtime_get_interface"));
  auto unregister_mod = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_h, "nv_mod_charts_unregister_runtime"));
#else
  void* rt_h = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_h != nullptr, "dlopen(nv_runtime) failed");
  void* mod_h = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_h != nullptr, "dlopen(nativeview_charts) failed");
  auto get_iface = reinterpret_cast<GetIfaceFn>(dlsym(rt_h, "nv_runtime_get_interface"));
  auto unregister_mod = reinterpret_cast<UnregisterFn>(dlsym(mod_h, "nv_mod_charts_unregister_runtime"));
#endif
  require(get_iface != nullptr, "nv_runtime_get_interface missing");

  const NvRuntimeApi* api = get_iface(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "NvRuntimeApi unavailable");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create failed");
  auto transport = std::make_shared<nv::host::RuntimeRouterTransport>(*session);

  nv::hybrid::ChartsClient client(transport);

  // 1. Default palettes & tile visibility
  auto dark = client.default_palette(nv::hybrid::ChartTheme::Dark);
  require(dark.has_value(), "default_palette(Dark) failed");
  auto light = client.default_palette(nv::hybrid::ChartTheme::Light);
  require(light.has_value() && light->bg != dark->bg, "Light palette should differ from Dark");

  auto vis = client.tile_label_visibility(80.0f, 48.0f, true);
  require(vis.has_value() && vis->showLabel && vis->showDetail, "large tile shows label+detail");
  auto small_vis = client.tile_label_visibility(20.0f, 12.0f, true);
  require(small_vis.has_value() && !small_vis->showLabel && !small_vis->showDetail, "tiny tile hides labels");

  // 2. Standalone SVG & Web SVG rendering
  const auto bar = make_bar_spec();
  auto svg = client.render_standalone_svg_themed(bar, nv::hybrid::ChartTheme::Dark, 640.0f, 320.0f);
  require(svg.has_value(), "render_standalone_svg_themed failed");
  require(svg->starts_with("<svg ") && svg->ends_with("</svg>"), "valid standalone SVG envelope");
  require(svg->find("Revenue") != std::string::npos && svg->find("Goal") != std::string::npos, "SVG contains labels");

  auto svg_light = client.render_standalone_svg(bar, *light, 640.0f, 320.0f);
  require(svg_light.has_value() && svg_light->find("#ffffff") != std::string::npos, "light SVG uses white bg");

  nv::hybrid::ChartSpec hm{};
  hm.kind = nv::hybrid::ChartKind::Heatmap;
  hm.xLabels = {"Mon", "Tue"};
  hm.yLabels = {"API", "DB"};
  hm.heatmapCells = {
      {0, 0, 12.0f, nv::hybrid::ChartColorSlot::Series0, "12"},
      {1, 1, 41.0f, nv::hybrid::ChartColorSlot::Series2, "41"},
  };
  nv::hybrid::WebSvgOptions web_opts{true, nv::hybrid::ChartSelection{1, 1}};
  auto web_svg = client.render_web_svg(hm, "Errors", "Service errors", 320.0f, 180.0f, web_opts);
  require(web_svg.has_value(), "render_web_svg failed");
  require(web_svg->find("var(--nv-chart-") != std::string::npos, "web SVG uses CSS vars");
  require(web_svg->find("data-selected=\"true\"") != std::string::npos, "web SVG marks selected cell");

  // 3. Treemap layout & hit-testing
  std::vector<nv::hybrid::TreemapGroupInput> groups{
      {0, nv::hybrid::ChartColorSlot::Series0, "Core"},
      {1, nv::hybrid::ChartColorSlot::Series1, "Modules"},
  };
  std::vector<nv::hybrid::TreemapTileInput> items{
      {0, 0, 60.0f, nv::hybrid::ChartColorSlot::Series0, false, "runtime", "60 KB"},
      {0, 1, 30.0f, nv::hybrid::ChartColorSlot::Series2, true, "codec", "30 KB"},
      {1, 0, 45.0f, nv::hybrid::ChartColorSlot::Series1, false, "charts", "45 KB"},
  };
  auto tm = client.layout_treemap(groups, items, nv::hybrid::TreemapWeighting::Sqrt, 640.0f, 360.0f);
  require(tm.has_value() && tm->groups.size() == 2 && tm->tiles.size() == 3, "treemap layout sizes");

  nv::hybrid::ChartSpec tm_spec{};
  tm_spec.kind = nv::hybrid::ChartKind::Treemap;
  tm_spec.weighting = nv::hybrid::TreemapWeighting::Raw;
  tm_spec.treemapGroups.push_back(
      {"All", nv::hybrid::ChartColorSlot::Series0,
       {{"Only", "100%", 100.0f, nv::hybrid::ChartColorSlot::Series0, false}}});
  auto hit = client.hit_test_chart(tm_spec, 400.0f, 300.0f, 200.0f, 150.0f);
  require(hit.has_value() && hit->has_value() && (*hit)->groupIdx == 0 && (*hit)->itemIdx == 0, "treemap hit");
  auto miss = client.hit_test_chart(tm_spec, 400.0f, 300.0f, -10.0f, -10.0f);
  require(miss.has_value() && !miss->has_value(), "outside hit returns empty");

  // 4. Nice-tick axis, formatting, and X tick thinning
  auto axis = client.compute_nice_axis(
      0.0f, 84.0f, nv::hybrid::AxisScale::Linear, nv::hybrid::AxisFormat::Percent, 5, std::nullopt, std::nullopt);
  require(axis.has_value() && axis->max >= 84.0f && axis->ticks.size() >= 2, "nice axis ticks");
  auto fmt = client.format_axis_value(2048.0, nv::hybrid::AxisFormat::Bytes);
  require(fmt.has_value() && *fmt == "2KB", "format_axis_value bytes");
  auto idxs = client.select_x_tick_indices(10, 200.0f, 60.0f);
  require(idxs.has_value() && !idxs->empty() && idxs->front() == 0 && idxs->back() == 9, "x tick thinning");

  if (unregister_mod != nullptr) unregister_mod();
  std::cout << "C++ ChartsClient live test passed.\n";
  return 0;
}
