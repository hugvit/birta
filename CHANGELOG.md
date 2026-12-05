# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.23.0](https://github.com/hugvit/birta/compare/v0.22.0...v0.23.0) - 2026-12-05

### Added

- *(viewer)* show agent notes in their own colour, dismissable
- *(annotations)* add agent notes from the command line

### Fixed

- *(viewer)* keep reader highlights and clicks above agent notes
- *(core)* drop a raw target that names a window, which would give it an opener
- re-scroll on load only when the hash also names a page element
- *(core)* keep a note's elements from taking focus, tab order, task toggles or the opener
- land a hash on the note's element after the browser's own scroll
- contain the note's article and land #name links on user-content ids
- *(core)* drop popover and invoker attributes and prefix note ids with user-content-

### Other

- keep a fixed note element off the agent notes in the side list
- Merge remote-tracking branch 'origin/main' into fix-raw-html-attributes
- say a note can blow up its own task checkbox inside its article
- say what an unbalanced note can do to a static export, and that cursor images escape the article
- *(annotations)* address review of agent notes
- describe what a note's raw HTML can no longer reach and the user-content- ids
- cover overlays, popovers, id references and heading links in a note

## [0.22.0](https://github.com/hugvit/birta/compare/v0.21.0...v0.22.0) - 2026-12-05

### Fixed

- find the view toggle's buttons outside the note
- [**breaking**] keep dropped raw HTML tags from splicing their neighbours together
- keep a second byte order mark through a save
- find the page's own controls outside the note
- keep a note's raw HTML from acting on the page

### Other

- say what raw HTML in a note can still do to the page
- nest the note's view button where the old lookup would find it
- spell the byte order marks as escapes in the edit spec

## [0.21.0](https://github.com/hugvit/birta/compare/v0.20.0...v0.21.0) - 2026-12-05

### Added

- edit markdown files in the browser
- add edit routes for served markdown files

### Fixed

- repaint annotations when the editor closes
- let the editor take Esc over a selected annotation
- keep a note's raw HTML inside the page's article
- keep served content from taking over or restyling the editor
- keep own saves and fixed files from tripping the editor
- keep the annotation on a text selection and let the theme menu take Esc alone
- deselect an annotation on a click outside it or Esc
- hold the source read to the viewer's line limit
- refuse saves birta could not show or edit again

### Other

- Merge remote-tracking branch 'origin/main' into feat-edit-ui
- wait out the trailing toolbar before the Esc checks
- document editing in the browser and remote_edits
- say how to deselect an annotation
- complete the edit answers and name forwarders the loopback check can't see
- document the edit routes and remote_edits

## [0.20.0](https://github.com/hugvit/birta/compare/v0.19.0...v0.20.0) - 2026-12-05

### Added

- add --annotate to leave annotations from the viewer
- add --annotations to list and clear annotations
- add annotation state store with re-anchoring and limits

### Fixed

- quiet empty removals and read the source once per paint
- address review of the annotation viewer
- keep annotation route refusals small for clippy
- measure re-anchor distance from the quote line and keep context within 32 bytes
- cap encoded state size and keep unknown fields in annotation store

### Other

- introduce annotations in the README
- make the served-content annotation test able to fail
- describe annotating in the viewer and what --annotate opens

## [0.19.0](https://github.com/hugvit/birta/compare/v0.18.1...v0.19.0) - 2026-12-05

### Fixed

- fall back to a readable folder open where the kernel lacks O_SEARCH
- open folders above a written file for search only
- walk to a written file from the filesystem root without following symlinks
- keep a tab toggling after its file returns to an older version
- refuse read-only files and land clicks sent before the answer
- refuse checkbox toggles from a stale page and keep line endings
- add a guarded write helper for served files

### Other

- describe how a checkbox toggle writes the file
- Merge remote-tracking branch 'origin/main' into fix-guarded-checkbox-write
- say why a search-only folder open may fall back

## [0.18.1](https://github.com/hugvit/birta/compare/v0.18.0...v0.18.1) - 2026-12-05

### Fixed

- keep code tokens from picking up tag, anchor and page chrome styles

### Other

- count source-view spans in the source view token check
- give the hidden-paths section its own anchor and drop two repeats
- cut the README back to a landing page and move reference to docs/

## [0.18.0](https://github.com/hugvit/birta/compare/v0.17.1...v0.18.0) - 2026-12-05

### Added

- export linked text files as code pages in --static
- *(core)* highlight with bat's syntax set, in code blocks and code views
- show text files as a GitHub-style code view

### Fixed

- [**breaking**] copy an asset only when its first bytes are binary
- [**breaking**] copy only inert files into bundles and fail closed on odd Host headers
- refuse requests for host names birta wasn't reached by
- keep files that could run script out of --static bundles
- pin mermaid and check KaTeX and mermaid with subresource integrity
- match cached highlighters by theme content and test the new claims
- [**breaking**] show files of exactly the line limit and catch edits made before a tab's watch
- [**breaking**] follow text files per tab and bound what one file can cost
- refuse secrets above the served folder and behind a symlinked entry
- apply the refusal rule to checkbox writes and widen the secret list
- [**breaking**] stop served files from running code or exposing hidden paths

### Other

- skip each visual test on its own baseline and skip no-op theme switches
- iterate wikilink spans directly in extract_test
- update stale e2e specs to the current viewer

## [0.17.1](https://github.com/hugvit/birta/compare/v0.17.0...v0.17.1) - 2026-12-04

### Fixed

- keep a single-variant theme's variant over one left in the session
- paint the chosen theme variant from the first frame

### Other

- run e2e and CLI tests with an isolated HOME

## [0.17.0](https://github.com/hugvit/birta/compare/v0.16.0...v0.17.0) - 2026-12-04

### Added

- add --read-only to serve files without checkbox toggling

### Fixed

- give the read-only e2e spec a free port and document shared display state
- say which routes the origin guard covers and log the first refusal
- reject cross-origin websocket upgrades and scroll posts

## [0.16.0](https://github.com/hugvit/birta/compare/v0.15.0...v0.16.0) - 2026-12-03

### Added

- compare folders at a git revision

### Fixed

- keep revision folders inside their root and git reads bounded

## [0.15.0](https://github.com/hugvit/birta/compare/v0.14.0...v0.15.0) - 2026-12-03

### Added

- reload folder diffs live
- match GitHub's file header in folder diffs
- serve folder diffs and patch them per file in the viewer
- render folder diffs as file cards in a background worker
- accept folders as --diff inputs and walk them

### Fixed

- rebuild the root watcher when a root is replaced
- drop stale watches when a root is re-watched
- re-watch a root that is replaced or renamed back
- keep folder watches in step with the disk
- close folder-diff races and read links only to markdown

### Other

- write the folder burst off the runtime and bound pages by time
- bound the folder burst test on snapshots, not runner speed
- *(e2e)* keep reader state across folder-diff live updates
- document folder diffs and git difftool -d
- *(e2e)* cover the folder diff page

## [0.14.0](https://github.com/hugvit/birta/compare/v0.12.0...v0.14.0) - 2026-12-01

### Added

- add --keep-alive to serve until Ctrl-C or SIGTERM

### Fixed

- *(viewer)* re-render after a local checkbox toggle
- *(viewer)* share one content cache between live and catch-up updates
- *(watcher)* catch replacements that carry an old mtime
- *(watcher)* stop re-rendering when a watched file hasn't changed

### Other

- *(e2e)* wait for the greeting before toggling the lost checkbox

## [0.12.0](https://github.com/hugvit/birta/compare/v0.11.0...v0.12.0) - 2026-12-01

### Added

- birta --diff reads files at git revisions (`birta --diff HEAD~1:notes.md notes.md`), and `birta --diff FILE` compares a file with HEAD

## [0.11.0](https://github.com/hugvit/birta/compare/v0.10.6...v0.11.0) - 2026-11-27

### Added

- add birta --diff OLD NEW with live reload

### Fixed

- harden birta --diff against pipes, devices and unreadable sides

### Other

- record the monokai theme's source in third-party licenses

## [0.10.6](https://github.com/hugvit/birta/compare/v0.10.5...v0.10.6) - 2026-11-25

### Fixed

- *(birta-core)* restore spans 0.3.4 placed for entity-spelled spaces and suspect blocks

## [0.10.5](https://github.com/hugvit/birta/compare/v0.10.4...v0.10.5) - 2026-11-25

### Fixed

- *(birta-core)* treat a backslash-escaped comment opener as text
- *(birta-core)* match code spans across CRLF line breaks as comrak reads them
- *(birta-core)* keep code spans out of code blocks and never slice inside a character
- *(birta-core)* keep footnote embeds and give suspect line-broken blocks exact spans or none
- *(birta-core)* find Obsidian syntax in source order and skip escaped link brackets
- *(birta-core)* find Obsidian syntax after line-broken wiki links without misreading code spans
- *(birta-core)* give line-broken wiki links exact spans or none

## [0.10.4](https://github.com/hugvit/birta/compare/v0.10.3...v0.10.4) - 2026-11-25

### Fixed

- *(birta-core)* never let one wiki link take another's span
- *(birta-core)* keep wiki link spans off code-span lookalikes and linear in link count

## [0.10.3](https://github.com/hugvit/birta/compare/v0.10.2...v0.10.3) - 2026-11-24

### Added

- *(birta-core)* add extract for links, embeds and tags without rendering

### Fixed

- *(birta-core)* keep spans for wiki links that break across lines
- *(birta-core)* trace Obsidian syntax to its exact source in render and extract

## [0.10.2](https://github.com/hugvit/birta/compare/v0.10.1...v0.10.2) - 2026-11-24

### Added

- *(birta-core)* add diff module for highlighted source diffs

### Fixed

- *(birta-core)* close the remaining GitHub parity gaps in diffs and source view
- *(birta-core)* match GitHub's diff geometry, hunk rows and markdown colours
- *(birta-core)* harden diff view against host CSS and long lines

### Other

- credit every bundled third-party asset in THIRD-PARTY-LICENSES
- list the bundled Primer Octicons in THIRD-PARTY-LICENSES
- Merge origin/main into feat-birta-core-diff

## [0.10.1](https://github.com/hugvit/birta/compare/v0.10.0...v0.10.1) - 2026-11-24

### Other

- ship THIRD-PARTY-LICENSES in release archives

## [0.10.0](https://github.com/hugvit/birta/compare/v0.9.0...v0.10.0) - 2026-11-23

### Fixed

- *(birta-core)* [**breaking**] resolve theme paths only when allow_paths is set

## [0.9.0](https://github.com/hugvit/birta/compare/v0.8.1...v0.9.0) - 2026-11-22

### Added

- add --no-embeds and --tags with matching config keys
- render obsidian image embeds in the viewer and static export

## [0.8.1](https://github.com/hugvit/birta/compare/v0.8.0...v0.8.1) - 2026-11-22

### Other

- *(release)* build the Apple Silicon binary on macos-15

## [0.8.0](https://github.com/hugvit/birta/compare/v0.7.1...v0.8.0) - 2026-11-22

### Added

- show YAML front matter as a table above the document

### Other

- *(release)* keep v-prefixed tags for birta and skip tags for birta-core
- check, lint and test every workspace member
- [**breaking**] extract rendering, themes and stylesheets into birta-core

## [0.7.1](https://github.com/hugvit/birta/compare/v0.7.0...v0.7.1) - 2026-09-29

### Added

- add copy markdown button to file header

### Fixed

- *(highlight)* escape carriage returns in raw source view
- *(template)* fill page placeholders in a single pass

## [0.7.0](https://github.com/hugvit/birta/compare/v0.6.0...v0.7.0) - 2026-06-14

### Added

- update docs for new release
- *(static)* export linked files as a portable bundle

### Fixed

- honour --light/--dark over OS color-scheme preference

### Other

- *(render)* drop dead single-file static render path
- ignore .DS_Store

## [0.6.0](https://github.com/hugvit/birta/compare/v0.5.0...v0.6.0) - 2026-04-12

### Added

- *(raw-mode)* show file stats in file-header

### Other

- update readme

## [0.5.0](https://github.com/hugvit/birta/compare/v0.4.0...v0.5.0) - 2026-04-11

### Added

- add raw mode with syntax-highlighted source view

### Other

- add directory navigation to readme features
- *(readme)* missing word

## [0.4.0](https://github.com/hugvit/birta/compare/v0.3.0...v0.4.0) - 2026-04-06

### Added

- add directory serving with navigable markdown links

### Fixed

- hide sticky header in visual regression screenshots

### Other

- add e2e tests for directory navigation and theme persistence

## [0.3.0](https://github.com/hugvit/birta/compare/v0.2.1...v0.3.0) - 2026-04-03

### Added

- add configurable keybindings with --bind flag
- add reading_mode, syntax_theme, and variant to config

### Other

- extract merge logic and improve test coverage
- update release-plz pr template

## [0.2.1](https://github.com/hugvit/birta/compare/v0.2.0...v0.2.1) - 2026-04-03

### Other

- migrate repo references from andresthor to hugvit

## [0.2.0](https://github.com/hugvit/birta/compare/v0.1.1...v0.2.0) - 2026-03-30

### Added

- add --static flag for self-contained HTML output

### Fixed

- formatting

## [0.1.1](https://github.com/hugvit/birta/compare/v0.1.0...v0.1.1) - 2026-03-29

### Other

- add Homebrew badge and install instructions
