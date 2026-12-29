//! Per-text view of [`Says`], consulted when applying deletes and formatting.

use crate::hlc::OpId;
use crate::ranges::IdSet;
use crate::text::IdSpan;

use super::{About, Says, Slot, Stand};

/// What holds for the operations of one text. A text looks there whenever it applies a delete or a
/// formatting, so a statement counts also when it arrived first.
#[derive(Debug, Clone, Copy, Default)]
pub struct Effects<'a>(Option<(&'a Says, Slot)>);

impl<'a> Effects<'a> {
    /// The statements about the text in `slot`.
    #[inline]
    pub const fn new(says: &'a Says, slot: Slot) -> Self {
        Self(Some((says, slot)))
    }

    /// Whether a formatting is in effect.
    pub(crate) fn is_on(self, op: OpId) -> bool {
        self.0
            .is_none_or(|(says, slot)| says.is_on(slot, op))
    }

    /// Calls `each` with every part of `ops` somebody has said something about or that is proposed,
    /// and with a function that lists the characters for which a delete in it has no effect.
    pub(crate) fn each_part(
        self,
        ops: IdSpan,
        mut each: impl FnMut(IdSpan, &dyn Fn(IdSpan) -> Vec<IdSpan>),
    ) {
        let Some((says, slot)) = self.0 else {
            return;
        };
        for (part, proposed, about) in says.segments_of(slot, ops) {
            if about.is_empty() {
                if proposed {
                    each(part, &|chars| vec![chars]);
                }
                continue;
            }
            each(part, &|chars| {
                let stands = says.stands_on(slot, about, chars).into_iter();
                let off = stands.filter(|(_, stand)| !stand.is_on_when(proposed));
                off.map(|(chars, _)| chars).collect()
            });
        }
    }

    /// Whether everything `about` in this text is exactly as somebody wants it who says `on`.
    /// `deleted` lists the characters some of the deletes name.
    pub(crate) fn holds(
        self,
        about: &About,
        on: bool,
        deleted: impl Fn(IdSpan) -> Vec<IdSpan>,
    ) -> bool {
        let Some((says, slot)) = self.0 else {
            return on;
        };
        let scope: IdSet = about.chars.iter().collect();
        about.ops.iter().all(|&ops| {
            says.segments_of(slot, ops)
                .into_iter()
                .all(|(part, proposed, list)| {
                    if list.is_empty() {
                        return Stand::Unsaid.is_when(on, proposed);
                    }
                    let chars = deleted(part);
                    if chars.is_empty() {
                        return says.stand_of(slot, list, None).is_when(on, proposed);
                    }
                    let stands = chars.iter().flat_map(|&c| says.stands_on(slot, list, c));
                    let mut stands = stands.filter(|(c, _)| {
                        about.chars.is_empty() || scope.within(*c).next().is_some()
                    });
                    stands.all(|(_, stand)| stand.is_when(on, proposed))
                })
        })
    }
}
