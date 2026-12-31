# Versioning and releasing

A release is a `vX.Y.Z` tag pushed to GitHub, on a commit whose `Cargo.toml` has that
version, and a GitHub Release with the Linux and Windows packages and installers attached. You set the
version and push the tag; the [Release workflow](../.github/workflows/release.yml) builds
the packages and makes the release as a draft, which you then publish.

## Setting the version

`make version-check` lists the commits since the last release (its `vX.Y.Z` tag) and
suggests the next version. Only commits that change the app count (`src`, `locales`,
`templates`, `plugin-sdk`, `Cargo.toml` and `Cargo.lock`); tooling, CI, docs and tests
never call for a release. It suggests minor when a commit message adds something
("Added...", "New...") or the plugin interface changed (major from 1.0.0 on), patch
otherwise, counting from the last release; a version `Cargo.toml` was already bumped to is
suggested when it is that far. It suggests the plugin SDK's next version the same way, from
the commits that changed `plugin-sdk`, and adds it to the `make version-bump` line.

```sh
make version-check            # what changed since the last release, and the next version

make version-bump-patch       # increase patch version, commit "Bump version to X.Y.Z+1"
make version-bump-minor       # increas minor version, commit "Bump version to X.Y+1.Z"
make version-bump-major       # increas major version, commit "Bump version to X+1.Y.Z"

make version-bump APP=2.0.0   # an exact version
```

Patch, minor and major count from the current version. `SDK=...` sets the plugin SDK's
version too (its `Cargo.toml` and the Python SDK's `__version__`). A plugin SDK release that
removes or changes something Python plugins use also raises `OLDEST_VERSION` in
`plugin-sdk/src/lib.rs`: the app then stops offering and loading the plugins made for an
older SDK. `make version-bump SDK=minor` (no `APP`) sets only the plugin SDK's, to release
it alone (see [Releasing the plugin SDK alone](#releasing-the-plugin-sdk-alone)). It asks
before committing, and makes no tag and pushes nothing. See
[`scripts/version.sh`](../scripts/version.sh) for the details.

## Releasing

1. If `Cargo.toml` isn't at the version `make version-check` suggests yet, set it on a
   branch and merge it through a pull request (`main` is protected), for example:

   ```sh
   git switch -c release/v0.10.1
   make version-bump-patch
   git push -u origin release/v0.10.1
   gh pr create --fill
   ```

2. Once the pull request is merged, tag the merged `main` with the same version and push
   the tag:

   ```sh
   git switch main
   git pull
   git tag v0.10.1
   git push origin v0.10.1
   ```

   The workflow checks that the tag matches the version in `Cargo.toml` and stops if not.
   If the release raises the plugin SDK's version, tag it too, for the plugins
   (`git tag sdk-v0.8.0`, `git push origin sdk-v0.8.0`): the bump commit prints both.

3. Wait for the **Release** workflow to finish (Actions tab). It builds the packages
   (`.zip`, `.tar.gz`) and installers (Windows setup `.exe`, `.deb`, AppImage) and
   creates a **draft** release for the tag, with them attached and notes
   generated from the commits.

4. On GitHub, open **Releases**, check the draft (notes, the five files), and click
   **Publish release**.

5. Publishing runs the **Pages** workflow (a pre-release as well as a release), which
   updates the download page and the version files the app reads (`version.json`, stable
   releases only; `version-dev.json`, every release); the download page links to the
   release's files on GitHub. It is the only time the site is deployed (besides a run
   by hand, Actions > Pages > Run workflow): a change to `pages/` goes live with the next
   release. The Microsoft Store gets the MSIX package instead:
   download the **store-msix** artifact of the Release workflow run (Actions > the run >
   Artifacts) and upload the `.msix` in Partner Center (the app's submission > Packages).
   It is unsigned; the Store signs it. Its Identity Name and Publisher in
   `installer/msix/AppxManifest.xml` are those Partner Center gives the product
   (Product management > Product identity). The Store listing texts are in `installer/store/` (one `.md` file per
   language); after changing them, `make store-listing` writes the CSV to import in
   Partner Center (Store listings > Import), with the images next to it. The app has an AI
   assistant, so the submission must declare it (Properties > Product declarations, "This product
   incorporates generative AI features"; Store policy 11.16), and what users report with **Report
   content**, as GitHub issues, must be acted on.

## Releasing the plugin SDK alone

A plugin SDK release is an `sdk-vX.Y.Z` tag, on a commit whose `plugin-sdk/Cargo.toml` has
that version. Rust plugins take the SDK at such a tag
(`artwork-plugin-sdk = { git = "https://github.com/bzhmaddog/artwork-creator-app", tag = "sdk-v0.8.0" }`),
so a plugin that needs a new SDK can be committed, built by CI and released without an
app release. No workflow runs for it, and the app doesn't change: an app release ships
whatever SDK `main` has then.

```sh
git switch -c release/sdk-v0.8.0
make version-bump SDK=minor   # commit "Bump plugin SDK to 0.8.0"
git push -u origin release/sdk-v0.8.0
gh pr create --fill
# once merged:
git switch main && git pull
git tag sdk-v0.8.0
git push origin sdk-v0.8.0
```

`make version-check` counts the SDK's commits from its last release: the later of the
last `sdk-vX.Y.Z` and `vX.Y.Z` tags. Released apps still load only the plugin interface
versions they know, and run Python plugins with the SDK built into them: a plugin that
needs a new `ABI_VERSION` or a new Python API reaches users only with an app that has it.

## Building the packages without releasing

Run the **Release** workflow by hand (Actions > Release > Run workflow): it only builds the
packages and keeps them as the run's artifacts for 7 days. Locally, `make dist` builds the
same packages into `dist/`, `make deb` and `make appimage` the Linux installers (all three
need zig and cargo-zigbuild: see [building.md](building.md)), and `make windows-setup` the
Windows one (Inno Setup with Wine in a Docker or Podman container). `make msix` builds the
Store package from WSL2 with the Windows SDK's `makeappx` and `makepri`.
