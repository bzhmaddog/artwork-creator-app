# Versions of a template

**Why.** The template manager shows each version of a template as a card of its own, with
nothing saying which belong together, and a copy only learns its id when it is first pushed.
Two copies with the same id push over each other, even an older one over a newer.

**Goals.** The versions of a template on one card. What a copy is (the next version, or
another template) said when it is made. No later version overwritten unasked.

**Not goals.** Several editable versions of a template side by side. Changing the template
list of the Template panel, or the templates repository's API.

**Identity.** The repository's index address and the template's id there: `source.json` for a
read-only template, `imported.json` for an editable one. No new file or field. A template
without either has a card of its own.

**Approaches.**

- **Ask at each push** whether to keep the id. Rejected: the copy may be days old by then, and
  a wrong answer overwrites another template.
- **Several editable copies per id**, told apart by version. Rejected: nothing says which is
  the next version.
- **Ask when the copy is made** (picked): that is when the user knows, and pushing stays
  immediate.

**Design.**

- Edit on a read-only template of a repository: **New version** (picked first; name and id
  kept, version one up) or **Different template** (named, no id). With an editable version
  already, **Open yours** takes the place of New version.
- **Keep both** on an import beside an editable version: the new one takes no id.
- Push: an id the repository has must be said to be a version of it, and is refused when
  another of the user's templates is that one. This also ties an older copy without an id to
  its template. The same or a later version in the repository, read again just before, asks
  first.
