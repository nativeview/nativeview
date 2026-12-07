//! Criterion benchmarks for `nativeview-notifications-web`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, BatchSize, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_notifications::{
        DirectNotificationsClient, NotificationPermission, NotificationRequest,
        NotificationUrgency, NotificationsBackend,
    };
    use nativeview_notifications_web::{web_notifications, web_notifications_host_ops};

    fn bench_notifications_web(c: &mut Criterion) {
        let host = web_notifications();
        host.set_permission(NotificationPermission::Granted);
        let owned = web_notifications_host_ops(Arc::clone(&host));
        let client = DirectNotificationsClient::from_owned_ops(&owned, SurfaceToken::NULL)
            .expect("valid host ops");

        c.bench_function("notifications_web_check_permission_direct", |b| {
            b.iter(|| black_box(client.check_permission().expect("perm")));
        });

        let req = NotificationRequest {
            id: "web-bench-1".to_owned(),
            title: "Build finished".to_owned(),
            body: "All checks passed".to_owned(),
            subtitle: None,
            tag: Some("ci".to_owned()),
            urgency: NotificationUrgency::Normal,
            silent: false,
            action_labels: vec!["Open".to_owned()],
        };
        c.bench_function("notifications_web_show_and_cancel_direct", |b| {
            b.iter_batched(
                || {
                    host.clear_history();
                    req.clone()
                },
                |r| {
                    client.schedule_or_show(black_box(r)).expect("show");
                    client
                        .cancel_notification(black_box("web-bench-1"))
                        .expect("cancel");
                },
                BatchSize::SmallInput,
            );
        });
    }

    criterion_group!(benches, bench_notifications_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
