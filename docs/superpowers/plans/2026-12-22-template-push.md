# Template push Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Push an editable template from the app into a local clone of the templates repository through an upload API on its `make serve` server.

**Architecture:** The templates repository's server (`scripts/template_index.py serve`) gains `GET /api/upload` and `PUT /api/upload/<id>`; a new `scripts/template_upload.py` writes a pushed zip into `templates/<id>/` and the preview is rebuilt and swapped in. The app records an editable copy's source in `imported.json`, finds push targets among its local repositories (`src/template/upload.rs`), and pushes from a button on the Installed tab's cards.

**Tech Stack:** Python 3.11 standard library (`http.server`, `zipfile`); Rust, egui, `ureq` 3, `zip` 9, `serde_json`.

**Spec:** `artwork-creator-app/docs/superpowers/specs/2026-12-22-template-push-design.md`

## Global Constraints

- **Git:** never commit, push or tag (workspace CLAUDE.md). Work on a local branch `template-push` in each repository, made from an up-to-date `main` (`git pull --ff-only`; check `git status` first). Each task ends with its changes left unstaged.
- Never read `.env` or `.envrc` files.
- U.S. English in code, comments, docs and UI texts.
- Templates repository: standard library only in scripts (Pillow only for drawing); Python 3.11+; checks: `make check`, format: `make fmt`.
- App: checks `make test`, plus `cargo fmt` and `cargo clippy --all-targets`; follow docs/ui-style.md and docs/conventions.md "Consistency"; translation keys upper snake case saying what the text is for, in `locales/en-US.json` and `locales/fr-FR.json` (`en-GB.json` only for texts spelled differently).
- Ids: lowercase letters, digits, single hyphens (`template_index.ID_RE`).
- Upload size limit: 256 MiB (the app's `archive::MAX_SIZE`).
- Published index default: `https://bzhmaddog.github.io/artwork-creator-templates/templates.json`.
- Files a push writes: `template.json`, `template.svg`, the reference `template.json` names. Never `thumbnail.jpg`, `imported.json`, `source.json`.
- A push that replaces an existing template keeps the name in the repository's `template.json`; uncommitted changes in the folder are overwritten without asking.
- Only `Origin::User` templates can be pushed; one with errors (`check::has_errors`) is refused before sending.
- `http://` accepted in every build for `127.0.0.1` and `localhost` only, for template indexes, their files and pushes; plugins keep `allowed_scheme` as it is.

## Review Focus

- A zip with `../`, absolute or symlink entries: refused with 400, nothing written in `templates/` (test in Task 1).
- Replacing a folder that has `README.md` and an old reference under another name: README kept, old reference removed (Task 1).
- A request a browser could send (an `Origin` header, a `Host` of another name, a PUT that isn't `application/zip`): 403, nothing written (Task 2).
- The server stopped between finding it and pushing: an error message, `imported.json` untouched (Task 5).
- Two pushes at once: both written, the preview rebuilt one at a time and never missing while served (Task 2).

---

## Templates repository (`artwork-creator-templates`)

### Task 1: Write a pushed zip into `templates/<id>/`

**Files:**
- Create: `scripts/template_upload.py`
- Test: `tests/test_template_upload.py` (uses `tests/repo.py`'s `RepoTestCase`, `config()`, `SVG`)

**Interfaces:**
- Produces: `template_upload.write_upload(template_id: str, data: bytes) -> dict` returning `{"id": str, "created": bool, "problems": list[str], "warnings": list[str], "ignored": list[str]}`; raises `template_index.Error` for a refused upload (bad id, not a zip, no or several top folders holding `template.json`, unsafe entries, `template.json`/`template.svg` unreadable). `MAX_UPLOAD = 256 * 1024 * 1024`.

- [ ] **Step 1: Write the failing tests** (a helper builds a zip like the app's: files under one top folder named `"Acme - Pad - imported"`)

```python
def test_a_new_template_is_written_with_only_its_files(self):
    r = write_upload("acme-pad", app_zip({"template.json": cfg, "template.svg": SVG,
                                          "thumbnail.jpg": b"x", "imported.json": b"{}"}))
    self.assertEqual(r["created"], True)
    self.assertEqual(sorted(p.name for p in (self.root / "templates/acme-pad").iterdir()),
                     ["template.json", "template.svg"])
    self.assertEqual(sorted(r["ignored"]), ["imported.json", "thumbnail.jpg"])

def test_replacing_keeps_the_readme_and_the_repository_name(self):
    # existing folder: name "Pad", README.md, reference old.png named by template.json
    # pushed: name "Pad - imported", reference new.png
    r = write_upload("acme-pad", pushed)
    self.assertFalse(r["created"])
    self.assertEqual(json.loads(cfg_path.read_text())["name"], "Pad")
    self.assertTrue((folder / "README.md").exists())
    self.assertFalse((folder / "old.png").exists())
    self.assertTrue((folder / "new.png").exists())

def test_unsafe_entries_are_refused_and_nothing_written(self):
    for name in ("../evil.txt", "/abs/template.json", "x/../../evil"):
        with self.assertRaises(template_index.Error):
            write_upload("acme-pad", app_zip({"template.json": cfg, "template.svg": SVG}, extra=name))
    self.assertFalse((self.root / "templates/acme-pad").exists())
    # also: a zip entry with symlink mode (external_attr 0o120777 << 16) is refused

def test_bad_ids_and_non_zips_are_refused(self):
    for bad in ("Acme", "a--b", "../x", ""):
        with self.assertRaises(template_index.Error): write_upload(bad, good_zip)
    with self.assertRaises(template_index.Error): write_upload("acme-pad", b"not a zip")

def test_problems_are_returned_and_the_template_written_anyway(self):
    r = write_upload("acme-pad", app_zip({"template.json": json.dumps(config(version="1")), "template.svg": SVG}))
    self.assertTrue(r["problems"])
    self.assertTrue((self.root / "templates/acme-pad/template.json").exists())

def test_a_released_version_changed_is_a_warning(self):
    # git repo in self.root with tag acme-pad-1.0 (as the existing changed_since_release tests set up),
    # push a different SVG at version 1.0
    self.assertTrue(any("1.0" in w for w in write_upload("acme-pad", changed)["warnings"]))

def test_a_failed_write_leaves_the_folder_as_it_was(self):
    # mock os.replace / shutil.move to raise OSError on the final move: original files unchanged, no hidden staging folder left
```

- [ ] **Step 2: Run them to see them fail**

Run: `.venv/bin/python -m unittest tests.test_template_upload -v`
Expected: FAIL, `ModuleNotFoundError: template_upload`

- [ ] **Step 3: Implement `write_upload`**

Read the zip with `zipfile` in memory; reject entries whose normalized path is absolute, contains `..`, or has symlink mode; find the single folder (or the top level) holding `template.json`; keep `CONFIG`, `DRAWING` and the reference the pushed `template.json` names; list everything else (hidden files and macOS `__MACOSX` entries silently skipped) in `ignored`. When `templates/<id>/template.json` exists, set the pushed config's `"name"` to its name before writing (`json.dumps(indent=2, ensure_ascii=False) + "\n"`). Build the new folder in `templates/.<id>.upload`: copy every existing file that is not `CONFIG`, `DRAWING` or the old reference, then the pushed files; swap with renames (old folder to `.<id>.replaced`, staged to `<id>`, remove the old; restore on failure). Then `template_index.read_template(folder, strays=[], problems=problems)` and `template_index.changed_since_release(id, version)` (`True` → warning `"<id> <version> is released and its files changed: raise its version"`).

- [ ] **Step 4: Run the tests**

Run: `.venv/bin/python -m unittest tests.test_template_upload -v`
Expected: PASS

- [ ] **Step 5: Checkpoint** — `make check` passes; changes left unstaged.

### Task 2: The upload API on `make serve`

**Files:**
- Modify: `scripts/template_index.py` (`NoCacheHandler`, `cmd_serve`, `cmd_preview`/`released_elsewhere`, `main`'s `serve` parser, module docstring)
- Modify: `Makefile` (`PUBLISHED ?=`, `serve` target, header comment)
- Modify: `README.md`, `docs/design.md` (a "Pushing from the app" section), `CLAUDE.md` (one line under Scripts or the page)
- Test: `tests/test_template_index.py` (new `UploadServerTest`)

**Interfaces:**
- Consumes: `template_upload.write_upload`, `template_upload.MAX_UPLOAD`.
- Produces: `serve DIR [--port N] [--published URL]`. `GET /api/upload` → 200 `{"format": 1, "published": URL, "templates": [ids of template_dirs()]}`. `PUT /api/upload/<id>` → 200 `write_upload`'s dict; 400/403/413 `{"error": str}`. `rebuild_preview(out: Path) -> None`.

- [ ] **Step 1: Write the failing tests** (server on port 0 in a thread, `self.root` repository, `urllib.request`)

```python
def test_get_says_uploads_are_accepted(self):
    self.assertEqual(get_json("/api/upload"), {"format": 1, "published": PUB, "templates": ["acme-pad"]})

def test_put_writes_and_rebuilds_the_preview(self):
    r = put("/api/upload/acme-new", good_zip)
    self.assertEqual(r.status, 200)
    self.assertIn("acme-new", [t["id"] for t in json.loads((out / "templates.json").read_text())["templates"]])

def test_browser_requests_are_refused(self):
    for headers in ({"Origin": "https://evil.example"}, {"Host": "evil.example:1234"},
                    {"Content-Type": "text/plain"}):
        self.assertEqual(put("/api/upload/acme-new", good_zip, headers).status, 403)
    self.assertFalse((self.root / "templates/acme-new").exists())

def test_too_large_is_refused_before_reading(self):
    # Content-Length: MAX_UPLOAD + 1 → 413
def test_a_bad_zip_is_400_with_its_error(self): ...
def test_two_pushes_at_once_both_land(self):
    # two threads PUT acme-a and acme-b; both 200; templates.json lists both; out/templates.json exists after each
```

Rebuilding in the tests: patch `released_elsewhere`'s download so no network is used.

- [ ] **Step 2: Run them to see them fail**

Run: `.venv/bin/python -m unittest tests.test_template_index.UploadServerTest -v`
Expected: FAIL (404 / 501 for PUT)

- [ ] **Step 3: Implement**

`UploadHandler(NoCacheHandler)` with class attributes `published` and `preview_dir` (set by `cmd_serve` through a subclass or `functools.partial`). Every `/api/` request checks: no `Origin` header, `Host` is `127.0.0.1:<port>` or `localhost:<port>`; PUT also `Content-Type: application/zip` and `Content-Length` ≤ `MAX_UPLOAD`. Answers JSON. A module-level `threading.Lock` around `write_upload` + `rebuild_preview`. `rebuild_preview(out)` runs `cmd_preview` into `out.with_name(out.name + ".new")`, builds `controllers.json` into it (`subprocess.run([sys.executable, str(ROOT / "scripts/controllers.py"), "build", path], check=True)`, as the Makefile does), then swaps folders with renames. `released_elsewhere` takes `reuse: Path | None` and copies a thumbnail already in the served folder instead of downloading it. Answer after the swap. Makefile: `PUBLISHED ?= https://bzhmaddog.github.io/artwork-creator-templates/templates.json`, `serve` passes `--published $(PUBLISHED)`; header lists the API.

- [ ] **Step 4: Run the tests**, then `make check`. Expected: PASS.

- [ ] **Step 5: Try it by hand:** `make serve`, then `curl -s 127.0.0.1:8766/api/upload` and `curl -s -X PUT -H 'Content-Type: application/zip' --data-binary @<exported>.zip 127.0.0.1:8766/api/upload/test-push`; `git status` shows `templates/test-push/`; delete it afterward. Checkpoint: changes unstaged.

---

## App repository (`artwork-creator-app`)

### Task 3: Plain HTTP to the local machine for templates

**Files:**
- Modify: `src/render/effects/repository.rs` (next to `allowed_scheme`)
- Modify: the template downloads' scheme check (`src/template/repository.rs` and the shared `plugins::get_text` / `get_file` / `get_list` paths it calls)

**Interfaces:**
- Produces: `pub(crate) fn is_loopback_http(url: &str) -> bool` (scheme `http://`, host exactly `127.0.0.1` or `localhost`, any port); template fetches accept `allowed_scheme(url).is_ok() || is_loopback_http(url)`; plugin fetches unchanged.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn loopback_http_is_local() {
    assert!(is_loopback_http("http://127.0.0.1:8766/templates.json"));
    assert!(is_loopback_http("http://localhost:8766/templates.json"));
    assert!(!is_loopback_http("http://127.0.0.1.evil.com/templates.json"));
    assert!(!is_loopback_http("http://localhost@evil.com/x"));
    assert!(!is_loopback_http("http://192.168.1.2/templates.json"));
    assert!(!is_loopback_http("https://127.0.0.1/templates.json"));
}
```
Plus a test in `src/template/repository.rs` that a template index on a local `TcpListener` stub is fetched (it runs in debug too, so it pins that the template path calls the new check: assert the check function used by template fetches accepts `http://127.0.0.1:<port>/` and refuses `http://example.com/` when given `release = true`, by making the check `fn template_scheme_ok(url: &str, debug: bool) -> bool` testable).

- [ ] **Step 2: Run:** `cargo test is_loopback` — FAIL (not defined).
- [ ] **Step 3: Implement** `is_loopback_http` (parse authority up to the first `/`; reject any `@`; host before `:`) and route template fetches through `template_scheme_ok(url, cfg!(debug_assertions))`.
- [ ] **Step 4: Run:** `cargo test is_loopback template_scheme` — PASS.
- [ ] **Step 5: Checkpoint** — unstaged.

### Task 4: An editable copy remembers its source

**Files:**
- Modify: `src/template/archive.rs` (`Imported`, `install`, `unchanged_since_import`, `IMPORTED_FILE`)
- Modify: `src/app/template_import.rs` (`make_editable_copy`)
- Test: `src/template/archive.rs` tests, `src/app/template_import.rs` tests

**Interfaces:**
- Produces:
  ```rust
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct ImportedMarker {
      #[serde(default, skip_serializing_if = "Option::is_none")] pub fingerprint: Option<String>,
      #[serde(default, skip_serializing_if = "Option::is_none")] pub repository: Option<String>,
      #[serde(default, skip_serializing_if = "Option::is_none")] pub id: Option<String>,
  }
  impl ImportedMarker {
      pub fn read(folder: &Path) -> Option<Self>;
      pub fn write(&self, folder: &Path) -> Result<(), String>;
      /// The repository and id when both are set.
      pub fn source(&self) -> Option<(&str, &str)>;
  }
  ```
  `Imported` gains `pub copied_from: Option<(String, String)>` (repository, id), set by `make_editable_copy` from the source it takes away and kept by `rename`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn an_editable_copy_from_a_repository_records_its_source() {
    // install a downloaded editable copy (copied_from = Some(("http://127.0.0.1:8766/templates.json", "acme-pad")))
    let m = ImportedMarker::read(&folder).unwrap();
    assert_eq!(m.source(), Some(("http://127.0.0.1:8766/templates.json", "acme-pad")));
    assert!(m.fingerprint.is_some());
}
#[test]
fn an_old_marker_with_only_a_fingerprint_still_reads() {
    // write {"fingerprint":"abc"}: read → fingerprint Some, source() None; unchanged_since_import works as before
}
#[test]
fn a_zip_picked_by_hand_writes_no_marker() { ... }
#[test]
fn save_as_in_the_editor_does_not_copy_the_marker() {
    // the editor's copy of a template with imported.json has none
}
```
and in template_import.rs: `make_editable_copy` of a downloaded template sets `copied_from` and the name gets " - imported" as before.

- [ ] **Step 2: Run:** `cargo test archive:: template_import::` — FAIL.
- [ ] **Step 3: Implement**: `install` writes the marker for `downloaded && source.is_none()` with fingerprint plus `copied_from`; `unchanged_since_import` reads `ImportedMarker`.
- [ ] **Step 4: Run** the same — PASS; `make test` passes.
- [ ] **Step 5: Checkpoint** — unstaged.

### Task 5: Push targets and the push request

**Files:**
- Create: `src/template/upload.rs` (declared in `src/template/mod.rs`)
- Modify: `src/template/archive.rs` (`export` split)
- Test: `src/template/upload.rs` tests (a `TcpListener` stub answering GET and PUT, like `render/effects/repository.rs`'s test server)

**Interfaces:**
- Consumes: `ImportedMarker` (Task 4), `is_loopback_http` (Task 3).
- Produces:
  ```rust
  pub fn archive::export_bytes(entry: &TemplateEntry) -> Result<Vec<u8>, String>; // export() writes these
  pub struct Target { pub index_url: String, pub api: String, pub published: String, pub templates: Vec<String> }
  pub fn probe(index_url: &str) -> Result<Target, String>;          // GET <base>/api/upload, 3 s timeout
  pub fn targets(index_urls: &[String]) -> Vec<Target>;             // loopback ones only, probed, deduplicated
  pub fn matching<'a>(targets: &'a [Target], repository: &str) -> Vec<&'a Target>; // published or index_url equal
  #[derive(Debug, Deserialize)]
  pub struct Pushed { pub id: String, pub created: bool, pub problems: Vec<String>, pub warnings: Vec<String>, pub ignored: Vec<String> }
  pub fn push(target: &Target, id: &str, zip: Vec<u8>) -> Result<Pushed, String>; // PUT, Content-Type application/zip, 120 s timeout; error body's "error" in the message
  pub fn suggested_id(vendor: Option<&str>, name: &str) -> String;
  pub fn is_valid_id(id: &str) -> bool;
  ```

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn ids_follow_the_repository_rule() {
    assert!(is_valid_id("cosmox-t16")); assert!(!is_valid_id("Cosmox")); assert!(!is_valid_id("a--b"));
    assert!(!is_valid_id("-a")); assert!(!is_valid_id(""));
}
#[test] fn the_suggested_id_is_vendor_and_name() {
    assert_eq!(suggested_id(Some("Cosmox"), "T16 - imported"), "cosmox-t16-imported");
    assert_eq!(suggested_id(None, "Pad  Ü!"), "pad-u");   // non-ASCII letters dropped or folded, runs of others one hyphen
}
#[test] fn a_local_server_is_a_target() { /* stub answers GET → Target with published and templates */ }
#[test] fn the_same_server_by_two_names_counts_once() { /* 127.0.0.1:P and localhost:P → one Target */ }
#[test] fn remote_repositories_are_never_probed() { /* https://example.com/templates.json → no request, no target */ }
#[test] fn a_source_matches_by_published_or_own_url() { ... }
#[test] fn a_push_sends_the_zip_and_reads_the_answer() { /* stub checks method PUT, path /api/upload/acme-pad, content type, body == export_bytes */ }
#[test] fn a_refused_push_says_why() { /* stub 400 {"error":"bad zip"} → Err containing "bad zip" */ }
#[test] fn a_stopped_server_is_an_error() { /* bind then drop the listener, push → Err */ }
```

- [ ] **Step 2: Run:** `cargo test template::upload` — FAIL.
- [ ] **Step 3: Implement** with `ureq` (an agent like `render/effects/repository.rs`'s `agent`); base = index URL up to its last `/`; dedupe on (port, published, templates).
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Checkpoint** — unstaged.

### Task 6: Push from the Installed tab

**Files:**
- Modify: `src/ui/template_manager.rs` (`CardAction::Push`, `Outcome::Push(String)`, card button for `Origin::User` while targets exist, probing on open and on refresh in a background job, the target dialog)
- Modify: `src/app/commands.rs` (handle `Outcome::Push`: refuse with errors, push job, result message, write `ImportedMarker` source, refresh that target's index)
- Modify: `src/ui/layers/icons.rs` (`Tool::Push`: an arrow up into a tray, drawn as the other tools)
- Modify: `locales/en-US.json`, `locales/fr-FR.json` (and `en-GB.json` if a text is spelled differently)
- Modify: `docs/specs.md` (Manage templates: Push to repository), `docs/template-repository.md` ("Publishing": pushing to a local clone), `docs/ui-style.md` only if a new rule is needed
- Test: `src/ui/template_manager.rs` tests (`frame`/`click` helpers)

**Interfaces:**
- Consumes: `upload::{Target, targets, matching, push, Pushed, suggested_id, is_valid_id}`, `archive::export_bytes`, `ImportedMarker`.
- Produces: `Outcome::Push(String)` (folder id); `Manager::push_targets(&self) -> &[Target]`.
- Translation keys: `PUSH_TEMPLATE_HINT` ("Write this template into a local template repository's folder"), `PUSH_TEMPLATE_DIALOG_TITLE` ("Push template"), `PUSH_TEMPLATE_TARGET` ("Repository"), `PUSH_TEMPLATE_ID` ("Folder id"), `PUSH_TEMPLATE_ID_INVALID` ("Lowercase letters, digits and single hyphens"), `PUSH_TEMPLATE_REPLACES` ("Replaces the template of that id"), `PUSH_TEMPLATE` ("Push"), `TEMPLATE_PUSHED_CREATED` / `TEMPLATE_PUSHED_REPLACED` ("Pushed to templates/{id}"), `TEMPLATE_PUSH_PROBLEMS`, `TEMPLATE_PUSH_WARNINGS`, `TEMPLATE_PUSH_IGNORED`, `TEMPLATE_NOT_PUSHED_TITLE`, `TEMPLATE_PUSH_HAS_ERRORS`; French texts alongside (gabarit, "Envoyer").

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn the_push_button_shows_only_on_editable_cards_with_a_target() {
    // no targets: no Push button; with a target: on Origin::User cards, not on Provided/Installed
}
#[test] fn clicking_push_gives_its_outcome() { /* like the Export test at template_manager.rs:1936 */ }
#[test] fn the_dialog_suggests_an_id_and_checks_it() { /* vendor "Acme", name "Pad" → "acme-pad"; "Bad Id" disables Push */ }
#[test] fn a_known_id_says_it_replaces() { ... }
#[test] fn a_template_with_errors_is_not_pushed() { /* commands: entry with an error problem → message, no request */ }
#[test] fn a_push_without_a_source_records_the_target() { /* after Ok: ImportedMarker source = (published, id), fingerprint unchanged (None if none) */ }
#[test] fn a_failed_push_leaves_imported_json_as_it_was() { ... }
```
Flow to pin in commands: source present and exactly one matching target → push at once; several → dialog limited to them, id fixed; none or no source → dialog with all targets.

- [ ] **Step 2: Run:** `cargo test template_manager:: push` — FAIL.
- [ ] **Step 3: Implement**, following the Export button's placement, tooltip and test patterns, and the import's job/spinner and result popup.
- [ ] **Step 4: Run** `make test`, `cargo fmt --check`, `cargo clippy --all-targets` — PASS.
- [ ] **Step 5: Try it end to end:** templates repo `make serve`; app (release build too) with `http://127.0.0.1:8766/templates.json` in Repositories; install `cosmox-t16` as an editable copy, edit, push → `git diff` in the templates repository shows only the edit, name still "T16"; push a new template → dialog, `templates/<id>/` created. Revert those test changes in the templates repository afterward. Checkpoint: unstaged in both repositories.
