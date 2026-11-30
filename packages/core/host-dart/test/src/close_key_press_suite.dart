import 'package:nve_host/nve_host.dart';

import 'check.dart';

/// [CloseKeyPress]: consumption is decided on the first DOWN and kept for repeats and the UP; an UP
/// without a recorded DOWN is dropped (the same cases as the C++, Java and Swift suites).
void runCloseKeyPress(Check c) {
  const forward = (forward: true, consumed: false);
  const consumed = (forward: true, consumed: true);
  const dropped = (forward: false, consumed: false);
  final p = CloseKeyPress();
  c.that(!p.down(closeKeyEscape, repeat: false, closeTarget: 0), 'no close target: not consumed');
  c.eq(p.up(closeKeyEscape), forward, "an unconsumed press's UP is still forwarded");
  c.that(p.down(closeKeyEscape, repeat: false, closeTarget: 7), 'owned DOWN consumed');
  c.that(p.down(closeKeyEscape, repeat: true, closeTarget: 0), 'repeat follows the first DOWN, not the current fact');
  c.eq(p.up(closeKeyEscape), consumed, 'UP follows the DOWN although the overlay closed');
  c.eq(p.up(closeKeyEscape), dropped, 'a lone UP is dropped');
  final orphan = CloseKeyPress();
  c.that(!orphan.down(closeKeyGoBack, repeat: true, closeTarget: 7), 'orphan repeat not consumed');
  c.eq(orphan.up(closeKeyGoBack), dropped, 'a press whose first DOWN went elsewhere');
  c.that(!p.down('Enter', repeat: false, closeTarget: 7), 'Enter is no close key');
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
