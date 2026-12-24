//! Checks that everything on screen leads to the place in the source that wrote it (`origins`
//! feature). Drives a whole app through it: `check_origins(store, |id| surface.origin_of(id, true), root)`,
//! and `check_answers_host::<App>()` for the app as DevTools in another process see it.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::devtools::{ask_origins, ask_reactivity_graph, NodeOrigin, SourcePlace};
use nativeview_engine::NvApp;
use nativeview_store::inspect::read_node_tables;
use nativeview_store::{NodeId, NodeStore};

/// What [`check_origins`] found.
#[derive(Debug, Default)]
pub struct OriginReport {
    /// Elements checked.
    pub elements: usize,
    /// Values checked: every field that differs from the default of its table.
    pub values: usize,
    /// What has no place, or a place that holds something else: how often, and one example.
    pub problems: BTreeMap<String, (usize, String)>,
}

impl OriginReport {
    fn problem(&mut self, what: String, example: impl FnOnce() -> String) {
        self.problems.entry(what).or_insert_with(|| (0, example())).0 += 1;
    }

    /// Adds the counts and problems of `other`.
    pub fn merge(&mut self, other: Self) {
        self.elements += other.elements;
        self.values += other.values;
        for (what, (count, example)) in other.problems {
            self.problems.entry(what).or_insert((0, example)).0 += count;
        }
    }
}

impl fmt::Display for OriginReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} elements, {} values, {} kinds of problems", self.elements, self.values, self.problems.len())?;
        for (what, (count, example)) in &self.problems {
            writeln!(f, "{count:6}  {what}\n        e.g. {example}")?;
        }
        Ok(())
    }
}

/// Code that writes for somebody else: a place in it says nothing about the app.
const ENGINE: [&str; 4] =
    ["packages/core/reactive/", "packages/core/store/", "packages/core/style/", "packages/core/view/"];

/// Checks every node of `store`. Relative files are looked up below `root`.
pub fn check_origins(
    store: &NodeStore,
    origin_of: impl Fn(NodeId) -> NodeOrigin,
    root: &Path,
) -> OriginReport {
    let mut report = OriginReport::default();
    let mut source = Source { root: root.to_path_buf(), files: HashMap::new() };
    for id in store.live_nodes().filter(|&id| id != NodeId::ROOT) {
        let origin = origin_of(id);
        let node = format!("#{} in {}", id.raw(), origin.component().unwrap_or("no component"));
        report.elements += 1;
        match &origin.place {
            None => report.problem("element without a place".into(), || node.clone()),
            Some(place) => {
                if !source.text(place).is_some_and(|t| starts_expression(&t)) {
                    report.problem("element place holds no expression".into(), || format!("{place}, {node}"));
                }
            }
        }
        for component in &origin.components {
            let name = &component.name;
            match &component.defined {
                Some(place) if source.text(place).is_some_and(|t| t.starts_with(name.as_str())) => {}
                other => report.problem(format!("{name} is not defined where it says"), || format!("{other:?}")),
            }
            if let Some(place) = &component.used
                && !source.text(place).is_some_and(|t| starts_expression(&t))
            {
                report.problem(format!("{name} is not used where it says"), || place.to_string());
            }
        }
        for table in read_node_tables(store, id, false) {
            for field in &table.fields {
                report.values += 1;
                let what = || format!("{}.{}", table.name, field.name);
                let set = origin.fields.iter().find(|f| f.table == table.key.0 && f.field == field.name);
                let Some(set) = set else {
                    report.problem(format!("nothing set {}", what()), || {
                        format!("{} on {node}", field.value.display_compact())
                    });
                    continue;
                };
                if ENGINE.iter().any(|dir| set.places[0].file.starts_with(dir)) {
                    report.problem(format!("{} leads into the engine", what()), || {
                        format!("{} on {node}", set.places[0])
                    });
                }
                for place in &set.places {
                    if !source.text(place).is_some_and(|t| starts_expression(&t)) {
                        report.problem(format!("{} was not set where it says", what()), || format!("{place}, {node}"));
                    }
                }
            }
        }
    }
    report
}

/// Asks a new app the way a host does that loaded it as a library. Fails when the app does not hand
/// [`NvApp::inspect`] on to the reactive app inside.
#[track_caller]
pub fn check_answers_host<A: NvApp>() {
    let mut app = A::create(SurfaceId::ROOT);
    app.render(FrameId(1));
    let first = NodeId::from_raw_or_null(NodeId::ROOT.raw() + 1);
    let origins = ask_origins(&[NodeId::ROOT, first], true, |query| app.inspect(query));
    assert_eq!(origins[0].place, None, "nobody wrote the root");
    assert!(origins[1].place.is_some(), "`NvApp::inspect` reaches the reactive app: {:?}", origins[1]);
    let graph = ask_reactivity_graph(|query| app.inspect(query));
    assert!(!graph.effects.is_empty(), "the reactivity of the app is known");
}

/// A name, a path, or a literal.
fn starts_expression(text: &str) -> bool {
    text.starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '"' | ':' | '<'))
}

struct Source {
    root: PathBuf,
    files: HashMap<String, Option<Vec<String>>>,
}

impl Source {
    /// The rest of the line at `place`.
    fn text(&mut self, place: &SourcePlace) -> Option<String> {
        let root = &self.root;
        let lines = self.files.entry(place.file.clone()).or_insert_with(|| {
            let text = std::fs::read_to_string(root.join(&place.file)).ok()?;
            Some(text.lines().map(str::to_owned).collect())
        });
        let line = lines.as_ref()?.get(place.line as usize - 1)?;
        Some(line.chars().skip(place.col as usize - 1).collect())
    }
}
