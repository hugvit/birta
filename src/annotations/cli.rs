//! `birta --annotations [FILE] [--json]`, with `--clear[=IDS]`, `--snapshot`, `--note-changes`,
//! `--note-comment` or `--note`.

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};

use super::{
    Anchor, Annotation, Approx, Error, FileState, Kind, MAX_QUOTE, NewNote, Span, Status, Store,
    Unplaced, VERSION, Why, changed_notes, reanchor,
};
use crate::render::TEXT_LIMIT;
use crate::write::rev_of;

/// Most bytes of `--note-comment -` input.
const MAX_STDIN: u64 = 1024 * 1024;

/// What `birta --annotations FILE` does before it prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Only list.
    List,
    Clear(Clear),
    /// Keep the file's text for `NoteChanges`.
    Snapshot,
    /// A note on each block changed since the snapshot, or since a git revision.
    NoteChanges {
        since: Option<String>,
    },
    /// Set notes' comments, by id.
    NoteComment(Vec<(u64, String)>),
    /// One note on the text `target` names.
    Note {
        target: Target,
        comment: String,
    },
}

/// The text a hand-placed note marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// This text: its only match, or its `occurrence`th (1-based).
    Quote {
        text: String,
        occurrence: Option<usize>,
    },
    /// Byte offsets, end exclusive.
    Range(Span),
    /// Whole lines, 1-based and inclusive.
    Lines(Span),
}

/// Parses `--note-comment`'s values: `ID TEXT`, or `-` to read a JSON list of
/// `{"id": 3, "comment": "…"}` from `stdin`.
pub fn parse_comments(values: &[String], stdin: impl Read) -> anyhow::Result<Vec<(u64, String)>> {
    match values {
        [id, comment] => Ok(vec![(parse_id(id)?, comment.clone())]),
        [dash] if dash == "-" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Item {
                id: u64,
                comment: String,
            }
            let mut bytes = Vec::new();
            stdin.take(MAX_STDIN + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_STDIN {
                bail!("--note-comment -: the input is over {MAX_STDIN} bytes");
            }
            let items: Vec<Item> = serde_json::from_slice(&bytes).context(
                "--note-comment -: expected a JSON list like [{\"id\": 3, \"comment\": \"why\"}]",
            )?;
            if items.is_empty() {
                bail!("--note-comment -: the list is empty");
            }
            Ok(items.into_iter().map(|i| (i.id, i.comment)).collect())
        }
        _ => bail!("--note-comment takes ID TEXT, or - to read a JSON list from stdin"),
    }
}

/// Parses `--lines`: `12` or `12-14`, 1-based and inclusive.
pub fn parse_lines(value: &str) -> anyhow::Result<Span> {
    let bad = || anyhow!("--lines: expected A-B or A, 1-based, e.g. 12-14: {value:?}");
    let (start, end) = value.split_once('-').unwrap_or((value, value));
    let start: usize = start.trim().parse().map_err(|_| bad())?;
    let end: usize = end.trim().parse().map_err(|_| bad())?;
    if start == 0 || end < start {
        return Err(bad());
    }
    Ok(Span { start, end })
}

/// Parses `--range`: `START-END`, byte offsets, end exclusive.
pub fn parse_range(value: &str) -> anyhow::Result<Span> {
    let bad = || anyhow!("--range: expected START-END byte offsets, e.g. 120-131: {value:?}");
    let (start, end) = value.split_once('-').ok_or_else(bad)?;
    let start: usize = start.trim().parse().map_err(|_| bad())?;
    let end: usize = end.trim().parse().map_err(|_| bad())?;
    if end <= start {
        return Err(bad());
    }
    Ok(Span { start, end })
}

fn parse_id(id: &str) -> anyhow::Result<u64> {
    id.trim()
        .trim_start_matches('#')
        .parse()
        .with_context(|| format!("not an annotation id: {id:?}"))
}

/// What to clear: every annotation, or only these ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clear {
    All,
    Ids(Vec<u64>),
}

impl Clear {
    /// Parses `--clear`'s value: none for all, else ids separated by commas (`3,4` or `#3,#4`).
    pub fn parse(value: Option<&str>) -> anyhow::Result<Self> {
        let Some(value) = value else {
            return Ok(Clear::All);
        };
        let ids = value
            .split(',')
            .map(|id| {
                let id = id.trim();
                id.trim_start_matches('#')
                    .parse::<u64>()
                    .with_context(|| format!("--clear: not an annotation id: {id:?}"))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Clear::Ids(ids))
    }
}

/// Runs the command against `store`, writing the listing to `out` and notes to `err`.
pub fn run(
    store: &Store,
    file: Option<&Path>,
    json: bool,
    action: Action,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> anyhow::Result<()> {
    if let Err(e) = store.prune() {
        writeln!(err, "birta: pruning old annotation files: {e}")?;
    }
    let Some(file) = file else {
        match action {
            Action::List => return list_all(store, json, out, err),
            Action::Clear(_) => bail!("--clear needs a FILE: birta --annotations FILE --clear"),
            _ => bail!("this needs a FILE: birta --annotations FILE ..."),
        }
    };
    let path = target(file)?;
    let clear = match action {
        Action::List => None,
        Action::Clear(clear) => Some(clear),
        Action::Snapshot => return snapshot(store, &path, json, out, err),
        Action::NoteChanges { since } => {
            return note_changes(store, &path, since.as_deref(), json, out, err);
        }
        Action::NoteComment(comments) => {
            let source = read_source(&path);
            let done = store.comment_notes(&path, &comments)?;
            return print_notes(&path, source.as_deref(), &done, None, json, out);
        }
        Action::Note { target, comment } => {
            return note(store, &path, &target, comment, json, out);
        }
    };
    if let Some(clear) = clear {
        let ids = match &clear {
            Clear::All => None,
            Clear::Ids(ids) => Some(ids.as_slice()),
        };
        let done = store.clear(&path, ids)?;
        if !done.cleared.is_empty() {
            writeln!(err, "birta: cleared {}", ids_list(&done.cleared))?;
        }
        if !done.missing.is_empty() {
            writeln!(
                err,
                "birta: no annotation {} on {}",
                ids_list(&done.missing),
                path.display()
            )?;
        }
    }
    list_one(store, &path, json, out, err)
}

/// The canonical path of `file`, or for a file that's gone, its absolute path with `.` and `..`
/// resolved, so annotations on a moved or deleted file can still be listed and cleared.
fn target(file: &Path) -> anyhow::Result<PathBuf> {
    if let Ok(path) = file.canonicalize() {
        return Ok(path);
    }
    let absolute = std::env::current_dir()?.join(file);
    let mut path = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::ParentDir => {
                path.pop();
            }
            Component::CurDir => {}
            other => path.push(other),
        }
    }
    // A folder that's still there resolves, so /tmp/x.md and /private/tmp/x.md agree
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(parent) = parent.canonicalize()
    {
        return Ok(parent.join(name));
    }
    Ok(path)
}

fn ids_list(ids: &[u64]) -> String {
    ids.iter()
        .map(|id| format!("#{id}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Serialize)]
struct AllJson {
    version: u32,
    files: Vec<FileSummaryJson>,
}

#[derive(Serialize)]
struct FileSummaryJson {
    path: PathBuf,
    count: usize,
    exists: bool,
}

fn list_all(
    store: &Store,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> anyhow::Result<()> {
    let (annotated, unreadable) = store.files()?;
    for e in unreadable {
        writeln!(err, "birta: {e}")?;
    }
    if json {
        let files = annotated
            .into_iter()
            .map(|n| FileSummaryJson {
                exists: n.path.exists(),
                path: n.path,
                count: n.count,
            })
            .collect();
        serde_json::to_writer_pretty(
            &mut *out,
            &AllJson {
                version: VERSION,
                files,
            },
        )?;
        writeln!(out)?;
        return Ok(());
    }
    if annotated.is_empty() {
        writeln!(err, "birta: no annotated files")?;
    }
    for file in annotated {
        let missing = if file.path.exists() {
            ""
        } else {
            "  (missing)"
        };
        writeln!(
            out,
            "{:>4}  {}{missing}",
            file.count,
            shown(&file.path.to_string_lossy(), usize::MAX)
        )?;
    }
    Ok(())
}

#[derive(Serialize)]
struct FileJson<'a> {
    version: u32,
    path: &'a Path,
    exists: bool,
    /// The file's revision now; `null` when it is gone or unreadable.
    rev: Option<&'a str>,
    annotations: Vec<AnnotationJson<'a>>,
}

#[derive(Serialize)]
struct AnnotationJson<'a> {
    id: u64,
    kind: &'a Kind,
    comment: &'a str,
    status: Status,
    range: Option<Span>,
    lines: Option<Span>,
    quote: &'a str,
    prefix: &'a str,
    suffix: &'a str,
    rendered_quote: &'a str,
    approximate: Option<&'a Approx>,
    annotated_rev: &'a str,
    created: u64,
    removed: Option<&'a str>,
}

fn annotation_json<'a>(a: &'a Annotation, at: &Anchor) -> AnnotationJson<'a> {
    AnnotationJson {
        id: a.id,
        kind: &a.kind,
        comment: &a.comment,
        status: at.status,
        range: at.range,
        lines: at.lines,
        quote: &a.quote,
        prefix: &a.prefix,
        suffix: &a.suffix,
        rendered_quote: &a.rendered_quote,
        approximate: a.approximate.as_ref(),
        annotated_rev: &a.rev,
        created: a.created,
        removed: a.removed.as_deref(),
    }
}

fn list_one(
    store: &Store,
    path: &Path,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> anyhow::Result<()> {
    let state = store.state(path)?;
    let source = read_source(path);
    let rev = source.as_deref().map(|s| rev_of(s.as_bytes()));
    let annotations: &[Annotation] = state.as_ref().map_or(&[], |n: &FileState| &n.annotations);
    let anchored: Vec<(&Annotation, Anchor)> = annotations
        .iter()
        .map(|a| (a, reanchor(a, source.as_deref(), rev.as_deref())))
        .collect();

    if json {
        let file = FileJson {
            version: VERSION,
            path,
            exists: path.exists(),
            rev: rev.as_deref(),
            annotations: anchored
                .iter()
                .map(|(a, at)| annotation_json(a, at))
                .collect(),
        };
        serde_json::to_writer_pretty(&mut *out, &file)?;
        writeln!(out)?;
        return Ok(());
    }

    if anchored.is_empty() {
        writeln!(err, "birta: no annotations on {}", path.display())?;
    } else if source.is_none() {
        writeln!(
            err,
            "birta: {} is missing or unreadable; every annotation is orphaned",
            path.display()
        )?;
    }
    for (a, at) in anchored {
        writeln!(out, "{}", listing_line(a, &at))?;
    }
    Ok(())
}

/// One annotation as the text listing shows it.
fn listing_line(a: &Annotation, at: &Anchor) -> String {
    let kind = match &a.kind {
        Kind::Other(kind) => format!("{} (unknown kind)", shown(kind, 20)),
        kind => kind.as_str().to_string(),
    };
    let place = match (at.status, at.lines) {
        (Status::Orphaned, _) | (_, None) => "orphaned".to_string(),
        (_, Some(lines)) => lines_label(lines),
    };
    let quote = if a.quote.is_empty() {
        &a.rendered_quote
    } else {
        &a.quote
    };
    let mut line = format!("#{} [{kind}] {place} \"{}\"", a.id, shown(quote, 60));
    if let Some(removed) = &a.removed {
        line.push_str(&format!(" (after deleting \"{}\")", shown(removed, 60)));
    }
    if !a.comment.is_empty() {
        line.push_str(&format!(" → \"{}\"", shown(&a.comment, 80)));
    }
    if a.approximate.is_some() && at.status != Status::Orphaned {
        line.push_str(" (whole lines)");
    }
    line
}

fn snapshot(
    store: &Store,
    path: &Path,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> anyhow::Result<()> {
    let source = current(path)?;
    let rev = store.snapshot(path, &source)?;
    if json {
        let shown = serde_json::json!({ "version": VERSION, "path": path, "rev": rev });
        serde_json::to_writer_pretty(&mut *out, &shown)?;
        writeln!(out)?;
    } else {
        writeln!(
            err,
            "birta: kept a snapshot of {}; after editing, --note-changes marks what changed",
            path.display()
        )?;
    }
    Ok(())
}

fn note_changes(
    store: &Store,
    path: &Path,
    since: Option<&str>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> anyhow::Result<()> {
    let source = current(path)?;
    let old = match since {
        Some(rev) => crate::diff_input::text_at_revision(rev, path)?,
        None => store.read_snapshot(path).map_err(|e| match e {
            Error::NoSnapshot => anyhow!(
                "no snapshot of {}: run birta --annotations FILE --snapshot before editing, \
                 or compare with a commit: --note-changes --since REV",
                path.display()
            ),
            e => e.into(),
        })?,
    };
    let (mut notes, unplaced) = changed_notes(&old, &source);

    // A block an open note already marks gets no second one, so a rerun adds nothing
    let rev = rev_of(source.as_bytes());
    let state = store.state(path)?;
    let marked: Vec<(Span, Option<&str>)> = state
        .iter()
        .flat_map(|n| &n.annotations)
        .filter(|a| a.kind == Kind::Note)
        .filter_map(|a| {
            let at = reanchor(a, Some(&source), Some(&rev));
            Some((at.range?, a.removed.as_deref()))
        })
        .collect();
    notes.retain(|n| {
        let span = Span {
            start: n.range.start,
            end: n.range.end,
        };
        !marked.contains(&(span, n.removed.as_deref()))
    });

    let made = if notes.is_empty() {
        Vec::new()
    } else {
        store
            .add_notes(path, &source, &notes)
            .map_err(|e| match e {
                Error::FileFull => anyhow!(
                    "found {} changes, more notes than {} can hold ({} per file, or {} MiB); \
                 none were added: mark the ones that matter with --note --quote",
                    notes.len(),
                    path.display(),
                    super::MAX_PER_FILE,
                    super::MAX_STATE_FILE / 1024 / 1024
                ),
                e => e.into(),
            })?
    };
    if !json {
        for u in &unplaced {
            let lines = lines_label(u.lines);
            match u.why {
                Why::Deleted => writeln!(
                    err,
                    "birta: no note for the deleted old {lines}: no text is left to mark"
                )?,
                Why::TooLong => writeln!(
                    err,
                    "birta: no note for {lines}: its text is over {} KiB without a line break",
                    MAX_QUOTE / 1024
                )?,
            }
        }
        if made.is_empty() && unplaced.is_empty() {
            writeln!(err, "birta: no new changes to note in {}", path.display())?;
        }
    }
    print_notes(path, Some(&source), &made, Some(&unplaced), json, out)
}

fn note(
    store: &Store,
    path: &Path,
    target: &Target,
    comment: String,
    json: bool,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let source = current(path)?;
    let range = match target {
        Target::Quote { text, occurrence } => {
            let found: Vec<usize> = super::anchor::find_all(&source, text).collect();
            match (found.as_slice(), occurrence) {
                ([], _) => bail!("--quote is not in {}", path.display()),
                (_, Some(n)) => {
                    let at = n
                        .checked_sub(1)
                        .and_then(|i| found.get(i))
                        .with_context(|| {
                            format!("--occurrence {n}: the text appears {} times", found.len())
                        })?;
                    *at..at + text.len()
                }
                ([at], None) => *at..at + text.len(),
                (_, None) => bail!(
                    "--quote appears {} times: pick one with --occurrence N (1-{0}), or quote more",
                    found.len()
                ),
            }
        }
        Target::Range(span) => {
            if source.get(span.start..span.end).is_none() {
                bail!(
                    "--range {}-{}: not whole characters within the file's {} bytes",
                    span.start,
                    span.end,
                    source.len()
                );
            }
            span.start..span.end
        }
        Target::Lines(lines) => {
            let starts = super::anchor::line_starts(&source);
            let count = starts.len() - usize::from(source.ends_with('\n'));
            if lines.end > count {
                bail!(
                    "--lines {}: the file has {count} lines",
                    lines_label(*lines)
                );
            }
            let start = starts[lines.start - 1];
            let end = starts.get(lines.end).map_or(source.len(), |&next| next - 1);
            let end = end - usize::from(source[..end].ends_with('\r'));
            start..end
        }
    };
    let new = NewNote {
        range,
        comment,
        whole_lines: matches!(target, Target::Lines(_)),
        removed: None,
    };
    let made = store
        .add_notes(path, &source, &[new])
        .map_err(|e| match e {
            Error::BadSelection => anyhow!("there is no text to mark there"),
            e => e.into(),
        })?;
    print_notes(path, Some(&source), &made, None, json, out)
}

#[derive(Serialize)]
struct NotesJson<'a> {
    version: u32,
    path: &'a Path,
    rev: Option<String>,
    notes: Vec<AnnotationJson<'a>>,
    /// Changes `--note-changes` found but couldn't mark.
    #[serde(skip_serializing_if = "Option::is_none")]
    unplaced: Option<&'a [Unplaced]>,
}

/// Prints the notes just made or changed, as the listing shows them.
fn print_notes(
    path: &Path,
    source: Option<&str>,
    notes: &[Annotation],
    unplaced: Option<&[Unplaced]>,
    json: bool,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let rev = source.map(|s| rev_of(s.as_bytes()));
    let anchored: Vec<(&Annotation, Anchor)> = notes
        .iter()
        .map(|a| (a, reanchor(a, source, rev.as_deref())))
        .collect();
    if json {
        let shown = NotesJson {
            version: VERSION,
            path,
            notes: anchored
                .iter()
                .map(|(a, at)| annotation_json(a, at))
                .collect(),
            rev,
            unplaced,
        };
        serde_json::to_writer_pretty(&mut *out, &shown)?;
        writeln!(out)?;
        return Ok(());
    }
    for (a, at) in anchored {
        writeln!(out, "{}", listing_line(a, &at))?;
    }
    Ok(())
}

/// The file's text, or why it can't be read.
fn current(path: &Path) -> anyhow::Result<String> {
    read_source(path).ok_or_else(|| {
        anyhow!(
            "cannot read {}: it is missing, not UTF-8, or over {} MiB",
            path.display(),
            TEXT_LIMIT / 1024 / 1024
        )
    })
}

fn lines_label(lines: Span) -> String {
    if lines.start == lines.end {
        format!("L{}", lines.start)
    } else {
        format!("L{}-{}", lines.start, lines.end)
    }
}

/// The file's text, when it is a UTF-8 file within birta's size limit.
fn read_source(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > TEXT_LIMIT {
        return None;
    }
    String::from_utf8(std::fs::read(path).ok()?).ok()
}

/// `text` safe for a terminal, cut to `max` characters: annotation text is untrusted, so
/// control characters (escape sequences, new lines) are shown escaped.
fn shown(text: &str, max: usize) -> String {
    let mut shown = String::new();
    for (i, c) in text.chars().enumerate() {
        if i == max {
            shown.push('…');
            break;
        }
        if c.is_control() || is_bidi_control(c) {
            shown.extend(c.escape_default());
        } else {
            shown.push(c);
        }
    }
    shown
}

/// Characters that reorder the text around them in a terminal.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_escapes_terminal_controls() {
        assert_eq!(shown("a\x1b[31mb\nc", 80), "a\\u{1b}[31mb\\nc");
        assert_eq!(shown("x\u{202e}y", 80), "x\\u{202e}y");
        assert_eq!(shown("abcdef", 3), "abc…");
    }

    #[test]
    fn clear_parses_ids() {
        assert_eq!(Clear::parse(None).unwrap(), Clear::All);
        assert_eq!(Clear::parse(Some("3, #4")).unwrap(), Clear::Ids(vec![3, 4]));
        assert!(Clear::parse(Some("")).is_err());
        assert!(Clear::parse(Some("3,x")).is_err());
    }

    #[test]
    fn target_resolves_a_missing_file_lexically() {
        let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert_eq!(
            target(Path::new("gone/../gone-too/./x.md")).unwrap(),
            cwd.join("gone-too/x.md")
        );
        assert_eq!(
            target(Path::new("gone/../not-there.md")).unwrap(),
            cwd.join("not-there.md")
        );
    }
}
