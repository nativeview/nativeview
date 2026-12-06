//! `CountingAlloc` budgets for the `nv dev` Tier-1 differ: against a warm [`ViewSource`]
//! baseline, a save costs a bounded number of allocations independent of file size (the old
//! version is never re-lexed or re-parsed, the new one is indexed in recycled buffers, and only
//! the edited `view!` body is parsed).

nativeview_test_support::install_counting_allocator!();

use nativeview_cli::view_diff::{ViewDiffOutcome, ViewIndex, ViewSource};
use nativeview_test_support::view_fixtures::{replace_last, synthetic_view_source};
use nativeview_test_support::{AllocStats, measure_allocs};
use nativeview_view_syntax::LexTables;

/// Steady-state allocations of one save: the new text (one copy, the watch loop reads it from
/// disk), indexing it in recycled buffers, the diff, and recycling.
fn warm_save(lines: usize, edit: impl Fn(&str) -> String, expect_tier1: bool) -> AllocStats {
    let old = synthetic_view_source(lines);
    let new_text = edit(&old);
    let base = ViewSource::lexed(old, ViewIndex::default());
    let mut spare = ViewIndex::default();
    let save = |spare: &mut ViewIndex| {
        let new = ViewSource::lexed(new_text.clone(), std::mem::take(spare));
        let outcome = base.diff("src/panels.rs", &new, 1);
        *spare = new.into_index().expect("new version lexes");
        outcome
    };
    // Warm-up: sizes the recycled tables and parses the baseline's edited body once.
    save(&mut spare);
    let (outcome, stats) = measure_allocs(|| save(&mut spare));
    assert_eq!(
        matches!(outcome, ViewDiffOutcome::Tier1Patch { .. }),
        expect_tier1,
        "{outcome:?}"
    );
    stats
}

fn text_edit(src: &str) -> String {
    replace_last(src, "\"Press ", "\"Tap ")
}

fn style_edit(src: &str) -> String {
    replace_last(src, "padding(8.0)", "padding(12.5)")
}

fn comment_edit(src: &str) -> String {
    replace_last(src, "opacity: 0.5)", "opacity: 0.5) // probe")
}

/// Allocation budget of one Tier-1 save: the new text, the site nesting tables, one parsed body,
/// the lowered patch and its log lines.
const TIER1_SAVE_ALLOCS: usize = 96;
/// A no-op save only copies the new text.
const NOOP_SAVE_ALLOCS: usize = 1;

#[test]
fn tier1_save_allocations_are_bounded_and_independent_of_file_size() {
    for edit in [text_edit as fn(&str) -> String, style_edit] {
        let budget = warm_save(5_000, edit, true);
        assert!(
            budget.allocs <= TIER1_SAVE_ALLOCS,
            "5k-line Tier-1 save: {budget:?} > {TIER1_SAVE_ALLOCS} allocs"
        );
        // Same digit count of the edited line number (~1,995 / ~8,995) so the log strings are
        // the same length; 4.5x the `view!` sites would show any per-site growth realloc.
        let small = warm_save(2_000, edit, true);
        let large = warm_save(9_000, edit, true);
        assert_eq!(
            small.allocs, large.allocs,
            "allocation count must not scale with file size (2k lines {small:?}, 9k {large:?})"
        );
    }
}

#[test]
fn noop_save_allocates_only_the_new_text() {
    let stats = warm_save(5_000, comment_edit, false);
    assert!(stats.allocs <= NOOP_SAVE_ALLOCS, "{stats:?}");
}

#[test]
fn recycled_tables_make_lexing_allocation_free() {
    let src = synthetic_view_source(5_000);
    let mut tables = LexTables::tokenize(&src).expect("lex");
    let ((), stats) = measure_allocs(|| tables.tokenize_into(&src).expect("lex"));
    assert_eq!(stats.allocs, 0, "{stats:?}");
}
