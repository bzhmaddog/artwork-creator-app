# Tests and checks

`make test` runs the Rust workspace's tests, the scripts' and the Python SDK's; the
pre-commit hook (see [README.md](../README.md)) adds fmt, clippy and coverage. This file
covers the checks with more to them.

## Shape detection

Shape detection is the [shapes-detect](https://github.com/bzhmaddog/shapes-detect) crate's;
its repository measures it on its test sheets, with `make evaluate`.

## The AI assistant

`make test` never reaches a provider: the assistant's tests talk to a small server on the same
computer. What a model makes of real requests is judged by hand, with

```sh
make assistant-eval PROVIDER=claude MODEL=claude-opus-5-6
```

- It costs money with a provider that charges for its models: it says so, and starts once
  `yes` is typed.
- `PROVIDER` is `claude`, `openai`, `gemini`, `mistral`, `openrouter`, `ollama`, `lmstudio` or
  `other`; `ADDRESS` is for the last three, and needed for `other`.
- The key is the one saved in the app, in **Edit > Preferences**, **Assistant**: save it there
  first. It is read from nowhere else, and never printed nor written in the results.
- It first tests the model as **Test** does, then sends the 17 requests of
  `tests/assistant/requests.json`, each to a new conversation on a new project, through the code
  that runs them in the app. Where a level of reasoning can be chosen, it is Medium, whatever the
  app's panel has. There is no plugin repository: a search for plugins says so, and downloads
  nothing.
- For each one, `tmp/assistant-eval/<provider>-<model>/` (ignored by git) gets the project, a
  picture of its page, and a text file: what was asked and expected, the answer, the changes and
  what the artwork check finds. `summary.txt` has a line for each, and
  `results.json` is what the evaluation goes on from.
- It stops at the first request that fails because of the key, the credit, the model's name or
  too many requests, as the others would fail too. Run it again to go on from there: only
  the requests without a result are sent. One that failed because of the service or the network is
  sent again; one that the model refused, cut short or didn't finish has its result, and isn't.
- To ask for everything again, move or delete the folder. A request changed in
  `requests.json` is sent again, and its files are written over.
- Those that failed are listed apart, and never count among those where the check finds nothing.

Look at each picture and answer beside what was expected. A model that did what was asked, with
nothing found by the check, in at least 14 of the 17 goes in `RECOMMENDED`
(`src/assistant/probe.rs`), which marks it as recommended in Preferences.

## Pictures

`make test` never reaches a picture service: its tests have a small server on the same computer
or a stand-in that "makes" a given picture. So what the services really do is tried by hand.

To look at what is drawn without starting the app, in both themes, set a file (for
`PICTURES_PREVIEW`, a folder) and run the ignored test:

| Draws | Command |
|---|---|
| The picture card, in the Assistant panel | `ASSISTANT_PREVIEW=out.png cargo test assistant_panel_preview -- --ignored` (Google), `openai_cards_preview` (OpenAI) |
| Pictures in Preferences | `PREFERENCES_PREVIEW=out.png cargo test pictures_preview -- --ignored` |
| The picture library | `PICTURES_PREVIEW=dir cargo test picture_library_image -- --ignored` |

### Pictures, by hand

With your own key, saved in **Edit > Preferences**, **Assistant**. It costs money: about $0.30
for a run with Google at the sizes that the card picks; OpenAI publishes no price for most
sizes, so look at its usage page. Do it once with each service, on Linux and on Windows.

- A panel background: it covers the panel and its bleed, under the other layers, and prints at
  the DPI that the card said.
- A character with a transparent background.
- A change to a picture already in the artwork: a new layer in its place, the old one hidden.
- **Cancel** on a card: nothing is billed, and the assistant goes on.
- **Stop** while a picture is being made: it arrives in the library, not in the artwork.
- A request that the service refuses: said in plain words, and nothing is added.
- The network cut while a picture is being made: it says that the picture may have been billed.
  Without the network from the start, it says that the service can't be reached.
- Closing the app while one is being made: it asks, **Wait** first.
- With the library's folder read-only: the picture is still added; undone, it is offered to save;
  closing without saving the project asks about it, **Save as...** first.
- The picture library, in English and in French: search, sort, add, rename, export, delete and
  report.

## Dependencies

`make check-dependencies` scans `Cargo.lock` for crates with a known vulnerability or a
malicious version, using [Trivy](https://trivy.dev) in a container. It uses Docker if
installed, otherwise Podman (`CONTAINER=podman` forces one), and fails if anything is
found. The Trivy image version is pinned in the Makefile (`TRIVY_VERSION`); raise it on
purpose rather than following `latest`. Its vulnerability database is cached in
`~/.cache/trivy`.
