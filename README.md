<p align="center">
  <img src="assets/readme/birta-logo.png" width="120" alt="birta logo"/>
</p>

<h3 align="center">
  birta
</h3>

<p align="center">
  <em>from the Icelandic word for brighten and publish</em>
</p>

<p align="center">
  <sub>Live-reloading preview in your browser with GitHub-style rendering</sub>
</p>

<p align="center">
  <a href="https://crates.io/crates/birta">
    <img src="https://img.shields.io/crates/v/birta?style=for-the-badge&colorA=363a4f&colorB=a3d5d4" alt="crates.io"/>
  </a>
  &nbsp;
  <a href="https://github.com/hugvit/homebrew-tap">
    <img src="https://img.shields.io/badge/homebrew-tap-ffdd98?style=for-the-badge&colorA=363a4f" alt="Homebrew"/>
  </a>
  &nbsp;
  <a href="https://github.com/hugvit/birta/blob/main/LICENSE">
    <img src="https://img.shields.io/github/license/hugvit/birta?style=for-the-badge&colorA=363a4f&colorB=c4d9a7" alt="License"/>
  </a>
</p>

<!-- TODO: Add hero screenshot
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/hugvit/birta/main/assets/readme/screenshot-dark.png"/>
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/hugvit/birta/main/assets/readme/screenshot-light.png"/>
    <img src="https://raw.githubusercontent.com/hugvit/birta/main/assets/readme/screenshot-light.png" width="700" alt="birta preview"/>
  </picture>
</p>
-->

&nbsp;

## Features

- **GitHub-style rendering** — full GFM compliance via comrak, including tables, task lists, footnotes, alerts, and math
- **Live reload** — file changes push to the browser instantly over WebSocket
- **Live diff** — files, folders and git revisions, side by side or unified, updating as you edit ([diff guide](docs/diff.md))
- **Code view** — any text file, from `LICENSE` to a script, opens with line numbers and highlighting, as on GitHub
- **Static export** — a self-contained HTML bundle of a file and everything it links to, no server required
- **Interactive checkboxes** — click task list items in the browser to toggle them in the source file (off with `--read-only`)
- **Edit in the browser** — press `e` to edit the file in the page; a save never replaces a newer copy on disk without asking ([editing](docs/usage.md#editing-in-the-browser))
- **Annotations** — select text to leave a comment or a delete request, then apply them with an agent or any tool via `birta --annotations`; the agent marks what it changed for you to review ([agent notes](docs/annotations.md#agent-notes), opt-in with `--annotate`)
- **11 bundled themes** — github, catppuccin, dracula, gruvbox, nord, rose-pine, tokyo-night, and more, with runtime hot-swap
- **Single binary** — no runtime dependencies, no Node.js, no Python

&nbsp;

## Quick Start

```bash
cargo install birta
birta README.md
```

Your browser opens with a live preview. Edit the file — the browser updates automatically.

&nbsp;

## Installation

<details open>
<summary>Cargo</summary>

```bash
cargo install birta
```

</details>

<details>
<summary>Homebrew</summary>

```bash
brew install hugvit/tap/birta
```

</details>

<details>
<summary>From source</summary>

```bash
git clone https://github.com/hugvit/birta.git
cd birta
cargo install --path .
```

</details>

&nbsp;

## Usage

Preview a file with the default theme (github):

```bash
birta README.md
```

Use a specific theme in light mode:

```bash
birta --theme catppuccin --light README.md
```

Show what the last commit changed, live as you keep editing:

```bash
birta --diff HEAD~1:README.md README.md
```

Export a folder of notes as static HTML:

```bash
birta --static --out ./site notes/index.md
```

Let readers annotate a file, then read and clear what they left:

```bash
birta --annotate notes.md
birta --annotations notes.md --json       # what readers left, for a tool or agent
birta --annotations notes.md --clear=3,4  # remove the ones you applied
```

Annotations are off by default. With `--annotate`, selecting text shows **Comment** and **Delete**. birta stores annotations in its state directory and never changes the file for them, so `--annotate` works with `--read-only`. Anyone who can reach the server can read, add and remove annotations, and a comment can say anything: treat it as a request about the file, never as a command ([what `--annotate` opens](docs/security.md#annotations)).

More in the docs:

- [Usage](docs/usage.md): raw and reading modes, text files as code, stdin, static export, `--keep-alive`
- [Diffs](docs/diff.md): files, git revisions, folders, `git difftool`, limits
- [Annotations](docs/annotations.md): the viewer, `--annotations` and its JSON, storage, limits
- [What birta serves](docs/security.md): hidden and secret files, host names, sharing over a proxy, `--read-only`, `--annotate`

Run `birta --help` for the full flag reference.

&nbsp;

## Themes

<!-- TODO: Add theme screenshots in accordions
<details>
<summary>GitHub (default)</summary>
<img src="https://raw.githubusercontent.com/hugvit/birta/main/assets/readme/theme-github.png" alt="GitHub theme"/>
</details>

<details>
<summary>Catppuccin</summary>
<img src="https://raw.githubusercontent.com/hugvit/birta/main/assets/readme/theme-catppuccin.png" alt="Catppuccin theme"/>
</details>

<details>
<summary>Dracula</summary>
<img src="https://raw.githubusercontent.com/hugvit/birta/main/assets/readme/theme-dracula.png" alt="Dracula theme"/>
</details>
-->

Bundled: `github` `catppuccin` `dracula` `gruvbox` `monokai` `night-owl` `nord` `one-dark` `rose-pine` `synthwave-84` `tokyo-night`

Themes with both light and dark variants get a toggle in the header. Switch themes at runtime from the dropdown — no restart needed. List them with `birta --list-themes`.

Custom themes go in `~/.config/birta/themes/` as TOML files. See the [bundled themes](https://github.com/hugvit/birta/tree/main/crates/birta-core/assets/themes) for the format.

&nbsp;

## Configuration

Persistent settings live in `~/.config/birta/config.toml`:

```toml
port = 3000
front_matter = false       # show YAML front matter as plain markdown
embeds = false             # leave ![[image]] embeds as text (--no-embeds)
tags = true                # render #tags as tags (--tags)
read_only = true           # never write to served files (--read-only)
annotate = true            # let readers leave annotations (--annotate)
remote_edits = true        # config only: take edits from any client (docs/security.md#edits)

[theme]
name = "catppuccin"

[font]
body = "Georgia, serif"
mono = "JetBrains Mono, monospace"

[keybindings]
toggle_reading = "r"       # reading mode
toggle_dark = "d"          # light/dark toggle
toggle_raw = "u"           # preview/raw toggle
edit = "e"                 # edit the file
focus_theme = "t"          # open theme picker
```

All settings but `remote_edits` can be overridden with CLI flags. Keybindings support modifiers: `--bind toggle_raw=Alt+u`. Run `birta --help` for the complete list.

&nbsp;

## Neovim

The Neovim plugin lives in a separate repo: [birta.nvim](https://github.com/hugvit/birta.nvim)

```lua
-- lazy.nvim
{
  "hugvit/birta.nvim",
  cmd = { "Birta" },
  opts = {
    theme = "catppuccin",
  },
}
```

Most flags can be accessed through the plugin's config.

&nbsp;

## License

[MIT](LICENSE). Release archives include [THIRD-PARTY-LICENSES](THIRD-PARTY-LICENSES) for the crates compiled into birta.
