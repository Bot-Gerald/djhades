# Connect an AI assistant to DJ HADES

[Manual](MANUAL.md) · [First steps](FIRST-STEPS.md) · [Deutsch](AGENT.de.md)

DJ HADES is a free program for making beats, DJing and editing audio. If you like, an AI assistant can help you: it sees what is playing,
changes notes in your song, finds tracks, mixes, cuts audio and exports files. You talk to it in its own program, and in DJ HADES you see
and hear right away what it does.

The connection is `hades-mcp`, a small program that comes with DJ HADES (`hades-mcp.exe` on Windows). It speaks MCP, the Model Context
Protocol, which assistants use to control other programs. You add it once; after that, your assistant starts it by itself.

**You need** DJ HADES and, on the same computer, an assistant that is allowed to start programs there, for example Claude Code, Codex or
Claude Desktop. An assistant that only runs on a web page cannot reach it.

**What you should know:** Your assistant’s provider sees what the assistant asks for, such as track titles, notes and file paths, which
often contain your username. `hades-mcp` does not pass on audio files, only text and numbers. And the assistant does not hear, it
measures: only your ear can tell whether it sounds good.

## What you can say

| You say | What it does |
|---|---|
| “What’s playing right now, and how loud is it?” | looks and measures without touching anything |
| “Make the bass denser here.” | changes exactly the bars you have selected in the Studio; **Ctrl + Z** (⌘ + Z on a Mac) takes it back |
| “Take that out again.” | undoes its last change; yours stay |
| “Build me a four-on-the-floor beat at 128: hard kick, clap on two and four, open hat in between.” | chooses sounds, writes notes, starts it |
| “Bring back how it sounded half a minute ago.” | brings back the notes, sound and mix from then, as long as it was already connected |
| “Find something around 128 BPM that goes with deck A, load it onto B and blend into it over eight bars.” | searches, loads, matches the beat, moves the crossfader |
| “Take a look at this track: tempo, key, how loud, and where’s the drop?” | measures the file and points out the spots |
| “Record the next eight bars and put the kick from them on a track.” | records, splits at the hits, puts the kick on the track as a sound |
| “Bring the vocal to A minor and pull the third syllable to E.” | makes a new file with the change; your recording stays as it is |
| “Render the song to a file in my library.” | writes a WAV file that you keep |

## You decide what it may do

You give it its rights when you set up the connection. **If you name none, it may only read.** If it lacks a right, it says so in one
sentence, and nothing happens.

| Right | What it allows |
|---|---|
| `lesen` (read) | see and measure what is playing; look at projects, notes and the library |
| `analysieren` (analyze) | examine audio files, work out suggestions, reshape vocals; your files stay as they are |
| `bearbeiten` (edit) | write to projects: notes, sounds, the Editor timeline; rate tracks and create playlists |
| `exportieren` (export) | render files and export a whole project as text |
| `spielen` (play) | control everything you hear: decks, mixer, effects, sounds, start and stop |
| `aufnehmen` (record) | start a recording, including from the microphone, and stop its own |
| `system` | look at audio devices, choose the microphone, scan folders into the library, save the mixer settings |

To get to know it, `lesen` is enough. To work together, `lesen,analysieren,bearbeiten,spielen` is a good choice. Add the rest when you
need it.

**`hades-mcp` keeps to these limits even with all rights:**

- **Volume.** The assistant can set the master, the faders and the tracks to 0 dB at most, and the trim and a clip in the Editor to +6 dB
  at most; the EQ only cuts. It can mix in echo and reverb up to half, and distortion up to 80%. It can turn up headphones, booth (the
  speaker next to you) and microphone monitoring to −6 dB at most. If it asks for more, `hades-mcp` refuses, and nothing changes.
- **Deleting and replacing.** Anything that takes something away from you or changes the audio output goes through a single tool:
  `ueberschreiben` (overwrite) has 49 actions, for example clearing a whole pattern, deleting a playlist, switching the output device,
  loosening the limiter on the master or quitting DJ HADES. It is marked so that a current version of Claude Code asks you every time,
  even if you have allowed everything else. Other programs may not know this mark; there, set up a confirmation for `ueberschreiben`
  yourself.
- **Recordings.** It can stop yours only after this confirmation. Only you can record the sound of other programs, with a click.

These rights and limits only cover what goes through `hades-mcp`. If your assistant may also run other commands on your computer, as
Claude Code and Codex can, only what you allow in its own program limits it there.

## Connect it

The examples assume that DJ HADES is in the folder `C:\DJ HADES`. Use your own folder instead. If an assistant set up DJ HADES by
following [AGENTS.md](../AGENTS.md), it is in `%LOCALAPPDATA%\Programs\DJ HADES`, on Linux in `~/.local/opt/DJ HADES`. On Mac and Linux
the program is called `hades-mcp`, without `.exe`. On a Mac it is inside the app: `/Applications/DJ HADES.app/Contents/MacOS/hades-mcp`.
Start DJ HADES, add the server, restart the assistant and ask: “What’s playing in DJ HADES right now?”

### Claude Code

One line in the terminal, and it works in every folder:

```text
claude mcp add --scope user hades -- "C:\DJ HADES\hades-mcp.exe" --rechte "lesen,analysieren,bearbeiten,spielen"
```

If you want it in one folder only, create the file `.mcp.json` there instead. Claude Code then asks once whether it may use it:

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

`/mcp` shows whether it is connected. To disconnect: `claude mcp remove hades`, or delete the file.

### Codex

Add this to the end of the file `config.toml` in the `.codex` folder of your user folder; it applies in the terminal, in the code editor
and in the app:

```toml
[mcp_servers.hades]
command = 'C:\DJ HADES\hades-mcp.exe'
args = ["--rechte", "lesen,analysieren,bearbeiten,spielen"]

[mcp_servers.hades.tools.ueberschreiben]
approval_mode = "prompt"
```

The last two lines make Codex ask every time before it deletes or replaces something. `/mcp` shows the server. To disconnect:
`codex mcp remove hades`.

### Another program

Look for “MCP” in its settings and add a server that starts on your computer (“stdio”, “local” or “command”). The command is the full path
to `hades-mcp`; it needs no address and no key. Many programs read the block below, for example Claude Desktop (Settings, “Developer”,
“Edit Config”). Write a Windows path in it as above, with `\\` instead of `\`:

```json
{
  "mcpServers": {
    "hades": {
      "command": "/path/to/DJ HADES/hades-mcp",
      "args": ["--rechte", "lesen"]
    }
  }
}
```

### All arguments, each one a separate entry in `args`

| Argument | What it is for | If you leave it out |
|---|---|---|
| `--rechte LIST` | its rights, separated by commas | `lesen` |
| `--engine ADDRESS` | where DJ HADES runs, if you gave it another address with `HADES_ADDR` | `127.0.0.1:7788` |
| `--beobachten` | watch only: it can receive events but cannot trigger anything; only with the right `lesen` | off |
| `--sitzung NUMBER` | a session with its own undo history; if two assistants work at the same time, give each one a different number | always the same number |
| `--token VALUE` | access token, set by hand; normally `hades-mcp` fetches it itself | fetched automatically |

## If it does not connect

| What you see | What helps |
|---|---|
| “Failed to connect”, or the server does not start | Is the path right? In PowerShell, `& "C:\DJ HADES\hades-mcp.exe" --help` should list the arguments, on a Mac `"/Applications/DJ HADES.app/Contents/MacOS/hades-mcp" --help`, on Linux `./hades-mcp --help` in the folder. If the Mac blocks it: System Settings, Privacy & Security, “Open Anyway” |
| “Unbekanntes Recht” (unknown right) or “Unbekanntes Argument” (unknown argument) | a typo; put the rights in quotation marks, as one piece |
| “Läuft DJ HADES?” (Is DJ HADES running?) | DJ HADES is not open. Start it and ask again; `hades-mcp` connects by itself |
| “Diese Sitzung darf nicht …” (This session may not …) | A right is missing: add it to the entry and restart the assistant |
| “… müssen aus demselben Stand kommen” (… must come from the same version), or it does not know a tool | After an update, change the path in the entry and restart the assistant |

## All 62 tools

You do not have to know them; the assistant chooses by itself. The last column shows which right it needs for each one.

| Tool | What it does | Right |
|---|---|---|
| **See and measure** | | |
| `zustand` | shows decks, mixer, Studio, recording and audio devices as they are right now | `lesen` |
| `hoeren` | measures loudness, peak, frequency bands and stereo image of the master | `lesen` |
| `verlauf` | tells what happened recently and who did it | `lesen` |
| `deck_verlauf` | shows the track on a deck in sections, with the current position and the beatgrid | `lesen` |
| `job_status` | tells how far along a longer job is and what came out of it | `lesen` |
| `job_abbrechen` | stops one of its own jobs | `analysieren`, `spielen` or `exportieren` |
| **Your song in the Studio** | | |
| `projekt_kontext` | tells what is open and selected in which window | `lesen` |
| `projekt_uebersicht` | lists projects and their patterns | `lesen` |
| `sequenzer_lesen` | reads the selected bars track by track | `lesen` |
| `sequenzer_muster` | changes exactly these bars | `spielen` or `bearbeiten` |
| `sequenzer_klang` | chooses sounds and sets knobs, levels and mix, live | `spielen` |
| `sequenzer_transport` | starts, stops, sets the tempo | `spielen` |
| `sequenzer_stimme_waehlen` | selects a track in the Studio | `spielen` |
| `sequenzer_projekt` | opens, plays and saves projects, also as a new version or a preview | `lesen`; to save `bearbeiten`, to start `spielen`, for a preview `exportieren` |
| `sequenzer_noten` | adds, moves and deletes single notes | `bearbeiten` |
| `noten_lesen` | reads all notes of a pattern | `lesen` |
| `projekt_transaktion` | makes several changes to a project in one step | `bearbeiten` |
| `beatgeraet` | adds devices, sets their knobs and steps | `lesen`, to change `bearbeiten` |
| `instrument_beschreiben` | lists the knobs of a sound with range and value | `lesen` |
| `quantisierung_vorschlagen` | works out which notes would move to the grid | `analysieren` |
| `quantisierung_anwenden` | applies this suggestion | `bearbeiten` |
| `rueckgaengig` | undoes its last step or brings back an earlier moment | `bearbeiten` |
| `projekt_ausgeben` | exports a whole project as text | `exportieren` |
| **Beats** | | |
| `beat_verstehen` | describes the beat in the 16-step grid: sounds, hits, density, swing; for the open song use `sequenzer_lesen` | `lesen` |
| `beat_formen` | in the 16-step grid: sets swing, fast repeats of a hit, filter and play mode of the parts | `spielen` |
| `beat_spielen` | plays you a short phrase | `spielen` |
| `beat_sample` | loads a file, a recording or its single hits onto parts of the 16-step grid | `spielen` |
| `beat_sichern` | saves a pattern under a new name | `bearbeiten` |
| `beat_rendern` | renders a pattern or song as WAV or as separate tracks | `exportieren` |
| `griff_halten` | holds a live effect or the drop, in time with the beat | `spielen` |
| **DJ and mix** | | |
| `bibliothek_suchen` | searches by tempo, key, stars and words | `lesen` |
| `deck_laden` | loads a track onto a deck or takes it off | `spielen` |
| `deck_steuern` | plays, jumps, sets loops and unused hot cues | `spielen` |
| `deck_tempo_sync` | sets tempo, key lock and sync | `spielen` |
| `mixer_setzen` | sets faders, trim, EQ, filter and crossfader | `spielen` |
| `uebergang` | moves a control gradually over bars or seconds | `spielen` |
| `effekt_setzen` | turns echo or reverb on or off, for everything or for one deck | `spielen` |
| `pult_einrichten` | sets the number of decks, crossfader curve and filter type | `spielen` |
| `monitor_setzen` | adjusts headphones and booth | `spielen` |
| `master_kette` | shapes and protects the master | `spielen` |
| `sequenzer_uebergeben` | puts the song or single tracks of it on a deck | `lesen`, to start `spielen` |
| `deckplan` | puts several sources on decks and starts them together | `lesen`, to start `spielen` |
| **Examine files** | | |
| `aufnahmen_finden` | lists your recordings | `lesen` |
| `datei_untersuchen` | measures length, loudness, tempo, key and how the file changes over time | `analysieren` |
| `einsaetze` | finds the hits and their times | `analysieren` |
| `noten_aus_audio` | reads the notes of a line that plays one note at a time | `analysieren` |
| `spektrum` | shows where the energy sits, and when | `analysieren` |
| `stelle_genau` | looks at the waveform around one spot | `analysieren` |
| `dateien_vergleichen` | compares two files or spots | `analysieren` |
| `analyse_starten` | measures loudness and peak against a target | `analysieren` |
| `quellen_trennen` | separates sustained notes from hits; into four instruments only with an extra model that is not included | `analysieren` |
| **Edit audio** | | |
| `schnitt_lesen` | reads tracks, clips and markers | `lesen` |
| `schnitt_bearbeiten` | places, splits, trims and moves clips, sets levels, effects and automation | `bearbeiten` |
| `schnitt_abspielen` | plays the timeline | `spielen` |
| `schnitt_export` | writes the mix and separate tracks as WAV or FLAC | `exportieren` |
| `schnitt_material` | reshapes vocals or reduces an unwanted noise, always as a new file | `analysieren` |
| **Library, recording, devices** | | |
| `bibliothek_blaettern` | browses tracks, playlists and tags | `lesen` |
| `bibliothek_pflegen` | rates, colors and tags tracks, creates playlists | `bearbeiten` |
| `bibliothek_analyse` | measures tempo and key of many tracks | `analysieren` |
| `aufnahme` | records and sets markers | `aufnehmen` |
| `geraete_system` | shows audio devices, chooses the microphone, scans folders | `system` |
| **Delete and replace** | | |
| `ueberschreiben` | everything that takes something away from you or changes the output; asks you first | `bearbeiten` and `spielen`; for audio devices and saved mixer settings also `system`, for your recording also `aufnehmen` |

There are also four guided workflows: `beobachten` (watch), `datei-analysieren` (analyze a file), `beat-nachbauen` (rebuild a beat) and
`schnitt-exportieren` (export from the Editor). In Claude Code, for example, type `/mcp__hades__datei-analysieren` followed by the path of
the file.
