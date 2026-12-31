# Extra sidebars: design

**Why.** Tall panels (Layers, Properties, the Assistant) share one scrolling sidebar a side. Users with
a wide window want them side by side.

**What.** Any number of sidebars on each side of the window, made by the user, as many as fit.

```
| Template | Variables |            | Assistant | Layers     |
| Page     |           |   canvas   |           | Properties |
```

**Not goals.** Tabs, free splits, sidebars above or below the canvas, naming sidebars, a sidebar made
by the app itself.

**It has failed if** a layout from before looks different, a panel is lost, or the canvas is squeezed
out by sidebars.

## Decided with the user

- The default layout keeps one sidebar a side. No panel opens another by itself.
- The number isn't limited, only the room left.
- **Create:** drag a panel onto the canvas edge of a sidebar (a vertical line shows where it goes), or
  **New sidebar on the left** / **New sidebar on the right** in the panel's menu.
- **Remove:** a sidebar disappears when its last panel leaves or is hidden. Showing a hidden panel
  again brings its sidebar back.
- **Width:** each is resized separately. The canvas keeps at least 320 points. A new sidebar isn't
  offered when it wouldn't fit. When the window gets too narrow, extra sidebars merge into their
  neighbor, and come back when there is room.
- **Reset panel layout** goes back to one a side.
- **Template editor:** as today. The Checklist is first in the outer left sidebar, and Properties is
  never on the left.
- Saved layouts open unchanged.

## My calls

- A new sidebar is always the one next to the canvas. To change the order, move the panels.
- Merging starts on the side with the most sidebars, the left one when equal, with the sidebar next to
  the canvas, and never goes below one a side. In windows under about 870 points, with one sidebar a
  side, the panels' minimum widths win over the canvas's 320, as today.
- The 40% limit on one sidebar's width stays.
- The width the user gave each sidebar is saved in the layout. A narrow window only shows them
  narrower, each in proportion, but not under what its contents need.
- A panel shown on the other side for now (Properties, in the template editor) goes in the outer
  sidebar there.

## Approaches

- **A sidebar number on each docked panel** (picked): 0 at the window's edge, counting toward the canvas.
  Saved layouts need no conversion, and an older version of the app ignores the number.
- **A saved list of sidebars, each with its panels:** tidier on its own, but needs a conversion and
  can disagree with the list of panels.
- **A grid of splits and tabs**, as in code editors: more flexible, but a rewrite of docking that
  loses the simple scrolling sidebars.
