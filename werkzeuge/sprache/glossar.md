# Englisch in DJ HADES: Stil und feste Wörter

Deutsch bleibt die Ausgangssprache. Englisch steht als Wörterbuch daneben (`ui/sprache/en.json`): links der deutsche Text aus dem Quelltext, rechts der englische.

## Stil

- Kurzes, einfaches amerikanisches Englisch (color, center), so wie gute Musikprogramme reden. „Du“ ist „you“. Keine Werbung, kein Amtsenglisch.
- Satzanfang groß, sonst klein: „New pattern“, nicht „New Pattern“. Tasten sagen, was sie tun: „Save“, „Discard“, „Keep“.
- Beschriftungen sind eng: höchstens so lang wie das Deutsche. Lieber ein gutes kurzes Wort als zwei genaue. Sätze in Hinweisen dürfen fließen.
- `{}` steht für etwas Eingesetztes (Zahl, Name). Alle bleiben erhalten. Braucht das Englische eine andere Reihenfolge, nummeriere sie: `{2} of {1}`.
- Eine Zahl vor einem Hauptwort: schreib die Mehrzahl („{} tracks“), außer der deutsche Text ist ausdrücklich Einzahl.
- Kommazahlen im Text werden Punktzahlen (0,125 → 0.125), „…“ wird “…”, „z. B.“ wird “e.g.”. Einheiten bleiben (dB, Hz, ms, BPM); HT → st, Okt → oct, ct bleibt.
- Tasten: Strg Ctrl · Umschalt Shift · Leertaste Space · Eingabe Enter · Entf Del · Rücktaste Backspace · Pos1 Home · Ende End · Bild auf/ab Page Up/Down · Pfeiltasten arrow keys · Doppelklick double-click · Rechtsklick right-click · Rad wheel.
- Bleibt, wie es ist: DJ HADES, Gerätenamen (Kerberos, Thanatos, Hypnos, Asphodelos, Charon, Lethe, Tantalos, Empusa, Phlegethon, Makaria, Threnos, Hekate, Klotho, Misenos, Tisiphone, Elpenor, Kokytos, Styx), Kick, Snare, Hat, Clap, Rim, Dateinamen, Felder der Suchsprache (`bpm:`, `key:`, `rating:`), Kennungen.
- Ist ein Text schon englisch oder nur eine Kennung, gib ihn unverändert zurück.
- Namen von Klängen (Presets) übersetzt du sinngemäß und kurz: „Großes Aah“ → “Big Aah”, „Club Höhepunkt“ → “Club Peak”.

## Ein Wort, zwei Bedeutungen

„Halten“ ist am Klang Sustain, am Pumpen Hold. Hinter der selteneren Bedeutung steht im Quelltext `\u2060` (im HTML `&#8288;`), im Wörterbuch ist „Halten“ mit diesem Zeichen ein eigener Eintrag. Wer eine weitere Bedeutung braucht, setzt das Zeichen zweimal.

## Feste Wörter

| Deutsch | Englisch |
|---|---|
| Pult (Ort) | Decks |
| Studio · Schnitt (Ort) | Studio · Editor |
| Bibliothek · Einstellungen · Bühne | Library · Settings · Stage |
| Stück | song |
| Titel (in Bibliothek und Deck) | track |
| Spur (im Studio und Editor) | track |
| Muster · Kette · Ablauf · Abschnitt | pattern · chain · arrangement · section |
| Takt · Schlag · Schritt · Sechzehntel · die Eins | bar · beat · step · 16th · the downbeat (kurz: the one) |
| Pause (im Stück) · Höhepunkt · Anlauf · Übergang | break · peak · build-up · transition |
| Fahrt, Reglerfahrt · Fahrten (Reiter) · Filterfahrt | automation · Automation · filter sweep |
| Griffe (Reiter) · Griff (zum Anfassen) | Perform · handle |
| Schwung · Ideen · Klänge · Noten · Gerät (Reiter) | Swing · Ideas · Sounds · Notes · Device |
| Klang | sound |
| Stimme (Klang im Gerät) · Stimme (gesungen) · Stimme (Zeile im Sequenzer) | voice · vocal · part |
| Ton · Tonhöhe · Tonart · Grundton · Tonleiter | note · pitch · key · root · scale |
| Halbton · Oktave · Akkord · Chorsatz | semitone · octave · chord · choir voicing |
| Anschlag (Stärke einer Note) · Anschlag (Teil eines Klangs) · Akzent | velocity · attack · accent |
| Gleiten · gebunden · Dauer, Länge | glide · tied · length |
| anhören, hineinhören (Klang) · Vorhören (Kopfhörer) · Mithören | preview · cue · monitor |
| Pegel · Lautstärke · Lautheit · Spitze | level · volume · loudness · peak |
| Summe · Summenregler · Kanalzug · Rückweg | master · master volume · channel strip · return |
| Raum · Hall · Echo · Glanz · Schimmer · Funkeln | Reverb · reverb · Echo · Shine · Shimmer · Sparkle |
| Fahne · Vorlauf · Größe · Breite | tail · pre-delay · size · width |
| Tiefen · Mitten · Höhen · Hochpass · Tiefpass | lows · mids · highs · high-pass · low-pass |
| Pumpen · Ansprung · Halten · Loslassen | Pump · attack · hold · release |
| Weichen · Platz für X | Ducking · Room for X |
| Schub · Kleber · Wärme · Decke | Push · Glue · Warmth · Ceiling |
| Hülle · Filterhülle · Anstieg · Abfall · Abklingen · Halten · Ausklang | envelope · filter envelope · attack · decay · decay · sustain · release |
| Filter · Resonanz · Tonfolge · Biss · Schreien | filter · resonance · key track · bite · scream |
| Quelle · Stimmung · Vorstufe · Unterton · Drive · Ausgang | source · tune · preamp · sub · drive · output |
| roh · fein | raw · clean |
| Saite · Zupfstelle · Tafel · Einklang · Lage | string · pluck point · table · unison · position |
| Schwingung · Zahn · Körper · Rauheit | wave · tooth · body · roughness |
| Vokal · Vokalspur · Sänger · Schweben · Besetzung · Männer · Frauen | vowel · vowel track · singers · drift · cast · men · women |
| Gehalten · Kurz · Einwurf · Atmend | sustained · short · stab · breathing |
| Geige · Streicher · Blech · Trompete · Klavier · Orgel · E-Gitarre · Chor | violin · strings · brass · trumpet · piano · organ · electric guitar · choir |
| Schnipsel · Kehle · Hauch · Rau | slice · throat · breath · rasp |
| Schlagwerk · Becken · Hat zu · Hat offen · Tom tief/mittel/hoch · Grollen | percussion · cymbal · closed hat · open hat · low/mid/high tom · rumble |
| Tonfahrt · Tiefe · Klick · Druck · Farbe · leise/fest/Akzent | pitch drop · depth · click · drive · tone · soft/firm/accent |
| Fläche (Klang) · Säure · Tiefe (Bassspur) | pad · acid · low |
| Einfrieren · rechnen · Ausgeben · aufnehmen · Aufnahme · Vom Rechner | freeze · render · export · record · recording · From computer |
| Sichern · Übernehmen · Verwerfen · Zurückholen · Rückgängig · Wiederholen | save · apply (bei einem Vorschlag: keep) · discard · bring back · undo · redo |
| Vorher · Anders · So war es · Als Stück | before · another · As it was · As song |
| Löschen · Entfernen · Doppeln · Teilen · Verbinden · Einrasten · Raster | delete · remove · duplicate · split · join · snap · grid |
| Abspielkopf · Einfügestelle · Schleife · Bereich · Marke · Sprung | playhead · edit cursor · loop · range · marker · jump |
| Zeitachse · Blende · Klinge · Naht · Bahn · Spurkopf | timeline · fade · blade · seam · lane · track header |
| Fassung · Stand · Herkunft · Ableitung · Kennung · Auftrag | version · state · origin · derived file · ID · job |
| Ordner · Datei · Speicherplatz · Kiste · Schlagwort · Sterne | folder · file · disk space · crate · tag · stars |
| Gesamttempo · Gleichlauf, Sync · Überblendung · Kopfhörer · Booth | master tempo · sync · crossfade · headphones · booth |
| Ausgabegerät · Abtastrate · Puffer · Aussetzer · Verbindung | output device · sample rate · buffer · dropout · connection |
| Karte (im Pult) · Anordnung · Kachel · Reiter · Vollbild · Dock | panel · layout · tile · tab · full screen · dock |
| Würfeln, Würfel | roll, dice |
| hell · dunkel · Sprache | light · dark · language |
