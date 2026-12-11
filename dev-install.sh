#!/bin/sh
# Install go-no-go.zip into a plugins folder and approve it, as Preferences > Plugins >
# Install would. Prints the approval hash (scripts and MCP calls pass it as `approval`).
#   ./dev-install.sh           the private test folder .dev-plugins (used by the tests)
#   ./dev-install.sh --user    SolidCraft's own plugins folder (the app picks it up)
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
cli="${SOLIDCRAFT_CLI:-/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli}"
zip="$here/go-no-go.zip"
sc() {
  if [ "${target:-dev}" = "user" ]; then
    "$cli" --keep-plugin-approvals "$@"
  else
    mkdir -p "$here/.dev-plugins"
    "$cli" --plugins-dir "$here/.dev-plugins" --keep-plugin-approvals "$@"
  fi
}
[ "${1:-}" = "--user" ] && target=user
review=$(sc exec plugin.install "{\"path\":\"$zip\",\"dry_run\":true}")
approval=$(printf '%s' "$review" | python3 -c 'import json,sys; print(json.load(sys.stdin)["approval"])')
archive=$(printf '%s' "$review" | python3 -c 'import json,sys; print(json.load(sys.stdin)["archive"])')
for replace in false true; do
  if sc exec plugin.install "{\"path\":\"$zip\",\"approval\":\"$approval\",\"archive\":\"$archive\",\"replace\":$replace,\"approve\":{\"fuel\":20000000000,\"memory_mib\":64}}" >/dev/null 2>&1; then
    echo "$approval"
    exit 0
  fi
done
echo "install failed" >&2
exit 1
