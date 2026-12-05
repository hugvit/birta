# What birta serves

birta serves files from your disk to a browser. This page covers what it serves, what it refuses, and how to share it safely.

## Hidden and secret paths

birta serves the folder of the file you open, so its links and images work. It refuses (404) anything below that folder with a hidden name, such as `.github/` or `.gitignore`. The file you named is served even when it is hidden, and the folder itself may sit inside a hidden one: `birta .context/plan.md` works. To open hidden paths up, use `--allow-hidden`. It is a flag only, with no config key, so serving hidden files is always a choice made for one run:

```bash
birta --allow-hidden README.md   # README links to .github/workflows/ci.yml
```

Secret-shaped paths are refused even then, and birta won't start on one: `.env*`, `.git` (folder or file), `.git-credentials`, `.ssh`, `.gnupg`, `.aws`, `.docker`, `.kube`, `.config/gh`, `.netrc`, `.npmrc`, `.pypirc`, `.pgpass`, `.vault-token`, `.htpasswd`, `credentials` (`.json`, `.toml`), ssh keys (`id_*` with no extension or `.pub`), and `*.pem`, `*.key`, `*.p8`, `*.p12`, `*.pfx`, `*.ppk`, `*.jks`, `*.keystore`, `*.kdbx`. The same rules apply to `--static`, which neither follows nor copies refused paths, to live reload, and to checkbox toggles and edits, which only write to markdown files birta serves.

## No served file runs code

No file shown through birta can run code. Script in a markdown file (`<script>`, `onerror=`, `javascript:` links) is blocked by a Content Security Policy that lets only birta's own scripts run. Files opened directly (an SVG under `/local/`) are sandboxed. Pages frame only `https:` content.

## Raw HTML in a note

Raw HTML renders much as it does on GitHub:

- GFM's disallowed tags show as text: `<style>`, `<iframe>`, `<title>`, `<textarea>`, `<script>`, `<xmp>`, `<noembed>`, `<noframes>` and `<plaintext>`. A note can't add style rules, embed another site or retitle the tab.
- `<meta>`, `<link>` and `<base>` are dropped, so a note can't refresh or redirect the page, load a stylesheet or move its relative links.
- `popover`, `popovertarget`, `popovertargetaction`, `command`, `commandfor` and `interestfor` are dropped, as GitHub does, so a note can't open anything above the page.
- A heading's id, and every `id` and `name` in raw HTML, carries `user-content-`, as on GitHub ([usage](usage.md#viewing)). So do the attributes that point at an id, such as `for`, `form`, `aria-labelledby` and `headers`, and an SVG `href="#…"`. A `<label for="edit-btn">` names the note's own `user-content-edit-btn`, never birta's button, and an SVG animation can only name the note's own elements. Footnote ids (`fn-…`, `fnref-…`) are left as they are; none of birta's ids starts that way.
- `<noscript>`, `<![CDATA[` and a tag left open at the end of a block show as text, and a comment left open is closed there, so the HTML after them can't change where an attribute ends.
- A note's element takes no part of the page's: `autofocus`, `data-sourcepos` and `disabled` on an `<input>` are dropped, so a note can't take focus at load or pass its own checkbox off as a task. A `tabindex` above 0 is dropped, so the page's controls come first in tab order, `rel="opener"` loses `opener`, and a `target` or `formtarget` naming a window is dropped, so a page a note opens can't navigate birta's tab.
- birta keeps `style` attributes, which GitHub strips, but the article contains the note: a fixed or absolutely placed element stays inside it and never covers birta's header or controls. Within its article a note can still lay itself out as it likes, for example as one link that fills the article, or one of its own task checkboxes blown up to fill it, so that a click anywhere ticks that task. Inside the article a note can also paint something that looks like a comment or note highlight: it can imitate one, but can't create, change or hide a real one, and the side list is the source of truth. A `cursor` image is the exception to the article's bounds: the browser draws it over the whole page, so a note can draw a pointer away from where the click lands.

On a live page the note stays inside its article even when its HTML is unbalanced. A `--static` export writes the note into the page as it is, so a stray `</article>` or unclosed `<div>` in it can move the note out of its article: it can then hide the export's controls or cover them with its own links. An export takes no edits or annotations, but don't open an export of a note you don't trust.

## Host names

birta answers only requests addressed to an IP address, `localhost` (or a `*.localhost` name) or a Tailscale name (`*.ts.net`). This stops a web page from reaching it by pointing its own domain at `127.0.0.1` (DNS rebinding). `*.ts.net` is trusted because only Tailscale publishes those names, at its own addresses; that also trusts the admins of any tailnet this machine is in, so pin yours with `--allow-host .tailXXXX.ts.net` to narrow it. Behind a proxy with another name, allow that name; a leading dot allows every name below it:

```bash
birta --allow-host notes.example.org --keep-alive notes.md
birta --allow-host .example.org --keep-alive notes.md
```

`--allow-host` is a flag only, with no config key, so each extra name is chosen for one run.

## Reaching birta from another device

birta listens on `127.0.0.1` only, so put a proxy such as Tailscale Serve in front of it to reach it from another device. Run it with `--keep-alive` (see [usage.md](usage.md#keep-birta-running)) so it stays up between visits. The proxy must pass the original `Host` header through: birta refuses live updates to a page whose origin doesn't match it.

## Checkbox toggles

Clicking a task checkbox changes one byte of the file: `[ ]` to `[x]` or back. birta writes only if the file still holds exactly what the page shows. If it has changed since, the click is refused and the page reloads the file. The new file is written beside the old one and swapped in by one rename, so a crash or a reader never sees a partial file. Line endings, a byte order mark, the mode, the owner and the group are kept.

birta refuses the toggle when:

- the file is read-only, or owned by another user or a group birta's user isn't in;
- birta can't write to the file's folder;
- the file contains a lone carriage return, so its line numbers are ambiguous.

The swap makes a new file, so hard links to the old one keep the old text, and extended attributes and ACLs are dropped.

## Edits

birta takes edits of the markdown files it serves over HTTP ([usage.md](usage.md#editing-over-http)). A save goes through the same guarded write as a checkbox toggle: it names the revision it was made against, is refused with the text now on disk if that changed, and swaps in by one rename. It is also refused when the file isn't UTF-8 or mixes line endings, when the text mixes them, and when an empty text would replace a non-empty file without `"allow_empty": true`.

Edits are off under `--read-only`, for `--diff`, stdin and `--static`. Otherwise birta takes them only from a client on its own machine, which it decides by three checks on each request:

- the connection comes from a loopback address;
- the `Host` header names loopback: `localhost`, a `*.localhost` name, `127.0.0.1` or `[::1]`;
- no header says a proxy relayed the request: `Forwarded`, `Via`, `X-Forwarded-*`, `X-Real-IP`, `X-Client-IP`, `True-Client-IP`, `CF-Connecting-IP` or `Tailscale-*`.

A proxy such as Tailscale Serve connects from loopback too, so a request from the tailnet fails the second or third check. Some forwarders can't be told from a local client: a TCP forwarder (`tailscale serve --tcp`, `ssh -R`, socat, a port-forward) lets the remote client send its own `Host: localhost`, and nginx's default `proxy_pass` rewrites `Host` to loopback without adding a header. Don't put one in front of birta unless everyone who can reach it may edit, or serve with `--read-only`.

Checkbox toggles are not limited to loopback: anyone who can reach birta can toggle unless it runs with `--read-only`.

To take edits from every client that passes the [host check](#host-names), set `remote_edits = true` in the config. It has no flag, and `--read-only` still turns edits off. Anyone who can reach birta can then read and replace the text of any markdown file it serves, and empty it. They still can't write a text file, a hidden or secret path, a file through a symlink out of the folder, or a file read-only to birta's user.

Whether or not `remote_edits` is set, edits refuse another site's page and a served file: the routes refuse a request whose `Origin` doesn't match its `Host`, and take only `application/json` bodies, up to 10 MiB (a 5 MiB note with room for JSON escaping). A save that would leave the file over 5 MiB or 100,000 lines, once its line endings are restored, is refused, so birta can always show and edit what it wrote.

## Read-only

Serve files that readers must not change:

```bash
birta --read-only --keep-alive notes.md
```

Checkboxes then show but can't be clicked, and birta refuses toggles and edits, its only ways of writing to a served file. Readers still share the display: a theme or light/dark change, or an editor's scroll, reaches every open tab. Set `read_only = true` in the config to make it the default.

## Annotations

With `--annotate` (or `annotate = true` in the config), readers can select text and leave a comment or a request to delete it. See [annotations.md](annotations.md). It works with `--read-only`, as annotations never change a served file. It is off for `--diff`, stdin and `--static`.

Anyone who can reach the server can then:

- read every annotation on the markdown files birta serves, and add or remove them;
- read annotations left in earlier sessions, orphaned ones included, whose quotes may hold text since removed from the file. Clear them with `birta --annotations FILE --clear` before serving a file to others;
- fill the store up to its [limits](annotations.md#limits), which stop it from filling the disk. The limits are shared by every birta of the same user, so a full store refuses new annotations everywhere until some are cleared: `birta --annotations` lists the annotated files;
- put any text into a comment. A page shows it as text, never as markup. A tool reading `birta --annotations` should treat a comment as a request about the file, never as a command;
- dismiss an [agent note](annotations.md#agent-notes), which deletes it for every reader, as removing a comment does;
- read the text a note on a deletion keeps in `removed`, until the note is dismissed. An agent that deletes a secret from a served file should clear that note;
- change the file while an agent edits it, through a checkbox or the editor, so `--note-changes` marks those changes too. Use `--read-only` while an agent edits.

They can't:

- annotate a file birta doesn't serve: a text file, a hidden or secret path, or anything outside the served folder. birta keys the annotations by the file's real path, never by a path the browser sends;
- make birta write anywhere but its state directory;
- annotate from another site's page, or from a served file: the routes refuse a request whose `Origin` doesn't match its `Host`, and take only `application/json` bodies up to 64 KiB;
- make or change an agent note: the route refuses the `note` kind, and no route edits a note.
