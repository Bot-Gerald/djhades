# Make it yours

[Back to the start page](../README.md) · [Manual](MANUAL.md) · [Deutsch](UMBAUEN.md)

DJ HADES is yours, too. Change what you like, build something new, throw out what you don’t need. You don’t have to ask anyone,
and you don’t have to give anything back.

<table>
  <tr>
    <td width="50%" align="center"><picture><source media="(prefers-reduced-motion: reduce)" srcset="bilder/umbau/lila-en-steht.webp"><img src="bilder/umbau/lila-en.webp" alt="DJ HADES all in purple"></picture><br><b>“Make everything purple.”</b><br><sub>One new file with ten lines.</sub></td>
    <td width="50%" align="center"><picture><source media="(prefers-reduced-motion: reduce)" srcset="bilder/umbau/studio-en-steht.webp"><img src="bilder/umbau/studio-en.webp" alt="DJ HADES with only the studio and four tabs"></picture><br><b>“I only need the studio.”</b><br><sub>Decks, editor and six tabs are gone.</sub></td>
  </tr>
</table>

<p align="center"><sub>Both are DJ HADES, really rebuilt, with the recipes from this guide.</sub></p>

## With your coding assistant

You need one that may work on your computer, for example Claude Code or Codex. Give it this sentence:

```text
Get https://github.com/Bot-Gerald/djhades and set it up so we can change it.
Your instructions are there in docs/INSIDE.md. Then I will tell you what I want to be different.
```

And then just tell it:

- “Make everything purple, and the kick white.”
- “I don’t mix. Take out the decks and start in the studio.”
- “Put the drop on the N key.”
- “The reverb is too long for me. Make it shorter.”
- “Build me a device that sounds like rain.”

If you don’t like something, say “Take that back”. It keeps every step. And if you start DJ HADES the usual way, you have the original back at once.

## By hand

**Look and controls** need no build. Everything you see is HTML, CSS and JavaScript in the folder `ui`.

1. Get the source, go into its folder and create an empty folder `daten` there.
2. Close DJ HADES and start it with your folder `ui`.
3. Change a file and press **F5**. On a Mac, open `http://127.0.0.1:7788` in a browser for that.

```powershell
# Windows
git clone https://github.com/Bot-Gerald/djhades; cd djhades; mkdir daten
$env:HADES_UI_DIR = "$PWD\ui"; & "$env:LOCALAPPDATA\Programs\DJ HADES\DJ HADES.exe"
```
```sh
# Mac. On Linux, the program is where you unpacked it.
git clone https://github.com/Bot-Gerald/djhades && cd djhades && mkdir daten
HADES_UI_DIR="$PWD/ui" "/Applications/DJ HADES.app/Contents/MacOS/hades-engine"
```

If your program is somewhere else, put in that place.

**Sound and devices** are written in Rust. How to build them is on the [start page](../README.md#good-to-know) under “Build it yourself”.

The map of the source and the recipes for colors, keys, texts, sounds, devices and effects are in [INSIDE.md](INSIDE.md).

## Your songs stay safe

That is what the empty folder `daten` is for: if you start from the source folder, your version has its own songs, library and settings, and your real ones
stay untouched. To take a song along, copy its file from `daten/projekte`.

## What you may do

| You want to | May you? |
|---|---|
| change, delete and build things for yourself | Yes, anything. |
| make music with it and sell it | Yes. |
| give your version away or sell it | Yes, with its own name and logo. |
| keep your changes to yourself | Yes, as long as you don’t pass your version on. If you do, the files you changed stay open. Files that are entirely new can stay yours even then. |
| use the recordings for choir and instruments | Yes, they are free ([CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/)). |
| pass the six songs on | Yes, unchanged as starter projects, with [their text](../ui/startprojekte/LIES-MICH.txt) next to them. What you make of them yourself, you may publish. |
| give something back | You don’t have to. If you want to: [CONTRIBUTING.md](../CONTRIBUTING.md) |

This is the [Mozilla Public License 2.0](../LICENSE) in plain words. The text of the license applies.

## Passing it on

1. **Its own name, its own logo.** “DJ HADES” and the two-pronged fork stay with the original. You are welcome to add “built from DJ HADES”.
   The covers, the character and the banknote stay with the original, too.
2. **Say where your source is,** most easily with a repository of your own on GitHub.
3. **Leave the license in place:** `LICENSE` and the last line of the start page.

Your assistant finds every spot in [INSIDE.md](INSIDE.md#pass-it-on). It also says how to make a finished package and how to take over new versions of
DJ HADES without losing your changes.
