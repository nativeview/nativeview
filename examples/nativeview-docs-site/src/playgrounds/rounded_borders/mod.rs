//! The `rounded-borders` demo: notices with a border on one or two edges of a rounded card, and one
//! with an accent stripe. Three controls change the borders, the corners and the direction.

use nativeview_reactive::LocalSignal;
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{BorderCornerJoin, CornerCurve};
use nativeview_ui::{ListOption, SegmentedControl, Spinner, SpinnerSize};
use nativeview_view::{View, component, view};

use super::source::file_region;

/// The `Code` tab: the compiled `rounded_borders` region of `snippets/styling.rs`.
pub fn rounded_borders_source() -> String {
    let body = file_region("snippets/styling.rs", "rounded_borders");
    format!(
        "use nativeview_ui::prelude::{{Spinner, SpinnerSize}};\nuse nativeview_view::{{View, component, view}};\n\n{body}"
    )
}

/// One value of a [`choice`]: what it sets, its id and its label.
type Choice<T> = (T, &'static str, &'static str);

fn choice<T: Copy + PartialEq + 'static>(
    test_id: &'static str,
    label: &'static str,
    current: LocalSignal<T>,
    choices: [Choice<T>; 2],
) -> impl View {
    view! {
        SegmentedControl(
            test_id: test_id,
            accessibility_label: label,
            options: choices.map(|(_, id, label)| ListOption::new(id, label)).to_vec(),
            value: move || {
                let now = current.get();
                choices.iter().find(|(value, ..)| *value == now).map(|(_, id, _)| (*id).to_owned())
            },
            on_change: move |next: String| {
                if let Some((value, ..)) = choices.iter().find(|(_, id, _)| *id == next) {
                    current.set(*value);
                }
            },
        )
    }
}

#[component]
pub fn RoundedBordersDemo() -> impl View {
    let join = LocalSignal::new(BorderCornerJoin::FlatClip);
    let corner = LocalSignal::new(CornerCurve::Circular);
    let direction = LocalSignal::new(LayoutDirection::Ltr);

    let corners = move || TypedStyle::new().corner_curve(corner.get());
    let edges = move || corners().border_corner_join(join.get());

    view! {
        Node(
            test_id: "pg-rounded-borders-root",
            class: tw!("flex-col items-center gap-5 w-full"),
        ) {
            Node(class: tw!("grid grid-cols-1 sm:grid-cols-3 gap-2 sm:gap-3 w-full max-w-[640px]")) {
                {choice("pg-rounded-borders-join", "Border shape", join, [
                    (BorderCornerJoin::FlatClip, "flat", "Straight"),
                    (BorderCornerJoin::FollowCurve, "curve", "Curved"),
                ])}
                {choice("pg-rounded-borders-corner", "Corner shape", corner, [
                    (CornerCurve::Circular, "round", "Rounded"),
                    (CornerCurve::Continuous, "squircle", "Squircle"),
                ])}
                {choice("pg-rounded-borders-dir", "Layout direction", direction, [
                    (LayoutDirection::Ltr, "ltr", "Left to right"),
                    (LayoutDirection::Rtl, "rtl", "Right to left"),
                ])}
            }

            Node(
                test_id: "pg-rounded-borders-stage",
                class: tw!("grid grid-cols-1 sm:grid-cols-2 gap-3 w-full max-w-[640px]"),
                style: move || TypedStyle::new().direction(direction.get()),
            ) {
                Node(
                    test_id: "pg-rounded-borders-single",
                    class: tw!("flex-col gap-1 px-4 py-3 rounded-xl bg-surface border-s-4 border-s-primary min-w-0"),
                    style: edges,
                ) {
                    Text("Production deploy", class: tw!("text-sm font-semibold text-foreground"))
                    Text("Release 2.18 is live in Frankfurt", class: tw!("text-xs text-muted-foreground"))
                }

                Node(
                    test_id: "pg-rounded-borders-opposite",
                    class: tw!("flex-col gap-1 px-4 py-3 rounded-xl bg-surface border-y-4 border-primary min-w-0"),
                    style: edges,
                ) {
                    Text("Scheduled maintenance", class: tw!("text-sm font-semibold text-foreground"))
                    Text("Sign-in is paused at 03:00 UTC", class: tw!("text-xs text-muted-foreground"))
                }

                Node(
                    test_id: "pg-rounded-borders-stripe",
                    class: tw!("flex-col gap-1 ps-5 pe-4 py-3 rounded-xl bg-surface border border-border stripe-s-4 stripe-primary min-w-0"),
                    style: corners,
                ) {
                    Text("Invoice overdue", class: tw!("text-sm font-semibold text-foreground"))
                    Text("Update your card by May 4", class: tw!("text-xs text-muted-foreground"))
                }

                Node(
                    test_id: "pg-rounded-borders-spinner-card",
                    class: tw!("flex-row items-center gap-3 px-4 py-3 rounded-xl bg-surface border border-border min-w-0"),
                    style: corners,
                ) {
                    Spinner(
                        test_id: "pg-rounded-borders-spinner",
                        size: SpinnerSize::Md,
                        label: "Syncing workspace",
                    )
                    Node(class: tw!("flex-col gap-1 min-w-0 flex-1")) {
                        Text("Syncing workspace", class: tw!("text-sm font-semibold text-foreground"))
                        Text("Checking 14 files", class: tw!("text-xs text-muted-foreground"))
                    }
                }
            }
        }
    }
}
