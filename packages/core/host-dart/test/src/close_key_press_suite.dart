import 'package:nve_host/nve_host.dart';

import 'check.dart';

/// [CloseKeyPress]: consumption is decided on the first DOWN and kept for repeats and the UP (the
/// same cases as the Java `CloseKeyPressTest`).
void runCloseKeyPress(Check c) {
  final p = CloseKeyPress();
  c.that(!p.down(closeKeyEscape, repeat: false, closeTarget: 0) && !p.up(closeKeyEscape), 'no close target: not consumed');
  c.that(p.down(closeKeyEscape, repeat: false, closeTarget: 7), 'owned DOWN consumed');
  c.that(p.down(closeKeyEscape, repeat: true, closeTarget: 0), 'repeat follows the first DOWN, not the current fact');
  c.that(p.up(closeKeyEscape), 'UP follows the DOWN although the overlay closed');
  c.that(!p.up(closeKeyEscape), 'a lone UP is never consumed');
  c.that(!CloseKeyPress().down(closeKeyGoBack, repeat: true, closeTarget: 7), 'orphan repeat not consumed');
  c.that(!p.down('Enter', repeat: false, closeTarget: 7) && !p.up('Enter'), 'Enter is no close key');
  c.that(p.down(closeKeyGoBack, repeat: false, closeTarget: 7) && !p.up(closeKeyEscape) && p.up(closeKeyGoBack),
      'UP matches its own key');
  c.that(
      p.down(closeKeyEscape, repeat: false, closeTarget: 7) &&
          !p.down(closeKeyEscape, repeat: false, closeTarget: 0) &&
          !p.up(closeKeyEscape),
      're-decided per press');
}
