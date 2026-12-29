# DJ HADES manual

This manual begins with [starting the program](#starting). Then come [Decks and Studio](#1--decks-and-production), the
[piano roll](#2--piano-roll), the [Editor](#3--editor-tools), [mixing loud](#4--mixing-loud), the [AI connection](#5--ai-connection-mcp),
[what it can’t do](#6--what-it-cant-do), a [session to follow along](#7--a-session-to-follow-along) and
[help when something goes wrong](#8--when-something-goes-wrong). Brand new here? Start with [First steps](FIRST-STEPS.md).
This manual is also available in German: [Deutsch](HANDBUCH.md).

## Starting

On Windows and Linux, extract the whole archive and open the folder “DJ HADES” inside it. On a Mac, open the DMG and drag DJ HADES to
Applications.

| | Open | Quit | Songs, library, settings |
|---|---|---|---|
| **Windows** | double-click **DJ HADES** | close the window | `%LOCALAPPDATA%\DJ HADES\daten` |
| **Mac** (Apple M chip, macOS 15 or later) | double-click **DJ HADES** in Applications | close the window | `~/Library/Application Support/DJ HADES/daten` |
| **Linux** | go to this folder in a terminal, then run `./hades-engine`; `./ins-menue.sh` adds it to the application menu | **Ctrl + C** in the terminal | `~/.local/share/dj-hades/daten` |

If your system blocks the first start, `READ ME - LIES MICH.txt` (English in the lower half) next to the program tells you what to do. If
DJ HADES is already running, starting it again only brings its window to the front.

DJ HADES has two parts: the **engine**, which does the computing and plays the sound, and the interface. On Windows and Mac, the interface
has its own window (on Windows it uses Microsoft Edge WebView2). On Linux it opens in your browser. On every system it also runs in an
ordinary browser at `http://127.0.0.1:7788`. On a Mac, use ⌘ for Ctrl, ⇧ for Shift, ⌥ for Alt and ⌫ for Del.

**Your recordings** are in your music folder, under “DJ HADES”. If you want to run DJ HADES from a USB stick on Windows or Linux, create an
empty folder `daten` next to the program: everything then stays in that folder, and recordings go to `aufnahmen` next to it. To use a
completely different location, set the environment variables `HADES_DATEN` and `HADES_AUFNAHMEN`; always set both.

**Real instruments** (choir, piano, organ, strings, brass, guitar, percussion) are included: they are in the folder `klangbaenke` next to
the program, on a Mac inside the app. Only the small version (`-klein` in its name) comes without them, and those sounds stay silent. In
that case, download `DJ-HADES-Klangbaenke.zip` as well and put its folder `klangbaenke` next to the folder `daten` (the table above shows
where that is). It stays there, so for every update the small version is enough. On a Mac, you get there in the Finder with “Go”, “Go to
Folder…”.

**A new version:** unpack it into a new folder; on a Mac it replaces the old one in Applications. Close the old one first, otherwise
starting the new one only brings the old one to the front. Your songs, library and settings are there again right away. An older version
can’t open a song that already uses something new. If you want to be able to go back, copy the folder `daten` before you switch.

**If your disk is filling up:** **Settings → Disk space → Check** counts the files that the app has stored itself and that no song needs
anymore, such as frozen tracks and A/B previews. Nothing is deleted until you confirm with the button next to it; your own exports,
recordings and songs stay. You can free up the most space right after starting the app, because as long as Ctrl + Z can still bring
something back, everything is kept.

The app opens **where you left off**, in Decks, in the Studio or in the Editor, and its window is back the way it was: size, position and
whether it filled the screen. If you have chosen a [startup setup](#4--mixing-loud), it loads that too.

### Words you will see often

| Word | What it means |
|---|---|
| **Pattern** | a few bars that run in a loop; a song has up to eight |
| **Chain**, **Arrangement** | the order in which the patterns play |
| **Automation** | a control that moves by itself while the music plays |
| **Send**, **Return** | how much of a track goes into a shared reverb or echo, and what comes back from there |
| **Stems** | the same song as one file per track |
| **Slices** | the pieces of a recording that has been cut up |
| **Beatgrid** | the beats DJ HADES has found in a track |
| **Hot cue** | a saved spot in a track; one press jumps to it |
| **Key lock** | the tempo changes, the pitch stays |
| **Drop** | the moment when everything comes back in after a break |
| **Acid** | a bubbling bass with a whistling filter |
| **LUFS**, **dBFS** | the units for loudness (LUFS) and for level (dBFS); 0 dBFS is the limit |

---

## 1 · Decks and production

**Mixing.** Two decks by default, up to 16: **Settings → Controls → Number of decks**; if you choose fewer, the last ones are emptied. Each
channel strip has trim, EQ, filter and fader, and the crossfader has three curves (Mix, Club, Cut). Sixteen decks sit in three rows around
the mixer and master: seven each at the top and bottom if the window is wide enough, otherwise six. The grid icon at the top (**Panels**)
opens a menu where you can also choose the shape yourself. A saved layout of the panels stays the way you saved it.

**Keyboard shortcuts in Decks.** **Q** and **P** play decks A and B. Click a deck, and these keys control it: **1** to **8** (hot cues),
**C** (cue), **O** (loop), **Y** (match tempo and phase), comma and period (hold for slower and faster). The arrow keys move the crossfader,
**M** centers it, **/** jumps to the search, the **space bar** starts the Studio. **?** shows all shortcuts, in the Studio and in the Editor
too.

**Zooming.** **Ctrl + wheel**, **Ctrl + plus** and **Ctrl + minus** make everything in Decks smaller or larger, and nothing rearranges
itself: every button stays in its row. **Ctrl + 0** resets it. On a Mac, the three key combinations and the “View” menu in the menu bar work, but the wheel does not. Below 100%, more fits on the screen; above 100%, you scroll vertically and horizontally, and the
header stays in place. If you make the window wider or narrower, Decks adapts. To have it do the same when you zoom: **Settings → View →
Adapt when zooming**.

**A playing deck only gives up its track on the second try.** Clicking A or B in the library, dropping a track, the path field and “Unload”
all ask first: for five seconds, the waveform says “click again to replace it”. A double-click does not count as a second try. A stopped
deck loads right away.

**Previewing.** The triangle in every row of the library plays 30 seconds, starting a third of the way into the track, without taking up a
deck. Press again to stop it; previewing another track replaces it. It is disabled while a deck, the Studio or a recording is running.

**Adding folders and files.** The folder button next to “Scan folder” opens the file dialog; the folder you choose is scanned right away. To
load a single file, use the **File** button in an empty deck. For a track in the Studio or for Kokytos, use “Open file …” at the bottom of
the sample picker. The file does not have to be in the library for that. While the file dialog is open, you can keep using Decks.

**Dragging in from File Explorer.** Drop a file where you need it: a track on a deck, a sound on a track in the grid (on its name or its
steps), a vocal on Kokytos. Drop a file below the last track, and a new track appears with the file on it. A sound on a track can be a
little over half a minute long; Kokytos takes anything longer. Whatever lights up under the pointer takes the file and tells you beforehand
what will happen. The library takes many files and whole folders at once, even when it is docked as a bar at the bottom of the window;
afterwards they are selected. In a browser, the file dialog still opens after you let go, because a browser does not reveal where the file
is.

**Matches deck A or B.** The two badges in the filter bar show what goes with the track on that deck: every tempo that can be matched within
±8%, in the key you are hearing and its neighbors. Search words stay; another click or “Clear filters” removes the filter. If the deck
sounds different in the meantime, the badge switches off, and a click searches again.

**Cueing.** The headphone icon on a channel (PFL) puts that channel in your headphones, even when its fader is down. In the mixer, **Mix**
sets how much you hear of the cued channel and how much of the master, **Level** sets the volume. You choose the device under
**Settings → Audio → Headphones**: channels 3/4 of your sound card or a second device.

**On the deck.** Every deck has EQ, filter, tempo, beat loops, eight hot cues and beat jump. If the app has found no beatgrid in a track,
the loop follows the master tempo or the tempo of the Studio; the loop buttons tell you which.

**Matching loudness.** The small button below the trim measures the track and makes it as loud as the deck that is playing; if none is
playing, it goes to −14 LUFS. It turns a track up by 6 dB at most. If it can’t be done, the tooltip on the button tells you why.

**Looping by hand.** Loop In, Loop Out, a range you drag in the waveform and a new hot cue snap to the beat you are hearing; with `Shift`
they land exactly where your hand was. If you press a shorter or longer loop length (4, then 2, then 1), the running loop keeps its start.

**Hot cues.** A click sets one or jumps to it; one that is set is filled with its color. Right-click or `Del` deletes it. For six seconds,
the button then shows the undo icon: a click, Enter or its number key puts the cue back where it was, `Shift` + click sets a new one right
away.

**Syncing.** In the **Sync** tab of a deck, **Leads** makes it the sync master. **Tempo** and **Phase** match another deck to it once; the
**Hold** switch keeps it locked. Both decks run on the same clock, so nothing drifts apart. The **Master tempo** (under **Tempo** in the
Master panel) applies to all decks together; a deck follows it only when its “Master” button is on, and by default it is off.

**Playing your song on a deck.** An empty deck has a **Studio** button next to “Library” and “File”. Press it, and your song keeps playing
on this deck, with fader, EQ, filter and crossfader like any track, and as loud as before. The eight tiles switch the pattern on the next
downbeat (once you have clicked this deck, **1 to 8** do it too), and the band above them is the **Drop** just for your song. If a track is
already playing, your song waits for the Play button. Ejecting brings it back to the master without a gap; if it is faded out at that
moment, it stops. As long as it is on the deck, the speaker icon in the Studio says “Deck A”: its level now comes from the fader in Decks.
**Adding a track:** load it on the other deck and press **Song** in the Sync row. It runs at your tempo, and when you press Play it starts
on your beat, no matter when you press, even if you checked the spot with Cue first. If you change the tempo of your song, it follows. In a
1/4 or 1/2 loop it only holds the tempo; after that it locks in again. If you change the track’s own tempo, it runs free again.

**Building beats.** That happens in the Studio: eight patterns per song, and the **Arrangement** tab lines them up into a whole song. Every
note has pitch, length and velocity. Besides the devices, there are 46 simple sounds; those that play the same role are equally loud. A deck
can also carry its own sequencer instead of a track.

**The Studio** has a header, below it the tracks at full width (the **rack**) and the **dock** at the bottom; the divider between rack and
dock is called the **seam**. **Decks**, **Studio** and **Editor** are tabs at the top left of the same window; unless you work in a browser,
**Ctrl + 1**, **2** and **3** switch between them too. **Ctrl + period** takes you to the Studio and back. Click a track, and what belongs
to it appears below:

| Tab in the dock | What you do there |
|---|---|
| **Arrangement** | turn the patterns into a whole song: the sections in order at the top, below them one lane per role and device. Press a spot to take it out, press the thin line to bring it back. Above the lanes you drag the **Filter sweep** across the whole song ([more](#from-patterns-to-a-song)) |
| **Device** | the controls of the selected track; while playing, the display shows the real sound (color = setting, white = measurement, amber = now). On Lethe (bass) and Threnos (choir), a **strip locked to the bar** runs along the bottom of the large display. In color, it shows what filter and pitch on the bass, or each voice in the choir, make of the notes, even while stopped. While playing, the measurement lies on top in white; on the bass, the kick is behind it. Drag in the strip to set the filter on the bass or the release on the choir. If the playhead moves on without leaving any white, the track is silent there. The metronome icon on LFO and pulse switches between hertz and beat divisions; the speed stays the same. On a **drum device**, every pad shows what it plays in the two bars shown below, one block per hit, as tall as its velocity; the dark band next to the tools shows the selected drum across the whole pattern, and a click in it jumps there. Double-click resets a knob. **Right-click a control** (also on effects, in the mixer and on the reverb) and you get its value to type in, “To default” and its automation; **drag it with the right mouse button** and it swings in time. A track without a device has the same front: the sound on the left, EQ and filter in the middle, reverb and level on the right |
| **Sounds** | everything a track can play, in eight families; each tile draws its sound, and the strip below it shows how dark or bright it is. **A click only previews**: a short phrase while stopped, or right in the beat on the selected track while playing. The arrow keys move through the tiles, **Enter** keeps a sound, **Esc** goes back to the old one. The buttons on the right write it to the song; if the sound does not suit what the track plays, the filled button leads to a track that fits or to a new one. After that, **“Undo”** appears next to it |
| **Notes** | the piano roll; on drum devices, all drums one below the other. A note that is sounding has a white edge with amber at the front, and in the dark theme it lights up. On the left, the keys of the notes that are sounding light up, and a line points to the pitch: if the note glides or bounces, the line moves with it. **F** switches the lane at the bottom between Velocity, Chance and Automation. In the velocity lane, drag up or down to change the selected columns, drag across to paint a curve, or with Shift a straight line; if several notes are selected, only those change. **Ctrl + D** repeats a selection at the same place in the bar: four kicks start on the downbeat again. Drag with **Ctrl** to move a copy while the notes stay where they are, on drums even to another voice |
| **Automation** | on the left, every automation curve in the pattern; a click opens one, the small box next to it turns it on and off. **New automation** picks a control of the selected track, in the same order as on its device, one of its effects, or the **Club filter** over everything. Automation only applies to its own pattern, even for the level; a filter sweep across the whole song belongs in **Arrangement**. The lane follows the track that is selected in the rack; if nothing on it is automated yet, its controls are listed right away, and the row at the top names the track it writes to. Paint on the right: drag to paint, Shift draws a straight line, a click sets a point. Under the curve is the **sound of the track across all bars**, in its color, even before it plays; where the playhead has been, white shows what was measured. If you drag a filter sweep higher, the overtones below it open up in the same instant (with a high-pass or band-pass only after you let go), and then the app recalculates precisely. “Pass 1” means: in the next cycle it will sound a little different here. The value playing right now is at the top, the value under the mouse is next to the pointer |
| **Ideas** | choose a key, pick from eight chords that fit it, play an arpeggio. Above the picture are the chords of the song: tap one, choose another, and bass, choir and melody follow; on choir tracks, **Hear choir voicing** turns them into four voices ([more](#chord-swaps-and-choir-voicing)). A bass starts with the shape **Root** in the rhythm “Rolling”: one note per chord, between the kicks; with two **Octaves** it jumps. The tab remembers shape and rhythm separately for basses. The shape **Line** rolls an acid line that stays on the root and only breaks out briefly: Density, Accents, Glide and Jumps set what it becomes; a lock holds Rhythm, Pitch or Emphasis while the rest is rolled again. The **folder icon** reads a MIDI file: each track gets a small picture, the bright section in it is the part that fits your pattern, and you can drag it; drums (channel 10) are left out. The shape **Build-up** builds the bars before the drop in one picture ([more](#build-up-and-drop)). What you hear is not in the pattern until you press “Apply”. If you have selected more bars than the pattern has, it grows to that length in the same step; the notes of the other tracks stay where they are |
| **Effects** | the effects of this track in their order; add them on the right, drag one by its header to reorder. Drag in the picture to set the two most important controls; Ctrl + wheel sets the vertical one, Esc cancels the drag. Double-click returns to the state the effect came with: its preset, otherwise the value that was loaded. Every control moves the picture; on phaser and flanger, the notches at the bottom move along while playing. **White is the sound, blue is what the effect does to it.** One measured bar of music runs above each picture: strong blue is what was added (the reverb between the beats), pale blue is what is missing afterwards (the closed step of the gate), and the number says how much louder or quieter the track gets. **Press and hold the strip with the headphones** to hear the track without this effect; the picture then shows it that way. While playing, Filter, Club filter and Talk show the sound itself and, in blue, what they take away from it. Between the effects you see the level that is passing through there |
| **Mixer** | all channel strips with EQ, filter, sends and level; the returns are Reverb, Echo and Shine, plus Pump with the kick and Ducking for a vocal. The EQ is a small curve: grab it on the left, in the middle or on the right and drag up or down; double-click sets the band to neutral. While the song plays, one measured bar of music runs above Reverb, Echo and Shine: white is the whole song, blue the return in it, and the number says how far below the song it is. The level dances in the meter; the pale trail above it falls slowly and shows how loud the last hit was. **In every meter in the app**, green means up to −6 dB, amber up to 0, red above that; on the device and next to the notes, white takes the place of green |
| **Perform** | on the left, the **Club filter** over everything except the kick; next to it, effects that only run while you hold them: Stutter, Tape stop, Reverse, Lift-off, Echo throw and more; across the top, the **Drop** (0 key) |
| **Swing** | swing per pattern, with an amount for each track |

#### Build-up and drop

In the **Ideas** tab, the shape **Build-up** shows the last 1, 2, 4 or 8 bars before the downbeat, one row per ingredient: the **Filter** of
the selected track closes and opens again (the other way around if it is already low), **Kick** and **Bass** drop out and come back on the
downbeat, a **Roll** on snare or clap gets denser, the **Riser** climbs up to the impact, and for one beat there is **Silence**. Click on
the left to turn a row on or off; drag in the picture to set how far it goes and when it starts. **Shift** or **Ctrl + wheel** makes fine
adjustments, a double-click brings back the default, **Esc** cancels the drag. Light is what the song already plays, color is what gets
added, pale is what makes way for it. The three pictures on the left are presets.

“Apply” writes everything at once, and one **Ctrl + Z** undoes it all. With the headphone button next to it, you already hear roll, riser
and impact while the music plays; the filter sweep, the break and the silence can only be heard after you apply. For bars other than the
last ones, first drag across the bar numbers, then press the “Build-up” button there. If another pattern follows in the arrangement, the
impact lands at its start; the sentence below the picture names it. While stopped, a click on a pattern turns the arrangement off: open the
pattern first, then turn the arrangement on.

#### Chord swaps and choir voicing

In the **Ideas** tab, the strip above the picture names the chord the song plays in each bar; a pale name is a guess, because the chord has
no third. Tap a spot, then a chord on the left: **press** to hear it in all tracks, **let go** to take it. Bass, choir and melody follow,
the rhythm stays, **Ctrl + Z** undoes everything. With **Shift**, the chord changes in every bar of the pattern that has it; the strip shows
you first which bars those are. If you choose the old chord again, you get the bar back the way it was. The **Bass** lock leaves the bass
alone; if the bass stays on one note under the other tracks for the whole pattern, the lock closes by itself.

On a choir track, next to **S A T B**, there is a button called **Hear choir voicing**: one click, and bass, tenor, alto and soprano sing
these chords, each voice on its own path. After that, the same button steps through the top voices. S, A, T and B turn voices off for this
track; the **Rhythm** lock keeps the rhythm that is already on the track. **Before** plays the old version so you can compare, and the
picture then shows it in front. If the pattern is playing, the voicing sings right away **instead of** the old notes, on trial: “Before”,
“Discard”, stopping or choosing another track brings them back, and only “Apply” makes it stay.

#### From patterns to a song

The **Arrangement** tab shows the song from start to finish. In the ruler at the top, a curve shows how many parts play at once: if it rises
slowly, the song is easy to follow.

| What | How |
|---|---|
| **Build song** | turns the pattern you see into a whole song, a good five minutes long: just kick and bass for a long time, at most one more element every eight bars, a break with a filter sweep and a build-up, then a second peak with different notes. Your own breaks and second versions are used first, including one that was built for you and that you have kept working on. At first it is only a suggestion: if your pattern is playing, you hear it right away, otherwise with **Start**, the **space bar** or **Listen**; a click in the ruler plays from there. **Another** rolls a new one while it plays, even if all eight slots are full. You can keep changing tempo, controls and notes meanwhile. **Apply** writes it in one step, **Esc** or **Ctrl + Z** leaves everything as it was. Your pattern stays, new notes go to free slots |
| **Paint breaks** | press or drag on a lane; 1, 4, 8 or 16 bars per press. The patterns stay as they are, nothing is deleted |
| **Filter sweep** | drag in the row below the ruler: a straight line across one section or many, and you hear it while you drag, even if only one pattern is playing. In the middle the filter is off; further down the sound gets dull, further up it gets thin. A click sets a point, points can be dragged, **right-click** removes one, the node in the middle of a segment bends it. **While playing, grab the bead at the playhead and ride along:** you hear every move, and when you let go it is there as a line; one Ctrl + Z takes it back. Shift makes finer moves, **Esc** discards. Where the line runs, the pattern’s own filter sweep is off; if you turn the filter by hand while playing, the line takes over again when you let go |
| **Sections** | click to show the pattern, drag to reorder, pull the right edge to repeat, double-click to name it, **Del** takes the section out |
| **Listen from here** | click in the ruler, even while playing |
| **As song** | The Studio captures everything from the first note on, even across stops: pattern changes, mute buttons, your hand on the filter and whatever you added along the way. One press turns that into a song; the time on the button tells you how long it will be. “Condensed” shortens what does not change and moves every entrance to a full eight-bar line; “As played” keeps every bar. **Start over** forgets what has played so far |

“Play song” switches between the song and the single pattern. The export uses whatever is set there.

**A new pattern:** a click on an empty slot (or its number key) creates an empty pattern there, the same length as the one you see, and
opens it. If earlier slots are still unused, they get an empty pattern as well; **Ctrl + Z** undoes it all at once and shows the previous
pattern again. While playing, the old pattern keeps sounding; one more click switches.

**Build and play a beat with eight tiles:** Above the dock are Kick, Bass, Hats, Clap, Percussion, Lead, Pad and Choir. A part that is
playing shows as a small display with the two bars you are hearing; a part that is silent or missing is a button. Press an empty tile to add
a matching sound with notes in the key of your song; one **Ctrl + Z** takes back exactly that. In a new, empty song, the simple tracks you
haven’t touched yet disappear when you do this. Press a full tile to take its part out, and press again to bring it back. If you **hold**
it, the change only lasts while your finger is down: kick gone, let go, kick back. In an empty pattern, a press brings in what the tile
plays in the pattern before it. The small arrow brings the next suggestion, until you change something about it yourself: a note, a control,
its automation or its name. **Right-click** opens its device and notes, or takes all of it out of the pattern. On the keyboard, use
**Shift + 1** to **8**. An amber number on the right means that five or more elements are playing at once. The icon with the four squares in
the seam hides the row.

**Switch patterns on the downbeat:** To the right of the eight patterns at the top, it says “right away” or “4 Bars”; next to an open chain,
you only see the lightning bolt or the number. Click it to set when a pattern you press comes in: right away at the same position (the
default), or from the top at the next full 1, 4, 8 or 16 bars. The waiting tile fills up until then. Press it again to switch right away, or
press the pattern that is playing to cancel.

**Recording:** The round button at the top right records what you hear, the Studio and the decks together. It turns red and counts the time;
as long as there is nothing to hear, it is amber. If the speaker is set to −28 dB, your song is 28 dB quieter in the recording too; the
button shows the value when you point at it. Press again to stop. The line above the dock then tells you the name of the file.

**Rumble and kick:** In Thanatos, the drum device for the club, there is a rumble under the kick: its deep reverb tail. The “like kick”
button sets the pitch of the rumble to that of the kick; if the button is gray, the pitch already matches.

**Draw the kick:** In Thanatos, there is a pencil above the kick’s pitch drop. Press it, and five points sit on the line: drag them, bend
the line between them, or start next to it and draw freely. Every hit from then on sounds like that. The bar is marked along the bottom of
the picture: up to the first mark, 1/16, the space belongs to the kick, after that mostly to the bass. The four buttons next to the pencil
put ready-made shapes on your kick: Whip, Spring, Step and Seesaw. **Ctrl + Z** undoes one drag, and a double-click puts a point back in its
place. The button to the left of the pencil brings back the old kick, with pitch, depth and length as before, and the pencil brings back
yours. That way you can hear old against new.

**Effects on each track:** The decks and the tracks in the Editor have the same ones. The arrows in the header step through presets. You can
automate every control except the synced time:

| Effect | What it’s for | Good to know |
|---|---|---|
| **Club filter** | The filter sweep: left closes it, right thins out the sound, the middle is off | “Bite” saturates before the filter, “Spacing” turns one peak into two (like a vowel). Above 90% resonance it whistles, with the level kept in check. “Depth” and “Cycle” sway it in time, “Follow” opens it with every loud hit; amber shows where it is right now |
| **Tape echo** | An echo whose pitch glides when you turn the time | The small clock switches between synced time and milliseconds, the snowflake freezes the loop, and from 100% feedback it keeps itself going; “Bucket” gets darker the longer the time is. “Head 1” and “Head 2” play in between, at one third and two thirds of the time: one hit turns into triplets |
| **Amp** | A guitar amp with its cabinet, also for bass, kick and vocals | “Clean low” lets the bass run alongside undistorted; all types are equally loud |
| **Frequency shifter** | Everything rises or falls endlessly, or sounds like metal | “Fine” is for swirling, “Wide” for bells; feedback turns it into a staircase |
| **Grain cloud** | Mist, glass rain, breathing backwards | “Hold” (the snowflake) keeps the cloud in place when the sound has already moved on. “Sync” puts the grains on 16th or 8th notes: pattering turns into a rhythm |
| **Talk** | The track speaks vowels in time: for acid, saws and pads | Sixteen fields below the picture, one per step: click for the next vowel, drag to paint, or type a, e, i, o and u; the dice rolls a new sequence. Below 200 Hz everything stays dry |
| **Resonator** | Everything keeps ringing on the notes of a chord: transitions, hats, vocals, acid | It takes the key of your song when you add it; root and chord are lists in the header, and the note button next to them brings the key back. Kick and bass stay dry, and stopping the song damps the strings |
| **Density** | Brings the quiet parts forward while the hits stay as they are: hats, tails, leads, choir | “Lows” is at 0 so that the bass stays put; the picture shows for each band how far it is lifted |
| **Warmth** (“Saturation” in the Editor) | Harmonics for bass, drums and vocals | It gets denser as you turn it up, but hardly louder. While playing, the picture follows the level that really goes in: quiet parts stay round, loud parts turn square |
| **Motion · Beat gate · Distortion** | Chorus and phaser · Rhythm from sustained sounds · Distortion only above the bass | A clean bass with a distorted copy on top of it: the magnet on the distortion lines the two up, otherwise they cancel each other out in the low end |

**Pump** (in the mixer): Click in the “Pump” row to turn it on for a track, drag to set the depth. Below it, “Length” sets how long the
track stays down: short for the bass (0.6) so that its next note comes in at full level, long for pad and choir (1.8 and more) so that they
breathe. In the picture on the right, you drag both at once for the selected track: right is longer, down is deeper. “Velocity” below it
lets a soft kick pump only softly; at 0% every kick pumps the same. The trigger is already there: the kick, shown faintly until your first
move sets it. Above it, “Kick vs. bass” shows whether the two cancel each other out; click one of the two waves to go to its channel strip.
If it says something like “Pitch drop to 62 ms” next to it (that is how fast the kick’s pitch falls from high to low), a click sets the kick
exactly like that, and **Ctrl + Z** takes it back; Shift + click opens the kick.

**Width** (in the mixer): The name of the row on the left is a button. One press, and the whole song opens up over one beat: hats, clap and
lead go left and right, kick and bass stay in the center. Press again to put everything back in the center. **Ctrl + Z** takes it back, even
while it is still opening. On a track’s channel strip, drag to set its own width: below 100% it is narrower, above it wider. On a drum
device, the hats open up and the kick stays put. In mono, the song sounds as before. New drum devices already come wide.

**Ducking** (in the mixer next to “Pump”): As long as nothing is set, the picture shows a faint suggestion; the “Room for …” button accepts
it with one click. Otherwise, choose the vocal under “Room for”, then turn up Reverb, Echo or Shine. While the vocal sings, the returns step
back; in its gaps they come back. “Release” sets how fast. The amber strip shows it live.

**Long notes in the rack:** Click a note’s block to select it; it gets a frame. **Del** or a second click removes it; on a note track, the
second click opens the notes. A new note only appears in a free spot, even when you paint.

**The length of the pattern** is shown on the left above the tracks, even if it is only one bar. “Bar 1–2” is what you see right now, “4
bars” next to it is the whole pattern. **Minus** and **plus** on either side of that number take one bar off the end or add an empty one, as
one step in the history. If there are still notes in the last bar, minus stays disabled.

**Many bars at once:** Above the tracks, you see the whole pattern as a strip. Click to jump there, drag to move the view; drag the edges of
the view and the rack shows more or fewer bars (1 to 32). It is faster with **Ctrl + wheel** over the tracks or with **−** and **+**; a
double-click on the strip brings back the usual width. If you scroll yourself while the song plays, the view stays there until the playhead
comes by.

**A break in two moves:** Drag across the bar numbers to select those bars on all tracks, or click the icon next to the trash can to select
the last bar shown. Eight buttons appear next to it: loop the bars (see the next paragraph), take out the kick with its rumble, take out the
bass, keep only the selected track, clear everything (**Del**), repeat it right after, turn it into a [build-up](#build-up-and-drop),
deselect (**Esc**). The tooltip names the tracks it affects. A held chord continues after the gap, and one **Ctrl + Z** takes back the whole
move.

**Loop bars:** Drag across the bar numbers to select bars, then press **Loop** or **Shift + space bar**: exactly these bars start looping
right away, while you turn knobs, add notes or record automation. A bracket shows them in the grid and in the Notes tab; drag its ends to
make it longer or shorter. **Ctrl + wheel** on the bracket, or turning the wheel while you hold it, halves and doubles it in time: four
bars, two, one, half a bar, one beat and back again. One spin of the wheel upward stops at the length you started with. If you select bars
that reach beyond the loop, the loop follows; if you select some inside it to change them, it stays put. The same button or key turns the
loop off, and the song plays on from where it is.

**Working on the same bars with an AI assistant:** Once [connected](AGENT.md), it works right where you are. Select bars and tell it what
you want: “Make the bass denser here.” It changes exactly these bars. The notes appear in the grid right away. You hear them as soon as the
song gets there, and the line above the dock says what it did: “Agent: denser bass”. **Ctrl + Z** takes it back like one of your own steps.
If you say “take that out again”, it removes only its own change, even if you have kept working since then. “Set it to 145” changes the
tempo of your song. It never takes back your own steps, and as long as you are holding something, it waits.

**Color and height:** A track has the color of its knobs everywhere: in the grid, in the overview, on the pattern tiles, in the piano roll
and in the mixer. If there are only a few tracks, the ones that play in the song are up to twice as tall; the higher a block sits in its
row, the higher the note. Whatever is sounding gets a bright edge.

**What is automated on a track:** To the left of **M**, you see its automation in miniature (if the control swings, the shape of the swing),
and behind the notes it runs along as a fine line. While the song plays, a bead on the line shows where the control is right now. Click the
small picture to open it in the **Automation** tab, click again for the next one on the same track. Dashed means that it is off, for example
because you touched the control yourself. Small movements are enlarged in the grid; the tab shows the real range.

**Only what plays:** Tracks without notes in this pattern look paler. The funnel next to the bar numbers shows how many tracks have notes
right now, and one click hides all the others. The selected track and one you have just added stay visible.

**Several tracks at once:** Press **M** or **S** and drag across the rows. All of them get what the first one gets. You hear it right away,
and one **Ctrl + Z** takes back the whole drag. On the keyboard, **M** and **S** apply to the selected track. **K** jumps to the search
field for sounds: type, then **Shift + Enter** puts the sound on a new track. If you don’t like it, **Ctrl + Z** removes it again, and the
track you were on is selected.

**Rename or remove a track:** At the end of every row, next to the notes, there is a three-dot menu; a right-click on the name opens it too.
**Remove track** takes its notes and automation with it, **Ctrl + Z** brings everything back. A device has its own menu and is removed as a
whole.

**Make a control swing in time:** Drag on the control with the **right mouse button**. It starts to swing right away, as far as your hand
goes, up or down, and the knob moves along. Turn the **mouse wheel** while you drag, and it swings faster or slower. When you let go, the
motion is in the pattern. The menu next to the control has four shapes (Spring, Wave, Ramp, Steps) and eight lengths from 1/16 to eight
bars. In the display, drag to adjust how far it swings; drag back to the fine line to turn it off. Grab the line itself to move the whole
motion. Shift gives you fine control, Esc discards the drag. **To all patterns** takes the motion everywhere; if painted automation would be
lost, the line below tells you first. If the pattern gets longer, the control keeps swinging in the new bars. This works on every control
that can be automated: on devices, on effects and on the club filter. If you turn the control yourself afterwards, your hand takes over, and
the ring on the knob brings the motion back.

**One line in all patterns:** In the three-dot menu of a track or device, **Notes to other patterns** puts its notes into every pattern you
tap. A dot next to the number means that this pattern already has notes of its own, which would be replaced. Sound, automation and the other
tracks stay as they are.

**Find a song:** Click the project name to see all your songs, the last saved first. Type a word or two, and Enter opens the first match.

**Starter projects:** Above your list are six finished songs. A click opens your own copy, and the original stays. If you open the same song
again, you get your copy back as long as you haven’t changed it, otherwise a new one. If it says “2 versions” after the name, each version
has its own pattern. The choir in SpaceDrive needs the sound banks. You may release what you make out of them yourself, but not the songs
themselves; the exact terms are in `ui/startprojekte/LIES-MICH.txt` next to the program (English in the lower half).

**Start the next song:** Below that, there are four ways to begin. The name in the “New song” field applies to each of them and can stay
empty. **New empty** has four simple sounds. **Kick and bass** plays right away: a four-on-the-floor kick and a bouncy bass on the same
note, eight bars at 142 BPM, as loud as a finished track. The bass is open in the dock, ready for you to tweak; everything else is empty.
**New with sound** keeps devices, sounds, mix and tempo and starts with all patterns empty; the open song stays as it is. **Copy** takes
everything along.

**String patterns together:** The icon with the two tiles to the right of the patterns plays all used patterns one after another.
**Ctrl + click** on a pattern adds it to the end, another Ctrl + click on the same one counts it up (×2, ×3). Drag the right edge of an
entry to set its repeats, **Del** takes it out. A long chain scrolls with the mouse wheel; the patterns next to it keep their width.

**Keyboard shortcuts in the Studio:** The **space bar** starts and stops, **Ctrl + Z** undoes, and **Ctrl + S** saves at once whatever is
still waiting, and tells you so (otherwise the Studio saves by itself). **1 to 8** choose the pattern, even right after you have turned a
knob or clicked M, a tile or a tab. The keys only go into a field while you are typing text or a number there; **Enter** completes a number.
If you move to a button with Tab, the space bar presses it. **Ctrl + Z** always applies to what is in front: in the Studio to the song, in
Decks to the layout of the panels. **Ctrl + A** selects all notes of the track shown, **?** shows all keys and gestures.

**Mouse wheel in the Studio:** The wheel alone scrolls and changes nothing. With **Ctrl**, it turns the control under the pointer, also on
the pictures of the device front and on a track’s level bar (add Shift for fine steps). This does not make the page bigger; for that, use
**Ctrl + plus**, **Ctrl + minus** and **Ctrl + 0**. With **Alt**, it moves a note of the acid track by a semitone, in the grid as well as on
the note steps of the front (there, add Shift for an octave).

**Getting started:** Below the last track is **+ Track**. In a song without a device, there are also five family icons beside it (Drums,
Bass, Synth, Pads, Vocal) that open the matching sounds right away. An empty pattern also shows **Copy pattern n here** and **Basic beat**
there; the outline in the grid shows you beforehand where the notes will go. After the copy, the new pattern is the one you are editing.

**Undo** (Ctrl + Z) counts every press: three presses are three steps, even if the first one is still running. The small number on the arrow
tells you how many are still to come. If automation that isn’t saved yet is looping right now, that ends first. Reloading (F5) loses no
note, and **Undo** then carries on where it left off. Only a change to a sound that is just a few seconds old can be missing; **Ctrl + S**
saves it right away.

**As it was:** The seam above the dock shows the waveform of the last sixteen bars. Click a bar to set controls, notes, mix and pattern back
to the way you heard them there, while the song keeps playing; **Ctrl + Z** takes you back to now. **Shift + B** opens the last 160 bars.
Tell your AI assistant: “Bring back how it sounded half a minute ago.” If you have changed something yourself since then, it asks first.

**Messages** appear on their own line above the dock and name the track, the control and the pattern.

**Chance:** Below the notes, the dice opens the **Chance** lane. Drag a column to set how often this note plays, drag across to paint over
several; Shift draws a straight line, Alt ignores the grid. The buttons beside it let the selected notes play only in certain cycles:
**2:4** plays in the second of every four. A cycle is one pass of the pattern. The display below shows the next four cycles, the current one
bright. If you don’t like one, **New roll** rolls them all again; if you do, **Keep cycle** puts exactly this cycle into the next free slot
as a pattern of its own. Such notes are dashed in the piano roll, in the grid and on the device. You can’t freeze them, because a file
sounds the same in every cycle.

**Copying:** **Copy** puts the whole pattern, with its sound and its automation, into the next free slot and never replaces anything; if no
slot is free, it tells you. **×2** doubles notes and automation. Single notes (Ctrl + C, Ctrl + V) can also go to another track or another
pattern. **Whole bars** across all tracks: drag across the bar numbers, then press **Ctrl + C** or **Ctrl + X**. **Ctrl + V** puts them at
the start point (click a bar number) or at the new selection, even in another pattern; press it again to add them right after. Whatever was
there is replaced, and automation doesn’t come along. If the selected bars are not in view, the first press of Ctrl + X, Ctrl + D or Del
brings them into view, and only the second one takes effect. The **trash can** above the tracks clears the selected track in this pattern
and tells you how many notes there were.

You can drag the seam between tracks and dock; the eject icon on the right of the device front pops it out into its own window. New devices
come from the **“Sounds”** tab: choose a sound, then **“New track”** on the right. The phrase you heard is in the pattern right away, in
your key (turn off **“Phrase”** next to it, and the track comes empty); “Undo” takes back both in one step. A drum device only brings its
first figure, the same in every bar; its other tracks are there, empty and ready. The track is named after its sound; if it came empty, the
same button puts the phrase on it afterwards. These are the devices:

| Device | What it’s for |
|---|---|
| Thanatos · Kerberos · Hypnos | Drums: club, analog, light |
| Lethe · Charon | Monophonic bass and lead · Acid (acid track: comes with distortion and delay) |
| **Tantalos** | **Bass from a taut string**: plucked hard, its pitch snaps up and then bounces in time |
| Makaria | Chords and pads |
| **Phlegethon** | **Wavetables**: basses, leads, stabs and pads that change while a note sounds |
| **Empusa** | **The synth that bites**: rolling leads, steel bass, stabs and zaps that tear open and fall with every note |
| Styx | Transitions: riser, downlifter, drop, impact |
| **Threnos** | **Choir** from recordings, polyphonic |
| **Hekate** | The **full ensemble**: choir, strings and brass playing one chord together |
| **Kokytos** | **Your recording on the keys**: record your voice, slice it, let it run in time, play it as a choir |
| Klotho · Misenos · Tisiphone · Elpenor · Asphodelos | Strings · Brass · Electric guitar (guitar wall: comes with distortion) · Piano and organ · Percussion |

**Which control does what on the synths**:

| You want | Do this | Start with |
|---|---|---|
| a lead that screams | **Lethe**, “Dirt” section: turn up “Tear”; “Tear depth” makes it follow the filter envelope | Tear Lead, Scream Lead |
| a thicker or more cutting sound | Lethe “Feedback”: right is thicker, left is more cutting, all the way to a whistle | Ember Bass, Whistle Lead |
| full bass despite high resonance | Lethe, the “Keep bass” switch next to 12/24 dB | Full Bass |
| a wider sound without a second device | Lethe, Mixer: “Swarm” | Swarm Lead, Storm Lead |
| an acid line to start with | **Charon**, the four small pictures below the notes: “Acid Line”, “Stuck on the Root”, “Three against four”, “Answer Up High” | |
| acid that bites | **Charon**, Filter: “Bite” for the edge, “Scream” for the whistle; “Attack” softens the note | Bite, Scream, Tongue |
| acid with a solid low end | **Charon**, the sound “Club Floor”; or with any other sound, turn up “Sub” under Source. It stays low even when the line whistles up high or the filter closes | |
| acid with soft hits in between | **Charon**, Time: turn up “Velocity”, and soft steps get quieter and darker | |
| to see which acid note stands out | **Charon**, “Time” section: one bar made from your notes. `>` means accented; while your hand is on a control, the notes it affects light up | |
| to see what glide, position and velocity do | the “Playing” section on **Lethe**, on the choir and on the sound bank devices: your notes at the top, one column for each hit below. Drag sideways for a longer glide, drag up to make velocity count for more | |
| a gong that the next hit cuts off | **Asphodelos**, Dynamics: set “Damp” to “mutes the previous”; both hits have to be on the same track | |
| a rise with a single move | **Makaria**: “Open” moves filter, width and mix together, even in a held chord | Anthem |
| a note that morphs | **Phlegethon**: drag through the table in the big picture; “Motion” and LFO 1 move through the table | all basses and leads |
| a voice that talks | Phlegethon: set Filter 2 to Vowel and LFO 2 to “Filter 2” | Talking Lead |
| a less smooth sound | “Age” (Lethe, Makaria): every note comes out slightly different | |
| a bass that bounces back like a rubber band | **Lethe**, LFO: **“Bounce”**; add tempo 1/32 (1/16 for long notes), restart “per note” and “Filter” at one to two octaves. In **Phlegethon**, the LFO shape **“Spring”** | Rubber Band, Spring Bass, Jump Bass |
| a bass where the **pitch** swings, not just the filter | **Tantalos**: “Tension” sets how far it snaps up, “Bounce” how strongly it swings afterwards. Hard notes snap up further than soft ones: raise single notes in the “Velocity” lane | Bungee, Jump Rope |
| a sound that tears open and falls on **every note** | **Empusa**: “Bite” sets how far, “Time” next to it how long. “Rebite” makes a held chord grind in time with the song, even when you play it by hand. “Tooth” moves through the overtones without going out of tune. You can automate both | Will-o’-the-Wisp Lead, Grinder, Steel Bass |
| rolling basses that push the same way every time | Lethe, Oscillator: “Start phase” at **“0° on every note”**; “after silence” only works after a rest | Rolling Firm (a new Lethe starts with it) |
| a bass between the kicks | add Lethe or Phlegethon (both start with a rolling bass), then use the “Offbeat” template on the device (only into an empty pattern) or the rhythm “Against the beat” in the “Ideas” tab | Rolling, Rolling Bass |
| a drum pattern to start with | **Thanatos**, the dot pictures on the device: “Club”, “Driving” with ride and snare, “Rolling Drums” with toms and rim; they only write into an empty pattern | |
| a riser that fits any tempo | **Styx**, “Length”: the kits run in bars; press the lit button again for a fixed time in seconds | all kits |

As you step through the presets, the loudness stays about the same: the loudest and the quietest are around 3 dB apart, on all devices and
for the simple sounds too. A preset brings its own reverb; whatever you set on the send yourself stays as it is.

**Tantalos, the plucked string**. The big picture is the string itself; while it plays, it vibrates in slow motion. Drag its tip: sideways
moves the pluck point (bright at the edge, hollow in the middle), up makes it ring longer. To the left of it is the “Pull” picture: drag the
point up for more tension, or to the right to make the pitch arrive later. For rolling 16ths, keep “Pitch time” below 30 ms, otherwise the
pitch is still on its way when the next hit comes. “Sustain” keeps the string ringing as long as the note lasts; Ctrl + wheel on the string
sets it. If a note overlaps the next one, the pitch glides, and the string is not plucked again.

**Empusa, the synth that bites**. The big picture is the wave itself: drag sideways to go from tooth to tooth (the strip with the teeth is
at the bottom; with Shift you stay in between, and two sound at once), drag up for a fuller body, and use Ctrl + wheel for the roughness.
Next to it are the overtones across one beat: the attack is at the front, and toward the back the bite falls. Drag up for more bite,
sideways for more time; all the way to the right, it “stays”. Hard notes bite further than soft ones. “Shot” makes the pitch land on its
note from above or below (the zap; in “Envelope” you drag it by the point on the far left), and with “Glide” above zero, overlapping notes
glide.

**Play your own voice: Kokytos**. Press “Record”, sing or speak, press “Done”: the engine looks for syllables and hits, and each one gets
its own key (from C2 up, one key per slice). “From computer” next to it works the same way and records what other programs are playing.
“Choose recording” takes one of your recordings instead, a vocal you shaped in the Editor or a file from the library; “Open file …” below it
takes any other file from your computer. From File Explorer, just drop the file on Kokytos. The triangle next to an entry previews it, as
long as nothing else is playing. How loud you sing doesn’t matter: Kokytos brings every recording to the same loudness. The microphone is
only open while you record; one that you chose in Settings stays open. Right-click “Record” to choose another one. If the window closes
while you are singing, the recording ends and still lands on the keys.

| You want | Do this | Start with |
|---|---|---|
| **to sing a line and see it as notes** | “Record”, sing, “Done”: the piano roll opens, and every syllable sits on its note in the key of the song and, if the beat was running, right where you sang it. For a recording you have loaded, use the **Melody** button in the bar; with Shift, you keep the semitones you sang. If it sounds too smooth to you, turn up **Natural** in the “Scale” section. Your own notes stay, and a new line takes the place of the old one (Ctrl + Z twice brings it back). Speech stays on the keys until you press “Melody” | Slices on Keys |
| **what is playing in your browser, on your keys** | “From computer”, let the sound play, “Done” (or the red lamp at the top): every slice is on its own key. Your song may play along; it doesn’t end up in the recording, and no microphone is on. Other people’s music belongs to them: you may only publish it with their permission. This only works on Windows. Listening quietly is enough: the sound is recorded before it reaches the Windows volume control. **Melody** and the note button turn it into notes, right where it played against your beat. Some sites don’t hand over their sound; a message then says that there was nothing to hear | Slices on Keys |
| **to sing one syllable differently** | grab it in the notes and drag: higher, and just this syllable sounds higher; longer, and it holds the vowel; moved or copied, it stays the same syllable. A note below it sings the same word along with it. The number after the note name is the syllable’s number; in the **Syllable** field, `+1` takes the next one. If you split slices or join them, every note keeps singing its word | Slices on Keys |
| **your line as a choir** | in the **Ideas** tab, the shape **Choir voicing**: four voices sing along with every syllable, in the chords of the song. Your own line always stays, and if you swap a chord, it moves along | Slices on Keys |
| one recording in several patterns | It belongs to the track, so to all patterns: if you sing it again or record from the computer again, the others play the new one too, and a message names them. If another pattern already plays it on keys, use a second Kokytos for the melody | Slices on Keys |
| slices instead of notes in the pattern | the note button in the bar above the waveform: every slice goes in with its key, right where it is in the recording, the first vowel on the downbeat; a breath or a click before it doesn’t count. If the pattern is too short, it doubles, beat included | Slices on Keys |
| different cuts | drag a boundary, double-click removes it; the blade cuts; “Beats” counts more or fewer hits, 4 · 8 · 16 · 32 split the recording evenly | Slices on Keys |
| one syllable as a melody | Play style **Pitch**: the selected slice spreads across the whole keyboard | One Syllable, All Notes · Standing Vowel |
| **a sentence on your notes** | draw notes, then press **“In order”** in the play style **Pitch**: every note sings the next syllable, the notes of a chord sing the same one; press it again, and the syllables are gone | One Syllable, All Notes |
| to keep length and voice character | Playback **Vocal**: “Pitch” changes only the note, “Throat” only the size of the singer | Giant · Bright Throat |
| a loop that stays in time | Play style **Loop**; the key you press sets where it starts | Synced Loop · Tape in Tempo |
| a chord that speaks the word | Playback **Synth**, play style **Pitch** and “polyphonic”, then hold a chord; “Breath” makes the consonants clearer, and all the way up it whispers | Talking Chord · Whispered Word |
| **a choir that sings your words** | Record a sentence, press **Choir** under “Playback”, hold a chord: real singers sing the first syllable on your notes and hold its vowel until you let go; click in the waveform to choose another one. This press also sets a new Kokytos to **Pitch** and “polyphonic”; if notes there already play slices, set both yourself. You get the whole sentence in two ways: with “In order”, every chord in the pattern sings the next syllable. Or a single chord sings it all, with the slider next to “Beats” all the way to the left and “Sustain” set to “full”. “Throat” makes the choir bigger and darker, “Breath” makes it airier | Choir Says It · Dark Mass |
| an off-key line that fits the song | Playback **Vocal**, then turn up “Pitch snap” in the “Scale” section; it starts in the key of the song: a little pulls gently, all the way up snaps hard | Hard-Tuned |
| **a second and third voice** from one recording | Playback **Vocal**, the third field in the “Scale” section: Third, Fifth, Triad, Octaves or Ensemble, always in the key of the song; “Voices” sets how loud they are | Hard-Tuned |
| long notes that sway, or a voice without any wobble | Playback **Vocal**, in the “Scale” section: “Vibrato” makes them sway (with **Synth** and **Choir** too), “Natural” at 0 smooths the recording out | Standing Vowel |
| to tame sharp “S” sounds, to make a voice raspy | Playback **Vocal**: “Air” in the “Color” section makes hissing sounds and breaths quieter or louder, “Rasp” in the “Vocal” section adds a sub tone underneath | One Syllable, All Notes |
| **one singer to sound like eight** | **“Singers”** at 2 to 8 | Choir from One Voice · The Crowd Calls |
| chopped up in time | “Stutter” (1/4 to 1/64, triplets) and “Gate” | Roll · Tight Gate |

A pale control does nothing in the current setting; hold the pointer over it, and it tells you when it works. The device reads at most 32
seconds at a time; for a longer file, choose the excerpt in the strip below the waveform. “Vocal” needs **one** voice without accompaniment.
If the file goes missing later, only Kokytos stays silent, and it says so.

**The choir: Threnos.** With “Glide” above zero, chords connect note by note, and a note they share stays put; for this, the old chord has
to overlap the new one a little. “H”, “T” and “M” in the “Vowel” section put a consonant in front of the vowel, and “Syllable” sets how
strong it is. Played short (“Short”, “Stab”), the “M” opens in time, even on 16ths. **“Vowel track”** makes a held chord talk: four vowels
take turns at 1/16 to 1/1, all notes together; in the picture, you drag each step to its vowel. “Air” in the “Sound” section gives the choir
shine above 5 kHz. Start with: Ha Calls · Ta on the Beat · Talking Choir · Open Mouth. The same choir sings whole words in Kokytos (Playback
“Choir”).

**The finale: Hekate**. Choir, strings and brass play the same notes. The point in the triangle blends them with one move, “Lower” and
“Higher” add an octave below and above, “Build” makes every held chord swell over 1/2 to 16 bars, and “Impact” makes hard hits bigger.

Threnos, Hekate, Klotho, Misenos, Tisiphone, Elpenor and Asphodelos play real recordings from the folder `klangbaenke`. The small version
comes without it ([where to get it and where to put it](#starting)); these devices then stay silent and say so. The recordings are in memory
only while your song has a note on them or you have their device open. When you open another song, the memory is free again after a little
more than a minute. **All sound banks are free**: their recordings are under CC0 1.0. If you publish a song, you don’t have to credit, ask
or pay anyone for them, and that goes for the choir too. Where they come from is in [LICENSES.md](LICENSES.md). This does not apply to music
and samples you load yourself.

**Reshape vocals**: in the Editor, right-click a clip and choose “Shape vocal …”. The window is called Aglaope. It pulls the notes into the
key, shifts pitch and voice character separately and builds choirs from them; the recording itself stays unchanged. It needs **one** voice
without accompaniment. **Turn a knob, and you hear it**: the preview begins with your first turn, follows your hand and carries on from the
same spot, even when you switch between “Original” and “Shaped”; click in the melody to play from there. If you have stopped the preview, or
if music is playing, your changes stay silent; if you start music, the preview goes quiet. **Drag single notes with the mouse**: every sung
note is a block in the line; grab it and drag it higher or lower. It snaps to the chosen scale; with Alt it stays free, and with Shift it
moves freely and ten times finer. A short tone tells you right away where you are, then the vocal sings from this syllable on, and the
harmonies follow in the scale. Double-click puts the note back, Ctrl + Z takes back the last step in the window until the vocal is on the
clip. What you have dragged but not applied yet waits with the clip, even if you click somewhere else or close the window, until you reload
the page. The wheel zooms in on the line, with Shift it moves the line. When you open a shaped clip, all controls are where they were when
you shaped it. Your AI assistant can shape vocals too: “Bring the vocal to A minor and pull the third syllable to E.” All vocals in a song
sing in **one** key: “A (Song)” comes from the other clips. What you choose by hand applies to the whole saved song, even after you close
it, until you choose the top entry again.

**Sound per pattern**: Every pattern can have its **own sound**: its own device settings, presets and levels. Right-click a pattern button
(or press the menu key on it) to open the sound menu. There you turn **Own sound** on or off, copy the sound **from** pattern n (number
buttons; a dot shows which patterns have a sound of their own) or give it **To all patterns**. Every choice is one undo step. A pattern with
its own sound has the symbol at the top right of its button (a sound pulse above four steps). As soon as one pattern has its own sound, the
device windows belong to the pattern you are **editing**: the header says “Charon | Pattern 3” (in projects without sound per pattern, “All
patterns”), and turning a knob changes only pattern 3. That works even if it had no sound of its own yet; your first turn then creates it.
You hear it right away as long as pattern 3 is playing. If a chain is playing another pattern, the header says “playing in pattern 5”, and
your change takes effect as soon as it is pattern 3’s turn. Choosing another pattern ends a drag that is still running in the old pattern
and shows the values of the new one. In the rack, the level of a device track is the one of the pattern that is playing.

**Own tempo**: In the same menu, **Own tempo** gives this pattern its own tempo, starting with the one it is playing at. The tempo field at
the top then sets only this pattern. One more click, and it plays at the song’s tempo again. A chain plays at **one** tempo: it doesn’t line
up patterns with different tempos, and a message says so.

**Freeze** (the snowflake in the menu next to the pattern buttons): **Track** renders the selected track of this pattern to a file, so your
computer has less to do. Reverb, Echo, Shine and Pump stay live and adjustable. **Pattern** renders everything together, returns included.
**Unfreeze** brings notes and controls back.

**“Start” begins at the start point** if you have set one: to set it, click in the ruler above the notes (it snaps to their grid) or on a
bar number in the rack. You see a green pentagon with a dashed line; the playhead is still the solid line. To move it back to the beginning,
double-click in the ruler, press **Home** or click “Start” in the corner of the ruler. While the song plays, a click doesn’t jump; it sets
where the next start begins. After a stop, the point is still there. It applies per pattern and only as long as the page is open (it is not
saved in any file). In a chain, “Start” begins at the first entry that plays the pattern shown. If the chain doesn’t play that pattern, it
starts from the beginning, and the message line above the dock says so. Without a start point, everything starts from the beginning.

**Listen quietly, export loud**: The speaker in the header shows how loud you are listening. **Ctrl + wheel** over it or over the level
meter next to it changes this by 1 dB per click of the wheel, with Shift by half a dB. Click the speaker to open a picture: the file is at
the top, the line below it is what you hear; drag the line to set it. No song and no rendered file carries this setting, and it stays where
it is after a restart. The meter next to it shows the song itself or the sound you are previewing. **“Full”** gives you the bass back when
you listen quietly; in the file, the bass is not louder. Only the round record button at the top captures what you hear, including this
setting and “Full”. If you send the Studio to a deck under “Output”, that deck’s fader in Decks is the one that counts: the speaker then
says “Deck A” instead of the number, and the song arrives there at full level.

**The Stage**: Click the small swirl on the right of the header, and the song that is playing turns into a galaxy that spins across the
whole screen. Kick and bass are the core, every melody has its arm, and every note lights up there at the radius of its pitch: low inside,
high outside. When you open the filter, the light travels out along the arms. When kick and bass are silent, a ring closes in on the core
during the last two bars before they come back in. Drag to rotate, double-click resets the view, **F** switches between full screen and
window, **Esc** takes you back to the Studio. You can keep playing: the space bar starts and stops, **0** holds the drop, and **1** to **8**
play their pattern from the next downbeat, even in the middle of an arrangement; the arrangement then ends. Shift + 1 to 8 switch Kick, Bass
and the other tiles, as long as the pattern that is open in the Studio is the one that is playing. With the mouse, use the three buttons at
the top right: start, full screen, back. They disappear when something is playing and the mouse is still. In a very dense song, the picture
gets a little softer: the sound comes first.

**Headphones out, headphones in**: If the output device drops out in the middle of a song, the start button says something like
**“Resume at bar 37”** afterwards; a click or the space bar carries on from there. **“From the top”** next to it starts the usual way.
Nothing starts playing by itself. If the device you chose is gone for longer, the default device takes over after about eight seconds, and
the sound lamp says “Headphones missing”. When the headphones are plugged in again and neither the song nor a recording is running, the
sound goes back to them. A recording that is running carries on by itself in a second file.

**Export** (the arrow pointing up in the header) turns the saved song into a file in the library. At the top, a picture shows what goes out:
every pattern of the chain, every break, every pass. Muted tracks are missing from it, and if you left a solo on, you see only that track.
The line above it tells you what will be rendered and how long it will be: “Chain · 208 bars · 5:12” or “Pattern 3 · 4 times 8 bars · 0:55”.

| What | How |
|---|---|
| **Name** | anything you like; if you leave the field empty, the file is named after song, pattern and time |
| **Passes** | 1, 2, 4, 8 or 16; the default is 4, or 1 with the chain on, because one pass of the chain is already the whole song |
| **Seamless** | the file runs as a loop: the reverb from the end is already there at the start, and there is no tail at the end. Off until you turn it on; not for stems |
| **Add to library** | renders; the playhead runs through the picture meanwhile, and the same button cancels |
| **Remember as original** | puts a note next to the WAV, so that an MP3 or an upload copy made later can be matched to it |
| **Deck plan** | starts several beats together on the decks: the plus on a beat or “Project” fills it, and then you see its three steps there |
| **Stems** | one file per track, optionally the way it sounds in the mixer |
| **Rendered beats** | the last 24 with their waveform, even after a reload. The triangle previews 30 seconds, a click in the waveform plays from exactly that spot (only when nothing else is playing); the arrow next to it puts a copy in the place you choose. The deck button loads the beat onto a deck; a deck that is playing only takes it after the second click |

What gets rendered is the saved state of the song in the Studio, not the sequencer of a deck. The beat comes out as loud as you built it, no
matter how quietly you listen; only what would go over 0 dBFS is lowered to −1. If you skip the file and put a part, a pattern or the
project on a deck with “To deck” (Snapshot, Fixed, Project), it plays without Reverb, Echo, Pump and master chain, and 1.9 dB louder: only
the file from “Export” sounds the way you built it. On the deck, its own fader sets the level, not the Studio volume.

**Analysis.** Tempo, beatgrid, key (as a number and a letter, 1A to 12B) and waveform are worked out while loading, measured on the first
**90 seconds**. If the file is longer, the deck tells you so. You can also set tempo and key by hand; the analysis then doesn’t overwrite
them.

**3D view.** The button with the mountains in the header of every deck opens a window of its own: the track as a landscape, time to the
right, bass at the back, height in dBFS. The header of the window shows the position as bar and beat (“T 7.3” is bar 7, beat 3). The
timeline below shows the whole track as a map of the three bands (bass on the outside; where it is missing, the map gets narrow), and the
status line says when the bass goes or comes back next (“Bass out in 6 bars · bar 90”). Click in the timeline to pick a spot, Enter jumps
there. If the deck is playing, only the second Enter jumps, and with a beatgrid it lands on the beat. Drag to rotate, **1**, **2** and **3**
change the view.

| Style | What you see |
|---|---|
| **Surface** · **Lines** | the measured spectrum over time; the wheel scrolls, Ctrl + wheel changes the time span |
| **Landscape** | the same as a soft surface with swells that rise on every beat |
| **Wave** | the sound rolls in from the horizon as water; the front edge is now |
| **Pulse** | only this moment: a surface that the sound sets in motion, the kick in the middle, the mids as a ring around it, the highs at the edge. A bar clock counts the 16 bars of the phrase |
| **Layers** | bass, beat, melody and highs as four plates on top of each other, with their share next to them |
| **Sphere** | a ball of particles: the bass inside, every kick a shock wave, around it the melody in bands (low at the bottom, high at the top), the highs at the pole. On the ring around the equator, a bright dot goes around once in every bar; front and center is the downbeat |
| **Galaxy** | a spiral whose radius is the pitch: the bass inside, the melody further out. Every new note lights a star that turns along and fades away; when the kick comes back after a break, a wave runs through the disk |

All styles show the **file**, not the EQ, filter or effects of the channel. The height is measured only in Surface and Lines; in the other
styles it is shaped for looks. “Bar 1” is the first bar start that was detected, not necessarily the musical downbeat. More than two of
these windows at once are rarely worth it, because they share the graphics chip with Decks: as soon as two decks are playing, each window
draws only every second frame, unless you are working in it.

**Perform.** The hand in the header opens a row of buttons at the bottom edge of the window, with live effects on the master of all decks.
In the Studio, the same row is the “Perform” tab in the dock and acts on your beat. **Press to hold, let go to get the music back**: it has
kept running in time. Stutter (1/4 to 1/32, two triplets) and Beat gate (eight patterns) are strips: slide your finger sideways to change
the length or the pattern without pressing again. Drag up and down to set the amount. There are also Reverse, Tape stop, Spin-up, Crush,
Lift-off (the bass drops out, the reverb hangs on), Dive (the highs sink away) and Echo throw (the last beat echoes on). You can hold up to
three at once. “Right away”, “Beat” and “Bar” set when an effect starts: the moment you press, on the next beat or on the next downbeat. The
lock below them (“Latch”) keeps it on without your finger, and Esc releases everything. While the row has the focus, the effects are on the
keys 1 to 9 and Q to T. Above the row, the Studio shows the last two bars of the master as a waveform: this pass is bright, the previous one
is dimmed, and whatever played while you held an effect has a colored background. The scale follows the level in four steps and changes only
on the downbeat; the current step is at the top right.

**Drop.** Use the wide band above the effects, or the **0** key anywhere in the Studio and in Decks. Hold it: the bass is gone, the beat
turns into a roll, and noise rises for four bars until the tension is at its peak. **Let go whenever you like:** the last beat before the
downbeat is silent, and on the downbeat everything is back and hits hard. In the Studio, press 1 to 8 or a pattern tile while you hold, and
that pattern comes in with the drop (in Decks, 1 to 8 are still the hot cues). The further down the band you go, the weaker it gets. Esc or
sliding off the band cancels it. In Decks, the beat you hear is the one that counts: that of the sync master, otherwise that of the loudest
deck, including your own song if it is on one. Your AI assistant can do it too: “Build up a drop and land in the next pattern.”

**Club filter.** To the left of the effects in the Studio: all the music goes through one filter, while the kick stays put. Drag in the
picture: to the left the sound gets dull, to the right it gets thin, and upward adds resonance; in the center the filter is off. Behind the
curve you see what is getting through right now. **“Center on 1”** lets everything through again on the next downbeat, and the line above it
shows how long that will take. Shift makes the drag fine, Esc cancels it, and a double-click goes to the center. The crossed-out drum at the
top of the filter opens the “Stays put” panel: “Kick”, “Kick and bass”, “Drums”, “nothing” or single tracks. The project remembers what
stays put, and it sounds the same live and in the file. You can also keep a filter sweep: under **Automation**, “New automation”, “Club
filter”, you draw it into the pattern. If you take over while it plays, your hand wins; the ring on the filter (“Switch automation back on”)
turns the automation on again with one click.

**Recording.** Below the decks, in the **Technical** tab: Master, Microphone, or both in two separate files, with markers while you record
and an input meter to set the level beforehand. “Master” records what DJ HADES plays. For your voice, click “Microphone”: it opens, and
closes again after the recording. **If nothing comes in for two seconds, the panel says so,** and one press on “Record my voice” next to the
message turns it into a microphone recording under the same name. If the button with the red dot says “One moment …”, the microphone is
still opening: start singing only when the whole button is red. The round buttons at the top of Decks and the Studio always record what you
hear. If a deck starts the recording automatically, the music is always in it; to add your voice, choose “both”. **If you switch headphones
in the middle of a recording, it continues by itself in a second file,** but only with the same microphone. Until then, the button says
“Stop recording”: one press, and you keep what is already there and nothing more. At the end, the panel lists all parts. If a recording goes
wrong, the reason appears in the panel right away.

---

## 2 · Piano roll

The best place to draw notes is the **Notes** tab in the Studio. The Editor also has a small **Piano roll** of its own below the timeline.
It is collapsed at first and shows two octaves (C3 to B4) and one bar in 16ths.

| What | How |
|---|---|
| Add a note | Click an empty spot |
| Select | Click a note · Ctrl adds or removes single notes · Shift selects up to the note you click · a box selects everything it touches |
| Move | Drag, or use the arrow keys, always the **whole** selection |
| Length and velocity | Drag the right edge · hold Shift and drag up or down; to type both as numbers, use the fields below |
| Delete | Del |
| Move the view | Ctrl + wheel zooms, the wheel scrolls through all pitches, Shift + wheel scrolls sideways |
| Preview | Turn on “Preview” to hear the notes you add or press. It is off by default |
| Save | “Save to project”; “Load from project” loads the saved state |
| Undo | The two buttons, or Ctrl + Z and Ctrl + Y while you work in the piano roll |
| Choose the target | “Global” is the song in the Studio, otherwise it is a deck and its pattern 1 to 8. Switching moves no notes |
| Quantize | “Quantize…” moves notes onto the grid, straight or in triplets, as strongly as you like, with swing and a small random offset (“Humanize”) |
| Notes from audio | “From audio…” reads the notes of a **monophonic** recording, one note at a time; the paler a note, the less certain it is. “As groove” copies only their timing and their strength |

Notes may sit on top of each other and overlap, even two identical ones.

---

## 3 · Editor tools

**Editor** at the top left opens the timeline: eight tracks, **+ Track** below them adds more, up to 64, and up to 4096 bars. Drag music
from the library on the left onto a track; it snaps to the beat, or hold **Alt** to place it freely. Drag the edge of a clip to shorten it;
**W** matches its tempo to the project tempo. The tools Pointer, Blade, Slip and Zoom are on the keys **1** to **4**, and **?** shows all
keys. On the right is the **Inspector** (**I** key): it shows and edits whatever is selected, and opens the areas Sections, Slices, Measure
level, Spectrum, Reverse and Stems.

**On a second screen:** The icon **In its own window** at the top of the Editor takes it out of its tab, and **Back to the tab** brings it
back. Your work moves along each time. While the Editor is out there, its tab takes you to its window.

**The edit cursor** is the one spot everything revolves around: a click in a track or in the ruler sets it (a blue line; hold Alt to ignore
the grid), the space bar plays from it, `S` splits at it, and `Ctrl + V` pastes at it, on the track you clicked last (a wedge on its header
marks it). During playback the playhead moves as a red line, and the edit cursor waits as a dashed line; when the playhead stops, the edit
cursor moves to that spot, and the status bar says so. The arrow keys move it along the grid, `Home` and `End` put it at the start and at
the end. **Markers** are something else: named points on the timeline (`M`), from which the export makes its cue sheet. A **region** (`R`)
gives a stretch of time a name; you can export it on its own, too.

**The time range** selects time instead of clips: **drag in the ruler with Shift**, or click with Shift, and the range reaches from the edit
cursor to your click. It appears as a blue band in the ruler and as a veil over all tracks. While it is there, the usual keys act on it:
`Ctrl + C` copies it (then click anywhere, and `Ctrl + V` pastes it there on the same tracks), `Del` empties it (the time stays as silence),
`Shift + Del` takes out the time (all tracks close the gap), and `L` puts the loop on it. The small tab above the band shows the length: a
click on it (or a right-click in the range) shows all commands, including “Set as export range …”. Drag the tab to move the content; when it
has the focus, the arrow keys do the same, step by step (above a narrow range, the tab shows only its icon, and the length is in the status
bar). If the content would land on something that is already there, the status bar tells you before you let go that the two will crossfade;
if they overlap too much, the move is refused. You can drag both edges, `B` creates a range without the mouse, and `Esc` deselects it. Every
action is one step for `Ctrl + Z`, and after that the range is back where it was before the action. A click on a clip deselects the range:
there is only ever one selection.

**Reordering tracks**: At the left edge of every track header is a narrow handle with a row of dots, next to the color strip.
**Drag it up or down** to put the track in another place. A blue line shows where it will land, the status bar names the place, and `Esc`
cancels. With the keyboard: press `Tab` until you reach the handle, then **arrow up** or **arrow down**, one place per press. The track
takes everything along that belongs to it: clips, name, color, level, pan, height, mute, solo, EQ and filter, its automation lane and its
freeze. A track that is still called “Track 3” becomes “Track 1” when it is at the top; a name of your own stays. The move is **one** step
for `Ctrl + Z`.

The **toolbar** above the tracks shows the commands as buttons, with the key in small letters next to each. If one is gray, it tells you
why.

**Sections.** “Group” turns the selected clips into a section: a dashed tile that you move as a whole and trim from the outside. “Repeat
linked” places it once more with the same content: what you change in one changes in all of them. “Copy independently” makes a separate
copy, “Ungroup” sets the clips free again, and “Open Sections & patterns” takes you inside. Each of these is one step for Ctrl + Z. Sections
can be nested up to four levels deep.

**Slices.** “Suggest” looks for the hits in the selected clip and sets markers; “Sensitivity” and “Spacing” control how many. “Apply” splits
the clip at all markers in **one** step, and “As pattern” turns them into a pattern for the sequencer. You can set the start and length of a
clip to the exact microsecond. With “Zero crossing”, the cut snaps to a spot where it does not click, and “Crossfade” lets the clip before
it overlap.

**Sampling a recording.** Drag it onto a track, select the clip and, under **Slices**, press “Suggest”, then “Apply”. Next, select up to 32
of the pieces and, under “Selection to sampler parts”, press “Check selection”, then “Replace parts”. “To the sampler in Decks” opens the
Studio: your song takes in the slices and saves them. Add some steps and press “Start”. The track keeps its name, for example “Kick”, even
though it now plays your slice.

**Level.** “Measure” shows the loudness (LUFS) and peak of the selected clip; “Loudness” or “Peak” under “Target” brings it to your target
value. The clip’s values also include polarity and time offset, in case two tracks cancel each other out, and the pitch in semitones: with
“Keep length”, the clip stays as long as it was.

**Spectrum.** “In the close-up” shows which tones sound when. Drag a rectangle around a hum or a whistle, listen to it and press “Apply”:
this makes a **new** file without the unwanted tone, the original stays, and Ctrl + Z puts the clip back. Whatever else sounds inside the
rectangle gets quieter too.

**Reverse** adds the selected clip backwards as a new clip, with reverb or echo if you like: the classic riser before something comes in.
**Stems** separates it into sustained and struck sounds, on two new tracks; switch the tool on there first.

**Automation and freezing.** Every track has a lane for its level, its filter or one control of its effects. Set points with the mouse, or
move the control by hand during playback (Touch, Latch or Write). The snowflake renders a track to a file, so your computer has less to do;
press it again to unfreeze the track.

**Exporting.** “Export…” at the top right opens the export panel:

| What | Choice |
|---|---|
| **Range** | the whole timeline, the selection, between two markers, a region or bars; you can also drag the start and end by hand on the waveforms |
| **Sound** | **Editor mix** without the master chain, **Master mix** with a state of it that you capture beforehand |
| **Include** | **Stems** if you like, meaning one file per track, and a cue sheet from your markers; WAV or FLAC |
| **Sample rate, bit format, dither, tail, file name** (click to expand) | 44.1, 48 or 96 kHz, 32-bit float, 24 or 16 bit; dither when the bit format gets smaller; “Tail” also writes what rings out at the end; plus a template for the file name |

If you change something after the preview, listen again; otherwise the panel does not let you export. Afterwards it lists the length, rate
and size of each file; “Done” appears only when every file is confirmed on the disk, and canceling leaves no half-finished file behind. The
finished files are in the library, too. “Load to deck” puts one on a free deck, and “Download a copy” saves a second one wherever you like.

**Undo.** Ctrl + Z and Ctrl + Y go through the steps of this project. Each window has a history of its own.

**Back to yesterday.** Undo works until you quit DJ HADES; if you only close the page in the browser, it works for ten more minutes. After
that, the “Earlier” row in the Studio’s project list helps. It shows up to four points in time. Each one is the song as you found it when
you started the app, before you went on working on it. One click opens that state as a project of its own, and the open one stays as it is.

---

## 4 · Mixing loud

**Output sound.** **Output** in the Master panel sets how the master is limited. **Transparent** is the default: the sound stays as it is,
and only peaks above −1 dBFS are caught. **Saturator** and **Clipper** shape the sound on purpose, and “Drive” sets how much. Higher
settings of the **Limiter** lower this ceiling, and only **Legacy** lets you turn the protection off completely.

**Look-ahead.** The sound comes 1.5 ms later so that the limiter can act in time; the panel shows this as “Look-ahead +1.5 ms”.

**Headroom.** The Master panel shows how far the highest peak still is below the ceiling; “Protection” below it shows how much is being
turned down right now. The level graph shows the last thirty seconds, and the amber dot is the newest value.

**Effects.** The master has one effect: echo in time with the beat, or reverb. **Send** on every channel sets how much of it the channel
gets. Each channel also has an effect of its own in the bottom row of its strip, with type, time as a note value and mix. The echo time
follows the tempo its deck is playing right now.

**Booth.** A third output for the speaker next to you: the same mix with its own volume, independent of the master volume. It runs on
channels 5/6 or on a device of its own.

**Save your setup and load it at startup.** **Decks** in the Master panel saves the whole setup under a name: channel strips, crossfader,
master, headphones, booth, effects and the key lock of each deck, **without** tracks, positions, tempo and patterns. “Load” brings it back.
If you choose a saved setup and press “Load … at startup”, it becomes your **startup setup**: at the next start, the app loads it **once**,
as soon as the output is running, even if the device only appears later; right now, nothing changes in the sound. If the file is missing or
damaged, nothing changes, and the reason is shown there in red. “Load nothing at startup” takes the choice back.

---

## 5 · AI connection (MCP)

`hades-mcp` is a separate, optional program. It sits next to the DJ HADES program (on a Mac in `/Applications/DJ HADES.app/Contents/MacOS`)
and connects it to an AI assistant that speaks the Model Context Protocol. You add it once in your assistant’s program, which then starts it
by itself. How to do that and what you can say to your assistant is in the [guide](AGENT.md).

* **62 tools:** The assistant can read the song, measure what is playing right now, build and change beats, mix, edit audio and export.
* **You decide its rights** when you add it: `lesen` (read), `analysieren` (analyze), `bearbeiten` (edit), `exportieren` (export), `spielen`
  (play), `aufnehmen` (record), `system`. If you name none, it may **only read**.
* **Anything that could take something away from you** goes through a tool of its own. It is marked so that your assistant’s program should
  ask you every time.
* **Undo works the way you know it:** notes and tempo that it changes in your open song are taken back with **Ctrl + Z**.
* **Its provider sees what it reads.** DJ HADES itself sends nothing to the internet; the assistant passes on what it asks for.

---

## 6 · What it can’t do

| Topic | Status |
|---|---|
| MIDI controllers | not supported; the “Ideas” tab reads MIDI **files** |
| Third-party plug-ins | not loaded |
| Dragging files out of the app into File Explorer | not supported; “Export” writes them. Dragging files in works |
| Key lock beyond about ±8% | artifacts are possible, especially on hard attacks |
| Setting the buffer size | not possible; the app decides by itself how much sound it keeps in reserve |
| AAC files | only AAC-LC, mono or stereo, and only for reading, not for export |
| Separation into four instruments | needs a model that is not included; its training data is released for educational use only ([LICENSES.md](LICENSES.md)) |
| Mac and Linux | less tested than Windows. “From computer” exists on Windows only. On Linux there is no window of its own and no file dialog, so dragging files in does not work either. Scan a folder into the library by its path, or load a track in a deck by its path; then choose sounds for a track or for Kokytos from the library |

---

## 7 · A session to follow along

Ten steps across the whole program. You need two tracks and a short drum recording from your collection; WAV, FLAC and MP3 all work.

| # | Step | What you do | What you should see |
|---|---|---|---|
| 1 | **Sounds** | In the Studio, select a track, preview sounds in the **Sounds** tab, keep one with Enter, add a few steps in the grid | The track has the new sound |
| 2 | **Audio excerpt** | In the Editor, drag the drum recording onto a track, open **Slices**, press “Suggest”, then “Apply” | Markers on the hits, the clip is split |
| 3 | **Chord** | Expand the piano roll, add three notes on the **same** 16th | Three notes sit on top of each other |
| 4 | **Sync** | In Decks, load two tracks with different tempos, set a master tempo with the slider under **Tempo** in the Master panel, turn on “Master” on both decks | Both run at the same tempo |
| 5 | **Section** | In the Editor, select two clips, turn them into a **section** and repeat it with “Repeat linked” | Dashed tile; the repeat follows the source |
| 6 | **Automation** | Add a lane and draw a line in it | The value is in its place; Ctrl + Z takes it back |
| 7 | **Export** | Choose a range, turn on **Stems**, choose 24 bit, render | The mix and the stems are there as files |
| 8 | **Restart** | Save the project, quit the app, start it again, open the project | Everything is where it was |
| 9 | **Missing source** | Rename a file that is in use, look at the project, rename it back | Red edge and red hatching on the clip |
| 10 | **AI assistant** | Connect it with the rights `lesen,analysieren,bearbeiten` and ask it to suggest a quantization | The suggestion says how many notes it moves |

---

## 8 · When something goes wrong

| What you see | What helps |
|---|---|
| Blank page after starting | Did you extract the **whole** archive? The folder `ui` must be next to the program |
| Crossed-out speaker on a yellow background in the header | DJ HADES started muted because the environment variable `HADES_STUMM` is set. Remove it and start again |
| “Could not bind port …” | Something is already running on this port, usually DJ HADES itself. Close it. If another program needs the port, give DJ HADES a free one with the environment variable `HADES_ADDR`, for example `127.0.0.1:7799` |
| A project does not load | The message says what cannot be read in the file and in its previous version. The file is never overwritten |
| A track is silent, and the Studio names a missing file | The sample file is missing; all other tracks keep playing. Put it back, then press “Load sound from file” |
| “The latest version of this file is damaged” | The version before it is open; only what was saved last is missing. Press “Got it” and keep working; the damaged file stays next to it |
| “The project file is locked right now” | Another program is holding it, often the virus scanner, or it is read-only. The Studio repeats the action by itself; if the message stays, close the other program and try again |
| You deleted a project by mistake | “Bring back” is below the project list in the Editor, even after a reload: for the three most recent ones, with the rest behind “… more deleted”. If the project was open in the Studio, the message line there tells you at your next action and has the same button. Deleted projects stay for 30 days in the folder `daten` under `projekte`, `geloescht` (500 MiB at most) |
| The window is empty or does not open, but the music plays | If the page crashes, the window reloads it by itself. If that does not help, DJ HADES opens in the browser, and a message window gives the reason and the address. Sound and recording keep running. Leave the empty window open: closing it quits DJ HADES |
| It stutters while your computer is busy with something else | Usually you hear none of it: on Windows, DJ HADES then keeps up to 100 ms of finished sound in reserve. Notes you play on the keys sound a little later during this time; after half a minute of calm everything is back to normal, or after eight minutes if it stutters more often. Latency and dropouts are under **Settings → Audio** |
| You unplugged the headphones or the booth | Only this output goes silent; the main speakers, the recording and the Studio keep running. Plug it back in: it returns by itself as soon as neither a recording nor a song is running |
| Tracks are missing from the library after “Clean up” | Press “Clean up” again: there you find “Bring back …” |
| Pattern buttons in the Studio are gray, and a click does nothing | The line below the pattern buttons gives the reason and has the button that fixes it (Save recording or Discard recording, Reload, Use deck as sequencer, To Decks) |
| “The app is newer than this page” | The page stayed open while a new version started. **Reload** gets the new interface; nothing happens by itself |
| You want to report a bug | `http://127.0.0.1:7788/laufzeit` in the browser shows which version is running. The log for each day is in the folder `daten` under `logs`. Both can contain folder names with your user name |
