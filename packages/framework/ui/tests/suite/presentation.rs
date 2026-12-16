//! Tests for native-by-default [`PresentationPolicy::ADAPTIVE`] resolution across high-level
//! `nativeview-ui` controls (`Switch`, `Checkbox`, `SegmentedControl`, `Select`, `Slider`,
//! `Stepper`, `Button`, `DatePicker`, `TimePicker`).

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{HostToolkit, PlatformOs, TraitOverrides};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    ButtonValue, CheckboxValue, DatePickerValue, ListOption, SegmentedControlValue, SelectValue,
    SliderValue, StepperValue, TimePickerValue, ToggleValue,
};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text, TraitScope};

fn mount_controls(
    platform: PlatformOs,
    toolkit: HostToolkit,
    policy: Option<PresentationPolicy>,
) -> ReactiveSurface {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let opts = vec![
            ListOption::new("a", "Alpha"),
            ListOption::new("b", "Beta"),
        ];
        let body = Node::new()
            .child(Switch::builder().test_id("ctrl-switch").checked(true).label("Notifications").build())
            .child(
                Checkbox::builder()
                    .test_id("ctrl-checkbox")
                    .checked(CheckboxState::Checked)
                    .label("Agree")
                    .build(),
            )
            .child(
                SegmentedControl::builder()
                    .test_id("ctrl-segmented")
                    .options(opts.clone())
                    .value("a")
                    .build(),
            )
            .child(
                Select::builder()
                    .test_id("ctrl-select")
                    .options(opts)
                    .value("a")
                    .build(),
            )
            .child(Slider::builder().test_id("ctrl-slider").value(42.0).build())
            .child(Stepper::builder().test_id("ctrl-stepper").value(3.0).build())
            .child(Button::builder().test_id("ctrl-button-label").label("Save").build())
            .child(
                Button::builder()
                    .test_id("ctrl-button-rich")
                    .children(AnyView::new(Text("Rich child")))
                    .build(),
            )
            .child(DatePicker::builder().test_id("ctrl-date").build())
            .child(TimePicker::builder().test_id("ctrl-time").build());

        let wrapped = if let Some(pol) = policy {
            AnyView::new(
                PresentationPolicyProvider::builder()
                    .policy(pol)
                    .children(AnyView::new(body))
                    .build(),
            )
        } else {
            AnyView::new(body)
        };

        TraitScope::new(
            TraitOverrides::new()
                .with::<PlatformOs>(platform)
                .with::<HostToolkit>(toolkit),
            wrapped,
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    surface
}

#[test]
fn adaptive_default_emits_native_leaf_controls_on_native_os_hosts() {
    let native_hosts = [
        (PlatformOs::MacOs, HostToolkit::AppKit),
        (PlatformOs::Ios, HostToolkit::UiKit),
        (PlatformOs::Android, HostToolkit::AndroidCompose),
        (PlatformOs::Windows, HostToolkit::WinUiFabric),
        (PlatformOs::Linux, HostToolkit::Gtk),
    ];

    for (platform, toolkit) in native_hosts {
        // `policy = None` verifies `PresentationPolicy::ADAPTIVE` is the ambient default.
        let surface = mount_controls(platform, toolkit, None);
        let store = surface.store();

        let sw = store.find_by_test_id("ctrl-switch").expect("switch");
        assert!(store.try_row::<ToggleValue>(sw).is_some(), "{platform:?}: Switch -> ToggleValue");
        assert!(store.children(sw).is_empty(), "{platform:?}: NativeSwitch is a zero-child leaf");

        let cb = store.find_by_test_id("ctrl-checkbox").expect("checkbox");
        assert!(store.try_row::<CheckboxValue>(cb).is_some(), "{platform:?}: Checkbox -> CheckboxValue");
        assert!(store.children(cb).is_empty(), "{platform:?}: NativeCheckbox is a zero-child leaf");

        let seg = store.find_by_test_id("ctrl-segmented").expect("segmented");
        assert!(
            store.try_row::<SegmentedControlValue>(seg).is_some(),
            "{platform:?}: SegmentedControl -> SegmentedControlValue"
        );
        assert!(store.children(seg).is_empty(), "{platform:?}: NativeSegmentedControl is a zero-child leaf");

        let sel = store.find_by_test_id("ctrl-select").expect("select");
        assert!(store.try_row::<SelectValue>(sel).is_some(), "{platform:?}: Select -> SelectValue");
        assert!(store.children(sel).is_empty(), "{platform:?}: NativeSelect is a zero-child leaf");

        let sl = store.find_by_test_id("ctrl-slider").expect("slider");
        assert!(store.try_row::<SliderValue>(sl).is_some(), "{platform:?}: Slider -> SliderValue");
        assert!(store.children(sl).is_empty(), "{platform:?}: NativeSlider is a zero-child leaf");

        let st = store.find_by_test_id("ctrl-stepper").expect("stepper");
        assert!(store.try_row::<StepperValue>(st).is_some(), "{platform:?}: Stepper -> StepperValue");
        assert!(store.children(st).is_empty(), "{platform:?}: NativeStepper is a zero-child leaf");

        let btn = store.find_by_test_id("ctrl-button-label").expect("button-label");
        assert!(store.try_row::<ButtonValue>(btn).is_some(), "{platform:?}: Button(label) -> ButtonValue");
        assert!(store.children(btn).is_empty(), "{platform:?}: NativeButton is a zero-child leaf");

        // Button with rich children and no `label` falls back to styled Button cleanly.
        let rich = store.find_by_test_id("ctrl-button-rich").expect("button-rich");
        assert!(store.try_row::<ButtonValue>(rich).is_none(), "{platform:?}: rich Button stays styled");
        assert!(!store.children(rich).is_empty(), "{platform:?}: rich Button keeps children");

        let dp = store.find_by_test_id("ctrl-date").expect("date");
        assert!(store.try_row::<DatePickerValue>(dp).is_some(), "{platform:?}: DatePicker -> DatePickerValue");
        assert!(store.children(dp).is_empty(), "{platform:?}: NativeDatePicker is a zero-child leaf");

        let tp = store.find_by_test_id("ctrl-time").expect("time");
        assert!(store.try_row::<TimePickerValue>(tp).is_some(), "{platform:?}: TimePicker -> TimePickerValue");
        assert!(store.children(tp).is_empty(), "{platform:?}: NativeTimePicker is a zero-child leaf");
    }
}

#[test]
fn custom_policy_and_web_skia_emit_styled_controls() {
    let custom_cases = [
        (PlatformOs::MacOs, HostToolkit::AppKit, Some(PresentationPolicy::CUSTOM)),
        (PlatformOs::Web, HostToolkit::WebDom, None),
        (PlatformOs::MacOs, HostToolkit::Skia, None),
    ];

    for (platform, toolkit, policy) in custom_cases {
        let surface = mount_controls(platform, toolkit, policy);
        let store = surface.store();

        let sw = store.find_by_test_id("ctrl-switch").expect("switch");
        assert!(!store.children(sw).is_empty(), "{platform:?}/{toolkit:?}: styled Switch has track/thumb");

        let cb = store.find_by_test_id("ctrl-checkbox").expect("checkbox");
        assert!(store.try_row::<CheckboxValue>(cb).is_none(), "{platform:?}/{toolkit:?}: styled Checkbox");
        assert!(!store.children(cb).is_empty());

        let seg = store.find_by_test_id("ctrl-segmented").expect("segmented");
        assert!(store.try_row::<SegmentedControlValue>(seg).is_none());
        assert!(!store.children(seg).is_empty());

        let sel = store.find_by_test_id("ctrl-select").expect("select");
        assert!(store.try_row::<SelectValue>(sel).is_none());
        assert!(!store.children(sel).is_empty());

        let sl = store.find_by_test_id("ctrl-slider").expect("slider");
        assert!(store.try_row::<SliderValue>(sl).is_none());
        assert!(!store.children(sl).is_empty());

        let st = store.find_by_test_id("ctrl-stepper").expect("stepper");
        assert!(store.try_row::<StepperValue>(st).is_none());
        assert!(!store.children(st).is_empty());

        let btn = store.find_by_test_id("ctrl-button-label").expect("button");
        assert!(store.try_row::<ButtonValue>(btn).is_none());
        assert!(!store.children(btn).is_empty());

        let dp = store.find_by_test_id("ctrl-date").expect("date");
        assert!(store.try_row::<DatePickerValue>(dp).is_none());
        assert!(!store.children(dp).is_empty());

        let tp = store.find_by_test_id("ctrl-time").expect("time");
        assert!(store.try_row::<TimePickerValue>(tp).is_none());
        assert!(!store.children(tp).is_empty());
    }
}

#[test]
fn per_component_presentation_override_takes_precedence() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        TraitScope::new(
            TraitOverrides::new()
                .with::<PlatformOs>(PlatformOs::MacOs)
                .with::<HostToolkit>(HostToolkit::AppKit),
            Node::new()
                .child(
                    Switch::builder()
                        .test_id("sw-override-custom")
                        .presentation(PresentationPolicy::CUSTOM)
                        .build(),
                )
                .child(
                    Switch::builder()
                        .test_id("sw-default-native")
                        .build(),
                ),
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let store = surface.store();

    let custom_sw = store.find_by_test_id("sw-override-custom").unwrap();
    assert!(!store.children(custom_sw).is_empty(), "CUSTOM override must render styled Switch");

    let native_sw = store.find_by_test_id("sw-default-native").unwrap();
    assert!(store.children(native_sw).is_empty(), "ambient ADAPTIVE on macOS must render NativeSwitch");
    assert!(store.try_row::<ToggleValue>(native_sw).is_some());
}
