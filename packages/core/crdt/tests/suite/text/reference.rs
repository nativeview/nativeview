//! What a text says, worked out character by character from its operations, to compare with.

use std::collections::BTreeMap;

use nativeview_crdt::text::{
    DeleteSteps, IdSpan, MarkKind, TextBody, TextOp, TextPassage, TextSeq,
};
use nativeview_crdt::{CrdtRecord, CrdtValue, OpId, Say};

use super::harness::{BOLD, COLOR, LINK};

/// The single ids of a span.
pub fn ids(span: IdSpan) -> impl DoubleEndedIterator<Item = OpId> {
    (0..u64::from(span.len)).map(move |i| OpId::new(span.id.peer, span.id.seq + i))
}

/// Evaluates the rule of visibility character by character: a delete counts unless a statement that
/// stands says that it does not. A statement stands while its author has not taken it back and no
/// other one that counts answers it.
pub fn survivors(log: &[CrdtRecord]) -> BTreeMap<OpId, char> {
    let mut alive = BTreeMap::new();
    let mut deletes: Vec<(OpId, OpId)> = Vec::new();
    let mut says: Vec<&Say> = Vec::new();
    let mut taken: BTreeMap<OpId, (u64, bool)> = BTreeMap::new();
    for rec in log {
        let op = match rec {
            CrdtRecord::Text { op, .. } => op,
            CrdtRecord::Say(say) => {
                says.push(say);
                continue;
            }
            CrdtRecord::Unsay(unsay) => {
                let last = taken.entry(unsay.say).or_default();
                *last = (*last).max((unsay.op.seq, unsay.taken));
                continue;
            }
            _ => continue,
        };
        match op {
            TextOp::Insert {
                body: TextBody::Text(text),
                ..
            } => alive.extend(ids(op.op_ids()).zip(text.chars())),
            TextOp::Delete { spans, steps, .. } => {
                let ops = ids(op.op_ids());
                match steps {
                    DeleteSteps::Once => {
                        let op = op.op_ids().id;
                        deletes.extend(spans.iter().flat_map(|s| ids(*s)).map(|c| (op, c)));
                    }
                    DeleteSteps::Forward => deletes.extend(ops.zip(ids(spans[0]))),
                    DeleteSteps::Backward => deletes.extend(ops.zip(ids(spans[0]).rev())),
                }
            }
            _ => {}
        }
    }
    says.sort_by_key(|say| say.op);
    says.dedup_by_key(|say| say.op);
    says.retain(|say| !taken.get(&say.op).is_some_and(|(_, taken)| *taken));
    for (delete, char) in deletes {
        let about = |say: &&&Say| {
            say.about.iter().any(|about| {
                about.ops.iter().any(|ops| ops.contains(delete))
                    && (about.chars.is_empty() || about.chars.iter().any(|c| c.contains(char)))
            })
        };
        let all: Vec<&&Say> = says.iter().filter(about).collect();
        let is_answered = |say: &Say| {
            let answers = |other: &&&Say| other.answers.iter().any(|a| a.contains(say.op));
            all.iter().any(answers)
        };
        if all.iter().all(|say| say.on || is_answered(say)) {
            alive.remove(&char);
        }
    }
    alive
}

/// Character id, value, and local winning mark values for every tracked mark kind.
pub type CharMarks = (OpId, char, Vec<Option<Option<CrdtValue>>>);

/// Everything there is to see between two anchors, character by character: id, text, and the
/// local (non-crossing) winning value of every kind of formatting.
pub fn seen(text: &TextSeq, passage: &TextPassage) -> Vec<CharMarks> {
    let range = text
        .resolve_range(&passage.start, &passage.end)
        .expect("arrived");
    let ps = text.anchor_position(&passage.start).expect("arrived");
    let pe = text.anchor_position(&passage.end).expect("arrived");
    let chars = text.visible_spans().flat_map(ids);
    let place = |anchor| text.resolve(anchor).expect("arrived").offset;
    let crosses_both = |m: &nativeview_crdt::text::TextMark| {
        let (Some(ms), Some(me)) = (text.anchor_position(&m.start), text.anchor_position(&m.end))
        else {
            return false;
        };
        ms < ps && me > pe
    };
    chars
        .zip(text.as_str().char_indices())
        .filter(|(_, (at, _))| range.contains(at))
        .map(|(id, (at, c))| {
            let value = |kind: MarkKind| {
                let has_crossing_some = text
                    .marks()
                    .any(|m| m.kind == kind.id && m.value.is_some() && crosses_both(m));
                let winner = text
                    .marks()
                    .filter(|m| m.kind == kind.id && place(&m.start) <= at && at < place(&m.end))
                    .max_by_key(|m| (m.timestamp, m.op))?;
                if crosses_both(winner) || (winner.value.is_none() && !has_crossing_some) {
                    return None;
                }
                Some(winner.value.clone())
            };
            (id, c, [BOLD, LINK, COLOR].map(value).to_vec())
        })
        .collect()
}
