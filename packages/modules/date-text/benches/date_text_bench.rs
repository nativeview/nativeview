//! Criterion micro-benchmarks for `nativeview-date-text`: deterministic countdown/timer/relative/UTC
//! formatting and ISO-8601 UTC serialization.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_date_text::{write_iso8601_utc, DateText, DateTextMode};

    fn bench_date_text_format(c: &mut Criterion) {
        let mut buf = String::with_capacity(64);
        c.bench_function("date_text_format_all_modes", |b| {
            b.iter(|| {
                let mut total = 0usize;
                for mode in [
                    DateTextMode::Timer,
                    DateTextMode::BoundedCountdown,
                    DateTextMode::Relative,
                    DateTextMode::Time,
                    DateTextMode::Date,
                    DateTextMode::Offset,
                ] {
                    buf.clear();
                    DateText::format_into(
                        black_box(1_700_000_000),
                        black_box(1_700_003_725),
                        black_box(mode),
                        "--",
                        black_box(1_700_000_120),
                        &mut buf,
                    );
                    total += buf.len();
                }
                black_box(total)
            });
        });

        c.bench_function("date_text_write_iso8601_utc", |b| {
            b.iter(|| {
                buf.clear();
                write_iso8601_utc(black_box(1_709_215_509), &mut buf);
                black_box(buf.len())
            });
        });
    }

    criterion_group!(benches, bench_date_text_format);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
