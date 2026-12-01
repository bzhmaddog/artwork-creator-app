# TODO

Temporary changes to undo, and why.

## Template manager and editor: open design questions

From the review of pull request #49, to handle one by one.

- **1.** **An editable-copy import can't replace one of the user's own templates.** An import as
  "Editable copy" is always renamed "<name> - imported" (`src/app/template_import.rs`,
  `import_mode_modal`), so a zip of one of the user's own templates is installed beside it,
  and "Read-only" can't replace a User template either. Proposal: before renaming, match
  the zip's name or id against the user's templates and offer Replace.
- **3.** **Closing the template manager during a download drops the install.** The download job
  lives in the manager (`src/ui/template_manager.rs`), which is dropped on close. Proposal:
  keep the job in the app so the install still happens.
- **4.** **Provided templates can be deleted.** `TemplateEntry::delete` (`src/template/mod.rs`)
  deletes any non-project folder, and Delete is offered for provided templates, against
  docs/specs.md ("The app never changes them"). Proposal: keep them undeletable.
- **5.** **Shortcuts run while the template manager is open.** A New or Edit template shortcut
  starts editing under it (`src/app/commands.rs`, `shortcuts`). Proposal: block those
  commands while the manager is open, as while an import is asked about.
