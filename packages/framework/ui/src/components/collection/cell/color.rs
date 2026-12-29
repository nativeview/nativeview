//! The colours of options and of faces.

use nativeview_abi::{ColorRgba, xxh64};
use nativeview_collection_view::prelude::{ChoiceOption, FieldType, Tint};
use nativeview_query::EntityValue;

use super::text::{id_of, option};
use crate::theme::{Accent, Theme, Tone};

/// Angles on the colour wheel in an order in which neighbours are easy to tell apart.
const HUES: [u16; 10] = [255, 75, 155, 20, 300, 200, 45, 230, 335, 125];
/// Colours closer to each other than this look the same.
const ALIKE: u16 = 20;
const CHROMA: f32 = 0.17;

/// The hue of an option or of a record, or none if it is grey.
pub(super) fn tint(kind: &FieldType, id: &EntityValue) -> Option<f32> {
    let id = id_of(id);
    let FieldType::Choice { options, .. } = kind else {
        return Some(f32::from(HUES[xxh64(id.as_bytes(), 0) as usize % HUES.len()]));
    };
    let (at, option) = option(options, id)?;
    match option.tint {
        Tint::Auto => Some(f32::from(HUES[free_hue(options, at)])),
        Tint::Gray => None,
        Tint::Hue(hue) => Some(f32::from(hue)),
    }
}

/// Which of the [`HUES`] an option gets that has no colour of its own: the one of its place, or the next one that no
/// other option has. Options that are added at the end leave the others as they are.
fn free_hue(options: &[ChoiceOption], at: usize) -> usize {
    let own = options.iter().filter_map(|option| match option.tint {
        Tint::Hue(hue) => Some(hue),
        Tint::Auto | Tint::Gray => None,
    });
    let mut taken = 0_u16;
    for own in own {
        for (hue, bit) in HUES.iter().zip(0..) {
            taken |= u16::from(distance(*hue, own) < ALIKE) << bit;
        }
    }
    let mut found = at % HUES.len();
    for (at, option) in options[..=at].iter().enumerate() {
        if option.tint == Tint::Auto {
            // Once all are taken, they start over.
            if taken.count_ones() as usize == HUES.len() {
                taken = 0;
            }
            found = (at..).map(|at| at % HUES.len()).find(|hue| (taken >> hue) & 1 == 0).unwrap_or(found);
            taken |= 1 << found;
        }
    }
    found
}

fn distance(a: u16, b: u16) -> u16 {
    let apart = (a % 360).abs_diff(b % 360);
    apart.min(360 - apart)
}

/// The colour of a hue, or grey. It stands out from every surface of the theme.
pub(super) fn color(theme: &Theme, hue: Option<f32>) -> ColorRgba {
    let accent = hue.map_or(Accent::new(286.0, 0.014, 0.53), |hue| Accent::new(hue, CHROMA, 0.53));
    Tone::focus(theme.polarity, accent)
}

/// The same colour as a background for text.
pub(super) fn wash(theme: &Theme, color: ColorRgba) -> ColorRgba {
    color.with_alpha(if theme.is_dark() { 61 } else { 41 })
}

#[cfg(test)]
mod tests {
    use nativeview_abi::wcag_contrast_ratio;

    use super::*;

    fn over(front: ColorRgba, back: ColorRgba) -> ColorRgba {
        let share = f32::from(front.a) / 255.0;
        let mix = |front: u8, back: u8| (f32::from(front) * share + f32::from(back) * (1.0 - share)).round() as u8;
        ColorRgba::rgb(mix(front.r, back.r), mix(front.g, back.g), mix(front.b, back.b))
    }

    /// The hues of options with these colours.
    fn hues(tints: &[Tint]) -> Vec<Option<f32>> {
        let kind = FieldType::choice(tints.iter().enumerate().map(|(at, tint)| ChoiceOption::new(at.to_string()).tinted(*tint)));
        (0..tints.len()).map(|at| tint(&kind, &EntityValue::Text(at.to_string()))).collect()
    }

    #[test]
    fn every_colour_can_be_read_in_every_theme() {
        for theme in [Theme::LIGHT, Theme::DARK, Theme::HIGH_CONTRAST_LIGHT, Theme::HIGH_CONTRAST_DARK] {
            for hue in (0..360_u16).step_by(5).map(|hue| Some(f32::from(hue))).chain([None]) {
                let color = color(&theme, hue);
                for surface in [theme.surface.base, theme.surface.overlay] {
                    let dot = wcag_contrast_ratio(color, surface);
                    let text = wcag_contrast_ratio(theme.text.primary, over(wash(&theme, color), surface));
                    assert!(dot >= 3.0 && text >= 7.0, "{hue:?} in {:?}: dot {dot}, text {text}", theme.polarity);
                }
            }
        }
    }

    #[test]
    fn options_next_to_each_other_differ_clearly() {
        for (at, hue) in HUES.iter().enumerate() {
            assert!(distance(*hue, HUES[(at + 1) % HUES.len()]) >= 60, "{hue}");
        }
    }

    #[test]
    fn options_of_a_field_have_different_colours_while_there_are_enough() {
        let auto = hues(&[Tint::Auto; 23]);
        for (at, hue) in auto.iter().enumerate() {
            let round = at / HUES.len() * HUES.len();
            assert!(!auto[round..at].contains(hue), "{at}");
        }

        // A colour that somebody chose is not given to another option, wherever it stands.
        for own in (0..720).step_by(7) {
            for at in 0..6 {
                let mut tints = [Tint::Auto; 6];
                tints[at] = Tint::Hue(own);
                let hues = hues(&tints);
                assert_eq!(hues[at], Some(f32::from(own)));
                for (other, hue) in hues.iter().enumerate().filter(|(other, _)| *other != at) {
                    assert!(distance(hue.unwrap() as u16, own) >= ALIKE, "{own} at {at} and {hue:?} at {other}");
                    assert!(!hues[..other].contains(hue));
                }
            }
        }
        let all_taken: Vec<_> = HUES.iter().map(|hue| Tint::Hue(*hue)).chain([Tint::Auto, Tint::Auto]).collect();
        let hues = hues(&all_taken);
        assert_ne!(hues[10], hues[11]);
    }

    #[test]
    fn options_keep_their_colour_when_others_are_added_or_renamed() {
        let tints = [Tint::Auto, Tint::Gray, Tint::Auto, Tint::Hue(75), Tint::Auto, Tint::Auto, Tint::Hue(310), Tint::Auto];
        let mut more = tints.to_vec();
        more.extend([Tint::Auto; 20]);
        for len in 1..more.len() {
            // Nobody else is asked to change, except for the one whose colour was chosen for a new option.
            if !matches!(more[len], Tint::Hue(_)) {
                assert_eq!(hues(&more[..len]), hues(&more[..=len])[..len], "{len}");
            }
        }
        let named = |name: &str| FieldType::choice([ChoiceOption::new("a").named(name)]);
        let id = EntityValue::Text("a".to_owned());
        assert_eq!(tint(&named("A"), &id), tint(&named("Other"), &id));
        assert_eq!(tint(&named("A"), &EntityValue::Text("gone".to_owned())), None);
    }

    #[test]
    fn a_record_keeps_its_colour() {
        let person = |id: &str| tint(&FieldType::reference("people"), &EntityValue::Ref(id.into()));
        assert_eq!(person("ann"), person("ann"));
        assert_ne!(person("ann"), person("bob"));
    }
}
