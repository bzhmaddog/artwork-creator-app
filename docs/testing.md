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
- It first tests the model as **Test** does, then sends the 15 requests of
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
nothing found by the check, in at least 12 of the 15 goes in `RECOMMENDED`
(`src/assistant/probe.rs`), which marks it as recommended in Preferences.

## Dependencies

`make check-dependencies` scans `Cargo.lock` for crates with a known vulnerability or a
malicious version, using [Trivy](https://trivy.dev) in a container. It uses Docker if
installed, otherwise Podman (`CONTAINER=podman` forces one), and fails if anything is
found. The Trivy image version is pinned in the Makefile (`TRIVY_VERSION`); raise it on
purpose rather than following `latest`. Its vulnerability database is cached in
`~/.cache/trivy`.
