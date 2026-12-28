//! What the hosts were told to show besides their build.

use std::collections::HashMap;

use nativeview_engine::HotPatchMsg;

/// Keeps up with the messages that all hosts get.
#[derive(Debug, Default)]
pub(super) struct Shown {
    /// The saved edits, for native hosts and for pages that connect later. Both run the same build,
    /// except when only one of the two could be built.
    native: Option<HotPatchMsg>,
    web: Option<HotPatchMsg>,
    /// The generations of edits since the last build, and whether each was only tried out.
    sent: HashMap<u64, bool>,
    /// The last generation that had to be built.
    refused: u64,
}

/// What follows from the answer of a host.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// It is an acknowledgement like any other.
    Ack,
    /// The edits need a build, which nobody has asked for yet.
    Build,
    /// It is about something that somebody only tries out, or the build is on its way.
    Nothing,
}

impl Shown {
    /// `msg` goes to all hosts, or with `skip_web` to all but the pages.
    pub(super) fn note(&mut self, msg: &HotPatchMsg, skip_web: bool) {
        let edits = match msg {
            HotPatchMsg::SourceEdits { generation, .. } => {
                self.sent.insert(*generation, false);
                Some(msg.clone())
            }
            // A new build has every edit in it.
            HotPatchMsg::DylibReload { .. } => {
                self.sent.clear();
                None
            }
            _ => return,
        };
        self.native.clone_from(&edits);
        if !skip_web {
            self.web = edits;
        }
    }

    /// `msg` shows something that is not saved, or what is saved again after it.
    pub(super) fn note_preview(&mut self, msg: &HotPatchMsg) {
        if let Some(generation) = msg.generation_to_acknowledge() {
            self.sent.insert(generation, true);
        }
    }

    /// What a host has to be told that connects now.
    pub(super) fn for_new_host(&self, is_web: bool) -> Option<&HotPatchMsg> {
        if is_web {
            self.web.as_ref()
        } else {
            self.native.as_ref()
        }
    }

    /// A host says whether it could carry out `generation`.
    pub(super) fn answer(&mut self, generation: u64, ok: bool) -> Answer {
        match self.sent.get(&generation) {
            Some(true) => Answer::Nothing,
            Some(false) if !ok && generation > self.refused => {
                self.refused = generation;
                Answer::Build
            }
            Some(false) if !ok => Answer::Nothing,
            _ => Answer::Ack,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edits(generation: u64) -> HotPatchMsg {
        HotPatchMsg::SourceEdits {
            generation,
            edits: vec![1],
        }
    }

    fn build(generation: u64) -> HotPatchMsg {
        HotPatchMsg::DylibReload {
            generation,
            base_generation: generation.saturating_sub(1),
            dylib_path: String::new(),
            build_ms: 1,
            place_remap: Vec::new(),
        }
    }

    #[test]
    fn a_new_host_gets_what_is_saved() {
        let mut shown = Shown::default();
        assert_eq!(shown.for_new_host(false), None);
        shown.note(&edits(1), false);
        shown.note(&edits(2), false);
        shown.note_preview(&edits(3));
        for is_web in [false, true] {
            assert_eq!(
                shown.for_new_host(is_web),
                Some(&edits(2)),
                "and not what is tried out"
            );
        }
        // The page could not be built, so it still runs the build that the edits are for.
        shown.note(&build(4), true);
        assert_eq!(
            (shown.for_new_host(false), shown.for_new_host(true)),
            (None, Some(&edits(2)))
        );
        shown.note(&build(5), false);
        assert_eq!(shown.for_new_host(true), None);
    }

    #[test]
    fn edits_that_are_refused_are_built_once() {
        let mut shown = Shown::default();
        shown.note(&edits(1), false);
        shown.note(&edits(2), false);
        assert_eq!(shown.answer(1, true), Answer::Ack);
        // Two hosts, and the answers may come late and in any order.
        assert_eq!(shown.answer(2, false), Answer::Build);
        assert_eq!(shown.answer(2, false), Answer::Nothing);
        assert_eq!(shown.answer(1, false), Answer::Nothing);
        // The next save may need one again, also when the last one failed.
        shown.note(&edits(3), false);
        assert_eq!(shown.answer(3, false), Answer::Build);
        shown.note(&build(4), false);
        assert_eq!(
            shown.answer(4, false),
            Answer::Ack,
            "a build that fails to load is an error"
        );
        assert_eq!(shown.answer(3, false), Answer::Ack, "that build is gone");
    }

    #[test]
    fn what_is_tried_out_is_not_built() {
        let mut shown = Shown::default();
        shown.note(&edits(1), false);
        shown.note_preview(&edits(2));
        assert_eq!(shown.answer(2, false), Answer::Nothing);
        assert_eq!(
            shown.answer(1, false),
            Answer::Build,
            "the saved ones still are"
        );
        // Nor does it say that what was saved before is on screen.
        assert_eq!(shown.answer(2, true), Answer::Nothing);
    }
}
