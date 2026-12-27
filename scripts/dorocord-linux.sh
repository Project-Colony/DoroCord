#!/bin/sh
# Installs DoroCord for Desktop Phoenix on Linux: a launcher that preloads the
# loader into Discord, and a desktop entry for it. Discord's own files stay
# untouched apart from its desktop entry, so its updates never undo DoroCord.
#
#   curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-linux.sh | sh
#   curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-linux.sh | sh -s -- /path/to/Discord.AppImage
#   curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-linux.sh | sh -s -- --no-runtime
#   curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-linux.sh | sh -s -- --uninstall
#   curl -fsSL https://github.com/Project-Colony/DoroCord/releases/latest/download/dorocord-linux.sh | sh -s -- --channel prerelease
#
# --launcher-only rewrites the launcher and the desktop entries and keeps the
# loader it has. Nothing runs it automatically: rerun the installer to update.
#
# --channel stable|prerelease (or SUNBIRD_CHANNEL) picks where DoroCord updates
# from and saves it in launcher.conf, where DoroCord's settings switch it too.
# The launcher takes SUNBIRD_CHANNEL as well, so a prerelease that won't start
# goes back with `SUNBIRD_CHANNEL=stable ~/.local/share/dorocord/dorocord`.
#
# SUNBIRD_SITE points it at a local server for testing.
set -eu

site=${SUNBIRD_SITE:-https://github.com/Project-Colony/DoroCord/releases/latest/download}
data=${XDG_DATA_HOME:-$HOME/.local/share}
home=$data/dorocord
terminal_entry=$HOME/.local/bin/dorocord
# Discord rewrites this entry on every start while it has X-Discord-AppImage.
# Hidden: desktops match Discord's window and notifications to it by name, so
# they get DoroCord's name and icon while the menu lists DoroCord's own entry.
entry=$data/applications/com.discord.libdiscord.desktop
menu_entry=$data/applications/dorocord.desktop
gate_entry=$data/applications/dorocord-gate-only.desktop
icon=$data/icons/hicolor/scalable/apps/dorocord.svg
# A PNG of the user's own at stickers/icon.png in Discord's DoroCord folder
# takes the place of DoroCord's.
own_icon=$data/discord-phoenix/sunbird/stickers/icon.png
custom_png=$data/icons/hicolor/256x256/apps/dorocord.png

if [ "${1:-}" = --uninstall ]; then
   if [ -L "$terminal_entry" ] && [ "$(readlink "$terminal_entry")" = "$home/dorocord" ]; then
      rm -f "$terminal_entry"
   fi
   # The login entry DoroCord's settings add (`crates/ui-desktop/src/linux.rs`).
   rm -rf "$home" "$entry" "$menu_entry" "$gate_entry" "$icon" "$custom_png" "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/dorocord.desktop"
   echo "DoroCord is uninstalled. Discord itself was not changed."
   exit 0
fi

no_runtime=''
launcher_only=''
channel=${SUNBIRD_CHANNEL:-}
while :; do
   case ${1:-} in
      --no-runtime | --gate-only) no_runtime=1 ;;
      --launcher-only) launcher_only=1 ;;
      --channel=*) channel=${1#--channel=} ;;
      --channel)
         channel=${2:-}
         [ $# -ge 2 ] && shift
         ;;
      *) break ;;
   esac
   shift
done
case $channel in
   '' | stable | prerelease) ;;
   *)
      echo "There is no DoroCord channel named '$channel'. Use stable or prerelease." >&2
      exit 1
      ;;
esac
# A refresh keeps the menu entry starting without the runtime if it did.
if [ -n "$launcher_only" ] && grep -qs '^Exec=.* --no-runtime' "$entry" "$menu_entry"; then
   no_runtime=1
fi

# What the site serves is loaded into Discord, so only https, or plain http to
# this machine for testing.
case $site in
   https://*) proto='=https' ;;
   http://127.0.0.1 | http://127.0.0.1[:/]* | http://localhost | http://localhost[:/]*) proto='=http' ;;
   *)
      echo "SUNBIRD_SITE must be https:// or a localhost server, not $site" >&2
      exit 1
      ;;
esac

# LD_PRELOAD splits on spaces and colons, and the desktop entry's Exec= would
# need escaping for the rest.
case $home in
   *[[:space:]:\"\$\`\\\']*)
      echo "DoroCord can't be installed under $home: set XDG_DATA_HOME to a path without spaces, colons or quotes." >&2
      exit 1
      ;;
esac

script="curl -fsSL $site/dorocord-linux.sh | sh -s --"
discord=${1:-}
if [ -n "$discord" ] && [ ! -f "$discord" ]; then
   echo "No file at $discord. Pass the path of Discord Phoenix's AppImage:" >&2
   echo "  $script /path/to/discord-desktop.AppImage" >&2
   exit 1
fi
if [ -z "$discord" ]; then
   # The official launcher installs Phoenix next to its other builds in the
   # channel's config folder, even when the launcher itself is in /usr/bin.
   opt=$HOME/.local/opt/discord-phoenix/bin
   found=$(
      {
         command -v discord-phoenix || true
         command -v DiscordDevelopment || true
         ls "$opt/discord-phoenix" "$opt/DiscordDevelopment" || true
         ls -t "$PWD"/*[Dd]iscord*.AppImage "$HOME"/Applications/*[Dd]iscord*.AppImage \
            "$HOME"/AppImages/*[Dd]iscord*.AppImage "$HOME"/Downloads/*[Dd]iscord*.AppImage \
            "$HOME"/Desktop/*[Dd]iscord*.AppImage || true
         for root in "${DISCORD_USER_DATA_DIR:-}" "${XDG_CONFIG_HOME:-}" "$HOME/.config"; do
            [ -n "$root" ] || continue
            for channel_dir in discord discordcanary discordptb discorddevelopment; do
               # Patterns inside $( ) open with a paren: macOS's sh is bash 3.2,
               # which ends the substitution at a bare one.
               for build in "$root/$channel_dir"/phoenix-[0-9]*.[0-9]*.[0-9]*; do
                  case ${build##*/phoenix-} in (*[!0-9.]* | *.*.*.*) continue ;; esac
                  for exe in bin/discord-phoenix bin/DiscordDevelopment \
                     Discord DiscordCanary DiscordPTB DiscordDevelopment; do
                     [ -f "$build/$exe" ] && [ -x "$build/$exe" ] || continue
                     printf '%s\n' "$build/$exe"
                     break
                  done
               done
            done
         done
      } 2>/dev/null | while IFS= read -r path; do
         [ ! -f "$path" ] || realpath "$path"
      done | awk '!seen[$0]++'
   )
   count=$(printf '%s' "$found" | grep -c '' || true)
   pick=1
   # stdin is this script under `curl | sh`, so keys come from the terminal,
   # as in install-discord.sh's menu. Without one, the first is taken.
   if [ "$count" -gt 1 ] && true 2>/dev/null 3<>/dev/tty; then
      exec 3<>/dev/tty
      echo "Found $count Discord Phoenix installs (arrows to move, Enter to use one):"
      tty_mode=$(stty -g <&3)
      # Keys typed meanwhile are dropped instead of landing on the prompt.
      restore() {
         stty min 0 time 0 <&3
         dd bs=4096 count=1 <&3 >/dev/null 2>&1
         stty "$tty_mode" <&3
         printf '\033[?25h' >&3
      }
      trap restore EXIT
      trap 'exit 130' INT TERM
      stty -icanon -echo min 1 <&3
      esc=$(printf '\033')
      printf '\033[?25l' >&3
      while :; do
         printf '%s\n' "$found" | awk -v c="$pick" '{
            printf (NR == c ? "\033[1;36m> %s\033[0m" : "  %s"), $0; printf "\033[K\n"
         }' >&3
         key=$(dd bs=1 count=1 <&3 2>/dev/null)
         case $key in
            "$esc") key=$(dd bs=1 count=2 <&3 2>/dev/null) ;;
         esac
         case $key in
            '') break ;;
            '[A' | OA | k) [ "$pick" -gt 1 ] && pick=$((pick - 1)) || : ;;
            '[B' | OB | j) [ "$pick" -lt "$count" ] && pick=$((pick + 1)) || : ;;
            q) exit 1 ;;
         esac
         printf '\033[%dA' "$count" >&3
      done
      restore
      trap - EXIT INT TERM
      exec 3<&-
   fi
   discord=$(printf '%s\n' "$found" | sed -n "${pick}p")
fi
if [ -z "$discord" ]; then
   cat >&2 <<EOF
Couldn't find Discord Phoenix. Looked for discord-phoenix and DiscordDevelopment
on PATH and in ~/.local/opt/discord-phoenix, for in-app installs in Discord's
config folders, and for a Discord AppImage in $PWD, ~/Applications, ~/AppImages,
~/Downloads and ~/Desktop.

Download Discord Phoenix's AppImage, then run this again with its path:
  $script /path/to/discord-desktop.AppImage
EOF
   exit 1
fi
discord=$(realpath "$discord")
[ -x "$discord" ] || chmod +x "$discord"
echo "Using Discord Phoenix at $discord"

# The loader has to match Discord's own architecture, which its ELF header
# names (e_machine at byte 18). A wrapper script falls back to this machine's.
machine=$(od -An -tx1 -j18 -N2 "$discord" 2>/dev/null | tr -d ' \n')
[ "$(head -c 4 "$discord" 2>/dev/null | od -An -c | tr -d ' ')" = '177ELF' ] || machine=
case ${machine:-$(uname -m)} in
   3e00 | x86_64 | amd64) platform=linux-x86_64 ;;
   b700 | aarch64 | arm64) platform=linux-aarch64 ;;
   *)
      echo "DoroCord has Linux loaders for x86-64 and arm64 only, and $discord is neither." >&2
      exit 1
      ;;
esac
loader=libphoenix-$platform.so

# NixOS has no /usr/lib for the AppImage's libraries (libxkbcommon and the
# rest), so it only starts inside appimage-run's FHS environment. A wrapper
# script already sets that up, and appimage-run refuses anything without the
# AppImage magic ("AI" and a type at byte 8).
runner=
appimage_type=$(od -An -c -j8 -N3 "$discord" 2>/dev/null | tr -d ' ')
if { [ -e /etc/NIXOS ] || grep -qx 'ID=nixos' /etc/os-release 2>/dev/null; } &&
   { [ "$appimage_type" = 'AI002' ] || [ "$appimage_type" = 'AI001' ]; }; then
   runner=$(command -v appimage-run 2>/dev/null || true)
   if [ -z "$runner" ]; then
      echo "On NixOS, Discord Phoenix's AppImage needs appimage-run. Add pkgs.appimage-run" >&2
      echo "to your packages (or enable programs.appimage), then run this again." >&2
      exit 1
   fi
   echo "Running it through $runner"
fi

# Single-quotes a value for the generated launcher.
q() { printf "'%s'" "$(printf %s "$1" | sed "s/'/'\\\\''/g")"; }

mkdir -p "$home" "$data/applications"
# The launcher never downloads: the installer fetches the loader once (--update
# with SUNBIRD_INSTALLING=1) and Sunbird's Updater replaces it after checking its
# signature. It is written beside and renamed into place, since a running
# launcher may be what rewrites it.
cat >"$home/dorocord.new" <<EOF
#!/bin/sh
home=$(q "$home")
site=$(q "$site")
discord=$(q "$discord")
loader=$(q "$loader")
platform=$(q "$platform")
# Only the installer's --update run downloads; a start makes no request, whatever calls fetch.
fetch() { [ -n "\${SUNBIRD_INSTALLING:-}" ] && curl -fsSL --proto $proto --proto-redir =https "\$@" 2>/dev/null; }
# CRC-32 as version.json lists it: gzip's trailer holds it, little-endian.
crc32() { gzip -c <"\$1" | tail -c8 | od -An -N4 -tu4 | tr -d ' \\n'; }
# "<release> <version> <crc>" of the loader version.json's discord_loaders
# keeps for Discord build \$1 on platform \$2, the last release that ran on a
# build the newest no longer does. The map comes last in version.json and
# pretty-printed (web/tools/bundle-plugins.ts), one key per line.
mapped() {
   printf '%s\n' "\$manifest" | awk -v build="\"\$1\":" -v key="\"\$2\":" '
      { line = \$0; gsub(/[ \t\r]/, "", line) }
      !map { if (line == "\"discord_loaders\":{") { map = 1; depth = 1 }; next }
      {
         if (depth == 1 && index(line, build) == 1) entry = 1
         if (entry && depth == 2 && index(line, "\"release\":\"") == 1) { release = substr(line, 12); sub(/".*/, "", release) }
         if (entry && depth == 2 && index(line, "\"version\":\"") == 1) { version = substr(line, 12); sub(/".*/, "", version) }
         if (entry && depth == 3 && index(line, key) == 1) { crc = substr(line, length(key) + 1); sub(/[^0-9].*/, "", crc) }
         depth += gsub(/[{]/, "", line) - gsub(/[}]/, "", line)
         if ((entry && depth == 1) || depth <= 0) exit
      }
      END { if (release != "" && version != "" && crc != "") print release, version, crc }'
}
# Sunbird's settings write this into the runtime's home; a loader that is
# already here is kept when they turn updates off. --update always checks.
conf="\${LIBDISCORD_DATA_DIR:-\${XDG_DATA_HOME:-\$HOME/.local/share}/discord-phoenix}/sunbird/launcher.conf"
# The update channel is launcher.conf's, or SUNBIRD_CHANNEL's (the installer's
# --channel), which is saved there for Sunbird's settings and later starts. It
# is unset after, so a restart follows a switch made in the settings since.
channel=\$(sed -n 's/^ *channel *= *//p' "\$conf" 2>/dev/null | tail -n 1 | tr -d ' \\r')
[ "\$channel" = prerelease ] || channel=stable
case \${SUNBIRD_CHANNEL:-} in
   '') ;;
   stable | prerelease)
      if [ "\$SUNBIRD_CHANNEL" != "\$channel" ]; then
         mkdir -p "\${conf%/*}" &&
            { grep -v '^ *channel *=' "\$conf" 2>/dev/null; echo "channel=\$SUNBIRD_CHANNEL"; } >"\$conf.\$\$" &&
            mv -f "\$conf.\$\$" "\$conf"
      fi
      channel=\$SUNBIRD_CHANNEL
      ;;
   *) echo "Ignoring SUNBIRD_CHANNEL=\$SUNBIRD_CHANNEL, which is neither stable nor prerelease." >&2 ;;
esac
unset SUNBIRD_CHANNEL
base=\$site
[ "\$channel" = prerelease ] && base=\$site/prerelease
# Prerelease loaders carry -pre. in their version, so a loader from the other
# channel is replaced even with updates off.
case \$(cat "\$home/version" 2>/dev/null) in
   *-pre.*) have=prerelease ;;
   *) have=stable ;;
esac
manifest= version=
if [ "\${1:-}" = --update ] || [ ! -f "\$home/libphoenix.so" ] || [ "\$have" != "\$channel" ] ||
   ! grep -qx 'auto_update=false' "\$conf" 2>/dev/null; then
   manifest=\$(fetch --max-time 5 "\$base/version.json")
   version=\$(printf '%s\\n' "\$manifest" | sed -n 's/.*"loader": *"\([^"]*\)".*/\1/p')
fi
# Discord's own installer adds a phoenix-<version> folder for each build and
# deletes old ones, so a saved build there gives way to the newest one.
case \$discord in
   */phoenix-[0-9]*/*)
      builds=\${discord%/phoenix-[0-9]*/*}
      rest=\${discord#"\$builds"/phoenix-*/}
      newest=\$(for dir in "\$builds"/phoenix-[0-9]*.[0-9]*.[0-9]*; do
         case \${dir##*/phoenix-} in (*[!0-9.]* | *.*.*.*) continue ;; esac
         [ -e "\$dir/\$rest" ] && printf '%s\\n' "\${dir##*/phoenix-}"
      done | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)
      [ -n "\$newest" ] && discord=\$builds/phoenix-\$newest/\$rest
      ;;
esac
# The Discord build this start runs: one Sunbird's Updater tab staged, which
# the swap below moves in, else the one install-discord.sh recorded, else the
# one Sunbird last saw in this AppImage (its runtime keys that by the file's
# size and time).
root=\${discord%/bin/*}
build=
if [ "\$root" != "\$discord" ] && [ -f "\$root/.install-discord" ]; then
   for staged in "\$root.update"/*/; do
      staged=\${staged%/}
      case \$staged in *.partial) continue ;; esac
      if [ -f "\$staged/.install-discord" ] && [ -x "\$staged\${discord#"\$root"}" ]; then
         build=\$(cat "\$staged/.install-discord")
         break
      fi
   done
   [ -n "\$build" ] || build=\$(cat "\$root/.install-discord" 2>/dev/null)
else
   seen=\$(cat "\${conf%/*}/discord-build" 2>/dev/null)
   [ "\${seen%% *}" = "\$(stat -Lc '%s-%Y' "\$discord" 2>/dev/null)" ] && build=\${seen#* }
fi
case \$build in *[!0-9.]* | .* | *.) build= ;; esac
# A build the newest loader no longer runs on gets the last one that did,
# which the site keeps at its root for every channel.
from=\$base/\$loader
want=\$(printf '%s\\n' "\$manifest" | sed -n "s/.*\"\$loader\": *\([0-9]*\).*/\1/p")
old=
[ -n "\$build" ] && [ -n "\$version" ] && old=\$(mapped "\$build" "\$platform")
case \$old in
   v[0-9]*' '*' '[0-9]*)
      release=\${old%% *} rest=\${old#* }
      case \$release\${rest%% *} in
         *[!A-Za-z0-9.-]*) ;;
         *)
            version=\${rest%% *} want=\${rest#* }
            from=\$site/loaders/\$release/\$loader
            ;;
      esac
      ;;
esac
# Upstream keeps an older loader here until Discord's pin is staged, for a
# loader marked sunbird-fetches-discord;. DoroCord's loader carries no mark
# (runtime-desktop/src/discord_update.rs), so the newest loader always comes.
if [ -n "\$version" ] && { [ "\${1:-}" = --update ] || [ ! -f "\$home/libphoenix.so" ] ||
   [ "\$version" != "\$(cat "\$home/version" 2>/dev/null)" ]; }; then
   # A captive portal's page would otherwise replace the loader, and ld.so
   # skips a preload it can't map, starting Discord without Sunbird.
   tmp=\$(mktemp "\$home/libphoenix.so.XXXXXX")
   if fetch --max-time 60 -o "\$tmp" "\$from" &&
      [ -n "\$want" ] && [ "\$(crc32 "\$tmp")" = "\$want" ]; then
      # Stage the version before replacing the loader. Renaming it also works
      # when the previous version file is read-only.
      if [ ! -d "\$home/version" ] && printf '%s\\n' "\$version" >"\$tmp.version" &&
         mv -f "\$tmp" "\$home/libphoenix.so" &&
         mv -fT "\$tmp.version" "\$home/version"; then
         :
      else
         rm -f "\$tmp" "\$tmp.version"
         echo "Couldn't install the verified DoroCord loader in \$home." >&2
         [ "\${1:-}" != --update ] || exit 1
      fi
   else
      rm -f "\$tmp"
      [ "\${1:-}" != --update ] || exit 1
   fi
fi
if [ "\${1:-}" = --update ]; then
   [ -n "\$version" ] && [ -f "\$home/libphoenix.so" ]
   exit \$?
fi
# Without the loader Discord would only show its access gate.
if [ ! -f "\$home/libphoenix.so" ]; then
   msg="DoroCord isn't installed. Run its installer again."
   command -v notify-send >/dev/null 2>&1 && notify-send -a DoroCord DoroCord "\$msg"
   echo "\$msg" >&2
   exit 1
fi
while [ "\${1:-}" = --no-runtime ] || [ "\${1:-}" = --gate-only ]; do
   export SUNBIRD_GATE_ONLY=1
   shift
done
# A second Discord hands off to the running one and exits, so one running
# without Sunbird is restarted with it.
pids= sunbird=
# Forking readlink, tr, and grep per process took seconds on a busy desktop.
# awk reads each exe target literally from the first " -> ".
exes=\$(QUOTING_STYLE=literal ls -l /proc/[0-9]*/exe 2>/dev/null | D=" -> \$discord" awk '
   substr(\$0, index(\$0, " -> ")) == ENVIRON["D"] {
      match(\$0, /\\/proc\\/[0-9]+\\/exe/); print substr(\$0, RSTART, RLENGTH - 4) }')
envs=\$(grep -lxzF "APPIMAGE=\$discord" /proc/[0-9]*/environ 2>/dev/null | sed 's|/environ\$||')
# An editor or browser Discord opened has its APPIMAGE too, but does not run
# from the AppImage's mount.
for p in \$envs; do
   mount=\$(2>/dev/null <"\$p/environ" tr '\\0' '\\n' | sed -n 's/^APPDIR=//p')
   case \$(readlink "\$p/exe") in "\${mount:-/dev/null}"/*) exes="\$exes \$p" ;; esac
done
for p in \$(printf '%s\\n' \$exes | sort -u); do
   pids="\$pids \${p#/proc/}"
   grep -q libphoenix "\$p/maps" 2>/dev/null && sunbird=1
done
if [ -n "\$pids" ] && [ -z "\$sunbird" ]; then
   kill \$pids 2>/dev/null
   for _ in 1 2 3 4 5 6 7 8 9 10; do
      alive=
      for pid in \$pids; do kill -0 "\$pid" 2>/dev/null && alive=1; done
      [ -z "\$alive" ] && break
      sleep 0.5
   done
fi
# A build Sunbird's Updater tab staged beside the folder install-discord.sh
# made replaces that folder while no Discord with Sunbird runs from it. Both
# carry the script's marker, so nothing else is ever moved or removed.
root=\${discord%/bin/*}
if [ -z "\$sunbird" ] && [ "\$root" != "\$discord" ] && [ -f "\$root/.install-discord" ]; then
   for staged in "\$root.update"/*/; do
      staged=\${staged%/}
      case \$staged in *.partial) continue ;; esac
      [ -f "\$staged/.install-discord" ] && [ -x "\$staged\${discord#"\$root"}" ] || continue
      rm -rf "\$root.old"
      if mv "\$root" "\$root.old"; then
         if mv "\$staged" "\$root"; then
            rm -rf "\$root.old" "\$root.update"
         else
            mv "\$root.old" "\$root"
         fi
      fi
      break
   done
fi
# Discord 2.0.100825 reads its login from a keyring service named for its
# channel and never from the one earlier builds wrote, so its first start
# would sign out. Each login is copied there once, and the original stays for
# an older build.
case \$build in
   [2-9].* | [1-9][0-9]*.*)
      if [ ! -e "\$home/login-copied" ]; then
         old=com.discord.libdiscord.storage new=com.discord.libdiscord.storage.integrated failed=
         if command -v secret-tool >/dev/null 2>&1; then
            for user in \$(secret-tool search --all --unlock service "\$old" 2>&1 >/dev/null |
               sed -n 's/^attribute\\.username = //p'); do
               [ -z "\$(secret-tool search service "\$new" username "\$user" 2>&1 >/dev/null)" ] || continue
               login=\$(secret-tool lookup service "\$old" username "\$user" 2>/dev/null)
               [ -n "\$login" ] && printf %s "\$login" | secret-tool store --label="\$user@\$new:default" \\
                  application rust-keyring service "\$new" target default username "\$user" || failed=1
            done
            login=
         else
            failed=1
         fi
         if [ -n "\$failed" ]; then
            msg="DoroCord couldn't carry your login over to Discord \$build, so it may ask you to sign in again."
            command -v notify-send >/dev/null 2>&1 && notify-send -a DoroCord DoroCord "\$msg"
            echo "\$msg" >&2
         fi
         : >"\$home/login-copied"
      fi
      ;;
esac
export LD_PRELOAD="\$home/libphoenix.so\${LD_PRELOAD:+:\$LD_PRELOAD}"
EOF
if [ -n "$runner" ]; then
   echo "exec $(q "$runner") \"\$discord\" \"\$@\"" >>"$home/dorocord.new"
else
   echo 'exec "$discord" "$@"' >>"$home/dorocord.new"
fi
chmod +x "$home/dorocord.new"
mv -f "$home/dorocord.new" "$home/dorocord"

# Expose the installed launcher on desktop-less systems without replacing a
# command that a package or the user already put there.
if [ ! -e "$terminal_entry" ] && [ ! -L "$terminal_entry" ]; then
   mkdir -p "${terminal_entry%/*}" && ln -sT "$home/dorocord" "$terminal_entry" || true
fi
if [ -L "$terminal_entry" ] && [ "$(readlink "$terminal_entry")" = "$home/dorocord" ]; then
   echo "Terminal launcher: $terminal_entry"
else
   echo "Terminal launcher: $home/dorocord"
fi
exec_args=
[ -n "$no_runtime" ] && exec_args=" --no-runtime"
# The user's PNG, else DoroCord's from the release. Without either the entries
# fall back to Discord's icon, so neither ever stops them or the loader download.
is_png() { [ "$(head -c 8 "$1" 2>/dev/null | od -An -tx1 | tr -d ' \n')" = 89504e470d0a1a0a ]; }
app_icon=
if mkdir -p "${custom_png%/*}" 2>/dev/null; then
   if is_png "$own_icon"; then
      cp "$own_icon" "$custom_png.new" 2>/dev/null || true
   else
      curl -fsSL --proto "$proto" --proto-redir =https --max-time 15 -o "$custom_png.new" "$site/dorocord.png" 2>/dev/null || true
   fi
   if is_png "$custom_png.new" && mv -f "$custom_png.new" "$custom_png" || [ -f "$custom_png" ]; then
      # Up to 0.4.0 the icon was an SVG, which would win over the PNG.
      rm -f "$icon" 2>/dev/null || true
      app_icon=dorocord
   fi
   rm -f "$custom_png.new"
fi
[ -n "$app_icon" ] || echo "Couldn't get DoroCord's icon, so the entries show Discord's." >&2
# Whether an icon named $1 resolves under every theme: in hicolor, which all
# themes inherit, or in pixmaps, on any folder of the icon search path.
has_icon() (
   IFS=:
   for share in "$data" ${XDG_DATA_DIRS:-/usr/local/share:/usr/share}; do
      for found in "$share"/icons/hicolor/*/apps/"$1".* "$share"/pixmaps/"$1".*; do
         [ -e "$found" ] && return 0
      done
   done
   for found in "$HOME"/.icons/hicolor/*/apps/"$1".*; do
      [ -e "$found" ] && return 0
   done
   return 1
)
# Discord's packages carry no icon, so without DoroCord's an AppImage's
# com.discord.libdiscord or the theme's discord icon stands in.
if [ -z "$app_icon" ]; then
   app_icon=discord
   has_icon com.discord.libdiscord && app_icon=com.discord.libdiscord
fi
# An image chosen in DoroCord's settings (icon=custom in launcher.conf, drawn
# beside it as icon-<crc>.png) stays on the entries a refresh rewrites. Each
# keeps its own icon's name beside it, which is what the settings go back to.
custom_icon=
runtime_home=${LIBDISCORD_DATA_DIR:-$data/discord-phoenix}/sunbird
if [ "$(sed -n 's/^ *icon *= *//p' "$runtime_home/launcher.conf" 2>/dev/null | tail -n 1 | tr -d ' \r')" = custom ]; then
   for found in "$runtime_home"/icon-*.png; do
      [ -f "$found" ] && custom_icon=$found
   done
fi
# The icon lines of an entry whose own icon is $1.
icon_lines() {
   if [ -n "$custom_icon" ]; then
      printf 'Icon=%s\nX-Sunbird-Icon=%s\n' "$custom_icon" "$1"
   else
      printf 'Icon=%s\n' "$1"
   fi
}
cat >"$menu_entry" <<EOF
[Desktop Entry]
Type=Application
Name=DoroCord
Comment=Discord with DoroCord
Exec="$home/dorocord"$exec_args %U
$(icon_lines "$app_icon")
Terminal=false
Categories=Network;InstantMessaging;
MimeType=x-scheme-handler/discord;
EOF
cat >"$entry" <<EOF
[Desktop Entry]
Type=Application
Name=DoroCord
Comment=Discord with DoroCord
Exec="$home/dorocord"$exec_args %U
$(icon_lines "$app_icon")
StartupWMClass=com.discord.libdiscord
NoDisplay=true
Terminal=false
Categories=Network;InstantMessaging;
# Kept so a discord:// default saved for this entry still opens DoroCord.
MimeType=x-scheme-handler/discord;
EOF
# For when the plugin runtime crashes on a Discord build it doesn't know yet.
cat >"$gate_entry" <<EOF
[Desktop Entry]
Type=Application
Name=DoroCord (access gate only)
Comment=Discord past the access gate, without plugins
Exec="$home/dorocord" --no-runtime %U
$(icon_lines "$app_icon")
Terminal=false
Categories=Network;InstantMessaging;
EOF
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
# Left from upstream, where the launcher used it to replace itself. Nothing
# reads it now: the launcher never fetches or replaces itself.
if [ "${0#*/}" != "$0" ] && [ -f "$0" ]; then
   gzip -c <"$0" | tail -c8 | od -An -N4 -tu4 | tr -d ' \n' >"$home/installer.crc"
else
   rm -f "$home/installer.crc"
fi

if [ -n "$launcher_only" ]; then
   echo "DoroCord's launcher is refreshed."
   exit 0
fi

# First download now, so a missing network shows up here rather than as a
# Discord without Sunbird.
echo "Downloading DoroCord${channel:+ ($channel)}..."
if SUNBIRD_INSTALLING=1 SUNBIRD_CHANNEL=$channel "$home/dorocord" --update; then
   echo "DoroCord is installed. Open \"DoroCord\" from your app menu to start Discord with it."
else
   echo "Couldn't complete the DoroCord loader update. Run the installer again to retry." >&2
   exit 1
fi
echo "It runs Discord from $discord: if you move or replace that file, run this again."
