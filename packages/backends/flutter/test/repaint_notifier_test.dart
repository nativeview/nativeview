import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/web.dart';

void main() {
  test('NvRepaintNotifier notifies attached listeners and becomes a safe no-op after dispose', () {
    final notifier = NvRepaintNotifier();
    var calls = 0;
    void listener() => calls++;

    expect(notifier.isDisposed, isFalse);
    notifier.addListener(listener);
    notifier.notifyRepaint();
    notifier.notifyRepaint();
    expect(calls, 2);

    notifier.removeListener(listener);
    notifier.notifyRepaint();
    expect(calls, 2);

    notifier.addListener(listener);
    notifier.dispose();
    expect(notifier.isDisposed, isTrue);

    // Double dispose and post-dispose notifyRepaint must not throw or notify.
    notifier.dispose();
    notifier.notifyRepaint();
    expect(calls, 2);
  });
}
