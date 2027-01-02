//! How far the notes of a margin in a pane of its own have moved up: with the text, or by hand. All in logical pixels.

use nativeview_style::TypedStyle;

/// The margin that rests at the top of the surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rest {
    /// How far the text is scrolled when it comes to rest.
    pub from: f32,
    /// What of it has left the surface at the top then.
    pub above: f32,
    /// How high the part is in which the notes scroll: down to the end of the surface, or of the text if that comes first.
    pub height: f32,
    /// How high the text beside it is.
    pub text: f32,
}

impl Rest {
    /// The notes scroll in it, so it may cut them.
    #[must_use]
    pub fn viewport(self, style: TypedStyle) -> TypedStyle {
        style.height_px(self.height)
    }
}

/// What moves the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Follow {
    /// They move with the text. The pane itself is not scrolled.
    #[default]
    Text,
    /// Somebody has come to the pane. It is scrolled itself, and the text does not move it.
    Hand,
}

/// How the notes move with the text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// How much lower the pane begins than the surface of the text. The notes stand lower in it by this much.
    pub lead: f32,
    /// How far the text can be scrolled.
    pub length: f32,
    /// How far up the notes go at most, to rest there.
    pub limit: f32,
}

impl Track {
    /// How far up the notes are once the text is scrolled by `text`.
    #[must_use]
    pub fn shift(self, text: f32) -> f32 {
        (text.clamp(0.0, self.length) + self.lead).min(self.limit)
    }

    /// From the top of the text, how far it has to be scrolled until the notes move no further. Never empty.
    #[must_use]
    pub fn range(self) -> f32 {
        (self.limit - self.lead).min(self.length).max(1.0)
    }
}

/// Everything that says where the notes are seen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    /// How far the text is scrolled.
    pub text: f32,
    /// How far the margin itself is scrolled.
    pub own: f32,
    /// How it moves in a pane of its own, `None` while it stands in the text.
    pub track: Option<Track>,
    /// Who moves it in that pane.
    pub follow: Follow,
    /// How it rests while it stands in the text.
    pub rest: Option<Rest>,
}

impl Seen {
    /// How far up the notes are, from where they are while the text is at its top.
    #[must_use]
    pub fn shift(self) -> f32 {
        match self.track {
            Some(track) => match self.follow {
                Follow::Text => track.shift(self.text) + self.own - track.lead,
                Follow::Hand => self.own - track.lead,
            },
            None => match self.rest.filter(|rest| self.text > rest.from) {
                Some(rest) => rest.from + self.own,
                None => self.text,
            },
        }
    }

    /// Whether somebody has scrolled the margin to another place than the text alone would bring it to.
    #[must_use]
    pub fn is_moved_by_hand(self) -> bool {
        match self.track {
            Some(track) => (self.shift() + track.lead - track.shift(self.text)).abs() > 0.5,
            None => self.rest.is_some_and(|rest| self.text > rest.from) && self.own > 0.5,
        }
    }

    /// The same view of the notes in a pane with this `track`: who moves them then, and how far the pane is scrolled itself.
    #[must_use]
    pub fn in_pane(self, track: Track) -> (Follow, f32) {
        let shift = self.shift() + track.lead;
        if (shift - track.shift(self.text)).abs() > 0.5 { (Follow::Hand, shift.max(0.0)) } else { (Follow::Text, 0.0) }
    }

    /// The same view of the notes beside the text, where they rest like this: how far the margin is scrolled itself.
    #[must_use]
    pub fn in_text(self, rest: Option<Rest>) -> f32 {
        rest.filter(|rest| self.text > rest.from).map_or(0.0, |rest| (self.shift() - rest.from).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: Rest = Rest { from: 184.0, above: 184.0, height: 600.0, text: 4_000.0 };

    fn track(limit: f32) -> Track {
        Track { lead: 0.0, length: 3_000.0, limit }
    }

    fn beside(text: f32, own: f32, rest: Option<Rest>) -> Seen {
        Seen { text, own, track: None, follow: Follow::Text, rest }
    }

    fn pane(text: f32, own: f32, follow: Follow, track: Track) -> Seen {
        Seen { text, own, track: Some(track), follow, rest: None }
    }

    #[test]
    fn the_notes_move_with_the_text_and_rest_when_the_first_one_is_at_the_top() {
        let shift = |text| track(184.0).shift(text);
        assert_eq!([0.0, 100.0, 184.0, 900.0, -20.0].map(shift), [0.0, 100.0, 184.0, 184.0, 0.0]);
        assert_eq!(track(184.0).range(), 184.0);
        let free = track(f32::INFINITY);
        assert_eq!([0.0, 900.0, 3_200.0].map(|text| free.shift(text)), [0.0, 900.0, 3_000.0], "no further than the text");
        assert_eq!(free.range(), 3_000.0);
    }

    #[test]
    fn a_pane_that_begins_lower_than_the_text_hides_what_is_above_it() {
        let low = Track { lead: 50.0, ..track(f32::INFINITY) };
        assert_eq!((low.shift(0.0), low.shift(100.0)), (50.0, 150.0));
        assert_eq!(pane(100.0, 0.0, Follow::Text, low).shift(), 100.0, "the same as beside the text");
        let resting = Track { limit: 30.0, ..low };
        assert_eq!((resting.shift(0.0), resting.range()), (30.0, 1.0), "it rests from the beginning");
        let short = Track { length: 0.0, ..low };
        assert_eq!((short.shift(0.0), short.range()), (50.0, 1.0), "nothing to scroll");
    }

    #[test]
    fn a_margin_that_changes_its_place_shows_the_same() {
        // (the text, the margin itself, how it rests beside the text)
        for (text, own, rest) in [(0.0, 0.0, None), (900.0, 0.0, None), (100.0, 0.0, Some(REST)), (900.0, 0.0, Some(REST)), (900.0, 250.0, Some(REST))] {
            let seen = beside(text, own, rest);
            let track = track(if rest.is_some() { REST.from } else { f32::INFINITY });
            let (follow, own_there) = seen.in_pane(track);
            let there = pane(text, own_there, follow, track);
            assert_eq!(there.shift(), seen.shift(), "{seen:?}");
            assert_eq!(follow == Follow::Hand, seen.is_moved_by_hand(), "only then is it held");
            assert_eq!(there.in_text(rest), own, "and back again");
        }
    }

    #[test]
    fn beside_the_text_a_margin_cannot_be_higher_than_it_rests() {
        let held = pane(900.0, 20.0, Follow::Hand, track(184.0));
        assert_eq!(held.in_text(Some(REST)), 0.0);
        assert_eq!(held.in_text(None), 0.0);
    }

    #[test]
    fn coming_to_the_pane_moves_nothing_and_scrolling_it_does() {
        for text in [0.0, 50.0, 184.0, 2_900.0] {
            let track = track(184.0);
            let held = pane(text, track.shift(text), Follow::Hand, track);
            assert_eq!(held.shift(), pane(text, 0.0, Follow::Text, track).shift());
            assert!(!held.is_moved_by_hand());
            assert!(Seen { own: held.own + 40.0, ..held }.is_moved_by_hand());
        }
    }
}
