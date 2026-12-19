//! Domain state, jar/chore models, currency formatting, and celebration actions for the
//! Kitchen Sink Pocket Money showcase.

use nativeview_abi::ColorRgba;
use nativeview_lottie::LottieAsset;
use nativeview_reactive::LocalSignal;
use nativeview_ui::{ToastController, ToastOptions, ToastSurface, ToastVariant};

use crate::sections::effects::{
    bouncing_orbit_asset, coin_star_burst_asset, trim_checkmark_morph_asset,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum JarEmblem {
    StarCoin,
    Orbit,
    Checkmark,
}

impl JarEmblem {
    pub(super) fn asset(self) -> LottieAsset {
        match self {
            Self::StarCoin => coin_star_burst_asset(),
            Self::Orbit => bouncing_orbit_asset(),
            Self::Checkmark => trim_checkmark_morph_asset(),
        }
    }

    pub(super) const fn poster_frame(self) -> f32 {
        match self {
            Self::StarCoin => 30.0,
            Self::Orbit => 0.0,
            Self::Checkmark => 58.0,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct JarMeta {
    pub id: u8,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub hero_tag: &'static str,
    pub lottie_test_id: &'static str,
    pub goal_pence: u32,
    pub weekly_target_pence: u32,
    pub initial_saved_pence: u32,
    pub accent: ColorRgba,
    pub accent_deep: ColorRgba,
    pub emblem: JarEmblem,
}

pub(super) const JARS: [JarMeta; 4] = [
    JarMeta {
        id: 0,
        name: "Space Bike",
        subtitle: "20-inch cosmic cruiser",
        hero_tag: "pm-hero-space-bike",
        lottie_test_id: "pm-jar-lottie-0",
        goal_pence: 5000,
        weekly_target_pence: 500,
        initial_saved_pence: 1800,
        accent: ColorRgba::rgb(79, 70, 229),
        accent_deep: ColorRgba::rgb(49, 46, 129),
        emblem: JarEmblem::StarCoin,
    },
    JarMeta {
        id: 1,
        name: "Lego Castle",
        subtitle: "Dragon keep collector set",
        hero_tag: "pm-hero-lego-castle",
        lottie_test_id: "pm-jar-lottie-1",
        goal_pence: 3500,
        weekly_target_pence: 400,
        initial_saved_pence: 950,
        accent: ColorRgba::rgb(13, 148, 136),
        accent_deep: ColorRgba::rgb(17, 94, 89),
        emblem: JarEmblem::Orbit,
    },
    JarMeta {
        id: 2,
        name: "Art Kit",
        subtitle: "Watercolors & sketchbook",
        hero_tag: "pm-hero-art-kit",
        lottie_test_id: "pm-jar-lottie-2",
        goal_pence: 2000,
        weekly_target_pence: 300,
        initial_saved_pence: 300,
        accent: ColorRgba::rgb(219, 39, 119),
        accent_deep: ColorRgba::rgb(131, 24, 67),
        emblem: JarEmblem::Checkmark,
    },
    JarMeta {
        id: 3,
        name: "Rainy Day",
        subtitle: "Surprise treats & books",
        hero_tag: "pm-hero-rainy-day",
        lottie_test_id: "pm-jar-lottie-3",
        goal_pence: 2500,
        weekly_target_pence: 250,
        initial_saved_pence: 200,
        accent: ColorRgba::rgb(217, 119, 6),
        accent_deep: ColorRgba::rgb(120, 53, 15),
        emblem: JarEmblem::StarCoin,
    },
];

#[derive(Clone, Copy)]
pub(super) struct ChoreMeta {
    pub id: usize,
    pub title: &'static str,
    pub detail: &'static str,
    pub reward_pence: u32,
}

pub(super) const CHORES: [ChoreMeta; 3] = [
    ChoreMeta {
        id: 0,
        title: "Tidy bedroom",
        detail: "Make bed & put toys away",
        reward_pence: 250,
    },
    ChoreMeta {
        id: 1,
        title: "Walk the dog",
        detail: "15-minute park loop",
        reward_pence: 300,
    },
    ChoreMeta {
        id: 2,
        title: "Practice piano",
        detail: "Play two songs cleanly",
        reward_pence: 200,
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CelebrationPreset {
    Confetti,
    Coins,
}

/// Shared reactive state handle for the Pocket Money experience.
#[derive(Clone, Copy)]
pub(super) struct PocketMoneyStore {
    pub balance_pence: LocalSignal<u32>,
    pub jar_saved_pence: LocalSignal<[u32; 4]>,
    pub active_jar: LocalSignal<usize>,
    pub flipped_mask: LocalSignal<u8>,
    pub chores_done: LocalSignal<[bool; 3]>,
    pub sheet_open: LocalSignal<bool>,
    pub dial_amount_gbp: LocalSignal<f64>,
    pub dial_jar: LocalSignal<usize>,
    pub confetti_preset: LocalSignal<CelebrationPreset>,
    pub confetti_seq: LocalSignal<u32>,
    pub check_play_seq: LocalSignal<u32>,
    pub chores_highlighted: LocalSignal<bool>,
    pub local_reduced_motion: LocalSignal<bool>,
    pub allowance_claims: LocalSignal<u32>,
    pub last_activity: LocalSignal<String>,
}

impl PocketMoneyStore {
    pub(super) fn new() -> Self {
        let initial_jars = [
            JARS[0].initial_saved_pence,
            JARS[1].initial_saved_pence,
            JARS[2].initial_saved_pence,
            JARS[3].initial_saved_pence,
        ];
        let total: u32 = initial_jars.iter().copied().sum();
        Self {
            balance_pence: LocalSignal::new(total),
            jar_saved_pence: LocalSignal::new(initial_jars),
            active_jar: LocalSignal::new(0),
            flipped_mask: LocalSignal::new(0),
            chores_done: LocalSignal::new([false; 3]),
            sheet_open: LocalSignal::new(false),
            dial_amount_gbp: LocalSignal::new(5.0),
            dial_jar: LocalSignal::new(0),
            confetti_preset: LocalSignal::new(CelebrationPreset::Confetti),
            confetti_seq: LocalSignal::new(0),
            check_play_seq: LocalSignal::new(0),
            chores_highlighted: LocalSignal::new(false),
            local_reduced_motion: LocalSignal::new(false),
            allowance_claims: LocalSignal::new(0),
            last_activity: LocalSignal::new("Ready to save!".to_owned()),
        }
    }

    pub(super) fn jar_meta(idx: usize) -> &'static JarMeta {
        JARS.get(idx).unwrap_or(&JARS[0])
    }

    pub(super) fn is_flipped(self, idx: usize) -> bool {
        (self.flipped_mask.get() & (1u8 << (idx & 7))) != 0
    }

    pub(super) fn toggle_flip(self, idx: usize) {
        let bit = 1u8 << (idx & 7);
        self.flipped_mask.with_mut(|m| *m ^= bit);
    }

    pub(super) fn saved_for(self, idx: usize) -> u32 {
        self.jar_saved_pence
            .with(|arr| arr.get(idx).copied().unwrap_or(0))
    }

    pub(super) fn progress_pct(self, idx: usize) -> f32 {
        let meta = Self::jar_meta(idx);
        let saved = self.saved_for(idx) as f32;
        let goal = meta.goal_pence.max(1) as f32;
        ((saved / goal) * 100.0).clamp(0.0, 100.0)
    }

    pub(super) fn trigger_particles(self, preset: CelebrationPreset) {
        self.confetti_preset.set(preset);
        self.confetti_seq.with_mut(|s| *s = s.wrapping_add(1).max(1));
    }

    pub(super) fn replay_checkmark(self) {
        self.check_play_seq
            .with_mut(|s| *s = s.wrapping_add(1).max(1));
    }

    pub(super) fn deposit_to_jar(
        self,
        jar_idx: usize,
        pence: u32,
        reason: Option<&str>,
        toast: &ToastController,
    ) {
        if pence == 0 {
            return;
        }
        let idx = jar_idx.min(JARS.len() - 1);
        let meta = Self::jar_meta(idx);
        let mut crossed_goal = false;
        self.jar_saved_pence.with_mut(|arr| {
            let prev = arr[idx];
            let next = prev.saturating_add(pence);
            arr[idx] = next;
            if prev < meta.goal_pence && next >= meta.goal_pence {
                crossed_goal = true;
            }
        });
        self.balance_pence
            .with_mut(|total| *total = total.saturating_add(pence));

        let amount_text = format_gbp(pence);
        let title = if crossed_goal {
            format!("Goal reached! {} complete", meta.name)
        } else {
            format!("+{amount_text} saved to {}!", meta.name)
        };
        let description = match reason {
            Some(why) => format!("{why} · Balance now {}", format_gbp(self.balance_pence.peek())),
            None => format!("Total balance {}", format_gbp(self.balance_pence.peek())),
        };
        self.last_activity.set(title.clone());
        self.replay_checkmark();
        self.trigger_particles(if crossed_goal {
            CelebrationPreset::Confetti
        } else {
            CelebrationPreset::Coins
        });
        toast.push(
            ToastOptions::new(title)
                .with_description(description)
                .with_variant(ToastVariant::Success)
                .with_surface(ToastSurface::Auto),
        );
    }

    pub(super) fn toggle_chore(self, chore_idx: usize, toast: &ToastController) {
        let Some(chore) = CHORES.get(chore_idx) else {
            return;
        };
        let already_done = self
            .chores_done
            .with(|arr| arr.get(chore_idx).copied().unwrap_or(false));
        if already_done {
            return;
        }
        self.chores_done.with_mut(|arr| {
            if let Some(slot) = arr.get_mut(chore_idx) {
                *slot = true;
            }
        });
        let target_jar = self.active_jar.peek();
        self.deposit_to_jar(
            target_jar,
            chore.reward_pence,
            Some(chore.title),
            toast,
        );
    }

    pub(super) fn reset_chores(self) {
        self.chores_done.set([false; 3]);
        self.last_activity.set("Chores reset for a new week".to_owned());
    }

    pub(super) fn celebrate(self, toast: &ToastController) {
        let total = format_gbp(self.balance_pence.peek());
        self.replay_checkmark();
        self.trigger_particles(CelebrationPreset::Confetti);
        self.last_activity.set(format!("Celebrating {total} saved!"));
        toast.push(
            ToastOptions::new("Pocket Money Party!")
                .with_description(format!("Awesome saving — {total} across 4 jars."))
                .with_variant(ToastVariant::Success)
                .with_surface(ToastSurface::Glass),
        );
    }
}

/// Formats whole pounds with comma grouping (e.g. `3250` -> `"32"`, `102500` -> `"1,025"`).
pub(super) fn format_pounds_whole(pence: u32) -> String {
    let pounds = pence / 100;
    let digits = pounds.to_string();
    let mut out = String::with_capacity(digits.len() + 2);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Formats the fractional pence suffix (e.g. `3250` -> `".50"`).
pub(super) fn format_pence_sup(pence: u32) -> String {
    format!(".{:02}", pence % 100)
}

/// Formats a complete GBP string (e.g. `3250` -> `"£32.50"`).
pub(super) fn format_gbp(pence: u32) -> String {
    format!("£{}{}", format_pounds_whole(pence), format_pence_sup(pence))
}
