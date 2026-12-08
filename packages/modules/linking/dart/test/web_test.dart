import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_linking_dart/web.dart';
import 'package:test/test.dart';

import 'src/linking_contract_vectors.generated.dart';

void main() {
  test('web-safe linking contract passes all generated validation vectors', () {
    for (final (i, (input, expected)) in validationVectors.indexed) {
      expect(contractValidateLinkingUrl(input), expected, reason: 'validation vector $i');
    }
  });

  test('web-safe PendingUrlQueue passes all generated queue vectors', () {
    final q = PendingUrlQueue();
    for (final (i, (kind, surface, url, accepted)) in queueScript.indexed) {
      switch (kind) {
        case StepKind.enqueue:
          expect(q.enqueue(url!, surface), accepted, reason: 'step $i');
        case StepKind.enqueueLaunch:
          expect(q.enqueueLaunch(url!, surface), accepted, reason: 'step $i');
        case StepKind.take:
          expect(q.take(surface), url, reason: 'step $i');
        case StepKind.discard:
          q.discard(surface);
      }
    }
    expect(q.length, 0);
  });

  test('WebLinkingHost enforces single-source URL validation and queue routing', () {
    final host = WebLinkingHost();
    expect(host.canOpenUrl('https://example.com'), isFalse);
    expect(host.canOpenUrl('javascript:alert(1)'), isFalse);
    for (final scheme in <String>[
      'search',
      'ms-officecmd',
      'ms-appinstaller',
      'ms-word',
      'ms-excel',
      'ms-powerpoint',
      'ms-access',
      'ms-visio',
      'ms-project',
    ]) {
      expect(host.canOpenUrl('$scheme:payload'), isFalse, reason: 'canOpenUrl must deny $scheme');
      expect(
        () => host.openUrl('$scheme:payload'),
        throwsA(isA<DirectException>()),
        reason: 'openUrl must reject $scheme',
      );
    }
    expect(() => host.canOpenUrl('not a url'), throwsA(isA<DirectException>()));
    expect(() => host.openUrl('javascript:alert(1)'), throwsA(isA<DirectException>()));

    expect(host.deliverLaunchUrl('nv://boot', targetSurfaceId: 0), isTrue);
    expect(host.deliverLaunchUrl('nv://boot', targetSurfaceId: 0), isTrue);
    expect(host.pendingLength, 1);
    expect(host.handleIncomingUrl('nv://other', targetSurfaceId: 2), isTrue);
    expect(host.takePendingUrl(1), 'nv://boot');
    expect(host.takePendingUrl(1), isNull);
    host.discardSurface(2);
    expect(host.pendingLength, 0);
  });
}
