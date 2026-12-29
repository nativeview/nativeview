//! `module-sensors`: convert Euler tilt angles into unit quaternions (`attitude_from_euler`),
//! rotate gravity vectors (`attitude_rotate_vec3`), probe host capabilities via
//! `DirectSensorsClient`, and render a live bubble level.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::try_use_direct_host;
use nativeview_reactive::{LocalSignal, create_effect};
use nativeview_sensors::{
    DirectSensorsClient, EulerAngles, STANDARD_GRAVITY_MPS2, SensorAvailability, SensorKind,
    attitude_from_euler, attitude_rotate_vec3, attitude_to_euler,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, FlexWrap};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TiltPreset {
    Flat,
    TiltLeft,
    TiltRight,
    Steep,
}

impl TiltPreset {
    const fn degrees(self) -> (f64, f64) {
        match self {
            Self::Flat => (0.0, 0.0),
            Self::TiltLeft => (-14.0, 0.0),
            Self::TiltRight => (14.0, 0.0),
            Self::Steep => (28.0, 16.0),
        }
    }
}

fn offset_bounds(preset: TiltPreset) -> (f64, f64) {
    let (base_roll, _) = preset.degrees();
    (-45.0 - base_roll, 45.0 - base_roll)
}

#[component]
pub fn SpiritLevel(preset: LocalSignal<TiltPreset>) -> impl View {
    let roll_offset = LocalSignal::new(0.0_f64);
    let host_summary = LocalSignal::new("Probe device sensors to check hardware availability.".to_owned());

    create_effect(move || {
        let _ = preset.get();
        roll_offset.set(0.0);
    });

    let probe_host = move |()| {
        let Some(host) = try_use_direct_host() else {
            host_summary.set("Sensor host is unavailable here.".to_owned());
            return;
        };
        let Some(client) = host.client::<DirectSensorsClient>() else {
            host_summary.set("Sensor host is unavailable here.".to_owned());
            return;
        };
        match (client.capabilities(), client.availability(SensorKind::Attitude)) {
            (Ok(caps), Ok(avail)) => {
                let avail_text = match avail {
                    SensorAvailability::Available => "available",
                    SensorAvailability::PermissionRequired => "permission required",
                    SensorAvailability::Denied => "denied",
                    SensorAvailability::Unsupported => "unsupported",
                };
                let mut hw = Vec::new();
                if caps.accelerometer {
                    hw.push("accelerometer");
                }
                if caps.gyroscope {
                    hw.push("gyroscope");
                }
                let hw_note = if hw.is_empty() {
                    "no IMU sensors reported".to_owned()
                } else {
                    hw.join(" + ")
                };
                host_summary.set(format!("Attitude {avail_text} · {hw_note}."));
            }
            _ => host_summary.set("Could not read sensor capabilities.".to_owned()),
        }
    };

    let current_attitude = move || {
        let (roll_deg, pitch_deg) = preset.get().degrees();
        let roll = (roll_deg + roll_offset.get()).clamp(-45.0, 45.0);
        let q = attitude_from_euler(
            EulerAngles {
                roll_rad: roll.to_radians(),
                pitch_rad: pitch_deg.to_radians(),
                yaw_rad: 0.0,
            },
            0,
        );
        let gravity = attitude_rotate_vec3(q, [0.0, 0.0, -STANDARD_GRAVITY_MPS2]);
        let euler = attitude_to_euler(q);
        (q, euler, gravity)
    };

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "sensors-level",
                aria: AriaProps::new().role(AriaRole::Image).label("Spirit level bubble indicator"),
                style: move || {
                    let t = use_theme();
                    let (_, euler, _) = current_attitude();
                    let level = euler.roll_rad.to_degrees().abs() < 1.5
                        && euler.pitch_rad.to_degrees().abs() < 1.5;
                    TypedStyle::row()
                        .height_px(56.0)
                        .position_relative()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .overflow_clip()
                        .radius(28.0)
                        .background(t.surface.subtle)
                        .border(1.5, if level { t.status.success.border } else { t.border.default })
                },
            ) {
                Node(
                    aria: AriaProps::new().hidden(true),
                    style: move || {
                        TypedStyle::new()
                            .position_absolute()
                            .width_px(36.0)
                            .height_px(36.0)
                            .radius(18.0)
                            .border(1.0, use_theme().border.strong)
                    },
                )
                Node(
                    test_id: "sensors-bubble",
                    aria: AriaProps::new().hidden(true),
                    style: move || {
                        let t = use_theme();
                        let (_, euler, _) = current_attitude();
                        let roll_deg = euler.roll_rad.to_degrees();
                        let pitch_deg = euler.pitch_rad.to_degrees();
                        let level = roll_deg.abs() < 1.5 && pitch_deg.abs() < 1.5;
                        let shift_x = (roll_deg as f32 * 2.4).clamp(-108.0, 108.0);
                        let shift_y = (pitch_deg as f32 * 0.45).clamp(-10.0, 10.0);
                        TypedStyle::new()
                            .width_px(28.0)
                            .height_px(28.0)
                            .radius(14.0)
                            .translate(shift_x, shift_y)
                            .background(if level { t.status.success.solid } else { t.status.accent.solid })
                    },
                )
            }
            Text(
                move || {
                    let (q, euler, g) = current_attitude();
                    format!(
                        "Roll {:+.1}° · Pitch {:+.1}° · g=({:+.2}, {:+.2}) · qw={:.3}",
                        euler.roll_rad.to_degrees(),
                        euler.pitch_rad.to_degrees(),
                        g[0],
                        g[1],
                        q.qw,
                    )
                },
                test_id: "sensors-readout",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new().font_size(12.0).tabular_nums().color(use_theme().text.primary),
            )
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                Node(style: TypedStyle::row().gap(6.0)) {
                    Button(
                        label: "−5°",
                        accessibility_label: "Tilt 5 degrees left",
                        test_id: "sensors-left",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        disabled: move || {
                            let (min_off, _) = offset_bounds(preset.get());
                            roll_offset.get() <= min_off + f64::EPSILON
                        },
                        on_press: move |()| {
                            let (min_off, max_off) = offset_bounds(preset.peek());
                            roll_offset.set((roll_offset.peek() - 5.0).clamp(min_off, max_off));
                        },
                    )
                    Button(
                        label: "+5°",
                        accessibility_label: "Tilt 5 degrees right",
                        test_id: "sensors-right",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        disabled: move || {
                            let (_, max_off) = offset_bounds(preset.get());
                            roll_offset.get() >= max_off - f64::EPSILON
                        },
                        on_press: move |()| {
                            let (min_off, max_off) = offset_bounds(preset.peek());
                            roll_offset.set((roll_offset.peek() + 5.0).clamp(min_off, max_off));
                        },
                    )
                    Button(
                        label: "Zero",
                        test_id: "sensors-zero",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        disabled: move || roll_offset.get().abs() < f64::EPSILON,
                        on_press: move |()| roll_offset.set(0.0),
                    )
                }
                Button(
                    label: "Probe host",
                    test_id: "sensors-probe",
                    size: ButtonSize::Sm,
                    on_press: probe_host,
                )
            }
            Text(
                move || host_summary.get(),
                test_id: "sensors-host",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const PRESETS: [(TiltPreset, &str, &str); 4] = [
    (TiltPreset::Flat, "flat", "Level"),
    (TiltPreset::TiltLeft, "left", "Left"),
    (TiltPreset::TiltRight, "right", "Right"),
    (TiltPreset::Steep, "steep", "Steep"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("sensors.rs"), "demo")
}

#[component]
pub fn ModuleSensorsDemo() -> impl View {
    let preset = LocalSignal::new(TiltPreset::Flat);
    DemoPanel::new("pg-mod-sensors-root")
        .control(demo_choice(
            "pg-mod-sensors-preset",
            "Tilt",
            &PRESETS,
            move || preset.get(),
            move |p| preset.set(p),
        ))
        .demo(SpiritLevel::new(preset))
        .build()
}
