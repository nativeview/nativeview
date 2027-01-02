//! An invitation in three steps: [`Wizard`] leads through it, [`InputMask`] takes the phone number,
//! [`EmojiPicker`] the greeting, and a [`CommandPalette`] jumps to a step by its name.

use nativeview_abi::FlexAlign;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, CommandItem, CommandPalette, EmojiPicker, InputMask,
    InputMaskHandle, MaskPattern, MaskValidationState, Wizard, WizardMode, WizardStep, WizardValidationResult, use_input_mask,
    use_theme, use_wizard,
};
use nativeview_view::{component, view, AnyView, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

const STEPS: [(&str, &str); 3] = [("phone", "Phone"), ("greeting", "Greeting"), ("review", "Review")];

/// Sends somebody an invitation: who, with which greeting, and a last look at both.
#[component]
pub fn GuidedInvitationCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let phone = use_input_mask(MaskPattern::us_phone());
    let greeting = LocalSignal::new("\u{1F44B}".to_owned());
    let sent = LocalSignal::new(false);
    let palette_open = LocalSignal::new(false);
    let wizard = use_wizard(STEPS.map(|(id, title)| WizardStep::new(id, title)).to_vec(), WizardMode::NonLinear);

    let validate = Callback::new(move |(_, step): (usize, String)| {
        // Somebody can jump to the last step, so it asks again.
        if step != "greeting" && phone.validation() != MaskValidationState::Complete {
            WizardValidationResult::Invalid("Enter all ten digits of the phone number".to_owned())
        } else {
            WizardValidationResult::Valid
        }
    });
    let render = move |(_, step): (usize, WizardStep)| step_body(&step.id, phone, greeting, sent);
    let commands = move || {
        STEPS.iter().map(|&(id, title)| CommandItem::new(id, format!("Go to {title}"))).collect::<Vec<_>>()
    };

    view! {
        DemoStage(
            test_id: "ks-guided-invitation-card",
            title: move || Some(copy("Guided Invitation", pseudo.get())),
            description: move || Some(copy(
                "Steps with validation, a masked phone number, an emoji picker, and a palette that jumps to a step.",
                pseudo.get(),
            )),
        ) {
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(8.0)) {
                Button(
                    test_id: "ks-guided-palette-open",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| palette_open.set(true),
                ) {
                    Text(move || copy("Jump to a step", pseudo.get()))
                }
            }
            Wizard(
                test_id: "ks-guided-wizard",
                steps: wizard.with(|state| state.steps().to_vec()).unwrap_or_default(),
                handle: Some(wizard),
                submit_label: move || copy("Send invitation", pseudo.get()),
                accessibility_label: "Invitation",
                on_validate: validate,
                on_complete: move |()| sent.set(true),
                render_step: render,
            )
            CommandPalette(
                test_id: "ks-guided-palette",
                open: move || palette_open.get(),
                items: commands,
                placeholder: "Go to a step",
                accessibility_label: "Steps",
                on_open_change: move |open: bool| palette_open.set(open),
                on_select: move |id: String| {
                    if let Some(index) = STEPS.iter().position(|(step, _)| *step == id) {
                        wizard.jump_to(index);
                    }
                    palette_open.set(false);
                },
            )
        }
    }
}

fn step_body(step: &str, phone: InputMaskHandle, greeting: LocalSignal<String>, sent: LocalSignal<bool>) -> AnyView {
    match step {
        "phone" => AnyView::new(view! {
            InputMask(
                test_id: "ks-guided-phone",
                pattern: MaskPattern::us_phone(),
                handle: Some(phone),
                label: "Phone number",
                helper_text: "The brackets and the hyphen fill in by themselves",
            )
        }),
        "greeting" => AnyView::new(view! {
            EmojiPicker(
                test_id: "ks-guided-greeting",
                accessibility_label: "Greeting",
                on_select: move |glyph: String| greeting.set(glyph),
            )
        }),
        _ => AnyView::new(view! {
            Text(
                move || {
                    let verb = if sent.get() { "Sent" } else { "Send" };
                    format!("{verb} {} to {}", greeting.get(), phone.formatted())
                },
                test_id: "ks-guided-review",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .line_height_ratio(theme.typography.body.line_height)
                        .color(theme.text.primary)
                },
            )
        }),
    }
}
