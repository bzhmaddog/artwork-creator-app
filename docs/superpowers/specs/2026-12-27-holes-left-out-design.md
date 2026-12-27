# Turning holes off in a project: design

**Why.** A controller doesn't always use every hole of its template (an unused button to print
over). Only the groups the template's author made optional can be left out, all at once; the
user wants to turn off any hole, without changing the template.

**What.** In the Template panel, each holes element has a switch at the right of its row, for
the whole group, and unfolds into its holes, each with a switch of its own. Pointing at a hole's
row draws it dotted on the canvas, even when it is off. A hole that is off is not drawn, left
blank, printed with the template lines, snapped to, nor offered to link positions to: the
artwork is printed over it. A layer linked to it stays in place, its link shown broken, until
the hole is back.

**Goals.** Saved with the project, undone by Undo. The group's switch keeps what was set for its
holes. In a new version of the template, or a copy of it, what was turned off stays off, even
renamed.

**Not goals.** The trim line can't be turned off. "Show optional elements" and the eye
showing an element's lines stay as they are. No clicking on holes on the canvas.

**Constraints.** The template and the project's copy of it are never changed. A hole is known by
its shape's id in the SVG and by its place and size, which find it again in another template:
one both renamed and moved is on again, and a toast says so.

**Approaches.**

- **Single holes and a switch for the group** (picked).
- Groups only: simpler, but all or nothing.

**Left to the builder.** The wording.
