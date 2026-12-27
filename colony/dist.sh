#!/bin/sh
# Builds a release's files in $1 from web/ after bundle-plugins.ts, plus the extra files given after it
# (the Windows launchers). Explicit list: web/plugins also holds Android Frida gadgets, which never ship.
set -eu
out=$1; shift
# global-badges calls badges.equicord.org at start; no-haptics is mobile-only.
exclude='["global-badges","no-haptics"]'
fail() { echo "dist: $1" >&2; exit 1; }
mkdir -p "$out"
jq --argjson ex "$exclude" 'map(select(.name as $n | $ex | index($n) | not))' web/plugins/index.json >"$out/index.json"
jq --argjson ex "$exclude" '.plugins |= with_entries(select(.key as $k | $ex | index($k) | not))
   | .wasm_plugins |= with_entries(select(.key as $k | $ex | index($k) | not))
   | .plugin_versions |= (. // {} | with_entries(select(.key as $k | $ex | index($k) | not)))
   | .plugin_min_discord |= (. // {} | with_entries(select(.key as $k | $ex | index($k) | not)))' web/version.json >"$out/version.json"
jq 'del(.android)' web/discord.json >"$out/discord.json"
# A GitHub release has no folders, so the plugins go in one zip. Stored, not compressed, so that guard.sh can read them in it.
pack=$(mktemp -d); trap 'rm -rf "$pack"' EXIT
mkdir "$pack/plugins"
jq -r '.[] | "\(.name).\(.format // "js")"' "$out/index.json" | while IFS= read -r f; do cp "web/plugins/$f" "$pack/plugins/"; done
zip=$(cd "$out" && pwd)/plugins.zip
(cd "$pack" && zip -q -0 -X -r "$zip" plugins)
cp web/plugins/libphoenix-linux-*.so web/plugins/shader-background-linux-x86_64.so "$out/"
for file in web/plugins/phoenix-windows-*.dll web/plugins/libphoenix-macos-*.dylib; do [ ! -e "$file" ] || cp "$file" "$out/"; done
cp scripts/dorocord-linux.sh scripts/dorocord-macos.sh scripts/install-discord.sh crates/ui-desktop/src/dorocord.png "$@" "$out/"
jq -e '.launcher_crcs == {} and .discord_loaders == {}' "$out/version.json" >/dev/null || fail 'version.json lists launchers or old loaders'
loader=$(jq -r .loader "$out/version.json")
for f in "$out"/libphoenix-*.so "$out"/libphoenix-*.dylib "$out"/phoenix-*.dll; do
   [ ! -e "$f" ] || grep -qaF "phoenix-version:$loader;" "$f" || fail "$f is not loader $loader"
done
sum=$(sha256sum "$out/shader-background-linux-x86_64.so")
grep -qF "${sum%% *}" "$pack/plugins/shader-background.js" || fail 'shader-background.js does not pin shader-background-linux-x86_64.so'
