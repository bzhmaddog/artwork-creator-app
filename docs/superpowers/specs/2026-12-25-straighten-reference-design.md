# Straighten the reference: design

**Why.** A panel laid a little askew on the scanner gives a tilted reference: Detect shapes
fits upright shapes to it, so the sizes are off and the holes out of line.

**What.** After an image reference is chosen, its panel's tilt is measured in the
background; when it is clear, a bar asks whether to straighten it, the canvas showing it
straightened or as it was, as picked with two radio buttons. A **Straighten** button in the Reference section does it at any time. Detect
shapes reads the image as turned.

**Rules**

- Asked for a PNG, JPEG, TIFF or scanned PDF just chosen, never when a template is
  reopened nor for a drawing; from 0.2° to 10°.
- The tilt is that of the outer shape's long straight edges, which must agree within 0.3°;
  round panels, slanted sides and unclear images aren't asked about.
- Continue (Enter) leaves it as shown, Esc as it was; the app is locked meanwhile. Undo gives the angle
  back, the reference staying.
- Only the reference's rotation changes, never its file.
- Out of scope: a photo's perspective.

**Approaches**

1. *Turn the reference (picked)*: its file untouched, the angle seen and editable.
2. *Save a straightened copy*: Detect shapes unchanged, but the original is lost and undo
   is heavier.

**Where.** `shapes-detect` knows nothing of tilts: it only gains `outline_points`, the
outer shape's edge as found. The app measures, asks and turns the pixels it gives the
crate, by the angle past the nearest quarter turn (10° at most: a panel turned further is
meant to be).
