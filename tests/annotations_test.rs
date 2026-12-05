use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use birta::annotations::{Kind, Request, Store};
use birta::write::rev_of;
use birta_core::locate::Selection;
use birta_core::render::RenderOptions;
use predicates::prelude::*;

const NOTE: &str = "# Title\n\nThe quick brown fox jumps over the lazy dog.\n";

struct Env {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    state: PathBuf,
    note: PathBuf,
}

impl Env {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (home, state, notes) = (root.join("home"), root.join("state"), root.join("notes"));
        for dir in [&home, &state, &notes] {
            std::fs::create_dir(dir).unwrap();
        }
        let note = notes.join("note.md");
        std::fs::write(&note, NOTE).unwrap();
        Env {
            _tmp: tmp,
            home,
            state,
            note,
        }
    }

    fn store(&self) -> Store {
        Store::new(self.state.join("birta/annotations"))
    }

    fn annotate(&self, kind: Kind, quote: &str, comment: &str) -> u64 {
        let source = std::fs::read_to_string(&self.note).unwrap();
        let rev = rev_of(source.as_bytes());
        let request = Request {
            kind,
            comment,
            selection: Selection {
                lines: 3..=3,
                quote,
                prefix: "",
                suffix: "",
            },
            rev: &rev,
        };
        self.store()
            .add(&self.note, &source, &RenderOptions::default(), &request)
            .unwrap()
            .id
    }

    fn birta(&self) -> Command {
        let mut cmd = Command::cargo_bin("birta").unwrap();
        cmd.env("HOME", &self.home)
            .env("XDG_STATE_HOME", &self.state)
            .current_dir(self.note.parent().unwrap());
        cmd
    }

    fn json(&self, args: &[&str]) -> serde_json::Value {
        let out = self.birta().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

#[test]
fn json_lists_each_annotation_with_its_anchor() {
    let env = Env::new();
    env.annotate(Kind::Delete, "brown fox", "");
    env.annotate(Kind::Comment, "lazy dog", "say which dog");

    let json = env.json(&["--annotations", "note.md", "--json"]);
    assert_eq!(json["version"], 1);
    assert_eq!(json["path"], env.note.to_str().unwrap());
    assert_eq!(json["exists"], true);
    assert_eq!(json["rev"], rev_of(NOTE.as_bytes()));
    let list = json["annotations"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let first = &list[0];
    // The documented shape, exactly: a key added or renamed is a contract change
    let keys = |v: &serde_json::Value| {
        let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys(&json),
        ["annotations", "exists", "path", "rev", "version"]
    );
    assert_eq!(
        keys(first),
        [
            "annotated_rev",
            "approximate",
            "comment",
            "created",
            "id",
            "kind",
            "lines",
            "prefix",
            "quote",
            "range",
            "removed",
            "rendered_quote",
            "status",
            "suffix",
        ]
    );
    assert_eq!(first["id"], 1);
    assert_eq!(first["kind"], "delete");
    assert_eq!(first["comment"], "");
    assert_eq!(first["status"], "anchored");
    assert_eq!(first["quote"], "brown fox");
    assert_eq!(first["prefix"], "# Title\n\nThe quick ");
    assert_eq!(first["suffix"], " jumps over the lazy dog.\n");
    assert_eq!(first["rendered_quote"], "brown fox");
    assert_eq!(first["approximate"], serde_json::Value::Null);
    assert_eq!(first["annotated_rev"], rev_of(NOTE.as_bytes()));
    assert_eq!(first["lines"], serde_json::json!({"start": 3, "end": 3}));
    let range = &first["range"];
    let (start, end) = (
        range["start"].as_u64().unwrap() as usize,
        range["end"].as_u64().unwrap() as usize,
    );
    assert_eq!(&NOTE[start..end], "brown fox");
    assert_eq!(list[1]["kind"], "comment");
    assert_eq!(list[1]["comment"], "say which dog");
    assert!(first["created"].as_u64().unwrap() > 0);
}

#[test]
fn json_reanchors_against_the_file_as_it_is_now() {
    let env = Env::new();
    env.annotate(Kind::Delete, "brown fox", "");
    env.annotate(Kind::Comment, "lazy dog", "say which dog");
    let edited = format!("Intro.\n\n{}", NOTE.replace("lazy dog", "sleepy cat"));
    std::fs::write(&env.note, &edited).unwrap();

    let json = env.json(&["--annotations", "note.md", "--json"]);
    let list = json["annotations"].as_array().unwrap();
    assert_eq!(list[0]["status"], "moved");
    assert_eq!(list[0]["lines"], serde_json::json!({"start": 5, "end": 5}));
    let start = list[0]["range"]["start"].as_u64().unwrap() as usize;
    assert_eq!(&edited[start..start + "brown fox".len()], "brown fox");
    assert_eq!(list[1]["status"], "orphaned");
    assert_eq!(list[1]["range"], serde_json::Value::Null);
}

#[test]
fn a_deleted_note_still_lists_and_clears() {
    let env = Env::new();
    env.annotate(Kind::Comment, "fox", "why a fox");
    std::fs::remove_file(&env.note).unwrap();
    let json = env.json(&["--annotations", "note.md", "--json"]);
    assert_eq!(json["exists"], false);
    assert_eq!(json["rev"], serde_json::Value::Null);
    assert_eq!(json["annotations"][0]["status"], "orphaned");
    env.birta()
        .args(["--annotations", "note.md", "--clear"])
        .assert()
        .success()
        .stderr(predicate::str::contains("cleared #1"));
}

#[test]
fn text_lists_one_line_per_annotation() {
    let env = Env::new();
    env.annotate(Kind::Delete, "brown fox", "");
    env.annotate(Kind::Comment, "lazy dog", "say \x1b[31mwhich\ndog");
    env.birta()
        .args(["--annotations", "note.md"])
        .assert()
        .success()
        .stdout(
            "#1 [delete] L3 \"brown fox\"\n\
             #2 [comment] L3 \"lazy dog\" → \"say \\u{1b}[31mwhich\\ndog\"\n",
        );
}

#[test]
fn file_may_follow_the_flag_or_stand_alone() {
    let env = Env::new();
    env.annotate(Kind::Comment, "fox", "why");
    for args in [
        vec!["--annotations", "note.md"],
        vec!["note.md", "--annotations"],
        vec!["--annotations=note.md"],
    ] {
        env.birta()
            .args(&args)
            .assert()
            .success()
            .stdout(predicate::str::starts_with("#1 [comment] L3"));
    }
}

#[test]
fn without_a_file_lists_every_annotated_file() {
    let env = Env::new();
    env.annotate(Kind::Comment, "fox", "why");
    env.annotate(Kind::Comment, "dog", "why");
    env.birta()
        .arg("--annotations")
        .assert()
        .success()
        .stdout(format!("   2  {}\n", env.note.display()));
    let json = env.json(&["--annotations", "--json"]);
    assert_eq!(
        json,
        serde_json::json!({
            "version": 1,
            "files": [{"path": env.note.to_str().unwrap(), "count": 2, "exists": true}]
        })
    );
}

#[test]
fn clear_by_id_then_all() {
    let env = Env::new();
    for quote in ["brown", "fox", "dog"] {
        env.annotate(Kind::Comment, quote, "why");
    }
    env.birta()
        .args(["--annotations", "note.md", "--clear=1,#3,9"])
        .assert()
        .success()
        .stderr(predicate::str::contains("cleared #1, #3"))
        .stderr(predicate::str::contains("no annotation #9"))
        .stdout(predicate::str::starts_with("#2 [comment]"));

    let json = env.json(&["--annotations", "note.md", "--clear", "--json"]);
    assert_eq!(json["annotations"], serde_json::json!([]));
    // A cleared file is not listed
    let json = env.json(&["--annotations", "--json"]);
    assert_eq!(json["files"], serde_json::json!([]));
}

#[test]
fn clear_needs_a_file_and_valid_ids() {
    let env = Env::new();
    env.birta()
        .args(["--annotations", "--clear"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--clear needs a FILE"));
    env.birta()
        .args(["--annotations", "note.md", "--clear=x"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not an annotation id"));
    env.birta().args(["--clear", "note.md"]).assert().failure();
    env.birta().args(["--json", "note.md"]).assert().failure();
}

/// Every file under `dir`, with its content.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

#[test]
fn nothing_is_written_outside_the_state_directory() {
    let env = Env::new();
    env.annotate(Kind::Comment, "fox", "why");
    let root = env.home.parent().unwrap();
    let state = env.state.join("birta/annotations");
    let outside = |snap: BTreeMap<PathBuf, Vec<u8>>| {
        snap.into_iter()
            .filter(|(p, _)| !p.starts_with(&state))
            .collect::<BTreeMap<_, _>>()
    };
    let before = outside(snapshot(root));
    for args in [
        vec!["--annotations"],
        vec!["--annotations", "note.md", "--json"],
        vec!["--annotations", "note.md", "--clear=1"],
        vec!["--annotations", "note.md", "--clear"],
    ] {
        env.birta().args(&args).assert().success();
    }
    assert_eq!(outside(snapshot(root)), before);
}

#[test]
fn without_xdg_state_home_state_goes_under_home() {
    let env = Env::new();
    for xdg in [None, Some("relative/state")] {
        let mut cmd = env.birta();
        match xdg {
            Some(xdg) => cmd.env("XDG_STATE_HOME", xdg),
            None => cmd.env_remove("XDG_STATE_HOME"),
        };
        // A FILE never annotated makes nothing; listing and clearing it must not either
        cmd.args(["--annotations", "note.md", "--clear"])
            .assert()
            .success();
    }
    assert!(snapshot(&env.home).is_empty());

    let home_store = Store::new(env.home.join(".local/state/birta/annotations"));
    let source = NOTE;
    let rev = rev_of(source.as_bytes());
    let request = Request {
        kind: Kind::Comment,
        comment: "why",
        selection: Selection {
            lines: 3..=3,
            quote: "fox",
            prefix: "",
            suffix: "",
        },
        rev: &rev,
    };
    home_store
        .add(&env.note, source, &RenderOptions::default(), &request)
        .unwrap();
    env.birta()
        .env_remove("XDG_STATE_HOME")
        .args(["--annotations", "note.md"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("#1 [comment] L3"));
    env.birta()
        .env("XDG_STATE_HOME", "relative/state")
        .args(["--annotations", "note.md"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("#1 [comment] L3"));
}

const EDITED: &str = "# Title\n\nThe quick red fox jumps over the lazy dog.\n\nA new paragraph.\n";

#[test]
fn note_changes_marks_each_changed_range_since_the_snapshot() {
    let env = Env::new();
    let note = env.note.to_str().unwrap();
    env.birta()
        .args(["--annotations", note, "--note-changes"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--snapshot before editing"));
    env.birta()
        .args(["--annotations", note, "--snapshot"])
        .assert()
        .success()
        .stdout("");
    std::fs::write(&env.note, EDITED).unwrap();

    let made = env.json(&["--annotations", note, "--note-changes", "--json"]);
    let notes = made["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["kind"], "note");
    assert_eq!(notes[0]["quote"], "red");
    assert_eq!(notes[0]["rendered_quote"], "");
    assert_eq!(notes[0]["approximate"], serde_json::Value::Null);
    assert_eq!(notes[0]["status"], "anchored");
    let at = EDITED.find("red").unwrap();
    assert_eq!(
        notes[0]["range"],
        serde_json::json!({ "start": at, "end": at + 3 })
    );
    assert_eq!(
        notes[0]["lines"],
        serde_json::json!({ "start": 3, "end": 3 })
    );
    assert_eq!(notes[0]["comment"], "");
    assert_eq!(notes[1]["quote"], "A new paragraph.");
    assert_eq!(made["unplaced"], serde_json::json!([]));

    // A rerun finds the same ranges already marked
    env.birta()
        .args(["--annotations", note, "--note-changes"])
        .assert()
        .success()
        .stdout("")
        .stderr(predicate::str::contains("no new changes"));

    let listed = env.json(&["--annotations", note, "--json"]);
    assert_eq!(listed["annotations"].as_array().unwrap().len(), 2);
    assert_eq!(listed["annotations"][1]["kind"], "note");
}

#[test]
fn note_changes_prints_ids_quotes_and_lines_and_keeps_deleted_text() {
    let env = Env::new();
    let note = env.note.to_str().unwrap();
    env.birta()
        .args(["--annotations", note, "--snapshot"])
        .assert()
        .success();
    std::fs::write(
        &env.note,
        "# Title\n\nThe brown fox jumps over the lazy cat.\n",
    )
    .unwrap();
    env.birta()
        .args(["--annotations", note, "--note-changes"])
        .assert()
        .success()
        .stdout(
            "#1 [note] L3 \"brown\" (after deleting \"quick\")\n\
             #2 [note] L3 \"cat\"\n",
        );
    let listed = env.json(&["--annotations", note, "--json"]);
    assert_eq!(listed["annotations"][0]["removed"], "quick");
    assert_eq!(listed["annotations"][1]["removed"], serde_json::Value::Null);
}

#[test]
fn note_changes_since_a_git_revision() {
    let env = Env::new();
    let dir = env.note.parent().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["add", "note.md"]);
    git(&["commit", "-q", "-m", "first"]);
    std::fs::write(&env.note, EDITED).unwrap();
    let made = env.json(&[
        "--annotations",
        "note.md",
        "--note-changes",
        "--since",
        "HEAD",
        "--json",
    ]);
    assert_eq!(made["notes"].as_array().unwrap().len(), 2);
    env.birta()
        .args([
            "--annotations",
            "note.md",
            "--note-changes",
            "--since",
            "nope",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not a known revision"));
}

#[test]
fn note_comment_by_id_or_as_a_json_list() {
    let env = Env::new();
    let note = env.note.to_str().unwrap();
    env.birta()
        .args(["--annotations", note, "--snapshot"])
        .assert()
        .success();
    std::fs::write(&env.note, EDITED).unwrap();
    env.birta()
        .args(["--annotations", note, "--note-changes"])
        .assert()
        .success();
    let comment = env.annotate(Kind::Comment, "lazy dog", "why");

    env.birta()
        .args(["--annotations", note, "--note-comment", "1", "made it red"])
        .assert()
        .success()
        .stdout("#1 [note] L3 \"red\" → \"made it red\"\n");
    env.birta()
        .args(["--annotations", note, "--note-comment", "-"])
        .write_stdin(r#"[{"id": 1, "comment": "redder"}, {"id": 2, "comment": "new"}]"#)
        .assert()
        .success();
    let listed = env.json(&["--annotations", note, "--json"]);
    assert_eq!(listed["annotations"][0]["comment"], "redder");
    assert_eq!(listed["annotations"][1]["comment"], "new");

    let id = comment.to_string();
    env.birta()
        .args(["--annotations", note, "--note-comment", &id, "x"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is not a note"));
    env.birta()
        .args(["--annotations", note, "--note-comment", "-"])
        .write_stdin(r#"[{"id": 1, "comment": "lost"}, {"id": 99, "comment": "x"}]"#)
        .assert()
        .failure()
        .stderr(predicate::str::contains("no annotation #99"));
    let listed = env.json(&["--annotations", note, "--json"]);
    assert_eq!(
        listed["annotations"][0]["comment"], "redder",
        "nothing changed"
    );
    env.birta()
        .args(["--annotations", note, "--note-comment", "-"])
        .write_stdin("not json")
        .assert()
        .failure()
        .stderr(predicate::str::contains("expected a JSON list"));
}

#[test]
fn note_on_a_quote_a_range_or_lines() {
    let env = Env::new();
    let note = env.note.to_str().unwrap();
    let made = env.json(&[
        "--annotations",
        note,
        "--note",
        "--quote",
        "brown fox",
        "--comment",
        "why",
        "--json",
    ]);
    let a = &made["notes"][0];
    assert_eq!(a["quote"], "brown fox");
    assert_eq!(a["rendered_quote"], "");
    assert_eq!(a["comment"], "why");
    assert_eq!(a["lines"], serde_json::json!({ "start": 3, "end": 3 }));

    let made = env.json(&[
        "--annotations",
        note,
        "--note",
        "--quote",
        "o",
        "--occurrence",
        "2",
        "--json",
    ]);
    let second_o = NOTE.match_indices('o').nth(1).unwrap().0;
    assert_eq!(
        made["notes"][0]["range"],
        serde_json::json!({ "start": second_o, "end": second_o + 1 })
    );
    let made = env.json(&["--annotations", note, "--note", "--range", "2-7", "--json"]);
    assert_eq!(made["notes"][0]["quote"], "Title");
    let made = env.json(&["--annotations", note, "--note", "--lines", "1-3", "--json"]);
    assert_eq!(made["notes"][0]["quote"], NOTE.trim_end());
    assert_eq!(made["notes"][0]["approximate"], "lines");

    for (args, error) in [
        (&["--quote", "cat"][..], "not in"),
        (&["--quote", "o"], "--occurrence N"),
        (&["--quote", "o", "--occurrence", "99"], "appears"),
        (&["--range", "0-999"], "not whole characters"),
        (&["--range", "7-9"], "no text to mark"),
        (&["--lines", "4"], "the file has 3 lines"),
        (&["--lines", "3-1"], "expected A-B"),
        (&[], "required arguments"),
    ] {
        env.birta()
            .args(["--annotations", note, "--note"])
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains(error));
    }
}

#[test]
fn note_flags_need_a_file_and_each_other() {
    let env = Env::new();
    env.birta()
        .args(["--annotations", "--snapshot"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("needs a FILE"));
    for args in [
        &["--annotations", "note.md", "--snapshot", "--note-changes"][..],
        &[
            "--annotations",
            "note.md",
            "--note",
            "--quote",
            "x",
            "--range",
            "1-2",
        ],
        &["--annotations", "note.md", "--occurrence", "2"],
        &["--since", "HEAD"],
    ] {
        env.birta().args(args).assert().failure();
    }
}

#[test]
fn an_unknown_kind_is_listed_as_unknown() {
    let env = Env::new();
    let note = env.note.to_str().unwrap();
    env.annotate(Kind::Comment, "lazy dog", "why");
    let file = env.store().state_file(&env.note);
    let state = std::fs::read_to_string(&file)
        .unwrap()
        .replace("\"comment\": \"why\"", "\"comment\": \"\"")
        .replace("\"kind\": \"comment\"", "\"kind\": \"question\"");
    std::fs::write(&file, state).unwrap();
    env.birta()
        .args(["--annotations", note])
        .assert()
        .success()
        .stdout(predicate::str::contains("[question (unknown kind)]"));
    let listed = env.json(&["--annotations", note, "--json"]);
    assert_eq!(listed["annotations"][0]["kind"], "question");
}
