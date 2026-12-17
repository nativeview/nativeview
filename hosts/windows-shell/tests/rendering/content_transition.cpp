// Live kitchen-sink `cdylib` (`NV_TEST_KITCHEN_SINK_DYLIB`) in the Direct2D host: the OpenType
// typography card's rolling balance (`nativeview_motion::content::TransitionText`, numeric
// content transition). Real frames, real clock, painted offscreen through Direct2D:
//   - pressing "+£2.50" rolls only the changed digits: old and new glyphs are both in the tree,
//     moved vertically and clipped to their line, while `£` stays put; it settles on `£35.00`;
//   - OS reduced motion (`set_reduced_motion`) cross-fades in place: nothing moves, and the
//     leaving glyph stays visible while it fades;
//   - `NV_TEST_FRAMES_DIR` (optional) receives the painted frames as PNGs for inspection.
#include "../helpers.hpp"

#include <nv/windows/host_window.hpp>

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <string>
#include <thread>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

std::string env(const char* name) {
  std::string out;
#ifdef _MSC_VER
  char* raw = nullptr;
  size_t len = 0u;
  if (_dupenv_s(&raw, &len, name) == 0 && raw != nullptr) {
    out.assign(raw);
    std::free(raw);
  }
#else
  if (const char* raw = std::getenv(name); raw != nullptr) out.assign(raw);
#endif
  return out;
}

/// `text` without zero-width struts (`U+200B`, which every rolling glyph paragraph starts with).
std::string visible(std::string text) {
  for (size_t at; (at = text.find("\xE2\x80\x8B")) != std::string::npos;) text.erase(at, 3u);
  return text;
}

struct Glyph {
  std::string text;
  Rect rect;
  float dy = 0.0f;  // vertical offset of its accumulated transform
  float opacity = 1.0f;
  bool clipped = false;
};

/// Painted glyph paragraphs between the `from` and `to` captions (the tabular balance), x order.
std::vector<Glyph> balance(const NvWinHost& host, float from, float to) {
  struct Scan {
    float from, to;
    std::vector<Glyph> out;
    bool enter(const WinNodeVisual& n, const PaintFrame& f) {
      const std::string t = visible(n.text);
      if (!t.empty() && f.visible && f.rect.y >= from && f.rect.y < to) {
        out.push_back({t, f.rect, f.transform.ty, f.opacity, f.clipped});
      }
      return true;
    }
    void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
  } scan{from, to, {}};
  host.visual_tree().walk(scan);
  std::stable_sort(scan.out.begin(), scan.out.end(), [](const Glyph& a, const Glyph& b) { return a.rect.x < b.rect.x; });
  return scan.out;
}

std::string joined(const std::vector<Glyph>& gs) {
  std::string s;
  for (const Glyph& g : gs) s += g.text;
  return s;
}

const WinNodeVisual* text_node(const NvWinHost& host, std::string_view text) {
  struct Scan {
    std::string_view want;
    const WinNodeVisual* hit = nullptr;
    bool enter(const WinNodeVisual& n, const PaintFrame&) {
      if (hit == nullptr && n.text == want) hit = &n;
      return hit == nullptr;
    }
    void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
  } scan{text};
  host.visual_tree().walk(scan);
  return scan.hit;
}

/// Presses the button labelled `label` (the button around that text).
void press(NvWinHost& host, std::string_view label) {
  const WinNodeVisual* t = text_node(host, label);
  const WinNodeVisual* b = t != nullptr ? host.visual_tree().nearest(t, [](const WinNodeVisual& v) {
    return v.wants(NV_INTERACTION_EVENT_PRESS);
  }) : nullptr;
  NV_CHECK(b != nullptr);
  const auto [x, y] = center(host, b->id);
  NV_CHECK((click(host, x, y) & NV_POINTER_OUTCOME_TARGETED) != 0u);
}

/// Pumps real 16 ms frames for `ms`, collecting the balance glyphs of each.
std::vector<std::vector<Glyph>> pump_for(NvWinHost& host, int ms, float from, float to) {
  std::vector<std::vector<Glyph>> frames;
  const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(ms);
  while (std::chrono::steady_clock::now() < deadline) {
    std::this_thread::sleep_for(std::chrono::milliseconds(16));
    (void)host.pump();
    frames.push_back(balance(host, from, to));
  }
  return frames;
}

/// `NV_TEST_FRAMES_DIR`: one PNG per press at 0, 30, 60, ... ms into the roll (writing a frame
/// takes longer than the roll, so each offset gets its own press and settles before the next).
void film(NvWinHost& host, const std::string& dir, const char* tag, float from, float to, float w, float h) {
  for (int at = 0; at <= 330; at += 30) {
    press(host, "+£2.50");
    (void)pump_for(host, at, from, to);
    std::string error;
    const std::string path = dir + "/" + tag + "_" + (at < 100 ? (at < 10 ? "00" : "0") : "") + std::to_string(at) + "ms.png";
    NV_CHECK(render_visual_tree_to_png(host.visual_tree(), host.text_measurer(), static_cast<uint32_t>(w),
                                       static_cast<uint32_t>(h), 1.0f, path, &error));
    (void)pump_for(host, 1200, from, to);
  }
}

void test_kitchen_sink_balance_rolls() {
  const std::string dylib = env("NV_TEST_KITCHEN_SINK_DYLIB");
  if (dylib.empty()) return;
  const std::string frames_dir = env("NV_TEST_FRAMES_DIR");
  constexpr float kW = 1280.0f, kH = 6000.0f;  // tall enough to lay out the whole overview
  const auto host_owner = make_host(WinHostConfig{.width = kW, .height = kH});
  NvWinHost& host = *host_owner;
  h::ModuleError err = h::ModuleError::None;
  std::string msg;
  NV_CHECK(host.load_dylib(dylib.c_str(), &err, &msg) && err == h::ModuleError::None);
  (void)host.session().set_reduced_motion(false);
  (void)host.pump();

  const WinNodeVisual* tab = text_node(host, "tabular-nums");
  const WinNodeVisual* prop = text_node(host, "proportional-nums");
  NV_CHECK(tab != nullptr && prop != nullptr);
  const float from = abs_rect(host, tab->id).bottom(), to = abs_rect(host, prop->id).y;
  NV_CHECK(joined(balance(host, from, to)) == "£32.50");

  // +£2.50: £32.50 -> £35.00. `£`, `3` and the last `0` stay; `2` and `5` roll (old and new
  // glyph in flight together).
  press(host, "+£2.50");
  const auto frames = pump_for(host, 1500, from, to);
  size_t most = 0u, moving = 0u, clipped_moving = 0u;
  for (const auto& f : frames) {
    most = std::max(most, f.size());
    for (const Glyph& g : f) {
      if (std::fabs(g.dy) > 1.0f) {
        ++moving;
        clipped_moving += g.clipped ? 1u : 0u;
        NV_CHECK(g.text != "£" && g.text != "3");  // unchanged glyphs never move
      }
    }
  }
  NV_CHECK(most >= 8u);  // 6 settled glyphs plus leaving ones mid-roll
  NV_CHECK(moving > 0u && clipped_moving == moving);
  const auto settled = frames.back();
  NV_CHECK(joined(settled) == "£35.00" && settled.size() == 6u);
  for (const Glyph& g : settled) NV_CHECK(std::fabs(g.dy) <= 0.5f && g.opacity > 0.99f);

  // OS reduced motion (what the window reports on `WM_SETTINGCHANGE`): a cross-fade in place,
  // nothing moves; £35.00 -> £37.50.
  NV_CHECK(host.session().set_reduced_motion(true) == NV_RUNTIME_OK);
  (void)host.pump();
  press(host, "+£2.50");
  const auto calm = pump_for(host, 1500, from, to);
  bool faded = false;
  for (const auto& f : calm) {
    for (const Glyph& g : f) {
      NV_CHECK(std::fabs(g.dy) <= 0.5f);
      faded = faded || (g.opacity > 0.01f && g.opacity < 0.99f);
    }
  }
  NV_CHECK(faded);
  NV_CHECK(joined(calm.back()) == "£37.50");

  if (!frames_dir.empty()) {
    film(host, frames_dir, "d2d_reduced", from, to, kW, kH);
    NV_CHECK(host.session().set_reduced_motion(false) == NV_RUNTIME_OK);
    film(host, frames_dir, "d2d_roll", from, to, kW, kH);
  }
}

}  // namespace

void nv_test_win_content_transition() { test_kitchen_sink_balance_rolls(); }
