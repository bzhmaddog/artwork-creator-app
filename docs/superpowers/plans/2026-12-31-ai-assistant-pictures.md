# AI assistant, stage 2 (pictures): implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** the assistant proposes pictures, a picture service makes those the user accepts, and every
picture made is kept in a library.

**Architecture.** `src/assistant/pictures/` holds the services (sizes, prices, requests), without
egui. `src/files/pictures.rs` is the library on disk. A new tool, `make_picture`, pauses the request
until the user answers a card; a thread of its own then makes the picture and stores it, whatever
happens to the request.

**Tech stack:** Rust 2024, egui 0.37, `ureq` 3, `image` 0.25, `base64`. No new dependency.

**Spec:** docs/superpowers/specs/2026-12-30-ai-assistant-design.md, "Pictures (stage 2)" and
"Picture library".

## Global constraints

- **Commits:** the user must allow them first. Without that, a task ends with its changes unstaged.
  Same branch as stage 1, `feat/ai-assistant`.
- **No request that costs money without a click on Generate**, one click for one request. None is
  repeated by itself, whatever the failure.
- CI and `make test` never call a real service. Keys never go in settings, projects, the library, logs
  or messages.
- A picture received is stored before anything else is done with it.
- U.S. English. Every text has a key in `en-US.json` and `fr-FR.json` (`en-GB.json` where the spelling
  differs). Widgets follow docs/ui-style.md.
- Every task ends with `make test` and clippy passing, for Linux and Windows.

## Decided here

The design left these open, or the services' documentation (read on 2026-12-31) changed them.

- **Filters are asked for.** Google's are off by default on its current models. Every request sets
  `harassment`, `hate_speech`, `sexually_explicit` and `dangerous_content` to
  `block_medium_and_above`; OpenAI's sends `moderation: "auto"`. The user can't lower them: Store policy
  11.16 wants generated content to follow the Store's rules.
- **Nothing is left with Google:** requests send `store: false` (it keeps them 55 days otherwise).
- **The models are a list, not a field to type in:** sizes and prices depend on the model, so one the
  app doesn't know couldn't be offered on the card. This differs from the design.
- **Test is free.** It checks that the key is accepted and the model is there, without making a
  picture. OpenAI may still ask for the organization to be verified at the first picture: that error
  has its own text.
- **The key is the provider's**, under the same name in the key store (`gemini`, `openai`): typed once
  for the assistant and for pictures.
- **The tool is always given to the model.** Without a service it answers that pictures need one, set
  in Preferences, so setting one up doesn't end the conversation.
- **Closing the app while a picture is being made** asks: **Wait** (the default) or **Quit anyway**,
  saying that the picture is paid for and would be lost.
- **PNG** is asked for, always: no compression marks in print.
- **OpenAI's price is shown only for the sizes it publishes one for**, "price unknown" for others.

## Review focus

- Stop, a new conversation or another project while a picture is being made: it still arrives in the
  library, and never in the wrong project (Task 5).
- Two clicks on Generate, or Enter held down: one request (Task 5).
- The service answers with text and no picture, a damaged picture or one of another size than
  asked: said in plain words, no crash; the DPI shown is the received picture's (Tasks 2 and 5).
- The library's folder can't be written, or a file in it is damaged, missing or not ours: the picture
  still goes in the artwork; the others are still listed (Tasks 3 and 5).
- The layer to change was locked, deleted or isn't an image: refused before the card (Task 6).

## Files

| File | For |
|---|---|
| `src/assistant/pictures/mod.rs` | Services, models, sizes, prices, the choice of a size |
| `src/assistant/pictures/google.rs`, `openai.rs` | One request each, and its errors |
| `src/files/pictures.rs` | The library on disk |
| `src/app/assistant/picture.rs` | The card's state, the making thread, placing the layer |
| `src/ui/assistant/card.rs` | The card (`src/ui/assistant.rs` becomes a folder's `mod.rs`) |
| `src/app/picture_library.rs`, `src/ui/picture_library.rs` | The library's window |
| `src/app/preferences/pictures.rs` | The Pictures part of the Assistant tab |

## Task 1: services, sizes and prices

**Produces**, in `assistant::pictures`:

- `enum Service { Google, OpenAi }` with `id()` (`"google"`, `"openai"`), `from_id`, `name()`,
  `key_id()` (`"gemini"`, `"openai"`), `models() -> &'static [Model]`.
- `struct Model { id, transparent: bool, .. }`.
- `struct Offer { size: Size, px: [u32; 2], dpi: f32, dollars: Option<f64> }`. `Size` is what the request
  needs: `Google { ratio: &'static str, size: &'static str }` or `Pixels([u32; 2])`.
- `fn offers(model: &Model, mm: P2, cover: bool) -> Vec<Offer>`, smallest first;
  `fn best(offers: &[Offer]) -> usize`.
- `const PRICES_OF: &str = "2026-12-31"`.

Values, Google: `gemini-nano-banana-3` (the default; transparent; 1K, 2K, 4K, 8K) and
`gemini-nano-banana-2.1` (opaque; 1K, 2K, 4K). Prices for both: 1K $0.0336, 2K $0.0504, 4K $0.113; 8K
$0.3402. Pixels by ratio and size are each model's table in Google's image generation guide,
"Aspect ratios and image size": the two models' differ. The ratio is the one that needs the least
cropping (`cover`) or leaves the least room (otherwise). OpenAI's come with Task 8.

- [ ] Tests:
  - `a_panel_gets_the_smallest_size_that_prints_well`: 400 x 250 mm, cover, Nano Banana 3: ratio 3:2,
    2K, 2496x1664, 158 DPI (rounded down), $0.0504.
  - `the_largest_is_picked_when_none_prints_well`: 2.1, 1200 x 800 mm: 4K, under `MIN_PRINT_DPI`.
  - `a_long_strip_gets_a_long_ratio`: 400 x 50 mm gives 8:1.
  - `dpi_is_what_the_layer_will_have`: for each offer, a `Layer` of `px` after `fit_to` with the same
    `mm` and `cover` has `print_dpi()` equal to `dpi` within 0.1.
- [ ] Run them (`cargo test assistant::pictures`): they don't compile. Implement; they pass.

## Task 2: Google's requests

**Produces:** `struct Request { model: &'static str, prompt: String, size: Size, transparent: bool,
source: Option<Source> }`; `struct Source { data: Vec<u8>, mime: &'static str }`;
`fn make(service: Service, request: &Request, key: &Key, stop: Option<&AtomicBool>) -> Result<Vec<u8>, Failure>`;
`fn check(service: Service, model: &str, key: &Key, stop: &AtomicBool) -> Result<(), Failure>`. The address
is an argument of the private functions, for the tests' server.

`POST https://generativelanguage.googleapis.com/v1beta/interactions`, headers `x-goog-api-key` and
`Api-Revision: 2026-05-20`. Body: `model`; `input`, a list of `{type: "text", text}` and, with a source,
`{type: "image", mime_type, data}`; `response_format: {type: "image", mime_type: "image/png",
aspect_ratio, image_size}`, with `background: "transparent"` when asked; `safety_settings`;
`store: false`. The picture is the last `image` in the `content` of the `model_output` items of `steps`.
Time limit `connector::TOTAL` (Google advises at least 300 s for 4K and 8K); answer at most 400 MB.

- [ ] Tests, against `assistant::testing::server`:
  - `a_picture_is_asked_for_and_read`: the body above, exactly; the bytes come back.
  - `the_filters_are_on_and_nothing_is_stored`: the four settings, and `store` false.
  - `a_blocked_picture_is_a_refusal`: 400 with `error.code` `safety`, `jailbreak`, `prohibited_content`
    or `blocklist` is `Failure::Refused`.
  - `an_answer_without_a_picture_is_a_failure`: only text: `Failure::Rejected` with that text, cut.
  - `a_wrong_key_no_credit_too_many`: 401 and 403, 402, 429; the key is never in the message.
  - `it_is_asked_once`: a 500 gives one request received, not two.
  - `check_makes_no_picture`: `GET /v1beta/models/<id>` only.
- [ ] Watch them fail, implement, pass.

## Task 3: the library on disk

**Produces**, in `files::pictures`: `struct Library` with `new(folder: PathBuf)`,
`add(&self, data: &[u8], details: Details) -> Result<Picture, String>`, `list(&self) -> Vec<Picture>` (newest
first), `read(&self, id: &str) -> Result<Vec<u8>, String>`, `rename`, `delete(&self, ids: &[String]) -> Result<(), String>`.
`Picture { id, details, px, bytes: u64 }`; `Details { name, prompt, service, model, made: u64, project }`
(serde, unknown fields ignored). Folder: `<data_dir>/pictures`; a test folder under `cfg!(test)`, as
`cache_dir` does.

Files: `<id>.png` (or `.jpg`, `.webp`, by the content) and `<id>.json`. The id is the date and a random
part, made with `create_new` so that two windows can't take the same. Image first, details second,
both with `project::write_safely`. Ids given to `read`, `rename` and `delete` must be ones `list` could
give: no separators, no `..`.

- [ ] Tests: `a_picture_is_kept_as_it_came` (same bytes); `an_image_without_details_is_still_listed`;
  `damaged_details_and_other_files_are_skipped`; `two_libraries_on_one_folder_see_each_others`;
  `an_id_cant_leave_the_folder` (`"../x"` is refused, the file outside stays);
  `a_folder_that_cant_be_written_says_so`; `a_failed_write_leaves_nothing`.
- [ ] Watch them fail, implement, pass.

## Task 4: setting it up

**Produces:** `assistant::pictures::Settings { service: Option<Service>, model: String, others }` (saved on
its own, `load`/`save` as `assistant::settings`; an unknown service or model reads as none or the
default), and `ArtworkApp.picture_settings`.

- [ ] Tests: `no_service_until_one_is_chosen`; `an_unknown_model_becomes_the_default`;
  `a_key_typed_for_gemini_serves_for_pictures` and back; `removing_the_key_says_both_stop`.
- [ ] The **Pictures** part of Preferences > Assistant: Service (None, Google), Model, Key ("the
  assistant's key" when there is one), Test. Below: what is sent and to whom (the description, and
  the picture when one is changed); that Google bills it to the user's account; that Google marks its
  pictures with an invisible watermark; that users answer for their rights to what they print.
- [ ] Update `PRIVACY.md` in the same task.

## Task 5: from the proposal to the layer

**Consumes:** `offers`, `best`, `make`, `Library`. **Produces:** the tool `make_picture`, `Done::Picture(Ask)`,
`Running.card: Option<Card>`, `ui::assistant::Action::{Generate, CancelPicture}`.

`make_picture` takes `prompt` (1 to 4,000 characters), `name`, `area` (`"panel"`, or `[left, top, width,
height]` in mm, inside the page) and `transparent`. `"panel"` is the outline's bounds plus the bleed (the
page without a template), covered; an area is fitted inside, centered. Transparent with a model
that can't: the card says so and proposes one that can.

- While a card is shown or a picture made, `run_calls` waits. The rest of the app stays locked, as for
  any request. The card can be scrolled to; the panel says that an answer is awaited.
- **Generate** takes the card's prompt and size as they then are, turns the card into "Making the
  picture...", and starts the thread. The thread owns what it needs: it makes the picture, stores
  it, then sends it to the app. **Stop** ends the request, not the thread.
- Back in the app: a layer as `add_images` makes it, from memory, above the selection or, for the
  panel, at the bottom, above a background layer; name from `name`. The model is told the layer, its
  size and DPI. Decoding is done on the thread (`decode_image`).
- Canceled: the model is told so and goes on without. Failed: told why, and not to try again unless
  the user asks.
- The conversation keeps a thumbnail, with **Add to artwork** when it wasn't added, and **Report
  content**, whose page then names the picture's service and model too (never the prompt).

`INSTRUCTIONS`: pictures can be proposed with `make_picture`, for scenes and textures that shapes,
gradients and effects can't do; no text in them unless asked, texts being layers; one at a time; no
sexual, hateful, or cruel content, and nobody real shown in a false or degrading way; refuse those
in plain words. The line "You can't add photos or generate pictures" becomes "You can't add photos".

- [ ] Tests, with a fake maker in place of `make`, as `Connect` is replaced:
  - `nothing_is_asked_before_generate`; `two_clicks_make_one_picture`;
  - `a_picture_becomes_a_layer_in_the_requests_step`: one undo removes it, the library keeps it;
  - `a_canceled_card_lets_the_request_go_on`;
  - `a_stopped_picture_goes_to_the_library_only`; `another_project_doesnt_get_it`;
  - `a_picture_that_cant_be_stored_is_still_placed`, with a message;
  - `the_card_shows_the_edited_prompt_is_sent`; `a_damaged_picture_is_told_and_kept_out`;
  - `without_a_service_the_model_is_told`; `closing_waits_for_a_picture_unless_told`.
- [ ] Watch them fail, implement, pass. Draw the card in `assistant_panel_preview` and look at it, in
  English and French, at the panel's narrowest.

## Task 6: changing a picture

**Produces:** the tool `change_picture`: `layer`, `prompt`, `name`.

Image layers only, not locked. The source is the layer's file as it is when it is PNG, JPEG or WebP
of at most 12 MB (Google takes 20 MB a request, base64 included), otherwise drawn again at 4,096 px at
most, as PNG with transparency and JPEG without. Transparent sources ask for transparent results.
The card shows the source's thumbnail and "This picture will be sent to Google". The new layer is
a copy of the old one (place, effects, opacity) with the new image, scaled to the same box; the old
one is hidden, below it.

- [ ] Tests: `the_old_picture_is_hidden_below_the_new`; `its_place_and_effects_are_kept`;
  `a_large_source_is_made_smaller`; `a_text_or_locked_layer_is_refused` (no card);
  `the_card_says_the_picture_is_sent`.
- [ ] Watch them fail, implement, pass.

## Task 7: the library's window

**Tools > Picture library** (`Command::PictureLibrary`), laid out as the design draws it, with
`ui/gallery.rs`'s cards and the template manager's search box. List and thumbnails are read on a thread;
thumbnails are kept in the cache folder. Single and multiple selection; Add to artwork, Rename, Copy
prompt, Export, Delete (asks, saying it can't be undone and that projects keep their copy), Open
folder, Report content; count and total size.

- [ ] Tests: `it_opens_offline_without_a_key`; `search_finds_names_and_prompts`;
  `adding_is_off_without_a_project_and_in_the_template_editor`; `it_can_be_added_twice`;
  `deleting_asks_first_and_leaves_the_project`; `one_made_in_another_window_shows_on_focus`.
- [ ] Watch them fail, implement, pass. Preview picture, empty and full, looked at.
- [ ] Command's shortcut entry, start screen (allowed there), specs.md's table.

## Task 8: OpenAI

`gpt-image-2.6-sunburst` (the default) and `gpt-image-2.6-flare`; both transparent. `POST
/v1/images/generations`, or `/v1/images/edits` as JSON with `images: [{image_url: "data:..."}]` and
`store: false`; `size`, `quality: "high"`, `output_format: "png"`, `background`, `moderation: "auto"`, `n: 1`.
The picture is `data[0].b64_json`.

Sizes: the area's own ratio, held between 1:3 and 3:1, at about 1.5, 3.7 and 8.29 megapixels; sides
multiples of 16, at most 3,840; 655,360 to 8,294,400 pixels in all. Prices at high quality: 1024x1024
$0.053, 1536x1024 and 1024x1536 $0.041, others unknown.

- [ ] Tests: `sizes_are_ones_openai_takes` (many areas, each rule above); `a_panel_at_openai`: 400 x 250
  mm reaches 150 DPI with the middle size; `openais_request_is_as_documented`, for both addresses;
  `moderation_blocked_is_a_refusal`; `an_unverified_organization_is_told_what_to_do`;
  `an_unknown_price_says_so`.
- [ ] Watch them fail, implement, pass. The service appears in Preferences.

## Task 9: documents and tries

- [ ] docs/specs.md (Assistant, Picture library, menus), docs/ui-style.md (the card),
  docs/testing.md, the artwork tour (the Tools menu), the Store listing in both languages and its CSV
  (`make store-listing`), PRIVACY.md read again as a whole.
- [ ] `make pre-commit`, exit 0.
- [ ] An independent review of the whole change, on keys, network, saved files and money first.
- [ ] By the user, with their own key, as it costs money (about $0.30): a panel background, a
  transparent character, a changed picture, Cancel, Stop while one is made, a refused request; the
  library in both languages; the same on Windows.
