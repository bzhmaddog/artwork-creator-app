# Building and packaging

How to build release versions of the app and its packages. Setting up a development
checkout is in [README.md](../README.md); releasing, in [releasing.md](releasing.md).

## Builds

The included `Makefile` builds for Linux and cross-compiles for Windows from Linux or WSL2
(this needs `mingw-w64` and the `x86_64-pc-windows-gnu` Rust target):

```sh
make            # release builds for Linux and Windows
make linux      # Linux only
make windows    # Windows .exe only
make test       # run the tests
make evaluate-detection  # measure shape detection on its test sheets (see testing.md)
make linux-portable  # Linux build that also runs on older distributions (see below)
make dist       # package each build with the templates and tour folders into dist/
make deb        # Linux .deb package into dist/ (needs cargo-deb)
make appimage   # Linux AppImage into dist/
make windows-setup   # Windows installer into dist/ (Inno Setup in a Docker/Podman container)
make msix       # Microsoft Store package into dist/ (the Windows SDK's makeappx, from WSL2)
```

The Linux packages (`make dist`, `make deb`, `make appimage`) are made from
`make linux-portable`, which links against an old glibc (2.28, `GLIBC` in the `Makefile`)
so they run on older distributions too. It needs [zig](https://ziglang.org/download/) in
the `PATH` and [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild):

```sh
cargo install cargo-zigbuild --locked
cargo install cargo-deb --locked    # for make deb
```

## Packages and installers

Each release also has installers, built by the Release workflow: a setup `.exe` for
Windows ([Inno Setup](https://jrsoftware.org/isinfo.php), from
[`installer/artwork-creator.iss`](../installer/artwork-creator.iss)), with a Start menu entry
and `.artwork` files opened with the app; a `.deb` (settings in `Cargo.toml`, made with
[cargo-deb](https://github.com/kornelski/cargo-deb)) and an AppImage
([`scripts/appimage.sh`](../scripts/appimage.sh)) for Linux. Built for glibc 2.28, the `.deb`
installs on any Debian or Ubuntu from Debian 10 / Ubuntu 20.04 on. The Microsoft Store gets
an MSIX package instead ([`installer/msix`](../installer/msix), `make msix`), which the Store
signs. Every package ships a Python of its own for the Python plugins, the same version,
with pip to install the packages plugins need, at pinned versions checked against their
SHA-256: the Windows ones (zip, setup `.exe`, MSIX) python.org's embeddable Python with
pip's wheel, in a `python` folder next to the app
([`scripts/python-embed.sh`](../scripts/python-embed.sh)); the Linux ones a relocatable
CPython from [python-build-standalone](https://github.com/astral-sh/python-build-standalone),
in a `python` folder next to the app (`.tar.gz`) or in `../lib/artwork-creator/python/`
(`.deb`, AppImage) ([`scripts/python-linux.sh`](../scripts/python-linux.sh)). Installed, the
app finds its templates, and the guided tour's sample (`tour/`), in
`../share/artwork-creator/` from the executable when there are none next to it.

## Icon and desktop menus

The app's icon is in [`assets/icon`](../assets/icon): the SVG it is drawn from, PNGs from 16
to 1024 px and the Windows `.ico`. `build.rs` builds the `.ico` into the Windows
executable (with MinGW's `windres`; `WINDRES` names another one), and the app sets the
256 px PNG as its window icon. The Linux package also holds `artwork-creator.png` and
`artwork-creator.desktop`: to list the app in the desktop's menus, copy the PNG to
`~/.local/share/icons/` and the `.desktop` file to `~/.local/share/applications/`, with
its `Exec` line set to where the executable is.

On Wayland the window icon is not used: the desktop shows the icon of the `.desktop` file
named after the window's app id (`artwork-creator`). The `.deb` installs one; the AppImage
installs its own each time it starts (`src/desktop.rs`): `artwork-creator.desktop` in
`~/.local/share/applications/`, its `Exec` line set to the AppImage, and the 256 px icon
in `~/.local/share/icons/hicolor/256x256/apps/`. It doesn't when a package installed the
app's `.desktop` file, nor over one it didn't write (one without its
`X-ArtworkCreator-AppImage=true` line). To take the AppImage out of the menus, delete both
files.
