//! What time it is where people look at a collection: [`use_now`].

use std::cell::Cell;

use nativeview_collection::Environment;
use nativeview_i18n::TimeZoneId;
use nativeview_reactive::{LocalSignal, create_effect, spawn};
use nativeview_timer::{epoch_ms, sleep_ms};

/// How long this waits at most until it looks at the clock again. After a device was asleep, or somebody has set its clock,
/// the day is wrong for no longer than that.
const LOOK_MS: i64 = 60_000;

/// The time for [`Environment::now_ms`]. The signal changes when another day begins in this time zone, so that "today" is
/// right also where an app stays open over night.
///
/// ```rust
/// use nativeview_collection_view::prelude::*;
/// use nativeview_i18n::TimeZoneId;
/// use nativeview_query::EntityStore;
/// # use nativeview_query::{ManualClock, Shared};
/// # use nativeview_reactive::ReactiveRuntime;
///
/// # ReactiveRuntime::new().run(|| -> Result<(), Box<dyn std::error::Error>> {
/// # let store = EntityStore::with_clock(Shared::new(ManualClock::new(0)));
/// let zone = TimeZoneId::parse("Europe/Berlin")?;
/// let now = use_now(zone.clone());
/// let schema = Schema::new("tasks", vec![Field::new("due", FieldType::Date)])?;
/// let tasks = use_collection(&store, schema, move || Environment {
///     now_ms: now.get(),
///     time_zone: zone.clone(),
///     ..Environment::default()
/// });
/// assert!(tasks.environment(Environment::today) > 20_000);
/// # Ok(())
/// # }).unwrap();
/// ```
#[must_use]
pub fn use_now(time_zone: TimeZoneId) -> LocalSignal<i64> {
    follow(time_zone, epoch_ms, LOOK_MS)
}

/// Follows a clock, and looks at it again after `most` milliseconds at the latest.
fn follow(time_zone: TimeZoneId, clock: impl Fn() -> i64 + 'static, most: i64) -> LocalSignal<i64> {
    let mut here = Environment { now_ms: clock(), time_zone, ..Environment::default() };
    let now = LocalSignal::new(here.now_ms);
    let follows = Cell::new(Some(async move {
        loop {
            let left = here.next_day_ms().saturating_sub(here.now_ms);
            sleep_ms(left.clamp(1, most) as u32).await;
            let today = here.today();
            here.now_ms = clock();
            if here.today() != today && now.try_set(here.now_ms).is_err() {
                return;
            }
        }
    }));
    // Where nothing runs effects, as when a page is only written once, there is no other day.
    create_effect(move || {
        let _task = follows.take().and_then(spawn);
    });
    now
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failure here is a failed test")]

    use std::rc::Rc;
    use std::task::Waker;
    use std::time::{Duration, Instant};

    use nativeview_reactive::ReactiveRuntime;

    use super::*;

    const DAY_MS: i64 = 86_400_000;

    /// Follows a clock that starts at a time and shows another one when it is looked at again. Returns what the signal had.
    fn seen(zone: &str, times: &[i64]) -> Vec<i64> {
        let runtime = ReactiveRuntime::new();
        let looks = Rc::new(Cell::new(0));
        let clock = {
            let (looks, times) = (Rc::clone(&looks), times.to_vec());
            move || {
                let look = looks.replace(looks.get() + 1);
                times[look.min(times.len() - 1)]
            }
        };
        let now = runtime.run(|| follow(TimeZoneId::parse(zone).unwrap(), clock, 2));
        let mut seen = vec![runtime.run(|| now.get())];
        let until = Instant::now() + Duration::from_secs(20);
        while looks.get() <= times.len() {
            assert!(Instant::now() < until, "the clock is looked at {} times", looks.get());
            runtime.flush();
            while runtime.poll_work(Waker::noop()) {
                runtime.flush();
            }
            let at = runtime.run(|| now.get());
            if seen.last() != Some(&at) {
                seen.push(at);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        seen
    }

    #[test]
    fn another_day_is_news_and_another_minute_is_not() {
        let night = 20_000 * DAY_MS;
        // Timers can wake up too early.
        assert_eq!(seen("UTC", &[night - 5, night - 1, night, night + DAY_MS - 1]), [night - 5, night]);
    }

    #[test]
    fn a_day_ends_where_people_are() {
        // Day 20,000 is in October, when Berlin is two hours ahead.
        let night = 20_000 * DAY_MS - 7_200_000;
        assert_eq!(seen("Europe/Berlin", &[night - 3, night + 1, night + 7_200_000]), [night - 3, night + 1]);
    }

    #[test]
    fn a_clock_that_people_set_back_is_followed() {
        let night = 20_000 * DAY_MS;
        assert_eq!(seen("UTC", &[night - 2, night - 5 * DAY_MS - 2, night - 5 * DAY_MS - 1]), [night - 2, night - 5 * DAY_MS - 2]);
    }
}
