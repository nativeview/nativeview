//! `module-location`: compute real WGS84 haversine distance, initial bearing, and circular
//! geofence containment alongside live browser geolocation via `DirectLocationClient`.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_app::try_use_direct_host;
use nativeview_location::{
    Accuracy, DirectLocationClient, GeofenceRegion, LocationAsyncBackend, LocationFix, bearing_deg,
    haversine_distance_m,
};
use nativeview_reactive::{
    LocalSignal, SharedSignal, create_effect, on_cleanup, use_shared_signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

// Harbor Pier 4 pickup zone (radius 250 m).
const ZONE_LAT: f64 = 53.5413;
const ZONE_LON: f64 = 9.9841;
const ZONE_RADIUS_M: f64 = 250.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Pier4,
    Station,
    Airport,
}

impl Spot {
    const fn coords(self) -> (&'static str, f64, f64) {
        match self {
            Self::Pier4 => ("Harbor Pier 4", 53.5420, 9.9852),
            Self::Station => ("Central Station", 53.5529, 10.0067),
            Self::Airport => ("Airport Terminal", 53.6304, 9.9882),
        }
    }
}

fn format_distance(meters: f64) -> String {
    if meters < 1000.0 {
        format!("{:.0} m", meters)
    } else {
        format!("{:.2} km", meters / 1000.0)
    }
}

fn describe_location_error(status: NvModStatus) -> &'static str {
    match status {
        NvModStatus::PermissionDenied => "Location permission was denied.",
        NvModStatus::Cancelled => "Location request timed out or was cancelled.",
        NvModStatus::Unsupported => "Geolocation is unsupported on this host.",
        _ => "Could not read device location.",
    }
}

fn zone_distance_and_bearing(zone: &GeofenceRegion, lat: f64, lon: f64) -> (f64, f64, bool) {
    let dist = haversine_distance_m(zone.latitude, zone.longitude, lat, lon);
    let brg = bearing_deg(zone.latitude, zone.longitude, lat, lon);
    (dist, brg, dist <= zone.radius_m)
}

fn cancel_pending_request(
    active_gen: &AtomicU32,
    pending_req: LocalSignal<Option<u64>>,
    busy: LocalSignal<bool>,
) -> bool {
    if !busy.peek() && pending_req.peek().is_none() {
        return false;
    }
    active_gen.fetch_add(1, Ordering::AcqRel);
    if let Some(req_id) = pending_req.peek()
        && let Some(host) = try_use_direct_host()
        && let Some(client) = host.client::<DirectLocationClient>()
    {
        LocationAsyncBackend::cancel(&*client, req_id);
    }
    pending_req.set(None);
    busy.set(false);
    true
}

#[component]
pub fn PickupGeofenceCheck(spot: LocalSignal<Spot>) -> impl View {
    let custom_fix = LocalSignal::new(None::<(String, f64, f64)>);
    let busy = LocalSignal::new(false);
    let active_gen = Arc::new(AtomicU32::new(0));
    let pending_req = LocalSignal::new(None::<u64>);
    let note = LocalSignal::new("Pick a waypoint or request your live device fix.".to_owned());
    let reply = SharedSignal::new(None::<(u32, Result<LocationFix, NvModStatus>)>);
    let replied = use_shared_signal(&reply);

    let gen_spot = Arc::clone(&active_gen);
    create_effect(move || {
        let _ = spot.get();
        let cancelled = cancel_pending_request(&gen_spot, pending_req, busy);
        let cleared = custom_fix.peek().is_some();
        if cleared {
            custom_fix.set(None);
        }
        if cancelled || cleared {
            note.set("Showing preset waypoint.".to_owned());
        }
    });

    let gen_effect = Arc::clone(&active_gen);
    create_effect(move || {
        let Some((reply_gen, res)) = replied.get() else {
            return;
        };
        if reply_gen != gen_effect.load(Ordering::Acquire) {
            return;
        }
        pending_req.set(None);
        busy.set(false);
        match res {
            Ok(fix) => {
                custom_fix.set(Some(("Device fix".to_owned(), fix.latitude, fix.longitude)));
                if fix.horizontal_accuracy_m >= 0.0 {
                    note.set(format!("Live fix received (±{:.0} m).", fix.horizontal_accuracy_m));
                } else {
                    note.set("Live fix received.".to_owned());
                }
            }
            Err(err) => note.set(describe_location_error(err).to_owned()),
        }
    });

    let gen_cleanup = Arc::clone(&active_gen);
    on_cleanup(move || {
        let _ = cancel_pending_request(&gen_cleanup, pending_req, busy);
    });

    let reply_send = reply.clone();
    let gen_send = Arc::clone(&active_gen);
    let request_live = move |()| {
        if busy.peek() {
            return;
        }
        let Some(host) = try_use_direct_host() else {
            note.set("Location host is unavailable here.".to_owned());
            return;
        };
        let Some(client) = host.client::<DirectLocationClient>() else {
            note.set("Location host is unavailable here.".to_owned());
            return;
        };
        let next_gen = gen_send.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        busy.set(true);
        note.set("Requesting browser position…".to_owned());
        let sink = reply_send.clone();
        let gen_cb = Arc::clone(&gen_send);
        let req_id = client.current_position(
            Accuracy::Balanced,
            8_000,
            Box::new(move |res: Result<LocationFix, NvModStatus>| {
                if gen_cb.load(Ordering::Acquire) != next_gen {
                    return;
                }
                sink.update_if(|slot| {
                    if slot.as_ref().is_none_or(|prev| prev.0 <= next_gen) {
                        *slot = Some((next_gen, res));
                        true
                    } else {
                        false
                    }
                });
            }),
        );
        if gen_send.load(Ordering::Acquire) == next_gen && busy.peek() {
            pending_req.set(req_id);
        }
    };

    let gen_cancel = Arc::clone(&active_gen);
    let cancel_live = move |()| {
        if cancel_pending_request(&gen_cancel, pending_req, busy) {
            note.set("Location request cancelled.".to_owned());
        }
    };

    let gen_reset = Arc::clone(&active_gen);
    let reset_waypoint = move |()| {
        let _ = cancel_pending_request(&gen_reset, pending_req, busy);
        custom_fix.set(None);
        note.set("Showing preset waypoint.".to_owned());
    };

    let current_point = move || {
        if let Some((label, lat, lon)) = custom_fix.get() {
            (label, lat, lon)
        } else {
            let (label, lat, lon) = spot.get().coords();
            (label.to_owned(), lat, lon)
        }
    };

    let zone = Arc::new(GeofenceRegion {
        id: "harbor-pier-4".to_owned(),
        latitude: ZONE_LAT,
        longitude: ZONE_LON,
        radius_m: ZONE_RADIUS_M,
        notify_on_entry: true,
        notify_on_exit: true,
    });
    let zone_card = Arc::clone(&zone);
    let zone_badge = Arc::clone(&zone);
    let zone_badge_style = Arc::clone(&zone);
    let zone_coords = Arc::clone(&zone);

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "location-card",
                style: move || {
                    let t = use_theme();
                    let (_, lat, lon) = current_point();
                    let (_, _, inside) = zone_distance_and_bearing(&zone_card, lat, lon);
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, if inside { t.status.accent.border } else { t.border.default })
                },
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Text(
                        move || current_point().0,
                        test_id: "location-label",
                        style: move || {
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .flex_shrink(1.0)
                                .font_size(14.0)
                                .font_weight(600)
                                .color(use_theme().text.primary)
                        },
                    )
                    Text(
                        move || {
                            let (_, lat, lon) = current_point();
                            let (_, _, inside) = zone_distance_and_bearing(&zone_badge, lat, lon);
                            if inside { "Inside 250 m zone" } else { "Outside zone" }
                        },
                        test_id: "location-zone",
                        style: move || {
                            let t = use_theme();
                            let (_, lat, lon) = current_point();
                            let (_, _, inside) = zone_distance_and_bearing(&zone_badge_style, lat, lon);
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(12.0)
                                .font_weight(600)
                                .color(if inside { t.status.accent.text } else { t.text.secondary })
                        },
                    )
                }
                Text(
                    move || {
                        let (_, lat, lon) = current_point();
                        let (dist, brg, _) = zone_distance_and_bearing(&zone_coords, lat, lon);
                        format!("{lat:.4}°, {lon:.4}° · {} · bearing {:.0}°", format_distance(dist), brg)
                    },
                    test_id: "location-coords",
                    style: move || TypedStyle::new().font_size(12.5).tabular_nums().color(use_theme().text.secondary),
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: move || if busy.get() { "Locating…" } else { "Use device location" },
                    test_id: "location-live",
                    size: ButtonSize::Sm,
                    disabled: move || busy.get(),
                    on_press: request_live,
                )
                Button(
                    label: "Cancel",
                    test_id: "location-cancel",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || !busy.get(),
                    on_press: cancel_live,
                )
                Button(
                    label: "Reset waypoint",
                    test_id: "location-reset",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || busy.get() || custom_fix.get().is_none(),
                    on_press: reset_waypoint,
                )
            }
            Text(
                move || note.get(),
                test_id: "location-note",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const SPOTS: [(Spot, &str, &str); 3] = [
    (Spot::Pier4, "pier", "Pier 4"),
    (Spot::Station, "station", "Station"),
    (Spot::Airport, "airport", "Airport"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("location.rs"), "demo")
}

#[component]
pub fn ModuleLocationDemo() -> impl View {
    let spot = LocalSignal::new(Spot::Pier4);
    DemoPanel::new("pg-mod-location-root")
        .control(demo_choice(
            "pg-mod-location-spot",
            "Waypoint",
            &SPOTS,
            move || spot.get(),
            move |s| spot.set(s),
        ))
        .demo(PickupGeofenceCheck::new(spot))
        .build()
}
