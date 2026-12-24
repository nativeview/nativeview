import assert from "node:assert/strict";
import { test } from "node:test";
import { countJunit, countLog, loss } from "./test-count.mjs";

test("every runner counts once per run, failures included", () => {
  assert.deepEqual(countLog([
    "     Summary [ 483.730s] 8042 tests run: 8014 passed (2 slow), 28 failed, 2 skipped",
    "\u001b[32m     Summary\u001b[0m [   0.094s] 54 tests run: 54 passed, 0 skipped",
    "test result: ok. 12 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.01s",
    "test result: FAILED. 7 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s",
    "88% tests passed, 1 tests failed out of 8",
    "100% tests passed out of 1",
    "# tests 37",
    "# pass 36",
    "✔ Test run with 21 tests in 3 suites passed after 0.2 seconds.",
  ].join("\n")), { nextest: 8096, libtest: 20, ctest: 9, node: 37, "swift-testing": 21 });
});

test("the run a failing test shows is no run of the job", () => {
  assert.deepEqual(countLog("    test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured\n"), {});
});

test("a cancelled nextest run counts what ran", () => {
  assert.deepEqual(countLog("     Summary [ 10.0s] 5/969 tests run: 4 passed, 1 failed, 4 skipped"), { nextest: 5 });
});

test("the last progress line of each Dart run counts", () => {
  assert.deepEqual(countLog([
    "00:01 +0: loading a_test.dart", "00:02 +3: a", "00:03 +3 -1: b", "00:03 +4 -1: Some tests failed.",
    "00:00 +0: loading c_test.dart", "00:01 +2 ~1: All tests passed!",
  ].join("\n")), { dart: 7 });
  assert.deepEqual(countLog("00:01 +1: a\r00:02 +2: b\r00:02 +2: All tests passed!\r\n"), { dart: 2 });
});

test("Dart's reporter for GitHub Actions counts too", () => {
  assert.deepEqual(countLog("🎉 1 test passed, 1 skipped.\n🎉 12 tests passed.\n::error::2 tests passed, 1 failed.\n"), { dart: 16 });
});

test("only the outermost XCTest suite counts", () => {
  assert.deepEqual(countLog([
    "Test Suite 'FooTests' passed at 2026-12-24.", "\t Executed 3 tests, with 0 failures (0 unexpected) in 0.1 seconds",
    "Test Suite 'All tests' passed at 2026-12-24.", "\t Executed 9 tests, with 0 failures (0 unexpected) in 0.4 seconds",
  ].join("\n")), { xctest: 9 });
});

test("a JUnit report counts what was not skipped", () => {
  assert.equal(countJunit('<?xml version="1.0"?>\n<testsuite name="A" tests="5" skipped="2" failures="1" errors="0">\n</testsuite>'), 3);
});

test("a clear loss is an error, noise and unknown jobs are not", () => {
  assert.match(loss(8973, 10_005), /1032 are missing/);
  assert.match(loss(8, 9), /1 are missing/);
  assert.match(loss(0, 1), /1 are missing/);
  assert.equal(loss(9_950, 10_000), null);
  assert.equal(loss(10_100, 10_000), null);
  assert.equal(loss(3, undefined), null);
});
