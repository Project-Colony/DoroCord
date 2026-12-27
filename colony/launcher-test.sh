#!/bin/sh
# Installs the Linux launcher into a temporary home with the network and desktop tools replaced by a logger, then starts it: a start must make no request.
set -eu
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
mkdir "$t/bin"; cp /usr/bin/true "$t/Discord.AppImage"
# Each stub logs its call and fails, so nothing reaches the network, the desktop or the keyring.
for tool in curl wget notify-send xdg-open secret-tool; do
   printf '#!/bin/sh\necho "%s $*" >>"%s/calls.log"\nexit 1\n' "$tool" "$t" >"$t/bin/$tool"; chmod +x "$t/bin/$tool"
done
# The caller's launcher variables would point the launcher at a real home or turn the fetch gate off.
run() {
   env -u LIBDISCORD_DATA_DIR -u DISCORD_USER_DATA_DIR -u SUNBIRD -u SUNBIRD_CHANNEL -u SUNBIRD_INSTALLING \
      PATH="$t/bin:$PATH" HOME="$t" XDG_DATA_HOME="$t/data" XDG_CONFIG_HOME="$t/config" XDG_CACHE_HOME="$t/cache" \
      XDG_STATE_HOME="$t/state" XDG_RUNTIME_DIR="$t/run" DBUS_SESSION_BUS_ADDRESS="unix:path=$t/no-bus" \
      "$@" >/dev/null 2>&1 || true
}
run SUNBIRD_SITE=http://127.0.0.1:9 sh scripts/dorocord-linux.sh "$t/Discord.AppImage"
grep -q '^curl .*version\.json' "$t/calls.log" || { echo 'the installer made no download attempt' >&2; exit 1; }
: >"$t/calls.log"; : >"$t/data/dorocord/libphoenix.so"; echo 0 >"$t/data/dorocord/version"
run sh "$t/data/dorocord/dorocord"
! grep -qE '^(curl|wget) ' "$t/calls.log" || { echo 'the launcher made requests at start:' >&2; cat "$t/calls.log" >&2; exit 1; }
# A Discord that runs without the loader is quit at the start. What it opened, an editor say, has its APPIMAGE too and stays.
mkdir "$t/mount"; cp "$(command -v sleep)" "$t/mount/discord"
opened() { (APPIMAGE="$t/Discord.AppImage" APPDIR="$t/mount" "$@" >/dev/null 2>&1 & echo $!); }
discord=$(opened "$t/mount/discord" 30); editor=$(opened sleep 30)
run sh "$t/data/dorocord/dorocord"
! kill -0 "$discord" 2>/dev/null || { kill "$discord" "$editor"; echo 'a Discord without the loader kept running' >&2; exit 1; }
kill "$editor" 2>/dev/null || { echo 'the launcher quit a program Discord had opened' >&2; exit 1; }
