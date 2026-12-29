# Inside DJ HADES

For coding assistants, and for people who like to read code. The short page for everybody is [Make it yours](MAKE-IT-YOURS.md); this one has the
map, the recipes and the traps.

Names of files, functions and tests are written here exactly as in the source. **Search for them instead of reading whole files:** `ui/js/index.js`,
`ui/js/schnitt.js` and `ui/css/index.css` are very large. Comments and the texts in the source are German; the screen shows them in English through
`ui/sprache/en.json`.

[Work for the person](#work-for-the-person) · [Set up](#set-up) · [Map](#map) · [Recipes: interface](#recipes-interface) ·
[Recipes: sound](#recipes-sound) · [The audio callback](#the-audio-callback) · [Check](#check) · [Traps](#traps) · [Pass it on](#pass-it-on)

## Work for the person

1. **Change what they ask for, nothing else.** If two readings are possible, ask before you build.
2. **Keep their songs safe.** Create an empty folder `daten` in the source folder and always start from there. Then your version has its own songs, library and
   settings, and recordings go to `aufnahmen` next to it (git ignores both). Without this folder it works on the same songs as the installed DJ HADES.
3. **Never close a running DJ HADES yourself.** Music may be playing. With an address of its own (`HADES_ADDR`) your version runs beside it. On the
   same address a second start only brings the first one to the front, and you would be looking at the original.
4. **Protect their ears.** Start it muted while you test. A mistake in the sound code can be as loud as the limiter allows, so measure first, and tell them
   to turn the volume down before they listen for the first time.
5. **One change, one commit,** on a branch of its own. Then every step can be taken back.
6. **Long runs go into the background,** with a log file. A build or a full test run takes longer than many tools let a command run. Do not start over
   because your tool stopped waiting.
7. **You measure, they decide.** Show a screenshot after a change to the picture. After a change to the sound, say what to play and what to listen for.

## Set up

### Only the interface: nothing to build

Everything on the screen is in `ui/`: HTML, CSS and JavaScript, no packages, no build step. Get the source of the version that is installed, let the person
close DJ HADES, and start it from the source folder:

```powershell
git clone https://github.com/Bot-Gerald/djhades; cd djhades; git switch -c mine v0.1.0; mkdir daten
$env:HADES_UI_DIR = "$PWD\ui"; & "$env:LOCALAPPDATA\Programs\DJ HADES\DJ HADES.exe"
```
```sh
git clone https://github.com/Bot-Gerald/djhades && cd djhades && git switch -c mine v0.1.0 && mkdir daten
HADES_UI_DIR="$PWD/ui" "/Applications/DJ HADES.app/Contents/MacOS/hades-engine"   # Linux: ~/.local/opt/"DJ HADES"/hades-engine
```

Save a file, then reload: **F5** in the window or in any browser at `http://127.0.0.1:7788/`. The window on a Mac has no reload, so use a browser there
while you build. Music keeps playing. `http://127.0.0.1:7788/laufzeit` names the version (`engineVersion`) and the folder in use (`uiDirectory`).
Without `HADES_UI_DIR` the original is back at once.

Do not edit the `ui` folder inside the installed program: the browser keeps those files for a year, and your change may never show.

### Everything, including the sound

You need Rust (stable), plus on Windows the MSVC toolchain and the C++ build tools of Visual Studio, on a Mac the Xcode Command Line Tools, on Linux
`libasound2-dev` and `pkg-config`. In the source folder:

```text
mkdir daten
cargo run --release --bin hades-engine
```

The first build took 11 to 18 minutes on a laptop. `--profile probe` instead of `--release` is faster to build and still quick enough to play. There are
two programs, so `--bin` is always needed. The folder `ui` of the source is used by itself. The project is tested with Rust 1.98.0; if a newer one
complains, `cargo +1.98.0` takes that one.

Choir, piano, strings, brass, organ, guitar and percussion need the folder `klangbaenke` from the
[latest release](https://github.com/Bot-Gerald/djhades/releases/latest) in the source folder. Without it they stay silent, and everything else works.

### Muted, without a window, next to a running version

```powershell
$env:HADES_STUMM = '1'; $env:HADES_FENSTER = '0'; $env:HADES_ADDR = '127.0.0.1:7799'; $env:HADES_DATEN = "$PWD\target\still\daten"; $env:HADES_AUFNAHMEN = "$PWD\target\still\aufnahmen"
cargo run --profile probe --bin hades-engine
```
```sh
HADES_STUMM=1 HADES_FENSTER=0 HADES_ADDR=127.0.0.1:7799 HADES_DATEN="$PWD/target/still/daten" HADES_AUFNAHMEN="$PWD/target/still/aufnahmen" cargo run --profile probe --bin hades-engine
```

Then open `http://127.0.0.1:7799/`. The values must be exactly `1` and `0`, and the address must begin with `127.0.0.1`. Muting only silences the sound card:
everything is still computed, measured and recorded. The log says `stumm: Ausgabe wird genullt`; it is in `logs` in the data folder. In PowerShell a variable
stays until you remove it (`Remove-Item Env:HADES_STUMM`), and the form `NAME=1 command` does not exist there.

| Variable | What it sets |
|---|---|
| `HADES_UI_DIR` | the folder of the interface |
| `HADES_DATEN` | the folder for projects, library, settings and own presets |
| `HADES_AUFNAHMEN` | the folder for recordings |
| `HADES_KLANGBAENKE` | the folder of the sound banks |
| `HADES_ADDR` | address and port, only on this computer; `127.0.0.1:7788` without it |
| `HADES_FENSTER` | `0`: no window of its own |
| `HADES_STUMM` | `1`: no sound |

## Map

| Where | What |
|---|---|
| `ui/index.html` | the main page: header with the three places, decks and studio |
| `ui/schnitt.html` | the editor, a page of its own inside a frame of the main page |
| `ui/css/index.css` | colors, fonts and sizes as variables, dark and light, and the basic style |
| `ui/css/orte.css` | the header with the tabs Pult (decks), Studio, Schnitt (editor) |
| `ui/js/index.js`, `ui/js/schnitt.js`, `ui/js/welle3d.js` | where the main page, the editor and the 3D view begin |
| `ui/js/orte.js`, `ui/js/arbeitsbereich.js` | switching between the places |
| `ui/js/anmeldungen.js` | the list of modules that register themselves, such as the tabs of the studio |
| `ui/js/seq-*.js` | the studio |
| `ui/js/geraet-*.js` | the devices: `geraet-front-*` is the panel, `geraet-bild-*` the drawing |
| `ui/js/schnitt-*.js` | the editor; some of these are used by the main page, too |
| `ui/js/pult-*.js`, `ui/js/deck-*.js`, `ui/js/bib-*.js` | mixer desk, decks, library |
| `ui/js/*-modell.js` | pure calculation that does not touch the page; the pictures get their numbers here |
| `ui/js/protocol.js`, `ui/js/websocket.js` | every message between interface and engine, and the connection |
| `ui/sprache/en.json` | the dictionary: German from the source on the left, English on the right |
| `ui/startprojekte/` | the six songs, with their own terms |
| `engine/src/main.rs` | starts everything |
| `engine/src/orte.rs` | where the folders are |
| `engine/src/commands.rs` | every command that goes into the running sound |
| `engine/src/audio/callback.rs` | the function the sound card calls; the strictest rules apply here |
| `engine/src/audio/dsp/` | filters, echo, reverb, distortion, limiter: pure math |
| `engine/src/audio/engine.rs`, `engine/src/audio/master.rs` | the mixer and the master chain of the decks |
| `engine/src/audio/sequenzer/` | clock, voices, automation and the mix of the studio |
| `engine/src/audio/sequenzer/geraete/` | the 18 devices; `katalog.rs` there is the one source for their controls, limits and presets |
| `engine/src/audio/klangbank/` | the sound banks |
| `engine/src/projekt/` | the song as a document: model, checks, older versions, undo, planning of the notes |
| `engine/src/server/` | delivers the interface and takes commands; `protocol.rs` there describes every message |
| `engine/src/analyze/` | tempo, beatgrid, key, waveform, loudness, notes, separating instruments |
| `engine/src/schnitt/`, `engine/src/deck/`, `engine/src/bibliothek/` | the sound of the editor, the decks, the library |
| `engine/src/bin/hades-mcp/` | the second program: the connection for assistants |
| `proben/` | data for the automatic tests |
| `werkzeuge/` | the packer and the tools for the dictionary |

## Recipes: interface

Reloading is enough for all of these unless the recipe says otherwise.

### Colors

1. Create `ui/css/eigene.css` and link it as the last line of the head in `ui/index.html`, `ui/schnitt.html` and `ui/welle3d.html`:
   `<link rel="stylesheet" href="css/eigene.css">`. The later rule wins, so the large files can stay as they are.
2. Set the variables, dark and light separately. This is the whole file behind the purple picture on the start page:

   ```css
   /* Everything purple. */
   :root {
     --signal: #b98cff; --auf-signal: #14101c; --display-signal: #b98cff; --live: #d06bff; --display-live: #d06bff;
     --zeichen-ring: #b45cff; --zeichen-schein: rgba(180, 92, 255, 0.5);
     --tief: #0b0910; --grund: #14111a; --karte: #201b29; --erhoben: #2b2437; --erhoben-hoch: #3a3149; --bahn: #3d334d;
     --platte: #1b1723; --taste: #292234; --taste-hell: #32293f; --taste-an: #52436b; --display: #0b0910;
     --wf-tief: #5a35d6; --wf-mitte: #b44dff; --wf-hoch: #f2e6ff; --wf-hell: #b44dff;
     --zeilenwelle-tief: #5a35d6; --zeilenwelle-mitte: #b44dff; --zeilenwelle-hoch: #f2e6ff;
   }
   :root[data-thema="hell"] { --signal: #5b2a9e; --auf-signal: #ffffff; --live: #7a2fc0; }
   ```

3. What they mean: `--signal` marks what is selected or in focus, `--auf-signal` is the text on it, `--live` means “now”, and the `--display-` twins are
   for the dark displays in both themes. Surfaces are `--grund`, `--karte`, `--erhoben`, `--platte` and `--taste`, text is `--schrift` and `--gedaempft`, the
   waveforms on the decks `--wf-tief`, `--wf-mitte` and `--wf-hoch` (lows, mids, highs), those in the library `--zeilenwelle-tief` and so on, the families of
   the devices `--familie-bass`, `--familie-synth` and so on.
4. The light theme sets surfaces and library waveforms of its own. Name them in the light block as well, or only the dark picture changes.
5. Write colors as `#rrggbb`. Canvases and the 3D view read the text themselves and do not understand names or `hsl()`.
6. Some colors are not variables: the hot cues in `ui/js/protocol.js` (`HOTCUE_FARBEN`), the 3D waveforms in `ui/js/wellenpalette.js` (`WELLEN_PALETTEN`).
   If the person chose the waveform colors “Spektrum” in the settings, `setzeWellenPalette` in the same file overrides `--wf-tief` and its siblings. The frame
   of the Windows and Mac window has copies in `engine/src/fenster_seite.rs`; that one needs a new build.

For anything but variables, your rule may need more weight: a few styles are loaded after yours. Light or dark, the waveform colors and the deck colors can be
chosen without any code under Settings → View.

### Remove one of the three places

Hide it instead of deleting it. The parts share more than their names suggest, and one missing import stops the whole page.

1. Hide the tab in `ui/css/eigene.css`. Always write `0px`, never `0`:

   | Without | Rules |
   |---|---|
   | Editor | `:root { --ort-3: 0px; } .orte > .ort:nth-child(3) { display: none; }` |
   | Studio | `:root { --ort-2: 0px; } .orte > .ort:nth-child(2) { display: none; } .orte > .ort:nth-child(3) { grid-column: 3; }` |
   | Decks | `:root { --ort-1: 0px; --ort-streckung: 1; } .orte > .ort:nth-child(1) { display: none; } .orte > .ort:nth-child(2) { grid-column: 2; } .orte > .ort:nth-child(3) { grid-column: 3; } .orte::after { width: calc(var(--ort-2) - 12px); }` |

2. Close every way there. Each new line goes to the very start of its function.
   - **Editor,** in `ui/js/orte.js`: `if (ziel === 'schnitt') return false;` in `zeige`, `return null;` in `imSchnitt`, and an empty body for `waermeVor`, which
     loads the editor ahead of time.
   - **Studio:** `if (ziel === 'studio') return false;` in `zeige` (`ui/js/orte.js`), `return false;` in `betreten` (`ui/js/arbeitsbereich.js`), `return;` in
     `oeffneStudio` (`ui/js/seq-arbeitsplatz.js`). Hide the two buttons that lead nowhere now: `#arr-ablauf, #einstieg-startprojekte { display: none; }`.
   - **Decks:** do not block, send them on. In `ui/js/orte.js`: `if (ziel === 'pult') ziel = 'studio';` in `zeige` and in `nimmWeg`. In `umschalten`
     (`ui/js/arbeitsbereich.js`) replace `studio.verlassen()` with `false`. In `ui/js/index.js`, just before `document.body.dataset.bereit = 'ja';`, add
     `if (!document.body.dataset.einzelfenster && orte.vorn() === 'pult') studioBeimLaden();`.
3. Choose where it starts, see the next recipe. This is needed: otherwise it opens in the place you just hid.

Do not delete the decks: the studio lives in the same part of the page. The studio-only version on the start page is decks and editor removed like this, and
four tabs kept.

### Start in another place

It opens where it was closed. To always start in the studio, change two expressions in the same way: `localStorage.getItem('hades-arbeitsbereich')` behind
`zuletzt` in the script in the head of `ui/index.html`, and what `gemerkterOrt` returns in `ui/js/index.js`. Both become `'sequenzer'`. The other names are
`pult` and `schnitt`. Test it in a new browser tab; F5 stays where you are on purpose. Without any change to the code, `http://127.0.0.1:7788/?sampler=global`
opens the studio and `/?ort=schnitt` the editor.

### Tabs and cards

- **Tabs at the bottom of the studio** have the names `ablauf`, `geraet`, `klaenge`, `noten`, `ideen`, `fahrten`, `effekte`, `mixer`, `griffe`,
  `schwung`. Hide some in `dockReiter()` in `ui/js/seq-dock-register.js`: filter the list it returns by `id`. Keep `geraet`, `klaenge` and `noten`. Without
  `griffe` the club filter of the studio is gone, too.
- **A new tab** registers itself. A new file `ui/js/seq-hallo.js` and one line `import './seq-hallo.js';` in `ui/js/anmeldungen.js` are enough:

  ```js
  import { dockReiterAnmelden } from './seq-dock-register.js';
  dockReiterAnmelden({ id: 'hallo', name: 'Hallo', symbol: 'noten', reihe: 95,
    bauen(ziel, studio) { ziel.textContent = 'Hallo'; return {}; } });
  ```

  `ziel` is the empty area of the tab, `reihe` its place in the row, `symbol` a name from `SYMBOL_DATEN` in `ui/js/symbole.js`; an unknown name stops the whole
  page. `studio` leads to everything else: `studio.schreibweg.projekt()` reads the song, `studio.schreibweg.tat(…)` changes it, `studio.sende(…)` talks to the
  engine, `studio.stimme()` is the selected track, `studio.beiStatus(…)` calls you with every report and `studio.beiBild(…)` with every picture. `bauen` may
  return `{ sichtbar(ja), auswahl(stimme), weg() }`.
- **Cards of the decks** need no code: the grid icon in the header opens a list with check marks.

### Keys

- **Decks:** `PULT_BEFEHLSREGISTER` in `ui/js/pult-befehle.js`. `trifft` decides, `taste` and `was` are the text on the shortcut card. If a key appears
  twice, the upper entry wins.
- **Editor:** `SCHNITT_BEFEHLSREGISTER` in `ui/js/schnitt-befehle.js`. Its tools take digits only.
- **Studio:** space bar, 1 to 8, M, S and K are in `ui/js/seq-editor-projekt.js`, the keys of the note tools in `ui/js/rolle-gesten.js` (`WERKZEUG_TASTEN`),
  the text of the help card in `ui/js/seq-gestenkarte.js` (`GESTEN`).
- **Drop** (0): `tasteRunter` in `ui/js/drop-flaeche.js`. It listens before all others, so take a key that is free everywhere, such as N. The zero also stands
  as text in that file, in `GESTEN` and in `PULT_KONTEXTHILFE`.
- **Places:** `ortDerTaste` in `ui/js/ort-regeln.js`. **Settings** (Ctrl + comma) are asked for in `ui/js/index.js`, `ui/js/einstellungen-schnitt.js` and
  `ui/js/einstellungen-seite.js`.
- On a Mac, ⌘ counts as Ctrl everywhere (`ui/js/tasten-system.js`).

### Texts

1. Search for the German text in `ui/`. If you only know the English one, look it up on the right-hand side of `ui/sprache/en.json` first.
2. Write German in the source, also when the person uses English: the program reads and compares its texts in German.
3. Change the key in `ui/sprache/en.json` along with it, character by character. `${n} Noten` in the source is `{} Noten` there. `""` means: the same
   in English.
4. `node werkzeuge/sprache/bauen.mjs` counts what is missing, `--offen missing.json` writes all of it into a file, `--setze new.json` adds pairs of the form
   `{ "German": "English" }`.
5. `node --test werkzeuge/sprache-probe.mjs` after every change. One typo in the dictionary, and everything is German.
6. If an element shows a name the person typed, set `element.hadesName = true;` before its text. Otherwise a song called “Hell” turns into “Light”.
7. A third language needs more: `ui/js/sprache.js` knows `de` and `en`, and `engine/src/sprache.rs` reads the English dictionary for the window and its messages.

### Fonts and sizes

Four variables in `ui/css/index.css` hold the fonts: `--schriftart`, `--schriftart-gross`, `--schrift-platte` (used the most) and `--zahl`. Set all four in
`ui/css/eigene.css`. A font of your own goes into `ui/` as `.woff2`; the page loads nothing from another address. Sizes are `--t-xs` to `--t-xl`. Boxes
do not grow with them, so look at all three places in a narrow and a wide window afterwards. If everything should just be larger, Ctrl + Plus does it
without any code.

## Recipes: sound

All of these need a new build. File names without a folder are in `engine/src/audio/sequenzer/geraete/`.

### A new sound for an existing device

1. Set it up by ear in the studio first and save it as your own preset. The file under `beatgeraet-presets` in the data folder holds the numbers.
2. Find the list: Hekate, Kokytos, Tantalos and Empusa have a file of their own (`tantalos_katalog.rs` and so on), all others are in `katalog.rs`. Makaria is
   called `elysion` in the source.
3. Add an entry at the end of `presets`. The first one stays first, because every new device starts with it:

   ```rust
   PresetDef { kennung: "tantalos-bogenseil", name: "Bogenseil", art: GeraeteArt::StringBass,
       abweichungen: &[b("tantalos.tensionSemitones", 7.0), b("filter.baseHz", 520.0)], pegel_db: &[("bass", -10.0)] },
   ```

   `abweichungen` lists only what differs from the default in the table above it, `pegel_db` names every voice of the device once.
4. `kennung` is stored in songs and never changes again. The words in it decide how the sound is sorted and tested: `bass`, `lead`, `pad`, `pluck`.
5. Write the shared table `proben/geraete/katalog.json` anew, with exactly this one test:

   ```sh
   HADES_KATALOG_SCHREIBEN=1 cargo test --bin hades-engine der_katalog_ist_die_vertragsdatei
   ```
   ```powershell
   $env:HADES_KATALOG_SCHREIBEN = '1'; cargo test --bin hades-engine der_katalog_ist_die_vertragsdatei; Remove-Item Env:HADES_KATALOG_SCHREIBEN
   ```

   While the variable is set, with any value, tests write instead of checking.
6. Match the loudness: `cargo test die_presets_liegen_nach_lautheit -- --nocapture` prints what it is and what it should be. Correct `pegel_db`.
7. Add the English name to the dictionary, then `cargo test --bin hades-engine geraete::`. The interface needs no change; it reads the catalog.

**A simple sound without a device** is even less: one entry in `PRESETS` in `engine/src/audio/sequenzer/presets.rs`. **A recording as a sound** needs no code at
all: Kokytos plays any file on the keys, and a track can hold a sample.

### Change what a knob does

Example: “Federn” (bounce) of Tantalos.

1. Its row is `tantalos.spring` in `TAFEL` in `tantalos_katalog.rs`: limits, default, curve. If only the feel of turning should change, change it there.
2. Its effect is in `tantalos.rs`: the position in the table is `FEDERN`, the value is read in `setze_werte`, and `FEDER_OKT` says how far the filter opens.
3. The picture calculates the same: change `FEDER_OKT` in `ui/js/saiten-modell.js`, too. For Empusa it is `ui/js/empusa-modell.js`, for most others
   `ui/js/geraet-klangbild.js`.
4. `cargo test --bin hades-engine tantalos_tests::`. If a test holds the old number, change the number on purpose; do not delete the test.

**A new knob** goes at the end of the table, with the default at which everything sounds as before: older songs do not have it and use the default. List
its name in `GERAETE_REGLER` (`engine/src/bin/hades-mcp/sequenzer_klang_merge.rs`) and `SEQ_GERAETE_REGLER` (`ui/js/seq-projekt.js`), and write the shared table
anew. It then appears in the group “Weitere” (more) until you give it a place in the panel. A sound can have 48 of them (`GERAET_PARAM_MAX`), and Phlegethon
is full. The tests count the knobs, for example in `an_allen_reglerenden_bleibt_es_ruhig`.

### A new device

**The easy way: a drum device made of existing voices.** Hypnos is the model. It uses the voices and the panel of Kerberos and consists only of data in
`katalog.rs`. Copy its entry `HYPNOS`, choose other voices and presets, and add the device to `GeraeteArt`. `GRUPPE_METALL` needs cymbal and both hats; without
them, leave it out of `gruppenregler`. Then steps 5, 7 and 8 below, a symbol, and the lists of drum devices in `ui/js/seq-taktwahl.js`,
`ui/js/seq-ablauf-modell.js` and `ui/js/seq-besetzung-modell.js`.

**A sound of its own.** Tantalos is the best model for one note at a time, Empusa for chords. Both have their own files for the sound, the table and the
tests, and no other device depends on them.

1. Choose the names first: they end up in songs. Lower case, no umlauts, control names with a dot.
2. Copy the three files of the model. The sound needs `neu`, `anschlag`, `setze_werte`, `loslassen`, `ruht` and `naechstes`. A voice may take 384
   bytes at most; everything large goes into its share of the delay memory (`faecher.rs`).
3. Register it in `katalog.rs`, always at the end: `GeraeteArt`, `GeraeteStimme` with `merkmale`, and `tafel`.
4. Register it in `mod.rs`: `Modell`. `cargo check --bin hades-engine` then names most of the missing branches, **but not these:** `loslassen` (without it a
   note never ends), `bindet` and `binde` (without them it never glides), `setze_tempo`, `uebernimmt`, `loest_ab`, `gewicht_jetzt`, and `innen` in `innen.rs`,
   which feeds the moving picture.
5. Write the shared table anew as above and start it: the device is already in the list of sounds and plays. The panel is still missing.
6. The panel: `ui/js/geraet-front-tantalos.js` is the model, a plan of groups with a picture each. Register it in `FRONTEN` (`ui/js/geraet-fensterebene.js`),
   `JE_KLANG` (`ui/js/regler-gruppen.js`) and `geraetFront` (`ui/js/seq-geraete-rack.js`), its symbol in `SYMBOL_DATEN` (`ui/js/symbole.js`), and its sound in
   `TONSTIMMEN` or `TONARTEN` (`ui/js/seq-notenraster.js`). Every symbol in the plan must exist, or the panel does not open.
7. For assistants: `schema` in `engine/src/bin/hades-mcp/beatgeraet.rs` and `GERAETE_REGLER`.
8. The new texts go into the dictionary. Then all of [Check](#check). Some tests hold lists of all devices; they tell you where to add yours.

### Hide or remove a device

**Hide it.** Old songs keep playing. At the start of the loop in `geraeteKlaenge` (`ui/js/klang-liste.js`), add for example
`if (art.art === 'stringbass') continue;`. Leave everything else as it is.

**Remove it.** Go backwards: panel, assistant, texts, catalog, sound, and let the compiler lead you. Songs that use it still open, but its track is silent,
and exporting them to a file stops with a message. Tantalos and Empusa can go without side effects. SpaceRace, SpaceChase and SpaceDrive use Charon, Lethe,
Makaria, Thanatos, Threnos and Phlegethon, and “Build song” reaches for Lethe, Makaria, Charon and Threnos. What this page says about the device has to go, too:
`werkzeuge/anleitung-probe.mjs` compares it with the source.

### Effects

- **Echo, reverb and shimmer in the studio mixer** are `DELAY_REGLER` in `engine/src/audio/dsp/taktdelay.rs`, `HALL_REGLER` in `engine/src/audio/dsp/clubhall.rs`
  and `MELINOE_REGLER` in `engine/src/audio/dsp/melinoe.rs`. If a reverb is too long, the knob “Fahne” (tail) in the mixer is often all it takes. Another default is
  set in `HALL_REGLER` and in `ui/js/seq-mixer-modell.js`; it changes every song in which nobody touched that knob.
- **Echo and reverb of the decks** are `engine/src/audio/dsp/echo.rs` and `engine/src/audio/dsp/hall.rs`. The effects per channel and per track use them, too.
- **The master of the studio** belongs to the song and is part of its file: `engine/src/audio/dsp/summenkette.rs`. The three basic sounds are `SUMME_SAUBER`,
  `SUMME_DICHT` and `SUMME_HART`; the same numbers are in `SUMME_PRESETS` (`ui/js/seq-mixer-modell.js`). A song stores only the name, so all old songs
  change with them.
- **The master of the decks** is behind everything you hear: `engine/src/audio/master.rs`, in the order `vor_effekt`, echo or reverb, `ausgang`.
- **An effect on a track** is an entry in `EffectKind` (`engine/src/projekt/mod.rs`), its sound in `engine/src/audio/dsp/spureffekt.rs`, its knobs in
  `ui/js/schnitt-fx-modell.js` and `ui/js/seq-effektkette.js`.
- Check with `cargo test --bin hades-engine mix_tests::`, `cargo test --bin hades-engine summenkette::` and `cargo test --bin hades-engine limiter_`. They make
  sure that “off” changes nothing and that the peak stays below the limit.

### A new button that changes the sound

The whole way from the finger to the speaker, in this order: the message in `ui/js/protocol.js`, its twin in `Command` (`engine/src/server/protocol.rs`), what
it does in `engine/src/server/ws.rs`, the command into the running sound (`AudioBefehl` or `SeqBefehl` in `engine/src/commands.rs`), and its branch in `befehl`
(`engine/src/audio/engine.rs`). Send the value back with the status, so that the button shows what the engine has, not what somebody clicked. Add it to
`engine/src/server/geraetewechsel.rs`, or it is lost when the sound device changes.

### A song of your own in the package

Put the project file into `ui/startprojekte/` and describe it in `ui/startprojekte/verzeichnis.json`. The number of songs is checked in
`engine/src/projekt/startprojekte_tests.rs`, and the names of its tracks and patterns belong into the dictionary.

### What happens to songs between two versions

| The song uses | In a version that does not know it |
|---|---|
| your own device | the track is silent |
| your own knob on a device | the value is ignored, and gone after the sound is saved there |
| your own knob in the mixer, or your own effect | the song does not open |
| your own data under `extensions` | it stays, whoever saves the song |

## The audio callback

The sound card calls `fuelle` in `engine/src/audio/callback.rs` about a hundred times per second. If it is late, you hear a click. `audio/dsp`,
`audio/sequenzer`, `audio/engine.rs`, `audio/master.rs` and `deck` run inside it. There:

- **No memory.** No `Vec`, `String`, `Box` or `format!`, and nothing large may be dropped. Buffers are created in `neu` and only used later.
- **No waiting.** No lock, no sleep, no other thread.
- **No file, no network, no log line.** Measured values leave as single atomic numbers.
- **No crash.** No `unwrap`, no unchecked index. Check values with `is_finite` and `clamp`: one “not a number” silences a filter for good.
- **Commands only through the ring** in `engine/src/commands.rs`.
- **Knobs glide.** Use `Glaetter` (`engine/src/audio/dsp/gain.rs`) or `Glatt` (`engine/src/audio/dsp/mixkern.rs`).
- **Expensive math is rare.** `exp`, `sin` and `powf` belong into `setze_werte` or a slow control step, not into every sample.
- **The size of a block must not matter.** `cargo test der_mixer_klingt_in_jedem_block_gleich` checks it for every sound.
- **Say when you are done.** `ruht` must become true, or the voice computes silence forever.

## Check

```text
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all
node --test werkzeuge/*-probe.mjs
```

The tests need no sound card. Set `RUST_MIN_STACK=16777216` if one stops with a stack overflow, and add `-j 2` if memory runs out. In a test of your own, call
`nullen()` from `engine/src/haufenzaehler.rs`, let your sound compute, and make sure that `gezaehlt()`, `rufe()` and `freigegeben()` are still zero: that proves
it takes no memory.

For the interface there are no automatic tests here. Reload and look, dark and light, with music playing. In the browser console,
`document.body.dataset.bereit` must be `ja`: then the page ran to the end.

If you rename or delete something this page mentions, change this page as well. `werkzeuge/anleitung-probe.mjs` checks every path, name and test in it.

## Traps

- **One missing import stops the whole page.** The buttons are there, but nothing moves. Before you delete a file, search for its name.
- **File names do not tell who needs a file.** The main page loads some `schnitt-` files, the editor some `seq-` and `geraet-` files. Never delete by pattern.
- **No `style="…"`, no `<style>`, no script inside the page, nothing from other addresses.** The engine forbids it, and only the browser console says so. Put
  styles into a file. A new HTML page gets no connection to the engine.
- **`hidden` does not hide everything.** Elements with their own `display` stay visible. `display: none` in a style file is safe.
- **The browser remembers a lot:** the last place, open tabs, light or dark, the layout. When in doubt, look with a fresh browser profile.
- **Names in songs are forever.** Devices, sounds, controls and presets are stored under their internal names. Visible names may change at any time.
- **Numbers live twice,** in Rust for the sound and in `ui/js` for the picture. Change both.
- **A changed default changes every preset** that does not mention this control. Finished songs stay as they are, because they store all values.
- **An unknown sound is only silent.** After you removed something, export one song to a file: the export says what is missing.
- **Six devices share one sound:** Threnos, Klotho, Misenos, Tisiphone, Asphodelos and Elpenor all use `probenspiel.rs`.
- **Replace `ui/bild/hades.ico`, never delete it.** The build needs it.

## Pass it on

As long as the person keeps their version to themselves, there is nothing to do. This is about giving it to others, for free or for money.

### What the license asks for

DJ HADES is under the Mozilla Public License 2.0 ([LICENSE](../LICENSE)). It works file by file. This is a reading aid, not legal advice.

- A **changed file** stays open, also when something was only deleted from it (1.10, 3.1). The same goes for a new file that contains copied parts.
- A **new file written from scratch** may have any license, even a closed one (3.3).
- People who get the program must be told **where the source of exactly this version is** (3.2). The packer writes the address into the text file of the package.
- `LICENSE` and the last line of the README stay where they are (3.4). So does the folder `lizenzen` in every package; the packer creates it.
- **Name and logo are not included** (2.3). A version that is passed on gets its own.
- The six songs may come along unchanged, together with `ui/startprojekte/LIES-MICH.txt`. Nobody uploads them as music. The recordings in the sound banks are CC0 and free of conditions.
  Left out are the covers and the logos of the music services (`docs/bilder/stuecke/`), DjJohan’s character on the banknote (`docs/bilder/schein-*.svg`)
  and the pictures of the website (`webseite/seite/bild/`). The Rust logo (`docs/bilder/rust-*.svg`, `webseite/seite/zeichen/rust.svg`) may stay as long as
  its credit stays: Rust Foundation, CC BY 4.0, color changed.

### A name of its own

1. Replace the address first, as a whole: `Bot-Gerald/djhades` becomes the account and the repository of the person.
2. Then the name. This finds every place, and replacing it in all of them at once keeps the German texts and their entries in `ui/sprache/en.json` together:

   ```text
   git grep -nI -e 'DJ HADES' -e 'DJ&nbsp;HADES' -e 'DJ Hades' -e 'dj-hades' -e 'DJ-HADES' -e 'djhades' -- . ':!docs/lizenztexte' ':!ui/startprojekte' ':!engine/src/projekt/fixtures'
   ```

   A visible name with exactly eight characters saves work: exported WAV files have a field of fixed length for it (`INFO_MAX_BYTES` in
   `engine/src/schnitt/exportinfo.rs`). Rename the file `verteilung/linux/dj-hades.desktop` as well.
3. **Its own folders and address:** `NAME` and `NAME_LINUX` in `engine/src/orte.rs`, `STANDARD_ADRESSE` in `engine/src/main.rs`, and the same address in
   `engine/src/bin/hades-mcp/main.rs`. Afterwards both versions live side by side, and old songs have to be copied over once.
4. **Pictures:** `ui/bild/hades.ico` (a 256 × 256 PNG inside), `ui/bild/zeichen-klein.svg`, `ui/bild/schriftzug.svg`, `verteilung/mac/symbol-1024.png`, and the
   ring in `ui/css/index.css` (`--zeichen-ring`).
5. **On a Mac** `CFBundleIdentifier` in `verteilung/mac/Info.plist`, too. If two versions share it, the Mac takes them for the same app.
6. **Keep** `hades-engine`, `hades-mcp`, everything that begins with `HADES_`, and `.projekt.json`. Songs and later updates depend on them.

### A package

Commit everything first; the packer refuses open changes in the program. It needs Node 24.

```sh
export RUSTFLAGS="--remap-path-prefix=$HOME/.cargo=cargo --remap-path-prefix=$HOME/.rustup=rustup"
export MACOSX_DEPLOYMENT_TARGET=15.0   # only on a Mac
cargo build --locked --release --bin hades-engine --bin hades-mcp
node werkzeuge/paket.mjs programm --programme target/release --ziel aarch64-apple-darwin --seite https://github.com/YOU/YOURS --baenke klangbaenke --aus ausgabe
```
```powershell
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$env:USERPROFILE\.cargo=cargo", "--remap-path-prefix=$env:USERPROFILE\.rustup=rustup", '-Ctarget-feature=+crt-static') -join [char]0x1f
cargo build --locked --release --bin hades-engine --bin hades-mcp
node werkzeuge/paket.mjs programm --programme target/release --ziel x86_64-pc-windows-msvc --seite https://github.com/YOU/YOURS --baenke klangbaenke --aus ausgabe
```

The first two switches keep the user name out of the program; without them the packer refuses it. `--ziel` on Linux is `x86_64-unknown-linux-gnu`. Without
`--baenke` you get only the small version. On a Mac, `bash verteilung/mac/mac-bauen.sh ausgabe/DJ-HADES-mac.tar.gz` turns the archive into a `.dmg`.
`node werkzeuge/paket-start.mjs ausgabe/<file>` unpacks a package, starts it muted and checks it.

GitHub can build all three systems. Push everything to a repository of the person, then:
`gh workflow run bau.yml --ref mine -f system=alle -f pruefen=false -f paket=true`. In a private repository this costs build minutes, the Mac the most.

### Take over a newer version

```text
git remote rename origin original
git fetch original --tags
git merge v0.2.0
```

Copy the folder `daten` somewhere else before the first start of the merged version. `SCHEMA_VERSION_MAX` in `engine/src/projekt/mod.rs` says which songs a version
can open; the next number belongs to the next official version. In `ui/sprache/en.json` keep both sides, and let the test write
`proben/geraete/katalog.json` anew instead of merging it.
