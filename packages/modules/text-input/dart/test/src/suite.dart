import 'package:nativeview_host/nativeview_host.dart' show constId;
import 'package:nativeview_text_input_dart/nativeview_text_input_dart.dart';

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
  c.eq(TextInputTable.key, constId('nv.text_input'), 'TextInputTable.key');
  c.eq(TextInputTable.words, 13, 'TextInputTable.words');
  c.eq(TextInputTable.dense, false, 'TextInputTable.dense');
  c.eq(TextInputTable.eventsWord, 0, 'TextInputTable.eventsWord');
  c.eq(NvTextInputTables.all.length, 1, 'NvTextInputTables.all.length');
  c.eq(NvTextInputTables.all.single.name, 'nv.text_input', 'NvTextInputTables.all.single.name');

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
  c.eq(NvInputKind.text, 0, 'NvInputKind.text');
  c.eq(NvInputKind.password, 2, 'NvInputKind.password');
  c.eq(NvInputKind.hidden, 9, 'NvInputKind.hidden');
  c.eq(NvInputMode.text, 0, 'NvInputMode.text');
  c.eq(NvInputMode.decimal, 5, 'NvInputMode.decimal');
  c.eq(NvInputMode.search, 6, 'NvInputMode.search');
  c.eq(NvAutofillHint.off, 0, 'NvAutofillHint.off');
  c.eq(NvAutofillHint.oneTimeCode, 8, 'NvAutofillHint.oneTimeCode');
  c.eq(NvAutofillHint.ccCsc, 15, 'NvAutofillHint.ccCsc');

  // Hint resolution helpers.
  c.eq(effectiveInputMode(NvInputMode.text, NvInputKind.email), NvInputMode.email, 'kind->email');
  c.eq(effectiveInputMode(NvInputMode.text, NvInputKind.number), NvInputMode.decimal, 'kind->decimal');
  c.eq(effectiveInputMode(NvInputMode.numeric, NvInputKind.email), NvInputMode.numeric, 'explicit mode wins');
  c.eq(isSecureInput(false, NvInputKind.password), true, 'password kind is secure');
  c.eq(isSecureInput(true, NvInputKind.text), true, 'secure flag');
  c.eq(isSecureInput(false, NvInputKind.text), false, 'plain text not secure');

  // Controlled text sync, async FIFO, value_gen reset, and nested hostWrite.
  final ctrl = NvControlledText();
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

  // 32-entry FIFO eviction: e0 is evicted while e1..e32 remain in flight.
  final fifo = NvControlledText();
  c.eq(fifo.appPublished('', ''), true, 'fifo init');
  for (var i = 0; i <= 32; i++) {
    c.eq(fifo.userEdited('e$i'), true, 'fifo edit e$i');
  }
  c.eq(fifo.appPublished('e1', 'e32'), false, 'fifo e1 still in flight');
  c.eq(fifo.appPublished('e32', 'e32'), false, 'fifo e32 still in flight');
  c.eq(fifo.appPublished('reset', 'e32'), true, 'fifo genuine change writes');

  // `A -> B -> A` echo race: unchanged appValue frame must NOT evict ['B', 'A'].
  final aba = NvControlledText();
  c.eq(aba.appPublished('A', ''), true, 'aba init');
  c.eq(aba.userEdited('B'), true, 'aba B');
  c.eq(aba.userEdited('A'), true, 'aba A');
  c.eq(aba.appPublished('A', 'A'), false, 'aba unrelated unchanged frame');
  c.eq(aba.appPublished('B', 'A'), false, 'aba delayed echo B absorbed');
  c.eq(aba.appPublished('A', 'A'), false, 'aba echo A absorbed');
  c.eq(aba.appPublished('C', 'A'), true, 'aba genuine external change');

  // Lagging echo with bumped valueGen + appAnswered updating valueGen.
  final lag = NvControlledText();
  c.eq(lag.appPublished('', '', valueGen: 10), true, 'lag init');
  c.eq(lag.userEdited('a'), true, 'lag a');
  c.eq(lag.userEdited('ab'), true, 'lag ab');
  c.eq(lag.appPublished('a', 'ab', valueGen: 11), false, 'lag echo a absorbed');
  c.eq(lag.lastValueGen, 11, 'lag gen updated');
  c.eq(lag.userEdited('abc'), true, 'lag abc');
  c.eq(lag.appAnswered('abc', valueGen: 12), false, 'sync answer updates gen');
  c.eq(lag.lastValueGen, 12, 'lastValueGen after sync answer');

  // 32-bit value_gen wraparound (`0xFFFFFFFF -> 0 -> 1`) under both Dart VM and dart2js.
  final wrap = NvControlledText();
  c.eq(wrap.appPublished('init', '', valueGen: 0xFFFFFFFF), true, 'wrap init');
  c.eq(wrap.lastValueGen, 0xFFFFFFFF, 'wrap max u32');
  c.eq(wrap.userEdited('typed'), true, 'wrap typed');
  c.eq(wrap.appPublished('init', 'typed', valueGen: 0), true, 'wrap 0xFFFFFFFF -> 0 resets');
  c.eq(wrap.lastValueGen, 0, 'wrap gen 0');
  c.eq(wrap.userEdited('typed2'), true, 'wrap typed2');
  c.eq(wrap.appPublished('init', 'typed2', valueGen: 1), true, 'wrap 0 -> 1 resets');
  c.eq(wrap.lastValueGen, 1, 'wrap gen 1');

  // Deferred valueGen reset across active IME composition: replays on cancel, clears on edit.
  final comp = NvControlledText();
  c.eq(comp.appPublished('base', '', valueGen: 1), true, 'comp init');
  c.eq(comp.userEdited('local'), true, 'comp local edit');
  comp.deferAppValue('base', valueGen: 2);
  c.eq(comp.hasPendingPublish, true, 'comp pending set');
  c.eq(comp.lastValueGen, 1, 'comp gen not advanced while composing');
  c.eq(comp.replayPendingPublish('local'), true, 'comp cancel replays valueGen reset');
  c.eq(comp.appValue, 'base', 'comp appValue reset');
  c.eq(comp.lastValueGen, 2, 'comp gen advanced on replay');
  c.eq(comp.hasPendingPublish, false, 'comp pending cleared after replay');

  // New user edit clears pending publish without advancing lastValueGen.
  comp.deferAppValue('server', valueGen: 3);
  c.eq(comp.userEdited('committed'), true, 'comp commit edit');
  c.eq(comp.hasPendingPublish, false, 'comp pending cleared on commit');
  c.eq(comp.lastValueGen, 2, 'comp gen stays 2 until app answers');
  c.eq(comp.appPublished('server', 'committed', valueGen: 3), true, 'comp next frame resets');
  c.eq(comp.lastValueGen, 3, 'comp gen now 3');
}
