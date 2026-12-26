//! The rows whose text changes with the clock, and the moment the next one changes.

use nativeview_date_text::{DateText, DateTextMode, DateTextRef, StackTextBuf, next_date_text_change_ms};

/// Longest wait between two looks at the clock: the clock can jump (sleep, a corrected time),
/// and a timer that waits for the next hour would show the old text until then.
const MAX_WAIT_MS: u32 = 60_000;

struct LiveRow<K, E> {
    key: K,
    element: E,
    start_epoch_s: i64,
    target_epoch_s: i64,
    mode: DateTextMode,
    shown_epoch_s: i64,
}

impl<K, E> LiveRow<K, E> {
    fn write<'b>(&self, epoch_s: i64, buf: &'b mut StackTextBuf) -> &'b str {
        buf.clear();
        // A row that shows its fallback is not live.
        DateText::format_into(self.start_epoch_s, self.target_epoch_s, self.mode, "", epoch_s, buf);
        buf.as_str()
    }

    fn next_change_ms(&self, now_ms: i64) -> Option<u32> {
        next_date_text_change_ms(self.start_epoch_s, self.target_epoch_s, self.mode, true, now_ms)
    }
}

/// Every live row (`K`) with the element (`E`) that shows it.
pub(crate) struct LiveTimes<K, E> {
    rows: Vec<LiveRow<K, E>>,
}

impl<K: Copy + PartialEq, E> LiveTimes<K, E> {
    pub(crate) const fn new() -> Self {
        Self { rows: Vec::new() }
    }

    /// Follows `row`, shown by `element` since `now_ms`. A row that never changes again (static
    /// text, an expired countdown) is dropped.
    pub(crate) fn set(&mut self, key: K, element: E, row: DateTextRef<'_>, now_ms: i64) {
        self.remove(key);
        if !row.is_time_varying() {
            return;
        }
        let live = LiveRow {
            key,
            element,
            start_epoch_s: row.start_epoch_s(),
            target_epoch_s: row.target_epoch_s(),
            mode: row.mode(),
            shown_epoch_s: now_ms.div_euclid(1_000),
        };
        if live.next_change_ms(now_ms).is_some() {
            self.rows.push(live);
        }
    }

    pub(crate) fn remove(&mut self, key: K) {
        self.retain(|other| other != key);
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(K) -> bool) {
        self.rows.retain(|row| keep(row.key));
    }

    /// Hands every text that differs from the shown one to `write`, and forgets the rows that
    /// just showed their last text.
    pub(crate) fn tick(&mut self, now_ms: i64, mut write: impl FnMut(&E, &str)) {
        let now_s = now_ms.div_euclid(1_000);
        let (mut shown, mut next) = (StackTextBuf::new(), StackTextBuf::new());
        self.rows.retain_mut(|row| {
            let text = row.write(now_s, &mut next);
            if row.write(row.shown_epoch_s, &mut shown) != text {
                write(&row.element, text);
            }
            row.shown_epoch_s = now_s;
            row.next_change_ms(now_ms).is_some()
        });
    }

    /// Milliseconds until [`Self::tick`] has something to do; `None` without a live row.
    pub(crate) fn wait_ms(&self, now_ms: i64) -> Option<u32> {
        let next = self.rows.iter().filter_map(|row| row.next_change_ms(now_ms)).min()?;
        Some(next.min(MAX_WAIT_MS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    const NOW: i64 = 1_709_215_509;

    fn row(start: i64, target: i64, mode: DateTextMode, fallback: &str) -> (NodeStore, NodeId) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.edit::<DateText>(node).start_epoch_s(start).target_epoch_s(target).mode(mode).fallback(fallback);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());
        (store, node)
    }

    fn follow(times: &mut LiveTimes<u32, &'static str>, key: u32, target: i64, mode: DateTextMode, now_ms: i64) {
        let (store, node) = row(0, target, mode, "");
        times.set(key, "el", store.try_row::<DateText>(node).unwrap(), now_ms);
    }

    fn ticked(times: &mut LiveTimes<u32, &'static str>, now_ms: i64) -> Vec<String> {
        let mut out = Vec::new();
        times.tick(now_ms, |_, text| out.push(text.to_owned()));
        out
    }

    #[test]
    fn a_countdown_changes_on_the_second_and_ends_at_zero() {
        let mut times = LiveTimes::new();
        follow(&mut times, 1, NOW + 2, DateTextMode::BoundedCountdown, NOW * 1_000 + 250);
        assert_eq!(times.wait_ms(NOW * 1_000 + 250), Some(750));
        assert_eq!(ticked(&mut times, NOW * 1_000 + 999), Vec::<String>::new(), "a timer that fires early");
        assert_eq!(ticked(&mut times, (NOW + 1) * 1_000), ["0:01"]);
        assert_eq!(times.wait_ms((NOW + 1) * 1_000), Some(1_000));
        assert_eq!(ticked(&mut times, (NOW + 2) * 1_000), ["0:00"]);
        assert_eq!(times.wait_ms((NOW + 2) * 1_000), None, "an expired countdown needs no timer");
        assert!(times.rows.is_empty(), "and keeps no element alive");
    }

    #[test]
    fn a_page_that_slept_catches_up_with_one_write() {
        let mut times = LiveTimes::new();
        follow(&mut times, 1, NOW + 600, DateTextMode::BoundedCountdown, NOW * 1_000);
        assert_eq!(ticked(&mut times, (NOW + 540) * 1_000 + 3), ["1:00"]);
        assert_eq!(ticked(&mut times, (NOW + 9_000) * 1_000), ["0:00"]);
        assert_eq!(times.wait_ms((NOW + 9_000) * 1_000), None);
    }

    #[test]
    fn text_that_changes_every_hour_still_checks_the_clock_every_minute() {
        let mut times = LiveTimes::new();
        follow(&mut times, 1, NOW + 5 * 86_400 + 1_800, DateTextMode::Relative, NOW * 1_000);
        assert_eq!(times.wait_ms(NOW * 1_000), Some(MAX_WAIT_MS));
        assert_eq!(ticked(&mut times, (NOW + 60) * 1_000), Vec::<String>::new(), "same text, no write");
        assert_eq!(ticked(&mut times, (NOW + 5 * 86_400) * 1_000), ["30m"]);
    }

    #[test]
    fn the_timer_waits_for_the_first_row_to_change() {
        let mut times = LiveTimes::new();
        follow(&mut times, 1, NOW + 5 * 86_400 + 1_800, DateTextMode::Relative, NOW * 1_000 + 400);
        follow(&mut times, 2, NOW + 90, DateTextMode::Timer, NOW * 1_000 + 400);
        assert_eq!(times.wait_ms(NOW * 1_000 + 400), Some(600));
        times.remove(2);
        assert_eq!(times.wait_ms(NOW * 1_000 + 400), Some(MAX_WAIT_MS));
        times.retain(|_| false);
        assert_eq!(times.wait_ms(NOW * 1_000 + 400), None);
    }

    #[test]
    fn a_changed_row_replaces_the_old_one() {
        let mut times = LiveTimes::new();
        follow(&mut times, 1, NOW + 90, DateTextMode::Timer, NOW * 1_000);
        follow(&mut times, 1, NOW + 30, DateTextMode::Timer, NOW * 1_000);
        assert_eq!(ticked(&mut times, (NOW + 1) * 1_000), ["0:29"]);
        follow(&mut times, 1, NOW + 30, DateTextMode::Date, NOW * 1_000);
        assert_eq!(times.wait_ms(NOW * 1_000), None, "a date does not tick");
    }

    #[test]
    fn a_fallback_and_an_empty_row_do_not_tick() {
        for (mode, fallback) in [
            (DateTextMode::Timer, "soon"),
            (DateTextMode::Timer, ""),
            (DateTextMode::BoundedCountdown, "soon"),
            (DateTextMode::Relative, "soon"),
            (DateTextMode::Offset, "soon"),
        ] {
            let (store, node) = row(0, 0, mode, fallback);
            let mut times = LiveTimes::<u32, ()>::new();
            times.set(1, (), store.try_row::<DateText>(node).unwrap(), NOW * 1_000);
            assert_eq!(times.wait_ms(NOW * 1_000), None, "{mode:?} {fallback:?}");
        }
    }
}
