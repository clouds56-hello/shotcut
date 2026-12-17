#!/bin/sh
# Install the normal binary independently of Cargo's disposable target tree.
set -eu
cd "$(dirname "$0")/.."

app="local/Clip Review.app"
legacy="target/debug/Clip Review.app"
binary="target/debug/clip-review"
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
if [ -e "$app" ]; then
  identifier=$(plutil -extract CFBundleIdentifier raw -o - "$app/Contents/Info.plist")
  if [ "$identifier" != "$bundle_id" ] || [ ! -f "$installed" ]; then
    echo "The destination is not a Clip Review app." >&2
    exit 1
  fi
fi

# Always rebuild without test features. A previous test run may have
# placed an offscreen test executable at the normal debug path.
cargo build --locked --bin clip-review --target-dir target
mkdir -p local
stage=$(mktemp -d local/.clip-review-install.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
contents="$stage/Clip Review.app/Contents"
mkdir -p "$contents/MacOS"
copy="$contents/MacOS/clip-review"
install -m 755 "$binary" "$copy"
cmp "$binary" "$copy"
codesign --verify "$copy"
if [ -d "$app" ]; then
  # An open editor keeps its old executable until the session is restored.
  mv -f "$copy" "$installed"
else
  plist="$contents/Info.plist"
  plutil -create xml1 "$plist"
  plutil -insert CFBundleIdentifier -string "$bundle_id" "$plist"
  plutil -insert CFBundleExecutable -string clip-review "$plist"
  plutil -insert CFBundleName -string "Clip Review" "$plist"
  plutil -insert CFBundleDisplayName -string "Clip Review" "$plist"
  plutil -insert CFBundlePackageType -string APPL "$plist"
  plutil -insert CFBundleVersion -string 1 "$plist"
  plutil -insert NSHighResolutionCapable -bool YES "$plist"
  plutil -lint "$plist"
  mv "$stage/Clip Review.app" "$app"
fi
cmp "$binary" "$installed"

# Keep earlier launchers working without replacing an existing bundle.
if [ ! -e "$legacy" ] && [ ! -L "$legacy" ]; then
  ln -s "../../$app" "$legacy"
fi
printf 'Installed %s\n' "$app"
