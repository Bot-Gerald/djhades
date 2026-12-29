# DJ HADES — Handbuch

Zuerst das [Starten](#starten), dann [Pult und Studio](#1--pult-und-produktion), die [Piano-Roll](#2--piano-roll), der
[Schnitt](#3--die-werkzeuge-der-schnittseite), das [laute Mixen](#4--laut-mixen), der [KI-Anschluss](#5--ki-anschluss-mcp), die
[Grenzen](#6--was-es-nicht-kann), eine [Sitzung zum Nachmachen](#7--eine-sitzung-zum-nachmachen) und Hilfe,
[wenn etwas klemmt](#8--wenn-etwas-klemmt). Ganz neu hier? Fang mit den [Ersten Schritten](ERSTE-SCHRITTE.md) an.
This manual is also available in [English](MANUAL.md).

## Starten

Unter Windows und Linux entpackst du das ganze Archiv und öffnest den Ordner „DJ HADES“ darin. Am Mac öffnest du das DMG und ziehst
DJ HADES in „Programme“.

| | Öffnen | Beenden | Stücke, Bibliothek, Einstellungen |
|---|---|---|---|
| **Windows** | Doppelklick auf **DJ HADES** | das Fenster schließen | `%LOCALAPPDATA%\DJ HADES\daten` |
| **Mac** (M-Prozessor, ab macOS 15) | Doppelklick auf **DJ HADES** in „Programme“ | das Fenster schließen | `~/Library/Application Support/DJ HADES/daten` |
| **Linux** | im Terminal in diesen Ordner gehen, dann `./hades-engine`; `./ins-menue.sh` trägt es ins Anwendungsmenü ein | **Strg + C** im Terminal | `~/.local/share/dj-hades/daten` |

Hält dein System den ersten Start auf, steht in `READ ME - LIES MICH.txt` neben dem Programm, was du tun kannst. Läuft DJ HADES schon, holt ein
zweiter Start nur sein Fenster nach vorn.

DJ HADES hat zwei Teile: die **Engine**, die rechnet und den Ton ausgibt, und die Oberfläche. Unter Windows und am Mac steht die Oberfläche in einem
eigenen Fenster (unter Windows benutzt es Microsoft Edge WebView2), unter Linux geht sie im Browser auf. Überall läuft sie auch in einem
gewöhnlichen Browser unter `http://127.0.0.1:7788`. Am Mac nimmst du ⌘ für Strg, ⇧ für Umschalt, ⌥ für Alt und ⌫ für Entf.

**Deine Aufnahmen** liegen im Musikordner unter „DJ HADES“. Soll DJ HADES unter Windows oder Linux von einem
Stick laufen, leg neben dem Programm einen leeren Ordner `daten` an: Dann bleibt alles darin, und die Aufnahmen kommen in `aufnahmen`
daneben. Einen ganz anderen Ort geben die Umgebungsvariablen `HADES_DATEN` und `HADES_AUFNAHMEN`; setz immer beide.

**Echte Instrumente** (Chor, Klavier, Orgel, Streicher, Blech, Gitarre, Schlagwerk) sind dabei: Sie liegen im Ordner `klangbaenke` neben
dem Programm, am Mac in der App. Nur in der kleinen Fassung (`-klein` im Namen) fehlen sie, und diese Klänge bleiben still. Dann lad
`DJ-HADES-Klangbaenke.zip` dazu und leg den Ordner `klangbaenke` daraus neben den Ordner `daten` (die Tabelle oben zeigt, wo er liegt).
Dort bleibt er, und für jede neue Fassung reicht dir das kleine Paket. Am Mac führt im Finder „Gehe zu“, „Gehe zum Ordner …“ dorthin.

**Eine neue Fassung** entpackst du in einen neuen Ordner; am Mac ersetzt sie die alte in „Programme“. Schließ vorher die alte, sonst holt der Start nur sie nach vorn. Stücke,
Bibliothek und Einstellungen sind gleich wieder da. Eine ältere Fassung öffnet kein Stück, das schon etwas Neues benutzt: Willst du
zurückkönnen, kopiere vor dem Wechsel den Ordner `daten`.

**Wird die Platte voll:** **Einstellungen → Speicherplatz → Nachsehen** zählt, was die App selbst abgelegt hat und kein Stück mehr
braucht, etwa eingefrorene Spuren und Hörproben. Gelöscht wird erst nach der Rückfrage auf der Taste daneben; eigene Ausgaben,
Aufnahmen und Stücke bleiben. Am meisten geht gleich nach dem Start der App, denn solange Strg + Z noch etwas zurückholt, bleibt
alles liegen.

Die App öffnet **dort, wo du zuletzt warst**, im Pult, im Studio oder im Schnitt, und ihr Fenster steht wieder, wie es stand: Größe, Platz
und ob es den Schirm füllte. Hast du ein [Startpult](#4--laut-mixen) gewählt, lädt sie es dazu.

### Wörter, die oft vorkommen

| Wort | Gemeint ist |
|---|---|
| **Muster** | ein paar Takte, die im Kreis laufen; ein Stück hat bis zu acht |
| **Kette**, **Ablauf** | die Reihenfolge, in der die Muster spielen |
| **Fahrt** | ein Regler, der sich im Lauf von selbst bewegt |
| **Send**, **Rückweg** | wie viel einer Spur in einen gemeinsamen Raum oder ein Echo geht, und was von dort zurückkommt |
| **Stems** | dasselbe Stück als eine Datei je Spur |
| **Slices**, **Schnipsel** | die Teile einer zerschnittenen Aufnahme |
| **Beatgrid** | die Schläge, die DJ HADES in einem Titel gefunden hat |
| **Hotcue** | eine gemerkte Stelle im Titel, zu der eine Taste springt |
| **Key-Lock** | das Tempo ändert sich, die Tonhöhe bleibt |
| **Drop** | die Stelle, an der nach einer Pause alles wieder einsetzt |
| **Säure** (Acid) | der blubbernde Bass mit pfeifendem Filter |
| **LUFS**, **dBFS** | Maß für die Lautheit und für den Pegel; 0 dBFS ist die Grenze |

---

## 1 · Pult und Produktion

**Mischen.** Zwei Decks von Haus aus, bis zu 16: **Einstellungen → Bedienung → Zahl der Decks**; nimmst du weniger, werden die letzten
geleert. Jeder Kanalzug hat Trim, EQ, Filter und Fader, der Crossfader drei Kurven (Mix, Club, Cut). Sechzehn Decks stehen in drei Reihen
um Mixer und Master: oben und unten je sieben, wenn das Fenster breit genug ist, sonst je sechs. Das Rasterzeichen oben (**Panels**) öffnet
ein Menü, in dem du die Form auch selbst wählst. Eine gespeicherte Anordnung der Karten bleibt, wie du sie gesichert hast.

**Tasten im Pult.** **Q** und **P** spielen Deck A und B. Klick in ein Deck, dann gehören ihm **1** bis **8** (Hotcues), **C** (Cue),
**O** (Schleife), **Y** (angleichen), Komma und Punkt (gehalten langsamer und schneller). Die Pfeile schieben den Crossfader, **M** stellt
ihn in die Mitte, **/** springt in die Suche, die **Leertaste** startet das Studio. **?** zeigt alle Tasten, auch im Studio und im
Schnitt.

**Zoomen.** **Strg + Rad**, **Strg + Plus** und **Strg + Minus** machen das ganze Pult kleiner oder größer, und nichts baut sich um: Jeder
Knopf bleibt in seiner Reihe. **Strg + 0** stellt es zurück. Am Mac gehen die drei Tasten und das Menü „Darstellung“, nicht das Rad. Unter
100 % passt mehr ins Bild; über 100 % rollst du senkrecht und waagerecht, und die Kopfleiste bleibt stehen. Ziehst du das Fenster breiter
oder schmaler, passt sich das Pult an. Soll es das auch beim Zoomen tun: **Einstellungen → Ansicht → Beim Zoomen anpassen**.

**Ein spielendes Deck gibt sein Stück erst beim zweiten Griff her.** Klick auf A oder B in der Bibliothek, Ablegen,
Pfadfeld und „Entladen“ fragen zuerst: Auf der Welle steht „noch einmal klicken, um es zu ersetzen“, fünf Sekunden
lang. Ein Doppelklick zählt nicht als zweiter Griff; ein stehendes Deck lädt sofort.

**Reinhören.** Das Dreieck in jeder Zeile der Bibliothek spielt 30 Sekunden ab einem Drittel des Titels, ohne ein Deck zu
belegen. Noch ein Druck hält an, ein anderer Titel löst ab. Gesperrt ist es, solange ein Deck, das Studio oder eine Aufnahme
läuft.

**Ordner und Dateien holen.** Der Ordnerknopf neben „Ordner einlesen“ öffnet das Dateifenster; der gewählte Ordner wird gleich eingelesen.
Eine einzelne Datei holt die Taste **Datei** im leeren Deck, für eine Spur oder für Kokytos „Datei öffnen …“ unten in der Samplewahl. In
die Bibliothek muss sie dafür nicht. Solange du suchst, bleibt das Pult frei.

**Aus dem Explorer ziehen.** Lass eine Datei dort los, wo du sie brauchst: einen Titel auf einem Deck, einen Klang auf einer Spur im
Raster (auf ihrem Namen oder ihren Schritten), eine Stimme auf Kokytos. Unter der letzten Spur entsteht eine neue mit der Datei
darauf. Ein Klang auf einer Spur darf eine gute halbe Minute lang sein, Längeres nimmt Kokytos. Was unter der Hand leuchtet, nimmt
sie und sagt vorher, was geschieht. Die Bibliothek nimmt viele Dateien und ganze Ordner auf einmal, auch als Leiste am Fensterboden;
danach sind sie markiert. Im Browser geht nach dem Loslassen noch das Dateifenster auf, denn ein Browser verrät nicht, wo die Datei liegt.

**Passt zu A oder B.** Die zwei Plaketten in der Filterleiste zeigen, was zum Titel auf dem Deck passt: alle Tempi, die sich
mit ±8 % angleichen lassen, in der gehörten Tonart samt Nachbarn. Suchwörter bleiben stehen; noch ein Klick oder „Filter weg“
räumt ab. Klingt das Deck inzwischen anders, geht die Plakette aus, und ein Klick sucht neu.

**Vorhören.** Das Kopfhörerzeichen am Kanal (PFL) legt ihn in den Kopfhörer, auch wenn sein Fader unten steht. Im Mixer stellt **Mix**, wie
viel du vom Vorgehörten und wie viel du von der Summe hörst, **Pegel** die Lautstärke. Das Gerät wählst du unter **Einstellungen → Audio →
Kopfhörer**: Kanal 3/4 deiner Soundkarte oder ein zweites Gerät.

**Am Deck.** Jedes Deck hat EQ, Filter, Tempo, Beatloops, acht Hotcues und Beat-Jump. Hat die App in einem Titel kein Beatgrid gefunden,
richtet sich die Schleife nach dem Gesamttempo oder dem Tempo des Studios; wonach, steht an den Loop-Tasten.

**Angleichen.** Die kleine Taste unter dem Trim misst den Titel und stellt ihn so laut wie das Deck, das gerade klingt; klingt
keines, auf −14 LUFS. Nach oben geht sie höchstens 6 dB. Geht es nicht, sagt der Hinweis an der Taste, warum.

**Schleife von Hand.** Loop In, Loop Out, ein in der Welle aufgezogener Bereich und ein neuer Hotcue rasten auf den Schlag, den
man gerade hört; mit `Umschalt` liegen sie genau dort, wo die Hand war. Eine kürzere oder längere Taste (4, dann 2, dann 1)
behält den Anfang der laufenden Schleife.

**Hotcues.** Ein Klick setzt oder springt, ein gesetzter ist ganz in seiner Farbe; Rechtsklick oder `Entf` löscht. Sechs Sekunden lang trägt der Knopf dann das
Zurück-Zeichen: Klick, Enter oder die Ziffer holt den Cue an seine alte Stelle zurück, `Umschalt` + Klick setzt ihn gleich neu.

**Synchronisieren.** Im Reiter **Sync** eines Decks macht **Führt** es zum Taktgeber. **Tempo** und **Phase** gleichen ein anderes Deck einmal
daran an, **Halten** lässt es dranbleiben. Beide laufen an derselben Uhr, darum läuft nichts auseinander. Das **Gesamttempo** (Klappe
**Tempo** der Master-Karte) gilt für alle zusammen; ein Deck folgt ihm nur mit seinem Knopf „Gesamt“, von Haus aus tut es das nicht.

**Dein Stück auflegen.** Im leeren Deck liegt neben „Bibliothek“ und „Datei“ die Taste **Studio**: Dein Stück läuft auf diesem Deck weiter,
mit Fader, EQ, Filter und Crossfader wie jeder Titel, und so laut wie eben. Die acht Kacheln wechseln das Muster auf der nächsten
Eins (mit der Hand auf diesem Deck auch **1 bis 8**), das Band darüber ist der **Drop** nur für dein Stück. Läuft schon ein Titel,
wartet es auf die Play-Taste. Auswerfen bringt es ohne Lücke zurück auf die Summe; ist es gerade weggeblendet, hält es an. Solange es auf dem Deck liegt, steht im Studio am
Lautsprecher „Deck A“: Dort gilt jetzt der Fader im Pult.
**Einen Titel dazu:** Lade ihn auf das andere Deck und drück in der Reihe Sync auf **Stück**. Er läuft in deinem Tempo, und mit Play
beginnt er auf deinem Schlag, egal wann du drückst, auch wenn du die Stelle vorher mit Cue geprüft hast. Drehst du am Tempo deines
Stücks, geht er mit. Im Loop 1/4 und 1/2 hält er nur das Tempo; danach rastet er wieder ein. Ziehst du an seinem Tempo, ist er wieder
frei.

**Beats bauen.** Das geschieht im Studio: acht Muster je Stück, und der Reiter **Ablauf** reiht sie zu einem Ganzen. Jede Note hat Tonhöhe,
Länge und Anschlag. Neben den Geräten gibt es 46 einfache Klänge, je Rolle gleich laut. Auch ein Deck kann statt eines
Titels einen eigenen Sequenzer tragen.

**Das Studio** hat eine Kopfzeile, darunter die Spuren in voller Breite (das **Rack**) und unten das **Dock**; die Leiste dazwischen
heißt **Naht**. **Pult**, **Studio** und **Schnitt** sind Reiter oben links in demselben Fenster; außerhalb
des Browsers wechseln auch **Strg + 1**, **2** und **3**. **Strg + Punkt** führt ins Studio und zurück. Klick eine Spur an, und unten erscheint, was zu ihr gehört:

| Reiter im Dock | Was man dort macht |
|---|---|
| **Ablauf** | aus den Mustern ein ganzes Stück: oben die Teile in ihrer Reihenfolge, darunter je Aufgabe und Gerät eine Bahn. Ein Druck nimmt eine Stelle weg, ein Druck auf die dünne Linie holt sie zurück. Darüber zieht man die **Filterfahrt** über das ganze Stück ([mehr](#aus-mustern-ein-stück)) |
| **Gerät** | die Regler der gewählten Spur; die Anzeige zeigt im Lauf den echten Klang (Farbe = Einstellung, Weiß = Messung, Bernstein = jetzt). Unten in der großen Anzeige, dem Glas, läuft bei Lethe und Threnos ein **Streifen am Takt**: in Farbe, was Filter und Ton beim Bass und jede Stimme beim Chor aus den Noten machen, auch im Stand; im Lauf liegt die Messung weiß darauf, beim Bass dahinter die Kick. Darin ziehen stellt beim Bass das Filter, beim Chor den Ausklang. Läuft der Zeiger ohne Weiß weiter, klingt die Spur dort nicht. Das Metronom an LFO und Puls wechselt zwischen Hertz und Taktteilung, das Tempo bleibt dabei. Am **Trommelgerät** zeigt jede Taste, was sie in den zwei Takten darunter spielt, je Schlag ein Block, so hoch wie sein Anschlag; das dunkle Band neben den Werkzeugen zeigt die gewählte Trommel über das ganze Muster, ein Klick darin springt dorthin. Doppelklick stellt einen Knopf zurück. **Rechtsklick auf einen Regler** (auch an Effekten, im Mixer und am Raum) zeigt seine Zahl zum Tippen, „Auf Vorgabe“ und seine Fahrt; **rechts gezogen** schwingt er im Takt. Eine Spur ohne Gerät hat dieselbe Front: links der Klang, in der Mitte Klangregelung und Filter, rechts Raum und Pegel |
| **Klänge** | alles, was eine Spur spielen kann, in acht Familien; jede Kachel zeichnet ihren Klang, der Streifen darunter geht von dunkel bis hell. **Ein Klick hört nur an**: im Stand eine kurze Phrase, im Lauf mitten im Beat auf der gewählten Spur. Dort wandern die Pfeiltasten, **Eingabe** behält, **Escape** stellt zurück. Geschrieben wird mit den Griffen rechts; passt der Klang nicht zu dem, was die Spur spielt, führt der gefüllte Griff zur passenden Spur oder auf eine neue. Danach steht daneben **„Zurück“** |
| **Noten** | Notenrolle; bei Trommelgeräten alle Trommeln untereinander. Eine Note, die klingt, hat einen weißen Rand und vorn Bernstein, im dunklen Thema leuchtet sie auf. Links leuchtet, welche Töne gerade klingen, und eine Linie zeigt auf die Höhe des Tons: Gleitet er oder federt er, wandert sie mit. **F** wechselt unten zwischen Anschlag, Chance und Fahrten. In der Anschlagbahn hebt Ziehen die gewählten Säulen, quer ziehen malt eine Kurve, mit Umschalt eine Gerade; sind mehrere Noten gewählt, gilt es nur ihnen. **Strg + D** wiederholt eine Auswahl an derselben Stelle im Takt: Vier Kicks beginnen wieder auf der Eins. Mit **Strg** gezogen bleiben die Noten liegen, und ihre Kopie geht mit, in Trommeln auch auf eine andere Stimme |
| **Fahrten** | links alle Reglerfahrten des Musters mit ihrer Kurve, ein Klick öffnet eine, das kleine Feld daneben schaltet sie an und aus; **Neue Fahrt** wählt einen Regler der gewählten Spur, geordnet wie an ihrem Gerät, einen ihrer Effekte oder den **Clubfilter** über alles. Eine Fahrt gilt nur in ihrem Muster, auch am Pegel; über das ganze Stück fährt das Filter im **Ablauf**. Die Bahn folgt der Spur, die im Rack gewählt ist; fährt an ihr noch nichts, stehen gleich ihre Regler da, und die Reihe am Kopf nennt die Spur, auf die sie schreibt. Rechts malen: Ziehen malt, Umschalt zieht gerade, ein Klick setzt einen Punkt. Unter der Kurve steht der **Klang der Spur über alle Takte**, in ihrer Farbe, schon bevor sie spielt; wo der Abspielkopf war, steht weiß, was gemessen wurde. Ziehst du eine Filterfahrt höher, gehen die Obertöne darunter im selben Bild auf (bei einem Hoch- oder Bandpass erst nach dem Loslassen), und danach rechnet die App genau nach. „Durchgang 1“ heißt: In der nächsten Runde klingt es hier etwas anders. Oben steht der Wert, der gerade klingt, am Zeiger der Wert unter der Maus |
| **Ideen** | Tonart wählen, acht passende Akkorde, Arpeggio. Über dem Bild stehen die Akkorde des Stücks: einen antippen, einen anderen wählen, und Bass, Chor und Melodie gehen mit; auf Chorspuren macht **Chorsatz hören** daraus vier Stimmen ([mehr](#akkorde-tauschen-und-chorsatz)). Ein Bass beginnt mit der Form **Grundton** im Rhythmus „Rollend“: je Akkord ein Ton, zwischen den Kicks; mit zwei **Oktaven** springt er. Form und Rhythmus merkt sich der Reiter für Bässe getrennt. Die Form **Linie** würfelt eine Säurelinie, die am Grundton bleibt und nur kurz ausbricht: Dichte, Akzente, Gleiten und Sprünge stellen, wie sie wird; ein Schloss hält Rhythmus, Töne oder Betonung fest, während der Rest neu fällt. Das **Ordnerzeichen** liest eine MIDI-Datei: je Spur ein kleines Bild, der helle Ausschnitt lässt sich ziehen, Trommeln (Kanal 10) bleiben draußen. Die Form **Aufbau** baut die Takte vor dem Drop in einem Bild ([mehr](#aufbau-und-drop)). Was man hört, steht erst nach „Übernehmen“ im Muster. Sind mehr Takte gewählt, als es hat, wird es im selben Schritt so lang; was andere Spuren haben, bleibt, wo es ist |
| **Effekte** | die Effekte dieser Spur in ihrer Reihenfolge; rechts einsetzen, am Kopf ziehen ordnet um. Im Bild ziehen stellt die zwei wichtigsten Regler, Strg und Rad den senkrechten, Escape nimmt den Zug zurück. Doppelklick stellt auf den Stand zurück, mit dem der Effekt kam: sein Rezept, sonst der geladene Wert. Jeder Regler bewegt das Bild; bei Phaser und Flanger wandern die Kerben am Fuß im Lauf mit. **Weiß ist der Klang, blau ist, was der Effekt mit ihm macht.** Über jedem Bild läuft ein gemessener Takt: satt blau ist dazugekommen (der Hall zwischen den Schlägen), matt blau fehlt danach (der geschlossene Schritt des Tors), und die Zahl sagt, um wie viel lauter oder leiser die Spur dadurch wird. **Den Streifen mit dem Kopfhörer gedrückt halten** lässt sie ohne diesen Effekt hören, und das Bild zeigt sie so. Filter, Clubfilter und Sprechen zeigen im Lauf den Klang selbst und blau, was sie ihm nehmen. Zwischen den Effekten steht der Pegel, der dort gerade durchgeht |
| **Mixer** | alle Kanalzüge mit EQ, Filter, Sends und Pegel; die Rückwege sind Raum, Echo und Glanz, dazu das Pumpen zur Kick und das Weichen für eine Stimme. Der EQ ist eine kleine Kurve: links, Mitte oder rechts anfassen und hoch oder runter ziehen, Doppelklick stellt das Band neutral. Über Raum, Echo und Glanz läuft im Stück ein gemessener Takt: weiß das ganze Stück, blau der Rückweg darin, die Zahl sagt, wie weit er darunter liegt. In der Säule tanzt der Pegel; der blasse Nachlauf darüber fällt langsam und zeigt, wie laut der letzte Schlag war. **In jedem Pegel der App** heißt Grün bis −6 dB, Bernstein bis 0, Rot darüber; am Gerät und neben den Noten steht Weiß für Grün |
| **Griffe** | links der **Clubfilter** über alles außer der Kick; daneben Effekte, die nur laufen, solange man sie hält: Stottern, Bandstopp, Rückwärts, Höhenflug, Echo-Wurf und mehr; quer darüber der **Drop** (Taste 0) |
| **Schwung** | Schwung je Muster mit Anteil je Spur |

#### Aufbau und Drop

Im Reiter **Ideen** zeigt die Form **Aufbau** die letzten 1, 2, 4 oder 8 Takte vor der Eins, je Zutat eine Zeile: Das **Filter** der
gewählten Spur fährt zu und wieder auf (steht es schon tief, umgekehrt), **Kick** und **Bass** gehen heraus und kommen auf der Eins
zurück, ein **Wirbel** auf Snare oder Clap wird dichter, der **Anlauf** steigt bis zum Einschlag, einen Schlag lang ist es **still**.
Links schaltet ein Klick die Zeile, im Bild
zieht man, wie weit und ab wann. **Umschalt** oder **Strg + Rad** stellt fein, ein Doppelklick bringt die Vorgabe zurück, **Esc** bricht
den Zug ab. Hell ist, was das Stück schon spielt, farbig, was dazukommt, blass, was dafür geht. Die drei Bilder links sind Rezepte.

„Übernehmen“ schreibt alles auf einmal, ein **Strg + Z** nimmt alles zurück. Der Kopfhörer daneben spielt im Lauf Wirbel, Anlauf und
Einschlag dazu; die Filterfahrt, die Pause und die Stille hört man erst nach dem Übernehmen. Für andere Takte als die letzten: erst auf
den Taktzahlen ziehen, dann dort den Griff „Aufbau“. Folgt im Ablauf ein anderes Muster, liegt der Einschlag an dessen Anfang; der
Satz unter dem Bild nennt es. Im Stand schaltet ein Klick auf ein Muster
den Ablauf aus: erst das Muster öffnen, dann den Ablauf einschalten.

#### Akkorde tauschen und Chorsatz

Im Reiter **Ideen** nennt die Leiste über dem Bild den Akkord, den das Stück in jedem Takt spielt; ein blasser Name ist vermutet, weil die
Terz fehlt. Eine Stelle antippen, dann links einen Akkord: **Drücken** lässt ihn in allen Spuren hören, **Loslassen** nimmt ihn. Bass, Chor und
Melodie gehen mit, der Rhythmus bleibt, **Strg + Z** nimmt alles zurück. Mit **Umschalt** wechselt der Akkord in jedem Takt des Musters,
der ihn trägt; die Leiste zeigt vorher, welche das sind. Wer wieder den alten Akkord wählt, bekommt den Takt, wie er war. Das
Schloss **Bass** lässt den Bass liegen; steht er unter anderen Spuren im ganzen Muster auf einem Ton, ist es von selbst zu.

Auf einer Chorspur steht neben **S A T B** die Taste **Chorsatz hören**: ein Klick, und Bass, Tenor, Alt und Sopran singen diese Akkorde, jede Stimme
auf ihrem eigenen Weg. Danach blättert dieselbe Taste durch die Oberstimmen. S, A, T und B schalten Stimmen für diese Spur ab; das Schloss
**Rhythmus** behält, was auf der Spur gespielt wird. **Vorher** lässt zum Vergleich das Alte hören, im Bild steht es dann vorn. Läuft das Muster,
singt der Satz sofort **statt** der alten Töne, auf Probe: „Vorher“, „Verwerfen“, ein Halt oder eine andere Spur stellen sie zurück, erst „Übernehmen“
lässt ihn stehen.

#### Aus Mustern ein Stück

Der Reiter **Ablauf** zeigt das Stück von vorn bis hinten. Oben
im Lineal steht als Bogen, wie viele Stimmen zugleich spielen: Steigt er langsam, kann man dem Stück folgen.

| Was | Wie |
|---|---|
| **Stück bauen** | macht aus dem gezeigten Muster ein ganzes Stück, gut fünf Minuten: lange nur Kick und Bass, alle acht Takte höchstens ein Element mehr, eine Pause mit Filterfahrt und Anlauf, danach ein zweiter Höhepunkt mit anderen Tönen. Eigene Pausen und zweite Fassungen haben Vorrang, auch eine gebaute, an der du weitergearbeitet hast. Es ist erst ein Vorschlag: Läuft dein Muster, hörst du ihn sofort, sonst mit **Start**, der **Leertaste** oder **Hören**; ein Klick ins Lineal spielt ab dort. **Anders** würfelt im Lauf neu, auch wenn alle acht Plätze voll sind. Tempo, Regler und Noten kannst du dabei weiter ändern. **Übernehmen** schreibt ihn in einem Schritt, **Esc** oder **Strg + Z** lassen alles, wie es war. Dein Muster bleibt, neue Töne kommen auf freie Plätze |
| **Pausen malen** | Bahn drücken oder ziehen; 1, 4, 8 oder 16 Takte je Druck. Die Muster bleiben, wie sie sind, gelöscht wird nichts |
| **Filterfahrt** | in der Zeile unter dem Lineal ziehen: eine gerade Linie über einen Teil oder viele, schon beim Ziehen zu hören, auch wenn gerade nur ein Muster läuft. Auf der Mitte ist das Filter aus, nach unten wird es dumpf, nach oben dünn. Ein Klick setzt einen Punkt, Punkte lassen sich ziehen, **Rechtsklick** nimmt einen weg, der Knoten mitten in der Strecke biegt sie. **Im Lauf die Perle am Kopf fassen und mitfahren:** Du hörst jede Bewegung, und beim Loslassen steht sie als Linie da, ein Strg + Z nimmt sie zurück; Umschalt fährt fein, **Esc** verwirft. Unter der Linie ruht die Filterfahrt des Musters; dreht man im Lauf am Filter, gibt Loslassen es zurück |
| **Teile** | Klick zeigt sein Muster, Ziehen stellt um, die rechte Kante wiederholt, Doppelklick gibt einen Namen, **Entf** nimmt ihn heraus |
| **Ab hier hören** | Klick ins Lineal, auch mitten im Lauf |
| **Als Stück** | Das Studio schneidet vom ersten Ton an mit, auch über Stopps hinweg: Musterwechsel, Stummtasten, die Hand am Filter und was unterwegs dazukam. Ein Druck legt daraus ein Stück hin, die Zeit am Knopf sagt, wie lang es wird. „Gerafft“ kürzt, was sich nicht ändert, und setzt Einsätze auf die volle Acht; „Wie gespielt“ lässt jeden Takt. **Neu anfangen** vergisst, was bis dahin lief |

„Stück spielen“ schaltet zwischen dem Stück und dem einzelnen Muster um. Ausgegeben wird, was dort steht.

**Ein neues Muster:** Ein Klick auf einen leeren Platz (oder seine Ziffer) legt dort ein leeres Muster an, so lang wie das gezeigte,
und öffnet es. Fehlen Plätze davor, entstehen sie mit; **Strg + Z** nimmt alles zusammen zurück und zeigt wieder das Muster davor.
Im Lauf klingt das alte Muster weiter, noch ein Klick wechselt.

**Den Beat mit acht Kacheln bauen und spielen:** Über dem Dock liegen Kick, Bass, Hats, Clap, Schlagwerk, Lead, Fläche und Chor. Was
spielt, ist ein kleines Display mit den zwei Takten, die gerade klingen; was schweigt oder fehlt, ist eine Taste. Ein Druck auf eine
leere legt einen passenden Klang mit Noten in der Tonart des Stücks dazu, ein **Strg + Z** nimmt genau ihn zurück. In einem neuen,
leeren Stück verschwinden dabei die einfachen Spuren, die du noch nicht angefasst hast. Eine volle nimmt ein Druck heraus und der nächste holt
sie wieder; **halten** gilt nur, solange der Finger liegt: Kick weg, loslassen, Kick da. In einem leeren Muster holt ein Druck, was die
Kachel im Muster davor spielt. Der kleine Pfeil bringt den nächsten Vorschlag, bis du selbst etwas daran änderst, eine Note, einen
Regler, eine Fahrt oder den Namen; **Rechtsklick** öffnet Gerät und Noten oder nimmt alles davon aus dem Muster. Auf den
Tasten ist es **Umschalt + 1** bis **8**. Steht rechts eine Zahl in Bernstein, klingen fünf oder mehr Elemente zugleich. Das Zeichen mit
den vier Feldern in der Naht blendet die Reihe aus.

**Muster auf der Eins wechseln:** Hinter den acht Mustern oben steht „sofort“ oder „4 Takte“, neben einer offenen Kette nur der Blitz oder die
Zahl. Ein Klick darauf stellt, wann ein gedrücktes Muster einsetzt: sofort an derselben Stelle (Vorgabe) oder von vorn auf den nächsten
vollen 1, 4, 8 oder 16 Takten. Die wartende Kachel füllt sich bis dahin; noch einmal drücken wechselt sofort, ein Druck auf das klingende
Muster bricht ab.

**Mitschneiden:** Der runde Knopf oben rechts nimmt auf, was du hörst, Studio und Decks zusammen; er wird rot und zählt mit, bernsteinfarben, solange nichts
zu hören ist. Steht der
Lautsprecher auf −28 dB, ist das Stück auch in der Aufnahme 28 dB leiser; der Knopf nennt den Wert, wenn der Zeiger auf ihm steht.
Noch ein Druck beendet, und über dem Dock steht, wie die Datei heißt.

**Grollen und Kick** — in Thanatos, dem Trommelgerät für den Club, liegt unter der Kick ein Grollen, ihr tiefer Nachhall. Die Taste
„wie Kick“ stellt seinen Ton auf den der Kick; ist sie grau, stimmt er schon.

**Die Kick zeichnen** — in Thanatos sitzt über der Tonfahrt der Kick ein Stift. Ein Druck, und fünf Punkte liegen auf ihrer Linie: ziehen,
die Linie dazwischen biegen, oder daneben ansetzen und frei malen. Jeder nächste Schlag klingt so. Unten im Bild steht der Takt: Bis zum
ersten Strich, 1/16, gehört der Raum der Kick, danach meist dem Bass. Die vier Tasten daneben legen fertige Formen auf deine Kick: Peitsche,
Feder, Stufe, Wippe. **Strg + Z** nimmt einen Zug zurück, ein Doppelklick legt einen Punkt wieder an seinen Platz. Die Taste vor dem Stift
holt die alte Kick zurück, mit Ton, Tiefe und Dauer wie davor, und der Stift wieder deine: So hörst du alt gegen neu.

**Effekte je Spur** — dieselben auch am Deck und auf jeder Schnittspur. Die Pfeile am Kopf blättern durch Rezepte, alle Regler außer der Zeit im Takt lassen sich
fahren:

| Effekt | Wofür | Gut zu wissen |
|---|---|---|
| **Clubfilter** | die Filterfahrt: links zu, rechts dünn, Mitte aus | „Biss“ sättigt davor, „Abstand“ macht aus einer Spitze zwei (Vokal). Über 90 % Resonanz pfeift es, im Pegel gefangen. „Tiefe“ und „Umlauf“ wiegen es im Takt, „Folgt“ öffnet es mit jedem lauten Schlag; Bernstein zeigt, wo es gerade steht |
| **Bandecho** | Echo, dessen Ton beim Drehen der Zeit gleitet | die kleine Uhr wechselt Takt und Millisekunden, die Schneeflocke hält die Schleife an, ab 100 % Rückkopplung trägt sie sich selbst; „Eimer“ wird dunkler, je länger die Zeit ist. „Kopf 1“ und „Kopf 2“ spielen dazwischen, bei einem und zwei Dritteln der Zeit: Aus einem Schlag werden Triolen |
| **Verstärker** | Gitarrenverstärker samt Box, auch für Bass, Kick und Stimme | „Reine Tiefe“ lässt den Bass unverzerrt daneben; alle Arten sind gleich laut |
| **Frequenzschieber** | alles steigt oder fällt ohne Ende, oder klingt wie Metall | fein zum Kreisen, weit für Glocken; Rückkopplung macht die Treppe |
| **Körnerwolke** | Nebel, Glasregen, rückwärts atmen | „Halten“ (Schneeflocke) lässt die Wolke stehen, wenn der Klang schon weiter ist. „Takt“ legt die Körner auf Sechzehntel oder Achtel: Aus Prasseln wird ein Rhythmus |
| **Sprechen** | die Spur spricht im Takt Vokale: für Säure, Säge und Fläche | sechzehn Felder unter dem Bild, eines je Schritt: Klick nimmt den nächsten Vokal, Ziehen malt, auf den Tasten schreiben a, e, i, o und u; der Würfel wirft eine neue Folge. Unter 200 Hz bleibt alles trocken |
| **Klangkörper** | alles klingt auf den Tönen eines Akkords nach: Übergänge, Hats, Stimmen, Säure | nimmt beim Einsetzen die Tonart des Stücks; Grundton und Akkord stehen als Listen am Kopf, die Notentaste daneben holt die Tonart zurück. Kick und Bass bleiben trocken, Stopp dämpft die Saiten |
| **Dichte** | holt das Leise nach vorn, die Schläge bleiben, wie sie sind: Hats, Fahnen, Leads, Chor | „Tiefen“ steht auf 0, damit der Bass stehen bleibt; das Bild zeigt je Band, wie weit es gehoben wird |
| **Wärme** (im Schnitt „Sättigung“) | Obertöne für Bass, Trommeln und Stimme | wird beim Aufdrehen dichter, kaum lauter. Im Lauf steht das Bild auf dem Pegel, der wirklich hineingeht: Leises bleibt rund, Lautes wird eckig |
| **Bewegung · Takttor · Verzerrer** | Chorus und Phaser · Rhythmus aus stehenden Klängen · Zerrung nur über dem Bass | sauberer Bass und verzerrte Kopie übereinander: Der Magnet am Verzerrer richtet beide aus, sonst löschen sie sich im Bass aus |

**Pumpen** (im Mixer): Ein Klick in die Zeile „Pumpen“ schaltet es für eine Spur an, ziehen stellt die Tiefe. Darunter stellt „Länge“, wie
lange die Spur wegbleibt: Bass kurz (0,6), damit seine nächste Note voll kommt, Fläche und Chor lang (1,8 und mehr), damit sie
atmen. Im Bild rechts zieht die Hand beides zugleich, für die gewählte Spur: nach rechts länger, nach unten tiefer. „Anschlag“
darunter lässt eine leise Kick auch nur leise ziehen; bei 0 % zieht jede gleich. Der Auslöser steht schon da: die Kick, matt,
bis der erste Griff sie setzt. Darüber zeigt „Kick gegen Bass“, ob die beiden sich auslöschen; ein Klick auf eine der zwei Wellen
führt zu ihrem Zug. Steht daneben etwas wie „Tonfahrt auf 62 ms“ (so schnell
fällt der Ton der Kick von hoch nach tief), stellt ein Klick die Kick genau so ein, **Strg + Z** nimmt es zurück; Umschalt + Klick öffnet sie.

**Breite** (im Mixer): Der Name der Zeile links ist eine Taste. Ein Druck, und das ganze Stück geht über einen Schlag auf: Hats, Clap und
Lead nach links und rechts, Kick und Bass bleiben in der Mitte; noch ein Druck stellt alles wieder in die Mitte. **Strg + Z** nimmt es
zurück, auch solange es noch aufgeht. Am Zug einer Spur stellt Ziehen ihre eigene Breite: unter 100 % enger, darüber weiter; am
Trommelgerät gehen dabei die Hats auf, die Kick bleibt stehen. In Mono klingt das Stück wie vorher. Neue Trommelgeräte kommen schon
breit.

**Weichen** (im Mixer neben „Pumpen“): Solange nichts eingestellt ist, steht im Bild matt ein Vorschlag; der Knopf „Platz für …“ nimmt ihn mit
einem Klick. Sonst unter „Platz für“ die Stimme wählen, dann Raum, Echo oder Glanz aufdrehen. Solange sie singt, treten
die Rückwege zurück, in ihren Pausen kommen sie wieder; „Loslassen“ stellt, wie schnell. Der Bernsteinstreifen zeigt es live.

**Lange Töne im Rack:** Ein Klick auf den Balken wählt den Ton und rahmt ihn. **Entf** oder ein zweiter Klick nimmt ihn weg; auf
einer Notenspur öffnet der zweite Klick die Noten. Ein neuer Ton entsteht nur auf freier Stelle, auch beim Malen.

**Wie lang das Muster ist,** steht links über den Spuren: „Takt 1–2“ ist im Bild, „4 Takte“ daneben die ganze Länge. **Minus** und **Plus** an dieser Zahl nehmen
hinten einen Takt weg oder hängen einen leeren an, ein Schritt im Verlauf. Stehen im letzten Takt noch Töne, bleibt Minus gesperrt.

**Viele Takte auf einmal:** Über den Spuren liegt das ganze Muster als Streifen. Klick springt hin, Ziehen schiebt den
Ausschnitt, an seinen Kanten zeigt das Rack mehr oder weniger Takte (1 bis 32). Schneller geht es mit **Strg + Rad** über
den Spuren oder mit **−** und **+**; ein Doppelklick auf den Streifen stellt die übliche Breite wieder her. Wer im Lauf
selbst blättert, bleibt dort, bis der Abspielkopf vorbeikommt.

**Ein Bruch in zwei Griffen:** Auf den Taktzahlen ziehen wählt diese Zeit über alle Spuren (oder das Zeichen neben dem Papierkorb:
der letzte gezeigte Takt). Daneben stehen acht Griffe: kreisen lassen (der nächste Absatz), Kick samt Grollen heraus, Bass heraus, nur die gewählte Spur stehen lassen, alles
leeren (**Entf**), dahinter wiederholen, einen [Aufbau](#aufbau-und-drop) daraus machen, Wahl aufheben (**Esc**). Die Hinweisblase nennt die Spuren, die es trifft; ein gehaltener Akkord
klingt hinter der Lücke weiter, und ein **Strg + Z** nimmt den ganzen Griff zurück.

**Takte kreisen lassen:** Takte auf den Taktzahlen markieren und **Kreis** drücken, oder **Umschalt + Leertaste**: Genau diese Takte
laufen sofort rund, während du drehst, Noten setzt oder eine Fahrt aufnimmst. Eine Klammer zeigt sie im Raster und in den Noten; an
ihren Enden ziehst du sie länger oder kürzer. **Strg + Rad** auf der Klammer, oder drehen, während du sie hältst, halbiert und verdoppelt
sie im Takt: vier Takte, zwei, einer, ein halber, ein Schlag und wieder zurück; ein Schwung hinauf endet bei der Länge, mit der du
angefangen hast. Markierst du Takte, die über den Kreis hinausreichen, zieht er mit; markierst du
welche in ihm, um sie zu ändern, bleibt er stehen. Dieselbe Taste schaltet den Kreis aus, und das Stück läuft weiter, wo es steht.

**Mit einem KI-Assistenten an denselben Takten:** [Angeschlossen](AGENT.de.md) arbeitet er dort, wo du gerade bist. Takte markieren und
ihm sagen, was du willst: „Mach den Bass hier dichter.“ Er ändert genau diese Takte. Die Noten stehen sofort im Raster, zu hören sind sie,
sobald das Stück dort ankommt, und über dem Dock steht, was er getan hat: „Agent: Bass dichter“. **Strg + Z** nimmt es zurück wie deinen
eigenen Schritt. Sagst du „nimm das wieder raus“, nimmt er nur seines heraus, auch wenn du danach weitergemacht hast. „Mach es auf 145“
stellt das Tempo deines Stücks. Deine eigenen Schritte nimmt er nie zurück, und solange du etwas in der Hand hast, wartet er.

**Farbe und Höhe:** Eine Spur trägt überall die Farbe ihrer Knöpfe: im Raster, in der Übersicht, auf den Musterkacheln, in der Rolle und
im Mixer. Bei wenigen Spuren stehen die, die im Stück spielen, bis zu doppelt so hoch da; je höher ein Balken in der Zeile liegt, desto
höher der Ton. Was klingt, bekommt einen hellen Rand.

**Was an einer Spur fährt:** Links neben **M** steht ihre Fahrt in klein (schwingt der Regler, ihre Form), und hinter den Noten läuft sie
als feine Linie mit; spielt das Stück, zeigt eine Perle darauf, wo der Regler gerade steht. Ein Klick auf das kleine Bild öffnet die Fahrt
unter **Fahrten**, noch einer die nächste derselben Spur. Gestrichelt heißt: Sie ist aus, zum Beispiel weil du den Regler selbst angefasst
hast. Kleine Wege sind im Raster vergrößert, den wahren Weg zeigt der Reiter.

**Nur, was spielt:** Spuren ohne Noten in diesem Muster stehen blasser da. Der Trichter neben den Taktzahlen zeigt, wie viele Spuren
gerade Noten haben, und blendet mit einem Klick alle anderen aus. Die gewählte und eine eben geholte Spur bleiben stehen.

**Mehrere Spuren auf einmal:** Auf **M** oder **S** drücken und über die Zeilen ziehen. Alle bekommen, was die erste bekommt; man hört
es sofort, und ein **Strg + Z** nimmt den ganzen Zug zurück. **M** und **S** auf der Tastatur gelten der gewählten Spur. **K** springt
ins Suchfeld der Klänge: tippen, dann legt **Umschalt + Enter** den Klang auf eine neue Spur. Gefällt sie nicht, nimmt **Strg + Z**
sie wieder weg, und gewählt ist die Spur, an der du warst.

**Eine Spur umbenennen oder loswerden:** Am Ende jeder Zeile steht neben den Noten ein Menü mit drei Punkten; ein Rechtsklick auf den
Namen öffnet es auch. **Spur entfernen** nimmt ihre Noten und Fahrten mit, **Strg + Z** holt alles wieder. Ein Gerät hat sein eigenes
Menü und geht als Ganzes.

**Einen Regler schwingen lassen:** Zieh mit der **rechten Maustaste** am Regler. Er schwingt sofort im Takt, so weit deine Hand geht, nach
oben oder unten, und der Knopf geht mit; dreh dabei am **Mausrad**, und er schwingt schneller oder langsamer. Losgelassen steht die
Bewegung im Muster. Daneben steht sein Menü mit vier Formen (Feder, Welle, Rampe, Treppe) und acht Längen von 1/16 bis acht Takte. Im
Glas ziehst du das Ziel nach, zurück auf die feine Linie ist aus; an der Linie gefasst wandert die ganze Bewegung. Umschalt stellt fein,
Escape verwirft den Zug. **In alle Muster** nimmt sie überall hin mit; ginge dabei eine gemalte Fahrt verloren, steht es vorher darunter.
Wird das Muster länger, schwingt er in den neuen Takten weiter. Das geht an jedem Regler, der fahren kann: an Geräten, an Effekten und am
Clubfilter. Drehst du danach am Regler selbst, gilt deine Hand, und der Ring am Knopf holt die Bewegung wieder.

**Eine Linie in alle Muster:** Im Menü mit den drei Punkten einer Spur oder eines Geräts legt **Töne an andere Muster** ihre Noten in jedes Muster, das
du antippst. Ein Punkt an der Ziffer heißt: Dort stehen eigene Töne, sie würden ersetzt. Klang, Fahrten und die anderen Spuren bleiben.

**Ein Stück finden:** Ein Klick auf den Projektnamen zeigt alle, das zuletzt gesicherte zuerst. Tippe ein Wort oder zwei, Enter öffnet
den ersten Treffer.

**Startprojekte:** Über deiner Liste stehen sechs fertige Stücke. Ein Klick öffnet eine eigene Kopie, das Original bleibt; öffnest du es
noch einmal, bekommst du deine unberührte Kopie wieder oder eine neue. Steht „2 Fassungen“ dahinter, liegt jede auf einem eigenen Muster.
Der Chor in SpaceDrive braucht die Klangbänke. Was du Eigenes daraus machst, darfst du veröffentlichen, die Stücke selbst nicht; der
Wortlaut steht in `ui/startprojekte/LIES-MICH.txt` neben dem Programm.

**Das nächste Stück beginnen:** Darunter stehen vier Wege. Der Name aus dem Feld „Neues Stück“ gilt für jeden davon und darf leer
bleiben. **Leer neu** hat vier einfache Klänge. **Kick und Bass** spielt sofort los: eine gerade Kick und ein federnder Bass auf
demselben Ton, acht Takte bei 142 BPM, so laut wie ein fertiger Titel. Unten liegt der Bass zum Drehen, alles andere ist leer. **Neu mit Klang**
behält Geräte, Klänge, Mischung und Tempo und leert alle Muster; das offene Stück bleibt, wie es ist. **Kopie** nimmt alles mit.

**Muster aneinanderreihen:** Das Zeichen mit den zwei Kacheln rechts neben den Mustern spielt alle belegten Muster der Reihe nach.
**Strg + Klick** auf ein Muster hängt es hinten an, noch ein Strg + Klick auf dasselbe zählt es hoch (×2, ×3). An der rechten Kante
eines Glieds ziehen stellt die Wiederholungen, **Entf** nimmt es heraus. Eine lange Kette rollt mit dem Mausrad; die Muster daneben
behalten ihre Breite.

**Tasten im Studio:** **Leertaste** startet und hält an, **Strg + Z** nimmt zurück, **Strg + S** sichert sofort, was noch wartet, und
sagt es (sonst sichert das Studio von selbst), **1 bis 8** wählt das Muster, auch gleich nach
einem Knopfdreh oder einem Klick auf M, eine Kachel oder einen Reiter. Nur wer gerade Text oder eine Zahl tippt, behält die Tasten;
**Eingabe** schließt eine Zahl ab. Wer mit Tab auf einen Knopf geht, drückt ihn mit der Leertaste. **Strg + Z** gilt immer dem, was
vorn liegt: im Studio dem Stück, im Pult der Anordnung der Karten. **Strg + A** wählt alle Töne der gezeigten Spur,
**?** zeigt alle Tasten und Gesten.

**Mausrad im Studio:** Das bloße Rad rollt und verstellt nichts. Mit **Strg** dreht es den Regler unter dem Zeiger, auch auf den Bildern
der Gerätefront und am Pegelbalken einer Spur (Umschalt dazu: fein). Die Seite wird dabei nicht größer; dafür sind **Strg + Plus**,
**Strg + Minus** und **Strg + 0** da. Mit **Alt** rückt
es einen Ton der Säurespur um einen Halbton, im Raster wie auf den Tonschritten der Front (dort mit Umschalt um eine Oktave).

**Anfangen:** Unter der letzten Spur steht **+ Spur**; in einem Stück ohne Gerät daneben fünf Familienzeichen (Trommeln, Bass, Synth,
Flächen, Stimme), die gleich die passenden Klänge öffnen. Ein leeres Muster zeigt dort auch **Muster n hierher kopieren** und
**Grundbeat**; der Umriss im Raster sagt vorher, wohin die Töne kommen. Nach der Kopie ist das neue Muster das bearbeitete.

**Zurück** (Strg + Z) zählt jeden Druck: Dreimal drücken sind drei Schritte, auch wenn der erste noch läuft; die kleine Zahl am Pfeil
sagt, wie viele noch kommen. Kreist gerade eine Fahrt, die noch nicht gesichert ist, endet zuerst sie. Neu laden (F5) verliert keine Note, und **Zurück** geht danach weiter,
wo es aufgehört hat. Nur ein Dreh am Klang, der erst ein paar Sekunden alt ist, kann dabei fehlen; **Strg + S** sichert ihn
sofort.

**So war es:** In der Naht über dem Dock steht die Welle der letzten sechzehn Takte. Ein Klick auf einen Takt stellt Regler, Noten,
Mischung und Muster wieder so, wie sie dort zu hören waren, mitten im Lauf; **Strg + Z** führt ins Jetzt. **Umschalt + B** öffnet die
letzten 160 Takte. Deinem KI-Assistenten sagst du: „Hol
zurück, wie es vor einer halben Minute klang.“ Hast du seither selbst etwas geändert, fragt er vorher.

**Meldungen** stehen in einer eigenen Zeile über dem Dock und nennen Spur, Regler und Muster beim Namen.

**Chance:** Unter den Noten steht der Würfel für die Bahn **Chance**. Eine Säule ziehen stellt, wie oft diese Note klingt, quer
ziehen malt über mehrere; Umschalt zieht gerade, Alt ohne Raster. Die Tasten daneben lassen die gewählten Noten nur in bestimmten
Runden zu: **2:4** klingt in der zweiten von je vier. Eine Runde ist ein Durchgang des Musters. Auf dem Glas darunter stehen die
nächsten vier Runden, die laufende hell. Gefällt eine nicht, würfelt **Neuer Wurf** alle neu; gefällt sie, legt **Runde behalten**
genau diese Runde als eigenes Muster auf den nächsten freien Platz. Solche Noten sind in Rolle, Raster und Gerät
gestrichelt. Einfrieren geht mit ihnen nicht, weil eine Datei in jeder Runde gleich
klingt.

**Kopieren:** **Kopie** legt das ganze Muster mit seinem Klang und seinen Fahrten auf den nächsten freien Platz und ersetzt nie etwas; ist
keiner frei, sagt sie es. **×2** verdoppelt Noten und Fahrten. Einzelne Noten (Strg + C, Strg + V) gehen auch in eine andere Spur oder
ein anderes Muster. **Ganze Takte** über alle Spuren: auf den Taktzahlen ziehen, dann **Strg + C** oder **Strg + X**; **Strg + V** legt sie an
den Startpunkt (Klick auf die Taktzahl) oder an die neue Wahl, auch in einem anderen Muster, und noch einmal gedrückt dahinter. Was dort
stand, weicht; Fahrten gehen nicht mit. Sind die gewählten Takte nicht im Bild, holt sie
der erste Druck auf Strg + X, Strg + D oder Entf her, erst der zweite wirkt. Der **Papierkorb** über den Spuren leert die gewählte Spur im Muster und sagt, wie viele Töne es waren.

Die Naht zwischen Spuren und Dock lässt sich ziehen; das Auswurfzeichen rechts an der Gerätefront löst sie als Fenster. Neue Geräte
kommen aus dem Reiter **„Klänge“**: Klang wählen, rechts **„Neue Spur“**. Die gehörte Phrase steht
gleich im Muster, in deiner Tonart (**„Phrase“** daneben ausschalten, dann kommt die Spur leer); „Zurück“ nimmt beides in einem Schritt. Ein
Trommelgerät legt nur seine erste Figur hinein, in jedem Takt dieselbe; seine übrigen Spuren stehen leer bereit. Die
Spur heißt wie ihr Klang; kam sie leer, legt derselbe Knopf die Phrase nachträglich auf sie. Diese gibt es:

| Gerät | Wofür |
|---|---|
| Thanatos · Kerberos · Hypnos | Trommeln: Club, analog, leicht |
| Lethe · Charon | Bass und Lead einstimmig · Acid (Säurespur: gleich mit Verzerrer und Delay) |
| **Tantalos** | **Bass aus einer gespannten Saite**: hart gezupft schnellt der Ton hoch und federt im Takt nach |
| Makaria | Akkorde und Flächen |
| **Phlegethon** | **Wellentafeln**: Bässe, Leads, Stabs und Flächen, die sich im Ton verwandeln |
| **Empusa** | **der Synth, der beißt**: rollende Leads, Stahlbass, Stabs und Zaps, die mit jedem Anschlag aufreißen und fallen |
| Styx | Übergänge: Riser, Downlifter, Drop, Impact |
| **Threnos** | **Chor** aus Aufnahmen, mehrstimmig |
| **Hekate** | der **große Satz**: Chor, Streicher und Blech auf einem Griff |
| **Kokytos** | **deine Aufnahme auf den Tasten**: einsingen, zerschneiden, im Takt laufen lassen, als Chor spielen |
| Klotho · Misenos · Tisiphone · Elpenor · Asphodelos | Streicher · Blech · E-Gitarre (Gitarrenwand: gleich mit Verzerrer) · Klavier und Orgel · Schlagwerk |

**Synths, was welcher Griff tut**:

| Gesucht | Griff | Zum Anfangen |
|---|---|---|
| ein Lead, der schreit | **Lethe**, Feld „Schmutz“: „Riss“ aufdrehen, „Riss-Hub“ lässt ihn der Filterhülle folgen | Riss-Lead, Schrei-Lead |
| dicker oder schneidender | Lethe „Feedback“: rechts dicker, links schneidend bis zum Pfeifen | Glutbass, Pfeif-Lead |
| Bass trotz hoher Resonanz | Lethe, Schalter „Bass halten“ neben 12/24 dB | Vollbass |
| breiter ohne zweites Gerät | Lethe, Mischer: „Schwarm“ | Schwarm-Lead, Sturm-Lead |
| eine Säurelinie für den Anfang | **Charon**, die vier kleinen Bilder unter den Noten: „Säurelinie“, „Klebt am Grundton“, „Drei gegen vier“, „Antwort oben“ | |
| Säure, die beißt | **Charon**, Filter: „Biss“ für die Kante, „Schreien“ für das Pfeifen; „Anstieg“ macht den Ton weich | Biss, Schrei, Zunge |
| Säure mit festem Boden | **Charon**, Klang „Club Boden“, oder bei jedem anderen Klang Quelle: „Unterton“ aufdrehen. Er bleibt tief liegen, auch wenn die Linie hoch pfeift oder das Filter zugeht | |
| Säure mit leisen Zwischenschlägen | **Charon**, Zeit: „Anschlag“ aufdrehen, dann werden leise Schritte leiser und dunkler | |
| sehen, welche Säurenote vorn liegt | **Charon**, Feld „Zeit“: ein Takt aus deinen Noten. `>` heißt betont; unter der Hand leuchtet, wen der Regler trifft | |
| sehen, was Gleiten, Lage und Anschlag tun | Feld „Spiel“ an **Lethe**, am Chor und an den Klangbänken: oben deine Töne, unten je Anschlag eine Säule. Quer ziehen gleitet länger, nach oben ziehen zählt der Anschlag mehr | |
| ein Gong, den der nächste Schlag beendet | **Asphodelos**, Dynamik: „Dämpfen“ auf „dämpft den vorigen“; beide Schläge liegen auf derselben Spur | |
| ein Aufgang mit einer Hand | **Makaria**: „Offen“ fährt Filter, Breite und Mischung zusammen, auch im gehaltenen Akkord | Hymne |
| ein Ton, der sich verwandelt | **Phlegethon**: im großen Bild durch die Tafel ziehen; „Bewegung“ und LFO 1 fahren die Tafel | alle Bässe und Leads |
| eine Stimme, die spricht | Phlegethon: Filter 2 auf Vokal, LFO 2 auf „Filter 2“ | Lead spricht |
| weniger glatt | „Alter“ (Lethe, Makaria): Jeder Ton weicht ein wenig ab | |
| ein Bass, der nachfedert wie ein Gummiband | **Lethe**, LFO: **„Nachfedern“**; dazu Tempo 1/32 (lange Noten 1/16), Neustart „je Note“ und „Filter“ ein bis zwei Oktaven. In **Phlegethon** die LFO-Form **„Feder“** | Gummiband, Federbass, Sprungbass |
| ein Bass, bei dem der **Ton** schwingt, nicht nur das Filter | **Tantalos**: „Spannung“ stellt, wie weit er hochschnellt, „Federn“, wie stark er nachschwingt. Harte Noten schnellen weiter hoch als leise: Setz in der Bahn „Anschlag“ einzelne höher | Gummiseil, Springseil |
| ein Klang, der bei **jedem Ton** aufreißt und fällt | **Empusa**: „Biss“ stellt, wie weit, „Zeit“ daneben, wie lange. „Nachbiss“ lässt einen gehaltenen Akkord im Takt des Stücks mahlen, auch von Hand gespielt, „Zahn“ wandert durch die Obertöne, ohne zu verstimmen; beide lassen sich fahren | Irrlicht-Lead, Mahlwerk, Stahlbass |
| rollende Bässe, die jedes Mal gleich schieben | Lethe, Oszillator: „Startphase“ auf **„0° bei jeder Note“**; „nach Stille“ greift nur nach einer Pause | Rollend fest (so beginnt ein neuer Lethe) |
| ein Bass zwischen den Kicks | Lethe oder Phlegethon einsetzen (beide beginnen mit einem rollenden Bass), am Gerät die Vorlage „Gegenschlag“ (nur in ein leeres Muster) oder im Reiter „Ideen“ der Rhythmus „Gegen den Schlag“ | Rollend, Rollbass |
| ein Trommelmuster für den Anfang | **Thanatos**, die Punktbilder am Gerät: „Club“, „Treibend“ mit Ride und Snare, „Rollende Trommeln“ mit Toms und Rim; sie schreiben nur in ein leeres Muster | |
| ein Riser, der bei jedem Tempo passt | **Styx**, „Länge“: Die Kits fahren in Takten; ein zweiter Griff auf die leuchtende Taste nimmt feste Sekunden | alle Kits |

Beim Blättern durch die Presets bleibt es etwa gleich laut: Zwischen dem lautesten und dem leisesten liegen rund 3 dB, bei allen
Geräten wie bei den einfachen Klängen. Ein Preset bringt seinen Raum mit; was du am Send selbst eingestellt hast, bleibt stehen.

**Tantalos, die gezupfte Saite**. Das große Bild
ist die Saite selbst; im Lauf schwingt sie in Zeitlupe. An ihrer Spitze ziehen: seitlich wandert die Zupfstelle (am Rand hell, in der Mitte
hohl), nach oben klingt sie länger. Links daneben der Zug: Zieh den Punkt nach oben für mehr Spannung, nach rechts, damit der Ton später
ankommt. Für rollende Sechzehntel bleibt „Tonzeit“ unter 30 ms, sonst ist der Ton beim nächsten Schlag noch unterwegs. „Halten“ lässt die
Saite stehen, solange die Note liegt; das Rad mit Strg auf der Saite stellt es. Überlappt eine Note die nächste, gleitet der Ton, und die Saite wird
nicht neu gezupft.

**Empusa, der Synth, der beißt**. Das große Bild ist die
Schwingung selbst: Seitlich ziehen geht von Zahn zu Zahn (unten steht die Leiste; mit Umschalt bleibst du dazwischen, dann klingen zwei),
nach oben wird der Körper voller, Strg und Rad stellt die Rauheit. Daneben die Teiltöne über einen Schlag: vorn der Anschlag, nach hinten
fällt der Biss. Zieh nach oben für mehr Biss, zur Seite für mehr Zeit; ganz rechts „steht“ er. Hart angeschlagene Noten beißen weiter als
leise. „Schuss“ lässt den Ton von oben oder unten auf seine Note fallen (der Zap; im Verlauf zieht man ihn am Punkt ganz links), und mit
„Gleiten“ über null gleiten überlappende Noten.

**Eine eigene Stimme spielen: Kokytos**.
„Aufnehmen“ drücken, singen oder sprechen, „Fertig“ drücken: Die Engine sucht Silben und Schläge, und jede liegt auf einer Taste
(ab C2, eine Taste je Schnipsel). „Vom Rechner“ daneben nimmt genauso auf, was andere Programme gerade spielen. „Aufnahme wählen“ nimmt stattdessen
eine eigene Aufnahme, eine im Schnitt geformte Stimme oder eine Datei aus der Bibliothek, „Datei öffnen …“ darunter jede andere vom Rechner,
und aus dem Explorer lässt du sie einfach auf Kokytos los; das Dreieck davor lässt hineinhören, solange sonst nichts läuft. Wie laut du singst, ist gleich:
Kokytos bringt jede Aufnahme auf dieselbe Lautheit. Das Mikrofon ist nur offen, solange du aufnimmst; eines, das du in den Einstellungen
gewählt hast, bleibt offen. Ein Rechtsklick auf „Aufnehmen“ wählt ein anderes. Geht das Fenster beim Singen zu, endet die Aufnahme und
liegt trotzdem auf den Tasten.

| Gesucht | Griff | Zum Anfangen |
|---|---|---|
| **du singst eine Zeile, und sie steht als Noten da** | „Aufnehmen“, singen, „Fertig“: Die Notenrolle geht auf, jede Silbe liegt auf ihrem Ton in der Tonart des Stücks, und zum laufenden Beat dort, wo du sie gesungen hast. Für eine geladene Aufnahme die Taste **Melodie** in der Leiste; mit Umschalt bleiben die Halbtöne, die du gesungen hast. Klingt sie dir zu glatt, dreh **Natur** im Modul „Leiter“ auf. Eigene Noten bleiben, eine neue Zeile nimmt den Platz der alten ein (zweimal Strg + Z holt sie zurück). Gesprochenes bleibt auf den Tasten, bis du „Melodie“ drückst | Schnipsel auf Tasten |
| **was gerade im Browser klingt, auf deinen Tasten** | „Vom Rechner“, den Klang laufen lassen, „Fertig“ (oder die rote Lampe oben): Jeder Schnipsel liegt auf seiner Taste. Dein Stück darf dabei spielen, es ist nicht mit drauf, und kein Mikrofon läuft. Fremde Musik gehört anderen: Veröffentlichen darfst du sie nur mit deren Erlaubnis. Das geht nur unter Windows. Leise hören genügt: Aufgenommen wird vor dem Lautstärkeregler von Windows. **Melodie** und die Note machen daraus Noten, dort, wo es zu deinem Beat klang. Manche Seiten geben ihren Ton nicht her, dann steht da, dass nichts zu hören war | Schnipsel auf Tasten |
| **eine Silbe anders singen** | in den Noten greifen und ziehen: höher klingt genau diese Silbe höher, länger hält sie den Vokal, und verschoben oder kopiert bleibt es dieselbe. Ein Ton darunter singt ihr Wort mit. Die Zahl hinter dem Ton ist ihre Nummer; im Feld **Silbe** nimmt `+1` die nächste. Teilst du Schnipsel oder legst sie zusammen, singt jede Note weiter ihr Wort | Schnipsel auf Tasten |
| **deine Zeile als Chor** | im Reiter **Ideen** die Form **Chorsatz**: Vier Stimmen singen jede Silbe mit, in den Akkorden des Stücks. Deine Zeile bleibt dabei immer stehen, und tauschst du einen Akkord, geht sie mit | Schnipsel auf Tasten |
| eine Aufnahme in mehreren Mustern | Sie gehört der Spur, also allen Mustern: Singst du neu ein oder nimmst neu vom Rechner auf, spielen auch die anderen die neue, und ein Satz nennt sie. Spielt ein anderes Muster sie schon auf Tasten, nimm für die Melodie ein zweites Kokytos | Schnipsel auf Tasten |
| Schnipsel statt Töne ins Muster | die Note in der Leiste über der Welle: Jeder Schnipsel liegt mit seiner Taste dort, wo er in der Aufnahme steht, der erste Vokal auf der Eins; Atem und ein Klick davor zählen nicht. Ist das Muster zu kurz, verdoppelt es sich samt Beat | Schnipsel auf Tasten |
| die Schnitte anders | eine Grenze ziehen, Doppelklick nimmt sie weg; die Klinge schneidet; „Schläge“ zählt mehr oder weniger, 4 · 8 · 16 · 32 teilen gleich | Schnipsel auf Tasten |
| eine Silbe als Melodie | Spielart **Ton**: Der gewählte Schnipsel liegt über die ganze Tastatur | Eine Silbe, alle Töne · Stehender Vokal |
| **ein Satz auf deinen Tönen** | Noten zeichnen, dann in **Ton** die Taste **„Der Reihe nach“**: Jeder Anschlag singt die nächste Silbe, ein Akkord dieselbe; noch einmal gedrückt sind die Silben wieder fort | Eine Silbe, alle Töne |
| Länge und Stimmfarbe behalten | Wiedergabe **Stimme**: „Tonhöhe“ ändert nur den Ton, „Kehle“ nur die Größe des Sängers | Riese · Helle Kehle |
| ein Loop, der im Tempo bleibt | Spielart **Schleife**; die Taste wählt, wo sie beginnt | Schleife im Takt · Band im Tempo |
| ein Akkord, der das Wort spricht | Wiedergabe **Synth**, Spielart **Ton** und „mehrstimmig“, dann einen Akkord halten; „Hauch“ macht die Mitlaute klarer, ganz auf flüstert er | Sprechender Akkord · Flüsterwort |
| **ein Chor, der deine Worte singt** | Einen Satz aufnehmen, bei „Wiedergabe“ auf **Chor** drücken, einen Akkord halten: Echte Sänger singen auf deinen Tönen die erste Silbe und halten ihren Vokal, bis du loslässt; eine andere wählt ein Klick in die Welle. Der Druck stellt ein neues Kokytos dafür auf **Ton** und „mehrstimmig“; spielen dort schon Noten Schnipsel, stellst du beides selbst ein. Den Satz bekommst du auf zwei Wegen: Mit „Der Reihe nach“ singt jeder Akkord im Muster die nächste Silbe, oder ein einziger Akkord singt alles, mit dem Schieber neben „Schläge“ ganz links und „Halten“ auf „ganz“. „Kehle“ macht den Chor größer und dunkler, „Hauch“ luftiger | Chor sagt es · Dunkle Messe |
| eine schief gesungene Zeile, die im Stück stimmt | Wiedergabe **Stimme**, dann im Modul „Leiter“ den „Tonfang“ aufdrehen; er beginnt in der Tonart des Stücks: wenig zieht weich, ganz auf springt hart | Gerade gezogen |
| **zweite und dritte Stimme** aus einer Aufnahme | Wiedergabe **Stimme**, im Modul „Leiter“ das dritte Feld: Terz, Quinte, Dreiklang, Oktaven oder Satz, immer in der Tonart des Stücks; „Stimmen“ sagt, wie laut sie sind | Gerade gezogen |
| lange Töne, die schwingen, oder eine Stimme ohne jedes Zittern | Wiedergabe **Stimme**, im Modul „Leiter“: „Vibrato“ gibt Schwingung dazu (auch bei **Synth** und **Chor**), „Natur“ auf 0 zieht die Aufnahme glatt | Stehender Vokal |
| scharfe „S“ zähmen, eine Stimme kratzig machen | Wiedergabe **Stimme**: „Atem“ im Modul „Färbung“ macht Zischlaute und Atem leiser oder lauter, „Rau“ im Modul „Stimme“ legt einen Unterton darunter | Eine Silbe, alle Töne |
| **einer singt, acht klingen** | **„Sänger“** auf 2 bis 8 | Chor aus einer Stimme · Die Menge ruft |
| zerhackt im Takt | „Stottern“ (1/4 bis 1/64, Triolen) und „Tor“ | Wirbel · Enges Tor |

Ein blasser Regler bewirkt in der gewählten Stellung nichts; halt den Zeiger darauf, dann steht da, wann er wirkt.
Das Gerät liest höchstens 32 Sekunden am Stück; aus einer längeren Datei wählt der Streifen unter der Welle den Ausschnitt.
„Stimme“ braucht **eine** Stimme ohne Begleitung. Fehlt die Datei später, bleibt nur Kokytos still und sagt es.

**Der Chor: Threnos.** „Gleiten“ über null verbindet Akkorde Ton für Ton, ein gemeinsamer Ton bleibt liegen; dafür muss sich der alte Akkord mit dem neuen ein wenig überlappen. „H“,
„T“ und „M“ im Modul „Vokal“ setzen einen Konsonanten vor den Vokal, „Silbe“ sagt, wie stark.
Kurz gespielt („Kurz“, „Einwurf“) geht das „M“ im Takt auf, auch auf Sechzehnteln. **„Vokalspur“** lässt einen
gehaltenen Akkord sprechen: Vier Vokale wechseln auf 1/16 bis 1/1, alle Töne gemeinsam; im Bild zieht man jede Stufe auf ihren Vokal. „Luft“ im Modul „Klang“ gibt dem Chor Glanz über 5 kHz. Zum Anfangen: Ha-Rufe · Ta im Takt · Sprechender Chor · Mund auf. Ganze Worte singt derselbe Chor in Kokytos (Wiedergabe „Chor“).

**Das Finale: Hekate**. Chor, Streicher und Blech spielen dieselben Noten. Der Punkt im
Dreieck mischt sie mit einem Griff, „Tiefer“ und „Höher“ legen eine Oktave darunter und darüber, „Aufbau“ lässt jeden gehaltenen
Akkord über 1/2 bis 16 Takte anschwellen, „Wucht“ macht harte Anschläge größer.

Threnos, Hekate, Klotho, Misenos, Tisiphone, Elpenor und Asphodelos spielen echte Aufnahmen aus dem Ordner `klangbaenke`; in der kleinen Fassung fehlt er ([woher und wohin](#starten)), dann bleiben sie still und sagen
es.
Im Arbeitsspeicher liegen sie nur, solange dein Stück eine Note auf ihnen hat oder du ihr Gerät offen hast. Öffnest du ein anderes
Stück, ist der Platz nach gut einer Minute wieder frei.
**Alle Klangbänke sind frei**: Ihre Aufnahmen stehen unter CC0 1.0. Veröffentlichst du ein Stück, musst du für sie niemanden
nennen, fragen oder bezahlen, auch für den Chor nicht. Woher sie kommen, steht in [LIZENZEN.md](LIZENZEN.md). Für Musik und Samples, die du selbst lädst, gilt das nicht.

**Gesang umformen**: im Schnitt Rechtsklick auf einen Clip, „Stimme formen …“. Das Fenster heißt Aglaope: Es zieht die Töne auf
die Tonart, verschiebt Tonhöhe und Stimmfarbe getrennt und baut Chöre daraus; die Aufnahme
selbst bleibt unverändert. Es braucht **eine** Stimme ohne Begleitung. **Dreh, und du hörst es**: Die Hörprobe beginnt mit dem ersten Dreh, folgt der Hand und läuft an
derselben Stelle weiter, auch beim Umschalten zwischen „Original“ und „Geformt“; ein Klick in die Melodie spielt ab dort. Hast du
angehalten oder läuft gerade Musik, drehst du still weiter; startest du Musik, verstummt die Hörprobe. **Einzelne Töne ziehst du
mit der Maus**: Jeder gesungene Ton liegt als Balken in der
Zeile; pack ihn und zieh ihn höher oder tiefer. Er rastet auf die gewählte Leiter, mit Alt bleibt er frei, mit Umschalt geht es
frei und zehnmal feiner. Ein kurzer Ton sagt sofort, wo du bist, dann singt die Stimme ab dieser Silbe, und die Harmonien gehen in der Leiter mit.
Doppelklick stellt den Ton zurück, Strg + Z nimmt den letzten Schritt im Fenster, bis die Stimme auf dem Clip liegt. Was du gezogen
und noch nicht gelegt hast, wartet beim Clip, auch wenn du woandershin klickst oder das Fenster schließt, bis du die Seite neu lädst.
Das Rad holt die Zeile näher, mit Umschalt schiebt es sie. Öffnest du einen
geformten Clip, stehen alle Regler wieder so, wie du ihn geformt hast. Auch dein KI-Assistent formt Gesang: „Bring die Stimme auf
A-Moll und zieh die dritte Silbe auf E“. Alle Stimmen eines Stücks singen in **einer** Tonart: „A (Stück)“ kommt aus den übrigen Clips; was du von Hand wählst, gilt
für das ganze gesicherte Stück, auch nach dem Schließen, bis du wieder den obersten Eintrag nimmst.

**Klang je Muster**:
Jedes Muster kann seinen **eigenen Klang** tragen — eigene Gerätewerte, Presets und Pegel. Rechtsklick auf
einen Musterknopf (oder Kontextmenü-Taste) öffnet das Klang-Menü: **Eigener Klang** an oder aus, **von** Muster n
übernehmen (Ziffernknöpfe; ein Punkt zeigt, welches Muster selbst einen eigenen Klang trägt), **An alle Muster** geben —
jede Wahl ist ein Rückgängig-Schritt. Ein Muster mit eigenem Klang trägt oben rechts am Knopf das Symbol (Klangpuls über
vier Schritten). Sobald ein Muster einen eigenen Klang hat, gehören die Gerätefenster dem **bearbeiteten** Muster: Der
Kopf sagt „Charon | Muster 3“ (in Projekten ohne Klang je Muster „Alle Muster“), und Drehen ändert nur Muster 3 — auch
wenn es noch keinen eigenen Klang hatte, er entsteht dann beim ersten Dreh. Zu hören ist es sofort, solange Muster 3
klingt; spielt eine Kette gerade ein anderes Muster, steht im Kopf „klingt in Muster 5“, und der Dreh wirkt, sobald
Muster 3 dran ist. Ein anderes Muster wählen beendet einen laufenden Zug im alten Muster und zeigt die Werte des neuen.
Der Pegel einer Gerätespur im Rack zeigt den des klingenden Musters.

**Eigenes Tempo**: Im selben Menü gibt **Eigenes Tempo** diesem Muster sein eigenes, erst einmal das, in dem es gerade spielt. Das Tempofeld
oben stellt dann nur dieses Muster. Noch ein Klick, und es spielt wieder im Tempo des Stücks. Eine Kette spielt in **einem** Tempo:
Muster mit verschiedenen reiht sie nicht, und ein Satz sagt es.

**Einfrieren** (Schneeflocke in der Klappe neben den Musterknöpfen):
**Spur** rechnet die gewählte Spur dieses Musters in eine Datei und nimmt dem Rechner die Arbeit ab. Raum, Echo, Glanz und Pumpen
bleiben live und stellbar. **Muster** rechnet alles zusammen samt seinen Rückwegen. **Auftauen** bringt Noten und Regler zurück.

**„Start“ beginnt am Startpunkt**, wenn einer gesetzt ist: Ein
Klick ins Lineal der Noten (gerastet auf ihr Raster) oder auf einen Taktkopf
im Rack setzt ihn: ein grünes Fünfeck mit gestrichelter Linie; der
Abspielkopf bleibt die durchgezogene Linie. Doppelklick ins Lineal, **Pos1** oder
„Anfang“ in der Linealecke stellen ihn zurück. Im Lauf springt ein Klick nicht,
er gilt beim nächsten Start; nach Stopp steht er weiter da. Er gilt je Muster und
nur, solange die Seite offen ist (er steht in keiner Datei). In einer Kette
beginnt „Start“ beim ersten Glied, das das gezeigte Muster spielt; spielt sie es
nicht, am Anfang, und die Meldezeile über dem Dock sagt es. Ohne Startpunkt beginnt alles am
Anfang.

**Leise hören, laut ausgeben**: Der Lautsprecher in der Kopfzeile zeigt,
wie laut du hörst. **Strg + Rad** über ihm oder über dem Pegel daneben stellt es, 1 dB je Raste, mit Umschalt ein halbes. Ein Klick
öffnet das Bild: oben die Datei, darunter die Linie, die du hörst; ziehen stellt sie. Kein Stück und keine gerechnete Datei trägt
diesen Regler, und er bleibt nach einem Neustart stehen. Der Pegel daneben zeigt das Stück selbst oder den Klang, den du gerade vorhörst. **„Satt“** gibt beim leisen Hören
den Bass zurück; in der Datei ist er nicht lauter. Nur der
Mitschnitt nimmt auf, was du hörst, also samt Regler und „Satt“. Geht das Studio unter „Ausgabe“ auf ein Deck, gilt dessen Fader
im Pult: Am Lautsprecher steht dann „Deck A“ statt der Zahl, und das Stück kommt dort in voller Stärke an.

**Die Bühne**: Ein Klick auf den kleinen Wirbel rechts in der
Kopfzeile, und das laufende Stück dreht sich als Galaxie über den ganzen Schirm. Kick und Bass sind der Kern, jede Melodie hat ihren
Arm, und jeder Ton leuchtet dort auf dem Radius seiner Höhe: innen tief, außen hoch. Fährst du den Filter auf, wandert das Licht die
Arme hinaus. Schweigen Kick und Bass, zieht sich in den letzten zwei Takten vor ihrem Einsatz ein Ring auf den Kern zusammen. Ziehen
dreht, Doppelklick stellt den Blick zurück, **F** wechselt zwischen Schirm und Fenster, **Esc** führt zurück ins Studio. Gespielt wird
weiter: Leertaste startet und hält an, die **0** hält den Drop, und **1** bis **8** spielen ihr Muster ab der nächsten Eins, auch aus dem
laufenden Ablauf heraus; er endet damit. Umschalt + 1 bis 8 schalten Kick, Bass und die übrigen Kacheln, solange im Studio dasselbe
Muster offen ist, das klingt. Mit der Maus geht es über die drei Tasten oben rechts: Start, ganzer Schirm, zurück. Spielt etwas und liegt
die Maus still, verschwinden sie. In einem sehr dichten Stück wird das Bild etwas weicher: Der Ton geht vor.

**Kopfhörer ab, Kopfhörer an**: Fällt das Ausgabegerät mitten
im Stück aus, heißt der Startknopf danach **„Weiter ab Takt 37“**; ein Klick oder die Leertaste spielt dort weiter. **„Von vorn“**
daneben beginnt wie gewohnt. Von selbst spielt nichts los. Fehlt das gewählte Gerät länger, klingt nach rund acht Sekunden das
Standardgerät, und die Tonlampe sagt „Kopfhörer fehlt“. Steckt er wieder und läuft weder Stück noch Aufnahme, geht der Ton zurück. Eine laufende Aufnahme geht danach von selbst in einer zweiten Datei weiter.

**Ausgeben** (der Pfeil nach oben in der Kopfzeile) macht aus dem
gesicherten Stück eine Datei in der Bibliothek. Oben steht als Bild, was hinausgeht: jedes Muster der Kette, jede Pause, jeder
Durchlauf. Stumme Spuren fehlen darin, ein stehen gebliebenes Solo zeigt nur diese Spur. Darüber steht, was gerechnet wird und
wie lang es wird: „Kette · 208 Takte · 5:12“ oder „Muster 3 · 4 mal 8 Takte · 0:55“.

| Was | Wie |
|---|---|
| **Name** | frei; bleibt das Feld leer, heißt die Datei nach Stück, Muster und Uhrzeit |
| **Durchläufe** | 1, 2, 4, 8 oder 16; Vorgabe 4, bei eingeschalteter Kette 1, denn ein Durchlauf der Kette ist schon das ganze Stück |
| **Nahtlos** | die Datei läuft als Schleife: Der Hall vom Ende klingt schon am Anfang, hinten hängt kein Ausklang. Aus, bis du ihn einschaltest; nicht bei Stems |
| **In die Bibliothek** | rechnet; der Kopf läuft dabei durch das Bild, derselbe Knopf bricht ab |
| **Als Original merken** | legt neben die WAV einen Zettel, mit dem sich eine später erzeugte MP3 oder Upload-Kopie ihr zuordnen lässt |
| **Deckplan** | startet mehrere Beats zusammen auf den Decks: das Plus an einem Beat oder „Projekt“ füllt ihn, danach stehen dort seine drei Schritte |
| **Stems** | je Spur eine Datei, auf Wunsch so, wie sie im Mixer klingt |
| **Gerechnete Beats** | die letzten 24 mit ihrer Welle, auch nach einem Neuladen. Das Dreieck hört 30 Sekunden hinein, ein Klick in die Welle ab genau dieser Stelle (nur wenn sonst nichts spielt); der Pfeil daneben legt eine Kopie an den Ort, den du wählst. Der Deckknopf legt den Beat auf; ein spielendes Deck nimmt ihn erst nach dem zweiten Klick |

Gerechnet wird der gesicherte Stand des Stücks im Studio, nicht der Sequenzer eines Decks. Der Beat kommt so laut heraus, wie er gebaut
ist, gleich wie leise du hörst; nur was über 0 dBFS ginge, wird auf −1 gesenkt. Legst du eine Stimme, ein Muster oder das
Projekt ohne den Umweg über die Datei mit „Aufs Deck“ auf ein Deck (Moment, Fest, Projekt), klingt es ohne Raum, Echo, Pumpen und
Summenkette und 1,9 dB lauter: Wie gebaut klingt nur die Datei aus „Ausgeben“. Am Deck gilt sein Fader, nicht die Lautstärke des Studios.

**Analysieren.** Tempo, Beatgrid, Tonart (als Zahl und Buchstabe, 1A bis 12B) und Wellenform entstehen beim Laden, gemessen an den ersten
**90 Sekunden**. Ist die Datei länger, sagt das Deck es als Hinweis. Tempo und Tonart kannst du auch von Hand setzen; die
Analyse überschreibt sie dann nicht.

**3D-Ansicht.** Der Griff mit dem Gebirge im Kopf jedes Decks öffnet ein eigenes Fenster: der Track als Landschaft, Zeit nach rechts, Bass
hinten, Höhe in dBFS. Die Kopfleiste nennt die Stelle als Takt und Schlag („T 7.3“). Die Zeitachse darunter zeigt den ganzen Track als Karte
der drei Bänder (Bass außen; wo er fehlt, wird sie schmal), und die Satzzeile sagt, wann der Bass als Nächstes geht oder kommt („Bass weg
in 6 Takten · T 90“). Ein Klick in die Zeitachse wählt eine Stelle, Enter springt hin; läuft das Deck, erst das zweite Enter, und mit
Beatgrid im Takt. Ziehen dreht, **1**, **2** und **3** wechseln den Blick.

| Stil | Was du siehst |
|---|---|
| **Fläche** · **Linien** | das gemessene Spektrum über die Zeit; das Rad blättert, Strg + Rad ändert die Spanne |
| **Landschaft** | dasselbe als weiche Fläche mit Wogen, die mit jedem Schlag ausschlagen |
| **Welle** | der Klang rollt als Wasser vom Horizont heran; die vordere Kante ist jetzt |
| **Puls** | nur der Augenblick: eine Fläche, die der Klang anstößt, die Kick in der Mitte, die Mitten als Ring darum, die Höhen am Rand. Eine Taktuhr zählt die 16 Takte der Phrase |
| **Schichten** | Bass, Beat, Melodie und Höhen als vier Platten übereinander, daneben ihr Anteil |
| **Kugel** | eine Kugel aus Teilchen: innen der Bass, jede Kick eine Stoßwelle, darum die Melodie in Bändern (unten tief, oben hoch), am Pol die Höhen. Auf dem Ring um den Äquator läuft in jedem Takt ein heller Punkt herum; vorn in der Mitte ist die Eins |
| **Galaxie** | eine Spirale, ihr Radius ist die Tonhöhe: innen der Bass, nach außen die Melodie. Jeder neue Ton entzündet einen Stern, der mitdreht und verglimmt; setzt die Kick nach einer Pause wieder ein, läuft eine Welle durch die Scheibe |

Alle Stile zeigen die **Datei**, nicht EQ, Filter oder Effekte des Kanals. Gemessen ist die Höhe nur in Fläche und Linien, in den anderen ist
sie gestaltet. „Takt 1“ ist der erste erkannte Taktanfang, nicht sicher die musikalische Eins. Mehr als zwei dieser Fenster zugleich lohnen
sich selten, denn sie teilen sich die Grafik mit dem Pult: Ab zwei spielenden Decks zeichnet jedes nur jedes zweite Bild, außer du arbeitest
gerade darin.

**Griffe.** Die Hand in der Kopfleiste öffnet am unteren Rand eine Reihe Tasten
mit Live-Effekten auf die Summe aller Decks; im Studio liegt dieselbe Reihe als
Reiter „Griffe“ im Dock und wirkt auf den Beat. **Drücken hält, loslassen gibt die
Musik zurück**, die im Takt weitergelaufen ist. Stottern (1/4 bis 1/32, zwei
Triolen) und Takttor (acht Muster) sind Streifen: Finger seitwärts schieben
wechselt Länge oder Muster, der Anschlag bleibt derselbe. Auf und ab ziehen stellt
die Stärke. Dazu Rückwärts, Bandstopp, Anlauf, Zerlegen, Höhenflug (der Bass geht,
der Hall bleibt stehen), Tauchgang (die Höhen gehen) und Echo-Wurf (der letzte
Schlag fliegt weiter). Bis zu drei zugleich. „Sofort“, „Schlag“ und „Eins“ sagen, wann ein Griff einsetzt:
mit dem Finger, auf dem nächsten Schlag oder auf der nächsten Eins. Das Schloss darunter („Einrasten“) hält ihn ohne Finger, Escape löst alles. Hat die
Reihe den Fokus, liegen die Griffe auf 1 bis 9 und Q bis T. Darüber läuft im Studio
die Summe der letzten zwei Takte als Welle: hell dieser Durchlauf, gedämpft der
vorige, farbig hinterlegt, was unter deiner Hand klang. Ihr Maßstab folgt dem Pegel
in vier Stufen und wechselt nur auf der Eins; die Stufe steht oben rechts.

**Drop.** Das breite Band über den Griffen, oder die Taste **0**, überall im Studio
und im Pult. Halten: Der Bass ist weg, der Beat wird zum Wirbel, es rauscht auf, vier
Takte lang bis zur vollen Spannung. **Loslassen, wann du willst:** Der letzte Schlag
vor der Eins ist still, auf der Eins ist alles wieder da und schlägt ein. Drückst du
im Studio beim Halten 1 bis 8 oder eine Musterkachel, schlägt dieses Muster mit ein (am
Pult bleiben 1 bis 8 die Hotcues). Weiter unten auf dem Band wird er schwächer. Escape
oder vom Band gleiten bricht ab. Am Pult gilt der Takt, den man hört: der des
Taktgebers, sonst der des lautesten Decks, auch deines Stücks, wenn es auf einem liegt. Dein KI-Assistent kann es auch:
„Spann einen Drop und lande im nächsten Muster.“

**Clubfilter.** Links neben den Griffen im Studio: Die ganze Musik fährt durch ein
Filter, die Kick bleibt stehen. Im Bild ziehen: nach links wird es dumpf, nach
rechts dünn, nach oben kommt Resonanz dazu; in der Mitte ist es aus. Hinter der
Kurve steht, was von der Musik gerade durchkommt. **„Mitte auf 1“** gibt sie auf der
nächsten Eins wieder frei, der Strich darüber zeigt, wie lange noch. Umschalt macht
den Zug fein, Escape holt ihn zurück, Doppelklick geht in die Mitte. Die
durchgestrichene Trommel im Kopf öffnet die Karte „Bleibt stehen“: „Kick“, „Kick und
Bass“, „Schlagzeug“, „nichts“ oder einzelne Spuren. Was man stehen lässt, merkt sich
das Projekt, live und in der Datei klingt es gleich.
Die Filterfahrt lässt sich festhalten: unter **Fahrten**, „Neue Fahrt“, „Clubfilter“
malst du sie ins Muster. Greifst du im Lauf selbst zu, gewinnt deine Hand; der Ring
am Feld („Fahrt wieder einschalten“) holt die Fahrt mit einem Klick zurück.

**Aufnehmen.** Unter dem Pult, im Reiter **Technik**: Master, Mikrofon oder beides in zwei getrennten Dateien, mit Marken während der
Aufnahme und einem Eingangspegel zum Einpegeln vorher.
„Master“ nimmt auf, was DJ HADES spielt. Für deine Stimme klickst du auf „Mikrofon“: Es geht auf, und nach der Aufnahme wieder zu.
**Kommt zwei Sekunden lang nichts an, steht es da,** und „Meine Stimme aufnehmen“ daneben macht daraus mit einem Druck eine Aufnahme vom
Mikrofon, unter demselben Namen. Steht am roten Knopf „Gleich …“, geht das Mikrofon noch auf: Sing erst los, wenn der ganze Knopf rot ist.
Die runden Knöpfe oben im Pult und im Studio nehmen immer auf, was du hörst. Startet ein Deck die Aufnahme von selbst, ist die Musik immer
dabei; für deine Stimme dazu wählst du „beides“.
**Wechselt mitten in der Aufnahme dein Kopfhörer, geht sie von selbst in einer zweiten Datei weiter,** aber nur mit demselben Mikrofon. Bis
dahin heißt der Knopf „Aufnahme beenden“: Ein Druck, und es bleibt bei dem, was schon da ist. Am Ende nennt die Karte alle Teile. Geht eine
Aufnahme schief, steht der Grund sofort in der Karte.

---

## 2 · Piano-Roll

Noten zeichnest du am besten im Studio, im Reiter **Noten**. Der Schnitt hat dazu eine kleine eigene **Piano-Roll** unter der Zeitachse. Sie
ist anfangs zugeklappt und zeigt zwei Oktaven (C3 bis B4) und einen Takt aus sechzehn Sechzehnteln.

| Was | Wie |
|---|---|
| Note setzen | Klick ins Leere |
| Wählen | Klick auf eine Note · Strg nimmt einzelne dazu oder weg · Umschalt spannt bis zur angeklickten · ein Rahmen wählt alles, was er berührt |
| Verschieben | ziehen oder Pfeiltasten, immer die **ganze** Auswahl |
| Länge und Anschlag | an der rechten Kante ziehen · mit Umschalt senkrecht ziehen; in Zahlen geht beides in den Feldern darunter |
| Löschen | Entf |
| Bild bewegen | Strg + Rad zoomt, das Rad rollt durch alle Tonhöhen, Umschalt + Rad seitwärts |
| Vorhören | Haken „Vorhören“: Gesetzte und gedrückte Noten klingen. Von Haus aus ist er aus |
| Sichern | „In das Projekt sichern“; „Aus dem Projekt holen“ lädt den gesicherten Stand |
| Rückgängig | die zwei Knöpfe, oder Strg + Z und Strg + Y, solange du in der Rolle arbeitest |
| Ziel wählen | „Global“ ist das Stück im Studio, sonst ein Deck und sein Muster 1 bis 8. Beim Umschalten bewegt sich keine Note |
| Quantisieren | „Quantisieren…“ rückt Noten ins Raster, gerade oder in Triolen, so stark du willst, mit Swing und einer kleinen Zufallsabweichung („Humanize“) |
| Noten aus Audio | „Aus Audio…“ liest die Töne einer **einstimmigen** Aufnahme; je blasser, desto unsicherer. „Als Groove“ übernimmt nur, wann und wie stark sie kommen |

Töne dürfen übereinanderliegen und sich überlappen, auch zwei gleiche.

---

## 3 · Die Werkzeuge der Schnittseite

**Schnitt** oben links öffnet die Zeitachse: acht Spuren, **+ Spur** darunter hängt weitere an, bis zu 64, und bis 4096 Takte. Zieh Titel aus der
Bibliothek links auf eine Spur; sie rasten im Takt, mit **Alt** liegen sie frei. An der Kante ziehst du einen Clip kürzer, **W** gleicht sein Tempo an das
Projekt an. Auf **1** bis **4** liegen die Werkzeuge Zeiger, Klinge, Schieben und Lupe, **?** zeigt alle Tasten. Rechts steht der **Inspektor**
(Taste **I**): Er zeigt und stellt, was gewählt ist, und öffnet die Felder Abschnitte, Slices, Pegel messen, Spektrum, Umkehren und Stems.

**Auf einen zweiten Bildschirm:** Das Zeichen **In eigenem Fenster** oben im Schnitt löst ihn aus dem Reiter, **Zurück in den Reiter** holt
ihn wieder. Dein Stand zieht jedes Mal mit um. Solange er draußen steht, führt der Reiter zu seinem Fenster.

**Die Einfügestelle** ist die eine Stelle, um die sich alles dreht: Ein Klick in eine Spur oder ins Lineal setzt sie (blaue
Linie, mit Alt ohne Raster), die Leertaste spielt ab ihr, `S` teilt an ihr, `Strg+V` fügt an ihr ein, und zwar auf der Spur, in die zuletzt
geklickt wurde (ein Keil an ihrem Kopf zeigt sie). Läuft die Wiedergabe, wandert der Abspielkopf als rote Linie und die Einfügestelle wartet
gestrichelt; hält er an, steht die Einfügestelle dort, und die Fußzeile sagt es. Pfeiltasten rücken sie im Raster, `Pos1` und `Ende` setzen
sie an den Anfang und ans Ende. **Marken** sind etwas anderes: benannte Punkte auf der Zeitachse (`M`), aus denen der Export sein Cue-Sheet
macht. Eine **Region** (`R`) gibt einem Stück der Zeit einen Namen; auch sie lässt sich einzeln ausgeben.

**Der Zeitbereich** wählt Zeit statt Clips: Mit **Umschalt im Lineal
ziehen** — oder mit Umschalt klicken, dann reicht er von der Einfügestelle bis zum Klick. Er steht als blaues Band
im Lineal und als Schleier über allen Spuren. Solange er steht, meinen die bekannten Tasten ihn: `Strg+C` kopiert
ihn (danach irgendwo hinklicken, `Strg+V` setzt ihn dort auf denselben Spuren ein), `Entf` leert ihn (die Zeit
bleibt als Stille), `Umschalt+Entf` nimmt die Zeit heraus (alle Spuren rücken nach), `L` legt die Schleife darauf.
Der kleine Reiter über dem Band nennt die Länge: Ein Klick darauf (oder ein Rechtsklick in den Bereich) zeigt alle
Befehle, auch „Als Export-Bereich …“; am Reiter ziehen verschiebt den Inhalt — mit Fokus darauf tun es die
Pfeiltasten, Schritt für Schritt (über einem schmalen Bereich zeigt der Reiter nur sein Zeichen, die Länge steht
dann in der Fußzeile). Landet der Inhalt in etwas, das schon dort liegt, sagt die Fußzeile vor dem Loslassen, dass
er dort überblendet; liegt er zu tief darin, sagt sie ab. Die zwei Kanten lassen sich ziehen, `B` legt einen
Bereich ohne Maus an, `Esc` hebt ihn auf. Jede Tat ist ein Schritt für `Strg+Z` — und der Bereich steht danach
wieder, wo er vor der Tat stand. Ein Klick auf einen Clip hebt den Bereich auf — es gibt immer nur eine Auswahl.

**Spuren umordnen**: Am linken Rand jedes Spurkopfs sitzt ein
schmaler Griff mit einer Reihe Punkte, neben dem Farbstreifen. **Daran nach oben oder unten ziehen** stellt die Spur
an einen anderen Platz — eine blaue Linie zeigt, wo sie landet, die Fußzeile nennt den Platz, `Esc` bricht ab. Mit
der Tastatur: mit `Tab` auf den Griff, dann **Pfeil hoch** oder **Pfeil runter**, ein Platz je Druck. Die Spur zieht
mit allem um, was an ihr hängt: Clips, Name, Farbe, Pegel, Panorama, Höhe, Stumm, Solo, EQ und Filter, ihre
Automationsbahn und ihr Einfrieren. Eine Spur, die noch „Spur 3“ heißt, heißt auf dem ersten Platz „Spur 1“; ein
eigener Name bleibt. Der Umzug ist **ein** Schritt für `Strg+Z`.

Das **Werkzeugband** darüber zeigt die Befehle als Knöpfe, die Taste steht klein daneben. Ist einer grau, sagt er, warum.

**Abschnitte.** „Gruppieren“ macht aus gewählten Clips einen Abschnitt: eine gestrichelte Kachel, die du als Ganzes schiebst und von außen
kürzt. „Verknüpft wiederholen“ legt ihn noch einmal hin, mit demselben Inhalt: Was du an einem änderst, gilt für alle. „Eigenständig
kopieren“ macht eine Kopie für sich, „Auflösen“ gibt die Clips wieder frei, und „Abschnitte & Muster öffnen“ geht hinein. Jeder Griff ist
ein Schritt für Strg + Z. Abschnitte dürfen bis vier Ebenen tief ineinanderliegen.

**Slices.** „Vorschlagen“ sucht im gewählten Clip die Schläge und setzt Marken; „Empfindlich“ und „Abstand“ stellen, wie viele. „Übernehmen“
teilt den Clip an allen Marken in **einem** Schritt, „Als Pattern“ macht daraus ein Muster für den Sequenzer. Anfang und Dauer eines Clips
stellst du auf die Mikrosekunde genau. Mit „Nulldurchgang“ rastet der Schnitt dort, wo er nicht knackt, und „Crossfade“ lässt den Clip davor
hineinreichen.

**Eine Aufnahme nachsamplen.** Zieh sie auf eine Spur, wähl den Clip und drück unter **Slices** erst „Vorschlagen“, dann „Übernehmen“. Wähl
danach bis zu 32 der Stücke und drück unter „Auswahl auf Sampler-Stimmen“ erst „Auswahl prüfen“, dann „Stimmen ersetzen“. „Zum Sampler im
Pult“ öffnet das Studio: Dein Stück übernimmt die Ausschnitte und sichert sie. Setz Schritte und drück „Start“. Die Spur behält ihren Namen,
zum Beispiel „Kick“, auch wenn jetzt dein Ausschnitt klingt.

**Pegel.** „Messen“ nennt Lautheit (LUFS) und Spitze des gewählten Clips; „Lautheit“ oder „Spitze“ unter „Ziel“ stellt ihn auf deinen Zielwert.
Bei den Werten des Clips liegen auch Polarität und Zeitlage, falls zwei Spuren sich auslöschen, und die Tonhöhe in Halbtönen: mit
„Dauer halten“ bleibt er gleich lang.

**Spektrum.** „In der Nahansicht“ zeigt, welche Töne wann klingen. Zieh ein Rechteck um ein Brummen oder Pfeifen, hör hinein und drück
„Anwenden“: Es entsteht eine **neue** Datei ohne den Störton, das Original bleibt, und Strg + Z legt den Clip zurück. Was im Rechteck
mitklingt, wird mit leiser.

**Umkehren** legt den gewählten Clip rückwärts als neuen Clip an, auf Wunsch mit Hall oder Echo: der klassische Anlauf vor einem Einsatz.
**Stems** zerlegt ihn in Gehaltenes und Angeschlagenes, auf zwei neuen Spuren; schalt das Werkzeug dort erst ein.

**Automation und Einfrieren.** Jede Spur hat eine Bahn für ihren Pegel, ihr Filter oder einen Regler ihrer Effekte. Setz Punkte mit der Maus,
oder fahr im Lauf mit der Hand (Touch, Latch oder Write). Die Schneeflocke rechnet eine Spur in eine Datei und nimmt dem Rechner die Arbeit
ab; noch einmal gedrückt taut sie wieder auf.

**Exportieren.** „Exportieren…“ oben rechts öffnet die Karte:

| Was | Wahl |
|---|---|
| **Bereich** | die ganze Fläche, die Auswahl, zwischen zwei Marken, eine Region oder Takte; über den Wellen ziehst du Anfang und Ende auch mit der Hand |
| **Klang** | **Schnittmix** ohne Master-Kette, **Mastermix** mit einem Stand davon, den du vorher übernimmst |
| **Umfang** | auf Wunsch **Stems**, also je Spur eine Datei, und ein Cue-Sheet aus deinen Marken; WAV oder FLAC |
| **Abtastrate, Bitformat, Dither, Fahne, Dateiname** (aufklappen) | 44,1, 48 oder 96 kHz, 32 Bit Float, 24 oder 16 Bit; Dither, wenn das Bitformat kleiner wird; „Fahne“ schreibt den Ausklang mit; dazu eine Vorlage für den Dateinamen |

Änderst du nach dem Vorhören etwas, hör noch einmal hin, sonst lässt die Karte dich nicht ausgeben. Danach nennt sie je Datei Länge, Rate und
Größe; „Fertig“ steht erst da, wenn jede auf der Platte bestätigt ist, und ein Abbruch hinterlässt keine halbe Datei. Fertig stehen sie auch in
der Bibliothek. „Auf Deck laden“ legt eine auf ein freies Deck, „Kopie herunterladen“ speichert eine zweite, wo du willst.

**Rückgängig.** Strg + Z und Strg + Y gehen durch die Schritte dieses Projekts. Jedes Fenster hat seinen eigenen Verlauf.

**Zurück zu gestern.** Rückgängig reicht, bis du DJ HADES beendest; schließt du nur die Seite im Browser, noch zehn Minuten. Danach hilft die Zeile „Früher“ in der
Projektklappe des Studios. Sie nennt bis zu vier Zeitpunkte: So stand das Stück, bevor du nach einem Start daran weitergearbeitet hast. Ein
Griff öffnet diesen Stand als eigenes Projekt, das offene bleibt, wie es ist.

---

## 4 · Laut mixen

**Ausgangsklang.** Die Klappe **Ausgang** der Master-Karte stellt, wie die Summe begrenzt wird. **Transparent** ist die Vorgabe: Der Klang
bleibt, wie er ist, und nur Spitzen über −1 dBFS werden abgefangen. **Saturator** und **Clipper** formen bewusst mit, „Drive“ stellt, wie
stark. Höhere Stufen am **Limiter** senken diese Decke, und nur in **Legacy** lässt sich der Schutz ganz ausschalten.

**Vorlauf.** Damit die Begrenzung rechtzeitig greift, kommt der Ton 1,5 ms später; die Karte zeigt es als „Vorlauf +1,5 ms“.

**Headroom.** Die Master-Karte zeigt, wie viel Luft die höchste Spitze bis zur Decke noch hat; „Schutz“ darunter sagt, wie viel gerade
abgesenkt wird. Der Verlauf zeigt die letzten dreißig Sekunden, der Bernsteinpunkt ist der jüngste Wert.

**Effekte.** Am Master liegt ein Effekt, Echo im Takt oder Hall. **Send** an jedem Kanal stellt, wie viel davon er bekommt. Dazu hat
jeder Kanal in der untersten Zeile seines Zugs einen eigenen Effekt mit Art, Zeit als Taktteil und Mischung. Die Echozeit folgt dem
Tempo, das sein Deck gerade spielt.

**Booth.** Ein dritter Ausgang für die Box neben dir: dasselbe Programm mit eigener Lautstärke, unabhängig vom Summenregler. Er liegt auf Kanal
5/6 oder auf einem eigenen Gerät.

**Pult sichern und beim Start laden.** Die Klappe **Pult** der Master-Karte sichert das ganze Pult unter einem Namen: Kanalzüge, Crossfader,
Master, Kopfhörer, Booth, Effekte und den Key-Lock je Deck, **ohne** Titel, Positionen, Tempo und Muster. „Laden“ holt es zurück. Wählst du ein gesichertes Pult und drückst die Taste „… beim Start laden“, ist es dein **Startpult**: Beim nächsten Start lädt die
App es **einmal**, sobald die Ausgabe läuft, auch wenn das Gerät erst später kommt; jetzt ändert sich am Klang nichts. Ist die Datei weg
oder beschädigt, ändert sich nichts, und der Grund steht rot in der Klappe. „Beim Start nichts laden“ nimmt die Wahl zurück.

---

## 5 · KI-Anschluss (MCP)

`hades-mcp` ist ein eigenes, freiwilliges Programm. Es liegt neben dem Programm (am Mac in `/Applications/DJ HADES.app/Contents/MacOS`) und verbindet DJ HADES mit einem KI-Assistenten, der das Model
Context Protocol spricht. Du trägst es einmal im Programm deines Assistenten ein, und der startet es dann selbst. Wie das geht und was du
ihm sagen kannst, steht in der [Anleitung dazu](AGENT.de.md).

* **62 Werkzeuge:** Der Assistent kann das Stück lesen, messen, was gerade klingt, Beats bauen und ändern, mischen, schneiden und ausgeben.
* **Du bestimmst die Rechte** beim Eintragen: lesen, analysieren, bearbeiten, exportieren, spielen, aufnehmen, system. Ohne Angabe
  darf er **nur lesen**.
* **Was dir etwas wegnehmen könnte,** läuft über ein eigenes Werkzeug. Es ist so gekennzeichnet, dass das Programm deines
  Assistenten jedes Mal nachfragen soll.
* **Zurück geht es wie bei dir:** Noten und Tempo, die er in deinem offenen Stück ändert, nimmt **Strg + Z** zurück.
* **Was er liest, sieht sein Anbieter.** DJ HADES selbst sendet nichts ins Internet; der Assistent gibt weiter, was er abfragt.

---

## 6 · Was es nicht kann

| Sache | Stand |
|---|---|
| MIDI-Controller | nicht gebaut; MIDI-**Dateien** liest der Reiter „Ideen“ |
| Fremde Plug-ins | werden nicht geladen |
| Dateien aus der App in den Explorer ziehen | nicht gebaut; „Ausgeben“ schreibt sie. Hinein geht es |
| Key-Lock über etwa ±8 % | Artefakte sind möglich, vor allem an harten Anschlägen |
| Puffergröße einstellen | geht nicht; den Vorrat stellt die App selbst |
| AAC-Dateien | nur AAC-LC, mono oder stereo, und nur zum Lesen, nicht als Ausgabe |
| Trennung in vier Instrumente | braucht ein Modell, das nicht mitgeliefert wird; seine Trainingsdaten sind nur für Lehrzwecke freigegeben ([LIZENZEN.md](LIZENZEN.md)) |
| Mac und Linux | weniger erprobt als Windows. „Vom Rechner“ gibt es nur unter Windows. Unter Linux fehlen das eigene Fenster und das Dateifenster, darum geht dort auch das Hineinziehen nicht. Einen Ordner liest du über seinen Pfad in die Bibliothek ein, einen Titel lädst du im Deck über seinen Pfad; Klänge für eine Spur oder Kokytos wählst du danach aus der Bibliothek |

---

## 7 · Eine Sitzung zum Nachmachen

Zehn Stationen quer durch das Programm. Du brauchst zwei Titel und eine kurze Trommelaufnahme aus deiner Sammlung; WAV, FLAC und MP3 gehen.

| # | Station | Was du tust | Woran du es siehst |
|---|---|---|---|
| 1 | **Klänge** | Im Studio eine Spur wählen, im Reiter **Klänge** hineinhören, mit Eingabe behalten, im Raster ein paar Schritte setzen | Die Spur trägt den neuen Klang |
| 2 | **Audioausschnitt** | Im Schnitt die Trommelaufnahme auf eine Spur ziehen, Klappe **Slices**, „Vorschlagen“, dann „Übernehmen“ | Marken auf den Schlägen, der Clip ist geteilt |
| 3 | **Akkord** | Piano-Roll aufklappen, drei Noten auf **dasselbe** Sechzehntel setzen | Drei Noten stehen übereinander |
| 4 | **Sync** | Im Pult zwei Titel mit verschiedenem Tempo laden, in der Master-Karte unter **Tempo** ein Gesamttempo ziehen, an beiden Decks „Gesamt“ einschalten | Beide laufen im selben Tempo |
| 5 | **Abschnitt** | Im Schnitt zwei Clips wählen, daraus einen **Abschnitt** machen und ihn verknüpft wiederholen | Gestrichelte Kachel; die Wiederholung folgt der Quelle |
| 6 | **Automation** | Eine Bahn setzen und eine Linie hineinziehen | Der Wert steht an seiner Stelle; Strg + Z holt ihn zurück |
| 7 | **Export** | Bereich wählen, **Stems**, 24 Bit, rendern | Mix und Stems liegen als Dateien da |
| 8 | **Neustart** | Projekt sichern, App beenden, neu starten, Projekt öffnen | Alles steht, wo es stand |
| 9 | **Fehlende Quelle** | Eine benutzte Datei umbenennen, das Projekt ansehen, zurückbenennen | Roter Saum und rote Schraffur am Clip |
| 10 | **KI-Assistent** | Mit den Rechten `lesen,analysieren,bearbeiten` verbinden und ein Quantisieren vorschlagen lassen | Der Vorschlag nennt, wie viele Noten er bewegt |

---

## 8 · Wenn etwas klemmt

| Was du siehst | Was hilft |
|---|---|
| Leere Seite nach dem Start | Ist das **ganze** Archiv entpackt? Neben dem Programm muss der Ordner `ui` liegen |
| Durchgestrichener Lautsprecher auf gelbem Grund in der Kopfleiste | DJ HADES ist stumm gestartet, weil die Umgebungsvariable `HADES_STUMM` gesetzt ist. Entferne sie und starte neu |
| „Port … ließ sich nicht belegen“ | Auf diesem Anschluss läuft schon etwas, meist DJ HADES selbst. Schließ es. Braucht ihn ein anderes Programm, gib DJ HADES mit der Umgebungsvariablen `HADES_ADDR` einen freien, zum Beispiel `127.0.0.1:7799` |
| Ein Projekt lädt nicht | Die Meldung sagt, was an der Datei und an ihrer Vorgängerin nicht lesbar ist. Überschrieben wird die Datei nie |
| Eine Spur schweigt, das Studio nennt ihre Datei | Die Datei des Samples fehlt; alle anderen Spuren spielen weiter. Zurücklegen, dann „Klang aus Datei laden“ |
| „Die letzte Fassung dieser Datei ist beschädigt“ | Offen ist der Stand davor; es fehlt nur, was zuletzt gesichert wurde. „Verstanden“ und weiterarbeiten; die beschädigte Datei bleibt daneben liegen |
| „Die Projektdatei ist gerade gesperrt“ | Ein anderes Programm hält sie, oft der Virenscanner, oder sie ist schreibgeschützt. Das Studio wiederholt den Griff selbst; bleibt der Satz stehen, das andere Programm schließen und noch einmal |
| Ein Projekt ist aus Versehen gelöscht | Unter der Projektliste der Schnittseite steht „Zurückholen“, auch nach einem Neuladen: die drei jüngsten, der Rest hinter „weitere gelöschte“. War es im Studio offen, sagt es das Meldeband dort beim nächsten Griff und hat dieselbe Taste. Gelöschtes liegt 30 Tage im Ordner `daten` unter `projekte`, `geloescht` (höchstens 500 MiB) |
| Das Fenster ist leer oder geht nicht auf, die Musik läuft | Stirbt die Seite, lädt das Fenster sie selbst neu. Hält das nicht, öffnet sich DJ HADES im Browser, und ein Meldungsfenster nennt Grund und Adresse. Ton und Aufnahme laufen weiter. Ein leeres Fenster offen lassen: Wer es schließt, beendet DJ HADES |
| Es stockt, während der Rechner nebenher schuftet | Meist hörst du nichts davon: DJ HADES legt dann unter Windows bis zu 100 ms fertigen Ton auf Vorrat. Gespielte Tasten klingen in dieser Zeit etwas später; nach einer halben Minute Ruhe ist es wieder wie sonst, stockt es öfter, nach acht Minuten. Verzögerung und Aussetzer stehen unter **Einstellungen → Audio** |
| Kopfhörer oder Booth abgezogen | Nur dieser Weg schweigt; Anlage, Aufnahme und Studio laufen weiter. Wieder anstecken: Er kommt von selbst zurück, sobald weder Aufnahme noch Stück läuft |
| Nach „Aufräumen“ fehlen Titel in der Bibliothek | Noch einmal „Aufräumen“: Dort steht „… zurückholen“ |
| Musterknöpfe im Studio grau, ein Klick tut nichts | Die Zeile unter den Musterknöpfen nennt den Grund und hat den Knopf, der ihn aufhebt (Aufnahme sichern oder verwerfen, Neu laden, Deck als Sequenzer nutzen, Zum Pult) |
| „Die App ist neuer als diese Seite“ | Die Seite blieb offen, während eine neue Fassung startete. **Neu laden** holt die neue Oberfläche; von selbst geschieht nichts |
| Du willst einen Fehler melden | `http://127.0.0.1:7788/laufzeit` im Browser nennt die Fassung, die läuft. Das Protokoll jedes Tages liegt im Ordner `daten` unter `logs`. In beidem können Ordnernamen mit deinem Benutzernamen stehen |
