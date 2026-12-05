use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::annotations::Store;
use crate::server::tests::{body_text, state_for};
use crate::server::{AppState, DiffSource};

const NOTE: &str = "# Notes\n\nThe quick brown fox.\n";

/// A served folder holding `notes.md`, and a store beside it, outside the folder.
struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    store_dir: PathBuf,
    state: Arc<AppState>,
}

fn fixture(annotate: bool, read_only: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let base = root.join("served");
    std::fs::create_dir(&base).unwrap();
    let file = base.join("notes.md");
    std::fs::write(&file, NOTE).unwrap();
    let store_dir = root.join("state");
    let state = state_for(base.clone(), Some(file), read_only);
    let state = Arc::new(AppState {
        annotations: annotate.then(|| Store::new(&store_dir)),
        ..Arc::into_inner(state).unwrap()
    });
    Fixture {
        _dir: dir,
        base,
        store_dir,
        state,
    }
}

fn rev(text: &str) -> String {
    crate::write::rev_of(text.as_bytes())
}

fn new_comment(rev: &str) -> Value {
    json!({
        "kind": "comment",
        "comment": "say <b>why</b>",
        "lines": { "start": 3, "end": 3 },
        "quote": "brown fox",
        "prefix": "The quick ",
        "suffix": ".",
        "rev": rev,
    })
}

/// A request as the page sends it: same-origin, JSON.
fn request(method: Method, path: &str, body: Option<&Value>) -> axum::http::Request<Body> {
    let builder = axum::http::Request::builder()
        .method(method)
        .uri(format!("/api/annotations/{path}"))
        .header(header::HOST, "127.0.0.1:4000")
        .header(header::ORIGIN, "http://127.0.0.1:4000");
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn send(state: &Arc<AppState>, request: axum::http::Request<Body>) -> Response {
    crate::server::router(state.clone())
        .oneshot(request)
        .await
        .unwrap()
}

async fn json_of(response: Response) -> Value {
    serde_json::from_str(&body_text(response).await).unwrap()
}

/// Every file under `dir`, so a test can see nothing was written.
fn files_in(dir: &std::path::Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .flat_map(|e| {
            let path = e.path();
            if path.is_dir() {
                files_in(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

#[tokio::test]
async fn a_comment_is_added_listed_and_removed() {
    let f = fixture(true, false);
    let mut changes = f.state.annotations_tx.subscribe();

    let added = send(
        &f.state,
        request(Method::POST, "notes.md", Some(&new_comment(&rev(NOTE)))),
    )
    .await;
    assert_eq!(added.status(), StatusCode::CREATED);
    let added = json_of(added).await;
    let annotation = &added["annotations"][0];
    assert_eq!(annotation["kind"], "comment");
    assert_eq!(annotation["quote"], "brown fox");
    assert_eq!(annotation["comment"], "say <b>why</b>");
    assert_eq!(annotation["status"], "anchored");
    assert_eq!(annotation["lines"], json!({ "start": 3, "end": 3 }));
    let at = NOTE.find("brown").unwrap();
    assert_eq!(annotation["utf16"], json!({ "start": at, "end": at + 9 }));
    assert!(changes.try_recv().is_ok(), "tabs hear of the change");

    let listed = json_of(send(&f.state, request(Method::GET, "notes.md", None)).await).await;
    assert_eq!(listed["annotations"], added["annotations"]);
    assert_eq!(listed["rev"], rev(NOTE));

    let id = annotation["id"].clone();
    let removed = send(
        &f.state,
        request(Method::DELETE, "notes.md", Some(&json!({ "ids": [id] }))),
    )
    .await;
    assert_eq!(removed.status(), StatusCode::OK);
    assert_eq!(json_of(removed).await["annotations"], json!([]));
    assert!(changes.try_recv().is_ok());

    let again = send(
        &f.state,
        request(Method::DELETE, "notes.md", Some(&json!({ "ids": [id] }))),
    )
    .await;
    assert_eq!(again.status(), StatusCode::OK);
    assert!(
        changes.try_recv().is_err(),
        "a removal that removed nothing stays quiet"
    );

    // The served file never changes, and the store holds the canonical path
    assert_eq!(
        std::fs::read_to_string(f.base.join("notes.md")).unwrap(),
        NOTE
    );
    assert_eq!(files_in(&f.base), vec![f.base.join("notes.md")]);
    let store = Store::new(&f.store_dir);
    assert!(store.state_file(&f.base.join("notes.md")).exists());
}

#[tokio::test]
async fn utf16_offsets_count_as_javascript_does() {
    let f = fixture(true, false);
    let text = "# Notes\n\n😀 é the fox\n";
    std::fs::write(f.base.join("notes.md"), text).unwrap();
    let mut body = new_comment(&rev(text));
    body["quote"] = json!("fox");
    body["prefix"] = json!("");
    body["suffix"] = json!("");
    let added = json_of(send(&f.state, request(Method::POST, "notes.md", Some(&body))).await).await;
    // 😀 is two UTF-16 units and é one, where they are four and two bytes
    let start = "# Notes\n\n😀 é the ".encode_utf16().count();
    assert_eq!(
        added["annotations"][0]["utf16"],
        json!({ "start": start, "end": start + 3 })
    );
}

#[tokio::test]
async fn annotations_are_refused_without_annotate() {
    let f = fixture(false, false);
    let body = new_comment(&rev(NOTE));
    for request in [
        request(Method::GET, "notes.md", None),
        request(Method::POST, "notes.md", Some(&body)),
        request(Method::DELETE, "notes.md", Some(&json!({ "ids": [1] }))),
    ] {
        assert_eq!(
            send(&f.state, request).await.status(),
            StatusCode::FORBIDDEN
        );
    }
    assert!(!f.store_dir.exists());
}

#[tokio::test]
async fn read_only_servers_still_take_annotations() {
    let f = fixture(true, true);
    let added = send(
        &f.state,
        request(Method::POST, "notes.md", Some(&new_comment(&rev(NOTE)))),
    )
    .await;
    assert_eq!(added.status(), StatusCode::CREATED);
    assert_eq!(
        std::fs::read_to_string(f.base.join("notes.md")).unwrap(),
        NOTE
    );
}

#[tokio::test]
async fn stdin_and_diff_servers_refuse_annotations() {
    let f = fixture(true, false);
    let stdin = Arc::new(AppState {
        source_file: None,
        ..Arc::into_inner(state_for(f.base.clone(), None, false)).unwrap()
    });
    let stdin = Arc::new(AppState {
        annotations: Some(Store::new(&f.store_dir)),
        ..Arc::into_inner(stdin).unwrap()
    });

    let old = f.base.join("old.md");
    std::fs::write(&old, "# Old\n").unwrap();
    let spec = crate::diff_input::DiffSpec::from_args(&[old, f.base.join("notes.md")]).unwrap();
    let source = DiffSource::open(spec, birta_core::diff::Layout::Auto).unwrap();
    let diff = Arc::new(AppState {
        diff: Some(source),
        source_file: Some(f.base.join("notes.md")),
        annotations: Some(Store::new(&f.store_dir)),
        ..Arc::into_inner(state_for(f.base.clone(), None, false)).unwrap()
    });

    for state in [&stdin, &diff] {
        let body = new_comment(&rev(NOTE));
        let added = send(state, request(Method::POST, "notes.md", Some(&body))).await;
        assert_eq!(added.status(), StatusCode::FORBIDDEN);
        let listed = send(state, request(Method::GET, "notes.md", None)).await;
        assert_eq!(listed.status(), StatusCode::FORBIDDEN);
    }
    assert!(!f.store_dir.exists());
}

#[tokio::test]
async fn static_pages_have_no_annotation_controls() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.md");
    std::fs::write(&file, NOTE).unwrap();
    let out = dir.path().join("out");
    let theme = crate::server::tests::github_theme();
    crate::static_export::export_bundle(
        &file,
        dir.path(),
        &out,
        &crate::static_export::BundleOptions {
            theme: &theme,
            custom_css: None,
            font_css: None,
            show_header: true,
            reading_mode: false,
            raw_mode: false,
            features: crate::render::Features::CLI,
            variant_explicit: false,
            keybindings_json: "{}",
            allow_hidden: false,
        },
    )
    .unwrap();
    let page = std::fs::read_to_string(out.join("notes.html")).unwrap();
    assert!(page.contains("var ANNOTATE = false;"));
}

#[tokio::test]
async fn pages_show_controls_only_for_markdown_with_annotate_on() {
    let f = fixture(true, false);
    std::fs::write(f.base.join("plain.txt"), "text\n").unwrap();
    let page = |state: Arc<AppState>, path: &'static str| async move {
        let request = axum::http::Request::builder()
            .uri(format!("/view/{path}"))
            .body(Body::empty())
            .unwrap();
        body_text(send(&state, request).await).await
    };
    assert!(
        page(f.state.clone(), "notes.md")
            .await
            .contains("var ANNOTATE = true;")
    );
    assert!(
        page(f.state.clone(), "plain.txt")
            .await
            .contains("var ANNOTATE = false;")
    );
    let off = fixture(false, false);
    assert!(
        page(off.state.clone(), "notes.md")
            .await
            .contains("var ANNOTATE = false;")
    );
}

#[tokio::test]
async fn a_foreign_host_or_origin_is_refused() {
    let f = fixture(true, false);
    let body = new_comment(&rev(NOTE));

    let mut rebound = request(Method::POST, "notes.md", Some(&body));
    rebound
        .headers_mut()
        .insert(header::HOST, "evil.example:4000".parse().unwrap());
    rebound
        .headers_mut()
        .insert(header::ORIGIN, "http://evil.example:4000".parse().unwrap());
    assert_eq!(
        send(&f.state, rebound).await.status(),
        StatusCode::FORBIDDEN
    );

    for origin in ["http://evil.example", "null"] {
        for method in [Method::GET, Method::POST, Method::DELETE] {
            let body = if method == Method::DELETE {
                json!({ "ids": [1] })
            } else {
                body.clone()
            };
            let mut cross = request(method.clone(), "notes.md", Some(&body));
            cross
                .headers_mut()
                .insert(header::ORIGIN, origin.parse().unwrap());
            assert_eq!(
                send(&f.state, cross).await.status(),
                StatusCode::FORBIDDEN,
                "{method} from Origin {origin}"
            );
        }
    }
    assert!(!f.store_dir.exists());
}

#[tokio::test]
async fn writes_must_be_json() {
    let f = fixture(true, false);
    let body = new_comment(&rev(NOTE)).to_string();
    for content_type in [
        None,
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
        Some("multipart/form-data; boundary=x"),
    ] {
        for method in [Method::POST, Method::DELETE] {
            let mut builder = axum::http::Request::builder()
                .method(method.clone())
                .uri("/api/annotations/notes.md")
                .header(header::HOST, "127.0.0.1:4000");
            if let Some(content_type) = content_type {
                builder = builder.header(header::CONTENT_TYPE, content_type);
            }
            let response = send(&f.state, builder.body(Body::from(body.clone())).unwrap()).await;
            assert_eq!(
                response.status(),
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{method} as {content_type:?}"
            );
        }
    }
    let mut charset = request(Method::POST, "notes.md", Some(&new_comment(&rev(NOTE))));
    charset.headers_mut().insert(
        header::CONTENT_TYPE,
        "application/json; charset=utf-8".parse().unwrap(),
    );
    assert_eq!(send(&f.state, charset).await.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn an_oversized_body_is_refused_unread() {
    let f = fixture(true, false);
    let mut body = new_comment(&rev(NOTE));
    body["comment"] = json!("x".repeat(super::BODY_LIMIT));
    let response = send(&f.state, request(Method::POST, "notes.md", Some(&body))).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(!f.store_dir.exists());
}

#[tokio::test]
async fn store_limits_come_back_as_refusals() {
    let f = fixture(true, false);
    let mut long = new_comment(&rev(NOTE));
    long["comment"] = json!("x".repeat(crate::annotations::MAX_COMMENT + 1));
    let response = send(&f.state, request(Method::POST, "notes.md", Some(&long))).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let mut empty = new_comment(&rev(NOTE));
    empty["comment"] = json!("  ");
    let response = send(&f.state, request(Method::POST, "notes.md", Some(&empty))).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let mut outside = new_comment(&rev(NOTE));
    outside["lines"] = json!({ "start": 90, "end": 99 });
    let response = send(&f.state, request(Method::POST, "notes.md", Some(&outside))).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let mut backwards = new_comment(&rev(NOTE));
    backwards["lines"] = json!({ "start": 3, "end": 2 });
    let response = send(
        &f.state,
        request(Method::POST, "notes.md", Some(&backwards)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_stale_page_gets_a_conflict_with_the_rev_now() {
    let f = fixture(true, false);
    let changed = "# Notes\n\nThe quick brown fox jumps.\n";
    std::fs::write(f.base.join("notes.md"), changed).unwrap();
    let response = send(
        &f.state,
        request(Method::POST, "notes.md", Some(&new_comment(&rev(NOTE)))),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_of(response).await["rev"], rev(changed));
}

#[tokio::test]
async fn only_markdown_birta_serves_can_be_annotated() {
    let f = fixture(true, false);
    let root = f.base.parent().unwrap();
    std::fs::write(root.join("outside.md"), NOTE).unwrap();
    std::fs::write(f.base.join("plain.txt"), NOTE).unwrap();
    std::fs::write(f.base.join(".hidden.md"), NOTE).unwrap();
    std::fs::create_dir(f.base.join(".git")).unwrap();
    std::fs::write(f.base.join(".git/notes.md"), NOTE).unwrap();
    std::fs::write(f.base.join(".env.md"), NOTE).unwrap();
    std::os::unix::fs::symlink(root.join("outside.md"), f.base.join("link.md")).unwrap();
    std::os::unix::fs::symlink(f.base.join("plain.txt"), f.base.join("text-link.md")).unwrap();
    std::fs::create_dir(f.base.join("folder.md")).unwrap();

    let outside = root.join("outside.md");
    let absolute = outside
        .to_str()
        .unwrap()
        .trim_start_matches('/')
        .to_string();
    let paths = [
        "../outside.md".to_string(),
        "sub/../../outside.md".to_string(),
        format!("/{absolute}"),
        "plain.txt".to_string(),
        ".hidden.md".to_string(),
        ".git/notes.md".to_string(),
        ".env.md".to_string(),
        "link.md".to_string(),
        "text-link.md".to_string(),
        "missing.md".to_string(),
        "folder.md".to_string(),
    ];
    let body = new_comment(&rev(NOTE));
    for path in &paths {
        let uri_path = path.replace('/', "%2F");
        for (method, path) in [
            (Method::POST, path.as_str()),
            (Method::POST, uri_path.as_str()),
        ] {
            let response = send(&f.state, request(method, path, Some(&body))).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
        let listed = send(&f.state, request(Method::GET, path, None)).await;
        assert_eq!(listed.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let store = Store::new(&f.store_dir);
    assert_eq!(
        store.files().unwrap().0,
        Vec::new(),
        "nothing was annotated"
    );
}

#[tokio::test]
async fn a_subfolder_note_is_keyed_by_its_canonical_path() {
    let f = fixture(true, false);
    std::fs::create_dir(f.base.join("sub")).unwrap();
    std::fs::write(f.base.join("sub/deep.md"), NOTE).unwrap();
    let body = new_comment(&rev(NOTE));
    let response = send(
        &f.state,
        request(Method::POST, "sub/../sub/deep.md", Some(&body)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let store = Store::new(&f.store_dir);
    let note = store.state(&f.base.join("sub/deep.md")).unwrap().unwrap();
    assert_eq!(note.annotations.len(), 1);
}

#[tokio::test]
async fn a_bad_removal_is_refused() {
    let f = fixture(true, false);
    for body in [json!({ "ids": [] }), json!({ "ids": "1" }), json!({})] {
        let response = send(&f.state, request(Method::DELETE, "notes.md", Some(&body))).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
    }
    let many: Vec<u64> = (0..=crate::annotations::MAX_PER_FILE as u64).collect();
    let response = send(
        &f.state,
        request(Method::DELETE, "notes.md", Some(&json!({ "ids": many }))),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_store_watch_hears_a_clear_from_outside() {
    let f = fixture(true, false);
    let store = Store::new(&f.store_dir);
    let _watch = crate::watcher::watch_annotations(&store, f.state.annotations_tx.clone()).unwrap();
    let mut changes = f.state.annotations_tx.subscribe();
    let body = new_comment(&rev(NOTE));
    let added = send(&f.state, request(Method::POST, "notes.md", Some(&body))).await;
    assert_eq!(added.status(), StatusCode::CREATED);
    // The route's own announcement, then whatever the watch heard of the same write
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    while changes.try_recv().is_ok() {}

    store.clear(&f.base.join("notes.md"), None).unwrap();
    let heard = tokio::time::timeout(std::time::Duration::from_secs(5), changes.recv()).await;
    assert!(
        heard.is_ok(),
        "the watch announces a clear made by another process"
    );
}

#[test]
fn context_is_cut_by_characters() {
    assert_eq!(super::last_chars("héllo", 3), "llo");
    assert_eq!(super::last_chars("héllo", 4), "éllo");
    assert_eq!(super::last_chars("hi", 9), "hi");
    assert_eq!(super::last_chars("hi", 0), "");
    assert_eq!(super::first_chars("héllo", 2), "hé");
    assert_eq!(super::first_chars("hi", 9), "hi");
}

#[tokio::test]
async fn a_listing_follows_the_file_as_it_is_now() {
    let f = fixture(true, false);
    let added = send(
        &f.state,
        request(Method::POST, "notes.md", Some(&new_comment(&rev(NOTE)))),
    )
    .await;
    assert_eq!(added.status(), StatusCode::CREATED);

    let edited = format!("# Notes\n\n😀 new line\n{}", &NOTE["# Notes\n".len()..]);
    std::fs::write(f.base.join("notes.md"), &edited).unwrap();
    let listed = json_of(send(&f.state, request(Method::GET, "notes.md", None)).await).await;
    let annotation = &listed["annotations"][0];
    assert_eq!(annotation["status"], "moved");
    assert_eq!(annotation["lines"], json!({ "start": 5, "end": 5 }));
    let start = edited[..edited.find("brown").unwrap()]
        .encode_utf16()
        .count();
    assert_eq!(
        annotation["utf16"],
        json!({ "start": start, "end": start + 9 })
    );
    assert_eq!(listed["rev"], rev(&edited));

    // A file that is no longer UTF-8 leaves its annotations listed, tied to nothing
    std::fs::write(f.base.join("notes.md"), b"# Notes\n\n\xff\xfe\n").unwrap();
    let listed = json_of(send(&f.state, request(Method::GET, "notes.md", None)).await).await;
    assert_eq!(listed["rev"], Value::Null);
    let annotation = &listed["annotations"][0];
    assert_eq!(annotation["status"], "orphaned");
    assert_eq!(annotation["utf16"], Value::Null);
    assert_eq!(annotation["lines"], Value::Null);
}

#[tokio::test]
async fn the_page_cannot_make_a_note() {
    let f = fixture(true, false);
    let mut note = new_comment(&rev(NOTE));
    note["kind"] = json!("note");
    let refused = send(&f.state, request(Method::POST, "notes.md", Some(&note))).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(files_in(&f.store_dir).is_empty());
}

#[tokio::test]
async fn notes_are_listed_with_their_kind_and_deleted_text() {
    let f = fixture(true, false);
    let file = f.base.join("notes.md");
    let store = Store::new(&f.store_dir);
    let at = NOTE.find("quick").unwrap();
    store
        .add_notes(
            &file,
            NOTE,
            &[crate::annotations::NewNote {
                range: at..at + 5,
                comment: "why".into(),
                whole_lines: false,
                removed: Some("very".into()),
            }],
        )
        .unwrap();
    let listed = json_of(send(&f.state, request(Method::GET, "notes.md", None)).await).await;
    let note = &listed["annotations"][0];
    assert_eq!(note["kind"], "note");
    assert_eq!(note["quote"], "quick");
    assert_eq!(note["removed"], "very");
    assert_eq!(note["utf16"], json!({ "start": at, "end": at + 5 }));

    // The page dismisses a note as it removes any annotation
    let id = note["id"].as_u64().unwrap();
    let body = json!({ "ids": [id] });
    let dismissed = send(&f.state, request(Method::DELETE, "notes.md", Some(&body))).await;
    assert_eq!(dismissed.status(), StatusCode::OK);
    assert_eq!(json_of(dismissed).await["annotations"], json!([]));
}

#[tokio::test]
async fn the_page_cannot_post_an_unknown_kind() {
    let f = fixture(true, false);
    let mut other = new_comment(&rev(NOTE));
    other["kind"] = json!("question");
    let refused = send(&f.state, request(Method::POST, "notes.md", Some(&other))).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    assert!(files_in(&f.store_dir).is_empty());
}
