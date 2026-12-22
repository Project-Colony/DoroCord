# Contributing to DoroCord

Send changes as pull requests against `main`. The `CONTRIBUTING.md` at the repository root is Sunbird's and describes its Gerrit review, which this repository does not use. `AGENTS.md` at the root maps the crates and the build and debug loops.

## Commit and pull request titles

release-please writes the changelog and picks the next version from the commit titles on `main`, so titles follow [Conventional Commits](https://www.conventionalcommits.org/). `fix: ...` bumps the patch version and `feat: ...` the minor version. Below 1.0, a breaking change (`feat!: ...`) bumps the minor version too. A squash merge takes the pull request's title as the commit title, so give the pull request a conventional title as well. In the body, say in plain English what changed and why.

## Checks

CI (`.github/workflows/ci.yml`) runs these. Run them before opening a pull request:

```sh
sh colony/guard.sh --tree
sh colony/launcher-test.sh
cargo test --locked -p colony -p phoenix-runtime -p phoenix-runtime-desktop -p shader-background -p phoenix-themes
cargo build --locked --profile dev-fast -p phoenix-loader -p shader-background
sh colony/guard.sh target/dev-fast/libphoenix.so target/dev-fast/libshader_background.so
```

`colony/guard.sh --tree` fails when `Cargo.toml`, `Cargo.lock`, a crate's `Cargo.toml` or a workflow names a Sunbird host, when the `site=` default of either install script no longer matches the repository in `crates/colony/src/lib.rs`, or when a change undoes one of the fork's network rules, such as the launcher's fetch gate, `verified()` in `crates/runtime/src/update.rs` or the deletion of upstream's `check.yml`, `discord.yml` and `deploy-site.yml` workflows. Its message names the rule that failed. `colony/launcher-test.sh` installs the launcher into a temporary home with `curl` replaced by a logger, and fails if starting the launcher makes a request.

On Windows, turn on Developer Mode and run `git config --system core.symlinks true` before building. The sunhook dependency reaches its C sources through a git symlink, and without it `phoenix-loader` fails in sunhook's `build.rs`.

## Trying shader-background before a release

Released builds of the `shader-background` plugin load `libshader_background.so` from the GitHub release, pinned by SHA-256. The runtime downloads nothing when `<home>/native/<sha256>.so` already holds a file with that hash, so a local build can take the place of the release copy. On Linux, `<home>` is `~/.local/share/discord-phoenix/sunbird`. The plugin and the release build cover Linux x86_64 only. The crate itself builds everywhere: Linux arm64 gets the full drawer, and other systems get a stub that refuses to start.

1. Build the library and keep its hash:

   ```sh
   cargo build --locked --release -p shader-background
   sha=$(sha256sum target/release/libshader_background.so | cut -d' ' -f1)
   ```

2. Copy it where the runtime keeps saved libraries:

   ```sh
   install -Dm644 target/release/libshader_background.so ~/.local/share/discord-phoenix/sunbird/native/"$sha".so
   ```

3. Bundle the plugin with that hash. The URL has to be https, but the runtime never fetches it while the saved copy matches, so a made-up release name works. Set `ESBUILD` if esbuild is not on `PATH`.

   ```sh
   SHADER_BACKGROUND_NATIVE_LINUX_X86_64_URL=https://github.com/Project-Colony/DoroCord/releases/download/local/shader-background-linux-x86_64.so \
   SHADER_BACKGROUND_NATIVE_LINUX_X86_64_SHA256="$sha" \
     node web/tools/bundle-plugins.ts --out /tmp/shader-dev shader-background
   ```

4. Install `/tmp/shader-dev/shader-background.js` with the + File button in Settings > Plugins, or copy it into `<home>/plugins/` and restart DoroCord. + File starts the plugin right away and does not save a bundle that throws while starting.

5. Allow the plugin's native code when DoroCord asks, then restart when it asks again. The library adds a Vulkan layer before Discord's own code runs, so it draws from the next start on.

6. Put a picture at `<home>/stickers/background.webp`, copy `colony/themes/doro-wallpaper.theme.css` into `<home>/themes/`, and pick Doro · Wallpaper in the Themes tab. The library reads the format from the file's contents, so any PNG, JPEG, WebP or GIF (first frame only) works under that name, up to 32 MB, 8192 px a side and 40 million pixels. Without one the theme draws cream paper with pink dots.

Every new build of the library has a new hash, so DoroCord asks about its native code again. Once a release ships the plugin, the Updater may offer the released copy in place of the local one.

## Merging an upstream tag

Sunbird's tags are merged one at a time, each through its own pull request. The commands below use `v0.9.0` as the example. Once per clone:

```sh
git remote add upstream https://github.com/sunbird-tools/sunbird.git
git remote set-url --push upstream DISABLED
git config remote.upstream.tagOpt --no-tags
```

Fetch the tag, then read what it changes in the places that decide what DoroCord downloads:

```sh
git fetch upstream refs/tags/v0.9.0
base=$(git merge-base main FETCH_HEAD)
git diff "$base" FETCH_HEAD -- Cargo.lock | grep -A2 sunhook
git diff "$base" FETCH_HEAD -- crates scripts web/tools .github \
  | grep -nE '^\+.*(fetch::get|get_with|http::(text|download)|curl |wget |assets\(\)|auto_update|sunbird\.tools|sunbird-tools|cron:)'
```

If the first diff shows a new sunhook revision, push it to the [Project-Colony/sunhook](https://github.com/Project-Colony/sunhook) mirror before the merge:

```sh
git clone --mirror https://github.com/sunbird-tools/sunhook.git sunhook.git
git -C sunhook.git push --mirror https://github.com/Project-Colony/sunhook.git
```

The second diff lists new downloads, auto-update code, Sunbird hosts and scheduled workflows. Read each hit before merging.

```sh
git switch -c upstream-v0.9.0 main
git merge --no-ff FETCH_HEAD -m "feat: merge upstream v0.9.0"
```

Resolve conflicts this way:

- `Cargo.toml`: keep the Project-Colony sunhook URL and take upstream's `rev`.
- `Cargo.lock`: `git checkout --theirs Cargo.lock && cargo metadata --format-version 1 >/dev/null && git add Cargo.lock`. `cargo metadata` adds the `colony` crate's dependencies back and points sunhook at the mirror.
- A workflow that upstream changed and DoroCord deleted: `git rm .github/workflows/<file>`. Read any new upstream workflow as well. The guard only looks for Sunbird host names in it.
- `crates/runtime/src/update.rs`, `scripts/dorocord-linux.sh` (upstream's `scripts/sunbird-linux.sh`), `scripts/install-discord.sh` and `crates/inject/src/main.rs`: keep the fork's hunks (the release URL, `verified()`, the launcher's fetch gate, the removed self-update code) and take upstream's side everywhere else.
- `crates/runtime-desktop/src/lib.rs`: the start calls `update::check_and_notify()`. Upstream's `check_and_apply_plugins()` installs plugin updates without asking, and the guard fails when it comes back.
- A user agent or link in a plugin that names a Sunbird host, such as fix-embeds' `AGENT`: use this repository's address, since `colony/guard.sh` checks the built plugins too.

Upstream commit 08e9084 adds `State::Available(distro) if crate::config::load().auto_update =>` to `crates/runtime-desktop/src/discord_update.rs`. That arm downloads the Discord package, about 346 MB, at start without asking. Later upstream commits do the same for prerelease's pin in `channel_gate.rs` and mark the loader `sunbird-fetches-discord;` so the launchers hold it back until that download ends. Delete these in the merge that brings them in: the guard fails when either file reads `auto_update`.

When upstream adds a download to `update.rs`, the guard's `fetch::get` count fails. Send the download through `verified()`, then update the count in `colony/guard.sh`.

Check the result and open the pull request:

```sh
sh colony/guard.sh --tree && sh colony/launcher-test.sh
cargo test --locked -p colony -p phoenix-runtime -p phoenix-runtime-desktop
gh pr create --title "feat: merge upstream v0.9.0"
```

Merge it with "Create a merge commit". A squash or rebase merge leaves upstream's original commits out of `main`'s history, and the next `git merge-base` returns the wrong base. Upstream's commit titles (`area: text`) are not conventional, so release-please skips them, and the `feat:` merge title makes the minor bump.

Push branches only, never `--tags`. Upstream's `v*` tags do not belong in this repository, whose release tags are `dorocord-v*`.
