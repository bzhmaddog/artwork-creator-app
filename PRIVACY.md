# Privacy Policy

Last updated: December 30, 2026

Artwork Creator is a desktop application made by bzhmaddog. This policy explains
what the application does with your data.

## Data collection

Artwork Creator does not collect, store, transmit or share any personal data, except what
its optional AI assistant sends to the AI provider you choose, once you have set one up
(see [AI assistant](#ai-assistant)). None of it is sent to the application's author.

- No account or sign-in is required. The AI assistant uses your own account with the
  provider you choose, if that provider needs one.
- No telemetry, analytics, crash reports or usage statistics are sent.
- No advertising and no third-party tracking.

## Internet connections

The application connects to the internet only to:

- check for a new version of itself, by reading a small file giving the latest version on
  the project's web page (bzhmaddog.github.io, hosted by GitHub); not the Microsoft Store
  version, which the Store updates;
- read the lists of the plugin repositories (the official one on GitHub, and any you add), to
  look for new versions of your plugins, to show the plugins on offer and to let the AI
  assistant search them;
- download the plugins you choose to install or update, and, from the Python Package Index
  (pypi.org), the packages that a Python plugin needs;
- read the lists of the template repositories (the official one on GitHub, and any you add),
  to show the templates on offer and to look for a new version of a project's template, and
  the official list of controllers, to suggest their names;
- download templates and the small pictures of them;
- if you add a template repository that runs on your own computer, ask it whether it takes
  templates, and send it those you choose to push to it;
- use the AI assistant, once you have set it up (see [AI assistant](#ai-assistant)).

Some of these requests don't wait for you to ask for them:

- at startup: the check for a new version of the application and, when plugins are installed,
  the plugin repositories' lists;
- when you open a project: the template repositories' lists, to look for a new version of
  its template, unless that template is one of your own. If there is a new version, it is
  downloaded, but not used unless you accept it;
- when a layer you select uses an effect that isn't installed: the plugin repositories'
  lists, to find it;
- when the AI assistant, working on what you asked, searches the plugins on offer: the plugin
  repositories' lists;
- when you open the template manager, also to choose a project's template: the template
  repositories' lists, the list of controllers and the pictures of the templates shown;
- when you edit a template: the list of controllers;
- when you open a project or the template manager, or edit a project's template: the question
  to a repository on your own computer, if you added one;
- when you open the plugin manager, or the repositories' tabs in Preferences: the lists they
  show.

The others are made only when you ask for what needs them: to install, update, allow, compare
or push something, to add a repository, or to change the update channel, for instance.

Apart from the AI assistant's, and the templates you push to a repository on your own
computer, these requests send no personal data and nothing that is in your projects. A
request can still tell the server which template or plugin it is for: when a project is opened
and its template has a new version, the request for that version names the template. As
with any web request, the server sees your IP address. That server is GitHub's for the official
repositories, and GitHub's own privacy statement covers what it keeps; for a repository you
add, it is the one at its address, and those its list gives for its files.

## AI assistant

The AI assistant changes your artwork as you ask in your own words, using an AI provider.
It is optional. **Until you choose a provider in Edit > Preferences, Assistant, it sends
nothing.**

Once you have chosen one, the application sends the following to that provider.

When you send a message in the Assistant panel, and while the assistant works on it:

- your messages in the current conversation, and the assistant's answers to them;
- a description of the artwork that is open: its page and panel, and its layers with their
  names (an image's layer is named after its file, unless you rename it), their texts, their
  places and their settings, which one is selected, and its variables;
- the result of each change and each check that the assistant makes;
- pictures of the page, with the images in it, only if Test in Preferences has shown that the
  model sees pictures;
- the names of the fonts installed, and the names, descriptions and settings of the effects
  installed, with the names of the plugins they come from, when the model asks for them;
- when the model searches the plugins on offer: the names, descriptions, versions and effects of
  those it finds in your plugin repositories, the names of these repositories, whether and when
  their lists could be read, and which of those plugins are installed, with their version and
  whether they are in use. The addresses of the repositories are not sent.

In Preferences:

- **Test** sends a few short requests written in advance and a small plain red picture. With
  Claude and Ollama, it also asks how long a conversation the model takes. They hold nothing
  about you or your projects.
- Opening the list of models asks the provider for it. Nothing about your projects is sent.

Your API key goes with each of these requests, to that provider only. With Claude, they
also say which kind of operating system and processor your computer has. As with any web
request, the provider sees your IP address.

**Who receives it.** The provider chosen in Preferences: Anthropic (Claude), OpenAI, Google
(Gemini), Mistral AI, OpenRouter (which passes the requests on to the company that runs the
model), or the service at the address set there.
What it does with what it receives, and how long it keeps it, is covered by its own privacy
policy, not by this one.

**A model on your own computer or network.** With a local address, such as Ollama's or LM
Studio's, the application sends all this to that address only, so it stays on your computer
or your network. The exception is a program at that address that passes it on, for example for
a model that runs in the cloud.

**Where your API keys are kept.** In your system's key store (the Credential Manager on
Windows, the Secret Service on Linux, such as GNOME Keyring or KWallet). Only where that store
is missing or can't take a key, it is kept in a file in the application's data folder,
`assistant-keys.json`, which is not encrypted and which only your user account can read.
Preferences says which of the two is used.

**How to remove them.** In Edit > Preferences, Assistant, choose the provider and click
**Remove** beside its key; do so for each provider you gave a key for. Choosing another
provider, or None, does not remove a key. With None chosen, no new request is sent, and
choosing it ends the one the assistant is working on; so does removing the key it uses.

The conversation is not saved: it is gone when you start a new one, open another project,
change the provider, its key, the model or the address, or close the application. This does
not delete what the provider has received.

## Data stored on your computer

The application keeps the following on your own computer only:

- the projects, images and exports you create, where you choose to save them;
- your settings (preferences, keyboard shortcuts, print settings, the projects opened
  recently, the repositories you add, the AI assistant's provider and, for each provider you
  have chosen, also those no longer in use, the model, the address, how much the model is to
  reason and what is known of it);
- the API keys you enter for the AI assistant (see [AI assistant](#ai-assistant));
- recovery copies of open projects (autosave), so work can be restored after a crash;
- crash reports: the error, the app's version and the plugins loaded, which may include
  names of files and folders;
- templates and plugins you add, made or downloaded, and the Python packages that plugins need;
- copies of what was downloaded, in the `cache` folder of the application's data folder, so that
  it isn't downloaded again or can be used without a network: the lists of the template and
  plugin repositories and of the arcade controllers, and the thumbnails and files of templates;
- in the same folder, the DWG drawings you import, converted;
- files needed for a moment, such as a PDF to print or a template being opened or downloaded,
  in a folder of the system's temporary folder. It is removed when the application closes; after
  a crash it can stay there until you or the system remove it.

These files never leave your computer unless you share them yourself; what the AI
assistant sends about an open project, and where API keys go, is described above.
Uninstalling the application and deleting its data folder removes what is kept there, but not
API keys kept in your system's key store: remove those first, as described above.

## Plugins

Plugins are installed by you and run on your computer. Third-party plugins are not
covered by this policy; check with their authors what they do.

## Children

The application does not collect data from anyone, including children.

## Changes

If this policy changes, the new version will be published at this same address
with an updated date.

## Contact

Questions about this policy: open an issue at
https://github.com/bzhmaddog/artwork-creator-app/issues
