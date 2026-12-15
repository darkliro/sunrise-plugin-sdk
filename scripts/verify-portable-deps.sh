#!/usr/bin/env bash
set -euo pipefail
ROOT="${1:-$(cd "$(dirname "$0")/../.." && pwd)}"
echo "Auditing Sunrise repos under: $ROOT"
for repo in \
  sunrise-plugin-sdk sunrise-sdk-bridge \
  sunrise-anticheat sunrise-chunky sunrise-claims sunrise-coreprotect \
  sunrise-ecosystem-tests sunrise-essentials sunrise-holograms sunrise-menus \
  sunrise-multiverse sunrise-npcs sunrise-papi sunrise-spark \
  sunrise-tab sunrise-vault sunrise-worldedit sunrise-worldguard; do
  dir="$ROOT/$repo"
  if [ ! -d "$dir" ]; then
    printf "%-24s MISSING\n" "$repo"
    continue
  fi
  sha=$(git -C "$dir" rev-parse --short HEAD 2>/dev/null || echo "no-git")
  remote=$(git -C "$dir" remote get-url origin 2>/dev/null || echo "local-only")
  pin=$(grep -E "sunrise-plugin-sdk.*version" "$dir/Cargo.toml" 2>/dev/null | head -n1 | sed "s/^[[:space:]]*//" || echo "-")
  printf "%-24s %-10s %-45s %s\n" "$repo" "$sha" "$remote" "$pin"
done
