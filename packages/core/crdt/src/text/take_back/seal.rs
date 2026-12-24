//! What leaves its author, and what a room believes of it: text nobody else has seen.

use crate::ranges::IdSet;
use crate::text::op::{TextFill, push_span};
use crate::text::order::{RunBody, RunState, key};
use crate::text::{IdSpan, TextOp, TextSeq};

impl TextSeq {
    /// The own operation `op`, which has not been sent yet, as it leaves its author, or `None` when
    /// it goes as it is. Characters that are deleted by now keep their text here: they travel as
    /// [`super::TextBody::Withheld`], also in every later delta.
    #[doc(hidden)]
    pub fn seal(&mut self, op: &TextOp) -> Option<Vec<TextOp>> {
        match op {
            TextOp::Insert { .. } => {
                let ids = op.op_ids();
                self.withhold(ids).then(|| self.full_inserts(ids))
            }
            TextOp::TakeBack {
                op: id,
                taken,
                targets,
                chars,
                fill,
            } => {
                let mut hidden = false;
                for part in fill {
                    hidden |= self.withhold(part.span);
                }
                if !hidden {
                    return None;
                }
                let mut left = Vec::new();
                for part in fill {
                    self.for_each_piece(part.span, |piece| {
                        if piece.state.body == RunBody::Text {
                            push_span(&mut left, piece.span);
                        }
                    });
                }
                if let Some(entry) = self.taken_back.get_mut(&key(*id)) {
                    entry.filled.clone_from(&left);
                }
                let fill = left.into_iter().map(|span| TextFill {
                    text: self.text_of(&[span]),
                    span,
                });
                Some(vec![TextOp::TakeBack {
                    op: *id,
                    taken: *taken,
                    targets: targets.clone(),
                    chars: chars.clone(),
                    fill: fill.collect(),
                }])
            }
            _ => None,
        }
    }

    /// Removes text from a [`TextOp::TakeBack`] for characters whose text is known here already: a
    /// room takes no one's word for what it knows itself.
    #[doc(hidden)]
    pub fn drop_known_fill(&self, op: &mut TextOp) {
        let TextOp::TakeBack { fill, .. } = op else {
            return;
        };
        for TextFill { span, text } in core::mem::take(fill) {
            let mut known = IdSet::default();
            self.for_each_piece(span, |piece| {
                if piece.state.body != RunBody::Withheld {
                    known.insert(piece.span);
                }
            });
            for open in known.outside(span) {
                let skip = (open.id.seq - span.id.seq) as usize;
                fill.push(TextFill {
                    span: open,
                    text: text.chars().skip(skip).take(open.len as usize).collect(),
                });
            }
        }
    }

    /// Marks the deleted characters in `span` as not known to anyone else. Returns whether there
    /// were any.
    fn withhold(&mut self, span: IdSpan) -> bool {
        let mut hidden = false;
        self.for_each_piece(span, |piece| {
            hidden |= piece.state.body == RunBody::Text && !piece.state.visible();
        });
        if hidden {
            self.update_state(span, &mut Vec::new(), |s| match s.body {
                RunBody::Text if !s.visible() => RunState {
                    body: RunBody::Withheld,
                    ..s
                },
                _ => s,
            });
        }
        hidden
    }
}
