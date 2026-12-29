# Einen KI-Assistenten an DJ HADES anschließen

[Handbuch](HANDBUCH.md) · [Erste Schritte](ERSTE-SCHRITTE.md) · [English](AGENT.md)

DJ HADES ist ein kostenloses Programm, mit dem man Beats baut, auflegt und Audio schneidet. Wenn du magst, hilft dir ein KI-Assistent
dabei: Er sieht, was gerade läuft, ändert Noten in deinem Stück, sucht Titel, mischt, schneidet und gibt Dateien aus. Du redest mit ihm
in seinem eigenen Programm, und in DJ HADES siehst und hörst du sofort, was er tut.

Die Verbindung ist `hades-mcp`, ein kleines Programm, das DJ HADES beiliegt (unter Windows `hades-mcp.exe`). Es spricht MCP, das Model
Context Protocol, mit dem Assistenten andere Programme bedienen. Du trägst es einmal ein, danach startet dein Assistent es selbst.

**Du brauchst** DJ HADES auf demselben Rechner und einen Assistenten, der dort Programme starten darf, zum Beispiel Claude Code, Codex
oder Claude Desktop. Einer, der nur auf einer Webseite läuft, kommt nicht heran.

**Das solltest du wissen:** Der Anbieter deines Assistenten sieht, was der Assistent abfragt, etwa Titel, Noten und Dateipfade, in denen
oft dein Benutzername steht. Tondateien gibt `hades-mcp` nicht heraus, nur Text und Zahlen. Und der Assistent hört nicht, er misst: Ob
es gut klingt, sagt nur dein Ohr.

## Was du sagen kannst

| Du sagst | Er tut |
|---|---|
| „Was läuft gerade, und wie laut ist es?“ | nachsehen und messen, ohne etwas anzufassen |
| „Mach den Bass hier dichter.“ | genau die Takte ändern, die du im Studio markiert hast; **Strg + Z** (am Mac ⌘ + Z) nimmt es zurück |
| „Nimm das wieder raus.“ | seine letzte Änderung zurücknehmen, deine bleiben |
| „Bau mir einen geraden Beat bei 128: harte Kick, Clap auf zwei und vier, offene Hat dazwischen.“ | Klänge wählen, Noten schreiben, starten |
| „Hol zurück, wie es vor einer halben Minute klang.“ | Noten, Klang und Mischung von damals, soweit er da schon verbunden war |
| „Such etwas um 128 BPM, das zu Deck A passt, leg es auf B und blende in acht Takten hinüber.“ | suchen, laden, angleichen, den Crossfader fahren |
| „Schau dir diesen Titel an: Tempo, Tonart, wie laut, und wo sitzt der Drop?“ | die Datei messen und die Stellen nennen |
| „Nimm die nächsten acht Takte auf und leg mir die Kick daraus auf eine Spur.“ | aufnehmen, an den Schlägen teilen, als Klang auflegen |
| „Bring die Stimme auf A-Moll und zieh die dritte Silbe auf E.“ | eine neue Datei formen; deine Aufnahme bleibt |
| „Rechne das Stück als Datei in meine Bibliothek.“ | eine WAV schreiben, die du behältst |

## Was er darf, bestimmst du

Beim Eintragen gibst du ihm Rechte. **Ohne Angabe darf er nur lesen.** Fehlt ihm eines, sagt er es in einem Satz, und es geschieht nichts.

| Recht | Damit darf er |
|---|---|
| `lesen` | sehen und messen, was läuft; Projekte, Noten und Bibliothek ansehen |
| `analysieren` | Audiodateien untersuchen, Vorschläge rechnen, Gesang umformen; deine Dateien bleiben dabei, wie sie sind |
| `bearbeiten` | in Projekte schreiben: Noten, Klänge, Schnitt; Titel bewerten und Listen anlegen |
| `exportieren` | Dateien rechnen und ein ganzes Projekt als Text herausgeben |
| `spielen` | alles, was man hört: Decks, Mixer, Effekte, Klänge, Start und Stopp |
| `aufnehmen` | eine Aufnahme starten, auch vom Mikrofon, und seine eigene beenden |
| `system` | Geräte ansehen, das Mikrofon wählen, Ordner in die Bibliothek einlesen, die Mixereinstellungen sichern |

Zum Kennenlernen reicht `lesen`, zum Mitarbeiten passt `lesen,analysieren,bearbeiten,spielen`. Den Rest gibst du dazu, wenn du ihn brauchst.

**Diese Grenzen hält `hades-mcp` auch mit allen Rechten ein:**

- **Lautstärke.** Summe, Fader und Spuren stellt er höchstens auf 0 dB, den Trim und einen Clip im Schnitt auf +6 dB; der EQ senkt nur ab.
  Echo und Hall mischt er höchstens zur Hälfte dazu, den Verzerrer bis 80 %. Kopfhörer, Booth (die Box neben dir) und das Mithören des Mikrofons dreht er
  höchstens bis −6 dB auf. Verlangt er mehr, lehnt `hades-mcp` ab, und nichts ändert sich.
- **Löschen und Ersetzen.** Was dir etwas wegnimmt oder die Tonausgabe umstellt, läuft über ein einziges Werkzeug: `ueberschreiben`
  hat 49 Aktionen, zum Beispiel ein ganzes Muster leeren, eine Playlist löschen, das Ausgabegerät wechseln, den Schutz der Summe lockern oder DJ HADES beenden. Es ist
  so gekennzeichnet, dass ein aktuelles Claude Code jedes Mal nachfragt, auch wenn du sonst alles erlaubt hast. Andere Programme kennen das
  Zeichen vielleicht nicht; stell dort für `ueberschreiben` selbst eine Rückfrage ein.
- **Aufnahmen.** Deine beendet er nur über diese Rückfrage. Den Ton anderer Programme aufnehmen kannst nur du, mit einem Klick.

Rechte und Grenzen gelten für den Weg über `hades-mcp`. Darf dein Assistent auf deinem Rechner auch andere Befehle ausführen, wie es
Claude Code und Codex können, hält ihn dort nur auf, was du in seinem eigenen Programm erlaubst.

## Anschließen

Die Beispiele nehmen an, dass das Paket unter `C:\DJ HADES` liegt. Setz deinen Ordner ein. Hat ein Assistent DJ HADES nach [AGENTS.md](../AGENTS.md)
eingerichtet, liegt es unter `%LOCALAPPDATA%\Programs\DJ HADES`, unter Linux in `~/.local/opt/DJ HADES`. Unter Mac und Linux heißt das Programm
`hades-mcp`, ohne `.exe`. Am Mac steckt es in der App: `/Applications/DJ HADES.app/Contents/MacOS/hades-mcp`. Starte DJ HADES, trag den Server ein, starte den Assistenten neu und frag: „Was läuft gerade in DJ HADES?“

### Claude Code

Eine Zeile im Terminal, danach gilt es in jedem Ordner:

```text
claude mcp add --scope user hades -- "C:\DJ HADES\hades-mcp.exe" --rechte "lesen,analysieren,bearbeiten,spielen"
```

Soll es nur in einem Ordner gelten, leg dort stattdessen die Datei `.mcp.json` an. Claude Code fragt dann einmal, ob es sie benutzen darf:

```json
{
  "mcpServers": {
    "hades": {
      "command": "C:\\DJ HADES\\hades-mcp.exe",
      "args": ["--rechte", "lesen,analysieren,bearbeiten,spielen"]
    }
  }
}
```

`/mcp` zeigt, ob er verbunden ist. Trennen: `claude mcp remove hades`, oder die Datei löschen.

### Codex

Häng das an die Datei `config.toml` im Ordner `.codex` deines Benutzerordners an; sie gilt im Terminal, im Editor und in der App:

```toml
[mcp_servers.hades]
command = 'C:\DJ HADES\hades-mcp.exe'
args = ["--rechte", "lesen,analysieren,bearbeiten,spielen"]

[mcp_servers.hades.tools.ueberschreiben]
approval_mode = "prompt"
```

Die letzten zwei Zeilen lassen Codex vor jedem Löschen und Ersetzen fragen. `/mcp` zeigt den Server. Trennen: `codex mcp remove hades`.

### Ein anderes Programm

Such in seinen Einstellungen nach „MCP“ und leg einen Server an, der auf deinem Rechner startet („stdio“, „lokal“ oder „Befehl“). Der
Befehl ist der ganze Pfad zu `hades-mcp`; eine Adresse oder einen Schlüssel braucht es nicht. Viele Programme lesen diesen Block, zum
Beispiel Claude Desktop (Einstellungen, „Developer“, „Edit Config“). Einen Windows-Pfad schreibst du darin wie oben, mit `\\` statt `\`:

```json
{
  "mcpServers": {
    "hades": {
      "command": "/Pfad/zu/DJ HADES/hades-mcp",
      "args": ["--rechte", "lesen"]
    }
  }
}
```

### Alle Argumente, jedes ein eigener Eintrag in `args`

| Argument | Wofür | Ohne Angabe |
|---|---|---|
| `--rechte LISTE` | was er darf, mit Komma getrennt | `lesen` |
| `--engine ADRESSE` | wo DJ HADES läuft, falls es mit `HADES_ADDR` eine andere Adresse bekommen hat | `127.0.0.1:7788` |
| `--beobachten` | strenges Zusehen: Er kann sich Ereignisse melden lassen, aber nichts auslösen; nur mit dem Recht `lesen` | aus |
| `--sitzung NUMMER` | ein eigener Verlauf für Rückgängig; arbeiten zwei Assistenten zugleich, gib jedem eine andere Zahl | immer dieselbe Zahl |
| `--token WERT` | Zugangsmarke von Hand; normal holt `hades-mcp` sie selbst | selbst geholt |

## Wenn er sich nicht verbindet

| Was du siehst | Was hilft |
|---|---|
| „Failed to connect“, oder der Server startet nicht | Stimmt der Pfad? In PowerShell muss `& "C:\DJ HADES\hades-mcp.exe" --hilfe` die Argumente zeigen, am Mac `"/Applications/DJ HADES.app/Contents/MacOS/hades-mcp" --hilfe`, unter Linux `./hades-mcp --hilfe` im Ordner. Hält der Mac es dabei auf: Systemeinstellungen, Datenschutz & Sicherheit, „Dennoch öffnen“ |
| „Unbekanntes Recht“ oder „Unbekanntes Argument“ | ein Tippfehler; die Rechte stehen als ein Stück in Anführungszeichen |
| „Läuft DJ HADES?“ | DJ HADES ist nicht offen. Starte es und frag noch einmal, `hades-mcp` verbindet sich von selbst |
| „Diese Sitzung darf nicht …“ | Es fehlt ein Recht: im Eintrag ergänzen, den Assistenten neu starten |
| „… müssen aus demselben Stand kommen“, oder er kennt ein Werkzeug nicht | Nach einer neuen Fassung den Pfad im Eintrag anpassen und den Assistenten neu starten |

## Alle 62 Werkzeuge

Du musst sie nicht kennen, der Assistent wählt selbst. Daneben steht, welches Recht er dafür braucht.

| Werkzeug | Was es tut | Recht |
|---|---|---|
| **Sehen und messen** | | |
| `zustand` | zeigt Decks, Mixer, Studio, Aufnahme und Geräte, wie sie gerade stehen | `lesen` |
| `hoeren` | misst Lautheit, Spitze, Bänder und Stereobild der Summe | `lesen` |
| `verlauf` | nennt, was zuletzt geschah und wer es war | `lesen` |
| `deck_verlauf` | zeigt den Titel auf einem Deck in Abschnitten, samt Stelle und Beatgrid | `lesen` |
| `job_status` | sagt, wie weit ein längerer Auftrag ist und was herauskam | `lesen` |
| `job_abbrechen` | hält einen eigenen Auftrag an | `analysieren`, `spielen` oder `exportieren` |
| **Dein Stück im Studio** | | |
| `projekt_kontext` | sagt, was in welchem Fenster offen und gewählt ist | `lesen` |
| `projekt_uebersicht` | listet Projekte und ihre Muster | `lesen` |
| `sequenzer_lesen` | liest die markierten Takte Spur für Spur | `lesen` |
| `sequenzer_muster` | ändert genau diese Takte | `spielen` oder `bearbeiten` |
| `sequenzer_klang` | wählt Klänge und stellt Regler, Pegel und Mischung, live | `spielen` |
| `sequenzer_transport` | startet, hält an, stellt das Tempo | `spielen` |
| `sequenzer_stimme_waehlen` | wählt im Studio eine Spur aus | `spielen` |
| `sequenzer_projekt` | öffnet, spielt und sichert Projekte, auch als neue Fassung oder Hörprobe | `lesen`; sichern `bearbeiten`, starten `spielen`, Hörprobe `exportieren` |
| `sequenzer_noten` | setzt, verschiebt und löscht einzelne Noten | `bearbeiten` |
| `noten_lesen` | liest alle Noten eines Musters | `lesen` |
| `projekt_transaktion` | macht mehrere Änderungen an einem Projekt in einem Schritt | `bearbeiten` |
| `beatgeraet` | legt Geräte an, stellt ihre Regler und Schritte | `lesen`, ändern `bearbeiten` |
| `instrument_beschreiben` | nennt die Regler eines Klangs mit Bereich und Wert | `lesen` |
| `quantisierung_vorschlagen` | rechnet vor, welche Noten ins Raster rücken würden | `analysieren` |
| `quantisierung_anwenden` | schreibt diesen Vorschlag | `bearbeiten` |
| `rueckgaengig` | nimmt seinen letzten Schritt zurück oder holt einen früheren Moment | `bearbeiten` |
| `projekt_ausgeben` | gibt ein ganzes Projekt als Text heraus | `exportieren` |
| **Beats** | | |
| `beat_verstehen` | beschreibt den Beat im 16-Schritt-Raster: Klänge, Schläge, Dichte, Swing; das offene Stück liest `sequenzer_lesen` | `lesen` |
| `beat_formen` | stellt im 16-Schritt-Raster Swing, schnelle Wiederholungen eines Schlags, Filter und Spielweise der Stimmen | `spielen` |
| `beat_spielen` | spielt eine kurze Phrase vor | `spielen` |
| `beat_sample` | legt eine Datei, Aufnahme oder ihre einzelnen Schläge auf Stimmen des 16-Schritt-Rasters | `spielen` |
| `beat_sichern` | sichert ein Muster unter neuem Namen | `bearbeiten` |
| `beat_rendern` | rechnet Muster oder Stück als WAV oder als einzelne Spuren | `exportieren` |
| `griff_halten` | hält einen Live-Effekt oder den Drop im Takt | `spielen` |
| **Auflegen und mischen** | | |
| `bibliothek_suchen` | sucht nach Tempo, Tonart, Sternen und Wörtern | `lesen` |
| `deck_laden` | lädt einen Titel auf ein Deck oder nimmt ihn herunter | `spielen` |
| `deck_steuern` | spielt, springt, setzt Schleifen und freie Hotcues | `spielen` |
| `deck_tempo_sync` | stellt Tempo, Key-Lock und Sync | `spielen` |
| `mixer_setzen` | stellt Fader, Trim, EQ, Filter und Crossfader | `spielen` |
| `uebergang` | fährt einen Regler über Takte oder Sekunden | `spielen` |
| `effekt_setzen` | schaltet Echo oder Hall, für alles oder ein Deck | `spielen` |
| `pult_einrichten` | stellt die Zahl der Decks, Crossfader-Kurve und Filterart | `spielen` |
| `monitor_setzen` | stellt Kopfhörer und Booth | `spielen` |
| `master_kette` | formt und schützt die Summe | `spielen` |
| `sequenzer_uebergeben` | legt das Stück oder einzelne Spuren auf ein Deck | `lesen`, starten `spielen` |
| `deckplan` | legt mehrere Quellen auf Decks und startet sie zusammen | `lesen`, starten `spielen` |
| **Dateien untersuchen** | | |
| `aufnahmen_finden` | listet deine Aufnahmen | `lesen` |
| `datei_untersuchen` | misst Dauer, Lautheit, Tempo, Tonart und Verlauf | `analysieren` |
| `einsaetze` | findet die Schläge mit ihren Zeiten | `analysieren` |
| `noten_aus_audio` | liest die Töne einer einstimmigen Linie | `analysieren` |
| `spektrum` | zeigt, wo die Energie sitzt und wann | `analysieren` |
| `stelle_genau` | sieht sich die Welle um eine Stelle an | `analysieren` |
| `dateien_vergleichen` | vergleicht zwei Dateien oder Stellen | `analysieren` |
| `analyse_starten` | misst Lautheit und Spitze gegen ein Ziel | `analysieren` |
| `quellen_trennen` | trennt gehaltene Töne von Schlägen; in vier Instrumente nur mit einem Zusatzmodell, das nicht beiliegt | `analysieren` |
| **Schneiden** | | |
| `schnitt_lesen` | liest Spuren, Clips und Marken | `lesen` |
| `schnitt_bearbeiten` | legt, teilt, kürzt und verschiebt Clips, stellt Pegel, Effekte und Automation | `bearbeiten` |
| `schnitt_abspielen` | spielt die Fläche ab | `spielen` |
| `schnitt_export` | schreibt Mix und Einzelspuren als WAV oder FLAC | `exportieren` |
| `schnitt_material` | formt Gesang um oder dämpft ein Störgeräusch, immer als neue Datei | `analysieren` |
| **Bibliothek, Aufnahme, Geräte** | | |
| `bibliothek_blaettern` | blättert durch Titel, Playlists und Schlagworte | `lesen` |
| `bibliothek_pflegen` | bewertet, färbt, verschlagwortet, legt Playlists an | `bearbeiten` |
| `bibliothek_analyse` | misst Tempo und Tonart vieler Titel | `analysieren` |
| `aufnahme` | nimmt auf und setzt Marken | `aufnehmen` |
| `geraete_system` | zeigt Geräte, wählt das Mikrofon, liest Ordner ein | `system` |
| **Löschen und ersetzen** | | |
| `ueberschreiben` | alles, was dir etwas wegnimmt oder die Ausgabe umstellt, mit Rückfrage | `bearbeiten` und `spielen`; für Geräte und gesicherte Mixereinstellungen auch `system`, für deine Aufnahme auch `aufnehmen` |

Dazu kommen vier geführte Abläufe: `beobachten`, `datei-analysieren`, `beat-nachbauen` und `schnitt-exportieren`. In Claude Code tippst du
dafür zum Beispiel `/mcp__hades__datei-analysieren` und dahinter den Pfad der Datei.
