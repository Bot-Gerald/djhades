# Die Webseite

Ein Ordner aus lauter Dateien. Der Server liefert sie nur aus; Ton und Bilder rechnet der Browser des Besuchers.

## Ansehen

`node webseite/ansehen.mjs` rufen und die genannte Adresse öffnen. Als bloße Datei geöffnet spielt die Seite nicht: Der Ton braucht eine Adresse.

## Bauen

Einmal vorbereiten (Rust, Node ab 24, Python ab 3.12):

```text
rustup target add wasm32-unknown-unknown
python -I webseite/klangbaenke.py <Ordner klangbaenke> webseite/baenke   # kleine Klangbänke, rund 25 s
```

Den Ordner `klangbaenke` gibt es als `DJ-HADES-Klangbaenke.zip` bei der [neuesten Veröffentlichung](https://github.com/Bot-Gerald/djhades/releases/latest).

Danach:

```text
node webseite/kern/bauen.mjs                 # der Rechenkern, rund 30 s (nach Änderungen an den Geräten)
node webseite/ton.mjs                        # die sechs Tracks als Tondateien, rund eine Viertelstunde (nur wenn sich einer ändert)
node webseite/bauen.mjs                      # die Seite nach webseite/fertig, wenige Sekunden
```

`ton.mjs` rechnet die Tracks aus den Startprojekten. Gibt es eine fertige Aufnahme, nimmt es die: `webseite/meister.json` nennt je Track den Pfad der WAV,
zum Beispiel `{ "hades110": "D:/Musik/Hades110.wav" }`. Die Datei bleibt auf deinem Rechner. Alle Tracks kommen auf dieselbe Lautheit.

## Online stellen

1. `webseite/angaben.vorlage.json` als `angaben.json` daneben kopieren, Name, Anschrift und E-Mail eintragen, neu bauen. Die Datei bleibt auf deinem Rechner.
2. Den **Inhalt** von `webseite/fertig` in den Hauptordner der Domain laden, samt der `.htaccess`-Dateien.
3. Die Domain muss auf den Server zeigen (A-Eintrag, mit und ohne `www`) und braucht **https**, am besten mit Umleitung von http. Ohne https gibt es im Browser weder die Geräte noch das Mikrofon.
4. **Steht der Server bei einem Anbieter,** ihn in `angaben.json` unter `hoster` nennen, neu bauen und bei ihm den Vertrag zur Auftragsverarbeitung bestätigen (Art. 28 DSGVO).
   Im Datenschutz steht, dass Zugriffe kurz gespeichert werden können. Wer den Server selbst betreibt, kann das abschalten: nginx `access_log off;`, Apache: die Zeile
   `CustomLog` für diese Domain streichen.

Ein eigener Rechner, eine Datenbank oder eine Programmiersprache auf dem Server ist nicht nötig. `.htaccess` gilt für Apache. Bei anderen Servern bekommen die
HTML-Dateien `Cache-Control: no-cache`; alles in `v-…`, `klang-…` und `ton-…` darf unbegrenzt liegen bleiben.

Eine neue Fassung bringt einen neuen Ordner `v-…` mit. Lade erst die Ordner hoch, dann die HTML-Dateien. Den alten kannst du nach einem Tag löschen: Wer die Seite
noch offen hat, benutzt ihn bis dahin.

Erscheint ein Stück bei einem Musikdienst, bekommt es einen Eintrag in `hoeren.json`. Nach dem nächsten Bau stehen statt „Bald bei Spotify & Co.“ die Links.

## Was wo liegt

| Ort | Inhalt |
|---|---|
| `seite/vorlage.html` | die Seite, beide Sprachen in einer Datei: `[[deutsch\|\|englisch]]` |
| `seite/seite.js`, `spieler.js` | Musik, Sprache, hell und dunkel; der Ton |
| `seite/studio/` | das Blatt, in dem man ein Gerät spielt; `band.js` sagt, wer in welchem Track was spielt |
| `seite/ersatz/` | zwei Module, die im Programm mit der Engine sprechen |
| `seite/bild/` | Cover, Noten, Zeichen; die Programmbilder kommen aus der Doku |
| `kern/` | die Geräte in Rust, eingebunden aus `engine/src`, dazu ein kleiner Sequenzer |
| `stuecke.mjs` | macht aus den Startprojekten kleine Dateien für den Browser |
| `bauen.mjs`, `ansehen.mjs` | setzt alles zusammen; ein kleiner Server nur für diesen Rechner |
| `fertig/`, `baenke/`, `ton/` | gerechnet, nicht versioniert |
