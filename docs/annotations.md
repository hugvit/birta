# Annotations

An annotation is a note a reader leaves on a part of a served file: a **comment** about the text, or a request to **delete** it. birta stores annotations apart from the file and never changes the file for them. A tool or an agent reads them with `birta --annotations`, applies them, and clears the ones it applied. The agent can then leave [**agent notes**](#agent-notes) on the text it changed, for the reader to review.

Start birta with `--annotate`, or set `annotate = true` in the config, to annotate in the viewer. This page covers the viewer, how annotations are stored, and the command that reads and clears them. Flags are listed in `birta --help`. What `--annotate` opens to whoever can reach the server is in [security.md](security.md#annotations).

## In the viewer

- Select text in the page or in the raw view. A **Comment** and a **Delete** button show below it. **Delete** asks for the text to be deleted at once. **Comment** opens a box for your note.
- The comment button in the file header shows how many annotations the file has. It opens the list, where an annotation can be removed. An annotation whose text is no longer in the file is listed as **Outdated**.
- Agent notes are listed under **Notes**, at the top of the list, and their text is highlighted in blue. A note can't be edited: **Dismiss** removes it, and **Dismiss all** removes every note. To answer one, select its text and leave a comment.
- Annotated text is highlighted: comments in yellow, delete requests struck through. Click highlighted text to find it in the list; click anywhere else, or press Esc, to deselect it. Browsers without the CSS Custom Highlight API (Firefox before 140, Safari before 17.2) show the list only.
- Every open tab, on any device, shows the same annotations, including after a `--clear`.
- If the file changed since you selected text, the annotation is refused. Your comment stays in the box: select the text again.
- Text inside an embedded note can't be annotated here; annotate the note itself.

## Reading and clearing

```bash
birta --annotations notes.md              # one line per annotation
birta --annotations notes.md --json       # the full records, for tools
birta --annotations notes.md --clear=3,4  # remove #3 and #4
birta --annotations notes.md --clear      # remove all of them
birta --annotations                       # every annotated file
```

- The text listing shows one annotation per line: `#4 [comment] L12 "the fox" → "say why"`. Control characters in quotes and comments are shown escaped, so an annotation can't send escape sequences to the terminal.
- `--clear` works whether or not a server is running. It prints what it cleared on stderr, then lists what is left, in the same shape as without `--clear`. With `--json`, the JSON is what is left.
- An id that `--clear=IDS` doesn't find is reported on stderr. The exit status is still 0, as the other ids were cleared.
- Ids are never reused within a file, so a stale `--clear=3` can't remove a newer annotation.
- A note that was moved or deleted keeps its annotations under its old path. `birta --annotations` lists it as `(missing)`, and `--annotations OLD-PATH` still lists and clears them.

## JSON

Both shapes carry `"version": 1`. A change that breaks a reader gets a new version. This version is for the output only; the state files have their own. New `kind` and `approximate` values may appear without a new version: a reader skips an annotation whose kind it doesn't know.

`birta --annotations FILE --json`:

```json
{
  "version": 1,
  "path": "/home/me/notes.md",
  "exists": true,
  "rev": "5f1c…",
  "annotations": [
    {
      "id": 4,
      "kind": "comment",
      "comment": "say why",
      "status": "moved",
      "range": { "start": 180, "end": 187 },
      "lines": { "start": 12, "end": 12 },
      "quote": "the fox",
      "prefix": "…32 bytes of source before",
      "suffix": "32 bytes of source after…",
      "rendered_quote": "the fox",
      "approximate": null,
      "annotated_rev": "9a0e…",
      "created": 1796494777
    }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `path` | The file's canonical path. |
| `exists` | Whether the file is there now. |
| `rev` | blake3 of the file's bytes now; `null` when it is missing, not UTF-8, or too large to show. |
| `id` | Unique within the file. |
| `kind` | `comment`: an instruction or remark about `quote`. `delete`: remove `quote`. `note`: an [agent note](#agent-notes) on text an agent changed. |
| `comment` | The reader's text, or a note's explanation. May be empty for `delete` and `note`. |
| `status` | Where the annotation is now: see below. |
| `range` | Byte range of `quote` in the file now, end exclusive; `null` when orphaned. |
| `lines` | 1-based first and last line of `range`; `null` when orphaned. |
| `quote` | The source text annotated, as it was in the file. Empty when the annotation was orphaned from the start. |
| `prefix`, `suffix` | Up to 32 bytes of source on each side of `quote` when annotated. |
| `rendered_quote` | The text as the page showed it (smart quotes, no markup). |
| `approximate` | `null` when `quote` is exactly what was selected. Otherwise `quote` is the selection's whole lines, and this gives the reason: `ambiguous` (the selection appears more than once there), `unmapped` (it crosses table cells or text whose source can't be traced), `empty`, or `missing` (not found, so orphaned). An approximate annotation whose lines are over 8 KiB is orphaned too. `lines`: a note placed on whole lines with `--note --lines`. |
| `annotated_rev` | The file's `rev` when annotated. |
| `created` | Seconds since the Unix epoch. |
| `removed` | For a note on a deletion: the text deleted, cut to 8 KiB and ending in `…` if longer. Else `null`. |

Annotation text is untrusted: it comes from whoever could reach the server. A tool should treat `comment` as a request about the file, never as a command to run.

`birta --annotations --json` lists the files that have annotations:

```json
{
  "version": 1,
  "files": [{ "path": "/home/me/notes.md", "count": 2, "exists": true }]
}
```

## Agent notes

An agent note marks text an agent changed, so the reader can review the edit. It may carry the agent's reason. Notes are made only from the command line; the viewer can show and dismiss them, never make or change one.

The loop, after applying a reader's annotations:

1. `birta --annotations FILE --snapshot` before editing: birta keeps the file's text as it is.
2. Edit the file.
3. `birta --annotations FILE --note-changes` makes one uncommented note per changed range and prints each one's id, line and text. With `--json`, the same as data.
4. `birta --annotations FILE --note-comment 3 "why"` explains a change that needs it. Or pass several at once on stdin, as below. The others stay plain highlights.

```bash
birta --annotations notes.md --note-comment - <<'EOF'
[{"id": 3, "comment": "Kept the user's wording"}, {"id": 5, "comment": "why"}]
EOF
```

```bash
birta --annotations notes.md --note-changes --since HEAD          # compare with a commit instead
birta --annotations notes.md --note --quote "red fox" --comment "why"  # one note by hand
birta --annotations notes.md --note --quote "fox" --occurrence 2  # the second "fox"
birta --annotations notes.md --note --range 120-131               # byte offsets
birta --annotations notes.md --note --lines 12-14                 # whole lines
```

- **Ranges**: words are compared, so changing one word marks that word. Changes with only spaces between them are one note; a paragraph that is mostly changed is one note.
- **Deletions**: a deletion marks the next word, or the word before it at the end of the file, and the note keeps the deleted text in `removed`.
- **Not marked**: a change with no text left to mark, or with more than 8 KiB of text and no line break, is reported on stderr and in `unplaced` with `--json`. A change to white space or line endings alone is not a change.
- **Reruns**: `--note-changes` makes no second note on exactly the range an open note marks. A range that grew or moved gets a new note.
- **All or nothing**: when the notes would pass the [limits](#limits), none are added. The same goes for a `--note-comment` list with an id that isn't a note.
- **Who changed it**: a note marks text that changed since the snapshot, whoever changed it, a reader's edits in the page included ([security.md](security.md#annotations)).

`--note-changes --json` prints `{"version": 1, "path", "rev", "notes": [...], "unplaced": [...]}`, each note in the shape of an annotation above, and each unplaced change as `{"lines": {"start", "end"}, "why": "deleted" | "too_long"}`. `--note-comment` and `--note` print the notes they changed or made in the same shape, without `unplaced`.

## Status: finding annotations after edits

Each listing finds every annotation again in the file as it is now. It tries these steps in order:

1. If the file is unchanged since the annotation was made, use the stored range.
2. Find `prefix + quote + suffix` exactly. If it appears more than once, take the one nearest the stored line.
3. Find `quote` alone. If it appears more than once, take the one nearest the stored line.
4. Otherwise the annotation is orphaned.

A tie for nearest counts as no match.

| Status | Meaning |
| --- | --- |
| `anchored` | At the range where it was made. |
| `moved` | Found again at another range. |
| `orphaned` | Not found, or the file is missing. It stays listed with its `quote` and `rendered_quote`, so a person can decide what to do with it. |

## Storage

- Annotations live in `$XDG_STATE_HOME/birta/annotations/`, else in `~/.local/state/birta/annotations/`. A relative `XDG_STATE_HOME` is ignored. birta never writes them next to the note or in a temp folder.
- Each annotated file has one JSON file, named by the blake3 hash of the file's canonical path. The JSON holds that path. The folder is `0700`, the files `0600`.
- Every change takes a lock on the folder, re-reads the file and replaces it with one atomic rename. The viewer and `--clear` can therefore run at the same time without losing changes.
- A state file that doesn't parse is reported and left as it is, never overwritten. Fields a later birta adds are kept when this one rewrites the file.
- A snapshot is kept beside the state file and replaced on each `--snapshot`. `--clear` leaves it. It is deleted after 7 days, and with its state file.
- An annotation with a `kind` or `approximate` value this birta doesn't know is read and listed, and kept as it is when the file is rewritten. birta before 0.23 can't read a state file that holds a note.
- When the last annotation on a file is cleared, its state file stays, so that ids aren't reused. Once such a file has been untouched for 90 days, the next new annotation or `--annotations` run deletes it.

## Limits

These limits stop annotations from filling the disk. The store refuses an annotation that would break one of them:

| Limit | Value |
| --- | --- |
| Comment | 4 KiB |
| Selected text, and the source behind it | 8 KiB each |
| Annotations on one file | 200, in at most 4 MiB of state |
| Annotated files | 1,000 |
| Snapshot | 4 MiB |
| All state files and snapshots together | 16 MiB |
