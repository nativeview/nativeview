//! Integration tests for `nv.res.conversation_context` (`ConversationContext`,
//! `ConversationContextView`, `TEXT_INPUT_CONVERSATION_POLICY`, and password suppression).

use nativeview_abi::Key64;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
use nativeview_text_input::{
    effective_conversation_context, is_password_input, ConversationContext,
    ConversationContextView, ConversationEntry, ConversationFlags, ConversationKind,
    ConversationParticipant, InputKind, TextInput, MAX_TEXT_INPUT_CONVERSATION_IDS,
    TEXT_INPUT_CONVERSATION_HEADER_WORDS, TEXT_INPUT_CONVERSATION_POLICY,
};

#[test]
fn message_context_roundtrip_and_utf8() {
    let ctx = ConversationContext::message("chat-42")
        .is_junk(true)
        .me("me@example.com", "Alex Rivera")
        .participant("sam@example.com", "Samira 日本語 🌅")
        .primary_recipient("sam@example.com")
        .say("sam@example.com", "Hey! Are we still on for 7pm? 🍜")
        .entry(
            ConversationEntry::new("m-2", "me@example.com", "Yes, see you there!")
                .sent_at_unix_ms(1_744_000_123_456)
                .reply_to("sub-thread-1")
                .primary_recipient("sam@example.com"),
        );

    let mut words = Vec::new();
    assert!(ctx.write_words(&mut words));
    assert!(ConversationContext::validate(&words));

    let view = ConversationContextView::decode(&words).expect("valid view");
    assert_ne!(view.content_hash(), 0);
    assert_eq!(view.kind(), ConversationKind::Message);
    assert!(view.is_junk());
    assert!(!view.response_has_custom_signature());
    assert_eq!(view.thread_id(), "chat-42");
    assert_eq!(view.response_subject(), "");

    let self_ids: Vec<&str> = view.self_identifiers().collect();
    assert_eq!(self_ids, vec!["me@example.com"]);

    let primary: Vec<&str> = view.primary_recipient_identifiers().collect();
    assert_eq!(primary, vec!["sam@example.com"]);
    assert_eq!(view.secondary_recipient_identifiers().count(), 0);

    let participants: Vec<(&str, &str)> = view
        .participants()
        .map(|p| (p.id, p.display_name))
        .collect();
    assert_eq!(
        participants,
        vec![
            ("me@example.com", "Alex Rivera"),
            ("sam@example.com", "Samira 日本語 🌅"),
        ]
    );

    let entries: Vec<_> = view.entries().collect();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].entry_id.starts_with("nv-0-"));
    assert_eq!(entries[0].sender_id, "sam@example.com");
    assert_eq!(entries[0].text, "Hey! Are we still on for 7pm? 🍜");
    assert_eq!(entries[0].sent_at_unix_ms.raw(), 0);
    assert_eq!(entries[0].reply_thread_id, None);
    assert_eq!(entries[0].primary_recipient_count(), 0);

    assert_eq!(entries[1].entry_id, "m-2");
    assert_eq!(entries[1].sender_id, "me@example.com");
    assert_eq!(entries[1].text, "Yes, see you there!");
    assert_eq!(entries[1].sent_at_unix_ms.raw(), 1_744_000_123_456);
    assert_eq!(entries[1].reply_thread_id, Some("sub-thread-1"));
    assert_eq!(
        entries[1].primary_recipient_ids().collect::<Vec<_>>(),
        vec!["sam@example.com"]
    );
}

#[test]
fn mail_context_roundtrip_all_fields() {
    let ctx = ConversationContext::mail("mail-thread-9")
        .response_subject("Re: Q4 Architecture Review")
        .response_has_custom_signature(true)
        .me("lead@corp.dev", "Jordan Lee")
        .participant("eng@corp.dev", "Taylor Chen")
        .participant("cc@corp.dev", "Morgan Patel")
        .primary_recipient("eng@corp.dev")
        .secondary_recipient("cc@corp.dev")
        .entry(
            ConversationEntry::new("mail-1", "eng@corp.dev", "Attached the updated benchmarks.")
                .sent_at_unix_ms(-86_400_000) // negative pre-epoch timestamp round-trips cleanly
                .primary_recipients(["lead@corp.dev", "cc@corp.dev"]),
        );

    let mut words = Vec::new();
    assert!(ctx.write_words(&mut words));
    let view = ConversationContextView::decode(&words).expect("valid mail view");
    assert_eq!(view.kind(), ConversationKind::Mail);
    assert!(!view.is_junk());
    assert!(view.response_has_custom_signature());
    assert_eq!(view.thread_id(), "mail-thread-9");
    assert_eq!(view.response_subject(), "Re: Q4 Architecture Review");
    assert_eq!(
        view.secondary_recipient_identifiers().collect::<Vec<_>>(),
        vec!["cc@corp.dev"]
    );
    let e = view.entries().next().expect("entry");
    assert_eq!(e.sent_at_unix_ms.raw(), -86_400_000);
    assert_eq!(
        e.primary_recipient_ids().collect::<Vec<_>>(),
        vec!["lead@corp.dev", "cc@corp.dev"]
    );
}

#[test]
fn say_entry_id_is_deterministic() {
    let a = ConversationContext::message("t1").say("u1", "hello");
    let b = ConversationContext::message("t1").say("u1", "hello");
    assert_eq!(a.entries[0].entry_id, b.entries[0].entry_id);
    assert_eq!(a, b);
}

#[test]
fn validation_rejects_corruption_truncation_and_bounds() {
    let ctx = ConversationContext::message("t1")
        .me("u1", "Alice")
        .say("u1", "hi");
    let mut words = Vec::new();
    assert!(ctx.write_words(&mut words));
    assert!(ConversationContextView::decode(&words).is_some());

    // Truncated header
    assert!(ConversationContextView::decode(&words[..TEXT_INPUT_CONVERSATION_HEADER_WORDS - 1]).is_none());
    // Truncated body
    assert!(ConversationContextView::decode(&words[..words.len() - 1]).is_none());
    // Trailing extra word
    let mut with_extra = words.clone();
    with_extra.push(0);
    assert!(ConversationContextView::decode(&with_extra).is_none());
    // Corrupted hash
    let mut bad_hash = words.clone();
    bad_hash[0] ^= 1;
    assert!(ConversationContextView::decode(&bad_hash).is_none());
    // Invalid kind (rehashed)
    let mut bad_kind = words.clone();
    bad_kind[2] = 99;
    let h = nativeview_hash::xxh64_words(&bad_kind[2..], ConversationContext::KIND.0);
    bad_kind[0] = h as u32;
    bad_kind[1] = (h >> 32) as u32;
    assert!(ConversationContextView::decode(&bad_kind).is_none());
    // Unknown flag bit (rehashed)
    let mut bad_flag = words.clone();
    bad_flag[3] = 1 << 7;
    let h = nativeview_hash::xxh64_words(&bad_flag[2..], ConversationContext::KIND.0);
    bad_flag[0] = h as u32;
    bad_flag[1] = (h >> 32) as u32;
    assert!(ConversationContextView::decode(&bad_flag).is_none());
    // Invalid UTF-8 in thread_id ("t1" is 2 bytes at words[10]; replace with 0xFF 0xFE + zero pad)
    let mut bad_utf8 = words.clone();
    bad_utf8[10] = 0x0000_FEFF;
    let h = nativeview_hash::xxh64_words(&bad_utf8[2..], ConversationContext::KIND.0);
    bad_utf8[0] = h as u32;
    bad_utf8[1] = (h >> 32) as u32;
    assert!(ConversationContextView::decode(&bad_utf8).is_none());
    // Non-zero trailing padding byte in thread_id ("t1" is 2 bytes; set byte 3 to non-zero)
    let mut bad_pad = words.clone();
    bad_pad[10] |= 0xAA00_0000;
    let h = nativeview_hash::xxh64_words(&bad_pad[2..], ConversationContext::KIND.0);
    bad_pad[0] = h as u32;
    bad_pad[1] = (h >> 32) as u32;
    assert!(ConversationContextView::decode(&bad_pad).is_none());

    // Exceeding MAX_TEXT_INPUT_CONVERSATION_IDS fails write_words cleanly
    let mut too_many = ConversationContext::message("t");
    for i in 0..=MAX_TEXT_INPUT_CONVERSATION_IDS {
        too_many.self_identifiers.push(format!("id-{i}"));
    }
    let mut out = Vec::new();
    assert!(!too_many.write_words(&mut out));
    assert!(out.is_empty());
}

#[test]
fn password_input_suppresses_conversation_context() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let normal = tx.create();
    let secure_node = tx.create();
    let kind_pw_node = tx.create();
    tx.set_children(NodeId::ROOT, &[normal, secure_node, kind_pw_node]);

    let ctx = ConversationContext::message("dm-1")
        .me("me", "Me")
        .say("other", "secret chat");

    tx.edit::<TextInput>(normal).conversation_context(Some(&ctx));
    tx.edit::<TextInput>(secure_node)
        .secure(true)
        .conversation_context(Some(&ctx));
    tx.edit::<TextInput>(kind_pw_node)
        .input_kind(InputKind::Password)
        .conversation_context(Some(&ctx));
    tx.commit_into(&mut ChangeSet::default());

    let normal_row = store.try_row::<TextInput>(normal).unwrap();
    assert!(!is_password_input(normal_row));
    let view = effective_conversation_context(&store, normal_row).expect("visible on normal field");
    assert_eq!(view.thread_id(), "dm-1");

    let secure_row = store.try_row::<TextInput>(secure_node).unwrap();
    assert!(is_password_input(secure_row));
    assert!(effective_conversation_context(&store, secure_row).is_none());

    let pw_row = store.try_row::<TextInput>(kind_pw_node).unwrap();
    assert!(is_password_input(pw_row));
    assert!(effective_conversation_context(&store, pw_row).is_none());
}

#[test]
fn policy_and_kind_constants_match_contract() {
    assert_eq!(ConversationContext::KIND, Key64::of("nv.res.conversation_context"));
    let names: Vec<&str> = TEXT_INPUT_CONVERSATION_POLICY
        .constants
        .iter()
        .map(|c| c.name)
        .collect();
    assert!(names.contains(&"TEXT_INPUT_CONVERSATION_HEADER_WORDS"));
    assert!(names.contains(&"TEXT_INPUT_CONVERSATION_KIND_MESSAGE"));
    assert!(names.contains(&"TEXT_INPUT_CONVERSATION_KIND_MAIL"));
    assert!(names.contains(&"TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK"));
    assert!(names.contains(&"TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE"));
    assert_eq!(
        ConversationFlags::IS_JUNK | ConversationFlags::RESPONSE_HAS_CUSTOM_SIGNATURE,
        ConversationFlags::from_bits(3).unwrap()
    );
    assert_eq!(ConversationParticipant::new("a", "b").id, "a");
}

nativeview_test_support::install_counting_allocator!();

#[test]
fn conversation_context_decode_and_iteration_allocate_zero_times() {
    let ctx = ConversationContext::mail("thread-0")
        .response_subject("Zero alloc check")
        .response_has_custom_signature(true)
        .me("me@example.com", "Me")
        .participant("you@example.com", "You")
        .primary_recipient("you@example.com")
        .secondary_recipient("cc@example.com")
        .say("you@example.com", "Hello!")
        .entry(
            ConversationEntry::new("e2", "me@example.com", "Hi back")
                .sent_at_unix_ms(123456789)
                .reply_to("sub")
                .primary_recipient("you@example.com"),
        );

    let mut words = Vec::new();
    assert!(ctx.write_words(&mut words));

    let (total_bytes, allocs) = nativeview_test_support::count_allocs(|| {
        let view = ConversationContextView::decode(&words).expect("valid");
        let mut bytes = view.thread_id().len() + view.response_subject().len();
        for s in view.self_identifiers() {
            bytes += s.len();
        }
        for s in view.primary_recipient_identifiers() {
            bytes += s.len();
        }
        for s in view.secondary_recipient_identifiers() {
            bytes += s.len();
        }
        for p in view.participants() {
            bytes += p.id.len() + p.display_name.len();
        }
        for e in view.entries() {
            bytes += e.entry_id.len() + e.sender_id.len() + e.text.len();
            if let Some(r) = e.reply_thread_id {
                bytes += r.len();
            }
            for rid in e.primary_recipient_ids() {
                bytes += rid.len();
            }
        }
        bytes
    });
    assert_eq!(allocs, 0, "ConversationContextView decode + full traversal must allocate zero times");
    assert!(total_bytes > 0);
}
