# Template management: design

**Why.** Templates are installed before they are used, read-only or as an editable copy, and
a project may have none. The user has to understand installing, two kinds of copies and three
folders before drawing anything. A project keeps its own copy of its template anyway.

**What.** Picking a template starts a project. Only the templates the user edits are kept on
the computer, in My templates. A project knows which template it comes from, can change it for
itself only, and is told of new versions.

**Goals.** Every new project has a template. Nothing is lost without a warning: neither the
template changes made in a project nor the project open when another is started. Existing
projects open as they did, from their own copy.

**Not goals.** Several editable versions of a template side by side. Changing the templates
repository, its index or its upload API. Migrating the templates installed read-only.

## Design

**Starting.** No project is open at startup: a start screen has **Create new project** and
**Create new template**, and the menus keep Open, Open Recent and Manage templates. What needs
a project (menus, shortcuts, panels, autosave) is off. Opening a file and recovering after a
crash skip the screen. The template editor works from it and comes back to it.

**New project.** Asks about unsaved changes, then opens the template manager to choose a
template, from either tab. It is downloaded and checked, not installed. Canceled or failed, the
project open stays as it was. Without a network, templates downloaded before still work;
otherwise the manager offers to retry or to import one (added to My templates, then chosen there). There is no blank template.

**Template manager.** Two tabs: **Available** (the repositories) and **My templates** (Edit, Open
folder, Push, Export, Delete; New and Import at the top). An import is always editable. The
`installed-templates` folder is no longer read, nor deleted.

**Template panel.** The template's name, its version, a mark when the project modified it, and
Edit. There is no list. A project without a template can choose one once.

**Edit** asks where the changes go:

- **Only for this project**: saved in the project, one undo step.
- **Create an editable copy**, in My templates, with the changes made in the project: a **New
  version** (same id) or a **Different template**. The project keeps its template. When the
  editing of a new version ends, the app asks whether the project takes it, with Compare; the
  default is to keep the project's. Never asked for a different template.
- **Edit the original**, only for one of the user's own templates; to try out. The project
  takes the change, and others using it are offered it as a new version.

**New versions.** Looked for in the background, in the project's repository or in My templates:
**Compare**, **Install new version** or **Keep mine**, not asked again for that version. Template
changes made in the project would be lost: a warning says so first. The artwork stays, the links
to holes that are gone are listed, and Undo goes back.

**Tours.** They change along with what they show. The artwork tour starts from the start screen;
its template, Vewlix 8 buttons, provided with the app, is then the only one in Available, without
the network. The template tour needs no project.

## What a project records

In `template_copy` of `project.json` (format 2), beside the version and fingerprint:

- `repository`: the address of the repository's index and the template's id there. Missing for a
  template that comes from no repository.
- `taken_fingerprint`: the fingerprint when the project took the template. The project modified
  it if `fingerprint` differs.
- `refused_fingerprints`: the versions refused with Keep mine. They go with the copy: taking
  another version forgets them.

A project can come from anyone, so the address is only compared with the repositories the user
lists; nothing is downloaded from another one.

**Existing projects.** All three are missing. The repository is recorded once the lists are
downloaded, when the template's folder name, vendor and name all match one there; without a match,
no update is offered. A project saved before projects kept their template opens without one.

## Approaches

- **No project open.** Making the document optional reaches some 300 lines of `src/app`. Picked:
  an empty document kept behind a "no project open" state.
- **A project's template source.** Reading it from the installed template each time fails once
  templates are no longer installed. Picked: saved in the project.
- **Templates installed read-only.** Moving them to My templates would fill it with templates the
  user never edited. Picked: ignored, as projects keep their copy.

## Order

1. What a project records.
2. The manager's tabs, 3. New project, 4. the Template panel: released together.
5. Edit, 6. new versions.
7. The start screen, 8. removing the blank template.

**Left to the builder.** The wording and the layout, within ui-style.md.
