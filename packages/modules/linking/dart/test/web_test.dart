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
}
