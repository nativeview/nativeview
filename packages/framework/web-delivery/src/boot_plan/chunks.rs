//! Declares the split chunks a page mounts on Frame 0 to the packed entry bundle.

use nativeview_codec::json::push_string;

use super::escape_script_json;

/// JS statement that sets `document.__nvHost._initialChunks` to `ids`, safe inside `<script>`.
///
/// The packed entry's default export (`init()`) loads every declared chunk before it resolves, in
/// both the WASM and the JS engine, and skips ids it has no chunk for. Run this statement before
/// `init()`; nothing has to await the chunks afterwards. Returns `""` when `ids` is empty.
#[must_use]
pub fn initial_chunks_statement(ids: &[&str]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let mut json = String::from("[");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        push_string(&mut json, id);
    }
    json.push(']');
    format!(
        "(document.__nvHost??={{}})._initialChunks={};",
        escape_script_json(&json)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declares_ids_in_order_and_cannot_close_the_script_element() {
        assert_eq!(initial_chunks_statement(&[]), "");
        assert_eq!(
            initial_chunks_statement(&["pg_devtools", "docs_examples"]),
            r#"(document.__nvHost??={})._initialChunks=["pg_devtools","docs_examples"];"#
        );
        let hostile = initial_chunks_statement(&["</script>\"x"]);
        assert!(!hostile.contains("</script>"), "{hostile}");
        assert!(hostile.contains(r#"\"x"#), "{hostile}");
    }
}
