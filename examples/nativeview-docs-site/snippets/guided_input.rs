//! Compiled source for the sections on masks, emoji, steps, and commands of `docs/content/guides/ui-components.mdx`.
#![allow(dead_code)]

// region: input_mask
use nativeview_reactive::LocalSignal;
use nativeview_ui::prelude::*;
use nativeview_ui::{MaskPattern, WizardStep, WizardValidationResult};
use nativeview_view::{AnyView, Text, View, component, view};

#[component]
pub fn PhoneField(digits: LocalSignal<String>) -> impl View {
    view! {
        InputMask(
            pattern: MaskPattern::us_phone(),
            raw_value: digits,
            on_raw_change: move |next: String| digits.set(next),
            label: "Phone number",
            test_id: "phone",
        )
    }
}
// endregion: input_mask

// region: emoji_picker
#[component]
pub fn ReactionPicker(reaction: LocalSignal<Option<String>>) -> impl View {
    view! {
        EmojiPicker(
            on_select: move |glyph: String| reaction.set(Some(glyph)),
            initial_recents: vec!["\u{1F44D}".to_owned(), "\u{1F389}".to_owned()],
            accessibility_label: "React to this message",
            test_id: "reaction",
        )
    }
}
// endregion: emoji_picker

// region: wizard
#[component]
pub fn NewProject(name: LocalSignal<String>, done: LocalSignal<bool>) -> impl View {
    view! {
        Wizard(
            steps: vec![
                WizardStep::new("name", "Name"),
                WizardStep::new("team", "Team").with_optional(true),
                WizardStep::new("review", "Review"),
            ],
            on_validate: move |(_, step): (usize, String)| {
                if step == "name" && name.with(|name| name.trim().is_empty()) {
                    WizardValidationResult::Invalid("Give the project a name".to_owned())
                } else {
                    WizardValidationResult::Valid
                }
            },
            render_step: move |(_, step): (usize, WizardStep)| match step.id.as_str() {
                "name" => AnyView::new(view! {
                    Input(
                        label: "Project name",
                        value: move || name.get(),
                        on_change: move |next: String| name.set(next),
                        test_id: "project-name",
                    )
                }),
                "team" => AnyView::new(Text("Invite people now or later.")),
                _ => AnyView::new(Text(move || format!("Create {}", name.get()))),
            },
            on_complete: move |()| done.set(true),
            submit_label: "Create project",
            test_id: "new-project",
        )
    }
}
// endregion: wizard

// region: command_palette
#[component]
pub fn Commands(open: LocalSignal<bool>, last: LocalSignal<String>) -> impl View {
    let items = vec![
        CommandItem::new("new", "New document").with_shortcut("\u{2318}N"),
        CommandItem::new("share", "Share").with_keywords(["invite", "link"]),
        CommandItem::new("delete", "Delete").with_category("Danger"),
    ];
    view! {
        CommandPalette(
            open: move || open.get(),
            items: items,
            on_open_change: move |next: bool| open.set(next),
            on_select: move |id: String| {
                last.set(id);
                open.set(false);
            },
            test_id: "commands",
        )
    }
}
// endregion: command_palette
