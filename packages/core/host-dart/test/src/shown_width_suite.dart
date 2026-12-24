import 'check.dart';
import 'shown_width.dart';

/// [shownRight], which the live suite judges the layout of a real app with.
void runShownWidth(Check c) {
  LaidOutNode node(int parent, double right, {bool sideways = false}) =>
      (parent: parent, right: right, scrollsSideways: sideways);
  c.eq(shownRight([]), 0.0, 'nothing is shown');
  c.eq(shownRight([node(-1, 390), node(0, 380)]), 390.0, 'a page that fits');
  c.eq(shownRight([node(-1, 390), node(0, 390), node(1, 600)]), 600.0,
      'overflow inside a page that scrolls only up and down is seen');
  c.eq(shownRight([node(-1, 390), node(0, 390, sideways: true), node(1, 600), node(2, 700)]), 390.0,
      'what a sideways scroller hides is not overflow');
  c.eq(shownRight([node(-1, 390), node(0, 500, sideways: true), node(1, 600)]), 500.0,
      'a sideways scroller that is itself too wide is seen');
  c.eq(shownRight([node(-1, 200), node(0, 300, sideways: true), node(1, 350, sideways: true), node(2, 900)]), 300.0,
      'nested scrollers clip to the outer one');
  c.eq(shownRight([node(-1, 390), node(0, 390, sideways: true), node(1, 600), node(0, 450)]), 450.0,
      'a sibling of a scroller is not clipped by it');
}
