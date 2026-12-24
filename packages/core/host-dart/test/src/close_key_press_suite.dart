import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

/// [CloseKeyPress]: consumption is decided on the first DOWN and kept for repeats and the UP; an UP
/// without a recorded DOWN is dropped (the same cases as the C++, Java and Swift suites).
void runCloseKeyPress(Check c) {
  const forward = closeKeyUpForward;
  const consumed = closeKeyUpForward | closeKeyUpConsumed;
  const dropped = 0;
  final p = CloseKeyPress();
  c.that(!p.down(closeKeyEscape, repeat: false, closeTarget: 0), 'no close target: not consumed');
  c.eq(p.up(closeKeyEscape), forward, "an unconsumed press's UP is still forwarded");
  c.that(p.down(closeKeyEscape, repeat: false, closeTarget: 7), 'owned DOWN consumed');
  c.that(p.down(closeKeyEscape, repeat: true, closeTarget: 0), 'repeat follows the first DOWN, not the current fact');
  c.eq(p.up(closeKeyEscape), consumed, 'UP follows the DOWN although the overlay closed');
  c.eq(p.up(closeKeyEscape), dropped, 'a lone UP is dropped');
  final orphan = CloseKeyPress();
  c.that(orphan.down(closeKeyGoBack, repeat: true, closeTarget: 7), 'an orphan repeat starts the press');
  c.that(orphan.down(closeKeyGoBack, repeat: true, closeTarget: 0), 'later repeats follow it');
  c.eq(orphan.up(closeKeyGoBack), consumed, 'its UP is paired with it');
  c.that(!orphan.down(closeKeyEscape, repeat: true, closeTarget: 0), 'an unowned orphan repeat');
  c.eq(orphan.up(closeKeyEscape), forward, 'its UP is forwarded');
  c.that(!p.down('Enter', repeat: false, closeTarget: 7), 'Enter is no close key');
  final app = CloseKeyPress();
  c.that(app.down(closeKeyGoBack, repeat: false, closeTarget: 0, appConsumed: true), 'the app consumed it');
  c.that(app.up(closeKeyGoBack) & closeKeyUpConsumed != 0, 'and its UP');
  c.eq(p.up('Enter'), forward, 'other keys pass through');
  c.that(p.down(closeKeyGoBack, repeat: false, closeTarget: 7), 'GoBack DOWN');
  c.eq(p.up(closeKeyEscape), dropped, 'UP matches its own key');
  c.eq(p.up(closeKeyGoBack), consumed, 'GoBack UP');
  c.that(!p.down(closeKeyEscape, repeat: false, closeTarget: 0) && p.down(closeKeyGoBack, repeat: false, closeTarget: 7),
      'two keys in flight');
  c.eq(p.up(closeKeyEscape), forward, 'the unconsumed one');
  c.eq(p.up(closeKeyGoBack), consumed, 'the consumed one');
  c.that(p.down(closeKeyEscape, repeat: false, closeTarget: 7) && !p.down(closeKeyEscape, repeat: false, closeTarget: 0),
      're-decided per press');
  c.eq(p.up(closeKeyEscape), forward, 're-decided UP');
}
