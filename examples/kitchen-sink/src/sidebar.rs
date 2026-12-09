//! Sidebar navigation item for `KitchenSinkShell`.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::Callback;
use nativeview_style::{cn, tw};
use nativeview_tables::tables::{AriaCurrent, AriaRole, Interaction};
use nativeview_ui::{Badge, BadgeVariant};
use nativeview_view::{component, table_fn, view, AriaProps, Prop, TypedEventModifier, View};

use crate::i18n_copy::copy;
use crate::sections;
use crate::state::GallerySection;

#[component]
pub(crate) fn SidebarNavItem(
    section: GallerySection,
    active: Prop<bool>,
    pseudo: Prop<bool>,
    #[prop(into)] on_select: Callback<()>,
) -> impl View {
    let active = active.into_copy();
    let pseudo = pseudo.into_copy();
    let nav_id = format!("ks-nav-{}", section.id());

    let tv_hint = sections::tv_data_attrs_reactive(move || {
        let next_right = if active.get() {
            match section {
                GallerySection::Overview => Some("ks-counter-inc"),
                GallerySection::Overlays => Some("ks-open-dialog"),
                _ => None,
            }
        } else {
            None
        };
        next_right
            .map(|id| vec![("data-nv-next-right", id.to_owned())])
            .unwrap_or_default()
    });

    view! {
        Node(
            debug_id: nav_id.clone(),
            test_id: nav_id,
            with: table_fn(|tx, node| {
                tx.edit::<Interaction>(node)
                    .focusable(true)
                    .tab_index(Some(0));
            }),
            aria: AriaProps::new()
                .role(AriaRole::Button)
                .current(move || active.get().then_some(AriaCurrent::Page)),
            with: tv_hint,
            class: move || {
                cn((
                    tw!("group w-full flex-row items-center justify-between gap-1.5 px-2.5 py-[9px] rounded-lg cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 transition-colors duration-150"),
                    if active.get() {
                        tw!("bg-primary")
                    } else {
                        tw!("bg-transparent hover:bg-subtle")
                    },
                ))
            },
            on_press: move |_| on_select.call(()),
            with: TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |ev| {
                    if matches!(ev.event().key(), "Enter" | " " | "Space") {
                        on_select.call(());
                    }
                }),
            },
        ) {
            Text(
                move || copy(section.label(), pseudo.get()),
                class: move || {
                    cn((
                        tw!("text-sm font-semibold text-left shrink min-w-0"),
                        if active.get() {
                            tw!("text-primary-foreground")
                        } else {
                            tw!("text-foreground")
                        },
                    ))
                },
            )
            Badge(
                label: section.badge_count(),
                variant: move || {
                    if active.get() {
                        BadgeVariant::Neutral
                    } else {
                        BadgeVariant::Accent
                    }
                },
            )
        }
    }
}
