#!/bin/sh
# Takes the apps that GitHub built and tested, signs the Mac one, has Apple check it, and makes a
# draft release. Nothing is public until the draft is published.
#   scripts/release.sh <run id of a green build of this commit>
# Needs a "Developer ID Application" certificate, gh, and once:
#   xcrun notarytool store-credentials bellboard      (another name: BELLBOARD_NOTARY=<name>)
#   npx @tauri-apps/cli@2 signer generate -w ~/.tauri/bellboard.key
# The second one signs updates. Its public half is in app/tauri.conf.json; an app that is already
# installed takes nothing that was signed with another key, so it must never be lost.
set -eu
cd "$(dirname "$0")/.."
run=${1:?the id of a green build: gh run list}
profile=${BELLBOARD_NOTARY:-bellboard}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
commit=$(git rev-parse HEAD)
key=${BELLBOARD_UPDATE_KEY:-$HOME/.tauri/bellboard.key}
stop() { echo "stopped: $1" >&2; exit 1; }
# Another project's key can be in the environment. Only the file above is ever used.
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PATH TAURI_SIGNING_PRIVATE_KEY_PASSWORD
# The same version as in the build: a newer one that nobody has looked at must not see the key.
sign() { ${BELLBOARD_TAURI:-npx --yes @tauri-apps/cli@2.13.1} signer sign -f "$key" -p "" "$1" >/dev/null; }

[ -z "$(git status --porcelain)" ] || stop "there are changes that are not committed"
[ "$(gh run view "$run" --json headSha,conclusion --jq '.headSha + " " + .conclusion')" = "$commit success" ] || stop "run $run is not a green build of $commit"
grep -q "^## $version\$" CHANGELOG.md || stop "CHANGELOG.md says nothing about $version"
xcrun notarytool history --keychain-profile "$profile" >/dev/null 2>&1 || stop "the notary profile '$profile' cannot be read; is this Mac unlocked?"
identity=$(security find-identity -v -p codesigning | sed -n 's/.*) \([0-9A-F]\{40\}\) "Developer ID Application.*/\1/p' | head -1)
[ -n "$identity" ] || stop "no Developer ID Application certificate"
[ -s "$key" ] && [ -s "$key.pub" ] || stop "no key for updates at $key and $key.pub"
[ "$(cat "$key.pub")" = "$(node -p 'require("./app/tauri.conf.json").plugins.updater.pubkey')" ] || stop "the key for updates is not the one in app/tauri.conf.json"

out=target/release-$version-$run
[ ! -e "$out" ] || stop "$out exists already"
mkdir -p "$out/disk" "$out/files"
gh run download "$run" --dir "$out/built"
tar -xzf "$out/built/bellboard-macOS/Bellboard-unsigned.tar.gz" -C "$out/disk"
cp "$out"/built/bellboard-Windows/release/bundle/nsis/*.exe "$out/files/Bellboard-Windows-Setup.exe"
app="$out/disk/Bellboard.app"
dmg="$out/files/Bellboard-macOS.dmg"
[ "$(defaults read "$PWD/$app/Contents/Info" CFBundleShortVersionString)" = "$version" ] || stop "the app is not version $version"

codesign --force --options runtime --timestamp --entitlements app/Entitlements.plist --sign "$identity" "$app"
codesign --verify --deep --strict "$app"
ln -s /Applications "$out/disk/Applications"
hdiutil create -quiet -volname "Bellboard" -srcfolder "$out/disk" -fs HFS+ -format UDZO "$dmg"
codesign --timestamp --sign "$identity" "$dmg"
xcrun notarytool submit "$dmg" --keychain-profile "$profile" --wait
xcrun stapler staple "$dmg"

# What a stranger's Mac will say about it.
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature -vv "$dmg"
spctl --assess --type execute -vv "$app"

# What an installed app takes when it updates itself. The Mac's hidden "._" files must stay out:
# the updater refuses an archive that has them.
xcrun stapler staple "$app"
update="$out/files/Bellboard-macOS.app.tar.gz"
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata -czf "$update" -C "$out/disk" Bellboard.app
# (The Mac's tar does not list them, so something else has to look.)
python3 -I -c 'import sys, tarfile; sys.exit(any("/._" in "/" + name for name in tarfile.open(sys.argv[1]).getnames()))' "$update" || stop "hidden files in $update"
for file in "$update" "$out/files/Bellboard-Windows-Setup.exe"; do
  sign "$file"
  mv "$file.sig" "$out/"
done

(cd "$out/files" && shasum -a 256 Bellboard-* > SHA256SUMS.txt)
awk -v v="## $version" '$0 == v { on = 1; next } /^## / { on = 0 } on' CHANGELOG.md > "$out/notes.md"
node scripts/latest.mjs "$version" "$out" > "$out/files/latest.json"
gh release create "v$version" --draft --target "$commit" --title "Bellboard $version" --notes-file "$out/notes.md" "$out"/files/*
echo "Look at the draft, then: gh release edit v$version --draft=false --latest"
echo "Once it is public: bring README.md up to what was released, and AGENTS.md up to the code (AGENTS.md, Commits and releases)."
