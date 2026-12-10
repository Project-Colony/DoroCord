#!/bin/sh
# Installs the Linux launcher into a temporary home with curl replaced by a logger, then starts it: a start must make no request.
set -eu
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
mkdir "$t/bin"; cp /usr/bin/true "$t/Discord.AppImage"
printf '#!/bin/sh\necho "curl $*" >>"%s/curl.log"\nexit 1\n' "$t" >"$t/bin/curl"; chmod +x "$t/bin/curl"
# The caller's launcher variables would point the launcher at a real home or turn the fetch gate off.
run() { env -u LIBDISCORD_DATA_DIR -u SUNBIRD_CHANNEL -u SUNBIRD_INSTALLING PATH="$t/bin:$PATH" HOME="$t" XDG_DATA_HOME="$t/data" XDG_CONFIG_HOME="$t/config" "$@" >/dev/null 2>&1 || true; }
run SUNBIRD_SITE=http://127.0.0.1:9 sh scripts/dorocord-linux.sh "$t/Discord.AppImage"
grep -q version.json "$t/curl.log" || { echo 'the installer made no download attempt' >&2; exit 1; }
: >"$t/curl.log"; : >"$t/data/dorocord/libphoenix.so"; echo 0 >"$t/data/dorocord/version"
run sh "$t/data/dorocord/dorocord"
[ ! -s "$t/curl.log" ] || { echo 'the launcher made requests at start:' >&2; cat "$t/curl.log" >&2; exit 1; }
