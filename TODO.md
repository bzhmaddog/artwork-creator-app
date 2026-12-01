# TODO

Temporary changes to undo, and why.

## Template manager and editor: open design questions

From the review of pull request #49, to handle one by one.

- **1.** **An editable-copy import can't replace one of the user's own templates.** An import as
  "Editable copy" is always renamed "<name> - imported" (`src/app/template_import.rs`,
  `import_mode_modal`), so a zip of one of the user's own templates is installed beside it,
  and "Read-only" can't replace a User template either. Proposal: before renaming, match
  the zip's name or id against the user's templates and offer Replace.
