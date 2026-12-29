#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# A pushed release tag sets the application version without modifying the source tree.
tag=${1:-}
if [[ -z "$tag" ]]; then
  tag="v$(node -p 'require("./src-tauri/tauri.conf.json").version')"
fi
if [[ ! "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "Expected a release tag such as v0.1.0, got $tag" >&2
  exit 1
fi
version=${tag#v}
target=aarch64-apple-darwin
app="src-tauri/target/$target/release/bundle/macos/DiskScope.app"
archive=DiskScope-macOS-arm64.zip
config=$(printf '{"version":"%s"}' "$version")
npm run app -- --ci --target "$target" --config "$config" -- --locked

# No Developer ID credentials are required for this ad hoc build.
binary="$app/Contents/MacOS/disk-scope"
actual_arch=$(lipo -archs "$binary")
actual_version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")
if [[ "$actual_arch" != arm64 || "$actual_version" != "$version" ]]; then
  echo "Unexpected application bundle: $actual_arch v$actual_version" >&2
  exit 1
fi
codesign --force --sign - "$app"
codesign --verify --deep --strict --verbose=2 "$app"

mkdir -p artifacts
stage=$(mktemp -d artifacts/macos.XXXXXXXX)
ditto -c -k --sequesterRsrc --keepParent "$app" "$stage/$archive"
unzip -tq "$stage/$archive"
(cd "$stage" && shasum -a 256 "$archive" > "$archive.sha256")
mv "$stage/$archive" "$stage/$archive.sha256" artifacts/
rmdir "$stage"
echo "DiskScope $tag ($actual_arch) -> artifacts/$archive"
