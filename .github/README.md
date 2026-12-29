<div align="center">

<img src="assets/banner.webp" width="880" alt="DoroCord, written in rounded letters with an orange as the second o, next to Doro on dotted cream paper">

**A mod for Discord's native desktop app, with plugins, themes and Doro.**

[![Latest release](https://img.shields.io/github/v/release/Project-Colony/DoroCord?label=release&labelColor=82406b&color=f5a9cc)](https://github.com/Project-Colony/DoroCord/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Project-Colony/DoroCord/ci.yml?branch=main&label=ci&labelColor=82406b&color=f5a9cc)](https://github.com/Project-Colony/DoroCord/actions/workflows/ci.yml)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20macOS-f5a9cc?labelColor=82406b)](#installation)
[![License: EUPL-1.2](https://img.shields.io/badge/license-EUPL--1.2-f5a9cc?labelColor=82406b)](../LICENSE)
[![Project Colony](https://img.shields.io/badge/Project-Colony-f28c28?labelColor=82406b)](https://github.com/Project-Colony)

[Doro](#doro) | [Themes](#themes) | [Plugins](#plugins) | [Installation](#installation) | [Your own pictures](#your-own-pictures) | [Privacy](#privacy) | [Releases](https://github.com/Project-Colony/DoroCord/releases)

</div>

Discord Phoenix is Discord's new desktop client, still in early access. It is written in Rust instead of running in a browser engine, so mods made for the old client do not work in it. DoroCord adds plugins, themes and Doro, a small pink mascot, all managed from Discord's own settings. If you don't have Phoenix yet, the installer can download it for you on Linux and Windows.

DoroCord is a fork of [Sunbird](https://github.com/sunbird-tools/sunbird) that gets its updates from this repository and checks their signature first.

<div align="center">

<img src="assets/theme-sticker-book.webp" width="880" alt="Discord with the Doro Sticker book theme: cream paper, white panels, pink frames and rounded corners, Doro's face next to every name, and Doro walking over the message box">

</div>

The screenshots on this page show the real app with an invented server, people and messages.

> **Status:** the maintainer uses DoroCord on Linux x86-64. Nobody on the project has used the Windows, macOS or arm64 versions with a real account yet. GitHub's computers build all of them, but run tests only on Windows x86-64 and on an Apple silicon Mac. If you use one, tell us how it went in the [issues](https://github.com/Project-Colony/DoroCord/issues), which is also the place to report problems.

## Doro

<div align="center">

<img src="assets/doro-plugin.webp" width="880" alt="Four close-ups of the doro plugin: Doro's face after names in a chat with the line Doro approves of this message, Doro's face in the member list, her button next to the microphone, and a notice that says I brought an orange. Want half?">

</div>

Doro is a character from the game GODDESS OF VICTORY: NIKKE. Turn on the `doro` plugin on the Plugins page of Discord's settings, and it adds:

- her face next to names, in messages and in the member list. You choose whose: yours (the default), yours and your friends', everyone's or nobody's.
- the line "Doro approves of this message" under messages that contain "doro".
- a button in the row with your microphone. Press it and she says something nice.
- her face in the tooltip of each server.

Every place has its own switch in the plugin's settings, and an SVG of yours can replace her face. Only you see any of it.

### Walking Doro

<div align="center">

<img src="assets/doro-walk.webp" width="880" alt="Doro walking from left to right along the bottom of the Discord window">

</div>

On Linux x86-64, the `shader-background` plugin puts a Doro button in the message box. Press it and she walks along the bottom of the window, over Discord, from the left edge to past the right one, at about 120 px a second. Clicks on her still reach Discord underneath. Clicking her, or pressing the button again, also makes her stop and play a second animation three times before she walks on.

When you turn the plugin on, DoroCord asks whether it may run native code. Allow it and restart Discord: neither the walks nor the wallpaper below show before that. An update that changes that code asks again.

Both animations come with DoroCord. To use your own, put them in [the stickers folder](#the-stickers-folder):

| File | What it is |
|---|---|
| `walker.gif` | the walk, drawn at its own size |
| `walker-react.gif` | what she does when she stops |

Each is a GIF of at most 32 MB, 512 px a side and 64 frames, read again for every walk.

## Themes

<div align="center">

<img src="assets/theme-wallpaper.webp" width="880" alt="Discord with the Doro Wallpaper theme: the same colours over a wallpaper full of Doros, which shows through white cards">

</div>

The Themes page of Discord's settings lists 59 themes that come with DoroCord, on Linux, Windows and macOS. They are all off at first, and turning one on turns off the one before. If no theme plugin is on, DoroCord also turns on `desktop-themes`, the plugin that shows them, and installs it first if you don't have it.

| Theme | What it looks like |
|---|---|
| **Doro · Sticker book** | The first picture on this page. Cream paper, white cards in pink frames, rounder corners. |
| **Doro · Wallpaper** | The picture above. The same colours over a wallpaper, Doro's or your own. |
| **Stellar Blade**, 5 themes | The colours of EVE, Tachy, Lily, Enya and Kaya. |
| **Colony**, 52 themes | 24 palettes known from code editors, most of them in dark and light: Catppuccin, Gruvbox, Nord, Dracula, Rosé Pine, Tokyo Night and others. [The credits](#license-and-credits) name them all, with their authors. |

The search field finds a theme by its name, and typing "light" or "dark" lists those. The pencil opens the theme's file, on macOS in your text editor and on Linux and Windows in the program set for `.css` files. What you save shows right away if the theme is on. Turning a theme on or editing it puts a copy in your themes folder. The bin deletes that copy, and the theme is back in the list as it came.

A new DoroCord version also updates these themes, except those you edited. That includes the two Doro themes if you imported them from their link in 0.7.0. If a theme file of yours has the same name as one of them, the page lists yours instead.

The wallpaper comes with DoroCord too. A picture of yours named `background.webp` in [the stickers folder](#the-stickers-folder) replaces it. Despite the name it can be a PNG, JPEG, WebP or GIF (first frame only), up to 32 MB, 8192 px a side and 40 million pixels. The `shader-background` plugin draws it, so turn that on as well, on the Plugins page. It runs on Linux x86-64 only. Without the plugin the theme is plain cream.

Other `.theme.css` files and ZIP themes can be imported from a link or a file. [docs/element-rules.md](../docs/element-rules.md) explains how to write your own.

"Auto-update themes" is off by default. With it on, each start downloads the `.theme.css` themes you imported from an https link again and replaces those that have a newer version. They come from the theme's own site, without DoroCord's signature. ZIP themes, themes you edited and the ones that come with DoroCord are left alone.

## Plugins

<div align="center">

<img src="assets/plugins.webp" width="700" alt="The Plugins page with its search field, 89 plugins and a switch on each">

</div>

The Plugins page lists every plugin of the latest release that runs on your system: 107 on Linux x86-64, 111 on Windows x86-64 and 97 or 98 elsewhere, as of 0.8.0. The ones you don't have are off. Turning one on installs it, after a signature check, and most have settings of their own.

DoroCord's releases leave out four of Sunbird's plugins: `global-badges`, which contacts badges.equicord.org when it starts, `no-haptics`, which is for phones only, and `mention-avatars` and `show-all-message-buttons`, which need native libraries that DoroCord does not build. `platform-indicators` is there without its badges on profiles: they need a hook that could let an embed learn your IP address.

## Installation

Releases cover x86-64 and arm64 on Linux, Windows and macOS.

### Linux

```sh
curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/install-discord.sh | sh
```

The script lists Discord Phoenix builds, starting with the one DoroCord is tested with, and checks the SHA-256 of the one you pick. When DoroCord does not support that build, it asks whether to install the tested one instead. Unpacking Discord needs `brotli` or `node`.

Discord goes into `~/.local/opt/discord-phoenix` and the launcher into `~/.local/share/dorocord`. The app menu gets DoroCord, the one to open, and DoroCord (access gate only), which starts Discord without plugins or themes in case DoroCord crashes on a new Discord build. `~/.local/bin/dorocord` links to the launcher when nothing else has that name. Run the command again to switch builds.

To uninstall, end the command with `sh -s -- --uninstall` instead of `sh`. It removes the Discord folder, removes the launcher if it starts that Discord, and keeps your Discord login. The settings and [what plugins saved](#privacy) stay as well.

### Windows

Download and run [`dorocord-windows-x86_64.exe`](https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-windows-x86_64.exe), or [`dorocord-windows-aarch64.exe`](https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-windows-aarch64.exe) on an Arm PC. It has no Windows code signature, so SmartScreen may stop it: press "More info", then "Run anyway".

It copies itself to `%LOCALAPPDATA%\DoroCord\dorocord.exe`, adds Start Menu and Desktop shortcuts and starts the Discord Phoenix it finds under `%LOCALAPPDATA%`. It asks which one when it finds several. Shortcuts and taskbar pins that already start this Discord open DoroCord from then on, until you uninstall it. DoroCord (access gate only) in the Start Menu starts Discord without plugins or themes, in case DoroCord crashes on a new Discord build.

<details>
<summary>When it finds no Discord Phoenix, or one it does not support</summary>

<br>

With no Discord Phoenix, it offers to install one into `%LOCALAPPDATA%\DiscordPhoenix\app`: the build the release's signed `discord.json` pins, or the newest one on a Discord channel, downloaded from Discord's servers and checked by SHA-256. When it finds a build the release does not support, it offers to install the pinned one there, or to go on with the build you have.

`dorocord.exe --install-discord` lists the same builds, closes the Discord in that folder and replaces it, keeping its data.

</details>

To uninstall, quit Discord, press Win+R and run `"%LOCALAPPDATA%\DoroCord\dorocord.exe" --uninstall`. It removes DoroCord and its shortcuts and keeps Discord Phoenix. Then delete the `%LOCALAPPDATA%\DoroCord` folder, which still holds the launcher. The settings and [what plugins saved](#privacy) stay with Discord's data.

### macOS

DoroCord does not download Discord Phoenix on macOS, so it has to be on your Mac already. With macOS 13 or later, run:

```sh
curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-macos.sh | sh
```

It puts a DoroCord app in `/Applications`, or in `~/Applications` when you can't write there. The app starts a copy of Discord with DoroCord in it, since macOS lets nothing be added to an app Discord signed. Discord's own app stays as it is. The copy is not signed by Discord, so it may ask for your keychain password and for you to sign in once.

To uninstall, end the command with `sh -s -- --uninstall` instead of `sh`. The settings and [what plugins saved](#privacy) stay with Discord's data.

### If you have Sunbird

Keep only one of DoroCord and Sunbird on a machine. Settings, plugins and themes live in a `sunbird` folder inside Discord Phoenix's data directory, the same one for both, and both rewrite Discord's own app menu entry on Linux.

## Your own pictures

### The stickers folder

Your own pictures, animations and pointers go in a folder named `stickers`, which you create next to DoroCord's `plugins` folder. The folder button on the Plugins page (Open Plugins Folder) opens `plugins`, so go up one level from there. On Linux the result is usually `~/.local/share/discord-phoenix/sunbird/stickers`.

### Mouse pointer

Turn on "Doro mouse pointer" on the DoroCord page of the settings and restart Discord to get Doro's animated pointers over its window, on Windows, Linux and macOS. On Wayland, the desktop has to support the cursor-shape protocol, as Hyprland and KDE Plasma 6 do.

For your own, put a Windows cursor pack's `.ani` or `.cur` files in `stickers/cursor/` and restart. They come before Doro's, and a pointer without a file stays your system's.

<details>
<summary>How to name the files</summary>

<br>

Each file name has to end in its number in Windows' list:

| Number | Pointer | Number | Pointer |
|---|---|---|---|
| 1 | normal | 9 | vertical resize |
| 2 | help | 10 | horizontal resize |
| 3 | working in the background | 11 and 12 | diagonal resize |
| 4 | busy | 13 | move |
| 5 | precision | 14 | alternate |
| 6 | text | 15 | link |
| 7 | handwriting | | |
| 8 | unavailable | | |

</details>

### App icon

Pick a PNG under App Icon in the settings, on the DoroCord page, to change the icon in the app menu and the taskbar, or in the Dock, Finder and Launchpad on macOS.

On Linux, the menu, the taskbar, notifications and the tray show DoroCord's icon, and a PNG at `stickers/icon.png` replaces it in all four. The tray reads it when Discord starts. The others follow once the launcher is written again, for example with:

```sh
curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-linux.sh | sh -s -- --launcher-only
```

If you have both, the App Icon image wins everywhere except in the tray.

On Windows the launcher and its shortcuts have DoroCord's icon, and the tray still shows Sunbird's sun.

## Updates

DoroCord looks at this repository's latest release when Discord starts and tells you when there is a new one ("Check for updates on launch", on by default). Nothing installs until you press Apply Updates, for DoroCord and its plugins alike.

When your Discord is older than the build the new version recommends and DoroCord can update it, Apply Updates first downloads that build, a few hundred MB, from Discord's servers and checks its SHA-256 against the signed `discord.json`. It cannot replace a Discord that came as an AppImage or from a package manager. Update that one yourself first, to a build the Updater page lists as tested.

The Windows launcher downloads `phoenix.dll` when it is missing, when the update channel changed, or after it installed or picked another Discord for you, and checks it against the signed `SHA256SUMS` before using it. It never replaces itself.

## Privacy

DoroCord has no account and no server of its own. It keeps its settings, plugins and themes in the `sunbird` folder inside Discord Phoenix's data directory. Discord stores your login itself. On Linux, the launcher copies that login once inside your keyring, for the Discord builds that look for it under a new name.

DoroCord contacts:

- GitHub, for this repository's latest release: when Discord starts, when you open the Plugins or Plugin Catalog page, when you check for updates, and when you install or update something. With "Check for updates on launch" off, a start still reads the signed `discord.json` to tell you when your Discord is not a tested build.
- Discord's servers, to list Discord builds and to download the one you agreed to install.
- the sites of the themes, icon packs and plugins you import from a link, when you import them. Themes are fetched again at each start if "Auto-update themes" is on.
- the plugin repositories you add, when you open Plugin Catalog, install from them or check for updates. DoroCord's signature does not cover their plugins.

Some plugins contact other sites once you turn them on. `translate` sends the text it translates to Google or Kagi, and `dearrow` sends the IDs of YouTube videos to ajay.app. `fix-embeds`, with "Fix links you receive" on, loads links others post through mirror sites such as fixupx.com, which then see your IP address. `spotify-controls` asks api.spotify.com what you are playing, every 15 seconds during a song and every 30 seconds otherwise, and once more after each press or `/track`, `/album` or `/artist`, with the Spotify token Discord holds for your linked account. It keeps that token in memory only. Discord loads the cover pictures from Spotify's image server, i.scdn.co. `petpet` downloads the picture a link you give it points to, so that site sees your IP address. `decor` sends the Discord IDs of the people in the channels, member lists, profiles and search results you open, and your own, to decor.fieryflames.dev, and loads their avatar decorations from ugc.decor.fieryflames.dev. Both see your IP address.

`gif-provider-switcher` contacts Tenor or Giphy, whichever you pick, when you open the GIF picker and while you type in it. They get your IP address, Discord's language and what you type, and host the GIFs you see. Discord gets the searches too, as it does without the plugin. Tenor is the default, and picking Klipy leaves Discord's own results in place.

`reviewdb` asks manti.vendicated.dev for the reviews of the people whose reviews you open, by their Discord ID. Pictures in reviews load without a click from the sites that host them, which then see your IP address. If you log in to ReviewDB with your Discord account, that site knows who you are, gets the reviews, votes, reports and blocks you make, and is asked for new reviews each time Discord starts. "New review notices" in the plugin's settings turns that last request off. Press Log out before you remove the plugin, since the login otherwise stays on this device. To end ReviewDB's access to your account, remove it under Authorized Apps in Discord's settings.

Some plugins keep messages or names on this device:

- `message-logger` keeps deleted messages and earlier versions of edited ones, other people's included. "Keep history across restarts" is off by default, and the plugin then forgets them when Discord closes. The deleted messages stay in Discord's own cache all the same, also after a restart, unless you turn the plugin off before you close Discord. With the setting on, the plugin saves its history in a database for 30 days, counted only while it is on. You can change that number, and 0 means no limit. Turning the setting off or pressing "Clear saved history" erases it.
- `keyword-notify` keeps the last 50 matches with the start of each message, until you press "Matches" in its settings.
- `relationship-notifier` keeps the names of your friends, servers and group chats while "While Discord was closed" is on, as it is by default, and its last 50 alerts.

Removing a plugin or uninstalling DoroCord deletes none of this. The files are in the `sunbird` folder: `storage/<plugin>.json` for each plugin, and `databases` for message-logger's history. Delete them while Discord is closed.

The Linux and macOS launchers make no network request when they start Discord. No file in a release names a Sunbird server: the release build fails when one does (`colony/guard.sh`).

## Code signing policy

Each release has a `SHA256SUMS` file signed with Ed25519. DoroCord checks `version.json`, `discord.json`, the plugin index, `plugins.zip` and the loader against it. The library of the `shader-background` plugin is checked against a SHA-256 written in `plugins.zip`. DoroCord refuses a file that is missing from the list or does not match it, and a list that none of the keys in `crates/colony/src/lib.rs` signed.

Nothing checks a signature on the install scripts, on the Windows launcher you download, or on the loader the Linux and macOS installers fetch during the first install. They come from GitHub over the same TLS connection as anything they could check, so as with any `curl | sh`, their trust rests on GitHub's HTTPS.

Releases are signed with the active key. The standby key is kept offline and only signs after a rotation. Both public keys are in `crates/colony/src/lib.rs`, active first. This is the active key's fingerprint, the SHA-256 of the public key in DER form:

```
fcf3115e1b36e77d5e7dc895e3ca0f82cc500b21dd26b4520722fce47d8eb4c2
```

<details>
<summary>Check a release yourself</summary>

<br>

Take the key from the source at the release's tag, not from the release, so a modified release cannot bring its own key. In bash, with OpenSSL 3.0 or newer, GNU coreutils and the GitHub CLI:

```sh
tag=dorocord-v0.6.0
git clone --depth 1 --branch "$tag" https://github.com/Project-Colony/DoroCord
gh release download "$tag" -R Project-Colony/DoroCord -D rel
cd rel
hex=$(sed -n 's/^ *"\([0-9a-f]\{64\}\)",$/\1/p' ../DoroCord/crates/colony/src/lib.rs | head -n1)
printf 302a300506032b6570032100%s "$hex" | tr a-f A-F | basenc --base16 -d >../key.der
sha256sum ../key.der
openssl pkey -pubin -inform DER -in ../key.der -out ../key.pem
openssl pkeyutl -verify -pubin -inkey ../key.pem -rawin -in SHA256SUMS -sigfile SHA256SUMS.sig
sha256sum -c --strict --quiet SHA256SUMS
{ awk '{print $2}' SHA256SUMS; printf 'SHA256SUMS\nSHA256SUMS.sig\n'; } | sort | diff - <(ls | sort)
sh ../DoroCord/colony/guard.sh *
```

`sha256sum ../key.der` prints the fingerprint to compare with the one above, and `openssl pkeyutl` prints `Signature Verified Successfully`. The last three commands print nothing when the release passes: every file matches `SHA256SUMS`, the release holds no file the list leaves out, and no file, binaries included, contains a Sunbird host name.

</details>

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) explains how the code is built and how Sunbird's changes come in. The `README.md`, `CONTRIBUTING.md` and `AGENTS.md` at the repository root are Sunbird's, kept unchanged so upstream merges stay small. What they say about plugins, settings and the code applies to DoroCord. Their install, update, review and support instructions do not. `nix/` and `flake.nix` are Sunbird's build tooling as well: DoroCord's releases are built by `.github/workflows/release.yml` without Nix, and hold no Android or iOS builds.

## License and credits

DoroCord and Sunbird are both under the European Union Public Licence 1.2, in [LICENSE](../LICENSE). The mod, its runtime and most of its plugins are the work of [Sunbird](https://github.com/sunbird-tools/sunbird)'s contributors. DoroCord started from Sunbird v0.8.1 and merges its later versions.

The background drawer in `crates/shader-background` comes from the `shader-background` plugin in [sunbird-tools/plugins](https://github.com/sunbird-tools/plugins) v0.3.0, written by acasamit and mantikafasi under the same licence.

Ten plugins come from commit [fe0ac3d](https://github.com/sunbird-tools/plugins/tree/fe0ac3d2c0fed1f9f34fbf10fce4aa06f2bf7417) of that repository, also under the same licence. The top of each plugin's `src/lib.rs` says what DoroCord changed:

| Plugin | Authors |
|---|---|
| `fakenitro` | mantikafasi |
| `gif-provider-switcher` | MLB-11, Lunascape, V |
| `keyword-notify` | faukah, amaanq |
| `message-logger` | amaanq |
| `permissions-viewer` | yuax |
| `platform-indicators` | yuax |
| `relationship-notifier` | acasamit |
| `reviewdb` | mantikafasi |
| `role-color-everywhere` | 403Denied, nrmu, KingFish, lewisakura, AutumnVN, Kyuuhachi, jamesbt365 (Vencord) |
| `server-details` | TheKingOppaiDragon, after DevilBro's ServerDetails for BetterDiscord |

The ideas for `better-gif-picker`, `better-upload-button`, `clone-emojis`, `decor`, `loading-quotes`, `petpet`, `quick-reply` and `spotify-controls`, for the embed volume in `spotify-tweaks` and for the settings fade in `no-animations` come from [Vencord](https://github.com/Vendicated/Vencord)'s plugins. They were written for DoroCord without Vencord's code. The decorations `decor` shows belong to [Decor](https://decor.fieryflames.dev/) and the people who made them.

The Colony themes put the palettes of [Colony](https://github.com/Project-Colony/colony), another Project Colony app, on Discord. They started as other people's colour themes:

<details>
<summary>The 24 palettes and their authors</summary>

<br>

| Palette | By |
|---|---|
| [Atom One](https://github.com/atom/one-dark-syntax) | GitHub |
| [Ayu](https://github.com/dempfi/ayu) | Ike Ku |
| [Catppuccin](https://github.com/catppuccin/catppuccin) | Catppuccin contributors |
| [Dracula](https://github.com/dracula/dracula-theme) | Zeno Rocha and the Dracula team |
| [Everblush](https://github.com/Everblush/everblush.vim) | mangeshrex |
| [Everforest](https://github.com/sainnhe/everforest) | Sainnhe Park |
| [Flexoki](https://github.com/kepano/flexoki) | Steph Ango |
| [Gruvbox](https://github.com/morhetz/gruvbox) | Pavel Pertsev |
| [Horizon](https://github.com/jolaleye/horizon-theme-vscode) | Jonathan Olaleye |
| [Iceberg](https://github.com/cocopon/iceberg.vim) | cocopon |
| [Kanagawa](https://github.com/rebelot/kanagawa.nvim) | Tommaso Laurenzi |
| Material | Mattia Astorino |
| [Melange](https://github.com/savq/melange-nvim) | Sergio Alejandro Vargas |
| [Modus](https://github.com/protesilaos/modus-themes) | Protesilaos Stavrou |
| [Monokai](https://monokai.pro) | Wimer Hazenberg |
| [Night Owl](https://github.com/sdras/night-owl-vscode-theme) | Sarah Drasner |
| [Nightfox](https://github.com/EdenEast/nightfox.nvim) | James Simpson |
| [Nord](https://github.com/nordtheme/nord) | Sven Greb |
| [Oxocarbon](https://github.com/nyoom-engineering/oxocarbon.nvim) | Nyoom Engineering |
| [Rosé Pine](https://github.com/rose-pine/rose-pine-theme) | Rosé Pine contributors |
| [Solarized](https://github.com/altercation/solarized) | Ethan Schoonover |
| [Sonokai](https://github.com/sainnhe/sonokai) | Sainnhe Park |
| [Synthwave '84](https://github.com/robb0wen/synthwave-vscode) | Robb Owen |
| [Tokyo Night](https://github.com/folke/tokyonight.nvim) | enkia and Folke Lemaitre |

</details>

The wallpaper, the animations and the pointers of Doro in `colony/stickers` are fan art and are not under the EUPL. The pointers are the pack "NIKKE Doro" from VSThemes. If one of them is yours and you want a credit or its removal, open an issue.

Doro, GODDESS OF VICTORY: NIKKE and Stellar Blade belong to SHIFT UP. DoroCord is a fan project, unaffiliated with SHIFT UP, Discord or Sunbird.
