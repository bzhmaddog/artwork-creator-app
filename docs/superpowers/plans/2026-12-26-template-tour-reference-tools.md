# Template Tour, the Reference's Tools: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The template tour teaches the reference's tools: straightening it, fixing its perspective, and what the Reference section offers.

**Architecture:** Two steps shown only when asked (`Extra::WhenAsked`, as "Pick the fits"), about the bar of the reference's question, and one that only tells, about the Reference section. "Choose a reference" is done once the tilt is measured, so that the question is up, or known not to come, when the tour goes on. The sample is shipped askew.

**Tech Stack:** Rust, egui; Pillow, once, to turn the sample.

**Spec:** docs/superpowers/specs/2026-12-26-template-tour-reference-tools-design.md

## Changed while building

- The user edited the sample themselves, turning it and giving it a perspective. Task 1's
  Pillow step was dropped, but for its resolution (254 DPI), which the edit had lost and which
  was put back without touching a pixel. The sample is offered the perspective fix; it isn't
  asked about a tilt.
- `src/template/perspective.rs`: `side_line` finds the side of a panel that is mostly a wide,
  deep notch, leaving out the notch's walls; other sides are found as before (tests
  `a_wide_notch_doesnt_move_the_panels_corners` and
  `a_straight_panels_arched_or_notched_side_doesnt_look_seen_at_an_angle`).
- Back from a question's step ends the question too, as Skip does.
- The sample's test goes through the perspective tool, at 326 x 224 mm; the tests about a tilt
  use the tilted plate of `template_tilt.rs`, where they are.
- The texts as shipped are those of the locale files. The question's card is drawn
  beside the reference on the canvas, away from the marks.

## Global Constraints

- Nothing is committed: the user asks for commits (workspace CLAUDE.md). Each task ends with its tests passing.
- U.S. English; every text in `locales/en-US.json` and `locales/fr-FR.json`; `locales/en-GB.json` only for a text spelled differently.
- The sample stays at 254 DPI, asks no size, and still gives 12 holes, the ellipse or circle choice, and A3 or Tabloid landscape.
- The artwork tour doesn't change.

## Review Focus

- **Skip clicked on a question's step:** the question ends unanswered, the reference as it was; the tour isn't left hidden behind it. (Task 2)
- **Skip clicked on "Choose a reference" while the tilt is measured:** the question then comes up during a later step: the tour hides until it is answered, its shade never over the bar. (Task 2)
- **The perspective declined, then a tilt asked about:** "Straighten it" shows next. (Task 2)
- **Fix perspective clicked during "Adjust the reference":** the tour hides, then shows that step again. (Task 2)
- **A drawing (SVG, DXF) as the reference, or none:** both steps are passed by. (Task 2)

---

### Task 1: The sample laid askew

**Files:**
- Modify: `tour/detect_panel_generic.png`
- Test: `src/app/tests.rs` (`the_sample_reference_is_shipped_at_its_true_size`), `src/app/template_tilt.rs` (`the_tours_sample_is_asked_about_only_when_laid_askew`)

- [ ] **Step 1: Change the tests.** In `template_tilt.rs`, rename the test `the_tours_sample_is_asked_about`: the sample as shipped, once measured, gives `app.tilt_asked()`, `!app.perspective_open()`, and a comparison turned by 1.7° (within 0.05, either way). In `tests.rs`, keep "no size warning" and check the scale instead of the width: `(layer.size_px[0] as f32 * 0.1 - layer.size_mm()[0]).abs() < 0.5`.
- [ ] **Step 2:** `cargo test the_tours_sample`: FAIL, nothing is asked.
- [ ] **Step 3: Turn the file, once,** with a Pillow script kept in the scratchpad: 1.7°, bicubic, `expand=True`, white fill, same mode, saved optimized with `dpi=(254, 254)`. Look at the result: the whole panel, white all around.
- [ ] **Step 4:** `cargo test the_tours_sample` and `cargo test the_sample_reference`: PASS.

### Task 2: The steps for the questions

**Files:**
- Modify: `src/ui/tour.rs`, `src/app/tour.rs`, `src/app/template_tilt.rs`, `src/app/template_perspective.rs`, `locales/en-US.json`, `locales/fr-FR.json`
- Test: `src/app/tests.rs`, `src/ui/tour.rs`

**Interfaces:**
- Produces: `Anchor::ReferenceQuestion` (either bar; falls back to `Anchor::Canvas`; its `work_area` is the canvas), `Goal::PerspectiveAnswered`, `Goal::TiltAnswered`.
- Consumes: `ArtworkApp::{tilt_asked, perspective_open, drop_reference_questions}`, `editing.measuring_tilt`.

Order of the steps: Choose a reference, **Fix the perspective**, **Straighten it**, Detect shapes. The perspective is first, as declining it may ask about the tilt.

- [ ] **Step 1: Write the failing tests** in `src/app/tests.rs`:
  - `the_template_tour_makes_a_template_from_the_sample`: after the sample is opened, the goal stays `Goal::Reference` while `measuring_tilt` is some; frames of `poll_tilt` then `tour_frame` lead to `Goal::TiltAnswered`, whose card shows `TOUR_STRAIGHTEN_TITLE`; **Straighten** clicked in `template_tilt_bar` leads to `Goal::Detected` with the reference turned.
  - `the_template_tour_follows_the_questions_about_a_photo`: with `panel_photo()` as the reference, `Goal::PerspectiveAnswered` through every stage of its bar; declined with a tilt of 1.5, then `Goal::TiltAnswered`.
  - `a_question_skipped_in_the_tour_ends_unanswered`: `TOUR_SKIP` clicked at `Goal::TiltAnswered`: `!tilt_asked()`, rotation 0, the tour on and not hidden.
  - `the_tour_steps_aside_for_a_question_its_step_isnt_about`: at `Goal::Detected`, a question asked: no card; answered: the card again.
  - `a_reference_with_nothing_to_ask_passes_the_questions_by`: with an SVG, from `Goal::Reference` to `Goal::Detected`.
- [ ] **Step 2:** `cargo test tour`: FAIL, no such goals.
- [ ] **Step 3: Implement.**
  - `Goal::Reference` is done with a reference and `measuring_tilt` none. `TiltAnswered` is `!tilt_asked()`; `PerspectiveAnswered` is `!perspective_open()`.
  - `tour_hidden`: `tilt_asked()` hides unless the goal is `TiltAnswered`; `perspective_open()` unless it is `PerspectiveAnswered`.
  - `tour_frame`, a step skipped: both goals call `drop_reference_questions()`, beside the managers' cases.
  - Both bars `mark_on` `ReferenceQuestion` with their area's rect and layer, as the choice bar does.
- [ ] **Step 4: Add the texts.**

| Key | en-US | fr-FR |
|---|---|---|
| `TOUR_FIX_PERSPECTIVE_TITLE` | Fix the perspective | Corriger la perspective |
| `TOUR_FIX_PERSPECTIVE` | This photo was taken at an angle. Click Start, then follow the bar: put the four marks on the panel's corners, type its real size, and compare the result before applying it. Ignore keeps the photo as it is. | Cette photo a été prise de biais. Cliquez sur Commencer, puis suivez la barre : placez les quatre repères sur les coins du panneau, saisissez sa taille réelle et comparez le résultat avant de l'appliquer. Ignorer garde la photo telle quelle. |
| `TOUR_STRAIGHTEN_TITLE` | Straighten it | La redresser |
| `TOUR_STRAIGHTEN` | The panel lies a little askew on this scan, as they often do. Drag the divider on the canvas to compare before and after, then click Straighten. | Le panneau est un peu de travers sur ce scan, comme souvent. Faites glisser le séparateur sur le canevas pour comparer avant et après, puis cliquez sur Redresser. |

  The button names must be those of `START_PERSPECTIVE`, `IGNORE_REFERENCE_FIX` and `STRAIGHTEN_REFERENCE_BUTTON` in each language: correct the texts if they differ.
- [ ] **Step 5:** `cargo test tour`: PASS, the rest of the sample's test included (its choices, variables and page).

### Task 3: What the Reference section offers

**Files:**
- Modify: `src/ui/tour.rs`, `src/ui/layers/reference.rs`, `locales/en-US.json`, `locales/fr-FR.json`, `docs/specs.md`
- Delete: `docs/template-tour-plan.md` only if the user agrees; it says itself that it can go. Not part of this plan's work.
- Test: `src/app/tests.rs`

**Interfaces:**
- Produces: `Anchor::ReferenceSection` (panel `TemplateSettings`, which it falls back to), marked with `mark_scrolled` over the section's contents.

- [ ] **Step 1: Extend the sample's test:** between `TiltAnswered` and `Detected`, a card `TOUR_ADJUST_REFERENCE_TITLE` with no goal, `PanelId::TemplateSettings` open and unfolded by `tour_reveal`, passed with `TOUR_NEXT`. Task 2's tests that reach `Detected` go through it too.
- [ ] **Step 2:** `cargo test tour`: FAIL.
- [ ] **Step 3: Add the step** after "Straighten it", and the texts:

| Key | en-US | fr-FR |
|---|---|---|
| `TOUR_ADJUST_REFERENCE_TITLE` | Adjust the reference | Ajuster la référence |
| `TOUR_ADJUST_REFERENCE` | The sample is ready, but your own pictures may need more. Here you can center the panel, straighten it, flip a photo of its back or fix a photo taken at an angle; the switch hides the reference. If its size is wrong, use Set scale, in the bar over the canvas: measure something you know the length of. | L'exemple est prêt, mais vos propres images peuvent demander plus. Ici, vous pouvez centrer le panneau, le redresser, retourner une photo de son dos ou corriger une photo prise de biais ; l'interrupteur masque la référence. Si sa taille est fausse, utilisez Définir l'échelle, dans la barre au-dessus du canevas : mesurez une longueur que vous connaissez. |

- [ ] **Step 4: Extend two texts,** appending:
  - `TOUR_CHOOSE_REFERENCE`: "For your own panels, a scan is best, but a photo from your phone will do." / "Pour vos propres panneaux, un scan est préférable, mais une photo prise au téléphone convient."
  - `TOUR_DETECT_SHAPES`: "For a drawing (SVG, DXF), Import shapes beside it reads its exact shapes; the other buttons add shapes by hand." / "Pour un dessin (SVG, DXF), Importer des formes, à côté, lit ses formes exactes ; les autres boutons ajoutent des formes à la main."

  Check the tools' names against their own keys, as in Task 2.
- [ ] **Step 5: Update docs/specs.md:** the template tour's paragraph (the new steps, when each is passed by, Skip on a question) and the sample's (askew by 1.7°, its new size).
- [ ] **Step 6: Check everything:** `make test`, `make clippy`, `cargo fmt --check`: all pass. Then take the tour in the app, with the sample and with a photo taken at an angle: the card must not cover the bar, nor the marks when there is room beside them.
