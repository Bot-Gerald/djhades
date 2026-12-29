# Bau es dir um

[Zurück zur Startseite](../README.de.md) · [Handbuch](HANDBUCH.md) · [English](MAKE-IT-YOURS.md)

DJ HADES gehört auch dir. Ändere, was du willst, bau Neues dazu, wirf weg, was du nicht brauchst. Du musst niemanden fragen
und nichts zurückgeben.

<table>
  <tr>
    <td width="50%" align="center"><picture><source media="(prefers-reduced-motion: reduce)" srcset="bilder/umbau/lila-de-steht.webp"><img src="bilder/umbau/lila-de.webp" alt="DJ HADES ganz in Lila"></picture><br><b>„Mach alles lila.“</b><br><sub>Eine neue Datei mit zehn Zeilen.</sub></td>
    <td width="50%" align="center"><picture><source media="(prefers-reduced-motion: reduce)" srcset="bilder/umbau/studio-de-steht.webp"><img src="bilder/umbau/studio-de.webp" alt="DJ HADES nur mit dem Studio und vier Reitern"></picture><br><b>„Ich brauche nur das Studio.“</b><br><sub>Pult, Schnitt und sechs Reiter sind weg.</sub></td>
  </tr>
</table>

<p align="center"><sub>Beides ist DJ HADES, wirklich umgebaut, nach den Rezepten dieser Anleitung.</sub></p>

## Mit deinem Coding-Assistenten

Du brauchst einen, der auf deinem Rechner arbeiten darf, zum Beispiel Claude Code oder Codex. Gib ihm diesen Satz:

```text
Hol dir https://github.com/Bot-Gerald/djhades und richte es zum Umbauen ein.
Deine Anleitung steht dort in docs/INSIDE.md. Danach sage ich dir, was ich anders haben will.
```

Und dann sag es ihm einfach:

- „Mach alles lila, und die Kick soll weiß sein.“
- „Ich lege nicht auf. Nimm das Pult raus und fang im Studio an.“
- „Leg den Drop auf die Taste N.“
- „Der Hall ist mir zu lang. Mach ihn kürzer.“
- „Bau mir ein Gerät, das nach Regen klingt.“

Gefällt dir etwas nicht, sag „Nimm das zurück“. Er merkt sich jeden Schritt. Und wenn du DJ HADES wie immer startest, hast du sofort wieder das Original.

## Von Hand

**Aussehen und Bedienung** brauchen keinen Bau. Alles, was du siehst, liegt als HTML, CSS und JavaScript im Ordner `ui`.

1. Hol dir den Quelltext, geh in seinen Ordner und leg dort einen leeren Ordner `daten` an.
2. Schließ DJ HADES und starte es mit deinem Ordner `ui`.
3. Ändere eine Datei und drück **F5**. Am Mac öffnest du dafür `http://127.0.0.1:7788` im Browser.

```powershell
# Windows
git clone https://github.com/Bot-Gerald/djhades; cd djhades; mkdir daten
$env:HADES_UI_DIR = "$PWD\ui"; & "$env:LOCALAPPDATA\Programs\DJ HADES\DJ HADES.exe"
```
```sh
# Mac. Unter Linux liegt das Programm dort, wo du es ausgepackt hast.
git clone https://github.com/Bot-Gerald/djhades && cd djhades && mkdir daten
HADES_UI_DIR="$PWD/ui" "/Applications/DJ HADES.app/Contents/MacOS/hades-engine"
```

Liegt dein Programm woanders, setz seinen Ort ein.

**Klang und Geräte** sind in Rust geschrieben. Wie du sie baust, steht auf der [Startseite](../README.de.md#gut-zu-wissen) unter „Selbst bauen“.

Die Landkarte des Quelltexts und die Rezepte für Farben, Tasten, Texte, Klänge, Geräte und Effekte findest du in [INSIDE.md](INSIDE.md), auf Englisch.

## Deine Stücke bleiben heil

Dafür ist der leere Ordner `daten` da: Startest du aus dem Quellordner, hat deine Fassung eigene Stücke, eine eigene Bibliothek und eigene Einstellungen, und
deine echten bleiben unberührt. Willst du ein Stück mitnehmen, kopier seine Datei aus `daten/projekte`.

## Was du darfst

| Du willst | Darfst du? |
|---|---|
| für dich ändern, löschen, Neues bauen | Ja, alles. |
| damit Musik machen und verkaufen | Ja. |
| deine Fassung verschenken oder verkaufen | Ja, mit eigenem Namen und eigenem Zeichen. |
| deine Änderungen für dich behalten | Ja, solange du die Fassung nicht weitergibst. Gibst du sie weiter, bleiben die geänderten Dateien offen. Ganz neue Dateien darfst du auch dann für dich behalten. |
| die Aufnahmen für Chor und Instrumente benutzen | Ja, sie sind frei ([CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/)). |
| die sechs Stücke mitgeben | Ja, unverändert als Startprojekte, mit [ihrem Text](../ui/startprojekte/LIES-MICH.txt) daneben. Was du Eigenes daraus machst, darfst du veröffentlichen. |
| etwas zurückgeben | Musst du nicht. Willst du es doch: [CONTRIBUTING.md](../CONTRIBUTING.md) |

Das ist die [Mozilla Public License 2.0](../LICENSE) in einfachen Worten. Es gilt der Text der Lizenz.

## Weitergeben

1. **Eigener Name, eigenes Zeichen.** „DJ HADES“ und der Zweizack bleiben beim Original. „Gebaut aus DJ HADES“ darfst du gern dazuschreiben.
   Auch die Cover, die Figur und der Schein bleiben beim Original.
2. **Sag, wo dein Quelltext liegt,** am einfachsten mit einer eigenen Ablage bei GitHub.
3. **Lass die Lizenz dabei:** `LICENSE` und die letzte Zeile der Startseite.

Dein Assistent findet alle Stellen in [INSIDE.md](INSIDE.md#pass-it-on). Dort steht auch, wie ein fertiges Paket entsteht und wie du neue Fassungen von
DJ HADES übernimmst, ohne deinen Umbau zu verlieren.
