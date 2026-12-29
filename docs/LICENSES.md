# Licenses

What in DJ HADES comes from others, which license it is under and what follows from that. As of December 26, 2026, compiled from
`Cargo.lock` and the package data of the crates. This list was put together with care, but it is not legal advice.

This is a translation of [LIZENZEN.md](LIZENZEN.md). If the two differ, the German list counts.

---

## The web interface: no third-party library

`ui/` contains **no** third-party library, no `package.json` and no bundler, and it loads nothing from an outside address. Except for two small public-domain
calculations (the OKLab color space and the Mulberry32 random generator, both listed below), everything in it was written for this program: controls, waveform, level meters, state management, and also the random scatter behind grain, sparks and noise.

## The engine: 186 third-party crates

This is how many third-party Rust packages (“crates”) `Cargo.lock` lists. Only some of them are built for each system:

| System | Crates in the build |
|---|---|
| Windows (x86_64) | 123 |
| macOS (aarch64) | 122 |
| Linux (x86_64) | 113 |

### Direct dependencies

| Crate | Version | License | Purpose |
|---|---|---|---|
| `axum` | 0.8.9 | MIT | HTTP and WebSocket server |
| `block2` | 0.6.2 | MIT | Mac only: callbacks through which AppKit and WebKit answer; `cpal` brings it in anyway |
| `cpal` | 0.18.2 | Apache-2.0 | device list, microphone, headphone and booth output through WASAPI; for the main output on Windows only the fallback |
| `dispatch2` | 0.3.1 | Zlib OR Apache-2.0 OR MIT | Mac only: hands tasks to the main thread; `cpal` brings it in anyway |
| `flac-codec` | 1.3.3 | MIT/Apache-2.0, **used under MIT** | FLAC encoder for export |
| `http-body` | 1.1.0 | MIT | the type in which the file service sends out a long file piece by piece; `axum` brings it in anyway |
| `libc` | 0.2.189 | MIT OR Apache-2.0 | Mac and Linux only: free disk space, memory and type of drive; `tokio` brings it in anyway |
| `log` | 0.4.34 | MIT OR Apache-2.0 | takes messages from other crates (`cpal`, `symphonia`) into the log of the engine; included anyway |
| `objc2` | 0.6.4 | MIT | Mac only: the bridge to Objective-C; the audio output uses it too |
| `objc2-app-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Mac only: windows, menu bar, alerts, open and save dialogs |
| `objc2-foundation` | 0.3.2 | MIT | Mac only: strings, URLs and lists from macOS; `cpal` brings it in anyway |
| `objc2-web-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | Mac only: the app’s own window, WebKit shows the interface |
| `rtrb` | 0.4.0 | MIT OR Apache-2.0 | lock-free ring buffer to the audio thread |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | serialization of the protocol messages |
| `serde_json` | 1.0.151 | MIT OR Apache-2.0 | JSON for the protocol and for sidecar files |
| `symphonia` | 0.6.1 | MPL-2.0 | decoder for MP3, WAV, FLAC, OGG, AAC (AAC-LC only, one or two channels), ALAC |
| `thiserror` | 2.0.20 | MIT OR Apache-2.0 | error types in the domain modules |
| `tokio` | 1.53.1 | MIT | asynchronous runtime under the server |
| `tracing` | 0.1.44 | MIT | the calls `info!`, `warn!` and so on; `axum` brings it in anyway |
| `tungstenite` | 0.29.0 (pinned exactly, `=0.29.0`) | MIT OR Apache-2.0 | WebSocket client of the MCP adapter `hades-mcp`; synchronous, without `tokio` |
| `webview2-com` | 0.39.1 | MIT | Windows only: the app’s own window, WebView2 shows the interface |
| `windows` | 0.62.2 | MIT OR Apache-2.0 | Windows only: audio output, windows and display scaling, save and open dialogs, file system, memory, power status and process statistics |

### Built in, but not in any lockfile

`cargo metadata` sees only crates and their own license files. Three third-party parts are built into the programs all the same, and their
texts are included in every package:

| Third-party part | Version | License | Purpose | Text in the package |
|---|---|---|---|---|
| WebView2 loader by Microsoft (`WebView2LoaderStatic.lib`), comes prebuilt with `webview2-com-sys` 0.39.1 | SDK 1.0.3800.47 | BSD-style, three conditions: the notice, conditions and disclaimer must go into the documentation of every redistribution, and Microsoft’s name may not be used for advertising | Windows only: finds and opens the WebView2 runtime for the app’s own window | [LICENSE.txt](lizenztexte/fremdteile/webview2-sdk-1.0.3800.47/LICENSE.txt), [NOTICE.txt](lizenztexte/fremdteile/webview2-sdk-1.0.3800.47/NOTICE.txt) |
| Rust standard library | that of the `rustc` used for the build | MIT OR Apache-2.0; it names its own third-party parts one by one | basis of both programs | `rust-standardbibliothek/COPYRIGHT-library.html` and five full texts, copied from the toolchain when the package is built |
| Queue by Dmitry Vyukov, as source code in `futures-channel` (`src/mpsc/queue.rs`), which comes in through `hyper`; the license files of the crate do not mention him | 2010–2011, in `futures-channel` 0.3.34 | BSD, two conditions: the notice, conditions and disclaimer must go into the documentation of every redistribution | in the server, passes the content of a request from the connection to its recipient | [LICENSE.txt](lizenztexte/fremdteile/vyukov-mpsc/LICENSE.txt) |

The text for the loader comes from the official SDK package of exactly this version; all six binary files in it are bit-identical to those
in the crate. If `webview2-com` is upgraded, the package build stops until the text and the entry (list `linked` in
`docs/lizenztexte/inventar.json`) match the new version. The same applies to any future crate that brings a prebuilt library, and to
`futures-channel`: the text for the queue is the comment at the top of its source file, without the comment marks, and the package build
checks that this file has not changed.

### Breakdown across the whole dependency tree

| License | Crates |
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

**No GPL, no AGPL, no proprietary license, no missing entry.** `r-efi` names `MIT OR Apache-2.0 OR LGPL-2.1-or-later`; that is a choice,
and it is used under MIT. It is in none of the three builds.

### Mac only: the crates around `objc2`

Eleven crates of the Mac build (`objc2`, `block2`, `dispatch2` and eight whose names begin with `objc2-`) are either under MIT alone or
under Zlib, Apache-2.0 or MIT at your option. They are derived from the SDKs in Apple’s Xcode, and in the `LICENSE.md` their author writes
about the Xcode license: “From reading the license, it is unclear whether distributing derived works such as these crates are allowed?”
This question is **not conclusively settled**. The Mac package contains compiled code from these crates; the packages for Windows and Linux
do not ([exact wording](lizenztexte/pakete/objc2-0.6.4/LICENSE.md)). WebKit and AppKit themselves are part of macOS and are never included.

### Linux only: ALSA

`alsa-sys` (MIT) binds to the system library `libasound`, which is under LGPL-2.1. That library is linked dynamically, in the version
installed on the system, and is never included.

## How the conditions are met

In the package, the folder `lizenzen/` is next to the program; in the Mac app it is under `Contents/Resources/`:

```text
lizenzen/LIZENZEN.md                  the German original of this list
lizenzen/LICENSES.md                  this list
lizenzen/UEBERSICHT.md                generated: crate, version, license, texts, where to get the source code
lizenzen/pakete/<crate>-<version>/    the license texts of each crate
lizenzen/lizenztexte/                 third-party parts and sources that no lockfile lists
lizenzen/rust-standardbibliothek/     notices of the standard library
lizenzen/PRIMAER-NACHTRAG.json        origin and checksums of the texts added later
```

**This folder belongs with every copy of the program that is passed on.** The texts come from the crates themselves. Where a crate brings
none, the text from its original repository is in `docs/lizenztexte/`, tied to version and checksum. If one is missing or has been changed,
the package build stops; it also stops as soon as a license requires GPL or AGPL.

### MIT, BSD, ISC, Zlib, Unicode-3.0, BSL-1.0

Include the license text and the copyright notice. `flac-codec` is used under MIT; its notice reads
“Copyright (c) 2017 Brian Langenberger”.

### Apache-2.0

Also include the `NOTICE` file, if there is one, and mark any changes. None of the crates has such a file, and no dependency
is changed.

### MPL-2.0

16 crates are under MPL-2.0:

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

MPL-2.0 is **file-level** copyleft: anyone who changes one of its files must disclose the source of that file. It does **not** carry over to
your own program.

**The rule here is simple: do not fork, use them unchanged.** As long as the crates stay as they are, the only duty left is to
include the license text and a note on where the source code is. That is exactly what happens here: the texts are in `lizenzen/pakete/`, and for
every package, the column “Quelltext” (source code) in `lizenzen/UEBERSICHT.md` leads to the source code of its version (section 3.2(a) of
the MPL).

## Knowledge from others, without their code

Some things are not dependencies but **tuning values** that come from elsewhere. This section says where the numbers come from. They are
measured values, values from standards, and formulas, not recordings and, except for OKLab and Mulberry32 (public domain), not third-party code: if you release a song, you do not have to
credit anyone for any of these rows. For the four sources under MIT, the license text is included; `lizenztexte/inventar.json` names the
address and commit of each repository. Plaits has no license file of its own; there, the text is the header of the source file that was used.

Files without a full path are under `engine/src/`: `geraete/` in `audio/sequenzer/`, `verstaerker/` in `audio/dsp/`.

| What | Origin | License | How it is used |
|---|---|---|---|
| **Numbers from the diode ladder model**: high-pass at 150 Hz in the feedback path of the ladder, output gain `g = ((k/17 − 1)·r + 1)·(1 + r)` (`k` before it is multiplied by the resonance), high-passes at 44.486 and 24.167 Hz before and after the ladder, envelope offset of 0.32 of the envelope depth, lower limit of 200 Hz for the cutoff frequency, square wave shape `−tanh(10^(36.9/20)·saw + 4.37)` (which gives the duty cycle of 0.4688) | Robin Schmidt, Open303 (`rosic_TeeBeeFilter.h`, `rosic_Open303.cpp/.h`, `rosic_MipMappedWaveTable.cpp`), github.com/maddanio/open303 | **MIT** ((c) 2009, [text](lizenztexte/wissen/open303-MIT.txt)) | Numbers and formulas looked up (`geraete/charon.rs`), **no code taken**: the ladder is computed by a separate closed-form TPT solution written for this program (`engine/src/audio/dsp/leiter.rs`), and the high-pass in the feedback path is part of that solution. Credited here. |
| **Freeverb tuning**: eight comb filter lengths (1116…1617), four all-pass lengths (556, 441, 341, 225), `stereospread` 23, all-pass feedback 0.5, `fixedgain` 0.015, `scaleroom` 0.28, `offsetroom` 0.7, `scaledamp` 0.4 | Jezar at Dreampoint, `tuning.h` and `revmodel.cpp` | **Public Domain** | Numbers looked up at the source. The code is **own work** (`engine/src/audio/dsp/hall.rs`). No conditions. |
| **Keys of the content hash**: the four numbers `0x2d358dccaa6c78a5` to `0x4d5a2da51de1aa47` (`engine/src/ressourcen/inhaltshash.rs`) | Wang Yi, wyhash `final_version_4_3`, array `_wyp`, [github.com/wangyi-fudan/wyhash](https://github.com/wangyi-fudan/wyhash) | **The Unlicense** (public domain) | Only the four numbers, checked against the source. The chaining is own work and therefore does not carry the name wyhash. No conditions. |
| **Mixing factors of the repeatable random numbers**: `0x21f0aaad`, `0x735a2d97` (`verstaerker/lautsprecher.rs`, `geraete/probenspiel.rs`, `ui/js/spureffekt-rechnen.js`) and `0x85ebca6b`, `0xc2b2ae35` (`geraete/bausteine.rs`, `geraete/phlegethon_tafeln.rs`, `projekt/geraete.rs`, `analyze/stimme/kern.rs`, `ui/js/geraet-bild-wellentafel.js`) | Chris Wellons, list in the README of [hash-prospector](https://github.com/skeeto/hash-prospector); Austin Appleby, final mix of [MurmurHash3](https://github.com/aappleby/smhasher) | **The Unlicense**; **Public Domain** (file header) | Only the numbers. The increment `0x9e3779b9` is the golden ratio in 32 bits. No conditions. |
| **OKLab color space**: the matrices between linear sRGB and OKLab, both ways (`ui/js/welle3d-glatt.js`) | Björn Ottosson, [A perceptual color space for image processing](https://bottosson.github.io/posts/oklab/), 2020 | **Public Domain**, or MIT | Numbers and method looked up. No conditions. |
| **Mulberry32 random generator**: four lines in `ui/js/noten-rechnen.js` | Tommy Ettinger, [mulberry32.c](https://gist.github.com/tommyettinger/46a874533244883189143505d203312c), 2017; JavaScript version by [bryc](https://github.com/bryc/code/blob/master/jshash/PRNGs.md) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | Calculation taken over. No conditions. |
| **Measurements of the layered sawtooth waves** in the device Makaria: seven frequency offsets, 17 points of the detune curve, weights of center and sides (`geraete/elysion.rs`) | Adam Szabo, “How to Emulate the Super Saw”, bachelor’s thesis, KTH Stockholm 2010 (Table 1, Table 2, Section 3.2) | Measurements from a publication, no program code | Numbers looked up, the calculation is own work. Credited here. |
| **Key profiles for major and minor**: two sets of twelve weights (`engine/src/analyze/tonart.rs`) | Carol Krumhansl and Edward Kessler 1982, cross-checked against two secondary sources | Measurements from a publication, no program code | Numbers looked up, the correlation is own work. Credited here. |
| **Filter values for the peak measurement**: 48 coefficients, four phases of twelve each (`audio/truepeak.rs`, `audio/dsp/summenkette.rs`) | [ITU-R BS.1770-5](https://www.itu.int/rec/R-REC-BS.1770/en) (11/2023), Annex 2 | Values from a standard, no program code | Compared number by number with the text of the standard. The filter is own work. If you release music, you do not have to credit anyone for this. |
| **Weighting curve of the loudness measurement**: two corner frequencies, two Q values, one gain value and one exponent, from which tables 1 and 2 of the same standard are derived for every sample rate (`analyze/lautheit.rs`) | Jan Kokemüller, [libebur128](https://github.com/jiixyj/libebur128) (`ebur128.c`) | **MIT** ((c) 2011, [text](lizenztexte/wissen/libebur128-MIT.txt)) | Six numbers and one filter formula looked up, the calculation is own work. Credited here. If you release music, you do not have to credit anyone for this. |
| **Chorus**: two rates (0.513 and 0.863 Hz) and the limits of the delay time (1.66 and 5.35 ms) (`audio/dsp/bewegung.rs`) | Measurements of an old synthesizer, [Chorus/README.md](https://raw.githubusercontent.com/pendragon-andyh/Juno60/master/Chorus/README.md) | **MIT** ((c) 2015, [text](lizenztexte/wissen/juno60-MIT.txt)) | Four measurements looked up, no code taken. Credited here. If you release music, you do not have to credit anyone for this. |
| **Ensemble**: two rates (0.75 and 6.57 Hz) (`audio/dsp/bewegung.rs`) | Emilie Gillet, [ensemble.h](https://raw.githubusercontent.com/pichenettes/eurorack/master/plaits/dsp/fx/ensemble.h) | **MIT** ((c) 2014, [text](lizenztexte/wissen/plaits-MIT.txt)) | Two numbers looked up, no code taken. Credited here. If you release music, you do not have to credit anyone for this. |
| **Tone controls of the amp**: the six coefficients of the transfer function and the seven component values of the round setting (`audio/dsp/verstaerker/netz.rs`) | David T. Yeh and Julius O. Smith, DAFx-06, Montreal 2006, equation (1) and figure 1, [yeh06_dafx.pdf](https://ccrma.stanford.edu/~dtyeh/papers/yeh06_dafx.pdf) | Formulas from a publication, no program code | Formulas looked up, computed by own code as three one-pole filters in parallel. If you release music, you do not have to credit anyone for this. |
| **Formants of Phlegethon**: the first three resonances of five vowels, aligned with the table (`geraete/phlegethon_tafeln.rs`, `ui/js/geraet-bild-wellentafel.js`), and the three of a male voice on “a” in the picture of Kokytos (`ui/js/geraet-bild-kokytos.js`) | Measurements by Peterson and Barney 1952 (J. Acoust. Soc. Am. 24, pp. 175–184), looked up in the [table of Simon Fraser University](https://www.sfu.ca/sonic-studio-webdav/handbook/Formant.html) | Measurements from a publication, no program code | Numbers looked up, the wavetables are own work; the fourth resonance and the levels are not in the table. If you release music, you do not have to credit anyone for this. |
| **Formants of “Talk”**: five centers, levels and widths per vowel, 75 numbers in all (`audio/dsp/sprechen.rs`, `ui/js/spureffekt-rechnen.js`) | Table of the tenor voice in the [Csound manual, appendix D](https://csound.com/docs/manual/MiscFormants.html) | Measurements from a manual, no program code | Compared number by number with the manual. Filter and sequence are own work. If you release music, you do not have to credit anyone for this. |

### Time stretching

Key lock uses WSOLA, written for this program in `engine/src/audio/dsp/wsola.rs`. The tuning values come from the TSM toolbox by Driedger and
Müller, `audiotsm` and a summary by Umeå University: knowledge, not code. There is no ready-made library in it.

## What is deliberately left out

| What | Why |
|---|---|
| **Code under GPL or AGPL**, including code from other DJ programs | It would put the whole program under that license. Nothing is taken from it: not a single function, not even translated or rebuilt step by step. |
| **Steinberg ASIO SDK** | Its license does not allow unrestricted redistribution. That is why ASIO is not built in; on Windows, the sound goes through WASAPI. |
| **Any npm package, any CDN, any external web font** | The interface stays free of packages. |
| **Any sound with conditions attached** (CC BY, NC, “only with permission”) | Everything you hear is under CC0 1.0 or computed by the program itself: when you release a song, you should not have to credit, ask or pay anyone. |

## Own content that is included

| What | Origin | License |
|---|---|---|
| The 46 presets of the sound palette | made for this program: no samples, no tuning values taken from others | MPL-2.0, like the program |
| The 234 sounds of the devices | control settings made for this program. Where a device plays recordings, they are listed under “Sound banks” (CC0 1.0) | MPL-2.0, like the program. This creates no rights in the music anyone makes with them |
| The test signals of the automated tests | computed at run time (sine, impulse, hits) | MPL-2.0, like the program |
| `ui/klang/uebungsstimme.wav` (eight syllables, 2.8 s) | computed for this program: formant synthesis, no sample and no human voice | CC0 1.0, like everything you hear |
| The English dictionary of the interface: `ui/sprache/en.json` | translated for this program from its own German texts | like the program, MPL-2.0 |
| The logo (a bident in a disc) and the wordmark: `ui/bild/hades.ico`, `ui/bild/zeichen-klein.svg`, `ui/bild/schriftzug.svg`, and `docs/bilder/banner.svg` on the start page | designed for this program: its own geometry, computed from numbers, no font file and no design taken from others | not part of the program’s license: the name and logo stand for this program only. Change it for yourself and you can leave both as they are; if you pass on a modified version, give it a different name and its own logo |
| The pictures on the start page and in the guides in `docs/bilder/` and those of the website in `webseite/seite/` | screenshots of the program with the starter projects, and graphics drawn for it | MPL-2.0, like the program, except for the next four rows |
| The covers: `docs/bilder/stuecke/`, `webseite/seite/bild/tracks/` | part of the songs | not under the MPL: pass them on only with the unmodified DJ HADES, not with a modified version |
| DjJohan’s character and the banknote: `docs/bilder/schein-*.svg`, and `figur.webp` and `schein-*.webp` in `webseite/seite/bild/` | DjJohan’s signature look | not under the MPL: pass them on only with the unmodified DJ HADES, not with a modified version |
| The logos of Spotify, Apple Music, YouTube Music and Amazon Music: `docs/bilder/stuecke/auf-*.svg`, `webseite/seite/bild/dienste/` | unchanged from the services’ own files | not under the MPL: trademarks of their owners. Each one only leads to the song on that service |
| The Rust logo: `docs/bilder/rust-*.svg`, `webseite/seite/zeichen/rust.svg` | Rust Foundation, [rust-artwork](https://github.com/rust-lang/rust-artwork/tree/main/logo), shown here in a different color | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). DJ HADES is not part of the Rust project and not endorsed by it |

## Starter projects

The six songs in `ui/startprojekte/` are music by their authors and are included with their consent. They are **not** under the program’s
license (MPL-2.0) and not under CC0 1.0. Anyone may open them, rework them and publish their own work made from them, but not the songs
themselves. The exact terms are in one place, and they are only changed there: `ui/startprojekte/LIES-MICH.txt`.

They contain notes, knob settings and automation, but no recording and no third-party sample; the engine computes what you hear. Only one
of them has a choir, and it comes from the free sound bank `chor-frei` (below).

## Separation into four instruments: Open-Unmix UMX-HQ

**The model is neither in this repository nor in the package.** Without the model, this separation is not available.

| What | Source | License |
|---|---|---|
| Architecture of the network; the calculation in Rust is own work | [sigsep/open-unmix-pytorch](https://github.com/sigsep/open-unmix-pytorch/tree/fb672c9584997c2b05e148eeaa65b4c23ed4693b) | MIT, [text](lizenztexte/open-unmix-MIT.txt) |
| Weights UMX-HQ 1.0.1 | [Zenodo 3370489](https://zenodo.org/api/records/3370489) | MIT according to Zenodo |
| Training data MUSDB18-HQ | [Zenodo 3338373](https://zenodo.org/api/records/3338373) | for educational purposes only, no commercial use without permission |

It is legally unsettled whether the condition on the training data also applies to the weights. Checksums and origin of the four files are
in `engine/src/analyze/umx/quellen.json`. If you get the weights yourself and pass them on, include the MIT text.

## Sound banks: recordings

**Only completely free sounds**: every sound bank is under CC0 1.0 or computed by the program itself. If you release a song made with one, you do
not have to credit, ask or pay anyone, and the program does not bring it up either. Where the sounds come from is stated only here and in
the `LIZENZ.txt` of each bank.

The sounds are in the folder `klangbaenke/` of the finished packages and in the sound package; they are not in this repository. Each
`bank.json` names its license. If you pass on a bank, it is best to leave `bank.json` and `LIZENZ.txt` with it, but this is not required.

| Bank | Device | Source | License | Conditions |
|---|---|---|---|---|
| Choir, folder `chor-frei` | Threnos, Hekate, Kokytos (Playback “Choir”) | Vowels, sung by 60 to 70 people at GameSoundCon on October 30, 2024, recorded and released by Shane Vincent ([his page](https://www.shanevincentsound.com/recordings/20241030.html), [the same on Freesound](https://freesound.org/people/ShangusBurger/packs/42098/)); all notes are resampled from these recordings | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | none |
| Solo violin, string section | Klotho, Hekate (string section) | [VSCO 2 Community Edition](https://github.com/sgossner/VSCO-2-CE), Versilian Studios / Sam Gossner | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | none |
| Trumpet, brass section | Misenos, Hekate (brass section) | same as Klotho | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | none |
| Electric guitar | Tisiphone | FreePats, [electric guitar, direct](https://github.com/freepats/electric-guitar-FSBS-direct); Karoryfer Lecolds, [collection 1](https://github.com/sfzinstruments/karoryfer.black-and-green-guitars) and [collection 2](https://github.com/sfzinstruments/karoryfer.emilyguitar) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | none |
| Percussion | Asphodelos | [Versilian Community Sample Library](https://github.com/sgossner/VCSL) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | none |
| Piano | Elpenor | [Versilian Community Sample Library](https://github.com/sgossner/VCSL) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | none |
| Organ | Elpenor | Organ recordings by Simon Dalzell (Ivy Audio), granted for use in the [Versilian Community Sample Library](https://github.com/sgossner/VCSL) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | none |

Two sources ask for something in their documentation: VSCO 2 and the organ recordings ask for credit, and VSCO 2 also asks you not to sell
the recordings unchanged. These are requests; CC0 1.0 requires neither.

`LIZENZ.txt` and the field `lizenz` in every `bank.json` name the same license as this table. When checked in December 2026, the pages
of the sources named CC0 1.0.
