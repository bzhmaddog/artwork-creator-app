# Artwork Creator

[![Test](https://github.com/bzhmaddog/artwork-creator-app/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/bzhmaddog/artwork-creator-app/actions/workflows/test.yml)
[![CodeQL](https://github.com/bzhmaddog/artwork-creator-app/actions/workflows/github-code-scanning/codeql/badge.svg)](https://github.com/bzhmaddog/artwork-creator-app/actions/workflows/github-code-scanning/codeql)
[![Quality Gate Status](https://sonarcloud.io/api/project_badges/measure?project=bzhmaddog_artwork-creator-app&metric=alert_status)](https://sonarcloud.io/summary/new_code?id=bzhmaddog_artwork-creator-app)
[![Coverage](https://sonarcloud.io/api/project_badges/measure?project=bzhmaddog_artwork-creator-app&metric=coverage)](https://sonarcloud.io/component_measures?id=bzhmaddog_artwork-creator-app&metric=coverage)

A desktop app for designing printed artwork for arcade controllers and fightsticks, for
Windows and Linux, built in Rust with [egui](https://github.com/emilk/egui). What it does,
feature by feature, is in [docs/specs.md](docs/specs.md).

> **Note:** this project is shamelessly vibecoded. It was built by describing features to
> an AI coding assistant ([Claude Code](https://claude.com/claude-code)), not by writing
> the code by hand. It has tests and works for its author, but read the code with that in
> mind.

## AI assistant

The optional **Assistant** panel changes the artwork as you ask in your own words, with the AI
provider you choose: Claude, OpenAI, Gemini, Mistral, OpenRouter, another compatible service, or
a model on your own computer (Ollama, LM Studio). Nothing is sent before you choose one in
**Edit > Preferences**, **Assistant**. From then on, what you ask goes to that provider, with a
description of the artwork (names of its template's shapes, names and texts of its layers
included) and, for a model known to see them, pictures of the page. It can also propose pictures, which Google or OpenAI makes with
your own key if you accept them; they are kept in a picture library. Your key is kept in the system's key store or, where there is
none, in a file only you can read. [PRIVACY.md](PRIVACY.md) has the details, and
[docs/specs.md](docs/specs.md#assistant) what the assistant can do.

## Setup

You need git, a [Rust toolchain](https://rustup.rs) (edition 2024), python3 and
python3-venv, and `mingw-w64` for the Windows checks. Then clone the repository and
install the tools the quality checks need and the git hooks, once:

```sh
git clone https://github.com/bzhmaddog/artwork-creator-app.git
cd artwork-creator-app

# Install rustfmt, clippy, the Windows target, cargo-llvm-cov, rust-analyzer, a .venv with
# Python's coverage and the hooks, then check that every tool is there
make dev-setup
```

rust-analyzer is there for code completion and checks in an editor (VS Code's
rust-analyzer extension and others). `make dev-setup` first checks the tools it can't
install itself and stops, saying how to install them, while one is missing.
`make check-tools` lists every tool, what it is for and whether it is installed.

## Running and testing

```sh
cargo run --release   # build and start the app
make test             # Rust workspace, scripts and Python SDK tests
```

The guided tours start by themselves only once. To have them start in every session while
working on them, run `cargo run --features tour-at-each-start`, or add
`"tour-at-each-start"` to `default` under `[features]` in `Cargo.toml` (without committing
it: releases are built with the default features).

Before each commit, the hook runs the CI checks: `cargo fmt --check`, clippy for Linux and
Windows (some lints only fire on one of them), and the tests on Linux under coverage. It
fails when the lines changed since `main` are covered below 80%, as the SonarQube Cloud
quality gate does, and lists the files with uncovered lines; `make coverage` runs that
check alone (`MIN=...` sets another threshold). The Windows check is skipped if the
`x86_64-pc-windows-gnu` target is not installed. Run them by hand with `make pre-commit`,
or for one target with `make pre-commit ARGS=--linux` or `ARGS=--windows`.

### Drawing tablets on Linux

On a Wayland session, a drawing tablet's pen moves the cursor but its taps and presses may
not register. The app's window library, winit 0.30 (through egui), doesn't support
Wayland's tablet protocol, so the app gets only the compositor's mouse fallback for the
pen, which can lose the tip presses. Until egui moves to a winit with tablet support, start
the app under X11 (XWayland), where the pen works as a mouse, by emptying `WAYLAND_DISPLAY`:

```sh
WAYLAND_DISPLAY= cargo run --release
WAYLAND_DISPLAY= ./artwork-creator-*-linux-x86_64.AppImage   # the AppImage, likewise
```

This needs XWayland, which most desktops run. Under X11 the app loses Wayland's own
scaling and window icon.

## Documentation

- [docs/specs.md](docs/specs.md): what the app does, feature by feature.
- [docs/conventions.md](docs/conventions.md): consistency between features, U.S. English,
  translations.
- [docs/ui-style.md](docs/ui-style.md): the interface's look and layout rules.
- [docs/testing.md](docs/testing.md): the shape detection and AI assistant evaluations, the
  tries of pictures, and the dependency scan.
- [docs/building.md](docs/building.md): release builds, packages, installers and the icon.
- [docs/releasing.md](docs/releasing.md): versions and releases of the app and the plugin SDK.
- [docs/plugins.md](docs/plugins.md): writing a plugin, in Rust, Python or C.
- [docs/template-repository.md](docs/template-repository.md): the template repository.
- [PRIVACY.md](PRIVACY.md): what the app sends and keeps.

## License

Licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE): free to use, copy,
modify and share for any non-commercial purpose.

**Selling artwork made with this app is not allowed.** Using it to make artwork, panels or
controllers for sale (commissions, shops, made-to-order or batch production) is commercial
use and needs the author's permission. Making artwork for your own controller is fine,
and so is selling your own controller secondhand later.

For commercial use, please contact the author.
