#!/usr/bin/env bash
# Macht aus dem fertigen Mac-Archiv eine App und ein DMG. Läuft nur auf einem Mac und braucht dafür kein Konto bei Apple.
set -euo pipefail

[ "$(uname -s)" = Darwin ] || { echo "Nur auf einem Mac."; exit 1; }
archiv="${1:?Archiv aus paket.mjs fehlt}"
kennung="${KENNUNG:-de.djhades.app}"
signatur="${SIGNATUR:--}"
vorlagen="$(cd "$(dirname "$0")" && pwd)"
stamm="$(cd "$vorlagen/../.." && pwd)"
aus="$(cd "$(dirname "$archiv")" && pwd)"
dmg="$aus/$(basename "$archiv" .tar.gz).dmg"
[ ! -e "$dmg" ] || { echo "$dmg gibt es schon."; exit 1; }
arbeit="$(mktemp -d)"
trap 'rm -rf "$arbeit"' EXIT

# 1. Auspacken und prüfen, solange die Programme noch die aus dem Manifest sind. Beim Unterschreiben ändern sie sich, und die
#    Unterschrift der App deckt auch das Manifest.
tar -xzf "$archiv" -C "$arbeit"
node "$stamm/werkzeuge/paket.mjs" pruefen "$arbeit/DJ HADES"
fassung="$(node -p 'JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).engineVersion ?? ""' "$arbeit/DJ HADES/manifest.json")"
[ -n "$fassung" ] || { echo "Das Manifest nennt keine Fassung: $archiv"; exit 1; }

# 2. Nur Programme nach MacOS, alles andere nach Resources: So verlangt es Apple. Die Engine sucht dort.
app="$arbeit/dmg/DJ HADES.app"
mkdir -p "$app/Contents/MacOS"
mv "$arbeit/DJ HADES/hades-engine" "$arbeit/DJ HADES/hades-mcp" "$app/Contents/MacOS/"
mv "$arbeit/DJ HADES" "$app/Contents/Resources"

# 3. Info.plist und Symbol.
cp "$vorlagen/Info.plist" "$app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string "$kennung" "$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$fassung" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" "$vorlagen/entitlements.plist"
symbol="${SYMBOL:-}"
[ -n "$symbol" ] || [ ! -f "$vorlagen/symbol-1024.png" ] || symbol="$vorlagen/symbol-1024.png"
if [ -z "$symbol" ]; then
    symbol="$arbeit/symbol.png"
    node --input-type=module -e "
        import { readFileSync, writeFileSync } from 'node:fs';
        import { pathToFileURL } from 'node:url';
        const [ico, png, packer] = process.argv.slice(1);
        const { pngAusIco } = await import(pathToFileURL(packer));
        writeFileSync(png, pngAusIco(readFileSync(ico)));
    " "$stamm/ui/bild/hades.ico" "$symbol" "$stamm/werkzeuge/paket.mjs"
    sips -z 1024 1024 "$symbol" >/dev/null
fi
satz="$arbeit/hades.iconset"
mkdir "$satz"
for g in 16 32 128 256 512; do
    sips -z "$g" "$g" "$symbol" --out "$satz/icon_${g}x${g}.png" >/dev/null
    sips -z "$((g * 2))" "$((g * 2))" "$symbol" --out "$satz/icon_${g}x${g}@2x.png" >/dev/null
done
iconutil -c icns "$satz" -o "$app/Contents/Resources/hades.icns"

# 4. Unterschreiben, von innen nach außen. Ohne --options runtime beglaubigt Apple nicht.
zeit=--timestamp
[ "$signatur" != "-" ] || zeit=--timestamp=none
codesign --force --options runtime "$zeit" --sign "$signatur" "$app/Contents/MacOS/hades-mcp"
codesign --force --options runtime "$zeit" --entitlements "$vorlagen/entitlements.plist" --sign "$signatur" "$app"
codesign --verify --strict --verbose=2 "$app"

# 5. DMG mit Verweis auf den Programmordner. Sieht das System den Ordner gerade durch, meldet hdiutil ihn als belegt; dann noch einmal.
ln -s /Applications "$arbeit/dmg/Applications"
cp "$app/Contents/Resources/READ ME - LIES MICH.txt" "$arbeit/dmg/"
for versuch in 1 2 3 4 5; do
    if hdiutil create -volname "DJ HADES" -srcfolder "$arbeit/dmg" -format UDZO "$dmg"; then break; fi
    [ "$versuch" -lt 5 ] || exit 1
    rm -f "$dmg"
    sleep 5
done

# 6. Beglaubigen: Apple prüft das DMG samt Inhalt, danach haftet der Beleg daran und gilt auch ohne Netz.
if [ "$signatur" != "-" ]; then
    codesign --force --timestamp --sign "$signatur" "$dmg"
    if [ -n "${BEGLAUBIGUNG:-}" ]; then
        xcrun notarytool submit "$dmg" --keychain-profile "$BEGLAUBIGUNG" --wait
        xcrun stapler staple "$dmg"
        spctl --assess --type open --context context:primary-signature --verbose "$dmg"
    fi
fi
(cd "$aus" && shasum -a 256 "$(basename "$dmg")" >> SHA256SUMS.txt)
ls -lh "$dmg"
