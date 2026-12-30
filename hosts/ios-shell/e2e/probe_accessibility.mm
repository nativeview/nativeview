#import "probe_accessibility.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import <UIKit/UIKit.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/support.h>

namespace nv::ios::e2e {

namespace {

using nv::apple::A11yRole;
using nv::apple::NodeKind;
using nv::apple::NodeSemantics;

NodeSemantics semantics(A11yRole role, std::string label) {
  NodeSemantics sem{};
  sem.role = role;
  sem.explicit_role = true;
  sem.has_explicit_label = !label.empty();
  sem.label = std::move(label);
  return sem;
}

UIView *put(UIView *_Nullable parent, CGRect frame, const NodeSemantics &sem) {
  NvAppleContainerView *view = [[NvAppleContainerView alloc] initWithFrame:frame];
  [parent addSubview:view];
  nv::apple::apply_node_accessibility(view, NodeKind::Container, sem);
  return view;
}

/// What VoiceOver stops at inside of a view, in its order. That is how UIKit walks through views.
void collect(UIView *view, NSMutableArray<NSObject *> *into) {
  if (view.hidden || view.accessibilityElementsHidden) return;
  // A text field says that it is an element only while VoiceOver is on.
  if (view.isAccessibilityElement || [view isKindOfClass:[UITextField class]]) {
    [into addObject:view];
    return;
  }
  for (NSObject *next in view.accessibilityElements ?: view.subviews) {
    if ([next isKindOfClass:[UIView class]]) collect((UIView *)next, into);
    else [into addObject:next];
  }
}

NSArray<NSObject *> *stops(UIView *view) {
  NSMutableArray<NSObject *> *all = [NSMutableArray array];
  collect(view, all);
  return all;
}

NSString *labels(UIView *view) {
  NSMutableArray<NSString *> *all = [NSMutableArray array];
  for (NSObject *stop in stops(view)) [all addObject:stop.accessibilityLabel ?: @"?"];
  return [all componentsJoinedByString:@"|"];
}

/// Who iOS takes for the parent of this view.
NSObject *_Nullable parent_of(NSObject *view) { return [(UIAccessibilityElement *)view accessibilityContainer]; }

}  // namespace

bool run_accessibility_probe(UIWindow *window, std::string &outFailReason) {
  const auto expect = [&](BOOL is_true, NSString *what) {
    if (!is_true && outFailReason.empty()) outFailReason = std::string("accessibility: ") + what.UTF8String;
  };
  const auto says = [&](UIView *view, NSString *expected, NSString *when) {
    NSString *found = labels(view);
    expect([found isEqualToString:expected], [NSString stringWithFormat:@"%@: '%@' instead of '%@'", when, found, expected]);
  };

  UIView *tree = put(nil, CGRectMake(0, 0, 300, 200), semantics(A11yRole::Tree, "Deals"));
  NodeSemantics lineSem = semantics(A11yRole::TreeItem, "Harbour, 5000 euros");
  lineSem.has_children = true;
  lineSem.selected = NV_ARIA_TRI_STATE_TRUE;
  lineSem.expanded = NV_ARIA_TRI_STATE_FALSE;
  UIView *line = put(tree, CGRectMake(0, 40, 300, 60), lineSem);

  // What the name of the line says already is no stop of its own.
  UIView *front = put(line, line.bounds, semantics(A11yRole::Group, ""));
  UIView *title = put(front, CGRectMake(40, 0, 200, 20), semantics(A11yRole::Text, "Harbour"));
  says(line, @"Harbour, 5000 euros", @"a line without controls");
  NSObject *own = stops(line).firstObject;
  expect((own.accessibilityTraits & UIAccessibilityTraitSelected) != 0u, @"the line is selected");
  expect([own.accessibilityValue isEqualToString:@"collapsed"], @"the line is closed");

  // Where it stands among the others is said as in a list.
  NodeSemantics counted = lineSem;
  counted.pos_in_set = 2u;
  counted.set_size = 53u;
  nv::apple::apply_node_accessibility(line, NodeKind::Container, counted);
  expect([stops(line).firstObject.accessibilityValue isEqualToString:@"collapsed, 2 of 53"], @"the place of the line");
  nv::apple::apply_node_accessibility(line, NodeKind::Container, lineSem);

  // Controls come after the line, in their order.
  UIView *check = put(front, CGRectMake(0, 0, 40, 40), semantics(A11yRole::CheckBox, "Signed"));
  UIView *remove = put(line, CGRectMake(240, 0, 60, 60), semantics(A11yRole::Button, "Delete"));
  // Views lie in the order that they are painted in. That is not the order that people read them in.
  [line sendSubviewToBack:remove];
  says(line, @"Harbour, 5000 euros|Signed|Delete", @"a line with controls");
  expect(stops(line).firstObject == own, @"the line is the same stop as before");
  expect(stops(line).count == 3u && stops(line)[1] == check, @"the checkbox itself can be reached");

  // An editor that comes and goes later needs no update of the line.
  UITextField *editor = [[UITextField alloc] initWithFrame:title.bounds];
  editor.accessibilityLabel = @"Name";
  [title addSubview:editor];
  title.isAccessibilityElement = NO;
  says(line, @"Harbour, 5000 euros|Signed|Name|Delete", @"a line with an editor");
  [editor removeFromSuperview];
  title.isAccessibilityElement = YES;
  says(line, @"Harbour, 5000 euros|Signed|Delete", @"a line without the editor");

  // What is hidden is hidden here as well, and a line in a line is one stop with what is in it.
  NodeSemantics hidden = semantics(A11yRole::Button, "Hidden");
  hidden.hidden = true;
  put(front, CGRectMake(0, 0, 10, 10), hidden);
  UIView *below = put(line, CGRectMake(20, 60, 200, 20), semantics(A11yRole::TreeItem, "Training"));
  put(below, CGRectMake(0, 0, 20, 20), semantics(A11yRole::Link, "Open"));
  says(line, @"Harbour, 5000 euros|Signed|Delete|Training|Open", @"a line in a line");
  [below removeFromSuperview];

  // From the end where people begin to read.
  for (UIView *view : {line, front, remove}) view.semanticContentAttribute = UISemanticContentAttributeForceRightToLeft;
  says(line, @"Harbour, 5000 euros|Delete|Signed", @"a line from right to left");
  for (UIView *view : {line, front, remove}) view.semanticContentAttribute = UISemanticContentAttributeUnspecified;

  // It is where the line is, also after the line has moved.
  tree.frame = CGRectMake(10, 20, 300, 200);
  [window addSubview:tree];
  const CGRect place = UIAccessibilityConvertFrameToScreenCoordinates(line.bounds, line);
  expect(CGRectEqualToRect(own.accessibilityFrame, place) && CGRectGetWidth(place) == 300.0, @"the frame of the line");
  line.frame = CGRectOffset(line.frame, 0, 40);
  expect(CGRectEqualToRect(own.accessibilityFrame, CGRectOffset(place, 0, 40)), @"the frame of a line that has moved");

  // A finger that looks for something finds what it would press there.
  if (@available(iOS 18.0, *)) {
    const auto found = [&](CGPoint point) { return [window accessibilityHitTest:[window convertPoint:point fromView:line] withEvent:nil]; };
    expect(found(CGPointMake(20, 20)) == check, @"the checkbox under a finger");
    expect(found(CGPointMake(120, 30)) == own, @"the line under a finger");
    expect(found(CGPointMake(270, 30)) == own, @"a button that is behind the line");
    front.transform = CGAffineTransformMakeTranslation(-100, 0);
    expect(found(CGPointMake(270, 30)) == remove, @"a button that the line has uncovered");
    front.transform = CGAffineTransformIdentity;
  }
  [tree removeFromSuperview];

  // Another name reaches VoiceOver, and a line that is hidden or used again leaves nothing behind.
  lineSem.label = "Vela, 38 euros";
  lineSem.selected = NV_ARIA_TRI_STATE_FALSE;
  nv::apple::apply_node_accessibility(line, NodeKind::Container, lineSem);
  says(line, @"Vela, 38 euros|Signed|Delete", @"a line with another name");
  expect((stops(line).firstObject.accessibilityTraits & UIAccessibilityTraitSelected) == 0u, @"the line is not selected");
  lineSem.hidden = true;
  nv::apple::apply_node_accessibility(line, NodeKind::Container, lineSem);
  says(tree, @"", @"a hidden line");
  nv::apple::apply_node_accessibility(line, NodeKind::Container, semantics(A11yRole::Group, ""));
  says(line, @"Delete|Harbour|Signed", @"a line that is a group now");
  lineSem.hidden = false;
  nv::apple::apply_node_accessibility(line, NodeKind::Container, lineSem);
  nv::apple::reset_node_accessibility_for_recycle(line);
  says(line, @"Delete|Harbour|Signed", @"a line that is used again");

  // iOS remembers which line has listed a view, and VoiceOver goes on in that line. Views are used again, and then it must not
  // remember: a line that is in what was its checkbox before would be above and below itself, and who asks for its parents
  // would never come back.
  const auto put_line = [&](CGRect frame) { return put(tree, frame, semantics(A11yRole::TreeItem, "Lumen, 72 euros")); };
  const auto put_box = [&](UIView *in) { return put(put(in, in.bounds, semantics(A11yRole::Group, "")), CGRectMake(0, 0, 40, 40), semantics(A11yRole::CheckBox, "Signed")); };
  // What iOS does when somebody listens.
  const auto listen = [](UIView *view) {
    for (NSInteger i = 0; i < view.accessibilityElementCount; ++i) (void)[view accessibilityElementAtIndex:i];
  };
  const auto way_up_ends = [](NSObject *from) {
    size_t steps = 0u;
    for (NSObject *next = from; next != nil && steps < 100u; ++steps) next = parent_of(next);
    return steps < 100u;
  };
  const auto take_out = [](UIView *view) { [view removeFromSuperview]; nv::apple::reset_node_accessibility_for_recycle(view); };
  UIView *one = put_line(CGRectMake(0, 0, 300, 60)), *other = put_line(CGRectMake(0, 60, 300, 60));
  UIView *box = put_box(one), *group = box.superview;
  listen(one);
  expect(parent_of(box) == one, @"the line is the parent of its checkbox");
  take_out(one);
  expect(parent_of(box) == group, @"a line that is used again is no parent any more");
  [tree addSubview:one];
  nv::apple::apply_node_accessibility(one, NodeKind::Container, semantics(A11yRole::TreeItem, "Lumen, 72 euros"));
  listen(one);
  take_out(one);
  [tree addSubview:group];
  [box addSubview:one];
  expect(way_up_ends(one) && way_up_ends(box), @"a line in what was its checkbox");
  take_out(one);
  take_out(group);

  // The checkbox moves to another line, once as it is and once to be used again.
  [other addSubview:group];
  listen(other);
  expect(parent_of(box) == other, @"the parent in another line");
  take_out(box);
  expect(parent_of(box) == nil, @"a checkbox that is used again has no parent");
  [tree addSubview:box];
  expect(parent_of(box) == tree, @"the parent of what was a checkbox");

  // A field comes and goes while its line stays, and a line can become something else.
  UITextField *field = [[UITextField alloc] initWithFrame:CGRectMake(0, 0, 40, 20)];
  [group addSubview:field];
  listen(other);
  expect(parent_of(field) == other, @"the line is the parent of its field");
  [tree addSubview:field];
  listen(other);
  expect(parent_of(field) == tree, @"the parent of a field that has left its line");
  [group addSubview:field];
  listen(other);
  nv::apple::apply_node_accessibility(other, NodeKind::Container, semantics(A11yRole::Group, ""));
  expect(parent_of(field) == group, @"the parent in a line that is a group now");
  [other removeFromSuperview];
  [box removeFromSuperview];

  // A list keeps its rule: an item with controls is a container, one without them an element.
  UIView *list = put(nil, CGRectMake(0, 0, 300, 200), semantics(A11yRole::List, "News"));
  NodeSemantics itemSem = semantics(A11yRole::ListItem, "");
  itemSem.has_children = true;
  itemSem.label = "First more";
  UIView *item = put(list, CGRectMake(0, 0, 300, 40), itemSem);
  put(item, CGRectMake(0, 0, 100, 20), semantics(A11yRole::Text, "First"));
  nv::apple::apply_node_accessibility(item, NodeKind::Container, itemSem);
  says(list, @"First more", @"an item without controls");
  put(item, CGRectMake(100, 0, 100, 20), semantics(A11yRole::Link, "more"));
  nv::apple::apply_node_accessibility(item, NodeKind::Container, itemSem);
  says(list, @"First|more", @"an item with a link");
  return outFailReason.empty();
}

}  // namespace nv::ios::e2e

#endif
