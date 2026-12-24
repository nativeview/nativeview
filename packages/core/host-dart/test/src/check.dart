/// Minimal assertion harness (no `package:test`, so the suite runs offline and compiles to JS).
final class Check {
  int passed = 0;
  int failed = 0;
  int skipped = 0;
  final List<String> failures = <String>[];
  final List<String> skips = <String>[];

  void skip(String what) {
    skipped++;
    skips.add(what);
  }

  void that(bool cond, String what) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add(what);
    }
  }

  void eq(Object? actual, Object? expected, String what) => that(actual == expected, '$what: expected $expected, got $actual');

  void closeTo(double? actual, double expected, double delta, String what) =>
      that(actual != null && (actual - expected).abs() <= delta, '$what: expected $expected ± $delta, got $actual');

  void listEq<T>(List<T>? actual, List<T> expected, String what) {
    final ok = actual != null &&
        actual.length == expected.length &&
        List<int>.generate(expected.length, (i) => i).every((i) => actual[i] == expected[i]);
    that(ok, '$what: expected $expected, got $actual');
  }

  /// Ends a suite: lists every skipped and failed check, prints the counts of [suite], and throws
  /// when a check failed. An exit code alone gets lost: `dart test` runs `main` in an isolate, drops
  /// its `exitCode` and reports "No tests ran" either way.
  void finish(String suite) {
    skips.map((s) => 'SKIPPED $s').forEach(print);
    failures.map((f) => 'FAILED $f').forEach(print);
    print('$suite: $passed checks passed, $failed failed, $skipped skipped');
    if (failed != 0) {
      throw StateError('$suite: $failed failed:\n${failures.join('\n')}');
    }
  }

  /// Asserts [body] throws a [T] (returned for further checks).
  T? throwsA<T extends Object>(void Function() body, String what) {
    try {
      body();
    } on T catch (e) {
      passed++;
      return e;
    } on Object catch (e) {
      failed++;
      failures.add('$what: threw ${e.runtimeType}: $e');
      return null;
    }
    failed++;
    failures.add('$what: did not throw');
    return null;
  }
}
