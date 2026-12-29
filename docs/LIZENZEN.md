# Lizenzen

This list is also available in [English](LICENSES.md).

Was in DJ HADES von anderen stammt, unter welcher Lizenz es steht und was daraus folgt.
Stand 26.12.2026, erhoben aus `Cargo.lock` und den Paketdaten der Crates. Das ist eine
sorgfältige Aufstellung, kein Rechtsrat.

---

## Die Weboberfläche: keine fremde Bibliothek

`ui/` enthält **keine** fremde Bibliothek, kein `package.json`, keinen Bundler
und lädt nichts von einer fremden Adresse. Bis auf zwei kleine gemeinfreie Rechnungen
(Farbraum OKLab und Zufallsgenerator Mulberry32, beide unten genannt) ist alles darin selbst geschrieben: Regler, Wellenform, Pegelanzeige,
Zustandsverwaltung und auch die Streuung hinter Körnung, Funken und Rauschen.

## Die Engine: 186 fremde Crates

So viele fremde Rust-Pakete („Crates“) nennt `Cargo.lock`. Gebaut wird je System nur ein Teil davon:

| System | Crates im Bau |
|---|---|
| Windows (x86_64) | 123 |
| macOS (aarch64) | 122 |
| Linux (x86_64) | 113 |

### Direkt eingebunden

| Crate | Version | Lizenz | Zweck |
|---|---|---|---|
| `axum` | 0.8.9 | MIT | HTTP- und WebSocket-Server |
| `block2` | 0.6.2 | MIT | nur Mac: Rückrufe, mit denen AppKit und WebKit antworten; `cpal` bringt es ohnehin mit |
| `cpal` | 0.18.2 | Apache-2.0 | Geräteliste, Mikrofon, Kopfhörer- und Booth-Ausgang über WASAPI; für den Hauptausgang unter Windows nur der Ersatzweg |
| `dispatch2` | 0.3.1 | Zlib OR Apache-2.0 OR MIT | nur Mac: gibt Aufgaben an den Hauptthread; `cpal` bringt es ohnehin mit |
| `flac-codec` | 1.3.3 | MIT/Apache-2.0 — **genommen unter MIT** | FLAC-Encoder für den Export |
| `http-body` | 1.1.0 | MIT | der Typ, in dem der Dateidienst eine lange Datei stückweise hinausgibt; `axum` bringt ihn ohnehin mit |
| `libc` | 0.2.189 | MIT OR Apache-2.0 | nur Mac und Linux: freier Platz, Arbeitsspeicher und Datenträgerart; `tokio` bringt es ohnehin mit |
| `log` | 0.4.34 | MIT OR Apache-2.0 | nimmt Meldungen anderer Crates (`cpal`, `symphonia`) für das eigene Protokoll an; ohnehin dabei |
| `objc2` | 0.6.4 | MIT | nur Mac: die Brücke zu Objective-C; auch die Tonausgabe benutzt sie |
| `objc2-app-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | nur Mac: Fenster, Menüleiste, Meldungen, Fenster zum Öffnen und Sichern |
| `objc2-foundation` | 0.3.2 | MIT | nur Mac: Texte, Adressen und Listen von macOS; `cpal` bringt es ohnehin mit |
| `objc2-web-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | nur Mac: das eigene Fenster, WebKit zeigt die Oberfläche |
| `rtrb` | 0.4.0 | MIT OR Apache-2.0 | lock-freier Ringbuffer zum Audio-Thread |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | Serialisierung der Protokollnachrichten |
| `serde_json` | 1.0.151 | MIT OR Apache-2.0 | JSON für Protokoll und Beilagen |
| `symphonia` | 0.6.1 | MPL-2.0 | Decoder für MP3, WAV, FLAC, OGG, AAC (nur AAC-LC, ein oder zwei Kanäle), ALAC |
| `thiserror` | 2.0.20 | MIT OR Apache-2.0 | Fehlertypen in den Fachmodulen |
| `tokio` | 1.53.1 | MIT | asynchrone Laufzeit unter dem Server |
| `tracing` | 0.1.44 | MIT | die Aufrufe `info!`, `warn!` und so weiter; `axum` bringt es ohnehin mit |
| `tungstenite` | 0.29.0 (exakt festgelegt, `=0.29.0`) | MIT OR Apache-2.0 | WebSocket-Client des MCP-Adapters `hades-mcp`; synchron, ohne `tokio` |
| `webview2-com` | 0.39.1 | MIT | nur Windows: das eigene Fenster, WebView2 zeigt die Oberfläche |
| `windows` | 0.62.2 | MIT OR Apache-2.0 | nur Windows: Tonausgang, Fenster und Bildschirmskalierung, Fenster zum Speichern und Öffnen, Dateisystem, Arbeitsspeicher, Stromlage und Prozesszahlen |

### Fest eingebunden, aber in keinem Lockfile

`cargo metadata` sieht nur Crates und ihre eigenen Lizenzdateien. Drei fremde Teile stecken trotzdem fest in den Programmen, und
ihre Texte gehen mit jedem Paket mit:

| Fremdteil | Fassung | Lizenz | Wozu | Text im Paket |
|---|---|---|---|---|
| WebView2-Lader von Microsoft (`WebView2LoaderStatic.lib`), kommt fertig mit `webview2-com-sys` 0.39.1 | SDK 1.0.3800.47 | BSD-artig, drei Bedingungen: Hinweis, Bedingungen und Haftungsausschluss gehören in die Unterlagen jeder Weitergabe, und mit dem Namen Microsofts wird nicht geworben | nur Windows: findet und öffnet die WebView2-Laufzeit für das eigene Fenster | [LICENSE.txt](lizenztexte/fremdteile/webview2-sdk-1.0.3800.47/LICENSE.txt), [NOTICE.txt](lizenztexte/fremdteile/webview2-sdk-1.0.3800.47/NOTICE.txt) |
| Rust-Standardbibliothek | die des bauenden `rustc` | MIT OR Apache-2.0; ihre eigenen Fremdteile nennt sie einzeln | Grundlage beider Programme | `rust-standardbibliothek/COPYRIGHT-library.html` und fünf Volltexte, beim Paketbau aus der Toolchain kopiert |
| Warteschlange von Dmitry Vyukov, als Quelltext in `futures-channel` (`src/mpsc/queue.rs`), das über `hyper` hereinkommt; die Lizenzdateien des Crates nennen ihn nicht | 2010–2011, in `futures-channel` 0.3.34 | BSD, zwei Bedingungen: Hinweis, Bedingungen und Haftungsausschluss gehören in die Unterlagen jeder Weitergabe | reicht im Server den Inhalt einer Anfrage von der Verbindung an ihren Empfänger | [LICENSE.txt](lizenztexte/fremdteile/vyukov-mpsc/LICENSE.txt) |

Der Text des Laders stammt aus dem offiziellen SDK-Paket genau dieser Fassung; alle sechs Binärdateien darin sind bitgleich
mit denen im Crate. Wird `webview2-com` angehoben, bricht der Paketbau ab, bis Text und Eintrag (Liste `linked` in
`docs/lizenztexte/inventar.json`) zur neuen Fassung passen. Dasselbe gilt für jedes künftige Crate, das eine fertige
Bibliothek mitbringt, und für `futures-channel`: Der Text der Warteschlange ist der Kommentar am Anfang ihrer Quelldatei, ohne die
Kommentarzeichen, und der Paketbau vergleicht diese Datei.

### Verteilung über den ganzen Baum

| Lizenz | Crates |
|---|---|
| MIT OR Apache-2.0 | 97 |
| MIT | 31 |
| MPL-2.0 | 16 |
| Apache-2.0 OR MIT | 8 |
| Zlib OR Apache-2.0 OR MIT | 9 |
| MIT/Apache-2.0 | 5 |
| Unlicense OR MIT | 2 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 3 |
| Apache-2.0 | 2 |
| BSD-2-Clause OR MIT OR Apache-2.0 | 2 |
| BSD-3-Clause OR MIT OR Apache-2.0 | 2 |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | 1 |
| Unlicense/MIT | 2 |
| BSD-2-Clause OR Apache-2.0 OR MIT | 2 |
| Apache-2.0/MIT | 1 |
| MIT AND BSD-3-Clause | 1 |
| Apache-2.0 OR BSL-1.0 | 1 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 1 |

**Kein GPL, kein AGPL, keine proprietäre Lizenz, keine fehlende Angabe.** `r-efi` nennt
`MIT OR Apache-2.0 OR LGPL-2.1-or-later`; das ist eine Wahl, genommen unter MIT, und in keinem der drei Bauten ist es dabei.

### Nur auf dem Mac: die Crates rund um `objc2`

Elf Crates des Mac-Baus (`objc2`, `block2`, `dispatch2` und acht mit dem Anfang `objc2-`) stehen unter MIT beziehungsweise
wahlweise unter Zlib, Apache-2.0 oder MIT; sie sind aus den Bauteilen von Apples Xcode abgeleitet, und ihr Autor schreibt in seiner
`LICENSE.md` über die Xcode-Lizenz: “From reading the license, it is unclear whether distributing derived works such as these crates
are allowed?” Diese Frage ist **nicht abschließend geklärt**. Das Mac-Paket enthält übersetzten Code aus diesen Crates, die Pakete für Windows und Linux nicht
([Wortlaut](lizenztexte/pakete/objc2-0.6.4/LICENSE.md)). WebKit und AppKit selbst gehören zu macOS und werden nie mitgeliefert.

### Nur unter Linux: ALSA

`alsa-sys` (MIT) bindet die Systembibliothek `libasound` an, die unter LGPL-2.1 steht. Sie wird dynamisch gegen die Fassung des
Systems gebunden und nie mitgeliefert.

## Was dafür getan wird

Im Paket liegt neben dem Programm der Ordner `lizenzen/`, in der Mac-App unter `Contents/Resources/`:

```text
lizenzen/LIZENZEN.md                  diese Datei
lizenzen/LICENSES.md                  dieselbe Liste auf Englisch
lizenzen/UEBERSICHT.md                erzeugt: Crate, Fassung, Lizenz, Texte, Weg zum Quelltext
lizenzen/pakete/<crate>-<fassung>/    die Lizenztexte jedes Crates
lizenzen/lizenztexte/                 Fremdteile und Quellen, die kein Lockfile nennt
lizenzen/rust-standardbibliothek/     Nennungen der Standardbibliothek
lizenzen/PRIMAER-NACHTRAG.json        Herkunft und Prüfsummen der nachgetragenen Texte
```

**Der Ordner gehört zu jeder Weitergabe des Programms.** Die Texte kommen aus den Crates selbst. Wo ein Crate keinen mitbringt,
liegt der Text aus seiner Originalablage unter `docs/lizenztexte/`, gebunden an Fassung und Prüfsumme. Fehlt einer oder
ist er verändert, bricht der Paketbau ab; ebenso, sobald eine Lizenz GPL oder AGPL verlangt.

### MIT, BSD, ISC, Zlib, Unicode-3.0, BSL-1.0

Lizenztext und Urheberrechtshinweis mitliefern. `flac-codec` wird unter MIT benutzt; sein Hinweis lautet
„Copyright (c) 2017 Brian Langenberger“.

### Apache-2.0

Zusätzlich die `NOTICE`-Datei mitliefern, falls es eine gibt, und eigene Änderungen kennzeichnen. Keines der Crates
hat eine solche Datei, und an keiner Abhängigkeit wird etwas geändert.

### MPL-2.0

16 Crates stehen unter MPL-2.0:

- `audio_thread_priority`
- `symphonia`
- `symphonia-bundle-flac`
- `symphonia-bundle-mp3`
- `symphonia-codec-aac`
- `symphonia-codec-adpcm`
- `symphonia-codec-alac`
- `symphonia-codec-pcm`
- `symphonia-codec-vorbis`
- `symphonia-common`
- `symphonia-core`
- `symphonia-format-isomp4`
- `symphonia-format-mkv`
- `symphonia-format-ogg`
- `symphonia-format-riff`
- `symphonia-metadata`

MPL-2.0 ist **dateibezogenes** Copyleft: Wer eine ihrer Dateien ändert, muss
diese Datei offenlegen. Auf das eigene Programm färbt sie **nicht** ab.

**Die Regel dazu ist einfach: nicht forken, unverändert benutzen.** Für
unveränderte Crates bleibt nur die Pflicht, Lizenztext und
Quellenhinweis mitzuliefern. Genau das geschieht hier: Die Texte liegen unter `lizenzen/pakete/`, und die Spalte „Quelltext“ in
`lizenzen/UEBERSICHT.md` führt bei jedem Paket zum Quelltext seiner Fassung (Abschnitt 3.2(a) der MPL).

## Fremdes Wissen ohne fremden Code

Manches ist keine Abhängigkeit, sondern eine **Abstimmung**, die von woanders
stammt. Hier steht, woher die Zahlen kommen. Es sind Messwerte, Normwerte und Formeln, keine Aufnahmen und,
bis auf OKLab und Mulberry32 (gemeinfrei), kein fremder Code: Wer ein Stück veröffentlicht, nennt für keine dieser Zeilen
jemanden. Zu den vier Quellen unter MIT liegt der Lizenztext bei; Adresse und Stand der Ablage
nennt `lizenztexte/inventar.json`. Bei Plaits gibt es keine eigene Lizenzdatei, dort ist es der Kopf der benutzten Quelldatei.

Dateien ohne vollen Pfad liegen unter `engine/src/`: `geraete/` in `audio/sequenzer/`, `verstaerker/` in `audio/dsp/`.

| Was | Herkunft | Lizenz | Umgang damit |
|---|---|---|---|
| **Zahlen des Diodenleiter-Vorbilds** — Hochpass 150 Hz im Rückweg der Leiter, Ausgangsanhebung `g = ((k/17 − 1)·r + 1)·(1 + r)` (`k` vor der Multiplikation mit der Resonanz), Hochpässe 44,486 und 24,167 Hz vor und hinter der Leiter, Hüllkurvenversatz 0,32 des Hubs, Untergrenze 200 Hz der Grenzfrequenz, Rechteckform `−tanh(10^(36,9/20)·saw + 4,37)` (daraus der Tastgrad 0,4688) | Robin Schmidt, Open303 (`rosic_TeeBeeFilter.h`, `rosic_Open303.cpp/.h`, `rosic_MipMappedWaveTable.cpp`), github.com/maddanio/open303 | **MIT** ((c) 2009, [Text](lizenztexte/wissen/open303-MIT.txt)) | Zahlen und Formeln nachgeschlagen (`geraete/charon.rs`), **kein Code übernommen**: Die Leiter rechnet eine eigene geschlossene TPT-Lösung (`engine/src/audio/dsp/leiter.rs`), der Hochpass im Rückweg ist in diese Lösung eingerechnet. Nennung hier.  |
| **Freeverb-Abstimmung** — acht Kammfilterlängen (1116…1617), vier Allpasslängen (556, 441, 341, 225), `stereospread` 23, Allpass-Rückkopplung 0,5, `fixedgain` 0,015, `scaleroom` 0,28, `offsetroom` 0,7, `scaledamp` 0,4 | Jezar at Dreampoint, `tuning.h` und `revmodel.cpp` | **Public Domain** | Zahlen an der Quelle nachgeschlagen. Der Code ist **selbst geschrieben** (`engine/src/audio/dsp/hall.rs`). Keine Auflage. |
| **Schlüssel des Inhaltshashs** — die vier Zahlen `0x2d358dccaa6c78a5` bis `0x4d5a2da51de1aa47` (`engine/src/ressourcen/inhaltshash.rs`) | Wang Yi, wyhash `final_version_4_3`, Feld `_wyp`, [github.com/wangyi-fudan/wyhash](https://github.com/wangyi-fudan/wyhash) | **The Unlicense** (gemeinfrei) | Nur die vier Zahlen, an der Quelle verglichen. Die Verkettung ist eigen und trägt darum nicht den Namen wyhash. Keine Auflage. |
| **Mischfaktoren des festen Zufalls** — `0x21f0aaad`, `0x735a2d97` (`verstaerker/lautsprecher.rs`, `geraete/probenspiel.rs`, `ui/js/spureffekt-rechnen.js`) und `0x85ebca6b`, `0xc2b2ae35` (`geraete/bausteine.rs`, `geraete/phlegethon_tafeln.rs`, `projekt/geraete.rs`, `analyze/stimme/kern.rs`, `ui/js/geraet-bild-wellentafel.js`) | Chris Wellons, Liste im README von [hash-prospector](https://github.com/skeeto/hash-prospector); Austin Appleby, Endmischung von [MurmurHash3](https://github.com/aappleby/smhasher) | **The Unlicense**; **Public Domain** (Dateikopf) | Nur die Zahlen. Der Zuwachs `0x9e3779b9` ist der Goldene Schnitt in 32 Bit. Keine Auflage. |
| **Farbraum OKLab** — die Matrizen zwischen linearem sRGB und OKLab, hin und zurück (`ui/js/welle3d-glatt.js`) | Björn Ottosson, [A perceptual color space for image processing](https://bottosson.github.io/posts/oklab/), 2020 | **Public Domain**, wahlweise MIT | Zahlen und Rechenweg nachgeschlagen. Keine Auflage. |
| **Zufallsgenerator Mulberry32** — vier Zeilen in `ui/js/noten-rechnen.js` | Tommy Ettinger, [mulberry32.c](https://gist.github.com/tommyettinger/46a874533244883189143505d203312c), 2017; JavaScript-Fassung von [bryc](https://github.com/bryc/code/blob/master/jshash/PRNGs.md) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | Übernommene Rechnung. Keine Auflage. |
| **Messwerte der geschichteten Sägezähne** im Gerät Makaria — sieben Frequenzversätze, 17 Punkte der Verstimmungskennlinie, Gewichte von Mitte und Seiten (`geraete/elysion.rs`) | Adam Szabo, „How to Emulate the Super Saw“, Bachelorarbeit, KTH Stockholm 2010 (Tab. 1, Tab. 2, Kap. 3.2) | Messwerte aus einer Veröffentlichung, kein Programmcode | Zahlen nachgeschlagen, Rechnung selbst geschrieben. Nennung hier. |
| **Tonprofile für Dur und Moll** — zweimal zwölf Gewichte (`engine/src/analyze/tonart.rs`) | Carol Krumhansl und Edward Kessler 1982, abgeglichen über zwei Sekundärquellen | Messwerte aus einer Veröffentlichung, kein Programmcode | Zahlen nachgeschlagen, Korrelation selbst geschrieben. Nennung hier. |
| **Filterzahlen der Spitzenmessung** — 48 Koeffizienten, vier Phasen zu je zwölf (`audio/truepeak.rs`, `audio/dsp/summenkette.rs`) | [ITU-R BS.1770-5](https://www.itu.int/rec/R-REC-BS.1770/en) (11/2023), Annex 2 | Normwerte, kein Programmcode | Zahl für Zahl mit dem Text der Norm verglichen. Das Filter ist selbst geschrieben. Wer Musik veröffentlicht, nennt dafür niemanden. |
| **Kennlinie der Lautheitsmessung** — zwei Eckfrequenzen, zwei Güten, ein Hub und ein Exponent, aus denen die Tabellen 1 und 2 derselben Norm für jede Abtastrate entstehen (`analyze/lautheit.rs`) | Jan Kokemüller, [libebur128](https://github.com/jiixyj/libebur128) (`ebur128.c`) | **MIT** ((c) 2011, [Text](lizenztexte/wissen/libebur128-MIT.txt)) | Sechs Zahlen und eine Filterformel nachgeschlagen, Rechnung selbst geschrieben. Nennung hier. Wer Musik veröffentlicht, nennt dafür niemanden. |
| **Chorus** — zwei Raten (0,513 und 0,863 Hz) und die Grenzen der Laufzeit (1,66 und 5,35 ms) (`audio/dsp/bewegung.rs`) | Messung an einem alten Synthesizer, [Chorus/README.md](https://raw.githubusercontent.com/pendragon-andyh/Juno60/master/Chorus/README.md) | **MIT** ((c) 2015, [Text](lizenztexte/wissen/juno60-MIT.txt)) | Vier Messwerte nachgeschlagen, kein Code übernommen. Nennung hier. Wer Musik veröffentlicht, nennt dafür niemanden. |
| **Ensemble** — zwei Raten (0,75 und 6,57 Hz) (`audio/dsp/bewegung.rs`) | Emilie Gillet, [ensemble.h](https://raw.githubusercontent.com/pichenettes/eurorack/master/plaits/dsp/fx/ensemble.h) | **MIT** ((c) 2014, [Text](lizenztexte/wissen/plaits-MIT.txt)) | Zwei Zahlen nachgeschlagen, kein Code übernommen. Nennung hier. Wer Musik veröffentlicht, nennt dafür niemanden. |
| **Klangregelung des Verstärkers** — die sechs Koeffizienten der Übertragungsfunktion und die sieben Bauteilwerte der runden Stellung (`audio/dsp/verstaerker/netz.rs`) | David T. Yeh und Julius O. Smith, DAFx-06, Montreal 2006, Gleichung (1) und Bild 1, [yeh06_dafx.pdf](https://ccrma.stanford.edu/~dtyeh/papers/yeh06_dafx.pdf) | Formeln aus einer Veröffentlichung, kein Programmcode | Formeln nachgeschlagen, als drei Einpole nebeneinander selbst gerechnet. Wer Musik veröffentlicht, nennt dafür niemanden. |
| **Formanten von Phlegethon** — die ersten drei Resonanzen von fünf Vokalen, an der Tafel ausgerichtet (`geraete/phlegethon_tafeln.rs`, `ui/js/geraet-bild-wellentafel.js`), und die drei einer Männerstimme auf „a“ im Bild von Kokytos (`ui/js/geraet-bild-kokytos.js`) | Messung von Peterson und Barney 1952 (J. Acoust. Soc. Am. 24, S. 175–184), nachgeschlagen in der [Tafel der Simon Fraser University](https://www.sfu.ca/sonic-studio-webdav/handbook/Formant.html) | Messwerte aus einer Veröffentlichung, kein Programmcode | Zahlen nachgeschlagen, die Wellentafeln selbst gerechnet; vierte Resonanz und Pegel stehen nicht in der Tafel. Wer Musik veröffentlicht, nennt dafür niemanden. |
| **Formanten von „Sprechen“** — je Vokal fünf Mitten, Pegel und Breiten, zusammen 75 Zahlen (`audio/dsp/sprechen.rs`, `ui/js/spureffekt-rechnen.js`) | Tafel der Tenorstimme im [Csound-Handbuch, Anhang D](https://csound.com/docs/manual/MiscFormants.html) | Messwerte aus einem Handbuch, kein Programmcode | Zahl für Zahl mit dem Handbuch verglichen. Filter und Folge sind selbst geschrieben. Wer Musik veröffentlicht, nennt dafür niemanden. |

### Zeitdehnung

Key-Lock rechnet mit WSOLA, selbst geschrieben in `engine/src/audio/dsp/wsola.rs`. Die Abstimmung stammt aus der
TSM-Toolbox von Driedger und Müller, `audiotsm` und einer Zusammenfassung der Universität Umeå: Wissen, kein Code.
Eine fertige Bibliothek steckt nicht darin.

## Was ausdrücklich draußen bleibt

| Was | Warum |
|---|---|
| **Code unter GPL oder AGPL**, auch aus anderen DJ-Programmen | Er würde das ganze Programm unter diese Lizenz stellen. Übernommen wird davon nichts: keine einzelne Funktion, auch nicht übersetzt oder Schritt für Schritt nachgebaut. |
| **Steinberg ASIO-SDK** | Seine Lizenz erlaubt keine beliebige Weitergabe. ASIO ist deshalb nicht eingebaut; unter Windows läuft der Ton über WASAPI. |
| **Jedes npm-Paket, jedes CDN, jede Web-Schriftart von außen** | Die Oberfläche bleibt paketfrei. |
| **Jeder Klang mit einer Auflage** (CC BY, NC, „nur mit Erlaubnis“) | Was klingt, steht unter CC0 1.0 oder ist eigene Rechnung: Beim Veröffentlichen eines Stücks soll niemand zu nennen, zu fragen oder zu bezahlen sein. |

## Eigene Inhalte, die mitgehen

| Was | Herkunft | Lizenz |
|---|---|---|
| Die 46 Presets der Klangpalette | selbst gebaut — kein Sample, keine fremde Abstimmung | MPL-2.0, wie das Programm |
| Die 234 Klänge der Geräte | selbst eingestellte Regler. Wo ein Gerät Aufnahmen spielt, stehen sie unter „Klangbänke“ (CC0 1.0) | MPL-2.0, wie das Programm. An Musik, die jemand damit macht, entstehen daraus keine Rechte |
| Die Testsignale der automatischen Tests | werden zur Laufzeit gerechnet (Sinus, Impuls, Schläge) | MPL-2.0, wie das Programm |
| `ui/klang/uebungsstimme.wav` (acht Silben, 2,8 s) | selbst gerechnet: Formantsynthese, kein Sample und keine Stimme eines Menschen | CC0 1.0, wie alles, was klingt |
| Das englische Wörterbuch der Oberfläche: `ui/sprache/en.json` | selbst übersetzt, aus den eigenen deutschen Texten | wie das Programm, MPL-2.0 |
| Das Zeichen (Zweizack in der Scheibe) und der Schriftzug: `ui/bild/hades.ico`, `ui/bild/zeichen-klein.svg`, `ui/bild/schriftzug.svg`, auf der Startseite `docs/bilder/banner.svg` | selbst entworfen: eigene Geometrie, aus Zahlen gerechnet, keine Schriftdatei und keine fremde Vorlage | gehört nicht zur Lizenz des Programms: Name und Zeichen stehen nur für dieses Programm. Wer für sich umbaut, lässt beides einfach stehen; wer eine veränderte Fassung weitergibt, nennt sie anders und gibt ihr ein eigenes Zeichen |
| Die Bilder der Startseite und der Anleitungen in `docs/bilder/` und die der Webseite in `webseite/seite/` | Aufnahmen der eigenen Oberfläche mit den Startprojekten und selbst gezeichnete Grafiken | MPL-2.0, wie das Programm, bis auf die vier folgenden Zeilen |
| Die Cover: `docs/bilder/stuecke/`, `webseite/seite/bild/tracks/` | gehören zu den Stücken | nicht unter der MPL: weitergeben nur mit dem unveränderten DJ HADES, nicht mit einer umgebauten Fassung |
| Die Figur von DjJohan und der Schein: `docs/bilder/schein-*.svg`, in `webseite/seite/bild/` `figur.webp` und `schein-*.webp` | Erkennungszeichen von DjJohan | nicht unter der MPL: weitergeben nur mit dem unveränderten DJ HADES, nicht mit einer umgebauten Fassung |
| Die Logos von Spotify, Apple Music, YouTube Music und Amazon Music: `docs/bilder/stuecke/auf-*.svg`, `webseite/seite/bild/dienste/` | unverändert aus den Ablagen der Dienste | nicht unter der MPL: Marken ihrer Inhaber. Jedes führt nur zum Stück beim jeweiligen Dienst |
| Das Rust-Logo: `docs/bilder/rust-*.svg`, `webseite/seite/zeichen/rust.svg` | Rust Foundation, [rust-artwork](https://github.com/rust-lang/rust-artwork/tree/main/logo), hier in anderer Farbe | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/deed.de). DJ HADES gehört nicht zum Rust-Projekt und wird von ihm nicht empfohlen |

## Startprojekte

Die sechs Stücke in `ui/startprojekte/` sind Musik ihrer Urheber und liegen mit deren Einverständnis bei. Sie stehen **nicht**
unter der Lizenz des Programms (MPL-2.0) und nicht unter CC0 1.0. Jeder darf sie öffnen, umbauen und
Eigenes daraus veröffentlichen, aber nicht die Stücke selbst. Der Wortlaut steht an einer Stelle, und nur dort wird er geändert: `ui/startprojekte/LIES-MICH.txt`.

Sie enthalten Noten, Reglerstände und Fahrten, keine Aufnahme und kein fremdes Sample; was klingt, rechnet die Engine. Nur in einem
singt ein Chor, und zwar aus der freien Klangbank `chor-frei` (unten).

## Trennung in vier Instrumente: Open-Unmix UMX-HQ

**Das Modell liegt weder in dieser Ablage noch im Paket.** Ohne Modell gibt es diese Trennung nicht.

| Was | Quelle | Lizenz |
|---|---|---|
| Aufbau des Netzes; die Rechnung in Rust ist selbst geschrieben | [sigsep/open-unmix-pytorch](https://github.com/sigsep/open-unmix-pytorch/tree/fb672c9584997c2b05e148eeaa65b4c23ed4693b) | MIT, [Text](lizenztexte/open-unmix-MIT.txt) |
| Gewichte UMX-HQ 1.0.1 | [Zenodo 3370489](https://zenodo.org/api/records/3370489) | MIT laut Zenodo |
| Trainingsdaten MUSDB18-HQ | [Zenodo 3338373](https://zenodo.org/api/records/3338373) | nur für Lehrzwecke, keine kommerzielle Nutzung ohne Erlaubnis |

Ob die Bedingung der Trainingsdaten auch für die Gewichte gilt, ist rechtlich ungeklärt. Prüfsummen und Herkunft der vier Dateien
stehen in `engine/src/analyze/umx/quellen.json`. Wer die Gewichte selbst holt und weitergibt, gibt den MIT-Text mit.

## Klangbänke — Aufnahmen

**Nur völlig freie Klänge**: Jede Klangbank steht unter CC0 1.0 oder ist
eigene Rechnung. Wer ein Stück damit veröffentlicht, nennt niemanden, fragt niemanden und zahlt nichts, und das Programm spricht
ihn darauf auch nicht an. Woher die Töne stammen, steht nur hier und in der `LIZENZ.txt` jeder Bank.

Die Töne liegen im Ordner `klangbaenke/` der fertigen Pakete und im Klangpaket; in dieser Ablage liegen sie nicht. Jede `bank.json` nennt ihre Lizenz.
Wer eine Bank weitergibt, lässt `bank.json` und `LIZENZ.txt` am besten dabei; verlangt wird es nicht.

| Bank | Gerät | Quelle | Lizenz | Auflage |
|---|---|---|---|---|
| Chor, Ordner `chor-frei` | Threnos, Hekate, Kokytos (Wiedergabe „Chor“) | Vokale, gesungen von 60 bis 70 Menschen auf der GameSoundCon am 30.10.2024, aufgenommen und freigegeben von Shane Vincent ([seine Seite](https://www.shanevincentsound.com/recordings/20241030.html), [dasselbe auf Freesound](https://freesound.org/people/ShangusBurger/packs/42098/)); alle Töne daraus umgetastet | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | keine |
| Solo-Geige, Streichersatz | Klotho, Hekate (Streichersatz) | [VSCO 2 Community Edition](https://github.com/sgossner/VSCO-2-CE), Versilian Studios / Sam Gossner | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | keine |
| Trompete, Blechsatz | Misenos, Hekate (Blechsatz) | wie Klotho | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | keine |
| E-Gitarre | Tisiphone | FreePats, [E-Gitarre direkt](https://github.com/freepats/electric-guitar-FSBS-direct); Karoryfer Lecolds, [Sammlung 1](https://github.com/sfzinstruments/karoryfer.black-and-green-guitars) und [Sammlung 2](https://github.com/sfzinstruments/karoryfer.emilyguitar) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | keine |
| Schlagwerk | Asphodelos | [Versilian Community Sample Library](https://github.com/sgossner/VCSL) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | keine |
| Klavier | Elpenor | [Versilian Community Sample Library](https://github.com/sgossner/VCSL) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | keine |
| Orgel | Elpenor | Orgelaufnahmen von Simon Dalzell (Ivy Audio), eingeräumt für die [Versilian Community Sample Library](https://github.com/sgossner/VCSL) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | keine |

Zwei Quellen bitten in ihren Unterlagen um etwas: VSCO 2 und die Orgelaufnahmen um eine Nennung, VSCO 2 auch darum, die Aufnahmen
nicht unverändert zu verkaufen. Das sind Bitten; CC0 1.0 verlangt beides nicht.

`LIZENZ.txt` und das Feld `lizenz` in jeder `bank.json` nennen dieselbe Lizenz wie diese Tabelle. Die Seiten der Quellen nannten beim
Abruf im Dezember 2026 CC0 1.0.

