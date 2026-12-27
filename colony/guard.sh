#!/bin/sh
# Fails when release files, or the sources releases depend on, point at Sunbird's
# infrastructure. Hosts only: "amaanq" alone is a plugin author credit.
#   sh colony/guard.sh FILE...   built files, binaries included
#   sh colony/guard.sh --tree    sources, from the repository root
set -eu
hosts='sunbird\.tools|sunbird-tools|amaanq\.com|vendetta\.rocks|qbgpUg4ZFj|HuJbSbZctZ'
fail() { echo "guard: $1" >&2; exit 1; }
if [ "${1:-}" != --tree ]; then
   [ $# -gt 0 ] || fail 'no files given'
   for file; do
      [ -f "$file" ] || fail "$file: not a file"
      ! grep -aqE "$hosts" "$file" || fail "$file: $(grep -aoE "$hosts" "$file" | sort -u | tr '\n' ' ')"
      case $file in *.dll | *.exe) ! strings -a -el "$file" | grep -qE "$hosts" || fail "$file: UTF-16 host" ;; esac
   done
   exit 0
fi
base=$(sed -n 's/^ *"\(https:\/\/github\.com\/[^"]*\)"$/\1/p' crates/colony/src/lib.rs)releases/latest/download
for script in scripts/dorocord-linux.sh scripts/dorocord-macos.sh scripts/install-discord.sh; do
   grep -qF "site=\${SUNBIRD_SITE:-$base}" "$script" || fail "$script: site= default is not $base"
done
for script in scripts/dorocord-linux.sh scripts/dorocord-macos.sh; do
   grep -qE '^fetch\(\) \{ \[ -n "\\\$\{SUNBIRD_INSTALLING:-\}" \] && (/usr/bin/)?curl ' "$script" || fail "$script: launcher fetch gate is gone"
   ! grep -qF 'sh "\$tmp"' "$script" || fail "$script: launcher runs a downloaded script again"
done
grep -qF 'update_launcher(&BTreeMap::new())' crates/runtime-desktop/src/recovery.rs || fail 'runtime refreshes launchers again'
[ "$(grep -c 'fetch::get' crates/runtime/src/update.rs)" = 3 ] || fail 'update.rs fetches outside verified()'
! grep -q 'crate::install(' crates/runtime/src/update.rs || fail 'catalog install bypasses verified()'
grep -qF 'const ORIGINS: [&str; 0] = [];' crates/runtime/src/plugin_registry.rs || fail 'the plugin registry reads a remote origin again'
! grep -q 'auto_update' crates/runtime-desktop/src/discord_update.rs crates/runtime-desktop/src/channel_gate.rs || fail 'a start downloads Discord unasked again'
! grep -rq 'check_and_apply_plugins(' crates/runtime-desktop/src || fail 'a start installs plugin updates unasked again'
! grep -rlE 'update::(assets\(\)|ASSETS|RELEASES)' crates/runtime/src crates/runtime-desktop/src || fail 'release URL used outside update.rs'
! grep -lE "$hosts" Cargo.toml Cargo.lock crates/*/Cargo.toml .github/workflows/*.yml || fail 'a build input names a Sunbird host'
! grep -qE '"0{64}"' crates/colony/src/lib.rs || fail 'release keys are still placeholders'
grep -qF "echo '[]' > web/external.json" .github/workflows/release.yml || fail 'release no longer empties web/external.json'
for gone in check.yml discord.yml deploy-site.yml; do [ ! -e ".github/workflows/$gone" ] || fail "$gone came back"; done
