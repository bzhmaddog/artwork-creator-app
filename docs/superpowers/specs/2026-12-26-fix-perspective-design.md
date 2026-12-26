# Fix perspective: design

**Why.** A panel too large for a scanner is photographed. Held by hand, the camera is never
quite level: the panel shows wider on one side (6 mm in 300 on the test photo), its size is a
guess, and shapes detected on it are off by as much.

**What.** A button in the Reference section. The panel's four corners, found when they can be
and dragged otherwise, and its real width and height give the photo as seen from straight above, at
its real size.

## Approaches

- **Keep the photo, save the corners and size** (chosen): the corrected image is made again
  when the template opens. The photo loses nothing and can be corrected again.
- Save a corrected copy: simpler to open, but the photo is lost and correcting again blurs.
- Detect the ruler for the scale: fragile, and measuring the panel is as quick.

## Decisions

- Corners are saved as parts of the photo's width and height, in the order they show once
  corrected; the order carries a flip or a turn the photo had.
- Correcting again composes with the correction before, from the photo.
- Any four points making a true rectangle do, for panels of other shapes: a mark dropped on a
  hole goes to its center.
- The corrected image holds the whole photo, in 4096 pixels at most, but what would be
  stretched more than four times.
- The lens' bending is one number (`r + bend * r^3` from the photo's middle), found from the
  panel's sides: two photos from one phone gave about 0.01 and 0.015. A second number fits the
  sides no better.
- A panel really shaped as a trapezoid is offered the fix too: the bar says to ignore it.
- The corrected photo is compared by a divider on the canvas, as two templates are, laid over
  the photo at its scale: at its real size it would be far smaller, or larger, than the photo.
- One thing at a time: the offer, the marks, the size, the comparison, each with its own bar.
  All in one bar was a wall of text, and the divider got in the way of the marks.
- The real size is filled in only when something tells it: the last correction, or a trim line of
  the panel's shape. Not from the photo's resolution (over 1,200 mm for a panel of 295), nor from
  its holes taken as 30 mm ones (a few mm off).
- Only the canvas works while the tool is open; the whole of it is one undo step.
- `shapes-detect` is unchanged.

## Not done

- Lens distortion on a panel without four straight sides: nothing tells how much there is.

## Test

`tests/fixtures/photos/panel-perspective.jpg`: a panel measured at 295 x 195.5 mm.
