# DoroCord

DoroCord is a fork of [Sunbird](https://github.com/sunbird-tools/sunbird), a client mod for Discord Phoenix, Discord's native Rust client. This repository builds and publishes its own releases, for Linux, Windows and macOS on x86-64 and arm64.

The mod itself is Sunbird's. The fork changes where it downloads from and what it checks:

- Release files come from this repository's GitHub releases. Shipped code names no Sunbird server, and CI fails when a built release file, or a source file that releases depend on, names one (`colony/guard.sh`).
- Each release has a `SHA256SUMS` file signed with Ed25519. The client checks every file it takes from a release (`version.json`, `discord.json`, the plugin index, loaders and `plugins.zip`, which holds every plugin). It refuses a file that is missing from the list or does not match it, and a list that no key in `crates/colony/src/lib.rs` signed.
- The Linux and macOS launchers make no network request when they start Discord.
- DoroCord itself checks this repository's latest release when Discord starts ("Check for updates on launch", on by default) and tells you when one is out. A new loader installs only when you click Apply Updates, after its signature is checked. When that loader needs the Discord build the release pins and DoroCord can update the installed Discord, Apply Updates first downloads that build, a few hundred MB, from Discord's servers and checks its SHA-256 against the signed `discord.json`. It cannot replace a Discord that came as an AppImage or from a package manager: update that one yourself first, to a build the Updater tab lists as tested. Newer plugins wait for a click too. With the setting off, a start still reads the release's signed `discord.json` to tell you when your Discord is not a tested build.
- "Auto-update themes" in the Themes tab is off by default. With it on, each start downloads the themes you imported from an https link again and replaces those that have a newer version. They come from the theme's own site, without DoroCord's signature.
- The Windows launcher downloads `phoenix.dll` when it is missing, when the update channel changed, or after it installed or picked another Discord for you, and checks it against the signed `SHA256SUMS` before using it. It never replaces itself.
- The Plugins tab lists every plugin of the release that runs on your system, with the ones you don't have turned off. Turning one on installs it. The tab reads that list from the release when you open it. Sunbird shows only installed plugins there.
- The plugin catalog leaves out `global-badges`, which contacts badges.equicord.org when it starts, and `no-haptics`, which is for mobile only.
- Releases hold no Android or iOS builds, and `install-discord.sh` runs on Linux only.

## Install

```sh
curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/install-discord.sh | sh
```

The script lists Discord Phoenix builds, with the build the release pins first, and checks the SHA-256 of the one you pick. When the release does not support that build, it asks whether to install the pinned one instead. It installs Discord into `~/.local/opt/discord-phoenix` and the launcher into `~/.local/share/dorocord`, then adds DoroCord and DoroCord (access gate only) to the app menu and links `~/.local/bin/dorocord` to the launcher when nothing else has that name. Unpacking Discord's package needs `brotli` or `node`. Run the command again to switch builds.

To uninstall, end the command with `sh -s -- --uninstall` instead of `sh`. It removes the Discord folder, removes the launcher if it starts that Discord, and keeps your Discord login.

On Windows, run `dorocord-windows-x86_64.exe` or `dorocord-windows-aarch64.exe` from the [latest release](https://github.com/Project-Colony/DoroCord/releases/latest). It copies itself to `%LOCALAPPDATA%\DoroCord\dorocord.exe` with Start Menu and Desktop shortcuts. It then starts the Discord Phoenix install it finds under `%LOCALAPPDATA%`, and asks which one when it finds several. When it finds none, it offers to install Discord Phoenix into `%LOCALAPPDATA%\DiscordPhoenix\app`: the build the release's signed `discord.json` pins, or the newest one on a Discord channel, downloaded from Discord's servers and checked by SHA-256. When it finds a build the release does not support, it offers to install the pinned one there, or to go on with the build you have. `dorocord.exe --install-discord` lists the same builds, closes the Discord in that folder and replaces it, keeping its data. `dorocord.exe --uninstall` removes it.

On a Mac with macOS 13 or later, install Discord Phoenix first, then run:

```sh
curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-macos.sh | sh
```

It puts a DoroCord app in `/Applications`, or in `~/Applications` when you can't write there. The app starts a copy of Discord with DoroCord in it, since macOS lets nothing be added to an app Discord signed. Discord's own app stays as it is. The copy is not signed by Discord, so it may ask for your keychain password and for you to sign in once. To uninstall, end the command with `sh -s -- --uninstall` instead of `sh`. Nobody on the project has a Mac: GitHub's Macs build this version and test the installer, but no one has used it with a real account yet.

Settings, plugins and themes still live in a `sunbird` folder inside Discord Phoenix's data directory, the same one an upstream Sunbird install uses. Both also rewrite Discord's own app menu entry on Linux, so keep only one of the two on a machine.

Nothing checks a signature on the install scripts, on the Windows launcher you download, or on the loader the Linux and macOS installers fetch during the first install. They come from GitHub over the same TLS connection as anything they could check, so as with any `curl | sh`, their trust rests on GitHub's HTTPS. The client checks signatures on everything it downloads after the install, later loaders included.

Report problems in this repository's [issues](https://github.com/Project-Colony/DoroCord/issues).

## Release key

Releases are signed with the active key; the standby key is kept offline and only signs after a rotation. Both public keys are in `crates/colony/src/lib.rs`, active first.

Active key fingerprint (SHA-256 of the public key in DER form):

```
fcf3115e1b36e77d5e7dc895e3ca0f82cc500b21dd26b4520722fce47d8eb4c2
```

## Check a release

Take the key from the source at the release's tag, not from the release, so a modified release cannot bring its own key. In bash, with OpenSSL 3.0 or newer, GNU coreutils and the GitHub CLI:

```sh
tag=dorocord-v0.1.0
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

## Walking Doro

With the shader-background plugin on (Linux x86-64 only), the Doro button in the message box sends `walker.gif` walking along the bottom of the window, over Discord's UI. It comes in from the left edge and leaves past the right one at about 120 px a second, drawn at the GIF's own size in logical pixels. It is only pixels, so clicks go through to Discord.

The file is `stickers/walker.gif` in the `sunbird` folder, by default `~/.local/share/discord-phoenix/sunbird/stickers/walker.gif`, and each press reads it again. It has to be a GIF of at most 32 MB, 512 px a side and 64 frames. Clicking Doro while she walks, or pressing the button again, stops her to play `stickers/walker-react.gif` three times, under the same limits, before she walks on. The repository includes neither file. Until you add `walker.gif`, the button shows why Doro can't walk. After the plugin loads a new build of its library, Discord needs a restart before walks show.

DoroCord can use your own animated mouse pointer over its window, on Windows, Linux and macOS. Put a Windows cursor pack's `.ani` or `.cur` files in `stickers/cursor/` in the same folder and restart. Each file name has to end in its number in Windows' list: 1 normal, 2 help, 3 working in the background, 4 busy, 5 precision, 6 text, 7 handwriting, 8 unavailable, 9 vertical resize, 10 horizontal resize, 11 and 12 diagonal resize, 13 move, 14 alternate, 15 link. A pointer without a file stays your system's. A Wayland desktop has to support the cursor-shape protocol, as Hyprland and KDE Plasma 6 do. The repository includes no pointer.

On Linux, the menu entries, the taskbar, notifications and the tray use DoroCord's icon. A PNG of your own at `stickers/icon.png` in the same folder replaces it: the tray reads it when Discord starts, and the menu, taskbar and notifications once the launcher is rewritten, for example with `curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-linux.sh | sh -s -- --launcher-only`. An image picked under App Icon in the settings comes before both in the menu and the taskbar. On Windows the launcher and its shortcuts have DoroCord's icon, and the tray still shows Sunbird's sun.

## License and credit

DoroCord is based on Sunbird v0.8.1, and later upstream tags are merged as [CONTRIBUTING.md](CONTRIBUTING.md) describes. The client, its runtime and its plugins are the work of Sunbird's contributors. Both projects are under the European Union Public Licence 1.2, in [LICENSE](../LICENSE).

The background drawer in `crates/shader-background` comes from the `shader-background` plugin in [sunbird-tools/plugins](https://github.com/sunbird-tools/plugins) v0.3.0, written by acasamit and mantikafasi under the same licence.

The `README.md`, `CONTRIBUTING.md` and `AGENTS.md` at the repository root are Sunbird's, kept unchanged so upstream merges stay small. What they say about plugins, settings and the code applies to DoroCord. Their install, update, review and support instructions do not. `nix/` and `flake.nix` are Sunbird's build tooling as well: DoroCord's releases are built by `.github/workflows/release.yml` without Nix.
