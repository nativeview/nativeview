//! `debt [BASE_CHECKOUT]`: the open findings of every structural rule as a Markdown table, next to
//! those of the base checkout. Fails when a rule has more than there. An example, not a binary: the policy registry is a dev-dependency.

use std::path::PathBuf;
use std::process::ExitCode;

use nativeview_arch_invariants::debt::{growth, open_debt, top_files};
use nativeview_arch_invariants::{repo_root, RepoIndex};
use nativeview_xtask::policy_registry::POLICIES;

fn main() -> ExitCode {
    let arg = std::env::args().nth(1);
    let now = open_debt(&RepoIndex::at(repo_root()), POLICIES);
    let base = arg.map(|dir| open_debt(&RepoIndex::at(PathBuf::from(dir)), POLICIES));
    println!("| Rule | Base | Now | Most findings |\n| :--- | ---: | ---: | :--- |");
    for (i, debt) in now.iter().enumerate() {
        let before = base.as_ref().map_or_else(|| "-".to_owned(), |b| b[i].findings.len().to_string());
        let files: Vec<String> =
            top_files(&debt.findings, 3).iter().map(|(file, n)| format!("`{file}` ({n})")).collect();
        println!("| `{}` | {before} | {} | {} |", debt.rule, debt.findings.len(), files.join(", "));
    }
    let grown = base.as_ref().map(|base| growth(base, &now)).unwrap_or_default();
    for g in &grown {
        println!("\nerror: [INV:{}] grew from {} to {} findings. Not in the base:\n", g.rule, g.before, g.after);
        for v in &g.new {
            println!("- `{}:{}`: {}", v.path, v.line, v.reason);
        }
    }
    if grown.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
