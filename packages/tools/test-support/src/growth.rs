//! How the work of a function grows with its input, measured so that other work on the machine
//! cannot change the result.

use std::time::Duration;

/// Processor time of the calling thread. Unlike a clock on the wall, it stands still while other
/// threads and programs run.
#[cfg(unix)]
pub fn thread_cpu_time() -> Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `time` is a valid `timespec` that the call fills in.
    let status = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    assert_eq!(status, 0, "the thread has a clock of its own");
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// Time since the first call: this system has no clock for one thread in `libc`.
#[cfg(not(unix))]
pub fn thread_cpu_time() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

/// Checks that `run(4 * size)` takes about four times as long as `run(size)`, and not sixteen times
/// as it would with quadratic work. It compares a program with itself, so the speed of the machine
/// does not matter. A disturbed measurement gets more tries.
pub fn assert_linear(what: &str, size: usize, run: impl Fn(usize)) {
    let time = |size| {
        let start = thread_cpu_time();
        run(size);
        thread_cpu_time() - start
    };
    let (mut small, mut large) = (Duration::MAX, Duration::MAX);
    for _ in 0..8 {
        small = small.min(time(size));
        large = large.min(time(4 * size));
        if large < small * 8 {
            return;
        }
    }
    assert!(large < small * 8, "{what}: {small:?} for {size}, but {large:?} for {}", 4 * size);
}

#[cfg(test)]
mod tests {
    use super::assert_linear;

    fn spin(steps: usize) {
        for step in 0..steps {
            std::hint::black_box(step);
        }
    }

    #[test]
    fn linear_work_passes() {
        assert_linear("linear", 50_000, spin);
    }

    #[test]
    #[should_panic(expected = "quadratic: ")]
    fn quadratic_work_is_found() {
        assert_linear("quadratic", 500, |size| spin(size * size));
    }
}
