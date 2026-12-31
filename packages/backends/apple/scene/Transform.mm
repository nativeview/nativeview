// `nv.transform` on UIKit / AppKit views: the node's paint matrix (`nv::host::Transform2D`)
// becomes its layer's `transform`, expressed around the layer's anchor point, while the view's
// frame stays its untransformed layout box.
#import <nv/apple/host_scroll.h>
#import <nv/apple/support.h>
#import "LayerStyle.h"

#include <nv/host/transform.hpp>

#import <objc/runtime.h>
#if TARGET_OS_OSX
#include <os/lock.h>

#include <string>
#include <unordered_map>
#endif


namespace nv::apple {

CGRect untransformed_frame(NvPlatformView *view) {
  if (view == nil) return CGRectZero;
#if TARGET_OS_OSX
  return view.frame;
#else
  const CGPoint c = view.center, a = view.layer.anchorPoint;
  const CGSize s = view.bounds.size;
  return CGRectMake(c.x - s.width * a.x, c.y - s.height * a.y, s.width, s.height);
#endif
}

namespace {

/// Whether the space `view`'s frame (and its layer's position) lives in points Y down.
bool parent_space_y_down(NvPlatformView *view) {
#if TARGET_OS_OSX
  return view.superview == nil || view.superview.isFlipped;
#else
  (void)view;
  return true;
#endif
}

#if TARGET_OS_OSX
// AppKit rewrites a layer-backed view's `layer.transform` from the view's own geometry whenever
// its frame changes or it (re)enters a window (at the next commit, so no re-apply during a sync
// can win). A layer that paints a node transform is moved to a per-class runtime subclass whose
// `setTransform:` (`setAffineTransform:` lands there too) substitutes the node's matrix, the
// mechanism KVO uses for its observed objects. KVO-swizzled layers keep their class.
char kOwnedTransformKey;
#endif
char kPreserve3dFlagKey;
char kOwnMat3dKey;

#if TARGET_OS_OSX
/// Owned subclass -> its base class's `setTransform:`. Layers are main-thread objects, but
/// `CATransaction` may commit (and call `setTransform:`) off the main thread: guard the map.
std::unordered_map<Class, IMP> &owned_classes() {
  static std::unordered_map<Class, IMP> super_imps;
  return super_imps;
}
os_unfair_lock g_owned_lock = OS_UNFAIR_LOCK_INIT;

IMP owned_super_imp(CALayer *layer) {
  os_unfair_lock_lock(&g_owned_lock);
  IMP imp = nullptr;
  for (Class c = object_getClass(layer); c != nil && imp == nullptr; c = class_getSuperclass(c)) {
    if (const auto it = owned_classes().find(c); it != owned_classes().end()) imp = it->second;
  }
  os_unfair_lock_unlock(&g_owned_lock);
  return imp;
}

void owned_set_transform(CALayer *self, SEL cmd, CATransform3D transform) {
  NSValue *owned = objc_getAssociatedObject(self, &kOwnedTransformKey);
  const IMP base = owned_super_imp(self);
  if (base == nullptr) return;
  reinterpret_cast<void (*)(id, SEL, CATransform3D)>(base)(self, cmd, owned != nil ? owned.CATransform3DValue : transform);
}

/// Moves `layer` to its owned subclass (once); `false` when it cannot (a KVO-swizzled layer).
bool own_layer_transform(CALayer *layer) {
  if (owned_super_imp(layer) != nullptr) return true;
  Class base = object_getClass(layer);
  if (base != [layer class]) return false;
  Method m = class_getInstanceMethod(base, @selector(setTransform:));
  if (m == nullptr) return false;
  const std::string name = std::string("NvOwnedTransform_") + class_getName(base);
  Class sub = objc_getClass(name.c_str());
  if (sub == nil) {
    sub = objc_allocateClassPair(base, name.c_str(), 0);
    if (sub == nil) return false;
    class_addMethod(sub, @selector(setTransform:), reinterpret_cast<IMP>(owned_set_transform), method_getTypeEncoding(m));
    objc_registerClassPair(sub);
  } else if (class_getSuperclass(sub) != base) {
    return false;  // an unrelated class took the name
  }
  os_unfair_lock_lock(&g_owned_lock);
  owned_classes().try_emplace(sub, method_getImplementation(m));
  os_unfair_lock_unlock(&g_owned_lock);
  object_setClass(layer, sub);
  return true;
}
#endif

CATransform3D to_ca(const nv::host::Mat4 &mat) {
  CATransform3D t = CATransform3DIdentity;
  t.m11 = mat.m[0];  t.m12 = mat.m[1];  t.m13 = mat.m[2];  t.m14 = mat.m[3];
  t.m21 = mat.m[4];  t.m22 = mat.m[5];  t.m23 = mat.m[6];  t.m24 = mat.m[7];
  t.m31 = mat.m[8];  t.m32 = mat.m[9];  t.m33 = mat.m[10]; t.m34 = mat.m[11];
  t.m41 = mat.m[12]; t.m42 = mat.m[13]; t.m43 = mat.m[14]; t.m44 = mat.m[15];
  return t;
}

nv::host::Mat4 from_ca(const CATransform3D &t) noexcept {
  return nv::host::Mat4{{
      static_cast<float>(t.m11), static_cast<float>(t.m12), static_cast<float>(t.m13), static_cast<float>(t.m14),
      static_cast<float>(t.m21), static_cast<float>(t.m22), static_cast<float>(t.m23), static_cast<float>(t.m24),
      static_cast<float>(t.m31), static_cast<float>(t.m32), static_cast<float>(t.m33), static_cast<float>(t.m34),
      static_cast<float>(t.m41), static_cast<float>(t.m42), static_cast<float>(t.m43), static_cast<float>(t.m44),
  }};
}

nv::host::Mat4 conjugate_y_up(const nv::host::Mat4 &m, float h) noexcept {
  const nv::host::Mat4 flip = nv::host::Mat4::translation(0.0f, h, 0.0f) * nv::host::Mat4::scale(1.0f, -1.0f, 1.0f);
  return flip * m * flip;
}

nv::host::Mat4 parent_sublayer_in_child(NvPlatformView *view, float ax, float ay) noexcept {
  CALayer *layer = view.layer;
  CALayer *sup = layer != nil ? layer.superlayer : nil;
  if (sup == nil || CATransform3DIsIdentity(sup.sublayerTransform)) return nv::host::Mat4::identity();
  const nv::host::Mat4 p = from_ca(sup.sublayerTransform);
  const CGFloat sup_ax = sup.bounds.size.width * sup.anchorPoint.x;
  const CGFloat sup_ay = sup.bounds.size.height * sup.anchorPoint.y;
  const float dx = static_cast<float>(layer.position.x - sup_ax);
  const float dy = static_cast<float>(layer.position.y - sup_ay);
  // Express `sup.sublayerTransform` (about `sup`'s anchor) around `layer`'s anchor:
  // `T(-dx, -dy) * P * T(dx, dy)` in anchor-relative coords, then shift to `layer`'s local (0,0) box.
  const nv::host::Mat4 about_anchor = nv::host::Mat4::translation(-dx, -dy, 0.0f) * p * nv::host::Mat4::translation(dx, dy, 0.0f);
  return nv::host::Mat4::translation(ax, ay, 0.0f) * about_anchor * nv::host::Mat4::translation(-ax, -ay, 0.0f);
}

NvPlatformView *sublayer_transform_host(NvPlatformView *view) {
#if !TARGET_OS_OSX
  if ([view conformsToProtocol:@protocol(NvScrollContentHost)]) {
    if (UIView *content = ((id<NvScrollContentHost>)view).nvContentView) return content;
  }
#endif
  return view;
}

}  // namespace

bool set_view_frame(NvPlatformView *view, CGRect frame) {
  if (view == nil || CGRectEqualToRect(untransformed_frame(view), frame)) return false;
  // The system pulls a scroll view that grew at its end back to its new end.
  const HostScroll by_host;
#if TARGET_OS_OSX
  // `NSView.frame` ignores the layer transform (the owned subclass re-applies the node's matrix
  // when AppKit rewrites it from the new geometry).
  view.frame = frame;
#else
  // A `UIView.frame` assigned under a non-identity transform is scaled / rotated by it: place
  // the layout box through `center` + `bounds`, which the transform never distorts.
  const CGPoint a = view.layer.anchorPoint;
  view.bounds = CGRectMake(view.bounds.origin.x, view.bounds.origin.y, frame.size.width, frame.size.height);
  view.center = CGPointMake(frame.origin.x + frame.size.width * a.x, frame.origin.y + frame.size.height * a.y);
#endif
  return true;
}

void set_view_transform(NvPlatformView *view, const nv::host::Transform2D &transform) {
  if (view == nil) return;
#if TARGET_OS_OSX
  // An implicitly layer-backed view gets its layer only once AppKit builds the tree.
  if (!transform.is_identity() && !view.wantsLayer) view.wantsLayer = YES;
#endif
  CALayer *layer = view.layer;
  if (layer == nil) return;
  const CGSize size = untransformed_frame(view).size;
  const auto w = static_cast<float>(size.width), h = static_cast<float>(size.height);
  const auto ax = static_cast<float>(layer.anchorPoint.x) * w;
  const auto ay = static_cast<float>(layer.anchorPoint.y) * h;
  NvPlatformView *sub_host = sublayer_transform_host(view);
  CALayer *sub_layer = sub_host.layer != nil ? sub_host.layer : layer;
  const CGSize sub_size = sub_layer == layer ? size : sub_layer.bounds.size;
  const auto sub_ax = static_cast<float>(sub_layer.anchorPoint.x * sub_size.width);
  const auto sub_ay = static_cast<float>(sub_layer.anchorPoint.y * sub_size.height);
  const bool y_down = parent_space_y_down(view);
  const auto to_layer_ca = [&](const nv::host::Mat4 &m) -> CATransform3D {
    const nv::host::Mat4 adj = y_down ? m : conjugate_y_up(m, h);
    return to_ca(adj.about(ax, ay));
  };
  const auto to_sub_ca = [&](const nv::host::Mat4 &m) -> CATransform3D {
    const nv::host::Mat4 adj = y_down ? m : conjugate_y_up(m, h);
    return to_ca(adj.about(sub_ax, sub_ay));
  };

  CATransform3D next = CATransform3DIdentity;
  CATransform3D next_sub = CATransform3DIdentity;
  nv::host::Mat4 persp{};
  if (transform.child_perspective_matrix(0.0f, 0.0f, w, h, persp)) {
    next_sub = to_sub_ca(persp);
  } else if (transform.is_preserve_3d()) {
    // Core Animation flattens sublayers of a regular `CALayer` unless the 3D transform lives on
    // `sublayerTransform`. Composing an enclosing stage's `sublayerTransform` with this node's 3D
    // matrix into `sublayerTransform` keeps 3D child faces (e.g. a card flip's front & back)
    // unflattened and natively backface-culled via `doubleSided = NO` on both UIKit and AppKit.
    const nv::host::Mat4 own_local = transform.has_transform_ops()
                                         ? (y_down ? transform.matrix_3d(w, h) : conjugate_y_up(transform.matrix_3d(w, h), h))
                                         : nv::host::Mat4::identity();
    const nv::host::Mat4 inherited = parent_sublayer_in_child(view, ax, ay);
    next_sub = to_ca((inherited * own_local).about(sub_ax, sub_ay));
    objc_setAssociatedObject(layer, &kPreserve3dFlagKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    objc_setAssociatedObject(layer, &kOwnMat3dKey, [NSValue valueWithCATransform3D:to_ca(own_local)],
                             OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  } else if (transform.has_transform_ops()) {
    next = to_layer_ca(transform.matrix_3d(w, h));
    objc_setAssociatedObject(layer, &kPreserve3dFlagKey, nil, OBJC_ASSOCIATION_ASSIGN);
    objc_setAssociatedObject(layer, &kOwnMat3dKey, nil, OBJC_ASSOCIATION_ASSIGN);
  } else {
    objc_setAssociatedObject(layer, &kPreserve3dFlagKey, nil, OBJC_ASSOCIATION_ASSIGN);
    objc_setAssociatedObject(layer, &kOwnMat3dKey, nil, OBJC_ASSOCIATION_ASSIGN);
  }

#if TARGET_OS_OSX
  const bool identity = CATransform3DIsIdentity(next);
  if (!identity || owned_super_imp(layer) != nullptr) {
    if (identity || own_layer_transform(layer)) {
      objc_setAssociatedObject(layer, &kOwnedTransformKey, identity ? nil : [NSValue valueWithCATransform3D:next],
                               OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
  }
  if (!CATransform3DEqualToTransform(layer.transform, next)) layer.transform = next;
#else
  // On iOS 26+, `UIVisualEffectView` with `UIGlassEffect` tracks its view transform in
  // `UIView.transform3D` independently of `layer.transform`, so mutating `layer.transform` leaves
  // `view.transform3D` (and frame/compositing/accessibility) stuck on its initial transform.
  if (!CATransform3DEqualToTransform(view.transform3D, next)) view.transform3D = next;
#endif
  if (sub_layer != layer && !CATransform3DIsIdentity(layer.sublayerTransform)) {
    layer.sublayerTransform = CATransform3DIdentity;
  }
  const bool sub_changed = !CATransform3DEqualToTransform(sub_layer.sublayerTransform, next_sub);
  if (sub_changed) sub_layer.sublayerTransform = next_sub;
  const BOOL next_double_sided = transform.is_backface_hidden() ? NO : YES;
  if (layer.doubleSided != next_double_sided) layer.doubleSided = next_double_sided;

  // If this stage's `sublayerTransform` changed, refresh any direct `preserve-3d` subviews whose
  // composed `sublayerTransform` inherited it.
  if (sub_changed) {
    for (NvPlatformView *sub in sub_host.subviews) sync_sublayer_transform_on_attach(sub);
  }
}

void sync_sublayer_transform_on_attach(NvPlatformView *view) {
  sync_blend_mode_superview(view);
  CALayer *sub_layer = view != nil ? view.layer : nil;
  if (sub_layer == nil || objc_getAssociatedObject(sub_layer, &kPreserve3dFlagKey) == nil) return;
  NSValue *own_val = objc_getAssociatedObject(sub_layer, &kOwnMat3dKey);
  const nv::host::Mat4 own_local = own_val != nil ? from_ca(own_val.CATransform3DValue) : nv::host::Mat4::identity();
  const CGSize sub_sz = untransformed_frame(view).size;
  const auto ax = static_cast<float>(sub_layer.anchorPoint.x * sub_sz.width);
  const auto ay = static_cast<float>(sub_layer.anchorPoint.y * sub_sz.height);
  CALayer *target_layer = sublayer_transform_host(view).layer ?: sub_layer;
  const CGSize tgt_sz = target_layer == sub_layer ? sub_sz : target_layer.bounds.size;
  const auto tax = static_cast<float>(target_layer.anchorPoint.x * tgt_sz.width);
  const auto tay = static_cast<float>(target_layer.anchorPoint.y * tgt_sz.height);
  const nv::host::Mat4 inherited = parent_sublayer_in_child(view, ax, ay);
  const CATransform3D composed = to_ca((inherited * own_local).about(tax, tay));
  if (!CATransform3DEqualToTransform(target_layer.sublayerTransform, composed)) target_layer.sublayerTransform = composed;
}

static CATransform3D effective_layer_transform(CALayer *layer) {
#if !TARGET_OS_OSX
  if ([layer.delegate isKindOfClass:[UIView class]]) {
    return ((UIView *)layer.delegate).transform3D;
  }
#endif
  return layer.transform;
}

bool view_is_backface_culled(NvPlatformView *view) noexcept {
  if (view == nil) return false;
  CALayer *layer = view.layer;
  if (layer == nil || layer.doubleSided) return false;
  nv::host::Mat4 cum = from_ca(effective_layer_transform(layer));
  CALayer *cur = layer;
  for (CALayer *sup = cur.superlayer; sup != nil; cur = sup, sup = cur.superlayer) {
    if (!CATransform3DIsIdentity(sup.sublayerTransform)) {
      const CGFloat sup_ax = sup.bounds.size.width * sup.anchorPoint.x;
      const CGFloat sup_ay = sup.bounds.size.height * sup.anchorPoint.y;
      const float dx = static_cast<float>(cur.position.x - sup_ax);
      const float dy = static_cast<float>(cur.position.y - sup_ay);
      const nv::host::Mat4 p =
          nv::host::Mat4::translation(-dx, -dy, 0.0f) * from_ca(sup.sublayerTransform) * nv::host::Mat4::translation(dx, dy, 0.0f);
      cum = p * cum;
      // A `preserve-3d` layer already folded its parent's `sublayerTransform`, so stop before double-applying.
      if (objc_getAssociatedObject(sup, &kPreserve3dFlagKey) != nil) break;
    }
    const CATransform3D sup_t = effective_layer_transform(sup);
    if (!CATransform3DIsIdentity(sup_t)) {
      cum = from_ca(sup_t) * cum;
    }
  }
  return cum.is_backface(0.0f, 0.0f);
}

#if TARGET_OS_OSX
bool untransform_point_for_subview(
    NSView *_Nullable view, NSPoint point_in_superview, NSPoint *_Nonnull out_in_superview) noexcept {
  if (view == nil) return false;
  if (view_is_backface_culled(view)) return false;
  CALayer *layer = view.layer;
  NSView *superview = view.superview;
  CALayer *sup = superview != nil ? superview.layer : nil;
  const bool has_own = layer != nil && !CATransform3DIsIdentity(layer.transform);
  // A `preserve-3d` view folds its superview's `sublayerTransform` into its own `sublayerTransform`
  // for its children, so only non-`preserve-3d` views unproject `sup.sublayerTransform` here.
  const bool is_preserve_3d = layer != nil && objc_getAssociatedObject(layer, &kPreserve3dFlagKey) != nil;
  const bool has_sub = sup != nil && !CATransform3DIsIdentity(sup.sublayerTransform) && !is_preserve_3d;
  if (!has_own && !has_sub) {
    *out_in_superview = point_in_superview;
    return true;
  }
  const NSRect f = view.frame;
  const CGPoint a = layer != nil ? layer.anchorPoint : CGPointMake(0.5, 0.5);
  const float fx = static_cast<float>(f.origin.x), fy = static_cast<float>(f.origin.y);
  const float ax = static_cast<float>(a.x * f.size.width), ay = static_cast<float>(a.y * f.size.height);
  nv::host::Mat4 m = nv::host::Mat4::translation(fx, fy, 0.0f);
  if (has_own) {
    m = m * nv::host::Mat4::translation(ax, ay, 0.0f) * from_ca(layer.transform) *
        nv::host::Mat4::translation(-ax, -ay, 0.0f);
  }
  if (has_sub) {
    const NSRect sb = superview.bounds;
    const float sax = static_cast<float>(sb.origin.x + sup.anchorPoint.x * sb.size.width);
    const float say = static_cast<float>(sb.origin.y + sup.anchorPoint.y * sb.size.height);
    const nv::host::Mat4 m_sub = nv::host::Mat4::translation(sax, say, 0.0f) *
                                 from_ca(sup.sublayerTransform) *
                                 nv::host::Mat4::translation(-sax, -say, 0.0f);
    m = m_sub * m;
  }
  float ux = 0.0f, uy = 0.0f;
  if (!m.unproject_2d(static_cast<float>(point_in_superview.x), static_cast<float>(point_in_superview.y), ux, uy)) {
    return false;
  }
  *out_in_superview = NSMakePoint(static_cast<CGFloat>(fx + ux), static_cast<CGFloat>(fy + uy));
  return true;
}
#endif

void mirror_layer_geometry(CALayer *sibling, CALayer *layer) {
  if (sibling == nil || layer == nil) return;
  CGRect bounds = CGRectMake(0.0, 0.0, layer.bounds.size.width, layer.bounds.size.height);
  const CGPoint anchor = layer.anchorPoint;
  CGPoint position = layer.position;
#if TARGET_OS_OSX
  // AppKit may not have pushed a fresh view's frame into its layer yet.
  if (CGRectIsEmpty(bounds) && [layer.delegate isKindOfClass:[NSView class]]) {
    const NSRect f = ((NSView *)layer.delegate).frame;
    bounds = CGRectMake(0.0, 0.0, f.size.width, f.size.height);
    position = CGPointMake(f.origin.x + anchor.x * f.size.width, f.origin.y + anchor.y * f.size.height);
  }
#endif
  if (!CGRectEqualToRect(sibling.bounds, bounds)) sibling.bounds = bounds;
  if (!CGPointEqualToPoint(sibling.anchorPoint, anchor)) sibling.anchorPoint = anchor;
  if (!CGPointEqualToPoint(sibling.position, position)) sibling.position = position;
  const CATransform3D src_transform = effective_layer_transform(layer);
  if (!CATransform3DEqualToTransform(sibling.transform, src_transform)) sibling.transform = src_transform;
  if (!CATransform3DEqualToTransform(sibling.sublayerTransform, layer.sublayerTransform)) {
    sibling.sublayerTransform = layer.sublayerTransform;
  }
  if (sibling.doubleSided != layer.doubleSided) sibling.doubleSided = layer.doubleSided;
  if (sibling.opacity != layer.opacity) sibling.opacity = layer.opacity;
  if (sibling.hidden != layer.hidden) sibling.hidden = layer.hidden;
  if (sibling.zPosition != layer.zPosition) sibling.zPosition = layer.zPosition;
}

}  // namespace nv::apple
