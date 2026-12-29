// Die Rechnung hinter Zoomen, Rollen und Raster der Schnittfläche — ohne DOM.

/** Absolute Untergrenze des Zooms in px je Takt: darunter ist ein Takt kein Strich mehr. */
export const ZOOM_BODEN = 2;

/** Die feste Untergrenze. Sie gilt, solange das Stück damit ins Fenster passt. */
export const ZOOM_MIN_ALT = 24;

/**
 * Zoomfaktor aus einem Radereignis — proportional zum Weg statt je Ereignis.
 *
 * Ein Rastschritt eines Mausrads liefert in Chrome `deltaY = ±100` im Modus
 * „Pixel“ (deltaMode 0); ein Touchpad liefert viele kleine Werte. Der Faktor ist
 * `exp(-deltaY * k)` mit `k` so, dass ein Rastschritt 1,2 ergibt.
 *
 * @param {number} deltaY
 * @param {number} [deltaMode] 0 Pixel, 1 Zeilen, 2 Seiten (WheelEvent)
 * @returns {number} größer 1 hinein, kleiner 1 heraus, 1 bei 0
 */
export function zoomFaktorAusRad(deltaY, deltaMode = 0) {
  if (!Number.isFinite(deltaY) || deltaY === 0) return 1;
  // Zeilen und Seiten auf Pixel bringen: eine Zeile gilt als 100/3, eine Seite als 800.
  const pixel = deltaMode === 1 ? deltaY * (100 / 3) : deltaMode === 2 ? deltaY * 800 : deltaY;
  const k = Math.log(1.2) / 100;
  const faktor = Math.exp(-pixel * k);
  return Math.min(2, Math.max(0.5, faktor));
}

/**
 * Die Zoomgrenzen einer Fläche.
 *
 * Unten: Das ganze Stück muss ins Fenster passen dürfen — also `fensterBreite /
 * takte`, höchstens aber die feste Grenze von 24 und nie unter `ZOOM_BODEN`. Oben
 * bleibt die Grenze des Aufrufers (sie hängt an der größten Bahnbreite, die Blink
 * trägt).
 *
 * @param {number} takte Länge der Fläche in Takten
 * @param {number} fensterBreite sichtbare Bahnbreite in px
 * @param {number} obergrenze px je Takt
 * @returns {{min: number, max: number}}
 */
export function zoomGrenzen(takte, fensterBreite, obergrenze) {
  const passt = takte > 0 && fensterBreite > 0 ? fensterBreite / takte : ZOOM_MIN_ALT;
  const min = Math.max(ZOOM_BODEN, Math.min(ZOOM_MIN_ALT, passt));
  return { min, max: Math.max(min, obergrenze) };
}

/**
 * Zoomen um einen Anker: Der Takt unter `ankerPx` (Abstand vom linken Rand
 * der sichtbaren Bahn) bleibt an derselben Stelle.
 *
 * @returns {{taktBreite: number, scrollLeft: number}}
 */
export function zoomUmAnker({ taktBreite, scrollLeft, ankerPx, faktor, min, max }) {
  const neu = Math.min(max, Math.max(min, taktBreite * faktor));
  const takt = (scrollLeft + ankerPx) / taktBreite;
  return { taktBreite: neu, scrollLeft: Math.max(0, takt * neu - ankerPx) };
}

/**
 * Zoomen um die Fenstermitte.
 *
 * Für die Knöpfe ohne Zeiger (eng / mittel / weit, Plus und Minus im Band). Am linken Anschlag stimmt dieser Anker nicht: Wer bei Takt 1 steht
 * und herauszoomt, dessen Mitte läge links von Takt 0 — der Rollstand klemmt auf 0, und in der Mitte steht danach ein Takt weit rechts.
 *
 * @param {object} p
 * @param {number} p.taktBreite px je Takt jetzt
 * @param {number} p.scrollLeft Rollstand jetzt
 * @param {number} p.fensterBreite sichtbare Bahnbreite in px
 * @param {number} p.faktor größer 1 hinein
 * @param {number} p.min
 * @param {number} p.max
 * @param {{mitteTakt: number, scrollLeft: number, taktBreite: number, mittePx?: number}|null} [p.gemerkt] Was der letzte Knopfzoom hinterließ.
 * @returns {{taktBreite: number, scrollLeft: number, mitteTakt: number, mittePx: number}} `mittePx` ist die Bildstelle,
 * an der `mitteTakt` stehen soll — zusammen der Anker, den der Aufrufer sich merkt.
 */
export function zoomUmMitte({ taktBreite, scrollLeft, fensterBreite, faktor, min, max, gemerkt = null }) {
  const neu = Math.min(max, Math.max(min, taktBreite * faktor));
  const breite = Math.max(0, fensterBreite);
  const steht = !!gemerkt
    && Number.isFinite(gemerkt.mitteTakt)
    && Math.abs(gemerkt.scrollLeft - scrollLeft) < 1
    && Math.abs(gemerkt.taktBreite - taktBreite) < 1e-6;
  // Ohne gemerkte Bildstelle (oder ohne Gedächtnis) ist der Anker die Fenstermitte von jetzt.
  const mittePx = steht && Number.isFinite(gemerkt.mittePx)
    ? Math.min(breite, Math.max(0, gemerkt.mittePx))
    : breite / 2;
  const mitteTakt = steht ? gemerkt.mitteTakt : (scrollLeft + mittePx) / taktBreite;
  return { taktBreite: neu, scrollLeft: Math.max(0, mitteTakt * neu - mittePx), mitteTakt, mittePx };
}

/**
 * Ein Bereich füllt das Fenster (Zoom auf Auswahl, Lupe mit Rahmen, „ganzes
 * Stück“). `luft` ist der Rand je Seite als Anteil der Spanne.
 *
 * @returns {{taktBreite: number, scrollLeft: number}}
 */
export function zoomAufBereich({ vonTakt, bisTakt, fensterBreite, min, max, luft = 0.03 }) {
  const spanne = Math.max(1e-6, bisTakt - vonTakt);
  const rand = spanne * luft;
  const von = Math.max(0, vonTakt - rand);
  const breite = spanne + (vonTakt - von) + rand;
  const taktBreite = Math.min(max, Math.max(min, fensterBreite / breite));
  return { taktBreite, scrollLeft: Math.max(0, von * taktBreite) };
}

/** Die Rasterstufen, grob nach fein: Teile eines Takts (1 = ganzer Takt). */
export const RASTER_STUFEN = Object.freeze([4, 2, 1, 1 / 2, 1 / 4, 1 / 8, 1 / 16, 1 / 32]);

/**
 * Die Rasterstufe, die zum Zoom passt: die feinste, deren Linien noch
 * mindestens `mindestAbstand` px auseinanderliegen. So sieht man immer genau
 * das Raster, an dem gerastet wird — herausgezoomt Takte, hineingezoomt
 * Sechzehntel.
 *
 * @param {number} taktBreite px je Takt
 * @param {number} [mindestAbstand] px
 * @returns {number} eine aus `RASTER_STUFEN`
 */
export function rasterFuerZoom(taktBreite, mindestAbstand = 14) {
  let wahl = RASTER_STUFEN[0];
  for (const stufe of RASTER_STUFEN) {
    if (stufe * taktBreite >= mindestAbstand) wahl = stufe;
  }
  return wahl;
}

/**
 * Zwischen diesen Teilungen wählt die Rasterstufe „Auto“ — Teile je Takt,
 * grob nach fein, dieselbe Einheit wie `raste(wert, teilung)` im Modell
 * (1 = ganzer Takt, 4 = Viertel; 1/4 = alle vier Takte).
 *
 * Halbe Takte und Zweiergruppen fehlen mit Absicht: Wer herauszoomt, denkt in
 * Vierergruppen, wer hineinzoomt, in Schlägen — dieselbe Reihe wie die Linien
 * der Bahn (Gruppe, Takt, Schlag) und darunter die Teilungen des Schlags.
 */
export const AUTO_TEILUNGEN = Object.freeze([1 / 4, 1, 4, 8, 16, 32]);

/**
 * Die Teilung, an der „Auto“ bei diesem Zoom rastet: die feinste, deren
 * Stellen noch mindestens `mindestAbstand` px auseinanderliegen. Man rastet
 * also immer an dem, was man mit der Maus auch treffen kann — herausgezoomt
 * an Takten, hineingezoomt an Sechzehnteln, ohne einen Schalter zu suchen.
 *
 * @param {number} taktBreite px je Takt
 * @param {number} [mindestAbstand] px
 * @returns {number} eine aus `AUTO_TEILUNGEN`
 */
export function autoRasterTeilung(taktBreite, mindestAbstand = 18) {
  let wahl = AUTO_TEILUNGEN[0];
  for (const teilung of AUTO_TEILUNGEN) {
    if (taktBreite / teilung >= mindestAbstand) wahl = teilung;
  }
  return wahl;
}

/**
 * Wie weit die feinen Linien der Bahn auseinanderstehen, damit sie das
 * Raster zeigen, an dem gerastet wird — in px, oder 0 für „keine“.
 *
 * Keine feine Linie gibt es, wenn das Raster aus ist oder der Takt selbst die
 * Stufe ist (die Taktlinien stehen schon). Ist die Stufe für den Zoom zu fein,
 * steht nur jede zweite, vierte … Linie.
 *
 * @param {number} taktBreite px je Takt
 * @param {number} teilung Teile je Takt, 0 = aus
 * @param {number} [mindestAbstand] px
 * @returns {number}
 */
export function rasterLinienWeite(taktBreite, teilung, mindestAbstand = 7) {
  if (!(teilung > 1) || !(taktBreite > 0)) return 0;
  let weite = taktBreite / teilung;
  while (weite < mindestAbstand) weite *= 2;
  return weite < taktBreite ? weite : 0;
}

/**
 * Eine Stelle in Kurzform — für das Etikett an der Klinge und am Landebild:
 * Takt.Schlag, dazu das Sechzehntel im Schlag, wenn sie nicht auf dem Schlag
 * liegt, und ein „+“, wenn sie zwischen zwei Sechzehnteln liegt (frei gesetzt
 * oder ein Zweiunddreißigstel).
 *
 * Gezählt wird ab 1, wie im Lineal: Der erste Schlag des ersten Takts ist
 * „1.1“.
 *
 * @param {number} takt Stelle in Takten ab 0
 * @param {number} [schlaege] Schläge je Takt
 * @returns {string}
 */
export function stelleKurz(takt, schlaege = 4) {
  if (!Number.isFinite(takt) || takt < 0) return '';
  const jeTakt = schlaege * 4;
  const sechzehntel = takt * jeTakt;
  const ganze = Math.floor(sechzehntel + 1e-6);
  const frei = sechzehntel - ganze > 1e-4;
  const imTakt = ganze % jeTakt;
  const teil = imTakt % 4;
  let text = `${Math.floor(ganze / jeTakt) + 1}.${Math.floor(imTakt / 4) + 1}`;
  if (teil > 0 || frei) text += `.${teil + 1}`;
  return frei ? `${text}+` : text;
}

/**
 * Was das Lineal bei einem Zoom beschriftet: jeder wievielte Takt eine Zahl
 * trägt (1, 2, 4, 8, 16 …) und wie fein die Striche dazwischen sind.
 *
 * Zahlen brauchen Platz: Eine Taktnummer bekommt mindestens `zahlPlatz` px.
 * Hineingezoomt kommen Unterteilungen dazu („5.3“ für den dritten Schlag).
 *
 * @param {number} taktBreite px je Takt
 * @param {number} [zahlPlatz] px
 * @returns {{zahlAlle: number, strichStufe: number, unterZahlen: number}}
 *   `zahlAlle` Takte je Beschriftung; `strichStufe` Teile eines Takts je
 *   Strich; `unterZahlen` 0 oder 4 (Schläge beschriften)
 */
export function linealTeilung(taktBreite, zahlPlatz = 38) {
  let zahlAlle = 1;
  while (zahlAlle * taktBreite < zahlPlatz) zahlAlle *= 2;
  const strichStufe = rasterFuerZoom(taktBreite, 7);
  const unterZahlen = taktBreite / 4 >= zahlPlatz ? 4 : 0;
  return { zahlAlle, strichStufe: Math.min(strichStufe, zahlAlle), unterZahlen };
}

/**
 * Alle wie viele Takte eine Taktlinie in der Bahn steht: die kleinste
 * Zweierpotenz, bei der die Linien mindestens `mindestAbstand` px
 * auseinanderliegen. Bei gewohnter Taktweite 1; herausgezoomt 2, 4, 8 … —
 * sonst würde aus dem Raster eine graue Fläche.
 *
 * @param {number} taktBreite px je Takt
 * @param {number} [mindestAbstand] px
 * @returns {number}
 */
export function linienAlleTakte(taktBreite, mindestAbstand = 14) {
  if (!(taktBreite > 0)) return 1;
  let n = 1;
  while (n * taktBreite < mindestAbstand) n *= 2;
  return n;
}

/**
 * Das Sichtfenster in der Übersicht: Anteile 0…1 der ganzen Fläche.
 *
 * @returns {{von: number, bis: number}}
 */
export function uebersichtFenster({ scrollLeft, fensterBreite, taktBreite, takte }) {
  const gesamt = Math.max(1e-6, takte * taktBreite);
  const von = Math.min(1, Math.max(0, scrollLeft / gesamt));
  const bis = Math.min(1, Math.max(von, (scrollLeft + fensterBreite) / gesamt));
  return { von, bis };
}

/**
 * Ein Zug an der Übersicht.
 *
 * - `mitte`: der Rahmen wandert, der Zoom bleibt.
 * - `links` / `rechts`: eine Kante wandert, die andere bleibt — das ist
 *   Zoomen. Die Spanne wird so begrenzt, dass der Zoom in seinen Grenzen
 *   bleibt; die feste Kante bleibt fest.
 *
 * @param {{von: number, bis: number}} start das Fenster beim Greifen (Anteile)
 * @param {'mitte'|'links'|'rechts'} griff
 * @param {number} dAnteil Zugweg als Anteil der Übersichtsbreite
 * @returns {{taktBreite: number, scrollLeft: number}}
 */
export function uebersichtZug(start, griff, dAnteil, { fensterBreite, takte, min, max }) {
  const spanneMin = fensterBreite / (max * takte);
  const spanneMax = Math.min(1, fensterBreite / (min * takte));
  let von = start.von;
  let bis = start.bis;
  if (griff === 'mitte') {
    const spanne = bis - von;
    von = Math.min(Math.max(0, von + dAnteil), Math.max(0, 1 - spanne));
    bis = von + spanne;
  } else if (griff === 'links') {
    von = Math.min(bis - spanneMin, Math.max(bis - spanneMax, Math.max(0, von + dAnteil)));
  } else {
    bis = Math.max(von + spanneMin, Math.min(von + spanneMax, Math.min(1, bis + dAnteil)));
  }
  const spanne = Math.max(1e-9, bis - von);
  const taktBreite = Math.min(max, Math.max(min, fensterBreite / (spanne * takte)));
  return { taktBreite, scrollLeft: Math.max(0, von * takte * taktBreite) };
}

/**
 * Welchen Griff ein Druck in der Übersicht trifft.
 *
 * @param {number} anteil Stelle des Drucks, 0…1
 * @param {{von: number, bis: number}} fenster
 * @param {number} kante Breite der Kantenzone als Anteil (z. B. 8 px / Breite)
 * @returns {'links'|'rechts'|'mitte'|'aussen'}
 */
export function uebersichtGriff(anteil, fenster, kante) {
  // Ein sehr schmaler Rahmen besteht nur noch aus Kanten; dann gewinnt die nähere,
  // und die Mitte bleibt wenigstens ein Drittel, solange er breiter als drei Kanten ist.
  const breite = fenster.bis - fenster.von;
  const zone = Math.min(kante, breite / 3);
  if (anteil < fenster.von - kante || anteil > fenster.bis + kante) return 'aussen';
  if (anteil <= fenster.von + zone) return 'links';
  if (anteil >= fenster.bis - zone) return 'rechts';
  return 'mitte';
}

/**
 * Rollen am Rand während eines Zugs: Geschwindigkeit in px je Sekunde,
 * negativ nach links/oben. Innerhalb der Fläche 0; in der Randzone wächst sie
 * quadratisch bis `maxTempo`, jenseits der Kante bleibt sie dort.
 *
 * @param {number} stelle Zeigerstelle (clientX oder clientY)
 * @param {number} anfang Kante der sichtbaren Fläche
 * @param {number} ende gegenüberliegende Kante
 * @param {number} [zone] Breite der Randzone in px
 * @param {number} [maxTempo] px je Sekunde
 * @returns {number}
 */
export function randRollen(stelle, anfang, ende, zone = 48, maxTempo = 1400) {
  if (!(ende - anfang > zone * 2)) return 0;
  const links = anfang + zone - stelle;
  const rechts = stelle - (ende - zone);
  if (links > 0) return -maxTempo * Math.min(1, links / zone) ** 2;
  if (rechts > 0) return maxTempo * Math.min(1, rechts / zone) ** 2;
  return 0;
}

/** Die Stufen der Spurhöhe für Alt+Rad und die drei Knöpfe, klein nach groß. */
export const SPURHOEHE_STUFEN = Object.freeze([28, 36, 48, 60, 80, 110, 140, 170]);

/**
 * Die nächste Spurhöhe in Richtung `richtung` (+1 höher, −1 niedriger).
 * Eine Höhe zwischen zwei Stufen rastet zuerst auf die nächste in der
 * Richtung, statt eine zu überspringen.
 *
 * @param {number} hoehe
 * @param {number} richtung
 * @returns {number}
 */
export function spurHoeheStufe(hoehe, richtung) {
  if (richtung > 0) {
    return SPURHOEHE_STUFEN.find((s) => s > hoehe + 0.5) ?? SPURHOEHE_STUFEN[SPURHOEHE_STUFEN.length - 1];
  }
  if (richtung < 0) {
    return [...SPURHOEHE_STUFEN].reverse().find((s) => s < hoehe - 0.5) ?? SPURHOEHE_STUFEN[0];
  }
  return hoehe;
}
