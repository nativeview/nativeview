// `nv.transform` on UIKit / AppKit views: the node's paint matrix (`nv::host::Transform2D`)
// becomes its layer's `transform`, expressed around the layer's anchor point, while the view's
// frame stays its untransformed layout box.
#import <nv/apple/support.h>

#include <nv/host/transform.hpp>

#if TARGET_OS_OSX
#import <objc/runtime.h>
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

CATransform3D to_ca(const nv::host::Affine2D &m) {
  CATransform3D t = CATransform3DIdentity;
  t.m11 = m.a;
  t.m12 = m.b;
  t.m21 = m.c;
  t.m22 = m.d;
  t.m41 = m.tx;
  t.m42 = m.ty;
  return t;
}

}  // namespace

bool set_view_frame(NvPlatformView *view, CGRect frame) {
  if (view == nil || CGRectEqualToRect(untransformed_frame(view), frame)) return false;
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
  CATransform3D next = CATransform3DIdentity;
  if (!transform.is_identity()) {
    const CGSize size = untransformed_frame(view).size;
    const auto w = static_cast<float>(size.width), h = static_cast<float>(size.height);
    nv::host::Affine2D m = transform.matrix(w, h);
    const auto ax = static_cast<float>(layer.anchorPoint.x) * w;
    const auto ay = static_cast<float>(layer.anchorPoint.y) * h;
    if (parent_space_y_down(view)) {
      next = to_ca(m.about(ax, ay));
    } else {
      // Y-up parent: conjugate by the flip `(x, y) -> (x, h - y)` of the layer's own bounds.
      m = nv::host::Affine2D{m.a, -m.b, -m.c, m.d, m.tx + m.c * h, h - m.ty - m.d * h};
      next = to_ca(m.about(ax, ay));
    }
  }
#if TARGET_OS_OSX
  const bool identity = CATransform3DIsIdentity(next);
  if (!identity || owned_super_imp(layer) != nullptr) {
    if (identity || own_layer_transform(layer)) {
      objc_setAssociatedObject(layer, &kOwnedTransformKey, identity ? nil : [NSValue valueWithCATransform3D:next],
                               OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
  }
#endif
  if (!CATransform3DEqualToTransform(layer.transform, next)) layer.transform = next;
}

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
  if (!CATransform3DEqualToTransform(sibling.transform, layer.transform)) sibling.transform = layer.transform;
  if (sibling.opacity != layer.opacity) sibling.opacity = layer.opacity;
  if (sibling.hidden != layer.hidden) sibling.hidden = layer.hidden;
  if (sibling.zPosition != layer.zPosition) sibling.zPosition = layer.zPosition;
}

}  // namespace nv::apple
