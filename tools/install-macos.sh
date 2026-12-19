#!/bin/sh
# Install the normal binary independently of Cargo's disposable target tree.
set -eu
cd "$(dirname "$0")/.."

app="local/Clip Review.app"
legacy="target/debug/Clip Review.app"
binary="target/release/clip-review"
bundle_id=dev.clipreview.viewer
installed="$app/Contents/MacOS/clip-review"

if [ "$(uname -s)" != Darwin ]; then
  echo "Clip Review requires macOS." >&2
  exit 1
fi

for path in local "$app" "$app/Contents" "$app/Contents/MacOS" "$installed" "$app/Contents/Info.plist"; do
  if [ -L "$path" ]; then
    echo "Refusing to install through a symbolic link at $path." >&2
    exit 1
  fi
done
mode=create
if [ -e "$app" ]; then
  identifier=$(plutil -extract CFBundleIdentifier raw -o - "$app/Contents/Info.plist")
  executable=$(plutil -extract CFBundleExecutable raw -o - "$app/Contents/Info.plist")
  if [ "$identifier" != "$bundle_id" ] || [ "$executable" != clip-review ] || [ ! -f "$installed" ]; then
    echo "The destination is not a Clip Review app." >&2
    exit 1
  fi
  unexpected=$(find "$app" ! -type d ! -type f -print -quit)
  if [ -n "$unexpected" ]; then
    echo "Refusing to copy a link or special file at $unexpected." >&2
    exit 1
  fi
  mode=swap
fi

# The installed viewer decodes audio, validates artwork and composites frames
# on every open. Rebuild optimized, without any test features left by Cargo.
cargo build --release --locked --bin clip-review --target-dir target
mkdir -p local target/debug
stage=$(mktemp -d local/.clip-review-install.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
candidate="$stage/Clip Review.app"
contents="$candidate/Contents"
plist="$contents/Info.plist"
if [ "$mode" = swap ]; then
  cp -RX "$app" "$candidate"
else
  mkdir -p "$contents/MacOS"
  plutil -create xml1 "$plist"
  plutil -insert CFBundleIdentifier -string "$bundle_id" "$plist"
  plutil -insert CFBundleExecutable -string clip-review "$plist"
  plutil -insert CFBundleName -string "Clip Review" "$plist"
  plutil -insert CFBundleDisplayName -string "Clip Review" "$plist"
  plutil -insert CFBundlePackageType -string APPL "$plist"
  plutil -insert CFBundleVersion -string 1 "$plist"
  plutil -insert NSHighResolutionCapable -bool YES "$plist"
fi

# The linker signature only covers a standalone executable. Record the
# input build before applying a local ad hoc signature to the bundle.
copy="$contents/MacOS/clip-review"
install -m 755 "$binary" "$copy"
cmp "$binary" "$copy"
build=$(shasum -a 256 "$copy")
plutil -replace ClipReviewBuildSHA256 -string "${build%% *}" "$plist"
plutil -lint "$plist"
codesign --force --sign - --timestamp=none "$candidate"
codesign --verify --strict "$candidate"
signed=$(shasum -a 256 "$copy")

# Publish the executable, Info.plist and resource seal together. An open
# editor keeps running from the original inode until its session restarts.
publish_bundle() {
  xcrun swift -module-cache-path "$stage/modules" -e '
    import Darwin
    let args = CommandLine.arguments
    let flags = args[3] == "swap" ? RENAME_SWAP : RENAME_EXCL
    if renamex_np(args[1], args[2], UInt32(flags)) != 0 {
      perror("Could not install Clip Review")
      exit(1)
    }
  ' "$1" "$2" "$mode"
}
publish_bundle "$candidate" "$app"
if ! codesign --verify --strict "$app" || ! actual=$(shasum -a 256 "$installed") ||
    [ "${actual%% *}" != "${signed%% *}" ]; then
  echo "Installed app failed verification. Rolling back." >&2
  if ! publish_bundle "$app" "$candidate"; then
    trap - EXIT
    echo "Rollback failed. Retained the staging directory at $stage." >&2
  fi
  exit 1
fi

# Keep earlier launchers working without replacing an existing bundle.
if [ ! -e "$legacy" ] && [ ! -L "$legacy" ]; then
  ln -s "../../$app" "$legacy"
fi
printf 'Installed %s\n' "$app"
