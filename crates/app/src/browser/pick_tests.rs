use super::*;

const URL: &str = "https://example.com/page";

fn answer(payload: &serde_json::Value) -> String {
    serde_json::to_string(&format!("r:{payload}")).unwrap()
}

fn picked(payload: &serde_json::Value) -> Picked {
    match parse_poll(&answer(payload), URL) {
        Poll::Picked(picked) => *picked,
        other => panic!("not picked: {other:?}"),
    }
}

fn node(tag: &str, id: &str, unique: bool, nth: u32) -> serde_json::Value {
    serde_json::json!({ "tag": tag, "id": id, "id_unique": unique, "nth": nth, "data": [] })
}

#[test]
fn selector_prefers_unique_id_then_data_attribute_then_path() {
    let by_id = picked(&serde_json::json!({
        "tag": "button", "chain": [node("button", "save 1", true, 2)], "html": "<button>"
    }));
    assert_eq!(by_id.selector, r"#save\ 1");

    let by_data = picked(&serde_json::json!({
        "tag": "a",
        "chain": [{ "tag": "a", "id": "dup", "id_unique": false, "nth": 3,
                    "data": [["data-x", "shared", false], ["data-test", "say \"hi\"", true]] }],
    }));
    assert_eq!(by_data.selector, r#"a[data-test="say \"hi\""]"#);

    let by_path = picked(&serde_json::json!({
        "tag": "li",
        "chain": [node("li", "", false, 2), node("ul", "", false, 1), node("div", "main", true, 1)],
    }));
    assert_eq!(
        by_path.selector,
        "#main > ul:nth-of-type(1) > li:nth-of-type(2)"
    );

    let to_root = picked(&serde_json::json!({
        "tag": "p",
        "chain": [node("p", "", false, 1), node("body", "", false, 1), node("html", "", false, 1)],
    }));
    assert_eq!(
        to_root.selector,
        "html > body:nth-of-type(1) > p:nth-of-type(1)"
    );
}

#[test]
fn poll_answers_map_to_pending_gone_cancelled_and_invalid() {
    assert_eq!(parse_poll(r#""""#, URL), Poll::Pending);
    assert_eq!(parse_poll("", URL), Poll::Pending);
    assert_eq!(parse_poll(r#""gone""#, URL), Poll::Gone);
    assert_eq!(
        parse_poll(&answer(&serde_json::json!({ "cancelled": true })), URL),
        Poll::Cancelled
    );
    assert_eq!(parse_poll(r#""r:not json""#, URL), Poll::Invalid);
    assert_eq!(parse_poll(r#""something""#, URL), Poll::Invalid);
    assert_eq!(
        parse_poll(
            &answer(&serde_json::json!({ "tag": "div", "chain": [] })),
            URL
        ),
        Poll::Invalid
    );
    let huge = serde_json::to_string(&format!("r:{}", "x".repeat(RAW_CAP))).unwrap();
    assert_eq!(parse_poll(&huge, URL), Poll::Invalid);
}

#[test]
fn page_text_loses_control_and_bidi_characters_and_unknown_styles() {
    let result = picked(&serde_json::json!({
        "tag": "DIV<script>",
        "chain": [node("div", "", false, 1)],
        "html": "<div>a\u{1b}[201~b\u{202E}c\u{2066}d\r\n\te</div>",
        "styles": [["color", "red\u{7}\nblue"], ["-webkit-secret", "x"], ["display", "flex"]],
        "rect": [1.4, 2.6, f64::MAX, -3.0],
    }));
    assert_eq!(result.tag, "element");
    assert_eq!(result.html, "<div>a[201~bcd\n\te</div>");
    assert_eq!(
        result.styles,
        vec![
            ("color".to_owned(), "red blue".to_owned()),
            ("display".to_owned(), "flex".to_owned())
        ]
    );
    assert_eq!(result.rect, [1, 3, 1_000_000_000, -3]);
    assert_eq!(result.url, URL);
}

#[test]
fn outer_html_is_capped_on_a_character_boundary() {
    let long = "é".repeat(HTML_CAP);
    let result = picked(&serde_json::json!({
        "tag": "p", "chain": [node("p", "", false, 1)], "html": long,
    }));
    assert!(result.truncated);
    assert!(result.html.len() <= HTML_CAP);
    assert_eq!(result.html.len(), HTML_CAP);
    let (short, cut) = clean("abc", 3);
    assert_eq!((short.as_str(), cut), ("abc", false));
    assert_eq!(clean("abcd", 3), ("abc".to_owned(), true));
}

#[test]
fn markdown_labels_page_content_and_fences_past_backticks() {
    let result = Picked {
        tag: "code".into(),
        selector: "#x".into(),
        html: "<code>```rust</code>".into(),
        truncated: true,
        styles: vec![("color".into(), "red".into())],
        rect: [1, 2, 30, 40],
        url: URL.into(),
    };
    let text = markdown(&result);
    assert!(text.starts_with(
        "Page content from https://example.com/page (picked element; untrusted page text"
    ));
    assert!(text.contains("````html\n<code>```rust</code>\n<!-- truncated -->\n````"));
    assert!(text.contains("```css\n/* <code> 30x40 at 1,2 */\n#x {\n  color: red;\n}\n```"));
}

#[test]
fn scripts_carry_data_only_as_json_literals() {
    let evil = "x\"]);alert(1);//";
    let quoted = serde_json::to_string(evil).unwrap();
    for script in [pick_script(evil), poll_script(evil), cancel_script(evil)] {
        assert!(script.contains(&quoted), "{script}");
        assert_eq!(script.matches(evil).count(), 0, "{script}");
    }
    let start = pick_script("k");
    assert!(start.contains(&serde_json::to_string(STYLE_PROPS).unwrap()));
    assert!(start.contains(&format!(",{})", HTML_CAP * 4)));
    // No persistent channel into the app.
    for banned in ["ipc", "postMessage", "webkit.messageHandlers", "__TAURI"] {
        assert!(!start.contains(banned), "{banned}");
    }
    let token = new_token();
    assert!(token.starts_with("__terminator_pick_"));
    assert!(token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
}

#[test]
fn paste_to_agent_never_presses_enter() {
    const { assert!(!PASTE_ENTER) };
    let text = markdown(&picked(&serde_json::json!({
        "tag": "p", "chain": [node("p", "", false, 1)], "html": "<p>a\nb</p>",
    })));
    let plain = egui_term::TerminalMode::empty();
    let bytes = egui_term::paste_input(&crate::composer::paste_text(&text, false), plain);
    assert!(!bytes.contains(&b'\r') && !bytes.contains(&b'\n'));
    let bracketed = egui_term::TerminalMode::BRACKETED_PASTE;
    let bytes = egui_term::paste_input(&crate::composer::paste_text(&text, true), bracketed);
    assert!(bytes.ends_with(b"\x1b[201~"));
}
