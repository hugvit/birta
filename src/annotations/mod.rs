//! Annotations: notes a reader leaves on a served file, kept outside it.
//!
//! Each annotated file gets one JSON state file under birta's state directory
//! (`$XDG_STATE_HOME/birta/annotations/`, else `~/.local/state/birta/annotations/`), named by the
//! blake3 hash of the file's canonical path. Nothing here ever writes the annotated file or its
//! folder. Every change takes an exclusive lock on the directory, re-reads the state file, and
//! replaces it with one atomic rename, so the viewer and `birta --annotations --clear` can run at
//! once. The limits below are enforced here, so no caller can store more.
//!
//! A file may also have one snapshot, `<hash>.snap`: its text as an agent read it, which
//! `--note-changes` compares the file with. It counts toward the store's size, is replaced on each
//! snapshot, and is deleted with its state file.

mod anchor;
mod changes;
pub mod cli;

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use birta_core::locate::{Approximate, Selection, locate};
use birta_core::render::RenderOptions;
use serde::{Deserialize, Serialize};

pub use anchor::{Anchor, Status, reanchor, reanchor_all};
pub use changes::{Unplaced, Why, changed_notes};

use crate::write::rev_of;

/// Version of the `--annotations --json` output.
pub const VERSION: u32 = 1;
/// Version of the state file format; a field added without breaking older readers keeps it.
const STATE_VERSION: u32 = 1;
/// Bytes of source kept on each side of an annotation's quote to find it again.
pub const CONTEXT_BYTES: usize = 32;
/// Most bytes in a comment.
pub const MAX_COMMENT: usize = 4 * 1024;
/// Most bytes in the selected text, and in the source behind it.
pub const MAX_QUOTE: usize = 8 * 1024;
/// Most open annotations on one file.
pub const MAX_PER_FILE: usize = 200;
/// Most state files, one per annotated file.
pub const MAX_FILES: usize = 1_000;
/// Most bytes all state files take together.
pub const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
/// Most bytes in one file's state, as stored: JSON escaping can make text up to six times larger.
pub const MAX_STATE_FILE: u64 = 4 * 1024 * 1024;
/// Most bytes in a snapshot.
pub const MAX_SNAPSHOT: u64 = 4 * 1024 * 1024;
/// State files with no annotations left are deleted once untouched this long.
pub const PRUNE_AFTER: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// Snapshots are deleted once this old: one serves a single round of edits, and they share the
/// store's space with readers' annotations.
pub const SNAPSHOT_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const LOCK_FILE: &str = ".lock";
const STATE_EXT: &[u8] = b".json";
const SNAPSHOT_EXT: &[u8] = b".snap";

/// What the reader asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A remark or instruction about the quoted text.
    Comment,
    /// Remove the quoted text.
    Delete,
    /// A change an agent made, marked for the reader to review. Made only from the command line.
    Note,
    /// A kind a newer birta wrote: listed, kept as it is on rewrite, never acted on.
    Other(String),
}

impl Kind {
    pub fn as_str(&self) -> &str {
        match self {
            Kind::Comment => "comment",
            Kind::Delete => "delete",
            Kind::Note => "note",
            Kind::Other(kind) => kind,
        }
    }
}

impl Serialize for Kind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

// By hand, so one unknown kind can't make the whole state file unreadable
impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let kind = String::deserialize(deserializer)?;
        Ok(match kind.as_str() {
            "comment" => Kind::Comment,
            "delete" => Kind::Delete,
            "note" => Kind::Note,
            _ => Kind::Other(kind),
        })
    }
}

/// Why an annotation's range is its block's whole lines rather than the selected text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approx {
    Empty,
    /// The selection wasn't found on its lines: the annotation is orphaned from the start.
    Missing,
    Ambiguous,
    Unmapped,
    /// A note placed on whole lines by hand.
    Lines,
    /// A reason a newer birta wrote, kept as it is on rewrite.
    Other(String),
}

impl Approx {
    pub fn as_str(&self) -> &str {
        match self {
            Approx::Empty => "empty",
            Approx::Missing => "missing",
            Approx::Ambiguous => "ambiguous",
            Approx::Unmapped => "unmapped",
            Approx::Lines => "lines",
            Approx::Other(why) => why,
        }
    }
}

impl Serialize for Approx {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

// By hand, as for Kind: one unknown reason mustn't make the whole state file unreadable
impl<'de> Deserialize<'de> for Approx {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let why = String::deserialize(deserializer)?;
        Ok(match why.as_str() {
            "empty" => Approx::Empty,
            "missing" => Approx::Missing,
            "ambiguous" => Approx::Ambiguous,
            "unmapped" => Approx::Unmapped,
            "lines" => Approx::Lines,
            _ => Approx::Other(why),
        })
    }
}

impl From<Approximate> for Approx {
    fn from(why: Approximate) -> Self {
        match why {
            Approximate::Empty => Approx::Empty,
            Approximate::Missing => Approx::Missing,
            Approximate::Ambiguous => Approx::Ambiguous,
            _ => Approx::Unmapped,
        }
    }
}

/// A byte range, or a 1-based inclusive line range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// One annotation as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    /// Unique within its file and never reused, so a stale `--clear=ID` can't hit a newer one.
    pub id: u64,
    pub kind: Kind,
    /// Empty for a `delete` with nothing to add.
    pub comment: String,
    /// The source text annotated; empty when orphaned from the start.
    pub quote: String,
    /// Up to [`CONTEXT_BYTES`] of source before `quote`.
    pub prefix: String,
    /// Up to [`CONTEXT_BYTES`] of source after `quote`.
    pub suffix: String,
    /// Source byte range of `quote` in the file at `rev`.
    pub range: Option<Span>,
    /// Source lines of `range`, or of the selection when orphaned; a hint for re-anchoring.
    pub lines: Option<Span>,
    /// The selected text as the page showed it.
    pub rendered_quote: String,
    /// The file's revision (blake3) when annotated.
    pub rev: String,
    pub approximate: Option<Approx>,
    /// Seconds since the Unix epoch.
    pub created: u64,
    /// For a note on lines next to a deletion: the text deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<String>,
    /// Fields a newer birta wrote, kept when this one rewrites the file.
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

/// The state of one annotated file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    pub version: u32,
    /// The annotated file's canonical path.
    pub path: PathBuf,
    pub next_id: u64,
    pub annotations: Vec<Annotation>,
    /// The file's snapshot, kept beside this state file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<SnapshotRef>,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

impl FileState {
    fn new(path: &Path) -> Self {
        FileState {
            version: STATE_VERSION,
            path: path.to_path_buf(),
            next_id: 1,
            annotations: Vec::new(),
            snapshot: None,
            extra: Default::default(),
        }
    }
}

/// Which text the snapshot file holds, so a stale or foreign one is never diffed against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRef {
    /// blake3 of the snapshot's bytes.
    pub rev: String,
    /// Seconds since the Unix epoch.
    pub taken: u64,
}

/// A note to add on the source byte `range`, which must be whole characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNote {
    pub range: Range<usize>,
    pub comment: String,
    /// `range` is whole lines the agent named, not the changed text itself.
    pub whole_lines: bool,
    /// The text deleted next to `range`, for a note that stands for a deletion.
    pub removed: Option<String>,
}

/// A new annotation on a selection made on a page rendered at `rev`.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    pub kind: Kind,
    pub comment: &'a str,
    pub selection: Selection<'a>,
    pub rev: &'a str,
}

/// What [`Store::clear`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cleared {
    pub cleared: Vec<u64>,
    /// Ids asked for that the file doesn't have.
    pub missing: Vec<u64>,
    pub remaining: usize,
}

/// An annotated file, as [`Store::notes`] lists it.
#[derive(Debug, PartialEq, Eq)]
pub struct Summary {
    pub path: PathBuf,
    pub count: usize,
}

#[derive(Debug)]
pub enum Error {
    /// Neither `$XDG_STATE_HOME` (absolute) nor `$HOME` is set.
    NoStateDir,
    /// The annotated path must be absolute and UTF-8.
    BadPath,
    /// The file changed since the page showed it; this is its rev now.
    Changed {
        rev: String,
    },
    /// The selection's lines aren't in the file.
    BadSelection,
    EmptyComment,
    /// Notes are made from the command line, never from a page.
    NoteFromPage,
    /// A page may only add a comment or a delete request.
    UnknownKind,
    /// The file has no annotation with this id.
    NoSuchId(u64),
    /// Only notes take a comment after they are made.
    NotANote(u64),
    /// The file has no snapshot, or it no longer matches its record.
    NoSnapshot,
    TooLarge {
        what: &'static str,
        limit: usize,
    },
    /// The file has [`MAX_PER_FILE`] annotations, or its state would pass [`MAX_STATE_FILE`].
    FileFull,
    /// The store is at [`MAX_FILES`] or [`MAX_TOTAL_BYTES`].
    Full,
    /// A state file that doesn't parse, is too large, or belongs to another path. It is left as
    /// it is, never overwritten.
    Corrupt {
        file: PathBuf,
        why: String,
    },
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoStateDir => write!(f, "no state directory: set HOME or XDG_STATE_HOME"),
            Error::BadPath => write!(f, "the annotated path must be absolute and UTF-8"),
            Error::Changed { .. } => write!(f, "the file changed since the page showed it"),
            Error::BadSelection => write!(f, "the selection's lines are not in the file"),
            Error::EmptyComment => write!(f, "a comment needs text"),
            Error::NoteFromPage => write!(f, "notes are made from the command line only"),
            Error::UnknownKind => write!(f, "an annotation is a comment or a delete request"),
            Error::NoSuchId(id) => write!(f, "no annotation #{id}"),
            Error::NotANote(id) => write!(f, "#{id} is not a note"),
            Error::NoSnapshot => write!(f, "no snapshot of the file"),
            Error::TooLarge { what, limit } => write!(f, "the {what} is over {limit} bytes"),
            Error::FileFull => write!(
                f,
                "the file has as many annotations as it can hold ({MAX_PER_FILE}, or {} MiB)",
                MAX_STATE_FILE / 1024 / 1024
            ),
            Error::Full => write!(
                f,
                "the annotation store is full ({MAX_FILES} files or {} MiB)",
                MAX_TOTAL_BYTES / 1024 / 1024
            ),
            Error::Corrupt { file, why } => {
                write!(f, "unreadable state file {}: {why}", file.display())
            }
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// birta's annotation directory for this user: `$XDG_STATE_HOME/birta/annotations`, or
/// `~/.local/state/birta/annotations`. A relative `XDG_STATE_HOME` is ignored, as the spec says.
pub fn default_dir() -> Result<PathBuf, Error> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".local").join("state")))
        .ok_or(Error::NoStateDir)?;
    Ok(base.join("birta").join("annotations"))
}

/// The annotation state files in one directory.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// The store in `dir`, which is created on the first change.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Store { dir: dir.into() }
    }

    /// The store in [`default_dir`].
    pub fn open_default() -> Result<Self, Error> {
        default_dir().map(Store::new)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The state file for the annotated file at canonical `path`.
    pub fn state_file(&self, path: &Path) -> PathBuf {
        let hash = blake3::hash(path.as_os_str().as_bytes()).to_hex();
        self.dir.join(format!("{hash}.json"))
    }

    /// The annotations on `path`, or `None` when it has never had any.
    pub fn state(&self, path: &Path) -> Result<Option<FileState>, Error> {
        check_path(path)?;
        read_state(&self.state_file(path), path)
    }

    /// Annotates the text `request.selection` names in `source`, the content of the canonical
    /// `path`, after checking every limit. A selection [`locate`] can't find on its lines is
    /// stored orphaned; one it finds only approximately is anchored to its block's lines.
    pub fn add(
        &self,
        path: &Path,
        source: &str,
        opts: &RenderOptions<'_>,
        request: &Request<'_>,
    ) -> Result<Annotation, Error> {
        check_path(path)?;
        match request.kind {
            Kind::Comment if request.comment.trim().is_empty() => return Err(Error::EmptyComment),
            Kind::Note => return Err(Error::NoteFromPage),
            Kind::Other(_) => return Err(Error::UnknownKind),
            _ => {}
        }
        limit("comment", request.comment, MAX_COMMENT)?;
        limit("selection", request.selection.quote, MAX_QUOTE)?;
        let rev = rev_of(source.as_bytes());
        if rev != request.rev {
            return Err(Error::Changed { rev });
        }
        let located = locate(source, opts, &request.selection).ok_or(Error::BadSelection)?;
        let approximate = located.approximate.map(Approx::from);
        // Not found, or found only as whole lines too long to keep: stored orphaned
        let orphaned = approximate == Some(Approx::Missing)
            || (approximate.is_some() && located.range.len() > MAX_QUOTE);
        let (range, quote, prefix, suffix) = if orphaned {
            (None, "", "", "")
        } else {
            let r = located.range;
            // Rounded inward, so the context never passes CONTEXT_BYTES
            let before = ceil_boundary(source, r.start.saturating_sub(CONTEXT_BYTES));
            let after = floor_boundary(source, (r.end + CONTEXT_BYTES).min(source.len()));
            let span = Span {
                start: r.start,
                end: r.end,
            };
            (
                Some(span),
                &source[r.clone()],
                &source[before..r.start],
                &source[r.end..after],
            )
        };
        limit("annotated source", quote, MAX_QUOTE)?;
        let lines = match range {
            Some(range) => anchor::lines_of(&anchor::line_starts(source), range),
            None => Span {
                start: *request.selection.lines.start(),
                end: *request.selection.lines.end(),
            },
        };

        self.update(path, None, |state| {
            if state.annotations.len() >= MAX_PER_FILE {
                return Err(Error::FileFull);
            }
            let annotation = Annotation {
                id: state.next_id,
                kind: request.kind.clone(),
                comment: request.comment.to_string(),
                quote: quote.to_string(),
                prefix: prefix.to_string(),
                suffix: suffix.to_string(),
                range,
                lines: Some(lines),
                rendered_quote: request.selection.quote.to_string(),
                rev,
                approximate,
                created: now(),
                removed: None,
                extra: Default::default(),
            };
            state.next_id += 1;
            state.annotations.push(annotation.clone());
            Ok(annotation)
        })
    }

    /// Adds `notes` on `source`, the content of the canonical `path`: all of them, or none when
    /// one breaks a limit.
    pub fn add_notes(
        &self,
        path: &Path,
        source: &str,
        notes: &[NewNote],
    ) -> Result<Vec<Annotation>, Error> {
        check_path(path)?;
        let rev = rev_of(source.as_bytes());
        let starts = anchor::line_starts(source);
        let mut made = Vec::with_capacity(notes.len());
        for new in notes {
            let r = &new.range;
            let quote = source.get(r.clone()).ok_or(Error::BadSelection)?;
            if quote.trim().is_empty() {
                return Err(Error::BadSelection);
            }
            limit("note", quote, MAX_QUOTE)?;
            limit("comment", &new.comment, MAX_COMMENT)?;
            limit(
                "removed text",
                new.removed.as_deref().unwrap_or(""),
                MAX_QUOTE,
            )?;
            let before = ceil_boundary(source, r.start.saturating_sub(CONTEXT_BYTES));
            let after = floor_boundary(source, (r.end + CONTEXT_BYTES).min(source.len()));
            let span = Span {
                start: r.start,
                end: r.end,
            };
            made.push(Annotation {
                id: 0,
                kind: Kind::Note,
                comment: new.comment.clone(),
                quote: quote.to_string(),
                prefix: source[before..r.start].to_string(),
                suffix: source[r.end..after].to_string(),
                range: Some(span),
                lines: Some(anchor::lines_of(&starts, span)),
                // No page showed this text
                rendered_quote: String::new(),
                rev: rev.clone(),
                approximate: new.whole_lines.then_some(Approx::Lines),
                created: now(),
                removed: new.removed.clone(),
                extra: Default::default(),
            });
        }
        self.update(path, None, |state| {
            if state.annotations.len() + made.len() > MAX_PER_FILE {
                return Err(Error::FileFull);
            }
            for a in &mut made {
                a.id = state.next_id;
                state.next_id += 1;
            }
            state.annotations.extend(made.iter().cloned());
            Ok(made)
        })
    }

    /// Sets the comment of each note named in `comments`: all of them, or none when an id isn't
    /// a note on `path`. An empty comment leaves a plain highlight.
    pub fn comment_notes(
        &self,
        path: &Path,
        comments: &[(u64, String)],
    ) -> Result<Vec<Annotation>, Error> {
        check_path(path)?;
        for (_, comment) in comments {
            limit("comment", comment, MAX_COMMENT)?;
        }
        if let Some((id, _)) = comments.first()
            && !self.state_file(path).exists()
        {
            return Err(Error::NoSuchId(*id));
        }
        self.update(path, None, |state| {
            let mut changed = Vec::with_capacity(comments.len());
            for (id, comment) in comments {
                let a = state
                    .annotations
                    .iter_mut()
                    .find(|a| a.id == *id)
                    .ok_or(Error::NoSuchId(*id))?;
                if a.kind != Kind::Note {
                    return Err(Error::NotANote(*id));
                }
                a.comment.clone_from(comment);
                changed.push(a.id);
            }
            Ok(state
                .annotations
                .iter()
                .filter(|a| changed.contains(&a.id))
                .cloned()
                .collect())
        })
    }

    /// Keeps `source`, the content of the canonical `path`, as its snapshot, replacing any
    /// earlier one. Returns its rev.
    pub fn snapshot(&self, path: &Path, source: &str) -> Result<String, Error> {
        check_path(path)?;
        if source.len() as u64 > MAX_SNAPSHOT {
            return Err(Error::TooLarge {
                what: "file to snapshot",
                limit: MAX_SNAPSHOT as usize,
            });
        }
        let rev = rev_of(source.as_bytes());
        self.update(path, Some(source), |state| {
            state.snapshot = Some(SnapshotRef {
                rev: rev.clone(),
                taken: now(),
            });
            Ok(rev.clone())
        })
    }

    /// The text of `path`'s snapshot.
    pub fn read_snapshot(&self, path: &Path) -> Result<String, Error> {
        check_path(path)?;
        let file = self.state_file(path);
        if !file.exists() {
            return Err(Error::NoSnapshot);
        }
        let _lock = self.lock()?;
        let record = read_state(&file, path)?
            .and_then(|state| state.snapshot)
            .ok_or(Error::NoSnapshot)?;
        let mut bytes = Vec::new();
        match File::open(snapshot_file(&file)) {
            Ok(snap) => snap.take(MAX_SNAPSHOT + 1).read_to_end(&mut bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Error::NoSnapshot),
            Err(e) => return Err(e.into()),
        };
        if rev_of(&bytes) != record.rev {
            return Err(Error::NoSnapshot);
        }
        String::from_utf8(bytes).map_err(|_| Error::NoSnapshot)
    }

    /// Runs `change` on `path`'s state (new if it has none) under the lock, then writes it after
    /// checking every limit. `snapshot`, when given, replaces the file's snapshot first.
    fn update<T>(
        &self,
        path: &Path,
        snapshot: Option<&str>,
        change: impl FnOnce(&mut FileState) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let _lock = self.lock()?;
        self.prune_locked(SystemTime::now())?;
        let file = self.state_file(path);
        let old = read_state(&file, path)?;
        let is_new = old.is_none();
        let old_len = if is_new { 0 } else { file_len(&file) };
        let mut state = old.unwrap_or_else(|| FileState::new(path));
        let result = change(&mut state)?;
        let bytes = encode(&state)?;
        if bytes.len() as u64 > MAX_STATE_FILE {
            return Err(Error::FileFull);
        }
        let snap_file = snapshot_file(&file);
        let (old_snap, new_snap) = match snapshot {
            Some(text) => (file_len(&snap_file), text.len() as u64),
            None => (0, 0),
        };
        let (files, total) = self.usage()?;
        if (is_new && files >= MAX_FILES)
            || total - old_len - old_snap + bytes.len() as u64 + new_snap > MAX_TOTAL_BYTES
        {
            return Err(Error::Full);
        }
        // The snapshot first: a state file never names one that isn't written yet
        if let Some(text) = snapshot {
            self.replace(&snap_file, text.as_bytes())?;
        }
        self.replace(&file, &bytes)?;
        Ok(result)
    }

    /// Removes the annotations on `path` with the given ids, or all of them for `None`. The
    /// state file stays, keeping its next id, until [`Store::prune`] removes it.
    pub fn clear(&self, path: &Path, ids: Option<&[u64]>) -> Result<Cleared, Error> {
        check_path(path)?;
        let file = self.state_file(path);
        // Nothing to clear needs no lock, and no state directory made for it
        if !file.exists() {
            return Ok(Cleared {
                missing: ids.map(<[u64]>::to_vec).unwrap_or_default(),
                ..Cleared::default()
            });
        }
        let _lock = self.lock()?;
        let Some(mut state) = read_state(&file, path)? else {
            return Ok(Cleared {
                missing: ids.map(<[u64]>::to_vec).unwrap_or_default(),
                ..Cleared::default()
            });
        };
        let mut cleared = Vec::new();
        state.annotations.retain(|a| {
            let drop = ids.is_none_or(|ids| ids.contains(&a.id));
            if drop {
                cleared.push(a.id);
            }
            !drop
        });
        let missing = ids
            .unwrap_or_default()
            .iter()
            .filter(|id| !cleared.contains(id))
            .copied()
            .collect();
        if !cleared.is_empty() {
            self.replace(&file, &encode(&state)?)?;
        }
        Ok(Cleared {
            cleared,
            missing,
            remaining: state.annotations.len(),
        })
    }

    /// Every file with open annotations, by path, and the state files that couldn't be read.
    pub fn files(&self) -> Result<(Vec<Summary>, Vec<Error>), Error> {
        let mut notes = Vec::new();
        let mut unreadable = Vec::new();
        for file in self.state_files()? {
            match parse(&file) {
                Ok(state) if !state.annotations.is_empty() => notes.push(Summary {
                    path: state.path,
                    count: state.annotations.len(),
                }),
                Ok(_) => {}
                Err(e) => unreadable.push(e),
            }
        }
        notes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok((notes, unreadable))
    }

    /// Deletes state files with no annotations left that are untouched for [`PRUNE_AFTER`].
    /// Returns how many it deleted.
    pub fn prune(&self) -> Result<usize, Error> {
        if !self.dir.exists() {
            return Ok(0);
        }
        let _lock = self.lock()?;
        self.prune_locked(SystemTime::now())
    }

    fn prune_locked(&self, now: SystemTime) -> Result<usize, Error> {
        self.remove_temp_files()?;
        let older_than = |file: &Path, limit: Duration| {
            fs::metadata(file)
                .and_then(|m| m.modified())
                .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > limit))
        };
        let mut pruned = 0;
        for snap in self.files_with(SNAPSHOT_EXT)? {
            let file = snap.with_extension("json");
            if file.exists() && !older_than(&snap, SNAPSHOT_AFTER) {
                continue;
            }
            fs::remove_file(&snap)?;
            // A state file that only ever held this snapshot has no ids to keep
            if parse(&file).is_ok_and(|state| state.next_id == 1) {
                fs::remove_file(&file)?;
                pruned += 1;
            }
        }
        for file in self.state_files()? {
            if older_than(&file, PRUNE_AFTER)
                && parse(&file).is_ok_and(|state| state.annotations.is_empty())
            {
                fs::remove_file(&file)?;
                remove_if_there(&snapshot_file(&file))?;
                pruned += 1;
            }
        }
        Ok(pruned)
    }

    /// Removes temp files a failed [`Store::replace`] left; the lock means none is in use.
    fn remove_temp_files(&self) -> Result<(), Error> {
        for entry in fs::read_dir(&self.dir)? {
            let name = entry?.file_name();
            let name = name.as_bytes();
            if let Some(state) = name
                .strip_prefix(b".")
                .and_then(|n| n.strip_suffix(b".tmp"))
                && (is_store_name(OsStr::from_bytes(state), STATE_EXT)
                    || is_store_name(OsStr::from_bytes(state), SNAPSHOT_EXT))
            {
                fs::remove_file(self.dir.join(OsStr::from_bytes(name)))?;
            }
        }
        Ok(())
    }

    /// State files in the directory: only names this store makes, `<64 hex>.json`.
    fn state_files(&self) -> Result<Vec<PathBuf>, Error> {
        self.files_with(STATE_EXT)
    }

    /// The store's files named `<64 hex>` and `ext`.
    fn files_with(&self, ext: &[u8]) -> Result<Vec<PathBuf>, Error> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            if is_store_name(&entry.file_name(), ext) && entry.file_type()?.is_file() {
                files.push(entry.path());
            }
        }
        Ok(files)
    }

    /// How many state files there are, and the size of them and the snapshots together.
    fn usage(&self) -> Result<(usize, u64), Error> {
        let files = self.state_files()?;
        let snaps = self.files_with(SNAPSHOT_EXT)?;
        let bytes = files.iter().chain(&snaps).map(|f| file_len(f)).sum();
        Ok((files.len(), bytes))
    }

    /// Creates the store's directory, private to this user, if it isn't there.
    pub fn ensure_dir(&self) -> Result<(), Error> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    /// Whether `name` is one of this store's state files, `<64 hex>.json`.
    pub fn is_state_file(name: &OsStr) -> bool {
        is_state_name(name)
    }

    /// Takes the store's exclusive lock, held until the returned file drops.
    fn lock(&self) -> Result<File, Error> {
        self.ensure_dir()?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.dir.join(LOCK_FILE))?;
        lock.lock()?;
        Ok(lock)
    }

    /// Replaces `file` with `bytes`: a temp file beside it, synced, then one rename.
    fn replace(&self, file: &Path, bytes: &[u8]) -> Result<(), Error> {
        let name = file.file_name().ok_or(Error::BadPath)?;
        let temp = self.dir.join(format!(".{}.tmp", name.to_string_lossy()));
        let mut out = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&temp)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&temp, file)?;
        File::open(&self.dir)?.sync_all()?;
        Ok(())
    }
}

fn check_path(path: &Path) -> Result<(), Error> {
    if path.is_absolute() && path.to_str().is_some() {
        Ok(())
    } else {
        Err(Error::BadPath)
    }
}

fn limit(what: &'static str, text: &str, limit: usize) -> Result<(), Error> {
    if text.len() > limit {
        Err(Error::TooLarge { what, limit })
    } else {
        Ok(())
    }
}

fn is_state_name(name: &OsStr) -> bool {
    is_store_name(name, STATE_EXT)
}

fn is_store_name(name: &OsStr, ext: &[u8]) -> bool {
    let name = name.as_bytes();
    name.len() == 64 + ext.len()
        && name.ends_with(ext)
        && name[..64]
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

/// The snapshot beside the state file `file`.
fn snapshot_file(file: &Path) -> PathBuf {
    file.with_extension("snap")
}

fn remove_if_there(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn file_len(file: &Path) -> u64 {
    fs::metadata(file).map_or(0, |m| m.len())
}

fn encode(state: &FileState) -> Result<Vec<u8>, Error> {
    let mut bytes = serde_json::to_vec_pretty(state).map_err(io::Error::other)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The note in `file`, if there is one, checked to be `path`'s.
fn read_state(file: &Path, path: &Path) -> Result<Option<FileState>, Error> {
    let state = match parse(file) {
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    if state.path != path {
        return Err(Error::Corrupt {
            file: file.to_path_buf(),
            why: format!("it holds {}", state.path.display()),
        });
    }
    Ok(Some(state))
}

fn parse(file: &Path) -> Result<FileState, Error> {
    let corrupt = |why: String| Error::Corrupt {
        file: file.to_path_buf(),
        why,
    };
    let mut bytes = Vec::new();
    File::open(file)?
        .take(MAX_STATE_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_STATE_FILE {
        return Err(corrupt(format!("over {MAX_STATE_FILE} bytes")));
    }
    let state: FileState = serde_json::from_slice(&bytes).map_err(|e| corrupt(e.to_string()))?;
    if state.version != STATE_VERSION {
        return Err(corrupt(format!("unknown version {}", state.version)));
    }
    Ok(state)
}

fn floor_boundary(s: &str, mut at: usize) -> usize {
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil_boundary(s: &str, mut at: usize) -> usize {
    while !s.is_char_boundary(at) {
        at += 1;
    }
    at
}

#[cfg(test)]
mod tests;
