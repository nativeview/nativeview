import 'package:nve_host/nve_host.dart' show constId;
import 'package:nve_text_input_dart/nve_text_input_dart.dart';

final class TextInputCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = [];

  void eq(Object? actual, Object? expected, String label) {
    if (actual == expected) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected $expected, got $actual');
    }
  }

  void ok(bool cond, String label) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add('$label: assertion failed');
    }
  }
}

void runTextInputSuite(TextInputCheck c) {
  // Generated table metadata & event discriminants / listeners.
  c.eq(TextInputTable.key, constId('nve.text_input'), 'TextInputTable.key');
  c.eq(TextInputTable.words, 13, 'TextInputTable.words');
  c.eq(TextInputTable.dense, false, 'TextInputTable.dense');
  c.eq(TextInputTable.eventsWord, 0, 'TextInputTable.eventsWord');
  c.eq(TextInputTable.valueGen.word, 12, 'TextInputTable.valueGen.word');
  c.eq(TextInputTable.valueGen.bits, 32, 'TextInputTable.valueGen.bits');
  c.eq(NveTextInputTables.all.length, 1, 'NveTextInputTables.all.length');
  c.eq(NveTextInputTables.all.single.name, 'nve.text_input', 'NveTextInputTables.all.single.name');

  c.eq(TextInputTable.eventChange, 0, 'eventChange');
  c.eq(TextInputTable.eventSubmit, 1, 'eventSubmit');
  c.eq(TextInputTable.eventCompositionStart, 2, 'eventCompositionStart');
  c.eq(TextInputTable.eventCompositionUpdate, 3, 'eventCompositionUpdate');
  c.eq(TextInputTable.eventCompositionEnd, 4, 'eventCompositionEnd');

  c.eq(TextInputTable.listenerChange, 1, 'listenerChange');
  c.eq(TextInputTable.listenerSubmit, 2, 'listenerSubmit');
  c.eq(TextInputTable.listenerCompositionStart, 4, 'listenerCompositionStart');
  c.eq(TextInputTable.listenerCompositionUpdate, 8, 'listenerCompositionUpdate');
  c.eq(TextInputTable.listenerCompositionEnd, 16, 'listenerCompositionEnd');

  c.eq(textInputEventBit(TextInputTable.eventChange), TextInputTable.listenerChange, 'bit change');
  c.eq(textInputEventBit(TextInputTable.eventCompositionEnd), TextInputTable.listenerCompositionEnd, 'bit compEnd');
  c.eq(textInputEventBit(-1), 0, 'bit negative');
  c.eq(textInputEventBit(5), 0, 'bit out of range');

  // Generated value sets.
  c.eq(NveInputKind.text, 0, 'NveInputKind.text');
  c.eq(NveInputKind.password, 2, 'NveInputKind.password');
  c.eq(NveInputKind.hidden, 9, 'NveInputKind.hidden');
  c.eq(NveInputMode.text, 0, 'NveInputMode.text');
  c.eq(NveInputMode.decimal, 5, 'NveInputMode.decimal');
  c.eq(NveInputMode.search, 6, 'NveInputMode.search');
  c.eq(NveAutofillHint.off, 0, 'NveAutofillHint.off');
  c.eq(NveAutofillHint.oneTimeCode, 8, 'NveAutofillHint.oneTimeCode');
  c.eq(NveAutofillHint.ccCsc, 15, 'NveAutofillHint.ccCsc');

  // Hint resolution helpers.
  c.eq(effectiveInputMode(NveInputMode.text, NveInputKind.email), NveInputMode.email, 'kind->email');
  c.eq(effectiveInputMode(NveInputMode.text, NveInputKind.number), NveInputMode.decimal, 'kind->decimal');
  c.eq(effectiveInputMode(NveInputMode.numeric, NveInputKind.email), NveInputMode.numeric, 'explicit mode wins');
  c.eq(isSecureInput(false, NveInputKind.password), true, 'password kind is secure');
  c.eq(isSecureInput(true, NveInputKind.text), true, 'secure flag');
  c.eq(isSecureInput(false, NveInputKind.text), false, 'plain text not secure');

  // Controlled text sync, async FIFO, value_gen reset, and nested hostWrite.
  final ctrl = NveControlledText();
  c.eq(ctrl.appPublished('1', '', valueGen: 0), true, 'initial publish writes');
  c.eq(ctrl.userEdited('12'), true, 'user edit dispatched');
  c.eq(ctrl.userEdited('12'), false, 'duplicate edit ignored');
  c.eq(ctrl.appPublished('12', '12', valueGen: 0), false, 'echo absorbed');
  c.eq(ctrl.appAnswered('12'), false, 'accepted sync answer');

  // Rejected sync edit writes back.
  c.eq(ctrl.userEdited('12a'), true, 'edit 12a');
  c.eq(ctrl.appAnswered('12'), true, 'rejected edit writes back');
  c.eq(ctrl.appValue, '12', 'appValue preserved');
  c.eq(ctrl.userEdited('12'), false, 'post-write notification ignored');

  // Async in-flight FIFO + value_gen forced reset.
  c.eq(ctrl.userEdited('a'), true, 'async a');
  c.eq(ctrl.userEdited('ab'), true, 'async ab');
  c.eq(ctrl.appPublished('a', 'ab', valueGen: 0), false, 'stale echo absorbed');
  c.eq(ctrl.appPublished('12', 'ab', valueGen: 1), true, 'value_gen bump forces reset');
  c.eq(ctrl.lastValueGen, 1, 'lastValueGen updated');

  // Nested withHostWrite suppresses re-entrant edit notifications.
  ctrl.withHostWrite(() {
    c.eq(ctrl.writing, true, 'writing outer');
    c.eq(ctrl.userEdited('blocked'), false, 'blocked inside hostWrite');
    ctrl.withHostWrite(() {
      c.eq(ctrl.writing, true, 'writing inner');
    });
    c.eq(ctrl.writing, true, 'still writing after inner');
  });
  c.eq(ctrl.writing, false, 'writing cleared');
}
