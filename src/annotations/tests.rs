use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use birta_core::locate::Selection;
use birta_core::render::RenderOptions;

use super::*;

const SOURCE: &str = "# Title\n\nThe quick brown fox jumps over the lazy dog.\n";

fn setup() -> (tempfile::TempDir, Store, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let store = Store::new(root.join("state/birta/annotations"));
    (tmp, store, root.join("notes/note.md"))
}

fn request<'a>(
    source: &str,
    lines: std::ops::RangeInclusive<usize>,
    quote: &'a str,
) -> Request<'a> {
    Request {
        kind: Kind::Comment,
        comment: "say why",
        selection: Selection {
            lines,
            quote,
            prefix: "",
            suffix: "",
        },
        rev: Box::leak(rev_of(source.as_bytes()).into_boxed_str()),
    }
}

fn add(
    store: &Store,
    path: &Path,
    source: &str,
    lines: std::ops::RangeInclusive<usize>,
    quote: &str,
) -> Result<Annotation, Error> {
    store.add(
        path,
        source,
        &RenderOptions::default(),
        &request(source, lines, quote),
    )
}

fn at(source: &str, a: &Annotation) -> Anchor {
    let rev = rev_of(source.as_bytes());
    reanchor(a, Some(source), Some(&rev))
}

#[test]
fn add_stores_the_source_quote_with_its_context() {
    let (_tmp, store, path) = setup();
    let a = add(&store, &path, SOURCE, 3..=3, "brown fox").unwrap();
    assert_eq!(a.id, 1);
    assert_eq!(a.quote, "brown fox");
    assert_eq!(
        &SOURCE[a.range.unwrap().start..a.range.unwrap().end],
        "brown fox"
    );
    assert_eq!(a.prefix, "# Title\n\nThe quick ");
    assert_eq!(a.suffix, " jumps over the lazy dog.\n");
    assert_eq!(a.lines, Some(Span { start: 3, end: 3 }));
    assert_eq!(a.rendered_quote, "brown fox");
    assert_eq!(a.approximate, None);

    let state = store.state(&path).unwrap().unwrap();
    assert_eq!(state.path, path);
    assert_eq!(state.annotations, vec![a]);
}

#[test]
fn context_is_cut_to_32_bytes_on_char_boundaries() {
    let (_tmp, store, path) = setup();
    let source = format!("{}target{}\n", "é".repeat(40), "ü".repeat(40));
    let a = add(&store, &path, &source, 1..=1, "target").unwrap();
    assert_eq!(a.prefix, "é".repeat(16));
    assert_eq!(a.suffix, "ü".repeat(16));
    // Odd offsets round inward
    let source = format!("{}target{}\n", "é".repeat(40), "ü".repeat(40)).replacen('é', "e", 1);
    let source = format!("x{source}");
    let a = add(&store, &path, &source, 1..=1, "target").unwrap();
    assert!(a.prefix.len() <= CONTEXT_BYTES && a.suffix.len() <= CONTEXT_BYTES);
}

#[test]
fn state_is_private_and_named_by_the_path_hash() {
    let (_tmp, store, path) = setup();
    add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    let file = store.state_file(&path);
    let hash = blake3::hash(path.as_os_str().as_bytes())
        .to_hex()
        .to_string();
    assert_eq!(file, store.dir().join(format!("{hash}.json")));
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(store.dir()), 0o700);
    // Nothing but the state file and the lock, and nothing beside the note
    let mut names: Vec<_> = fs::read_dir(store.dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, vec![".lock".to_string(), format!("{hash}.json")]);
    assert!(!path.parent().unwrap().exists());
}

#[test]
fn a_stale_page_is_refused() {
    let (_tmp, store, path) = setup();
    let mut req = request("older text\n", 1..=1, "text");
    req.selection.lines = 3..=3;
    let err = store
        .add(&path, SOURCE, &RenderOptions::default(), &req)
        .unwrap_err();
    assert!(matches!(err, Error::Changed { rev } if rev == rev_of(SOURCE.as_bytes())));
    assert!(!store.dir().exists());
}

#[test]
fn a_missing_selection_is_stored_orphaned() {
    let (_tmp, store, path) = setup();
    let a = add(&store, &path, SOURCE, 3..=3, "not on this line").unwrap();
    assert_eq!(a.approximate, Some(Approx::Missing));
    assert_eq!(a.range, None);
    assert_eq!(a.quote, "");
    assert_eq!(a.lines, Some(Span { start: 3, end: 3 }));
    assert_eq!(at(SOURCE, &a).status, Status::Orphaned);
}

#[test]
fn an_ambiguous_selection_takes_its_whole_lines() {
    let (_tmp, store, path) = setup();
    let source = "a fox and a fox\n";
    let a = add(&store, &path, source, 1..=1, "fox").unwrap();
    assert_eq!(a.approximate, Some(Approx::Ambiguous));
    assert_eq!(a.quote, "a fox and a fox");
    assert_eq!(at(source, &a).status, Status::Anchored);
}

#[test]
fn lines_outside_the_file_are_refused() {
    let (_tmp, store, path) = setup();
    let err = add(&store, &path, SOURCE, 9..=9, "fox").unwrap_err();
    assert!(matches!(err, Error::BadSelection));
}

#[test]
fn paths_must_be_absolute() {
    let (_tmp, store, _) = setup();
    let err = add(&store, Path::new("note.md"), SOURCE, 3..=3, "fox").unwrap_err();
    assert!(matches!(err, Error::BadPath));
}

#[test]
fn per_annotation_limits() {
    let (_tmp, store, path) = setup();
    let opts = RenderOptions::default();

    let mut req = request(SOURCE, 3..=3, "fox");
    req.comment = "  ";
    assert!(matches!(
        store.add(&path, SOURCE, &opts, &req),
        Err(Error::EmptyComment)
    ));
    // A delete needs no comment
    req.kind = Kind::Delete;
    req.comment = "";
    assert!(store.add(&path, SOURCE, &opts, &req).is_ok());

    let long = "x".repeat(MAX_COMMENT + 1);
    req.comment = &long;
    assert!(matches!(
        store.add(&path, SOURCE, &opts, &req),
        Err(Error::TooLarge {
            what: "comment",
            ..
        })
    ));
    req.comment = &long[..MAX_COMMENT];
    assert!(store.add(&path, SOURCE, &opts, &req).is_ok());

    let quote = "y".repeat(MAX_QUOTE + 1);
    let source = format!("{quote}\n");
    let err = add(&store, &path, &source, 1..=1, &quote).unwrap_err();
    assert!(matches!(
        err,
        Error::TooLarge {
            what: "selection",
            ..
        }
    ));
    // Under the selection limit, but the source behind it is over
    let source = format!("{}\n", "&amp;".repeat(MAX_QUOTE / 4));
    let err = add(&store, &path, &source, 1..=1, &"&".repeat(MAX_QUOTE / 4)).unwrap_err();
    assert!(matches!(
        err,
        Error::TooLarge {
            what: "annotated source",
            ..
        }
    ));
}

#[test]
fn per_file_count_limit() {
    let (_tmp, store, path) = setup();
    for _ in 0..MAX_PER_FILE {
        add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    }
    assert!(matches!(
        add(&store, &path, SOURCE, 3..=3, "fox"),
        Err(Error::FileFull)
    ));
    // Clearing one makes room
    store.clear(&path, Some(&[1])).unwrap();
    assert!(add(&store, &path, SOURCE, 3..=3, "fox").is_ok());
}

fn fake_state_file(store: &Store, n: usize, len: u64) {
    fs::create_dir_all(store.dir()).unwrap();
    let name = format!("{:064x}.json", n);
    fs::File::create(store.dir().join(name))
        .unwrap()
        .set_len(len)
        .unwrap();
}

#[test]
fn total_size_limit() {
    let (_tmp, store, path) = setup();
    fake_state_file(&store, 1, MAX_TOTAL_BYTES - 100);
    assert!(matches!(
        add(&store, &path, SOURCE, 3..=3, "fox"),
        Err(Error::Full)
    ));
    assert!(!store.state_file(&path).exists());
}

#[test]
fn total_file_count_limit() {
    let (_tmp, store, path) = setup();
    for n in 0..MAX_FILES {
        fake_state_file(&store, n, 0);
    }
    assert!(matches!(
        add(&store, &path, SOURCE, 3..=3, "fox"),
        Err(Error::Full)
    ));
}

#[test]
fn ids_are_never_reused() {
    let (_tmp, store, path) = setup();
    add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    add(&store, &path, SOURCE, 3..=3, "dog").unwrap();
    let done = store.clear(&path, None).unwrap();
    assert_eq!(done.cleared, vec![1, 2]);
    assert_eq!(done.remaining, 0);
    // The cleared file stays, so the next id survives
    assert!(store.state_file(&path).exists());
    assert_eq!(add(&store, &path, SOURCE, 3..=3, "fox").unwrap().id, 3);
}

#[test]
fn clear_by_id_reports_unknown_ids() {
    let (_tmp, store, path) = setup();
    for quote in ["fox", "dog", "lazy"] {
        add(&store, &path, SOURCE, 3..=3, quote).unwrap();
    }
    let done = store.clear(&path, Some(&[1, 3, 7])).unwrap();
    assert_eq!(done.cleared, vec![1, 3]);
    assert_eq!(done.missing, vec![7]);
    assert_eq!(done.remaining, 1);
    let left = store.state(&path).unwrap().unwrap().annotations;
    assert_eq!(left.iter().map(|a| a.id).collect::<Vec<_>>(), vec![2]);
}

#[test]
fn clearing_an_unannotated_file_creates_nothing() {
    let (_tmp, store, path) = setup();
    let done = store.clear(&path, Some(&[1])).unwrap();
    assert_eq!(done.missing, vec![1]);
    assert!(!store.dir().exists());
}

#[test]
fn a_corrupt_state_file_is_refused_and_left_alone() {
    let (_tmp, store, path) = setup();
    fs::create_dir_all(store.dir()).unwrap();
    let file = store.state_file(&path);
    fs::write(&file, "{ not json").unwrap();
    assert!(matches!(
        add(&store, &path, SOURCE, 3..=3, "fox"),
        Err(Error::Corrupt { .. })
    ));
    assert!(matches!(
        store.clear(&path, None),
        Err(Error::Corrupt { .. })
    ));
    assert!(matches!(store.state(&path), Err(Error::Corrupt { .. })));
    assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");
}

#[test]
fn a_state_file_for_another_path_is_refused() {
    let (_tmp, store, path) = setup();
    let other = path.with_file_name("other.md");
    add(&store, &other, SOURCE, 3..=3, "fox").unwrap();
    fs::rename(store.state_file(&other), store.state_file(&path)).unwrap();
    assert!(matches!(store.state(&path), Err(Error::Corrupt { .. })));
    assert!(matches!(
        add(&store, &path, SOURCE, 3..=3, "fox"),
        Err(Error::Corrupt { .. })
    ));
}

#[test]
fn concurrent_adds_lose_nothing() {
    let (_tmp, store, path) = setup();
    std::thread::scope(|s| {
        for _ in 0..4 {
            // A store of its own, so each thread takes its own lock
            let store = Store::new(store.dir());
            let path = &path;
            s.spawn(move || {
                for _ in 0..25 {
                    add(&store, path, SOURCE, 3..=3, "fox").unwrap();
                }
            });
        }
    });
    let state = store.state(&path).unwrap().unwrap();
    let mut ids: Vec<u64> = state.annotations.iter().map(|a| a.id).collect();
    ids.sort();
    assert_eq!(ids, (1..=100).collect::<Vec<_>>());
    assert_eq!(state.next_id, 101);
    // No temp file left behind
    assert_eq!(fs::read_dir(store.dir()).unwrap().count(), 2);
}

#[test]
fn concurrent_clear_and_add_keep_the_add() {
    let (_tmp, store, path) = setup();
    add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    std::thread::scope(|s| {
        let adder = Store::new(store.dir());
        let path_ref = &path;
        s.spawn(move || {
            for _ in 0..20 {
                add(&adder, path_ref, SOURCE, 3..=3, "dog").unwrap();
            }
        });
        for _ in 0..20 {
            store.clear(&path, Some(&[1])).unwrap();
        }
    });
    let state = store.state(&path).unwrap().unwrap();
    assert_eq!(state.annotations.len(), 20);
    assert!(state.annotations.iter().all(|a| a.id != 1));
}

#[test]
fn reanchor_same_rev_uses_the_stored_range() {
    let (_tmp, store, path) = setup();
    let a = add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    assert_eq!(
        at(SOURCE, &a),
        Anchor {
            status: Status::Anchored,
            range: a.range,
            lines: Some(Span { start: 3, end: 3 }),
        }
    );
}

#[test]
fn reanchor_follows_an_edit_above() {
    let (_tmp, store, path) = setup();
    let a = add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    let edited = format!("Intro line.\n\n{SOURCE}");
    let found = at(&edited, &a);
    assert_eq!(found.status, Status::Moved);
    let r = found.range.unwrap();
    assert_eq!(&edited[r.start..r.end], "fox");
    assert_eq!(found.lines, Some(Span { start: 5, end: 5 }));
}

#[test]
fn reanchor_by_context_picks_the_right_repeat() {
    let (_tmp, store, path) = setup();
    let source = "alpha one\n\nbeta fox two\n";
    let a = add(&store, &path, source, 3..=3, "fox").unwrap();
    // A new "fox" lands nearer the line hint, but only the original has the stored context
    let edited = "fox\n\nx\n\nalpha one\n\nbeta fox two\n";
    let found = at(edited, &a);
    let r = found.range.unwrap();
    assert_eq!(found.lines, Some(Span { start: 7, end: 7 }));
    assert_eq!(&edited[r.start - 5..r.end], "beta fox");
}

#[test]
fn reanchor_by_quote_takes_the_one_nearest_the_hint() {
    let (_tmp, store, path) = setup();
    let source = "one\n\ntwo fox\n\nthree\n";
    let a = add(&store, &path, source, 3..=3, "fox").unwrap();
    // Context gone on every side; "fox" is on lines 1 and 4, and line 4 is nearer line 3
    let edited = "fox\n\n\nfox\n\n\n\n\n\nfox\n";
    let found = at(edited, &a);
    assert_eq!(found.status, Status::Moved);
    assert_eq!(found.lines, Some(Span { start: 4, end: 4 }));
}

#[test]
fn reanchor_orphans_on_an_equal_tie() {
    let (_tmp, store, path) = setup();
    let source = "one\n\ntwo fox\n\nthree\n";
    let a = add(&store, &path, source, 3..=3, "fox").unwrap();
    let edited = "\nfox\n\nfox\n";
    assert_eq!(at(edited, &a).status, Status::Orphaned);
}

#[test]
fn reanchor_orphans_a_removed_quote() {
    let (_tmp, store, path) = setup();
    let a = add(&store, &path, SOURCE, 3..=3, "brown fox").unwrap();
    let edited = SOURCE.replace("brown fox", "red cat");
    assert_eq!(at(&edited, &a).status, Status::Orphaned);
    assert_eq!(reanchor(&a, None, None).status, Status::Orphaned);
}

#[test]
fn reanchor_survives_a_tampered_range() {
    let (_tmp, store, path) = setup();
    let source = "é fox\n";
    let mut a = add(&store, &path, source, 1..=1, "fox").unwrap();
    for range in [Span { start: 1, end: 5 }, Span { start: 3, end: 999 }] {
        a.range = Some(range);
        let found = at(source, &a);
        assert_eq!(found.status, Status::Moved);
        assert_eq!(found.range, Some(Span { start: 3, end: 6 }));
    }
}

fn age(file: &Path, by: Duration) {
    fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(SystemTime::now() - by)
        .unwrap();
}

#[test]
fn prune_deletes_only_old_cleared_state_files() {
    let (_tmp, store, path) = setup();
    let old_cleared = path.with_file_name("a.md");
    let old_open = path.with_file_name("b.md");
    let new_cleared = path.with_file_name("c.md");
    for p in [&old_cleared, &old_open, &new_cleared] {
        add(&store, p, SOURCE, 3..=3, "fox").unwrap();
    }
    store.clear(&old_cleared, None).unwrap();
    store.clear(&new_cleared, None).unwrap();
    let foreign = store.dir().join("keep-me.json");
    fs::write(&foreign, "{}").unwrap();
    let long = PRUNE_AFTER + Duration::from_secs(60);
    for file in [
        store.state_file(&old_cleared),
        store.state_file(&old_open),
        foreign.clone(),
    ] {
        age(&file, long);
    }

    assert_eq!(store.prune().unwrap(), 1);
    assert!(!store.state_file(&old_cleared).exists());
    assert!(store.state_file(&old_open).exists());
    assert!(store.state_file(&new_cleared).exists());
    assert!(foreign.exists());
}

#[test]
fn notes_lists_files_with_open_annotations() {
    let (_tmp, store, path) = setup();
    let other = path.with_file_name("other.md");
    add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    add(&store, &path, SOURCE, 3..=3, "dog").unwrap();
    add(&store, &other, SOURCE, 3..=3, "dog").unwrap();
    store.clear(&other, None).unwrap();
    fs::write(store.dir().join(format!("{:064x}.json", 0)), "junk").unwrap();
    let (notes, unreadable) = store.files().unwrap();
    assert_eq!(notes, vec![Summary { path, count: 2 }]);
    assert_eq!(unreadable.len(), 1);
}

#[test]
fn escaped_text_cannot_push_a_state_file_past_its_cap() {
    let (_tmp, store, path) = setup();
    // Control characters escape to six bytes each in JSON
    let comment = "\u{1}".repeat(MAX_COMMENT);
    let selection = "\u{1}".repeat(MAX_QUOTE);
    let opts = RenderOptions::default();
    let mut req = request(SOURCE, 3..=3, &selection);
    req.comment = &comment;
    let mut added = 0;
    let err = loop {
        match store.add(&path, SOURCE, &opts, &req) {
            Ok(_) => added += 1,
            Err(e) => break e,
        }
    };
    assert!(matches!(err, Error::FileFull), "{err}");
    assert!(added > 0 && added < MAX_PER_FILE);
    assert!(fs::metadata(store.state_file(&path)).unwrap().len() <= MAX_STATE_FILE);
    // Still readable and clearable
    assert_eq!(
        store.state(&path).unwrap().unwrap().annotations.len(),
        added
    );
    assert_eq!(store.clear(&path, None).unwrap().cleared.len(), added);
}

#[test]
fn whole_lines_too_long_to_keep_are_stored_orphaned() {
    let (_tmp, store, path) = setup();
    let source = format!("fox {} fox\n", "x".repeat(MAX_QUOTE));
    let a = add(&store, &path, &source, 1..=1, "fox").unwrap();
    assert_eq!(a.approximate, Some(Approx::Ambiguous));
    assert_eq!(a.range, None);
    assert_eq!(a.quote, "");
    assert_eq!(a.lines, Some(Span { start: 1, end: 1 }));
    assert_eq!(at(&source, &a).status, Status::Orphaned);
}

/// A state file as birta 1 writes it, plus a field from a later birta.
fn v1_state(path: &Path) -> String {
    serde_json::json!({
        "version": 1,
        "path": path,
        "next_id": 3,
        "later": "kept",
        "annotations": [{
            "id": 2,
            "kind": "delete",
            "comment": "",
            "quote": "brown fox",
            "prefix": "# Title\n\nThe quick ",
            "suffix": " jumps over the lazy dog.\n",
            "range": {"start": 19, "end": 28},
            "lines": {"start": 3, "end": 3},
            "rendered_quote": "brown fox",
            "rev": rev_of(SOURCE.as_bytes()),
            "approximate": null,
            "created": 1796494777,
            "colour": "red"
        }]
    })
    .to_string()
}

#[test]
fn reads_a_v1_state_file() {
    let (_tmp, store, path) = setup();
    fs::create_dir_all(store.dir()).unwrap();
    fs::write(store.state_file(&path), v1_state(&path)).unwrap();
    let state = store.state(&path).unwrap().unwrap();
    assert_eq!(state.next_id, 3);
    let a = &state.annotations[0];
    assert_eq!((a.id, &a.kind), (2, &Kind::Delete));
    assert_eq!(a.range, Some(Span { start: 19, end: 28 }));
    assert_eq!(&SOURCE[19..28], a.quote);
    assert_eq!(at(SOURCE, a).status, Status::Anchored);
    // The next id carries on from the file
    assert_eq!(add(&store, &path, SOURCE, 3..=3, "dog").unwrap().id, 3);
}

#[test]
fn a_rewrite_keeps_fields_from_a_later_birta() {
    let (_tmp, store, path) = setup();
    fs::create_dir_all(store.dir()).unwrap();
    fs::write(store.state_file(&path), v1_state(&path)).unwrap();
    add(&store, &path, SOURCE, 3..=3, "dog").unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(store.state_file(&path)).unwrap()).unwrap();
    assert_eq!(raw["later"], "kept");
    assert_eq!(raw["annotations"][0]["colour"], "red");
}

#[test]
fn prune_removes_temp_files_left_by_a_failed_write() {
    let (_tmp, store, path) = setup();
    add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    let name = store.state_file(&path);
    let temp = store.dir().join(format!(
        ".{}.tmp",
        name.file_name().unwrap().to_str().unwrap()
    ));
    let other = store.dir().join(".unrelated.tmp");
    fs::write(&temp, "half").unwrap();
    fs::write(&other, "x").unwrap();
    store.prune().unwrap();
    assert!(!temp.exists());
    assert!(other.exists());
}

#[test]
fn reanchor_by_context_measures_from_the_quote_line() {
    let (_tmp, store, path) = setup();
    let block = "a\nb\nc\nd\nkey fox\n";
    let a = add(&store, &path, block, 5..=5, "fox").unwrap();
    // Quotes on lines 5 and 10; the second copy's prefix starts on line 6, nearer the hint (5)
    let edited = format!("{block}{block}");
    assert_eq!(at(&edited, &a).lines, Some(Span { start: 5, end: 5 }));
}

fn new_note(range: std::ops::Range<usize>) -> NewNote {
    NewNote {
        range,
        comment: String::new(),
        whole_lines: false,
        removed: None,
    }
}

#[test]
fn notes_are_added_together_and_anchor_like_any_annotation() {
    let (_tmp, store, path) = setup();
    let fox = SOURCE.find("The quick").unwrap();
    let made = store
        .add_notes(
            &path,
            SOURCE,
            &[new_note(0..7), new_note(fox..SOURCE.len() - 1)],
        )
        .unwrap();
    assert_eq!(made.iter().map(|a| a.id).collect::<Vec<_>>(), [1, 2]);
    assert!(
        made.iter()
            .all(|a| a.kind == Kind::Note && a.comment.is_empty())
    );
    assert_eq!(made[0].quote, "# Title");
    assert_eq!(made[0].rendered_quote, "", "whole lines are not page text");
    assert_eq!(made[1].lines, Some(Span { start: 3, end: 3 }));
    assert_eq!(at(SOURCE, &made[1]).status, Status::Anchored);
    let moved = format!("Intro\n{SOURCE}");
    assert_eq!(at(&moved, &made[1]).status, Status::Moved);
    assert_eq!(store.state(&path).unwrap().unwrap().annotations, made);
}

#[test]
fn a_batch_of_notes_is_all_or_nothing() {
    let (_tmp, store, path) = setup();
    for _ in 0..MAX_PER_FILE - 1 {
        add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    }
    let two = [new_note(0..7), new_note(0..7)];
    assert!(matches!(
        store.add_notes(&path, SOURCE, &two),
        Err(Error::FileFull)
    ));
    assert_eq!(
        store.state(&path).unwrap().unwrap().annotations.len(),
        MAX_PER_FILE - 1
    );
    assert!(
        matches!(
            store.add_notes(&path, SOURCE, &[new_note(7..9)]),
            Err(Error::BadSelection)
        ),
        "blank text is no note"
    );
}

#[test]
fn the_page_cannot_add_a_note() {
    let (_tmp, store, path) = setup();
    let mut note = request(SOURCE, 3..=3, "fox");
    note.kind = Kind::Note;
    assert!(matches!(
        store.add(&path, SOURCE, &RenderOptions::default(), &note),
        Err(Error::NoteFromPage)
    ));
    assert!(!store.state_file(&path).exists());
}

#[test]
fn only_notes_take_a_comment_and_a_bad_id_changes_nothing() {
    let (_tmp, store, path) = setup();
    let comment = add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    let notes = store
        .add_notes(&path, SOURCE, &[new_note(0..7), new_note(0..7)])
        .unwrap();
    let done = store
        .comment_notes(
            &path,
            &[
                (notes[0].id, "why".into()),
                (notes[1].id, "and this".into()),
            ],
        )
        .unwrap();
    assert_eq!(done[0].comment, "why");
    assert_eq!(done[1].comment, "and this");

    let bad = [(notes[0].id, "changed".into()), (comment.id, "x".into())];
    assert!(
        matches!(store.comment_notes(&path, &bad), Err(Error::NotANote(id)) if id == comment.id)
    );
    let bad = [(notes[0].id, "changed".into()), (99, "x".into())];
    assert!(matches!(
        store.comment_notes(&path, &bad),
        Err(Error::NoSuchId(99))
    ));
    let stored = store.state(&path).unwrap().unwrap();
    assert_eq!(stored.annotations[1].comment, "why");
    assert_eq!(stored.annotations[0].comment, "say why");

    let long = [(notes[0].id, "x".repeat(MAX_COMMENT + 1))];
    assert!(matches!(
        store.comment_notes(&path, &long),
        Err(Error::TooLarge { .. })
    ));
}

#[test]
fn a_snapshot_is_replaced_kept_through_a_clear_and_pruned_with_its_file() {
    let (_tmp, store, path) = setup();
    assert!(matches!(store.read_snapshot(&path), Err(Error::NoSnapshot)));
    store.snapshot(&path, "first").unwrap();
    store.snapshot(&path, SOURCE).unwrap();
    assert_eq!(store.read_snapshot(&path).unwrap(), SOURCE);
    let snap = store.state_file(&path).with_extension("snap");
    assert_eq!(
        fs::metadata(&snap).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        store.files().unwrap().0,
        [],
        "a snapshot alone is no annotation"
    );

    add(&store, &path, SOURCE, 3..=3, "fox").unwrap();
    store.clear(&path, None).unwrap();
    assert_eq!(store.read_snapshot(&path).unwrap(), SOURCE);

    let old = SystemTime::now() - PRUNE_AFTER - Duration::from_secs(60);
    let state = fs::File::options()
        .write(true)
        .open(store.state_file(&path))
        .unwrap();
    state.set_modified(old).unwrap();
    store.prune_locked(SystemTime::now()).unwrap();
    assert!(!store.state_file(&path).exists());
    assert!(!snap.exists());
}

#[test]
fn a_snapshot_that_does_not_match_its_record_is_not_used() {
    let (_tmp, store, path) = setup();
    store.snapshot(&path, SOURCE).unwrap();
    fs::write(store.state_file(&path).with_extension("snap"), "tampered").unwrap();
    assert!(matches!(store.read_snapshot(&path), Err(Error::NoSnapshot)));
}

#[test]
fn snapshots_count_toward_the_store_size() {
    let (_tmp, store, path) = setup();
    let big = "x".repeat(MAX_SNAPSHOT as usize);
    assert!(matches!(
        store.snapshot(&path, &format!("{big}x")),
        Err(Error::TooLarge { .. })
    ));
    fake_state_file(&store, 1, MAX_TOTAL_BYTES - MAX_SNAPSHOT);
    assert!(matches!(store.snapshot(&path, &big), Err(Error::Full)));
    store.snapshot(&path, "small").unwrap();
    // The snapshot's bytes leave too little room for a comment that fits otherwise
    fs::OpenOptions::new()
        .write(true)
        .open(store.dir().join(format!("{:064x}.json", 1)))
        .unwrap()
        .set_len(MAX_TOTAL_BYTES - file_len(&store.state_file(&path)) - 5)
        .unwrap();
    assert!(matches!(
        add(&store, &path, SOURCE, 3..=3, "fox"),
        Err(Error::Full)
    ));
}

#[test]
fn a_snapshot_without_its_state_file_is_pruned() {
    let (_tmp, store, path) = setup();
    store.snapshot(&path, SOURCE).unwrap();
    fs::remove_file(store.state_file(&path)).unwrap();
    store.prune().unwrap();
    assert!(!store.state_file(&path).with_extension("snap").exists());
}

#[test]
fn an_old_snapshot_is_deleted_with_a_state_file_that_held_only_it() {
    let (_tmp, store, path) = setup();
    let other = path.with_file_name("other.md");
    store.snapshot(&path, SOURCE).unwrap();
    store.snapshot(&other, SOURCE).unwrap();
    add(&store, &other, SOURCE, 3..=3, "fox").unwrap();
    let later = SystemTime::now() + SNAPSHOT_AFTER + Duration::from_secs(60);
    store.prune_locked(later).unwrap();
    assert!(!store.state_file(&path).exists());
    assert!(!store.state_file(&path).with_extension("snap").exists());
    assert!(matches!(
        store.read_snapshot(&other),
        Err(Error::NoSnapshot)
    ));
    assert_eq!(store.state(&other).unwrap().unwrap().annotations.len(), 1);
}

#[test]
fn an_unknown_kind_is_read_listed_and_kept_on_rewrite() {
    let (_tmp, store, path) = setup();
    fs::create_dir_all(store.dir()).unwrap();
    let state = v1_state(&path).replace("\"kind\":\"delete\"", "\"kind\":\"question\"");
    assert!(
        state.contains("question"),
        "the fixture names its kind as expected"
    );
    fs::write(store.state_file(&path), state).unwrap();

    let read = store.state(&path).unwrap().unwrap();
    assert_eq!(read.annotations[0].kind, Kind::Other("question".into()));
    assert_eq!(at(SOURCE, &read.annotations[0]).status, Status::Anchored);

    // Another annotation's change rewrites the file without touching the unknown one
    let added = add(&store, &path, SOURCE, 3..=3, "dog").unwrap();
    store.clear(&path, Some(&[added.id])).unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(store.state_file(&path)).unwrap()).unwrap();
    assert_eq!(raw["annotations"][0]["kind"], "question");
    assert_eq!(raw["annotations"][0]["colour"], "red");
}

#[test]
fn the_page_cannot_add_an_unknown_kind() {
    let (_tmp, store, path) = setup();
    let mut other = request(SOURCE, 3..=3, "fox");
    other.kind = Kind::Other("question".into());
    assert!(matches!(
        store.add(&path, SOURCE, &RenderOptions::default(), &other),
        Err(Error::UnknownKind)
    ));
}

#[test]
fn an_unknown_approximate_reason_is_read_and_kept_on_rewrite() {
    let (_tmp, store, path) = setup();
    fs::create_dir_all(store.dir()).unwrap();
    let state = v1_state(&path).replace("\"approximate\":null", "\"approximate\":\"guessed\"");
    assert!(
        state.contains("guessed"),
        "the fixture names its reason as expected"
    );
    fs::write(store.state_file(&path), state).unwrap();
    let read = store.state(&path).unwrap().unwrap();
    assert_eq!(
        read.annotations[0].approximate,
        Some(Approx::Other("guessed".into()))
    );
    add(&store, &path, SOURCE, 3..=3, "dog").unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(store.state_file(&path)).unwrap()).unwrap();
    assert_eq!(raw["annotations"][0]["approximate"], "guessed");
}
