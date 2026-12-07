//! Criterion benchmarks for `nativeview-notifications`:
//! - Validation (`validate_notification_request`)
//! - Clean-path and dirty-path sanitization
//! - `check_permission`, `schedule_or_show`, `cancel`, and `poll_events` across `ServiceSlots` and Direct C-ABI

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, BatchSize, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_host_services::ServiceSlotsBuilder;
    use nativeview_notifications::{
        box_notifications_host_ops, sanitize_single_line, validate_notification_request,
        DirectNotificationsClient, MemoryNotifications, NotificationPermission,
        NotificationRequest, NotificationUrgency, NotificationsBackend, NotificationsService,
    };

    fn bench_notifications(c: &mut Criterion) {
        let req = NotificationRequest {
            id: "bench-notif-1".to_owned(),
            title: "Deployment complete".to_owned(),
            body: "Release v1.2.3 is live across all regions.".to_owned(),
            subtitle: Some("Production".to_owned()),
            tag: Some("deploys".to_owned()),
            urgency: NotificationUrgency::Normal,
            silent: false,
            action_labels: vec!["Inspect".to_owned(), "Rollback".to_owned()],
        };

        let mut g_val = c.benchmark_group("notifications_validate");
        g_val.bench_function("validate_request_zero_alloc", |b| {
            b.iter(|| assert!(black_box(validate_notification_request(black_box(&req)).is_ok())));
        });
        g_val.bench_function("sanitize_clean_title_borrow", |b| {
            b.iter(|| black_box(sanitize_single_line(black_box("Deployment complete"))));
        });
        g_val.finish();

        let mem = Arc::new(MemoryNotifications::with_permission(
            NotificationPermission::Granted,
        ));
        let slots = ServiceSlotsBuilder::new()
            .set::<NotificationsService>(Arc::new(NotificationsService::new(Arc::clone(&mem))))
            .build();
        let svc = slots.get::<NotificationsService>().expect("slot");
        let owned = box_notifications_host_ops(Arc::clone(&mem));
        let direct = DirectNotificationsClient::from_owned_ops(&owned, SurfaceToken::NULL)
            .expect("valid host ops");

        let mut g_ops = c.benchmark_group("notifications_dispatch");
        g_ops.bench_function("check_permission_service_slots", |b| {
            b.iter(|| black_box(svc.check_permission().expect("perm")));
        });
        g_ops.bench_function("check_permission_direct_c_abi", |b| {
            b.iter(|| black_box(direct.check_permission().expect("perm")));
        });
        g_ops.bench_function("poll_events_empty_direct_c_abi", |b| {
            b.iter(|| black_box(direct.poll_events().expect("poll")));
        });
        g_ops.bench_function("show_and_cancel_direct_c_abi", |b| {
            b.iter_batched(
                || {
                    mem.clear_history();
                    req.clone()
                },
                |r| {
                    direct.schedule_or_show(black_box(r)).expect("show");
                    direct
                        .cancel_notification(black_box("bench-notif-1"))
                        .expect("cancel");
                },
                BatchSize::SmallInput,
            );
        });
        g_ops.finish();
    }

    criterion_group!(benches, bench_notifications);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
