# Template tour, the reference's tools: design

**Why.** The template tour never shows what corrects a reference (Straighten, Fix perspective,
Flip, Set scale, Center the panel, its switch), nor Import shapes or drawing shapes by hand.
People make templates from their own scans and photos, which need these tools; the first sample was
perfectly straight, so nothing was asked about it. And the tour hides while a reference's
question is up, so it gives no help there.

**What.**

1. The sample is turned and seen at an angle (the user's own edit of the file), so that fixing
   its perspective is offered. Its panel's top side is mostly a wide notch, which pulled the
   marks up to 2% of the panel off its corners: finding the corners now copes with it.
2. **Fix the perspective**, after "Choose a reference": points at the question's bar, the
   canvas clear of the shade for its marks and divider, through the marks, the real size and
   the comparison. The size of the sample's panel, 326 by 224 mm, is
   filled in, as the user can't measure it. On once
   answered, either way. Passed by when nothing is asked.
3. **Straighten it**: the same for the question to straighten a tilted reference. Not with the
   sample, which the perspective fix turns upright; with a scan of the user's own, or once the
   perspective is declined for a panel that is tilted too.
4. **Adjust the reference** only tells, at the Reference section: Set scale (in the canvas'
   tool bar) for a wrong size, Center the panel, Flip for a photo of the back, Fix perspective,
   and the switch that shows or hides it.
5. "Choose a reference" says a phone's photo will do; "Detect shapes" names Import shapes, for
   a drawing, and the shapes added by hand.

**Goals.** Two steps more with the sample than before ("Straighten it" being passed by); every text in English and French (and
British where spelled differently); docs/specs.md and the tests follow.

**Not goals.** The artwork tour; a second sample (a photo) for the perspective; steps asking
to use Set scale, Flip or Center the panel; new widgets.

**Constraints.** The tour waits while the tilt is measured, in the background, rather than
going on to a step the question would interrupt. The sample still gives, once corrected,
its 12 holes, the ellipse or circle choice, and a page of A3 or Tabloid landscape. It keeps its
resolution (254 DPI) and asks no size.

**Approaches.**

- **Steps shown when asked, as "Pick the fits" is** (picked): the user does it on the sample,
  and the same steps help with their own photo.
- Cards that only tell: less work, but the question of a tilted photo stays without help.
- A step for each tool, to be used: thorough, but about six steps more, on a sample that needs
  none of them.

**Left to the builder.** The anchors' names; the wording.
