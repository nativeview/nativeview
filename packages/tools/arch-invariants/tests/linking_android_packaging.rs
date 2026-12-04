//! Packaging guards for the Android Linking leaf: R8 keep rules must cover every Java member the
//! JNI half binds by name, and every Android host must declare the `<queries>` `canOpenUrl` needs.

use std::fs;

use nativeview_arch_invariants::repo_root;

fn read(rel: &str) -> String {
    fs::read_to_string(repo_root().join(rel))
        .map_err(|e| format!("read {rel}: {e}"))
        .expect("packaging source must be readable")
}

/// The first two `"..."` literals after each occurrence of `prefix` in `src`.
fn quoted_pairs_after<'a>(src: &'a str, prefix: &str) -> Vec<(&'a str, &'a str)> {
    fn next_quoted(s: &str) -> Option<(&str, &str)> {
        let start = s.find('"')? + 1;
        let end = start + s[start..].find('"')?;
        Some((&s[start..end], &s[end + 1..]))
    }
    src.match_indices(prefix)
        .filter_map(|(i, _)| {
            let (first, rest) = next_quoted(&src[i + prefix.len()..])?;
            let (second, _) = next_quoted(rest)?;
            Some((first, second))
        })
        .collect()
}

#[test]
fn linking_keep_rules_cover_every_jni_bound_member() {
    let cpp = read("packages/modules/linking/android/jni/NvLinkingAndroid.cpp");
    let rules = read("packages/modules/linking/android/consumer-rules.pro");
    let java = read("packages/modules/linking/android/src/main/java/io/github/nativeview/linking/LinkingNative.java");

    // Natives are bound by mangled symbol name: the class must keep `native <methods>` and every
    // exported entry point must exist in Java.
    let natives: Vec<&str> = cpp
        .match_indices("Java_io_github_nativeview_linking_LinkingNative_")
        .map(|(i, p)| {
            let rest = &cpp[i + p.len()..];
            &rest[..rest.find('(').expect("JNI symbol")]
        })
        .collect();
    assert!(!natives.is_empty(), "no LinkingNative JNI entry points found");
    assert!(rules.contains("-keep class io.github.nativeview.linking.LinkingNative"), "missing LinkingNative keep rule");
    assert!(rules.contains("native <methods>;"), "LinkingNative natives are not kept");
    for name in &natives {
        assert!(
            java.lines().any(|l| l.contains(" native ") && l.contains(&format!(" {name}("))),
            "JNI symbol {name} has no matching Java native"
        );
    }

    // Callbacks are resolved with `GetStaticMethodID(cls, "<name>", "([B)I")`: each needs an exact
    // keep rule, or R8 renames/strips it and registration fails silently in release builds.
    let callbacks = quoted_pairs_after(&cpp, "GetStaticMethodID(");
    assert!(!callbacks.is_empty(), "no GetStaticMethodID callbacks found");
    for (name, sig) in &callbacks {
        assert_eq!(*sig, "([B)I", "keep rules below assume `([B)I` for callback {name}");
        let rule = format!("static int {name}(byte[]);");
        assert!(rules.contains(&rule), "consumer-rules.pro lacks `{rule}` for JNI callback {name}");
        assert!(java.contains(&format!("static int {name}(byte[] ")), "LinkingNative lacks callback {name}");
    }

    let gradle = read("packages/modules/linking/android/build.gradle.kts");
    assert!(
        gradle.contains("consumerProguardFiles(\"consumer-rules.pro\")"),
        "packages/modules/linking/android must ship its own consumer-rules.pro"
    );
}

#[test]
fn android_hosts_declare_browsable_http_queries_for_can_open_url() {
    for manifest in [
        "packages/modules/linking/android/src/main/AndroidManifest.xml",
        "hosts/android-shell/android-app/AndroidManifest.xml",
    ] {
        let xml = read(manifest);
        let queries = xml
            .split_once("<queries>")
            .and_then(|(_, rest)| rest.split_once("</queries>"))
            .map(|(q, _)| q)
            .unwrap_or_default();
        assert!(
            !queries.is_empty(),
            "{manifest} lacks <queries> (API 30+ package visibility hides URL handlers)"
        );
        for needle in [
            "android.intent.action.VIEW",
            "android.intent.category.BROWSABLE",
            "android:scheme=\"https\"",
            "android:scheme=\"http\"",
        ] {
            assert!(queries.contains(needle), "{manifest} <queries> lacks {needle}");
        }
    }
}
