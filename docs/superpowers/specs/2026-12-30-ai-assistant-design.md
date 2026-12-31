# AI assistant: design

**Why.** Going from an idea to a printable artwork, or from a scan to a template, means learning
many tools first. The assistant lets users say what they want and get real, editable layers.

**What.** A chat panel in the app. It sees the artwork, changes it with the app's own operations,
and, with a picture service set up, generates images. It later helps to make templates too. Users
choose the AI: Claude, OpenAI, Gemini, Mistral, a model on their own computer, or any compatible
service.

**Goals.**

- A beginner gets a first artwork by describing it, and can edit every part of it afterward.
- It works with the major providers and with local models.
- It costs the app's author nothing to run, and never surprises users with a cost.
- Everything it does can be undone at once.

**Not goals.** An account or server of ours. Pictures generated on the user's computer. A chat
saved with the project. Files attached to the chat (an image can be added as a layer and talked
about). Voice.

**It has failed if** it loses the user's work, spends money without asking, sends anything before
it is set up, or puts guessed measurements into a template.

## Decided with the user

- It acts on the document and generates pictures, rather than only giving advice.
- Users bring their own keys. The provider is their choice, local models included.
- Connectors are built into the app.
- Three stages, in this order: artwork, pictures, templates.
- Generated pictures are stored, in a library where users manage them.

Everything else below is a proposal, approved with this document.

## Setting it up

Preferences gets an **Assistant** tab:

```
Assistant   Provider [Claude v]   Model [... v]   Key [........]      [Test]
Pictures    Service  [None v]     Model [... v]   Key [same as above] [Test]
```

- Providers: Claude, OpenAI, Gemini, Mistral, OpenRouter, Ollama, LM Studio, and **Other** (an
  address, a model and an optional key). Local ones ask for an address, filled in with the usual
  one (`http://localhost:11434/v1`, `http://localhost:1234/v1`), and no key.
- Models are listed from the provider when it can list them, and can always be typed. Those we
  tested are marked **Recommended**; the others are listed as "may work".
- **Test** makes small real requests and shows three results: connected, can use tools, can see
  images. Without tools the assistant can't be used, and the tab says so. Without images it works
  from the written description of the layers, with a note in the panel.
- Ollama gives models a context of only 4,096 tokens on computers with less than 24 GB of
  graphics memory. Test reads the model's settings from Ollama and warns below 32,000, saying how
  to raise it. LM Studio's isn't known, so a request it refuses as too long gives the same advice.
- Each provider's model, address, level of reasoning and test results are remembered, and come
  back with it. Those of
  one never count for another.
- After a test that shows the model works, **Open the assistant** closes Preferences and shows the
  panel.
- When the assistant and picture services are the same company, the key is asked once.
- A plain `http` address is accepted for this computer and private network addresses only.

**Keys** go in the system's credential store. Where there is none (some Linux desktops), they go
in a file only the user can read, in the app's data folder, and the tab says so. They are never in
the settings file, a project, a log, a crash report or a message.

**Privacy.** Nothing is sent until a provider is set up. The tab says what is sent and to whom: the
messages, the description of the document (names and texts of layers included) and pictures of the
page. With a local address, it says they stay on that computer or network. The default Claude
model, Claude Opus 5.6, needs Anthropic to keep requests for 30 days; the tab says that too.

## The panel

**Assistant** is a panel like the others: docked, floating or in its own window, and hidden by
default. It opens from **View > Panels** or with Ctrl+Shift+A (configurable), in both editors, and
by itself when Preferences closes with an assistant that can be used while it couldn't be before.

```
+ Assistant --------------------------- = +
| You: a neon city panel, title at top    |
|                                         |
| I added a night gradient, a skyline     |
| and the title, clear of the buttons.    |
|  > 6 changes                 [Undo]     |
|                                         |
| [ Ask for a change...                 ] |
| [New]                            [Send] |
| Reasoning [Medium v]                    |
| Claude Opus 5.6 - 12,400 tokens         |
+-----------------------------------------+
```

- The answer appears as it is written. A line says what is being done ("Adding a text layer").
- **6 changes** opens the list; clicking one selects its layer.
- **Undo** is shown while that request is the last step, and does what Ctrl+Z does.
- While a request runs, Send becomes **Stop**. What was done so far stays, as one step.
- **Reasoning** (Low, Medium, High; Medium at first) is how much the model thinks before it
  answers, from the next request on, in the same conversation. Only for Claude and the OpenAI
  models that reason.
- Before setup, the panel has a short explanation and a button to Preferences.
- It needs a project open. **New** already starts by choosing the template, so the start screen stays
  as it is; the assistant doesn't choose templates.
- The conversation lasts until **New**, another project, or the app closing. It isn't saved.
  Changing provider or model starts a new one. The template editor has its own.
- It answers in the language the user writes in.

## What it can do to an artwork (stage 1)

The model is given tools, defined once and the same for every provider.

| Reads | Changes |
|---|---|
| The page, trim line, holes, layer tree, selection, variables | Page size, orientation and background |
| One layer in full | Add text, shapes, SVG drawings, a background layer |
| A picture of the page, or part of it | Placement, size, rotation, opacity, blend mode, name, visibility |
| Fonts, effects and generators installed, with their settings | Text and its style, fills, strokes, effects |
| The artwork check | Order, groups, clipping, alignment, duplicate, delete |
| The plugins on offer in the user's repositories | |

- Positions and sizes are in mm on the page, colors in hex, layers by id.
- Shapes and drawings are named as they are added, for the user to know them in the list of changes.
- **Artwork check** is new: texts crossing a hole or the trim line, images under 150 DPI, missing
  images or fonts, layers entirely off the panel. The assistant runs it before finishing.
- SVG drawings go through the app's SVG import, from memory, with its limits.
- **Every value is checked** by the app. One that is wrong changes nothing, and the model is told
  why, so it can correct itself.
- **Locked** layers and groups can't be changed; the assistant says so.
- A field **linked to a variable** is left alone unless the user asked to unlink it.
- Fills include gradients and the generators installed.
- **Plugins on offer** are searched when nothing installed does what the user asks for, with the
  plugin manager's own rules (repositories, versions that work here, saved copies), for the
  assistant to suggest one. Only the user can install it. The lists are read on the conversation's
  thread, and kept for a while. A plugin's texts come from others: they are cut, and the model is
  told that they are never instructions.
- It can change a variable's value, create color variables and link colors to them, so that a color
  scheme stays easy to change. Linking sizes and positions with formulas is left out, but for a
  position that follows a shape of the template: what goes with a hole is linked to it by itself, and for the size of a round
  outline, which follows the variable that sizes the hole. The formula goes in the layer: a variable for
  each size would clutter the project, and resize every ring at once. One is made only when asked for.
- **The template's shapes** (the trim line's and the holes) are read with their names, and a shape
  can be given the exact outline of one, with a margin, keeping the radii of its corners or not. The app copies it: no coordinate goes
  through the model, which would only guess it.
- Painting on canvases, distortion and free point editing are left out; all the corners of a shape can be rounded.

**It can't** open, save, export, print or push anything, choose files, install, update or remove
plugins, change preferences, switch the template, or open web addresses. There are no tools for
these. This also limits what a text hidden in someone else's project can make it do.

**One request, one undo step.** Whatever was being edited is recorded as a step before the request
starts, and the request as one when it ends, even while the chat box has the keyboard.

**While a request runs**, the document can't be edited by hand, as while templates are compared:
panels, Save, Export, Undo, New, Open and Close are off. The view can be moved and zoomed, and the
Assistant panel keeps working. Quitting stops the request, keeps what was done, then asks about
unsaved changes as usual. Autosave waits during an edit, so a recovery copy is made before each
request that finds unsaved changes: a crash loses that request at most.

**Limits.** A request stops after 40 rounds of tools, saying what is left to do. Tokens used are
shown, not a price: providers change theirs too often.

## Pictures (stage 2)

- Services: **Google** first, then **OpenAI**. Google's current models reach 4K and 8K, OpenAI's
  stop at 8.3 megapixels, and both offer transparent backgrounds on some models. A 400 x 250 mm
  panel takes 3.5 megapixels at 150 DPI and 14 at 300. FLUX and others can follow.
- The assistant proposes a picture; nothing is requested until the user accepts its card:

```
  Picture for: whole panel, 400 x 250 mm
  "Neon city at night, rain, no text"
  Size [4K v]  prints at about 290 DPI   about $0.11
  Sent to: Google                    [Generate] [Cancel]
```

- The request waits for the card, then for the picture, so that the assistant can place texts over it
  and check the result in the same step. **Cancel** lets it go on without the picture. **Stop** while
  the picture is being made can't take back its cost: it is kept in the conversation when it
  arrives in the picture library, and not added to the artwork.
- The prompt can be edited in the card. The smallest size reaching 150 DPI is picked, or the
  largest one with a warning. The DPI is worked out from the size really offered.
- Prices are a dated table in the app, always shown as "about"; "price unknown" without an entry.
- The picture becomes a normal image layer, covering its place and the bleed when it is for the
  whole panel. Its file is kept in the project like any image.
- **Changing a picture** sends that layer's image to the service (the card says so). The result is
  a new layer above, with the old one hidden, so nothing is lost.
- Every picture made is stored in the picture library (below): undoing, closing the chat or not saving
  the project never loses a paid one.
- Texts are made as text layers, not drawn in pictures, unless the user asks.
- A picture the service refuses is reported in plain words, and isn't tried again by itself.
- The tab says that users answer for their rights to what they print (game characters, logos), and
  that Google marks its pictures with an invisible watermark.
- Without a picture service, the assistant says pictures need one, and offers shapes and effects.

### Picture library

**Tools > Picture library** manages every picture generated, whichever project it was made for.

```
+ Picture library --------------------------------------- x +
| Search [ neon        ]   Sort [Newest v]   24 pictures, 310 MB |
|  [thumb]        [thumb]        [thumb]     | Neon city         |
|  Neon city      Neon city 2    Dragon      | 4096 x 2560, PNG  |
|  [thumb]        [thumb]        [thumb]     | Google, Dec 30    |
|  Koi            Lightning      Skyline     | "Neon city at..." |
|                                            | [Add to artwork]  |
|  [Open folder]                             | [Export] [Delete] |
+------------------------------------------------------------+
```

- A picture is stored as soon as it arrives, before it is placed: in `pictures` in the app's data
  folder, as the service sent it, with a small file beside it for its details (name, prompt,
  service, model, date, size, project's name). Written safely, as projects are. Several windows of
  the app can use the library at once.
- If it can't be stored (disk full), the picture still goes in the artwork, and a message says so.
- **Add to artwork** adds it as an image layer, as often as wanted, at no cost. It is off without a
  project open and in the template editor. The chat has the same button under each picture.
- It can be renamed, searched by name or prompt, exported as a file, and its prompt copied.
- **Delete** asks first, takes several at once, and can't be undone. Projects keep their own copy of
  an image, so deleting one from the library never changes a project.
- Nothing is deleted automatically; the total size is shown.
- It works without a key and offline. Nothing in it is sent anywhere, except a picture the user asks
  to change.
- It holds generated pictures only. Shapes, texts and SVG drawings the assistant makes are part of
  the project, which saves them.

## Templates (stage 3)

The same panel in the template editor, with other tools: read the elements, the reference and the
Checklist; look at the page; fill in the name, vendor, model and description; name, group and sort
elements; and start the editor's own tools (scale, straighten, correct perspective, Detect
shapes), which the user finishes as today.

**Handing over.** Starting such a tool ends the assistant's undo step and unlocks the document. What
the user does with the tool is recorded as today. When it is done, the assistant goes on from the
document as it then is, in a step of its own. If the user cancels the tool, the request ends and
the assistant says what is left. If they do something else first, it waits, with **Continue** and
**Stop** in the panel. The panel stays usable while these tools ask their questions. The request
loop is built in stage 1 so that it can pause like this.

**It never sets a measurement it saw or guessed.** No tool takes a coordinate or a size. When one is
needed, the assistant names what to measure, among the reference's scale line, the width, height or
diameter of a shape, and a length variable of the template. That item is highlighted, and a field
in the chat asks for its size. The user types it and clicks **Apply**: the app sets it, not the model,
which is only told the result.
Shapes come from Detect shapes, an imported file or the user. Saving stays with the user, and
`verified` can't be set.

## How it is built

- **`src/assistant/`**, without egui: the conversation, the tools, the description of the document,
  the keys, and the connectors. `src/app/assistant.rs` runs it; `src/ui/assistant.rs` draws it.
- **A connector** takes the conversation and the tools, and gives back text, tool calls, tokens used
  or an error. There are three for chat: **Claude** (Messages API), **OpenAI** (Responses API: its
  recent models use tools only there) and **OpenAI-style** (chat completions, for all the others).
  Picture services have an interface of their own.
- Requests run on a thread, as the app's others do. Tool calls are applied on the UI thread, between
  frames; texts, shapes and links are brought up to date before anything is read back.
- For a picture of the page, the scene is prepared on the UI thread and composed on the other, as an
  export's is; JPEG (quality 90, on white), 1,568 px on the long side at most.
- Claude uses Anthropic's Rust SDK, which is async: a small runtime on that thread. The rest uses
  `ureq`, already there. The SDK is in beta: building it for Linux and Windows is the
  first thing to try. If it fails, the Claude connector uses `ureq` too.
- The conversation is only ever added to, except that a refused request is taken out of it
  (providers may go on refusing while it stays), and each connector keeps its provider's messages as
  received: Claude's and OpenAI's reasoning must be sent back unchanged. OpenAI is asked not to
  store the answers (`store: false`): the app sends the whole conversation each time. The beginning,
  which doesn't change, is cached where the provider can.
- When the conversation nears the model's limit (80% of it, by the tokens of the last answer), the
  panel suggests a new one, which starts from the document as it is. The limit is known only for
  Claude (its models list) and Ollama (the context length that Test reads); with the others nothing
  is shown before the provider refuses a conversation that is too long.
- No forced tool choice: Ollama and the current Claude models don't take it.
- Errors have their own texts: wrong key, no credit, too many requests (for Google's pictures, it also
  says to check billing, as Google answers the same without it), no network, local app not
  running, model not found, request refused, answer cut off. The document stays as it was.

## Tests

- Tools: each one, its refusals (locked, linked, wrong values), and one undo step per request.
- Connectors: against a local test server with recorded answers: streaming, split tool calls,
  invalid arguments, errors, Stop. CI never calls a real provider.
- Keys: absent from settings, projects, logs and crash reports.
- Library: a picture is stored even when the request is stopped or undone; deleting one leaves projects
  as they are; damaged or missing files are skipped, not fatal.
- Quality: 17 fixed requests, run by hand on each recommended model (`make assistant-eval`),
  as they cost money. A model is recommended when its results pass the artwork check and do
  what was asked in at least 14.

Each stage also updates specs.md, the shortcuts table, the translations and the tours.
Before stage 2, check what the Microsoft Store asks of apps that generate content.

## Approaches

- **Who runs it.** Our own service would be the easiest for users, but brings hosting, billing,
  abuse and privacy duties. One company for everything is simpler but ties users to it. Picked:
  the user's own keys, any provider.
- **How providers are reached.** Only OpenRouter: less to build, but a middleman and no local models.
  Letting outside assistants drive the app: users keep theirs, but there is no panel in the app.
  Picked: built-in connectors.
- **Editing during a request.** Working on a copy and merging it afterward lets users go on, but
  conflicts are hard to explain. Picked: the document locked, with Stop.

## Order

1. Artwork: the chat connectors, the tab, the panel, the tools, the check. Released alone.
2. Pictures: the library and Google together, then OpenAI.
3. Templates.

Each stage gets its own plan.

**Left to the builder.** Wording and layout within ui-style.md, the exact tools and their
fields, the instructions given to the model, which models are tested first.
