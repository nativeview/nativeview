// `PaintFrame`: where a node paints, and its accumulated `nv.transform` (2D affine and 4x4
// projective 3D matrices of `nv::host::Transform2D` composed from the root down, like Skia).
#include <nv/windows/visual_tree.hpp>

#include <algorithm>

namespace nv::win {

namespace {

/// `node`'s own 2D `nv.transform` as a surface matrix for its box at `rect`: `T(r) * M * T(-r)`.
host::Affine2D own_matrix(const WinNodeVisual& node, const Rect& rect) noexcept {
  if (!node.transform.has_transform_ops()) return {};
  return node.transform.matrix(rect.width, rect.height).about(-rect.x, -rect.y);
}

void compose_3d(PaintFrame& f, const host::Mat4& parent_child_mat, bool parent_has_3d,
                const WinNodeVisual& node) noexcept {
  f.has_3d = parent_has_3d || node.transform.has_3d();
  if (!f.has_3d) {
    f.transform_3d = host::Mat4::from_affine_2d(f.transform);
    f.child_mat_3d = f.transform_3d;
    return;
  }
  const host::Mat4 own_local = node.transform.has_transform_ops()
                                   ? node.transform.surface_matrix_3d(f.rect.x, f.rect.y, f.rect.width, f.rect.height)
                                   : host::Mat4::identity();
  f.transform_3d = parent_child_mat * own_local;
  f.backface_culled = node.transform.is_backface_hidden() &&
                      f.transform_3d.is_backface(f.rect.x + f.rect.width * 0.5f, f.rect.y + f.rect.height * 0.5f);
  f.transform = f.transform_3d.to_affine_2d();
  host::Mat4 cm = node.transform.is_preserve_3d() ? f.transform_3d : f.transform_3d.flatten_z();
  host::Mat4 persp{};
  if (node.transform.child_perspective_matrix(f.rect.x, f.rect.y, f.rect.width, f.rect.height, persp)) {
    cm = cm * persp;
  }
  f.child_mat_3d = cm;
}

}  // namespace

PaintFrame PaintFrame::child(float sx, float sy, bool parent_clips, const WinNodeVisual& node) const noexcept {
  PaintFrame f;
  const Rect& eff = node.effective_local();
  f.rect = Rect{rect.x + eff.x + node.sticky_dx - sx, rect.y + eff.y + node.sticky_dy - sy,
                eff.width, eff.height};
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
  const bool parent_vis =
      node.stacking_host_id == 0u ? visible
      : node.promoted_parent_visibility == NV_VISIBILITY_HIDDEN  ? false
      : node.promoted_parent_visibility == NV_VISIBILITY_VISIBLE ? true
                                                                  : visible;
  f.visible = node.display_none               ? false
              : vis == NV_VISIBILITY_HIDDEN  ? false
              : vis == NV_VISIBILITY_VISIBLE ? true
                                              : parent_vis;
  f.opacity = opacity * node.visual.opacity;
  f.transform = transform * own_matrix(node, f.rect);
  const host::Mat4 parent_mat = has_3d ? child_mat_3d : host::Mat4::from_affine_2d(transform);
  compose_3d(f, parent_mat, has_3d, node);
  return f;
}

PaintFrame PaintFrame::overlay(const Rect& at, const WinNodeVisual& node) noexcept {
  PaintFrame f;
  f.rect = at;
  f.visible = !node.display_none && node.visual.visibility != NV_VISIBILITY_HIDDEN;
  f.opacity = node.visual.opacity;
  f.transform = own_matrix(node, at);
  compose_3d(f, host::Mat4::identity(), false, node);
  return f;
}

bool PaintFrame::hit(float px, float py) const noexcept {
  if (!visible || opacity <= 0.0f || backface_culled) return false;
  float lx = 0.0f, ly = 0.0f, cx = px, cy = py;
  if (!local_point(px, py, lx, ly) || !rect.contains(lx, ly)) return false;
  return !clipped || (clip_transform.inverse_map(px, py, cx, cy) && clip.contains(cx, cy));
}

bool PaintFrame::hit_outset(float px, float py, host::HitOutset outset) const noexcept {
  if (outset.is_zero() || !visible || opacity <= 0.0f || backface_culled) return false;
  float lx = 0.0f, ly = 0.0f, cx = px, cy = py;
  if (!local_point(px, py, lx, ly) || !outset.contains(lx - rect.x, ly - rect.y, rect.width, rect.height)) {
    return false;
  }
  return !clipped || (clip_transform.inverse_map(px, py, cx, cy) && clip.contains(cx, cy));
}

Rect PaintFrame::painted(const Rect& r) const noexcept {
  if (!has_3d && transform.is_identity()) return r;
  if (has_3d) {
    const float xs[4] = {r.x, r.right(), r.x, r.right()};
    const float ys[4] = {r.y, r.y, r.bottom(), r.bottom()};
    float l = 0.0f, t = 0.0f, rr = 0.0f, b = 0.0f;
    for (int i = 0; i < 4; ++i) {
      float px = 0.0f, py = 0.0f;
      if (!transform_3d.map_point_2d(xs[i], ys[i], px, py)) return Rect{-1e6f, -1e6f, 2e6f, 2e6f};
      if (i == 0) { l = rr = px; t = b = py; }
      else { l = std::min(l, px); t = std::min(t, py); rr = std::max(rr, px); b = std::max(b, py); }
    }
    return Rect{l, t, rr - l, b - t};
  }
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
