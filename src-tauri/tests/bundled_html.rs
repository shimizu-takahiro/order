use base64::engine::{general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use tauri_utils::{
    assets::{SCRIPT_NONCE_TOKEN, STYLE_NONCE_TOKEN},
    config::DisabledCspModificationKind,
    html2::{
        append_script_to_head, inject_csp, inject_nonce_token, normalize_script_for_csp, parse_doc,
        serialize_doc,
    },
};

const INLINE_SCRIPT: &str = "if (1 < 2) {\r\n  window.fixture = \"&amp;\";\r}\n";
const INLINE_HASH: &str = "UT6f3w/WjPBg2S9en6BOXaXylBHd09tfltJB+wt9Tjk=";

#[test]
fn bundled_pages_preserve_csp_inputs_through_html_processing() {
    let pages = [
        ("launcher", include_str!("../../ui/launcher.html")),
        ("popup", include_str!("../../ui/popup.html")),
        ("settings", include_str!("../../ui/settings.html")),
    ];
    let injected_head = r#"
        <script src="https://example.test/library.js"></script>
        <script src="http://example.test/local.js" nonce="keep"></script>
        <script>   </script>
        <style>p::before { content: "<>&amp;"; }</style>
        <style nonce="keep">.note { color: red; }</style>
        <template><p data-label="a &amp; b">&lt;draft&gt;</p></template>
    "#;

    for (name, html) in pages {
        let document = parse_doc(html.replace("</head>", &format!("{injected_head}</head>")));
        append_script_to_head(&document, INLINE_SCRIPT);
        inject_nonce_token(&document, &DisabledCspModificationKind::Flag(false));
        inject_csp(&document, "script-src 'self' \"a&b\"; object-src 'none'");

        let scripts = document.select("script:not(:empty)");
        let hashes: Vec<_> = scripts
            .iter()
            .map(|node| {
                let script = normalize_script_for_csp(node.text().as_bytes());
                STANDARD.encode(Sha256::digest(script))
            })
            .collect();
        assert_eq!(hashes, [INLINE_HASH], "{name}");

        let serialized = String::from_utf8(serialize_doc(&document)).unwrap();
        for expected in [
            "<!DOCTYPE html>",
            &format!("<head><script>{INLINE_SCRIPT}</script>"),
            &format!(
                r#"<script src="https://example.test/library.js" nonce="{SCRIPT_NONCE_TOKEN}"></script>"#
            ),
            r#"<script src="http://example.test/local.js" nonce="keep"></script>"#,
            &format!(
                r#"<style nonce="{STYLE_NONCE_TOKEN}">p::before {{ content: "<>&amp;"; }}</style>"#
            ),
            r#"<style nonce="keep">.note { color: red; }</style>"#,
            r#"<template><p data-label="a &amp; b">&lt;draft&gt;</p></template>"#,
            r#"<meta http-equiv="Content-Security-Policy" content="script-src 'self' &quot;a&amp;b&quot;; object-src 'none'"></head>"#,
            &format!(r#"<script type="module" src="/src/{name}.ts"></script>"#),
        ] {
            assert!(
                serialized.contains(expected),
                "{name} is missing {expected:?}"
            );
        }

        let reparsed = parse_doc(serialized);
        let scripts = reparsed.select("script:not(:empty)");
        let script = scripts.iter().next().unwrap().text();
        assert!(!script.contains('\r'), "{name}");
        assert_eq!(
            STANDARD.encode(Sha256::digest(script)),
            INLINE_HASH,
            "{name}"
        );
    }
}

#[test]
fn implicit_head_and_disabled_nonce_directives_are_preserved() {
    let document = parse_doc(
        r#"<body><script SRC="http://example.test/a.js"></script><style>p{}</style></body>"#.into(),
    );
    inject_csp(&document, "default-src 'self'");
    inject_nonce_token(
        &document,
        &DisabledCspModificationKind::List(vec!["script-src".into()]),
    );
    assert_eq!(
        String::from_utf8(serialize_doc(&document)).unwrap(),
        format!(
            r#"<html><head><meta http-equiv="Content-Security-Policy" content="default-src 'self'"></head><body><script src="http://example.test/a.js"></script><style nonce="{STYLE_NONCE_TOKEN}">p{{}}</style></body></html>"#
        ),
    );
}

#[test]
fn src_selection_supports_replacing_isolation_scripts() {
    let document = parse_doc(
        r#"<script src="/one.js">old</script><script src="/two.js"></script><script>kept()</script>"#.into(),
    );
    let selection = document.select("script[src]");
    assert_eq!(selection.nodes().len(), 2);
    for (script, source) in selection.iter().zip(["/one.js", "/two.js"]) {
        assert_eq!(script.attr("src").as_deref(), Some(source));
        script.set_text(r#"loaded("<>&")"#);
        script.remove_attr("src");
    }
    assert!(document.select("script[src]").nodes().is_empty());
    assert_eq!(
        String::from_utf8(serialize_doc(&document)).unwrap(),
        r#"<html><head><script>loaded("<>&")</script><script>loaded("<>&")</script><script>kept()</script></head><body></body></html>"#,
    );
}

#[test]
#[should_panic(expected = "does not support selector")]
fn unknown_selectors_report_incompatible_tauri_changes() {
    parse_doc(String::new()).select("link[rel='stylesheet']");
}
