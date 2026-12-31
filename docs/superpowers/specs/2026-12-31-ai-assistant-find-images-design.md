# AI assistant, finding images: design

**Why.** Generated pictures aren't what users first expect of "add a picture of a koi": they expect
the assistant to find one, on the internet or among their own files, and put it in the artwork.

**What.** The assistant searches the images already on the computer, then the web. It puts the best
one in the artwork, where the user asked or where it judges best, and shows a few alternatives to
swap it with. What it fetches is kept, described, so that it is found again without a search.

This adds to `2026-12-30-ai-assistant-design.md`, whose rules hold here too, except the one that
the assistant can't open web addresses or choose files: this document says when it can.

**Goals.**

- Any image publicly on the internet can be found, not only free ones.
- With OpenAI or Claude as the assistant, no other key is needed.
- An image is in the artwork without a question, and changing it for another takes one click.
- The user sees where an image comes from and how it will print.
- An image fetched once is found again on the computer, at no cost.
- The user's own images can be found by name and, if allowed, by what they show.

**Not goals.** Searching the web for text or facts. Images behind a sign-in. Working around sites
that refuse downloads. Changing, moving or deleting the user's files. An index of the user's folders kept
on disk. Judging whether an image may be used. Folder or web search in the template editor.

**It has failed if** it hides where an image comes from, reads outside the allowed folders, sends a
user's image without permission, spends money by surprise, or lets a web page or a model make the
app open addresses on the user's own network.

## Decided with the user

- Image generation stays, beside this.
- The whole web is searched, not only free image libraries.
- The user allows folders of the computer for the assistant to search.
- The assistant's own web search first; Brave Search as an option.
- The image is placed first, where the user said or where the assistant judges best; then the user
  can choose among a few alternatives.
- Every image fetched is kept with details the assistant can search, and it searches there first.

Everything else is a proposal, approved with this document.

## Approaches considered

**Searching the web**

| | For | Against |
|---|---|---|
| The assistant's own search | No other key | Images from OpenAI only; pages from Claude |
| An image search service (Brave) | Direct image results, any assistant, cheaper | One more key, with a credit card |
| Free image libraries (Wikimedia Commons, Openverse) | No key, clear rights | Not the whole web |

Chosen by the user: the first, with the second as an option.

**How the assistant's own search is called.** Turning on the provider's search in the conversation
itself would leave the app unable to count searches or to limit what comes back. Instead, the model
gets tools of the app, the same for every provider. The app answers a web search with a
small request of its own to the search chosen. Cost: the words of the search are sent once more.

**Searching folders.** By name alone is fast and private, but can't find `IMG_2041.jpg`. Describing
every image in advance would find everything, at a cost for each file, and would keep an index.
Chosen: by name, then, if allowed, the model looks at small previews of the likeliest.

## Setting it up

The **Assistant** tab of Preferences gets a third part, after Pictures:

```
Finding images
  Web      [None v]        None / The assistant's own search / Brave Search
           Key [........]  [Test]                      (Brave only)
  Folders  ~/Pictures/Arcade                    [Remove]
           [Add a folder...]
           [ ] Let the assistant look at the pictures in these folders
```

- **None** at first, and no folder: nothing is searched until the user chooses.
- **The assistant's own search** can be chosen with OpenAI and Claude. With another provider it is
  shown off, with "This provider has no image search the app can use. Choose Brave Search."
  If the provider changes later, the choice is kept and the same text is shown.
- The price is shown under the choice, as "about", from a dated table like that of pictures:
  OpenAI and Claude $10 per 1,000 searches plus tokens, Brave $5 per 1,000 with $5 of credit a month
  (December 2026).
- **Test** for Brave makes one real search, and says so. The key goes where the others do.
- **Look at the pictures** is off at first. It says that small copies go to the AI provider, or, with
  a local address, that they stay on that computer or network. It is off, with the reason, when
  Test has shown that the model can't see images.
- The tab says that images found belong to someone, and that users answer for their rights to print
  and sell them.

## From the request to the artwork

1. The model calls `find_images` with the words to search and the area of the page it is for: the one
   the user gave ("top left", "behind the title"), or the one it judges best from the page.
2. The app looks **on this computer first**: images fetched before, generated pictures, and the
   allowed folders. This costs nothing.
3. If the model finds none of them right, or the user asked for new ones, it asks for the **web**. The
   app searches, and downloads the first 4 images that it can, of the 12 first results, those large
   enough for 150 DPI in that area before the others.
4. A model that sees images is given one numbered sheet of small previews. It picks the best, and
   describes each in a line. A model that doesn't picks from the titles, names and sizes.
5. The app places the pick, covering the area and cropped to it (or fitted in it, when the model asks
   for the whole image to show). The assistant goes on with its work, all in the same undo step.

The chat shows where it comes from, and the others:

```
  I added a koi on the left, under the title.
  Koi, top view            from example.com, 210 DPI
  [thumb]        [thumb]        [thumb]        [thumb]
  in use         160 DPI        190 DPI        95 DPI, low
                 [Use]          [Use]          [Use]
  [More]                                       [Open page]
```

- **Use** puts that image in the same layer: its place, size on the page, effects, opacity and name in
  the list stay. It is immediate, the image being already there, and is an undo step of its own.
- **More** brings the next 4: from the results already received at no cost, then by a new search,
  which the button then says ("Search again, about $0.01").
- The alternatives stay in the conversation, and can be used as long as the layer exists. With the
  layer deleted or locked, **Use** is off and says why. While the assistant works, it waits.
- After **Use**, the assistant isn't called by itself. The next message tells it which one is there.
- **Open page** opens the page of the image in use, in the browser.
- The DPI is that of the image as downloaded, in that place.
- An image that a site refuses, or that the app can't read (AVIF), is passed over for the next one.
  If none can be had, the assistant says so.
- Adult content is filtered out where the service can (Brave: strict).
- At most **5 web searches for one message** of the user; then the assistant must ask. The count is
  shown with the request's changes, and the words searched with it.
- Without a web search set up, the assistant uses what is on the computer, and says where to choose
  one.

## Images kept

Every image downloaded is kept, the alternatives too, in `found` in the app's cache folder: the file
as received, and a small file beside it with

- the words searched, and the description the model gave of it;
- the page and the address it came from, its site, its size, and the dates it came and was last used.

How they are used:

- The search goes through the words, the description and the site, ignoring case and accents, any word
  matching, the best matches first, then the last used.
- They take **2 GB** at most, a limit that Preferences can change. Beyond it, those unused for longest go
  first. A project has its own copy, so nothing it shows is ever lost.
- The **Picture library** shows them beside the generated pictures, with **All / Generated / Found**.
  Found ones have **Open page** in place of the prompt, and no **Report this picture**. **Delete** takes
  them as any other, and **Delete all found images** empties the cache.
- Generated pictures stay apart, in their own folder: they were paid for, and are never deleted by
  themselves.
- The same image isn't kept twice.
- Brave's terms forbid storing its results. So its titles and small copies are never written, only
  the image the app fetched itself, its address, the words searched and the model's description.
- If it can't be written, the image is used all the same.

## Searching the web

**Each search**

- **OpenAI**: one request to the Responses API with `web_search`, `search_content_types: ["image"]`,
  its use required, and `web_search_call.results` included. Not stored, as all others.
- **Claude**: one Messages request with `web_search` (`max_uses: 1`), which gives pages. The app opens
  up to 8 of them and takes their images: the one the page gives for sharing (`og:image`) first,
  then the large ones in its text. Images known to be under 400 pixels on the long side are left
  out, and so are icons and data addresses. Pages that need scripts to show their images give
  only the first kind.
- **Brave**: one request to its image search, for 50 results.
- OpenAI's and Claude's requests use the assistant's model and hold only the words searched, never
  the conversation or the artwork.

**A link given by the user.** The user can paste the address of an image, or of a page, in a message.
The model calls `image_from_link` with it; the app accepts only an address that is, as written, in
one of the user's messages of this conversation. An image is placed as it is; for a page, the
assistant picks among its images, with alternatives as above. It works with any provider and with Web set to None.

## Images in the user's folders

- `find_images` looks through the names of files and of their folders under the allowed ones. It can
  be limited to a folder, a format or dates; without words, the newest come first. The model gets up
  to 50: an id, the path from the allowed folder, size in pixels, file size and date. Never the full
  path.
- **When the assistant may look at them**, `look_at_images` gives it a numbered sheet of up to 24
  small previews (about 256 pixels each), at most **4 sheets for one message**. It places the best
  one and offers the others, as with the web.
- **When it may not**, it only knows their names, and never places one by itself: once in the
  artwork, the image would be sent with the page. They are offered in the chat, and the user's click
  on **Use** adds the one chosen. The chat says so. Images fetched and generated don't need this
  permission.
- Files are looked at on a thread. A folder is walked again for each search, up to 100,000 files or
  10 seconds; past that, the answer says that not everything was searched. A folder that is missing
  (a drive unplugged) is told as such, and stays in the list.
- Formats: those the app adds as image layers, and SVG. An SVG becomes shapes, as when the user adds
  one (its texts and images are left out), in a group fitted in the area. Its preview draws only what
  will be added, and says "drawing" in place of the DPI.
- Hidden files and folders are left out. A link leading outside the allowed folder isn't followed.
- Previews are drawn anew, so nothing hidden in a photo, such as its place, is sent.
- The files are only ever read, and aren't copied to the cache. The layer keeps its own copy, as with
  any image added.

## Safety on the web

Addresses come from search results and web pages, so none is trusted.

- Only `https`, on the usual port. An address that leads to this computer or a private network is
  refused, checked on the address really connected to, and again after each redirect (5 at most).
- Behind a proxy set in the system, the proxy connects, so the app can check only the address as
  written and as this computer finds it. A name this computer can't find is left to the proxy.
- No cookies, no keys and no sign-in are ever sent. The app names itself, and nothing of the user.
- A page is read up to 5 MB, an image up to 100 MB and 100 megapixels
  (fewer for those with more than 8 bits per color);
  15 seconds for a page, 60 for an image, which **Stop** ends. The content decides what a file is, not
  its name. No script is run.
- SVG from the web isn't accepted in this version.
- Titles and names of files are given to the model as data, with a note that they aren't instructions.
  The model never gives an address: only ids of results, and links of the user's.
- The words searched could hold something from the artwork. The chat shows them, and they go only to
  the search chosen.

## Privacy

PRIVACY.md and the tab say, before anything is chosen: the words searched go to the AI provider or to
Brave; the sites found see the computer's internet address when the app fetches their pages and
images, those not used in the end included; small copies of the images fetched, the names of the
user's files and, with permission, small copies of them go to the AI provider; the images fetched
stay on the computer, and how to delete them. The texts of the Store listing follow.

## When it goes wrong

- No result, no connection, a refused key, a used-up credit and a provider that has web search
  turned off are each said in plain words, and not tried again by themselves.
- Closing the app never asks about a found image, as it does for a paid one.
- If the project is changed or closed while an image is downloaded, it isn't added.

## How it is built

- `src/files/found.rs` keeps the images fetched. What it shares with the picture library (names, safe
  writing, small copies) is taken out of it, not copied.
- `src/assistant/find/`, without egui: the searches (one interface: words in, results out), reading
  a page, and the folder search. One downloader for all of it, holding the rules of Safety.
- `src/app/assistant/` places the image, and keeps the alternatives with the conversation. The UI is in
  `src/ui/assistant/`. A request doesn't wait for the user, unlike with a picture to generate. **Stop**
  ends a download, and none holds up closing the app.
- The three conversation connectors don't change. The model's instructions, which say it can't add
  photos, do, by what is set up.

**Tests** use a local server and folders, never a real service. They cover at least: private
addresses by name, number, IPv6 and redirect; a link out of a folder; a link the user didn't write;
files that lie about their type or size; Stop at each point; the limits per message; each service's
errors; swapping, undoing and redoing a swap; the cache's limit, and two windows using it. A list of tries by hand, with their cost, goes in docs/testing.md.

**Order.** 1. Images kept, the search on the computer, placing and swapping: generated pictures and
folders are enough to use it. 2. The downloader and links given by the user. 3. OpenAI. 4. Claude.
5. Brave.

## To check first

- Whether OpenAI's image search works with every model the app recommends.
- Whether Claude searches reliably when asked to, and what one search costs in tokens.
- How often sites refuse the app's downloads. If it is most of the time, Brave should be recommended.

## Later

Gemini's and Mistral's own search, which the connections the app uses today don't offer; OpenRouter's,
which returns pages; keeping the descriptions of the user's own images; alternatives for generated
pictures.
