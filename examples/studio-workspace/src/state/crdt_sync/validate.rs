//! Schema validation of decoded `NVC1` records before [`super::StudioCrdtDoc`] merges them: every
//! namespace, field, and value type must belong to the Studio schema, so a malformed packet is
//! rejected whole and the document stays untouched.

use nve_interop::crdt::{CrdtRecord, CrdtValue, CrdtWireError};

use super::{
    decode_priority, decode_status, FIELD_BLOCK_CHECKED, FIELD_BLOCK_KIND, FIELD_BLOCK_TEXT,
    FIELD_CHAT_AUTHOR, FIELD_CHAT_BODY, FIELD_CHAT_TIMESTAMP, FIELD_DOC_SLUG, FIELD_DOC_TITLE,
    FIELD_DOC_UPDATED_AT, FIELD_TASK_ASSIGNEE, FIELD_TASK_KEY, FIELD_TASK_PRIORITY, FIELD_TASK_STATUS,
    FIELD_TASK_TAG, FIELD_TASK_TITLE, NS_CHAT_DESIGN_SET, NS_CHAT_ENG_SET, NS_CHAT_FIELDS,
    NS_CHAT_REACTIONS, NS_DOC_BLOCKS_RGA, NS_DOC_BLOCK_FIELDS, NS_DOC_FIELDS, NS_DOC_SET,
    NS_TASK_FIELDS, NS_TASK_SET,
};

/// Whether `id` fits the id layout of `namespace`, so applying it never truncates: task / doc
/// ids, set keys and RGA list ids are `u32`; chat entities are `channel_bit (0|1) << 32 | msg_id`
/// ([`super::chat_entity_id`]); block entities pack `doc_id << 32 | block_id` (any `u64`).
const fn id_fits(namespace: u16, id: u64) -> bool {
    match namespace {
        NS_CHAT_FIELDS | NS_CHAT_REACTIONS => id >> 32 <= 1,
        NS_DOC_BLOCK_FIELDS => true,
        _ => id <= u32::MAX as u64,
    }
}

pub(super) fn validate_studio_records(records: &[CrdtRecord]) -> Result<(), CrdtWireError> {
    for rec in records {
        let id = match rec {
            CrdtRecord::OrSetAddU64 { namespace, key: id, .. }
            | CrdtRecord::LwwSet { namespace, entity_id: id, .. }
            | CrdtRecord::PnCounterSet { namespace, entity_id: id, .. }
            | CrdtRecord::RgaInsert { namespace, list_id: id, .. }
            | CrdtRecord::RgaDelete { namespace, list_id: id, .. } => Some((*namespace, *id)),
            _ => None,
        };
        if let Some((namespace, id)) = id
            && !id_fits(namespace, id)
        {
            return Err(CrdtWireError::InvalidPayload("Studio CRDT id exceeds its namespace's id width"));
        }
        match rec {
            CrdtRecord::OrSetAddU64 { namespace, .. }
            | CrdtRecord::OrSetRemove { namespace, .. } => {
                if !matches!(
                    *namespace,
                    NS_TASK_SET | NS_CHAT_ENG_SET | NS_CHAT_DESIGN_SET | NS_DOC_SET
                ) {
                    return Err(CrdtWireError::InvalidPayload(
                        "unknown Studio OR-Set namespace",
                    ));
                }
            }
            CrdtRecord::LwwSet {
                namespace,
                field_id,
                value,
                ..
            } => match (*namespace, *field_id, value) {
                (
                    NS_TASK_FIELDS,
                    FIELD_TASK_KEY | FIELD_TASK_TITLE | FIELD_TASK_ASSIGNEE | FIELD_TASK_TAG,
                    CrdtValue::Utf8(_),
                )
                | (
                    NS_CHAT_FIELDS,
                    FIELD_CHAT_AUTHOR | FIELD_CHAT_TIMESTAMP | FIELD_CHAT_BODY,
                    CrdtValue::Utf8(_),
                )
                | (
                    NS_DOC_FIELDS,
                    FIELD_DOC_SLUG | FIELD_DOC_TITLE | FIELD_DOC_UPDATED_AT,
                    CrdtValue::Utf8(_),
                )
                | (NS_DOC_BLOCK_FIELDS, FIELD_BLOCK_TEXT, CrdtValue::Utf8(_))
                | (NS_DOC_BLOCK_FIELDS, FIELD_BLOCK_CHECKED, CrdtValue::Bool(_)) => {}
                (NS_TASK_FIELDS, FIELD_TASK_PRIORITY, CrdtValue::U32(v))
                    if decode_priority(*v).is_some() => {}
                (NS_TASK_FIELDS, FIELD_TASK_STATUS, CrdtValue::U32(v))
                    if decode_status(*v).is_some() => {}
                (NS_DOC_BLOCK_FIELDS, FIELD_BLOCK_KIND, CrdtValue::U32(v)) if *v <= 5 => {}
                _ => {
                    return Err(CrdtWireError::InvalidPayload(
                        "invalid Studio LWW field/value",
                    ));
                }
            },
            CrdtRecord::PnCounterSet { namespace, .. } => {
                if *namespace != NS_CHAT_REACTIONS {
                    return Err(CrdtWireError::InvalidPayload(
                        "unknown Studio PnCounter namespace",
                    ));
                }
            }
            CrdtRecord::RgaInsert {
                namespace, value, ..
            } => {
                if *namespace != NS_DOC_BLOCKS_RGA || !matches!(value, CrdtValue::U32(_)) {
                    return Err(CrdtWireError::InvalidPayload("invalid Studio RGA insert"));
                }
            }
            CrdtRecord::RgaDelete { namespace, .. } => {
                if *namespace != NS_DOC_BLOCKS_RGA {
                    return Err(CrdtWireError::InvalidPayload("invalid Studio RGA delete"));
                }
            }
            CrdtRecord::GCounterSet { .. } | CrdtRecord::OrSetAddString { .. } => {
                return Err(CrdtWireError::InvalidPayload(
                    "unsupported record kind for StudioCrdtDoc",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use nve_interop::crdt::{HlcTimestamp, OpId, PeerId};

    use super::*;
    use crate::state::crdt_sync::FIELD_TASK_TITLE;

    const OP: OpId = OpId { peer: PeerId(1), seq: 1 };

    fn lww(namespace: u16, entity_id: u64, field_id: u16) -> CrdtRecord {
        CrdtRecord::LwwSet {
            namespace,
            entity_id,
            field_id,
            op_id: OP,
            timestamp: HlcTimestamp::new(1, 0, 1),
            value: CrdtValue::Utf8("x".into()),
        }
    }

    fn rejected(rec: CrdtRecord) -> bool {
        matches!(validate_studio_records(&[rec]), Err(CrdtWireError::InvalidPayload(_)))
    }

    #[test]
    fn ids_with_upper_bits_beyond_the_namespace_layout_are_rejected_not_truncated() {
        let high = 1u64 << 32 | 7;
        assert!(rejected(CrdtRecord::OrSetAddU64 { namespace: NS_TASK_SET, key: high, op_id: OP }));
        assert!(rejected(lww(NS_TASK_FIELDS, high, FIELD_TASK_TITLE)));
        assert!(rejected(lww(NS_DOC_FIELDS, high, FIELD_DOC_TITLE)));
        assert!(rejected(lww(NS_CHAT_FIELDS, 2 << 32 | 7, FIELD_CHAT_BODY)));
        assert!(rejected(CrdtRecord::RgaDelete { namespace: NS_DOC_BLOCKS_RGA, list_id: high, target_id: OP, remove_op: OP }));
        assert!(rejected(CrdtRecord::PnCounterSet {
            namespace: NS_CHAT_REACTIONS,
            entity_id: 2 << 32,
            peer: PeerId(1),
            op_id: OP,
            pos: 1,
            neg: 0,
        }));

        // The layouts themselves stay valid: u32 ids, design-channel chat entities, packed blocks.
        let ok = [
            CrdtRecord::OrSetAddU64 { namespace: NS_TASK_SET, key: u64::from(u32::MAX), op_id: OP },
            lww(NS_TASK_FIELDS, u64::from(u32::MAX), FIELD_TASK_TITLE),
            lww(NS_CHAT_FIELDS, 1 << 32 | 7, FIELD_CHAT_BODY),
            lww(NS_DOC_BLOCK_FIELDS, u64::MAX, FIELD_BLOCK_TEXT),
        ];
        assert_eq!(validate_studio_records(&ok), Ok(()));
    }
}
