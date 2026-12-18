//! Launch-time cost the DMG self-installer adds to every app start.
//!
//! `maybe_auto_install_from_dmg` runs before the first frame on macOS. Outside an opted-in `.app`
//! (as here: the bench binary has no `NvAutoInstallFromDMG` key) it must return `false` after one
//! `Info.plist` lookup, so this measures the fixed overhead every launch pays.

use std::hint::black_box;
use std::path::Path;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_macos_dmg_installer::{
    is_app_translocated_path, is_in_applications_dir, maybe_auto_install_from_dmg,
};

fn bench_launch_check(c: &mut Criterion) {
    c.bench_function("maybe_auto_install_from_dmg/not_opted_in", |b| {
        b.iter(|| black_box(maybe_auto_install_from_dmg()));
    });
}

fn bench_path_predicates(c: &mut Criterion) {
    let home = Path::new("/Users/alice");
    let user_app = Path::new("/Users/alice/Applications/Demo.app");
    let dmg_app = Path::new("/Volumes/Demo 1.0/Demo.app");
    let translocated = Path::new(
        "/private/var/folders/xy/T/AppTranslocation/0A1B2C3D-0000-1111-2222-333344445555/d/Demo.app",
    );
    c.bench_function("is_in_applications_dir/home_applications", |b| {
        b.iter(|| is_in_applications_dir(black_box(user_app), Some(black_box(home))));
    });
    c.bench_function("is_in_applications_dir/dmg_volume", |b| {
        b.iter(|| is_in_applications_dir(black_box(dmg_app), Some(black_box(home))));
    });
    c.bench_function("is_app_translocated_path/translocated", |b| {
        b.iter(|| is_app_translocated_path(black_box(translocated)));
    });
}

criterion_group!(benches, bench_launch_check, bench_path_predicates);
criterion_main!(benches);
