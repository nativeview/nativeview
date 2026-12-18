// `PaintFrame`: where a node paints, and its accumulated `nv.transform` (the reference matrix of
// `nv::host::Transform2D` composed from the root down, in surface coordinates, like Skia).
#include <nv/windows/visual_tree.hpp>

#include <algorithm>

namespace nv::win {

namespace {

/// `node`'s own `nv.transform` as a surface matrix for its box at `rect`: `T(r) * M * T(-r)`.
host::Affine2D own_matrix(const WinNodeVisual& node, const Rect& rect) noexcept {
  if (node.transform.is_identity()) return {};
  return node.transform.matrix(rect.width, rect.height).about(-rect.x, -rect.y);
}

}  // namespace

PaintFrame PaintFrame::child(float sx, float sy, bool parent_clips, const WinNodeVisual& node) const noexcept {
  PaintFrame f;
  f.rect = Rect{rect.x + node.local.x - sx, rect.y + node.local.y - sy, node.local.width, node.local.height};
  f.clip = clip;
  f.clipped = clipped;
  f.clip_transform = clip_transform;
  if (parent_clips) {
    // Clips set under different transforms do not intersect in one space: the innermost wins.
    f.clip = clipped && clip_transform == transform ? clip.intersect(rect) : rect;
    f.clipped = true;
    f.clip_transform = transform;
  }
  const uint8_t vis = node.visual.visibility;
  f.visible = node.display_none               ? false
              : vis == NV_VISIBILITY_HIDDEN  ? false
              : vis == NV_VISIBILITY_VISIBLE ? true
                                              : visible;
  f.opacity = opacity * node.visual.opacity;
  f.transform = transform * own_matrix(node, f.rect);
  return f;
}

PaintFrame PaintFrame::overlay(const Rect& at, const WinNodeVisual& node) noexcept {
  PaintFrame f;
  f.rect = at;
  f.visible = !node.display_none && node.visual.visibility != NV_VISIBILITY_HIDDEN;
  f.opacity = node.visual.opacity;
  f.transform = own_matrix(node, at);
  return f;
}

bool PaintFrame::hit(float px, float py) const noexcept {
  if (!visible || opacity <= 0.0f) return false;
  float lx = 0.0f, ly = 0.0f, cx = px, cy = py;
  if (!local_point(px, py, lx, ly) || !rect.contains(lx, ly)) return false;
  return !clipped || (clip_transform.inverse_map(px, py, cx, cy) && clip.contains(cx, cy));
}

bool PaintFrame::hit_outset(float px, float py, host::HitOutset outset) const noexcept {
  if (outset.is_zero() || !visible || opacity <= 0.0f) return false;
  float lx = 0.0f, ly = 0.0f, cx = px, cy = py;
  if (!local_point(px, py, lx, ly) || !outset.contains(lx - rect.x, ly - rect.y, rect.width, rect.height)) {
    return false;
  }
  return !clipped || (clip_transform.inverse_map(px, py, cx, cy) && clip.contains(cx, cy));
}

Rect PaintFrame::painted(const Rect& r) const noexcept {
  if (transform.is_identity()) return r;
  const auto map = [&](float x, float y) {
    return std::pair{transform.a * x + transform.c * y + transform.tx, transform.b * x + transform.d * y + transform.ty};
  };
  const std::pair<float, float> corners[] = {map(r.x, r.y), map(r.right(), r.y), map(r.x, r.bottom()), map(r.right(), r.bottom())};
  float l = corners[0].first, t = corners[0].second, rr = l, b = t;
  for (const auto& [x, y] : corners) {
    l = std::min(l, x);
    t = std::min(t, y);
    rr = std::max(rr, x);
    b = std::max(b, y);
  }
  return Rect{l, t, rr - l, b - t};
}

}  // namespace nv::win
