#!/usr/bin/env bash
# Render templates/new-sunrise-plugin into a new, standalone plugin crate.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sdk_root="$(cd "$script_dir/.." && pwd)"
template="$sdk_root/templates/new-sunrise-plugin"

usage() {
  cat <<'EOF'
usage: tools/scaffold.sh <name> [--dir <path>] [--sdk-path <path>]

Render templates/new-sunrise-plugin into a new plugin crate.

  <name>             Plugin name in kebab-case, e.g. my-plugin. It becomes the package
                     name and the PluginMeta name; the command label becomes my_plugin.
  --dir <path>       Destination directory (default: ./<name>).
  --sdk-path <path>  Path dependency for sunrise-plugin-sdk (default: this SDK checkout).
EOF
}

name=""
dest=""
sdk_path=""

while [ $# -gt 0 ]; do
  case "$1" in
    -h | --help)
      usage
      exit 0
      ;;
    --dir)
      [ $# -ge 2 ] || {
        echo "error: --dir needs a value" >&2
        exit 2
      }
      dest="$2"
      shift 2
      ;;
    --sdk-path)
      [ $# -ge 2 ] || {
        echo "error: --sdk-path needs a value" >&2
        exit 2
      }
      sdk_path="$2"
      shift 2
      ;;
    -*)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
    *)
      if [ -n "$name" ]; then
        echo "error: unexpected argument: $1" >&2
        usage >&2
        exit 2
      fi
      name="$1"
      shift
      ;;
  esac
done

if [ -z "$name" ]; then
  usage >&2
  exit 2
fi

if ! printf '%s' "$name" | grep -Eq '^[a-z][a-z0-9]*(-[a-z0-9]+)*$'; then
  echo "error: invalid plugin name '$name'; use lowercase kebab-case like 'my-plugin'" >&2
  exit 2
fi

command_name="${name//-/_}"
dest="${dest:-$PWD/$name}"
sdk_path="${sdk_path:-$sdk_root}"

if [ ! -d "$sdk_path" ]; then
  echo "error: SDK path is not a directory: $sdk_path" >&2
  exit 1
fi
sdk_path="$(cd "$sdk_path" && pwd)"
if [ ! -f "$sdk_path/Cargo.toml" ] || ! grep -q '^name = "sunrise-plugin-sdk"' "$sdk_path/Cargo.toml"; then
  echo "error: not a sunrise-plugin-sdk checkout: $sdk_path" >&2
  exit 1
fi

if [ -e "$dest" ]; then
  echo "error: refusing to overwrite existing path: $dest" >&2
  exit 1
fi

mkdir -p "$dest"
cp -R "$template/." "$dest/"
rm -rf "$dest/target" "$dest/Cargo.lock"

substitute() {
  local file="$1"
  shift
  local contents
  contents="$(<"$file")"
  while [ $# -gt 0 ]; do
    local placeholder="$1"
    local value="$2"
    shift 2
    contents="${contents//"$placeholder"/"$value"}"
  done
  printf '%s\n' "$contents" >"$file"
}

for file in "$dest/Cargo.toml" "$dest/README.md" "$dest/src/lib.rs"; do
  [ -f "$file" ] || continue
  substitute "$file" \
    "__PLUGIN_NAME__" "$name" \
    "__COMMAND_NAME__" "$command_name" \
    "__SDK_PATH__" "$sdk_path"
done

echo "Created $name in $dest"
echo "Next: cd $dest && cargo test"
