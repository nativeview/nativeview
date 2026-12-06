//! Lists every `[INV:no-stutter-names]` violation as `path<TAB>new_path[<TAB>collision]` lines,
//! the rename checklist (`cargo run -q -p nativeview-arch-invariants --bin stutter-names`). Exits
//! non-zero while any remains. Links only the crate's own dependencies, like `land-guards`.

use std::process::ExitCode;

use nativeview_arch_invariants::hygiene::stutter_names::stutter_names;
use nativeview_arch_invariants::repo_index;

fn main() -> ExitCode {
    let found = stutter_names(repo_index());
    for stutter in &found {
        println!("{}", stutter.tsv_line());
    }
    let collisions = found.iter().filter(|s| s.collision).count();
    eprintln!("[INV:no-stutter-names]: {} violation(s), {collisions} collision(s)", found.len());
    if found.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
