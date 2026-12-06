//! Swift module scope of `[INV:no-stutter-names]`: the Swift driver rejects two files of one name
//! in a module ("filename "X.swift" used twice"), whatever their directories. A SwiftPM target
//! is the tree below `Sources/<Target>/` or `Tests/<Target>/`, so its file names form one
//! namespace: a suggestion must be unique across that tree, and an existing duplicate is a
//! violation itself.

use std::collections::{BTreeMap, BTreeSet};

use super::{Kind, Plan, Stutter};

/// The SwiftPM target directory holding the Swift file `path` (`…/Sources/<Target>`).
fn target(path: &str) -> Option<&str> {
    if !path.ends_with(".swift") {
        return None;
    }
    let comps: Vec<&str> = path.split('/').collect();
    let at = comps.iter().position(|c| *c == "Sources" || *c == "Tests").filter(|&i| i + 2 < comps.len())?;
    Some(&path[..comps[..=at + 1].iter().map(|c| c.len() + 1).sum::<usize>() - 1])
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, f)| f)
}

/// The stutters of `judged` with every Swift suggestion unique in its target. Where stripping
/// collides with another file of the target (its current name or the suggestion of another
/// renamed file), the dropped words come back one at a time ([`Plan::render`]) until the name is
/// unique; files that collide at the same level all restore a word, so equal names never favour
/// one of them. A file that needs every word back keeps its name: the target needs the repeat.
/// A rename that never becomes unique keeps its shortest suggestion, marked as a collision.
pub(super) fn unique_in_targets(files: &[String], judged: Vec<(Stutter, Plan)>) -> Vec<Stutter> {
    let mut targets: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for path in files {
        if let Some(t) = target(path) {
            targets.entry(t).or_default().push(path);
        }
    }
    let index: BTreeMap<String, usize> = judged.iter().enumerate().map(|(i, (s, _))| (s.path.clone(), i)).collect();
    let mut judged: Vec<Option<(Stutter, Plan)>> = judged.into_iter().map(Some).collect();
    let mut duplicates = Vec::new();
    for paths in targets.values() {
        let mut owners: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for path in paths {
            owners.entry(file_name(path)).or_default().push(path);
        }
        let renamed = |path: &&str| index.get(*path).is_some_and(|&i| judged[i].as_ref().is_some_and(|(s, _)| s.kind == Kind::Name));
        let (mut open, kept): (Vec<&str>, Vec<&str>) = paths.iter().copied().partition(renamed);
        for path in &kept {
            if owners[file_name(path)].len() > 1 {
                duplicates.push(Stutter {
                    path: (*path).to_owned(),
                    new_path: (*path).to_owned(),
                    suggestion: file_name(path).to_owned(),
                    words: Vec::new(),
                    kind: Kind::SwiftDuplicate,
                    collision: true,
                });
            }
        }
        let mut taken: BTreeSet<String> = BTreeSet::new();
        let mut level = 0;
        while !open.is_empty() && open.iter().any(|p| level <= judged[index[*p]].as_ref().map_or(0, |(_, plan)| plan.dropped.len())) {
            let names: Vec<(&str, String)> = open.iter().map(|p| (*p, judged[index[*p]].as_ref().map(|(_, plan)| plan.render(level).name).unwrap_or_default())).collect();
            let free = |path: &str, name: &String| {
                names.iter().filter(|(_, n)| n == name).count() == 1
                    && !taken.contains(name)
                    && owners.get(name.as_str()).is_none_or(|o| o.iter().all(|p| *p == path))
            };
            let settled: Vec<(&str, String)> = names.iter().filter(|(p, n)| free(p, n)).cloned().collect();
            for (path, name) in settled {
                let slot = &mut judged[index[path]];
                let (stutter, plan) = slot.as_mut().expect("open paths are judged");
                if level >= plan.dropped.len() {
                    *slot = None;
                } else {
                    let renamed = plan.render(level);
                    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
                    stutter.new_path = format!("{dir}/{}", renamed.name);
                    stutter.suggestion = renamed.name;
                    stutter.words = renamed.dropped;
                }
                open.retain(|p| *p != path);
                taken.insert(name);
            }
            level += 1;
        }
        for path in open {
            if let Some((stutter, _)) = judged[index[path]].as_mut() {
                stutter.collision = true;
            }
        }
    }
    judged.into_iter().flatten().map(|(s, _)| s).chain(duplicates).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn swiftpm_targets_are_the_trees_below_sources_and_tests() {
        assert_eq!(super::target("pkg/Sources/NativeViewHost/Sub/NvHost.swift"), Some("pkg/Sources/NativeViewHost"));
        assert_eq!(super::target("pkg/Tests/NativeViewHostTests/HostTests.swift"), Some("pkg/Tests/NativeViewHostTests"));
        assert_eq!(super::target("pkg/Sources/NativeViewHost/core.c"), None);
        assert_eq!(super::target("pkg/Sources/Loose.swift"), None);
        assert_eq!(super::target("hosts/ios-shell/App/AppDelegate.swift"), None);
    }
}
