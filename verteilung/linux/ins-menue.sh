#!/bin/sh
# Trägt DJ HADES ins Anwendungsmenü ein, nur für diesen Benutzer und ohne Verwalterrechte. Zurück: ./ins-menue.sh weg
set -eu
hier=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
teilen="${XDG_DATA_HOME:-$HOME/.local/share}"
eintrag="$teilen/applications/dj-hades.desktop"
symbol="$teilen/icons/hicolor/256x256/apps/dj-hades.png"

if [ "${1:-}" = weg ]; then
    rm -f "$eintrag" "$symbol"
    echo "Der Menüeintrag ist weg. Deine Stücke unter $teilen/dj-hades bleiben."
    exit 0
fi
# In der Exec-Zeile haben diese Zeichen eine eigene Bedeutung.
case "$hier" in
    *[\"\\\$\`%]*) echo "Der Ordnername enthält ein Zeichen, das im Menü nicht geht (\" \\ \$ \` %): $hier"; exit 1 ;;
esac
mkdir -p "$(dirname "$eintrag")" "$(dirname "$symbol")"
cp "$hier/dj-hades.png" "$symbol"
while IFS= read -r zeile; do
    case "$zeile" in
        Exec=*) printf 'Exec="%s/hades-engine"\n' "$hier" ;; # in Anführungszeichen, wegen der Leerzeichen im Ordnernamen
        *) printf '%s\n' "$zeile" ;;
    esac
done < "$hier/dj-hades.desktop" > "$eintrag"
echo "DJ HADES steht jetzt im Anwendungsmenü. Wird der Ordner verschoben, dieses Skript noch einmal starten."
