# Pushing templates to a local template repository: design

Status: built. Spans two repositories: the app (this one) and
`artwork-creator-templates` (its `make serve` server).

## Intent

The maintainer makes and edits templates in the app, but the templates repository holds
them as folders `templates/<id>/`. Getting a template there today takes an export to a
zip and copying files by hand (or installing a released one as an editable copy, editing
it, exporting it again). The goal is a short loop: edit in the app, **push** it into the
local clone of the templates repository, review with `git diff`, commit and release as
today.

## Goals, non-goals, anti-goals

- Goal: one action in the app writes an editable template into a local templates
  repository's working tree, at the right `templates/<id>/`, and shows what that
  repository's checks say about it.
- Goal: the repository's local preview (`make serve`) shows the pushed template at once,
  so the app's Available tab for that server can be compared with what was pushed.
- Non-goal: committing, tagging, releasing or pushing to GitHub. Neither the app nor the
  server runs git commands that change anything; git stays the undo and the review.
- Non-goal: pushing to a remote server, accounts, or pushing to the official repository
  from anywhere but its local clone.
- Non-goal: pushing read-only templates (provided, or installed read-only). Editing one
  already makes an editable copy, which can be pushed.
- Anti-goal: a web page open in a browser being able to write into the repository through
  the server (the server listens on 127.0.0.1, which any page can send requests to).
- Anti-goal: the push writing the app's own files into the repository (`thumbnail.jpg`,
  `imported.json`, `source.json`).

## Approaches considered (where an editable copy keeps its source)

1. **`repository` and `id` in `imported.json`** (picked). The file already exists for
   editable copies downloaded from a repository (it holds their fingerprint as installed),
   is never exported nor kept in projects, and isn't read as "installed read-only".
2. `source.json` for editable copies too: every reader of it (installed counts, updates,
   the Verified mark) assumes read-only and would need an "editable" flag. Rejected.
3. A field in `template.json`: exported and pushed, so it would reach the repository and
   others' copies. Rejected.

Picked by the user: option 1. Also decided by the user: an editable copy installed from a
repository records its source; a push of a template with a source goes to that source's
id without asking; a push of one without a source asks for the target; only editable
templates (`Origin::User`) can be pushed.

## The server (artwork-creator-templates)

`make serve` (`scripts/template_index.py serve`) is today a static server of `_site/`,
built once by `preview`. It gains an upload API on the same port:

- `serve` gets `--published URL`: the published index this working tree becomes
  (Makefile `PUBLISHED ?= https://bzhmaddog.github.io/artwork-creator-templates/templates.json`).
  `serve` also needs to know how to rebuild the preview (the `preview` output folder is
  the served folder; the controllers build too, as `make serve` does).
- `GET /api/upload` answers JSON
  `{"format": 1, "published": "<url>", "templates": ["cosmox-t16", ...]}`: that uploads are
  accepted, what this working tree is a copy of, and the ids it has (so the app can say
  "replaces the existing template").
- `PUT /api/upload/<id>`, body: the zip as the app exports it (`archive::export`: the
  template's files in one top folder, whatever its name). Answers
  `{"id": ..., "created": bool, "problems": [...], "warnings": [...], "ignored": [...]}`
  (200), or `{"error": "..."}` with 400 (bad id, bad zip, template.json or template.svg
  unreadable), 403 (refused request) or 413 (too large).
- **What it writes:** only `template.json`, `template.svg` and the reference file
  template.json names, read with the same rules as `read_template` (no symlinks, no
  paths outside the folder, no hidden files). Anything else in the zip
  (`thumbnail.jpg`, `imported.json`, others) is left out and listed in `ignored`. In
  `templates/<id>/`, those files are replaced (a reference no longer named is removed);
  `README.md` and anything else already there is kept. Written into a hidden staging
  folder first, then moved, so a failure leaves the folder as it was.
- **Problems** are `read_template(..., problems=[])`'s, written anyway (the preview lists
  templates with problems; `make validate` refuses them). **Warnings**: the released
  version's files changed without a new version (`changed_since_release`).
- **The name:** a push that replaces an existing template is an update: the template keeps
  the name its `template.json` in the repository has, whatever name the pushed one has
  (an editable copy is named "T16 - imported" in the app). Only a new template takes the
  pushed name. Decided by the user ("it takes the name of the source").
- **Uncommitted changes** in `templates/<id>/` are overwritten without asking. Decided by
  the user.
- Then the preview is rebuilt (one at a time, under a lock; requests are served by a
  threading server), into a staging folder swapped in once complete, controllers.json
  included, so nothing goes missing while it's served; the PUT answers after the swap.
  Builder's call: how to avoid downloading the released versions' thumbnails again on
  each push (reuse the ones the served folder already has).
- **Refused requests (403):** any request carrying an `Origin` header, or a `Host` that
  isn't `127.0.0.1:<port>` or `localhost:<port>` (DNS rebinding), or a PUT without
  `Content-Type: application/zip`. A browser can't send a cross-site PUT without a CORS
  preflight, which the server never answers with permission. Size limit: 256 MiB, as the
  app's import (`archive::MAX_SIZE`).
- Tests in `tests/test_template_index.py` (a server on port 0 in a thread, against a
  temporary repository as `tests/repo.py` makes). Docs: README.md, docs/design.md,
  the Makefile's header.

## The app

### The source of an editable copy

- `imported.json` becomes `{"fingerprint": "...", "repository": "<index url>", "id": "<id>"}`;
  `repository` and `id` are optional (files from before have only the fingerprint).
  An editable copy installed from a repository writes all three (`archive::install` needs
  the repository and id even though the copy has no `Source` any more:
  `template_import.rs` takes `imported.source` away for editable copies today).
- A push of a template without a source writes `repository` (the server's `published`
  URL) and `id` into `imported.json` once it succeeds, creating the file if needed. It
  doesn't add a fingerprint where there was none, so a later install doesn't silently
  replace it.
- Renaming in the editor, or "Keep both", keeps the file as other fields are kept (to
  check while building: copies made by the template editor's Save as should not inherit
  it).

### Push targets

- A push target is a repository of the Repositories tab whose index URL is on
  `127.0.0.1` or `localhost` and whose `<base>/api/upload` answers (base: the index URL
  without its file name). Asked in the background, with a short timeout, when the
  manager opens and on its refresh button; never at startup.
- A source matches a target when its `repository` is the target's `published` URL, or
  the target's own index URL (a template installed from the local preview).
- Targets are told apart by what their `/api/upload` answers and the server they reach:
  the same server added as `127.0.0.1` and `localhost` counts once. When a source
  matches several distinct targets (two clones on different ports), the push opens the
  dialog with its target drop-down limited to those, the id fixed to the source's.

### Pushing

- An icon button **Push to repository** on the Installed tab's cards of editable
  templates, beside Export, shown only while at least one push target answers. Tooltip
  text, translation keys (`locales/en-US.json`, `fr-FR.json`, `en-GB.json` when
  spelled differently), its description in `docs/specs.md` and an icon, as the
  card's other buttons. A card button has no keyboard shortcut.
- **With a source and a matching target:** pushes at once to that id.
- **Without a source** (or with one no target matches): a small dialog asks the target
  repository (a drop-down, when there are several) and the id, filled with a suggestion
  (vendor and name in lowercase with hyphens: `cosmox-t16`), checked live against the
  id rule (lowercase letters, digits, single hyphens), and "Replaces the template of that
  id" when the server lists it. **Push** and **Cancel**.
- The push sends `archive::export`'s bytes (built in memory instead of a file) in a
  background job, with the window's usual spinner. Then a message: pushed to
  `templates/<id>`, created or replaced, with the problems, warnings and ignored files
  if any; an error message on failure.
- After a push, the Available tab's index for that server is downloaded again.

### Problems

A template with errors (`check::has_errors(&entry.problems)`) can't be pushed: the push
is refused with a message listing them (the template editor doesn't save one, so this
should not happen; decided by the user).

### HTTP

Release builds refuse `http://` today (`src/render/effects/repository.rs`, debug builds
only). Decided: `http://` is accepted in every build for `127.0.0.1` and `localhost` only,
for template indexes, their files and pushes (the plugins' rule can stay as it is).

## Left to the builder

- The exact module split (an `upload` module in `src/template/` next to
  `repository.rs`), job plumbing, and how the dialog is laid out (following
  docs/ui-style.md).
- Error texts, and the toast versus popup for the result (follow the import's).
- A template without a version (rare: the editor gives new ones `1.0`) is written with
  the server's problem, as any other problem.
- Tests on both sides: the app against a local `TcpListener` stub, as
  `render/effects/repository.rs` tests do.

