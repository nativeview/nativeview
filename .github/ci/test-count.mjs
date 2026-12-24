// Counts the tests a CI job ran and fails when there are clearly fewer than `test-counts.json` says:
// `node test-count.mjs <job> <log> [root]`. A suite that stops running its tests stays green otherwise.
//
// A lower number is fine when it is meant: write it into the file, in the commit that removes the
// tests. Tests are counted whether they passed or not, so a failing test is not reported twice.
import { appendFileSync, globSync, readFileSync } from "node:fs";
import { basename } from "node:path";
import { pathToFileURL } from "node:url";

/** Tests may move between jobs of one commit or depend on the runner; more than this is a loss. */
export const TOLERANCE = 0.01;

// What the runners print once per run, at the start of a line: a runner whose output is shown inside
// the failure of another one is indented. `count` gets the match.
const RUNNERS = [
  { name: "nextest", line: /^ +Summary \[[^\]]*\] +(\d+)(?:\/\d+)? tests? run:/, count: (m) => +m[1] },
  { name: "libtest", line: /^test result: \w+\. (\d+) passed; (\d+) failed;/, count: (m) => +m[1] + +m[2] },
  { name: "ctest", line: /^\d+% tests passed(?:, \d+ tests? failed)? out of (\d+)/, count: (m) => +m[1] },
  { name: "node", line: /^(?:#|ℹ) tests (\d+)$/, count: (m) => +m[1] },
  // Dart's reporter for GitHub Actions; a run that passed ends with the first form.
  { name: "dart", line: /^(?:🎉 |::error::)(\d+) tests? passed(?:, (\d+) failed)?/u, count: (m) => +m[1] + +(m[2] ?? 0) },
  { name: "swift-testing", line: /Test run with (\d+) tests? (?:in \d+ suites? )?(?:passed|failed)/, count: (m) => +m[1] },
];

/** `{ runner: tests }` of a log. */
export function countLog(log) {
  const counts = {};
  const add = (name, n) => { if (n > 0) counts[name] = (counts[name] ?? 0) + n; };
  // Flutter and Dart rewrite one progress line ("00:12 +34 -1: name"); the last one of a run counts.
  let dart = 0;
  // XCTest prints a total for every suite; only the outermost counts, which it names.
  let outermost = false;
  for (const raw of log.split(/\r?\n|\r/)) {
    const line = raw.replace(/\u001b\[[0-9;]*m/g, "").trimEnd();
    for (const { name, line: pattern, count } of RUNNERS) {
      const m = pattern.exec(line);
      if (m) add(name, count(m));
    }
    const step = /^\d+:\d\d \+(\d+)(?: ~\d+)?(?: -(\d+))?:/.exec(line);
    if (step) {
      const now = +step[1] + +(step[2] ?? 0);
      if (now < dart) { add("dart", dart); }
      dart = now;
    }
    if (/^Test Suite '(All tests|Selected tests)' (passed|failed)/.test(line)) outermost = true;
    const xctest = /^\s+Executed (\d+) tests?, with/.exec(line);
    if (xctest && outermost) { add("xctest", +xctest[1]); outermost = false; }
  }
  add("dart", dart);
  return counts;
}

/** Tests of one JUnit report, the only place where Gradle tells the number of a green run. */
export function countJunit(xml) {
  let n = 0;
  for (const [, attrs] of xml.matchAll(/<testsuite\b([^>]*)>/g)) {
    const of = (name) => +(new RegExp(`\\b${name}="(\\d+)"`).exec(attrs)?.[1] ?? 0);
    n += of("tests") - of("skipped");
  }
  return n;
}

/** Why `tests` is too few for a job that ran `expected` on `main`, or `null`. */
export function loss(tests, expected) {
  if (expected === undefined || tests >= expected * (1 - TOLERANCE)) return null;
  return `${tests} tests ran, ${expected} are expected: ${expected - tests} are missing`;
}

/** Directories without Gradle reports that are large; Node passes a name, a path, or an entry. */
const isElsewhere = (entry) => ["node_modules", "target", ".git"].includes(basename(entry.name ?? entry));

function main([job, logPath, root = "."]) {
  const baselines = JSON.parse(readFileSync(new URL("./test-counts.json", import.meta.url), "utf8"));
  const counts = countLog(readFileSync(logPath, "utf8"));
  const reports = globSync("**/build/test-results/**/TEST-*.xml", { cwd: root, exclude: isElsewhere });
  const gradle = reports.reduce((n, path) => n + countJunit(readFileSync(`${root}/${path}`, "utf8")), 0);
  if (gradle > 0) counts.gradle = gradle;

  const tests = Object.values(counts).reduce((a, b) => a + b, 0);
  const parts = Object.entries(counts).map(([name, n]) => `${name} ${n}`).join(", ") || "no test runner";
  const expected = baselines[job];
  console.log(`${job}: ${tests} tests ran (${parts}); expected: ${expected ?? "not recorded yet"}`);
  if (process.env.GITHUB_STEP_SUMMARY) {
    appendFileSync(process.env.GITHUB_STEP_SUMMARY, `**${job}**: ${tests} tests ran (${parts}), expected ${expected ?? "not recorded yet"}\n`);
  }
  const file = ".github/ci/test-counts.json";
  const problem = loss(tests, expected);
  if (problem) {
    console.log(`::error file=${file}::${job}: ${problem}. If they were removed on purpose, write ${tests} into ${file} in the commit that removes them.`);
    process.exitCode = 1;
  } else if (tests > 0 && (expected === undefined || tests > expected * (1 + 2 * TOLERANCE))) {
    console.log(`::notice file=${file}::${job} runs ${tests} tests, ${file} says ${expected ?? "nothing"}. Raise it, or the loss of the new ones goes unnoticed.`);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) main(process.argv.slice(2));
