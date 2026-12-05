//! The viewer's annotation routes: `GET`, `POST` and `DELETE /api/annotations/{path}`.
//!
//! They take annotations only on markdown files birta serves from disk, keyed by the file's
//! canonical path, and write only to the annotation store. The router puts them behind the
//! cross-origin and Host checks; writes must also be `application/json`, which a cross-site
//! form can't send and a cross-site script can't send without a preflight birta never answers.

use std::path::{Path as StdPath, PathBuf};
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use birta_core::locate::Selection;

use crate::annotations::{self, Error, Kind, Request, Store};
use crate::render::{self, Style};
use crate::server::{AppState, resolve_safe_path};

/// Most bytes in a request body: a full comment and quote with room for JSON escaping.
pub(crate) const BODY_LIMIT: usize = 64 * 1024;
/// Characters of rendered context kept on each side of a selection; `locate` reads fewer.
const CONTEXT_CHARS: usize = 256;
/// Most ids one `DELETE` may name.
const MAX_IDS: usize = annotations::MAX_PER_FILE;

/// A new annotation, as the page sends it.
#[derive(Deserialize)]
struct NewAnnotation {
    kind: Kind,
    #[serde(default)]
    comment: String,
    lines: Lines,
    quote: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    suffix: String,
    rev: String,
}

#[derive(Deserialize)]
struct Lines {
    start: usize,
    end: usize,
}

#[derive(Deserialize)]
struct Removal {
    ids: Vec<u64>,
}

/// The annotations on a file, re-anchored in it as it is now.
pub(crate) async fn list(Path(path): Path<String>, State(state): State<Arc<AppState>>) -> Response {
    let (store, file) = match target(&state, &path).await {
        Ok(target) => target,
        Err(refused) => return refused.into_response(),
    };
    blocking(move || listing(&store, &file)).await
}

/// Annotates the text the page selected.
pub(crate) async fn add(
    Path(path): Path<String>,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (store, file) = match target(&state, &path).await {
        Ok(target) => target,
        Err(refused) => return refused.into_response(),
    };
    let new: NewAnnotation = match json_body(&headers, body).await {
        Ok(new) => new,
        Err(refused) => return refused.into_response(),
    };
    match new.kind {
        Kind::Comment | Kind::Delete => {}
        Kind::Note => {
            return refusal(
                StatusCode::FORBIDDEN,
                "notes are made from the command line only",
            );
        }
        Kind::Other(_) => {
            return refusal(StatusCode::BAD_REQUEST, "not a valid annotation request");
        }
    }
    if new.lines.start == 0 || new.lines.end < new.lines.start {
        return refusal(
            StatusCode::BAD_REQUEST,
            "the selection's lines are not valid",
        );
    }
    let features = state.features;
    let response = blocking(move || {
        let Some(source) = render::read_markdown(&file).map_err(Error::Io)? else {
            return Ok(refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "the file is not UTF-8 or too large to annotate",
            ));
        };
        let prefix = last_chars(&new.prefix, CONTEXT_CHARS);
        let suffix = first_chars(&new.suffix, CONTEXT_CHARS);
        let opts = render::render_options(Style::new(None, features), None);
        let request = Request {
            kind: new.kind,
            comment: &new.comment,
            selection: Selection {
                lines: new.lines.start..=new.lines.end,
                quote: &new.quote,
                prefix,
                suffix,
            },
            rev: &new.rev,
        };
        store.add(&file, &source, &opts, &request)?;
        listing(&store, &file).map(|mut response| {
            *response.status_mut() = StatusCode::CREATED;
            response
        })
    })
    .await;
    announce(&state, &response);
    response
}

/// Removes the annotations with the given ids.
pub(crate) async fn remove(
    Path(path): Path<String>,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (store, file) = match target(&state, &path).await {
        Ok(target) => target,
        Err(refused) => return refused.into_response(),
    };
    let removal: Removal = match json_body(&headers, body).await {
        Ok(removal) => removal,
        Err(refused) => return refused.into_response(),
    };
    if removal.ids.is_empty() || removal.ids.len() > MAX_IDS {
        let message = format!("name between 1 and {MAX_IDS} annotation ids");
        return refusal(StatusCode::BAD_REQUEST, &message);
    }
    // A removal that matched nothing changed nothing, so the other tabs needn't hear of it
    let changed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cleared = Arc::clone(&changed);
    let response = blocking(move || {
        let done = store.clear(&file, Some(&removal.ids))?;
        cleared.store(
            !done.cleared.is_empty(),
            std::sync::atomic::Ordering::Relaxed,
        );
        listing(&store, &file)
    })
    .await;
    if changed.load(std::sync::atomic::Ordering::Relaxed) {
        announce(&state, &response);
    }
    response
}

/// The store and the canonical markdown file `relpath` names, or the refusal to send.
async fn target(state: &AppState, relpath: &str) -> Result<(Store, PathBuf), Refusal> {
    let store = match &state.annotations {
        Some(store) if state.diff.is_none() && state.source_file.is_some() => store.clone(),
        _ => {
            return Err(Refusal(
                StatusCode::FORBIDDEN,
                "annotations are off: start birta with --annotate",
            ));
        }
    };
    let not_served = || Refusal(StatusCode::NOT_FOUND, "not a markdown file birta serves");
    let canonical = resolve_safe_path(state, relpath)
        .await
        .map_err(|_| not_served())?;
    let markdown = render::is_md_path(relpath) && render::is_md_path(&canonical.to_string_lossy());
    let is_file = tokio::fs::metadata(&canonical)
        .await
        .is_ok_and(|m| m.is_file());
    if !markdown || !is_file {
        return Err(not_served());
    }
    Ok((store, canonical))
}

/// The body as `T`, once it is checked to be JSON within [`BODY_LIMIT`].
async fn json_body<T: serde::de::DeserializeOwned>(
    headers: &HeaderMap,
    body: Body,
) -> Result<T, Refusal> {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
    if !is_json {
        return Err(Refusal(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "send application/json",
        ));
    }
    let bytes: Bytes = axum::body::to_bytes(body, BODY_LIMIT)
        .await
        .map_err(|_| Refusal(StatusCode::PAYLOAD_TOO_LARGE, "the request is too large"))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| Refusal(StatusCode::BAD_REQUEST, "not a valid annotation request"))
}

/// Runs store work off the runtime: it locks a file and may wait for another process.
async fn blocking(work: impl FnOnce() -> Result<Response, Error> + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(response)) => response,
        Ok(Err(e)) => error_response(e),
        Err(_) => refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            "annotation request failed",
        ),
    }
}

/// Tells every tab, this one included, that the annotations changed.
fn announce(state: &AppState, response: &Response) {
    if response.status().is_success() {
        let _ = state.annotations_tx.send(());
    }
}

/// The annotations on `file`, re-anchored in the file as it is now.
fn listing(store: &Store, file: &StdPath) -> Result<Response, Error> {
    let source = render::read_markdown(file).ok().flatten();
    let rev = source
        .as_deref()
        .map(|s| crate::write::rev_of(s.as_bytes()));
    let state = store.state(file)?;
    let stored = state
        .as_ref()
        .map_or(&[][..], |state| &state.annotations[..]);
    let anchors = annotations::reanchor_all(stored, source.as_deref(), rev.as_deref());
    // The page finds raw-view text by UTF-16 offsets, as JavaScript strings count
    let bytes: Vec<usize> = anchors
        .iter()
        .filter_map(|anchor| anchor.range)
        .flat_map(|range| [range.start, range.end])
        .collect();
    let units = source
        .as_deref()
        .map(|s| utf16_offsets(s, bytes))
        .unwrap_or_default();
    let annotations: Vec<_> = stored
        .iter()
        .zip(&anchors)
        .map(|(a, anchor)| {
            let utf16 = anchor
                .range
                .map(|range| json!({ "start": units[&range.start], "end": units[&range.end] }));
            json!({
                "id": a.id,
                "kind": a.kind,
                "comment": a.comment,
                "status": anchor.status,
                "lines": anchor.lines,
                "utf16": utf16,
                "quote": a.quote,
                "rendered_quote": a.rendered_quote,
                "approximate": a.approximate,
                "created": a.created,
                "removed": a.removed,
            })
        })
        .collect();
    Ok(axum::Json(json!({ "rev": rev, "annotations": annotations })).into_response())
}

/// The UTF-16 offset of each byte offset in `bytes`, all on character boundaries of `source`,
/// in one pass over it.
fn utf16_offsets(source: &str, mut bytes: Vec<usize>) -> std::collections::HashMap<usize, usize> {
    bytes.sort_unstable();
    bytes.dedup();
    let mut offsets = std::collections::HashMap::with_capacity(bytes.len());
    let (mut byte, mut unit) = (0, 0);
    for at in bytes {
        unit += source[byte..at].encode_utf16().count();
        byte = at;
        offsets.insert(at, unit);
    }
    offsets
}

fn error_response(e: Error) -> Response {
    let status = match &e {
        Error::Changed { rev } => {
            let body = json!({ "error": e.to_string(), "rev": rev });
            return (StatusCode::CONFLICT, axum::Json(body)).into_response();
        }
        Error::BadPath
        | Error::BadSelection
        | Error::EmptyComment
        | Error::NoteFromPage
        | Error::UnknownKind
        | Error::NoSuchId(_)
        | Error::NotANote(_)
        | Error::NoSnapshot => StatusCode::BAD_REQUEST,
        Error::TooLarge { .. } | Error::FileFull => StatusCode::PAYLOAD_TOO_LARGE,
        Error::Full => StatusCode::INSUFFICIENT_STORAGE,
        Error::Corrupt { .. } | Error::Io(_) | Error::NoStateDir => {
            // The details name paths in the user's home, so they go to the log, not the page
            eprintln!("birta: annotation request failed: {e}");
            return refusal(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the annotation store could not be read or written; see birta's log",
            );
        }
    };
    refusal(status, &e.to_string())
}

/// A request turned away before any store work, with the reason the page shows.
struct Refusal(StatusCode, &'static str);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        refusal(self.0, self.1)
    }
}

fn refusal(status: StatusCode, message: &str) -> Response {
    (status, axum::Json(json!({ "error": message }))).into_response()
}

fn last_chars(text: &str, n: usize) -> &str {
    let skip = text.chars().count().saturating_sub(n);
    text.char_indices()
        .nth(skip)
        .map_or("", |(at, _)| &text[at..])
}

fn first_chars(text: &str, n: usize) -> &str {
    text.char_indices()
        .nth(n)
        .map_or(text, |(at, _)| &text[..at])
}

#[cfg(test)]
mod tests;
