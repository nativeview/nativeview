//! crates.io publishing helpers for `scripts/publish-crates.sh`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::Value;

use crate::util::{fail, Fail, Res};

/// Topological publish layers of the publishable workspace crates (from `cargo metadata
/// --no-deps` JSON), each sorted by name.
///
/// Edges are the dependencies `cargo publish` resolves against crates.io: normal, build and
/// dev-dependencies with a version requirement (cargo strips path-only dev-dependencies, req `*`,
/// from the published manifest but keeps versioned ones). A publishable crate depending on a
/// `publish = false` workspace crate through such an edge, a version other than `expected`, or a
/// cycle fails.
pub fn layers(metadata: &str, expected: Option<&str>) -> Res<Vec<Vec<String>>> {
    let meta: Value = serde_json::from_str(metadata).map_err(|e| Fail { code: 1, msg: format!("cargo metadata: {e}") })?;
    let members: BTreeSet<&str> =
        meta["workspace_members"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut publishable: BTreeMap<&str, &Value> = BTreeMap::new();
    let mut unpublished = BTreeSet::new();
    for pkg in meta["packages"].as_array().into_iter().flatten() {
        if !pkg["id"].as_str().is_some_and(|id| members.contains(id)) {
            continue;
        }
        let name = pkg["name"].as_str().unwrap_or_default();
        // `publish`: null = allowed, a non-empty registry list = allowed, `[]` = `publish = false`.
        if pkg["publish"].as_array().is_some_and(Vec::is_empty) {
            unpublished.insert(name);
        } else {
            publishable.insert(name, pkg);
        }
    }
    if let Some(v) = expected.filter(|v| !v.is_empty()) {
        let bad: Vec<String> = publishable
            .iter()
            .filter(|(_, p)| p["version"].as_str() != Some(v))
            .map(|(n, p)| format!("\n  - {n}: {}", p["version"].as_str().unwrap_or("?")))
            .collect();
        if !bad.is_empty() {
            return fail(format!("publishable crate version mismatch (expected {v}):{}", bad.concat()));
        }
    }
    let mut in_degree: BTreeMap<&str, usize> = publishable.keys().map(|n| (*n, 0)).collect();
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut violations = BTreeSet::new();
    for (name, pkg) in &publishable {
        let mut seen = BTreeSet::new();
        for dep in pkg["dependencies"].as_array().into_iter().flatten() {
            let kind = dep["kind"].as_str();
            if kind == Some("dev") && dep["req"].as_str().unwrap_or("*") == "*" {
                continue;
            }
            let dep_name = dep["name"].as_str().unwrap_or_default();
            if dep_name == *name {
                continue;
            }
            if unpublished.contains(dep_name) {
                violations.insert(format!("\n  - {name} --({})--> {dep_name}", kind.unwrap_or("normal")));
            } else if publishable.contains_key(dep_name) && seen.insert(dep_name) {
                dependents.entry(dep_name).or_default().insert(name);
                *in_degree.entry(name).or_default() += 1;
            }
        }
    }
    if !violations.is_empty() {
        return fail(format!(
            "publishable crate depends on publish = false workspace crate:{}",
            violations.into_iter().collect::<String>()
        ));
    }
    let mut out = Vec::new();
    let mut ready: Vec<&str> = in_degree.iter().filter(|(_, d)| **d == 0).map(|(n, _)| *n).collect();
    let mut visited = 0;
    while !ready.is_empty() {
        let mut next = Vec::new();
        for node in &ready {
            visited += 1;
            for dependent in dependents.get(node).into_iter().flatten() {
                let d = in_degree.entry(dependent).or_default();
                *d -= 1;
                if *d == 0 {
                    next.push(*dependent);
                }
            }
        }
        out.push(ready.iter().map(|s| s.to_string()).collect());
        next.sort_unstable();
        ready = next;
    }
    if visited != publishable.len() {
        let remaining: Vec<&str> = in_degree.iter().filter(|(_, d)| **d > 0).map(|(n, _)| *n).collect();
        return fail(format!("dependency cycle detected among publishable crates: {remaining:?}"));
    }
    Ok(out)
}

/// `crates index-has`: a crates.io sparse-index file (one JSON record per line) lists `version`.
pub fn index_has(index: &str, version: &str) -> bool {
    index
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .any(|r| r.get("vers").and_then(Value::as_str) == Some(version))
}

static TRY_AGAIN_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)try again after\s+[A-Za-z]{3},\s+(\d+)\s+([A-Za-z]{3})\s+(\d{4})\s+(\d{2}):(\d{2}):(\d{2})\s+GMT")
        .expect("retry date regex")
});
static RETRY_AFTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)retry-after[:\s]+(\d+)").expect("retry-after regex"));

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn http_date_epoch(c: &regex::Captures) -> Option<i64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let month = MONTHS.iter().position(|m| c[2].eq_ignore_ascii_case(m))? as i64 + 1;
    let n = |i: usize| c[i].parse::<i64>().ok();
    Some(days_from_civil(n(3)?, month, n(1)?) * 86_400 + n(4)? * 3600 + n(5)? * 60 + n(6)?)
}

/// `crates retry-after`: seconds to wait (+5 s, at most 900) after a crates.io 429, from the
/// `try again after <HTTP date>` message or a `Retry-After` header in `log`; `None` if neither.
pub fn retry_after(log: &str, now_epoch: i64) -> Option<i64> {
    if let Some(at) = TRY_AGAIN_AFTER.captures(log).and_then(|c| http_date_epoch(&c)) {
        let delta = at - now_epoch + 5;
        if delta > 0 {
            return Some(delta.min(900));
        }
    }
    RETRY_AFTER.captures(log).and_then(|c| c[1].parse::<i64>().ok()).map(|s| (s + 5).min(900))
}

pub fn now_epoch() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}
