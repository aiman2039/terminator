use super::*;
use crate::app::PhoneRequest;

fn request(json: &str) -> Result<PhoneRequest> {
    PhoneRequest::decode(json.as_bytes())
}

#[test]
fn review_paths_must_stay_relative_and_inside_the_project() {
    for path in ["src/main.rs", "a b/c.txt", ""] {
        assert!(check_path(path, true).is_ok(), "{path:?}");
    }
    assert!(check_path("/abs/project/file.rs", false).is_ok());
    for path in ["../secret", "a/../../b", "./a", "a\\b", "a\nb"] {
        assert!(check_path(path, false).is_err(), "{path:?}");
    }
    assert!(check_path("", false).is_err());
    assert!(check_path(&"x".repeat(MAX_PATH + 1), false).is_err());
}

#[test]
fn review_queries_and_hashes_refuse_options_and_controls() {
    assert!(check_query("main.rs").is_ok());
    for query in ["", "  ", "-n", "a\nb", &"x".repeat(MAX_QUERY + 1)] {
        assert!(check_query(query).is_err(), "{query:?}");
    }
    assert!(check_hash("abcdef0").is_ok());
    for hash in [
        "",
        "abc",
        "--exec",
        "deadbeef;rm",
        "DEADBEEF",
        &"a".repeat(65),
    ] {
        assert!(check_hash(hash).is_err(), "{hash:?}");
    }
}

#[test]
fn review_requests_validate_on_decode() {
    let ok = request(
        r#"{"id":1,"op":"review_diff","project":"p1","path":"src/lib.rs","scope":"unstaged"}"#,
    )
    .unwrap();
    assert!(matches!(ok.op, PhoneOp::ReviewDiff { .. }));
    for bad in [
        r#"{"id":1,"op":"review_summary","project":""}"#,
        r#"{"id":2,"op":"review_preview","project":"p","path":"../x"}"#,
        r#"{"id":3,"op":"review_diff","project":"p","path":"a/../b","scope":"staged"}"#,
        r#"{"id":4,"op":"review_search","project":"p","query":" "}"#,
        r#"{"id":5,"op":"review_commit","project":"p","hash":"-x"}"#,
        r#"{"id":6,"op":"review_blame","project":"p","path":""}"#,
        r#"{"id":7,"op":"review_cancel","request":0}"#,
    ] {
        assert!(request(bad).is_err(), "{bad}");
    }
    assert!(request(r#"{"id":8,"op":"review_cancel","request":3}"#).is_ok());
}

#[test]
fn review_payload_round_trips_with_kind_tag() {
    let payload = Payload::Changes {
        scope: Scope::Staged,
        changes: vec![Change {
            path: "a.rs".into(),
            status: "M ".into(),
            added: Some(2),
            deleted: Some(1),
        }],
        truncated: false,
    };
    let json = serde_json::to_string(&payload).unwrap();
    assert!(json.contains(r#""kind":"changes""#), "{json}");
    assert_eq!(serde_json::from_str::<Payload>(&json).unwrap(), payload);
    let response = crate::app::Response::with_review(7, payload);
    let encoded = serde_json::to_string(&response).unwrap();
    assert!(encoded.contains(r#""ok":true"#), "{encoded}");
    assert!(
        encoded.contains(r#""review":{"kind":"changes""#),
        "{encoded}"
    );
}

#[test]
fn optional_fields_stay_absent_for_older_clients() {
    let response = crate::app::Response::ok(1);
    let json = serde_json::to_string(&response).unwrap();
    assert_eq!(json, r#"{"id":1,"ok":true}"#);
}

#[test]
fn preview_rev_accepts_only_full_lowercase_hashes() {
    let sha1 = "a".repeat(40);
    let sha256 = "0123456789abcdef".repeat(4);
    for rev in ["", sha1.as_str(), sha256.as_str()] {
        assert!(check_rev(rev).is_ok(), "{rev:?}");
    }
    let upper = "A".repeat(40);
    let short = "a".repeat(39);
    let mid = "a".repeat(41);
    let long = "a".repeat(65);
    let option = format!("--{}", "a".repeat(38));
    let range = format!("{}..", "a".repeat(38));
    let refname = format!("{}g", "a".repeat(39));
    for rev in [
        "abcdef0",
        "HEAD",
        upper.as_str(),
        short.as_str(),
        mid.as_str(),
        long.as_str(),
        option.as_str(),
        range.as_str(),
        refname.as_str(),
    ] {
        assert!(check_rev(rev).is_err(), "{rev:?}");
        let json = format!(
            r#"{{"id":1,"op":"review_preview","project":"p","path":"a.rs","rev":"{rev}"}}"#
        );
        assert!(request(&json).is_err(), "{json}");
    }
    let json =
        format!(r#"{{"id":1,"op":"review_preview","project":"p","path":"a.rs","rev":"{sha1}"}}"#);
    let decoded = request(&json).unwrap();
    let PhoneOp::ReviewPreview { rev, .. } = decoded.op else {
        panic!("preview");
    };
    assert_eq!(rev, sha1);
    // Older phones omit `rev`; the working tree file is read.
    let old = request(r#"{"id":2,"op":"review_preview","project":"p","path":"a.rs"}"#).unwrap();
    let PhoneOp::ReviewPreview { rev, .. } = old.op else {
        panic!("preview");
    };
    assert_eq!(rev.len(), 0);
}

#[test]
fn preview_rev_is_optional_on_the_wire() {
    let preview = Preview {
        path: "a.rs".into(),
        text: "x".into(),
        binary: false,
        truncated: false,
        bytes: 1,
        base64: None,
        media_type: None,
        rev: None,
    };
    let json = serde_json::to_string(&preview).unwrap();
    assert!(!json.contains("rev"), "{json}");
    let at = Preview {
        rev: Some("b".repeat(40)),
        ..preview.clone()
    };
    let json = serde_json::to_string(&at).unwrap();
    assert!(
        json.contains(&format!(r#""rev":"{}""#, "b".repeat(40))),
        "{json}"
    );
    assert_eq!(serde_json::from_str::<Preview>(&json).unwrap(), at);
    let old: Preview = serde_json::from_str(
        r#"{"path":"a.rs","text":"x","binary":false,"truncated":false,"bytes":1}"#,
    )
    .unwrap();
    assert_eq!(old, preview);
}
