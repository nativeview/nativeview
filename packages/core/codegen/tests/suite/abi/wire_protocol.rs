use nativeview_abi::HOT_PATCH_PROTOCOL_DESC;
use nativeview_codec::{WireFieldDesc, WireFieldType, WireProtocolDesc, WireVariantDesc};
use nativeview_codegen::{
    WireProtocolModel, generate_all_abi_files, generate_hot_patch_cxx_header,
    generate_hot_patch_vector_file,
};
use nativeview_tables::tables::CORE_TABLE_DESCS;

#[test]
fn hot_patch_cxx_header_and_vectors_emit_all_variants() {
    let all = generate_all_abi_files(CORE_TABLE_DESCS, nativeview_tables::tables::CORE_FLAT_RECORDS).expect("generate_all_abi_files");
    let hdr = all
        .iter()
        .find(|f| f.relative_path == "packages/core/host-cxx/include/nv/generated/nv_hot_patch.generated.hpp")
        .expect("nv_hot_patch.generated.hpp must be emitted by generate_all_abi_files");
    let vecs = all
        .iter()
        .find(|f| f.relative_path == "packages/core/host-cxx/tests/hot_patch_vectors.generated.hpp")
        .expect("hot_patch_vectors.generated.hpp must be emitted by generate_all_abi_files");

    assert_eq!(hdr.content, generate_hot_patch_cxx_header().unwrap().content);
    assert_eq!(vecs.content, generate_hot_patch_vector_file().unwrap().content);

    for v in HOT_PATCH_PROTOCOL_DESC.variants {
        assert!(
            hdr.content.contains(&format!("{} = {}u,", v.name, v.tag)),
            "generated header missing HotPatchKind::{} = {}",
            v.name,
            v.tag
        );
        assert!(
            hdr.content.contains(&format!("struct {}Msg {{", v.name)),
            "generated header missing struct {}Msg",
            v.name
        );
    }
    assert!(hdr.content.contains("encode_debug_request("));
    assert!(hdr.content.contains("encode_debug_response("));
    assert!(hdr.content.contains("encode_hot_patch_into("));
    assert!(hdr.content.contains("decode_hot_patch("));
    assert!(vecs.content.contains("kBytes_debug_request_payload"));
    assert!(vecs.content.contains("kBytes_debug_response_payload"));
    assert!(vecs.content.contains("kBytes_source_edits"));
}

#[test]
fn wire_protocol_model_rejects_duplicate_tags_and_empty_variants() {
    static MAGIC: [u8; 16] = *b"NV_TEST_PROTO\0\0\0";
    static EMPTY: WireProtocolDesc = WireProtocolDesc {
        name: "Empty",
        magic: &MAGIC,
        version: 1,
        max_items: 16,
        max_bytes: 1024,
        variants: &[],
    };
    assert!(WireProtocolModel::new(&EMPTY).is_err());

    static FIELDS: [WireFieldDesc; 1] = [WireFieldDesc {
        name: "id",
        ty: WireFieldType::U64,
        doc: "",
    }];
    static DUP_VARIANTS: [WireVariantDesc; 2] = [
        WireVariantDesc { name: "Alpha", tag: 1, doc: "", fields: &FIELDS },
        WireVariantDesc { name: "Beta", tag: 1, doc: "", fields: &FIELDS },
    ];
    static DUP: WireProtocolDesc = WireProtocolDesc {
        name: "Dup",
        magic: &MAGIC,
        version: 1,
        max_items: 16,
        max_bytes: 1024,
        variants: &DUP_VARIANTS,
    };
    let err = WireProtocolModel::new(&DUP).expect_err("duplicate tag must be rejected");
    assert!(err.to_string().contains("duplicate variant tag"));
}
