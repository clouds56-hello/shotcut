#!/bin/bash
# Publish a self-contained local build beside the frozen installation.
set -euo pipefail
cd "$(dirname "$0")/.."

fail_install() {
  printf '%s\n' "$*" >&2
  exit 1
}
[ "$(uname -s)" = Darwin ] || fail_install "The local app requires macOS."
app="local/Clip Review V2.app"
identifier=dev.clipreview.editor.v2
data=local/v2
control="$data/control"
binary=clip-review-v2
for path in local "$app" "$data" "$control" "$data/first-light" "$data/current.workspace" "$data/example.workspace"; do
  [ ! -L "$path" ] || fail_install "Refusing to install through a symbolic link at $path."
done
mode=create
if [ -e "$app" ]; then
  [ -d "$app" ] && [ -z "$(find "$app" ! -type d ! -type f -print -quit)" ] ||
    fail_install "Unexpected files in the application directory."
  info="$app/Contents/Info.plist"
  [ "$(plutil -extract CFBundleIdentifier raw -o - "$info")" = "$identifier" ] &&
    [ "$(plutil -extract CFBundleExecutable raw -o - "$info")" = "$binary" ] &&
    [ -f "$app/Contents/MacOS/$binary" ] ||
    fail_install "The destination belongs to another application."
  codesign --verify --deep --strict "$app" ||
    fail_install "Keep the modified bundle elsewhere before installing."
  mode=swap
fi

revision=$(git rev-parse --short=12 HEAD)
changes=$(git status --porcelain --untracked-files=normal)
if [ -n "$changes" ]; then
  revision="$revision-dirty"
fi
export CLIP_REVIEW_BUILD="$revision"
cargo build --locked --release --target-dir target -p clip-review-v2 -p review-agent -p review-demo --bins --example icon
version=$(target/release/"$binary" -V | awk '{print $2}')
[ -n "$version" ] || fail_install "Missing binary version."

umask 077
mkdir -p "$control"
[ "$(stat -f '%u:%OLp' "$control")" = "$(id -u):700" ] ||
  fail_install "The control directory must be private and owned by this user."
[ "$(printf '%s' "$PWD/$control/review.sock" | wc -c)" -le 103 ] ||
  fail_install "The control socket path exceeds the system limit."
stage=$(mktemp -d "$data/.install.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
candidate="$stage/Clip Review V2.app"
contents="$candidate/Contents"
plist="$contents/Info.plist"
mkdir -p "$contents/MacOS" "$contents/Resources"
target/release/examples/icon "$stage/Review.iconset"
iconutil -c icns -o "$contents/Resources/Review.icns" "$stage/Review.iconset"
plutil -create xml1 "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleIdentifier -string "$identifier" "$plist"
plutil -insert CFBundleExecutable -string "$binary" "$plist"
plutil -insert CFBundleIconFile -string Review.icns "$plist"
plutil -insert CFBundleName -string "Clip Review V2" "$plist"
plutil -insert CFBundleDisplayName -string "Clip Review V2" "$plist"
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert CFBundleVersion -string "$(git rev-list --count HEAD)" "$plist"
plutil -insert NSHighResolutionCapable -bool YES "$plist"
plutil -insert ClipReviewBuild -string "$revision" "$plist"
for tool in "$binary" review-agent; do
  install -m 755 "target/release/$tool" "$contents/MacOS/$tool"
  cmp "target/release/$tool" "$contents/MacOS/$tool"
done
# Seal a generated example with this build. A later launch must not
# rely on checkout binaries or any user changes to the local example.
example="$contents/Resources/first-light"
target/release/review-demo "$example"
plutil -lint "$plist"
codesign --force --sign - --timestamp=none "$contents/MacOS/review-agent"
codesign --force --sign - --timestamp=none "$candidate"
codesign --verify --deep --strict "$candidate"
signed=$(shasum -a 256 "$contents/MacOS/$binary" | awk '{print $1}')

# The example and local preferences are user files once created.
if [ ! -e "$data/first-light" ]; then
  cp -pR "$example" "$stage/first-light"
  mv -n "$stage/first-light" "$data/first-light"
fi
if [ ! -e "$data/example.workspace" ]; then
  cat > "$stage/example.workspace" <<'JSON'
{
  "working": "first-light/take.changes",
  "project": "first-light/first-light.review",
  "media_root": "first-light",
  "initial_at": { "ticks": 5, "scale": 1 }
}
JSON
  mv -n "$stage/example.workspace" "$data/example.workspace"
fi
if [ ! -e "$data/current.workspace" ]; then
  cp -n "$data/example.workspace" "$data/current.workspace"
fi

# Reuse V1's atomic directory exchange. The candidate contains only the
# binaries, resources and signature. No user project is swapped.
publish_bundle() {
  xcrun swift -module-cache-path "$stage/modules" -e '
    import Darwin
    let args = CommandLine.arguments
    let flags = args[3] == "swap" ? RENAME_SWAP : RENAME_EXCL
    if renamex_np(args[1], args[2], UInt32(flags)) != 0 {
      perror("Could not install Clip Review V2")
      exit(1)
    }
  ' "$1" "$2" "$mode"
}
publish_bundle "$candidate" "$app"
installed="$app/Contents/MacOS/$binary"
if ! codesign --verify --deep --strict "$app" ||
    [ "$(shasum -a 256 "$installed" | awk '{print $1}')" != "$signed" ] ||
    [ "$("$installed" --version)" != "$binary $version ($revision)" ]; then
  if ! publish_bundle "$app" "$candidate"; then
    trap - EXIT
    fail_install "Could not roll back the installation. Inspect $stage."
  fi
  fail_install "The installation was rolled back after verification failed."
fi
printf 'Installed %s %s (%s)\n' "$app" "$version" "$revision"
