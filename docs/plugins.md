# Plugins

Plugins are shared libraries (`.dll` on Windows, `.so` on Linux) or Python scripts
(`.py`) adding effects and generators (a shape's generated fill), loaded at startup from
the `plugins` folder next to the app and from the one in its data folder (never from the
current directory, except in debug builds); see "Plugins" in [specs.md](specs.md#plugins) for how the app finds
and uses them, and how to install plugins from a repository with the plugin manager.

## Writing a plugin

In Rust, use the [`artwork-plugin-sdk`](../plugin-sdk) crate, from this repository at an
`sdk-vX.Y.Z` tag (see [Releasing the plugin SDK alone](releasing.md#releasing-the-plugin-sdk-alone)): implement its `Effect` trait,
which works on straight RGBA pixels, or its `Generator` trait, which draws a shape's
fill given its pixels per mm; both describe their parameters so the app builds their
controls. A parameter's optional role says what it is for, which picks its control:
`seed` (an int: a random variation the app picks when the effect is added and with a
button; declare it with `Param::seed`, or `seed_param` in Python), `angle` (a float in degrees:
a value and a dial) or `size` (a float length in pixels: fine steps for small values,
shown in mm on text and shape layers); see `Role` in the crate. Parameters given the same
optional group name (`Param::group`) are shown together under it, in a section that
folds, where the first of them is. Export them with
`export_plugin!`. The crate must be a `cdylib`. The
[artwork-creator-plugins](https://github.com/bzhmaddog/artwork-creator-plugins)
repository has complete examples, in Rust and Python.

Other languages can implement the C interface described in
[`plugin-sdk/include/artwork_plugin.h`](../plugin-sdk/include/artwork_plugin.h): one
exported function, `artwork_plugin_entry`, returning a table of effects and generators
whose parameters and values are passed as JSON. The app still loads plugins made for
versions 1 (effects only), 2 (no translations) and 3 (no `fill_only` flag) of this
interface.

In Python, write one `.py` file defining `plugin = Plugin(name, version, effects=[...],
generators=[...])` with subclasses of `Effect` (`apply(image, values, scale)`) and
`Generator` (`generate(image, values, px_per_mm)`), their parameters made with
`int_param`, `float_param`... (with `role=` and `group=` as above), from the
[`artwork_plugin_sdk`](../plugin-sdk/python/artwork_plugin_sdk.py) module, which the app provides
when it runs the file. Pixels are a `bytearray` (a writable numpy view works too, if
numpy is installed); values are a dict. List the packages it needs, if any, in a PEP 723
block at the top of the file (`# /// script`, `# dependencies = ["numpy"]`, `# ///`): the
app's own Python installs them when the plugin is allowed. The module's docstring also describes the
protocol between the app and the plugin: a line of JSON each way over stdin and stdout.
See the Python plugins of
[artwork-creator-plugins](https://github.com/bzhmaddog/artwork-creator-plugins).

An effect that changes colors, not shapes (a tint, a halftone), says so with `fill_only`
(`fn fill_only` returning true in Rust, `fill_only = True` in Python, the
`ARTWORK_EFFECT_FILL_ONLY` flag in C): the app then leaves a shape's stroke and a text's
outline out of it and draws them back unchanged after it, unless the user ticks the
effect's **Include the stroke**. This needs plugin SDK 0.7.0:
plugin interface version 4 for a library, which older apps don't load; older apps ignore it
in a Python plugin.

Effect and generator ids are saved in projects, so keep them stable and prefix them with
something unique to your plugin (`builtin.` is reserved). Both may run on several threads
at once. A generator must draw the same picture at any resolution: it is drawn smaller on
screen than in the export.

The app asks each plugin for its texts in each of the app's languages (`en-US`, `en-GB`,
`fr-FR`) when it loads it, and shows those of the language picked, those of the code where
the plugin has none. Give them as catalogs mapping the texts of the code (names,
descriptions, parameter labels, groups and choice labels; not units) to the language's:
`export_plugin!(..., translations: [("en-US", include_str!("../locales/en-US.json")),
...])` in Rust, `Plugin(..., translations={"en-US": {...}, ...})` in Python;
`untranslated` (Rust) and `plugin.untranslated("fr-FR")` (Python) tell a plugin's tests
what a catalog lacks. A catalog for `fr` or `fr-FR` is used for every French; U.S.
English takes only an `en-US` catalog, never `en-GB`. A catalog that is not one of
strings is left out, with a warning on stderr; that language shows the code's texts.
Translations need plugin SDK 0.6.0: plugin interface version 3 for a library, which older
apps don't load, and `engines.sdk` `>=0.6.0` for a Python plugin.
