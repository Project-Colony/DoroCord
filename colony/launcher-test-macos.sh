#!/bin/sh
# Installs DoroCord on a Mac from a local server, next to a made-up Discord and loader, then starts it: the loader has to
# load, and a start must make no request. It replaces /Applications/DoroCord.app, so it runs on CI only.
set -eu
[ -n "${CI:-}" ] || { echo 'this replaces /Applications/DoroCord.app, set CI=1 to run it anyway' >&2; exit 1; }
t=$(cd "$(mktemp -d)" && pwd -P); server=
trap '[ -z "$server" ] || kill "$server"; rm -rf "$t"' EXIT
export HOME="$t/home"
fail() { echo "$1" >&2; cat "$t/site.log" >&2 2>/dev/null || true; exit 1; }
arch=$(uname -m)
loader=libphoenix-macos-$arch.dylib
home="$HOME/Library/Application Support/DoroCord"
mkdir -p "$HOME" "$t/site" "$t/Discord.app/Contents/MacOS"

# A loader that only says it was loaded, and an app that stays open for it.
printf '#include <stdio.h>\n__attribute__((constructor)) static void init(void) { FILE *f = fopen("%s/loaded", "w"); if (f) fclose(f); }\n' "$t" >"$t/loader.c"
cc -dynamiclib -o "$t/site/$loader" "$t/loader.c"
printf '#include <unistd.h>\nint main(void) { sleep(20); return 0; }\n' >"$t/app.c"
cc -o "$t/Discord.app/Contents/MacOS/Discord" "$t/app.c"
cat >"$t/Discord.app/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Discord</string>
<key>CFBundleIdentifier</key><string>com.hnc.DiscordDevelopment</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>2.0</string>
<key>CFBundleVersion</key><string>101652</string>
</dict></plist>
EOF
codesign --force --sign - "$t/Discord.app"
cp crates/ui-desktop/src/dorocord.png "$t/site/"
crc=$(gzip -c <"$t/site/$loader" | tail -c8 | od -An -N4 -tu4 | tr -d ' \n')
printf '{\n  "loader": "1",\n  "loader_crcs": {\n    "%s": %s\n  }\n}\n' "$loader" "$crc" >"$t/site/version.json"
port=8917
python3 -m http.server --bind 127.0.0.1 --directory "$t/site" $port 2>"$t/site.log" & server=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do curl -fs -o /dev/null "http://127.0.0.1:$port/version.json" && break; sleep 1; done

SUNBIRD_SITE=http://127.0.0.1:$port sh scripts/dorocord-macos.sh "$t/Discord.app"
app=/Applications/DoroCord.app
cmp "$t/site/$loader" "$home/libphoenix.dylib" || fail 'the installer saved no loader'
[ -s "$app/Contents/Resources/DoroCord.icns" ] || fail 'the installer drew no icon'
codesign --verify "$app" || fail 'the launcher is not signed'
grep -q 'GET /version.json' "$t/site.log" || fail 'the installer asked for no version'

: >"$t/site.log"
"$app/Contents/MacOS/dorocord"
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do [ -e "$t/loaded" ] && break; sleep 1; done
[ -e "$t/loaded" ] || fail 'Discord started without the loader'
[ ! -s "$t/site.log" ] || fail 'the launcher made requests at start:'
[ "$(plutil -extract CFBundleName raw "$home/DoroCord.app/Contents/Info.plist")" = DoroCord ] || fail 'the copy is not named DoroCord'
pkill -f "$home/DoroCord.app/Contents/MacOS/Discord" || true

sh scripts/dorocord-macos.sh --uninstall
[ ! -e "$app" ] && [ ! -e "$home" ] || fail 'the uninstall left files behind'
echo 'macOS launcher ok'
