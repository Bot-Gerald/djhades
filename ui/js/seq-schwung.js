// Der Schwung eines Musters und die Schläge einer Spur: Flam und Wirbelverlauf.
//
// Die Anzeige ist das Zeitraster selbst, eine Zeile je Spur: feine Linien an den geraden Stellen, darin die Noten dort, wo sie
// klingen, links daneben, wie stark die Spur mitschwingt.
import { abonniere } from './abgriff.js';
import { dockReiterAnmelden } from './seq-dock-register.js';
import { symbol } from './symbole.js';
import { schlagWort } from './schlag-name.js';
import { spurFarbeVon } from './seq-notenraster.js';
import { FEIN } from './rad-regel.js';
import { GERADE, RASTER_TICKS, schwungStelle, schwungVon } from './schwung-stelle.js';
import { erstelleTaktWelle } from './takt-welle.js';

export { schwungStelle, schwungVon };

export const SCHWUNG_MIN = 0.5, SCHWUNG_MAX = 0.75;
/** Rasten für den Zug. Zwischen ihnen bleibt alles frei. */
export const SCHWUNG_RASTEN = Object.freeze([0.5, 0.54, 0.58, 0.62, 0.66, 0.75]);
const PPQ = 960, SECHZEHNTEL = PPQ / 4, TAKT = 4 * PPQ;

const klemme = (v, von, bis) => Math.min(bis, Math.max(von, v));
const tickVon = (t) => (t?.tick ?? 0) + (t?.subTick ?? 0) / 4294967296;
const hol = (v) => (typeof v === 'function' ? v() : v);

export function schwungRasten(v, frei = false) {
  const w = klemme(v, SCHWUNG_MIN, SCHWUNG_MAX);
  const rast = frei ? undefined : SCHWUNG_RASTEN.find((r) => Math.abs(r - w) < 0.006);
  return rast ?? Math.round(w * 200) / 200;
}

export function schwungWort(schwung) {
  if (!schwung.on || schwung.amount < 0.505) return 'gerade';
  if (schwung.amount < 0.56) return 'leicht';
  if (schwung.amount < 0.61) return 'rollend';
  if (schwung.amount < 0.65) return 'federnd';
  return schwung.amount < 0.7 ? 'triolisch' : 'punktiert';
}

const mitMuster = (p, id, aendern) => ({ ...p, patterns: p.patterns.map((m) => (m.id === id ? aendern(m) : m)) });

/** Die Tat und ihre Vorwegnahme für den Schreibweg. */
export function schwungTat(muster, schwung) {
  const tat = { tat: 'musterSchwung', ziel: { muster }, geltung: 'quelle', schwung };
  return [tat, (p) => mitMuster(p, muster, (m) => ({ ...m, groove: { ...m.groove, shuffle: schwung } }))];
}

/** Die Spuren des Sequenzers, dem das Muster gehört, in der Reihenfolge des Rasters. */
function spurenVon(projekt, muster) {
  if (!projekt || !muster) return [];
  const besitzer = [projekt.globalSequencer, ...(projekt.decks ?? [])].find((s) => s?.id === muster.ownerId);
  const jeId = new Map((projekt.tracks ?? []).map((t) => [t.id, t]));
  return (besitzer?.trackIds ?? []).map((id) => jeId.get(id)).filter(Boolean);
}

// ── Schläge einer Note ─────────────────────────────────────────────────────

/** Die Pinsel der Schlagzeile. `flam` und `ratchet` schließen sich aus: Ein Wirbel hat seinen Abstand aus dem Takt. */
export const SCHLAEGE = Object.freeze([
  { id: 'einzeln', name: 'Einzelner Schlag', schlaege: 1 },
  { id: 'flam2', name: 'Flam mit zwei Schlägen', flam: 2 },
  { id: 'flam3', name: 'Flam mit drei Schlägen', flam: 3 },
  { id: 'wirbel2', name: 'Wirbel mit zwei Schlägen', schlaege: 2 },
  { id: 'wirbel3', name: 'Wirbel mit drei Schlägen', schlaege: 3 },
  { id: 'wirbel4', name: 'Wirbel mit vier Schlägen', schlaege: 4 },
]);
const VERLAEUFE = Object.freeze([
  { id: null, name: 'alle gleich stark' },
  { id: 'rising', name: 'lauter werdend' },
  { id: 'falling', name: 'leiser werdend' },
]);

export function schlagVon(note) {
  if ((note?.ratchet ?? 1) > 1) return `wirbel${note.ratchet}`;
  return note?.flam ? `flam${note.flam.strokes}` : 'einzeln';
}

/** Die Note mit dem Schlag eines Pinsels. Fehlende Felder heißen „wie immer“ und stehen darum nicht im Projekt. */
export function mitSchlag(note, pinsel, { verlauf = null, ms = 22 } = {}) {
  const { flam: _f, ratchetShape: _r, ...rest } = note;
  const p = SCHLAEGE.find((s) => s.id === pinsel) ?? SCHLAEGE[0];
  if (p.flam) return { ...rest, ratchet: 1, flam: { strokes: p.flam, ms } };
  const neu = { ...rest, ratchet: p.schlaege };
  return p.schlaege > 1 && verlauf ? { ...neu, ratchetShape: verlauf } : neu;
}

/** Balken eines Schlags: [Lage 0..1, Höhe 0..1]. Die Höhen sind die Stärken aus `teilstaerke` im Planer. */
export function schlagBalken(art, verlauf, ms = 22) {
  const p = SCHLAEGE.find((s) => s.id === art) ?? SCHLAEGE[0];
  if (p.flam) {
    const weite = 0.1 + klemme(ms, 5, 60) / 60 * 0.22;
    return Array.from({ length: p.flam }, (_, i) => [i * weite, 0.55 + 0.45 * i / (p.flam - 1)]);
  }
  const n = p.schlaege;
  return Array.from({ length: n }, (_, i) => {
    const weg = n > 1 ? i / (n - 1) : 1;
    return [i / n, verlauf === 'rising' ? 0.35 + 0.65 * weg : verlauf === 'falling' ? 1 - 0.65 * weg : 1];
  });
}

const SVG = 'http://www.w3.org/2000/svg';
/** Die Schläge als Striche; `breite` und `hoehe` sind Pixel, damit jeder Strich gleich dick bleibt. */
function schlagbild(balken, breite = 20, hoehe = 14) {
  const bild = document.createElementNS(SVG, 'svg');
  bild.setAttribute('viewBox', `0 0 ${breite} ${hoehe}`);
  bild.setAttribute('width', String(breite)); bild.setAttribute('height', String(hoehe));
  bild.setAttribute('aria-hidden', 'true');
  for (const [lage, h] of balken) {
    const r = document.createElementNS(SVG, 'rect');
    r.setAttribute('x', String(Math.round(1 + lage * (breite - 3))));
    r.setAttribute('y', (hoehe * (1 - h)).toFixed(1));
    r.setAttribute('width', '2');
    r.setAttribute('height', (hoehe * h).toFixed(1));
    bild.append(r);
  }
  return bild;
}

// ── Fläche ─────────────────────────────────────────────────────────────────

const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });
const knopf = (klasse, name) => {
  const k = baue('button', klasse);
  k.type = 'button'; k.title = name; k.setAttribute('aria-label', name);
  return k;
};
const setzeAttribut = (el, name, wert) => { if (el.getAttribute(name) !== String(wert)) el.setAttribute(name, String(wert)); };

/** Linker Rand der Zeitachse in px: Dort steht der erste Schlag, und dort beginnt das erste Feld der Schlagzeile. */
const LINKS = 8, FELDRAND = 4;
/** Thema und Farbname einer Spur → ihre gezeigte Farbe. */
const TOENE = new Map();

/**
 * Baut den Reiter in `ziel`.
 * @param {HTMLElement} ziel
 * @param {object} studio das Objekt aus `seq-dock.js`; gebraucht werden `editor`, `schreibweg`, `ort`, `stimme`
 */
export function ruesteSchwung(ziel, studio) {
  const editor = () => hol(studio.editor), schreibweg = () => hol(studio.schreibweg) ?? editor()?.schreibweg ?? null;
  const ort = () => (hol(studio.ort) ?? editor()?.ort)?.aktuell?.() ?? null;
  const projekt = () => schreibweg()?.projekt?.() ?? null;
  const muster = () => { const id = ort()?.musterId; return id ? projekt()?.patterns?.find((m) => m.id === id) ?? null : null; };

  const wurzel = baue('div', 'schwung');
  // Oben: links Schalter, Wert und Raster, rechts die Zeitachse mit dem Griff.
  const kopf = baue('div', 'schwung-kopf');
  const schalter = knopf('schwung-taste schwung-schalter', 'Schwung ein- und ausschalten');
  schalter.append(symbol('schwung', 15));
  const zahl = baue('output', 'schwung-zahl'), raster = baue('div', 'schwung-raster');
  raster.setAttribute('role', 'radiogroup'); raster.setAttribute('aria-label', 'Worauf der Schwung liegt');
  const rasterknoepfe = [['sixteenth', '1/16', 'Sechzehntel'], ['eighth', '1/8', 'Achtel']].map(([id, text, name]) => {
    const k = knopf('schwung-taste', `Schwung auf ${name}n`);
    k.textContent = text; k.setAttribute('role', 'radio');
    k.addEventListener('click', () => schreibe({ ...stand, grid: id }));
    raster.append(k);
    return [id, k];
  });
  kopf.append(schalter, zahl, raster);
  const achse = baue('div', 'schwung-achse'), achsbild = document.createElement('canvas');
  achse.tabIndex = 0;
  achse.setAttribute('role', 'slider'); achse.setAttribute('aria-label', 'Schwung');
  achse.setAttribute('aria-valuemin', '50'); achse.setAttribute('aria-valuemax', '75');
  achse.title = 'Ziehen: Schwung · Umschalt: fein · Alt: ohne Rasten · Doppelklick: gerade';
  achse.append(achsbild);
  // Mitte: je Spur eine Zeile, links Name und Anteil, rechts ihre Noten dort, wo sie klingen.
  const feld = baue('div', 'schwung-feld'), spuren = baue('div', 'schwung-spuren'), buehne = baue('div', 'schwung-buehne');
  const leinwand = document.createElement('canvas');
  spuren.setAttribute('role', 'group'); spuren.setAttribute('aria-label', 'Wie stark jede Spur mitschwingt');
  buehne.append(leinwand);
  feld.append(spuren, buehne);
  // Unten: die Schläge der gewählten Spur, Feld für Feld unter der Zeitachse.
  const pinselreihe = baue('div', 'schlag-pinsel'), felder = baue('div', 'schlag-felder'), spurwort = baue('b', 'schlag-spur');
  pinselreihe.setAttribute('role', 'radiogroup'); pinselreihe.setAttribute('aria-label', 'Schlagart');
  felder.setAttribute('role', 'group');
  const schlagkopf = baue('div', 'schlag-kopf'); schlagkopf.append(spurwort, pinselreihe);
  wurzel.append(kopf, achse, feld, schlagkopf, felder);
  ziel.append(wurzel);

  let stand = { ...GERADE }, gezeigtesMuster = null, zug = null;
  let pinsel = 'flam2', verlauf = 'rising', ms = 22;

  // ── Hören und Schreiben ──
  let vorschau = null, unterwegs = null;
  function hoere(schwung) {
    const id = ort()?.musterId;
    if (!id || !ort()?.spielt) return;
    vorschau = { muster: id, schwung };
    unterwegs ??= (async () => {
      // Höchstens eine Planung zugleich.
      while (vorschau) {
        const jetzt = vorschau; vorschau = null;
        try { await editor()?.schwungHoeren?.(jetzt); } catch { /* Das Bild zeigt den Wert, das Loslassen schreibt ihn. */ }
      }
      unterwegs = null;
    })();
  }
  async function schreibe(schwung) {
    const id = ort()?.musterId, weg = schreibweg();
    if (!id || !weg) return;
    stand = schwung; zeige();
    vorschau = null;
    // Die letzte Vorschau darf den gesicherten Plan nicht überholen.
    await unterwegs;
    try { await weg.tat(...schwungTat(id, schwung)); } catch { lies(true); }
  }

  // ── Der Zug: auf der Achse und überall zwischen den Noten ──
  for (const flaeche of [achse, buehne]) {
    flaeche.addEventListener('pointerdown', (e) => {
      if (e.button !== 0 || !muster()) return;
      flaeche.setPointerCapture(e.pointerId);
      zug = { x: e.clientX, y: e.clientY, wert: stand.on ? stand.amount : SCHWUNG_MIN, bewegt: false, vorher: stand };
      wurzel.dataset.hand = 'true'; wecke();
    });
    flaeche.addEventListener('pointermove', (e) => {
      if (!zug) return;
      const weg = (e.clientX - zug.x) - (e.clientY - zug.y);
      zug.x = e.clientX; zug.y = e.clientY;
      zug.wert = klemme(zug.wert + weg / 160 * (SCHWUNG_MAX - SCHWUNG_MIN) * (e.shiftKey ? FEIN : 1), SCHWUNG_MIN, SCHWUNG_MAX);
      const amount = schwungRasten(zug.wert, e.altKey);
      if (amount === stand.amount && stand.on === amount > SCHWUNG_MIN) return;
      zug.bewegt = true;
      stand = { ...stand, on: amount > SCHWUNG_MIN, amount };
      zeige(); hoere(stand);
    });
    flaeche.addEventListener('pointerup', () => loslassen(false));
    flaeche.addEventListener('pointercancel', () => loslassen(true));
    flaeche.addEventListener('dblclick', () => void schreibe({ ...stand, on: false, amount: SCHWUNG_MIN }));
  }
  const loslassen = (abbruch) => {
    if (!zug) return;
    const z = zug; zug = null;
    delete wurzel.dataset.hand; wecke();
    if (!z.bewegt) return;
    if (!abbruch) { void schreibe(stand); return; }
    stand = z.vorher; zeige(); hoere(stand);
  };
  achse.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && zug) { e.preventDefault(); e.stopPropagation(); loslassen(true); return; }
    const schritt = e.shiftKey ? 0.005 : 0.01, jetzt = stand.on ? stand.amount : SCHWUNG_MIN;
    const neu = { ArrowRight: jetzt + schritt, ArrowUp: jetzt + schritt, ArrowLeft: jetzt - schritt, ArrowDown: jetzt - schritt,
      Home: SCHWUNG_MIN, End: SCHWUNG_MAX }[e.key];
    if (neu === undefined || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault(); e.stopPropagation();
    const amount = schwungRasten(neu, true);
    void schreibe({ ...stand, on: amount > SCHWUNG_MIN, amount });
  });
  // Beim ersten Einschalten soll man etwas hören.
  schalter.addEventListener('click', () => void schreibe({ ...stand, on: !stand.on, amount: !stand.on && stand.amount < 0.505 ? 0.58 : stand.amount }));

  // ── Eine Zeile je Spur ──
  const spurkarten = new Map();
  function spurkarte(id) {
    let k = spurkarten.get(id);
    if (k) return k;
    const el = baue('div', 'schwung-spur'), name = knopf('schwung-spur-name', ''), anteilfeld = baue('div', 'schwung-anteil'), fuell = baue('i', 'schwung-anteil-licht');
    const wort = baue('output', 'schwung-anteil-zahl');
    anteilfeld.append(fuell); el.append(name, anteilfeld, wort);
    anteilfeld.tabIndex = 0; anteilfeld.setAttribute('role', 'slider');
    anteilfeld.setAttribute('aria-valuemin', '0'); anteilfeld.setAttribute('aria-valuemax', '100');
    anteilfeld.title = 'Wie stark die Spur mitschwingt: ziehen, Klick schaltet aus und an';
    k = { el, fuell, name, anteilfeld, wort, wert: 1, nr: 0 };
    spurkarten.set(id, k);
    name.addEventListener('click', () => studio.waehleStimme?.(k.nr));
    const mitAnteil = (anteil) => {
      const tracks = { ...stand.tracks };
      if (anteil >= 0.995) delete tracks[id]; else tracks[id] = Math.round(anteil * 100) / 100;
      return { ...stand, tracks };
    };
    let griff = null;
    anteilfeld.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      anteilfeld.setPointerCapture(e.pointerId);
      griff = { x: e.clientX, wert: k.wert, breite: anteilfeld.offsetWidth || 70, bewegt: false, vorher: stand };
    });
    anteilfeld.addEventListener('pointermove', (e) => {
      if (!griff) return;
      const weg = e.clientX - griff.x;
      if (!griff.bewegt && Math.abs(weg) < 3) return;
      griff.bewegt = true;
      const anteil = Math.round(klemme(griff.wert + weg / griff.breite, 0, 1) * 20) / 20;
      if (anteil === k.wert) return;
      stand = mitAnteil(anteil); zeige(); if (stand.on) hoere(stand);
    });
    const ende = (abbruch) => {
      if (!griff) return;
      const g = griff; griff = null;
      if (abbruch) { stand = g.vorher; zeige(); if (stand.on) hoere(stand); return; }
      void schreibe(g.bewegt ? stand : mitAnteil(k.wert > 0 ? 0 : 1));
    };
    anteilfeld.addEventListener('pointerup', () => ende(false));
    anteilfeld.addEventListener('pointercancel', () => ende(true));
    anteilfeld.addEventListener('keydown', (e) => {
      const neu = { ArrowRight: k.wert + 0.1, ArrowUp: k.wert + 0.1, ArrowLeft: k.wert - 0.1, ArrowDown: k.wert - 0.1, Home: 0, End: 1,
        ' ': k.wert > 0 ? 0 : 1, Enter: k.wert > 0 ? 0 : 1 }[e.key];
      if (neu === undefined || e.ctrlKey || e.metaKey || e.altKey) return;
      e.preventDefault(); e.stopPropagation();
      void schreibe(mitAnteil(klemme(neu, 0, 1)));
    });
    return k;
  }

  // ── Schlagzeile ──
  const pinselknoepfe = SCHLAEGE.map((s) => {
    const k = knopf('schwung-taste', s.name);
    k.setAttribute('role', 'radio');
    k.addEventListener('click', () => { pinsel = s.id; zeigePinsel(); });
    pinselreihe.append(k);
    return [s.id, k];
  });
  const verlaufknopf = knopf('schwung-taste schlag-verlauf', 'Verlauf des Wirbels');
  verlaufknopf.addEventListener('click', () => {
    verlauf = VERLAEUFE[(VERLAEUFE.findIndex((v) => v.id === verlauf) + 1) % VERLAEUFE.length].id;
    zeigePinsel();
  });
  // Der Abstand der Flamschläge: eine Zahl zum Ziehen.
  const abstand = baue('div', 'schlag-ms');
  abstand.tabIndex = 0; abstand.setAttribute('role', 'slider'); abstand.title = 'Abstand der Flamschläge: ziehen';
  abstand.setAttribute('aria-label', 'Abstand der Flamschläge in Millisekunden');
  abstand.setAttribute('aria-valuemin', '8'); abstand.setAttribute('aria-valuemax', '50');
  const stelleMs = (v) => { ms = klemme(Math.round(v), 8, 50); zeigePinsel(); };
  let msZug = null;
  abstand.addEventListener('pointerdown', (e) => { if (e.button !== 0 || !pinsel.startsWith('flam')) return; abstand.setPointerCapture(e.pointerId); msZug = { y: e.clientY, x: e.clientX, ms }; });
  abstand.addEventListener('pointermove', (e) => { if (msZug) stelleMs(msZug.ms + (e.clientX - msZug.x - (e.clientY - msZug.y)) / 4); });
  for (const art of ['pointerup', 'pointercancel']) abstand.addEventListener(art, () => { msZug = null; });
  abstand.addEventListener('keydown', (e) => {
    const neu = { ArrowUp: ms + 1, ArrowRight: ms + 1, ArrowDown: ms - 1, ArrowLeft: ms - 1 }[e.key];
    if (neu === undefined) return;
    e.preventDefault(); e.stopPropagation(); stelleMs(neu);
  });
  pinselreihe.append(verlaufknopf, abstand);

  function zeigePinsel() {
    for (const [id, k] of pinselknoepfe) {
      setzeAttribut(k, 'aria-checked', id === pinsel);
      k.replaceChildren(schlagbild(schlagBalken(id, id.startsWith('wirbel') ? verlauf : null, ms)));
    }
    const wirbel = pinsel.startsWith('wirbel'), flam = pinsel.startsWith('flam');
    verlaufknopf.disabled = !wirbel;
    const name = `Wirbel ${VERLAEUFE.find((v) => v.id === verlauf).name}`;
    verlaufknopf.title = name; setzeAttribut(verlaufknopf, 'aria-label', name);
    verlaufknopf.replaceChildren(schlagbild([0, 1, 2, 3, 4].map((i) =>
      [i / 5, verlauf === 'rising' ? 0.3 + i * 0.175 : verlauf === 'falling' ? 1 - i * 0.175 : 0.75])));
    abstand.textContent = `${ms} ms`;
    setzeAttribut(abstand, 'aria-valuenow', ms); setzeAttribut(abstand, 'aria-disabled', !flam);
  }

  const zellen = Array.from({ length: 16 }, (_, i) => {
    const z = knopf('schlag-feld', '');
    z.removeAttribute('title');
    z.addEventListener('click', () => male(i, schlagIn(i) === pinsel && !anders(i) ? 'einzeln' : pinsel));
    felder.append(z);
    return z;
  });
  // Gehört wird der Spur nur, solange man den Reiter sieht.
  const wellenbild = baue('canvas', 'schlag-welle'), hoertakt = () => {
    const o = ort(), klingt = o?.spielt && o.klingt === gezeigtesMuster && Number.isFinite(o.klingtTick);
    return { laeuft: Boolean(klingt), tick: klingt ? o.klingtTick : null, bpm: o?.bpm ?? 120 };
  };
  const welle = erstelleTaktWelle(wellenbild, { lies: hoertakt, spanneTicks: () => TAKT, farben: () => { farben ?? leseFarben(); return { welle: farben.leise, alt: farben.leise, jetzt: farben.jetzt, gitter: 'transparent' }; } });
  let hoert = '', abWelle = null;
  function hoereSpur() {
    const nr = hol(studio.stimme) ?? 0, adr = hol(studio.adresse) ?? 'global', soll = sichtbar && gewaehlteSpur ? `${adr}/${nr}` : '';
    if (soll === hoert) return;
    hoert = soll; abWelle?.(); abWelle = null; welle.leere();
    if (soll) abWelle = abonniere({ quelle: 'spur', seqDeck: adr, stimme: nr }, (d) => { if (d.absage !== true && welle.nimm(d, performance.now())) wecke(); }, { bilder: 60, ausklang: true });
  }
  felder.append(wellenbild);
  let zellnoten = Array.from({ length: 16 }, () => []);
  const schlagIn = (i) => schlagVon(zellnoten[i][0]);
  /** Derselbe Schlag mit anderem Verlauf oder Abstand wird übermalt statt gelöscht. */
  const anders = (i) => {
    const n = zellnoten[i][0], neu = mitSchlag(n, pinsel, { verlauf, ms });
    return neu.flam?.ms !== n.flam?.ms || neu.ratchetShape !== n.ratchetShape;
  };
  function male(i, art) {
    const id = ort()?.musterId, weg = schreibweg();
    if (!id || !weg || !zellnoten[i].length) return;
    weg.aendereNoten({ ziel: { muster: id }, setzen: zellnoten[i].map((n) => mitSchlag(n, art, { verlauf, ms })) });
  }

  // ── Lesen ──
  let farben = null, merk = '', taktNr = 0, gewaehlteSpur = null;
  /** Je Zeile: die Spur, ihre Nummer, ihre Noten im gezeigten Takt. */
  let zeilen = [];
  function takt() {
    const o = ort(), m = muster();
    if (!o || !m) return 0;
    const tick = o.spielt && o.klingt === m.id && Number.isFinite(o.klingtTick) ? o.klingtTick : o.tick;
    return Math.max(0, Math.floor((Number.isFinite(tick) ? tick : 0) / TAKT));
  }
  let notenMerk = null, jeTakt = new Map(), benutzt = [];
  function ordne(m) {
    if (notenMerk === m.notes) return;
    notenMerk = m.notes; jeTakt = new Map();
    const da = new Set();
    for (const n of m.notes) {
      da.add(n.trackId);
      const t = Math.floor(tickVon(n.start) / TAKT);
      if (!jeTakt.has(t)) jeTakt.set(t, []);
      jeTakt.get(t).push(n);
    }
    benutzt = spurenVon(projekt(), m).map((t, nr) => ({ t, nr })).filter(({ t }) => da.has(t.id));
  }
  /** Übernimmt den Stand des Projekts, wenn sich etwas Sichtbares geändert hat. */
  function lies(zwinge = false) {
    if (zug) return;
    const m = muster(), spur = spurenVon(projekt(), m)[hol(studio.stimme) ?? 0] ?? null;
    const t = takt();
    const neu = m ? `${m.id}|${t}|${spur?.id}` : '';
    if (!zwinge && neu === merk && m?.notes === notenMerk && m?.groove === stand.quelle) return;
    merk = neu; taktNr = t; gewaehlteSpur = spur;
    wurzel.classList.toggle('leer', !m);
    if (!m) { stand = { ...GERADE }; zeilen = []; gezeigtesMuster = null; notenMerk = null; zeige(); hoereSpur(); return; }
    ordne(m);
    gezeigtesMuster = m.id;
    stand = schwungVon(m);
    Object.defineProperty(stand, 'quelle', { value: m.groove, enumerable: false });
    zeigeSpuren(); zeigeZellen(); zeige(); hoereSpur();
  }
  function zeigeSpuren() {
    const alle = spurenVon(projekt(), muster()), noten = jeTakt.get(taktNr) ?? [];
    const jeSpur = new Map();
    for (const n of noten) { if (!jeSpur.has(n.trackId)) jeSpur.set(n.trackId, []); jeSpur.get(n.trackId).push(n); }
    let davor = null;
    zeilen = benutzt.map(({ t, nr }) => {
      const k = spurkarte(t.id), name = studio.name?.(nr) ?? t.name ?? `Spur ${nr + 1}`, g = studio.geraetDerSpur?.(nr);
      k.nr = nr;
      // Der Name eines Geräts steht einmal, an seiner ersten Zeile.
      const kurz = schlagWort(g && !g.einzeln && g.name === davor ? g.rollenName : name);
      davor = g && !g.einzeln ? g.name : null;
      if (k.name.textContent !== kurz) k.name.textContent = kurz;
      if (k.name.title !== name) { k.name.title = name; k.name.setAttribute('aria-label', `${name} wählen`); }
      const farbe = spurFarbeVon(alle, t.id);
      if (k.farbe !== farbe) { k.farbe = farbe; k.el.style.setProperty('--spur', farbe); }
      setzeAttribut(k.el, 'data-gewaehlt', t.id === gewaehlteSpur?.id);
      return { id: t.id, k, noten: jeSpur.get(t.id) ?? [] };
    });
    const da = zeilen.map((z) => z.k.el);
    if (da.length !== spuren.children.length || da.some((el, i) => spuren.children[i] !== el)) spuren.replaceChildren(...da);
    if (feld.style.getPropertyValue('--zeilen') !== String(da.length)) feld.style.setProperty('--zeilen', String(da.length));
  }
  function zeigeZellen() {
    const noten = (jeTakt.get(taktNr) ?? []).filter((n) => n.trackId === gewaehlteSpur?.id);
    zellnoten = Array.from({ length: 16 }, () => []);
    for (const n of noten) zellnoten[klemme(Math.floor((tickVon(n.start) - taktNr * TAKT) / SECHZEHNTEL), 0, 15)].push(n);
    // Der Name des Racks wie in der Liste darüber; in der Datei heißen drei Trommelgeräte gleich „Kick“.
    const spurname = gewaehlteSpur ? studio.name?.(hol(studio.stimme) ?? 0) ?? gewaehlteSpur.name ?? 'Spur' : 'Spur', zeile = zeilen.find((z) => z.id === gewaehlteSpur?.id);
    if (spurwort.textContent !== spurname) { spurwort.textContent = spurname; spurwort.title = spurname; }
    schlagkopf.style.setProperty('--spur', zeile?.k.farbe ?? 'var(--sw-leise)');
    felder.setAttribute('aria-label', `Schläge von ${spurname}, Takt ${taktNr + 1}`);
    zellen.forEach((z, i) => {
      const n = zellnoten[i][0], art = schlagVon(n);
      const text = n ? `${art}|${n.ratchetShape ?? ''}|${n.flam?.ms ?? ''}|${n.velocity}` : '';
      if (z.dataset.bild === text) return;
      z.dataset.bild = text; z.disabled = !n;
      z.classList.toggle('besonders', !!n && art !== 'einzeln');
      setzeAttribut(z, 'aria-label', n ? `Schritt ${i + 1}: ${SCHLAEGE.find((s) => s.id === art).name}` : `Schritt ${i + 1}: keine Note`);
      z.replaceChildren(...(n ? [schlagbild(schlagBalken(art, n.ratchetShape, n.flam?.ms).map(([x, h]) => [x, h * (0.35 + 0.65 * n.velocity / 127)]), 34, 22)] : []));
    });
  }
  function zeige() {
    const prozent = Math.round((stand.on ? stand.amount : SCHWUNG_MIN) * 1000) / 10;
    zahl.textContent = `${String(prozent).replace('.', ',')} %`;
    wurzel.dataset.an = String(stand.on);
    setzeAttribut(schalter, 'aria-pressed', stand.on);
    setzeAttribut(achse, 'aria-valuenow', prozent);
    setzeAttribut(achse, 'aria-valuetext', `${zahl.textContent}, ${schwungWort(stand)}`);
    for (const [id, k] of rasterknoepfe) setzeAttribut(k, 'aria-checked', id === stand.grid);
    for (const [id, k] of spurkarten) {
      k.wert = stand.tracks[id] ?? 1;
      k.fuell.style.transform = `scaleX(${k.wert})`;
      k.wort.textContent = k.wert > 0.995 ? '' : String(Math.round(k.wert * 100));
      setzeAttribut(k.anteilfeld, 'aria-valuenow', Math.round(k.wert * 100));
      setzeAttribut(k.anteilfeld, 'aria-label', `${k.name.title}: schwingt mit`);
    }
    wecke();
  }

  // ── Bild ──
  const stift = leinwand.getContext('2d'), achsstift = achsbild.getContext('2d');
  let mass = { b: 0, h: 0, d: 1 }, achsmass = { b: 0, h: 0 }, bild = 0, rollbalken = 0;
  /** Offen sagt das Dock, im Bild der Browser; gezeichnet und gehört wird nur, wenn beides stimmt. */
  let offen = false, imBild = true, sichtbar = false;
  function sieh() { const ja = offen && imBild; if (ja === sichtbar) return; sichtbar = ja; if (ja) { lies(); wecke(); } hoereSpur(); }
  function leseFarben() {
    const s = getComputedStyle(wurzel), f = (name) => s.getPropertyValue(name).trim();
    farben = { jetzt: f('--sw-jetzt'), linie: f('--sw-linie'), leise: f('--sw-leise'), gitter: f('--sw-gitter'), fein: f('--sw-gitter-fein'), schrift: s.fontFamily, bernstein: f('--display-live'), hell: document.documentElement.dataset.thema === 'hell' };
  }
  /** Die Farbe einer Spur, wie ihre Zeile sie zeigt: je Thema einmal aus dem Stil gelesen. */
  function tonVon(k) {
    const wo = `${document.documentElement.dataset.thema ?? ''} ${k.farbe}`;
    let ton = TOENE.get(wo);
    if (!ton) { ton = getComputedStyle(k.el).borderLeftColor; if (ton) TOENE.set(wo, ton); }
    return ton;
  }
  const passe = (canvas, b, h) => { const d = Math.min(2, globalThis.devicePixelRatio || 1); canvas.width = Math.round(b * d); canvas.height = Math.round(h * d); canvas.style.width = `${canvas.width / d}px`; canvas.style.height = `${canvas.height / d}px`; return d; };
  const messer = new ResizeObserver((alle) => {
    for (const e of alle) {
      const { width: b, height: h } = e.contentRect;
      if (!b || !h) continue;
      if (e.target === buehne) mass = { b, h, d: passe(leinwand, b, h) }; else { passe(achsbild, b, h); achsmass = { b, h }; }
    }
    wecke();
  });
  messer.observe(buehne); messer.observe(achse);
  const waechter = new IntersectionObserver((liste) => { imBild = liste.at(-1).isIntersecting; sieh(); });
  waechter.observe(wurzel);
  const themenwache = new MutationObserver(() => { farben = null; wecke(); });
  themenwache.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });

  const xVon = (tick, b) => LINKS + tick / SECHZEHNTEL * (b - FELDRAND) / 16;
  /** Auf ganze Gerätepixel, wie im Raster und in der Rolle; `eins` ist die dünnste scharfe Linie. */
  const scharf = (v, d) => Math.round(v * d) / d, eins = (d) => Math.max(1, Math.round(d)) / d;

  /** Rollen die Spuren, nimmt ihr Balken den Noten rechts Platz. Achse und Schlagzeile lassen ihn dort frei: Eine Zeit steht in allen
   *  drei Zeilen übereinander. Gestellt im Bild und nicht im Messer, denn die Taktwelle misst sich danach neu. */
  function raeume() {
    const frei = Math.max(0, achsmass.b - mass.b);
    if (frei !== rollbalken) { rollbalken = frei; felder.style.setProperty('--rollbalken', `${frei}px`); }
  }
  /** Die Zeitachse: Zählzeiten und, über dem ersten Paar, der Weg von 50 bis 75 Prozent mit dem Griff; so breit wie die Noten. */
  function zeichneAchse(kopfTick) {
    const { b: ganz, h } = achsmass, { b, d } = mass, c = achsstift, halb = RASTER_TICKS[stand.grid] ?? SECHZEHNTEL;
    if (!ganz) return;
    c.setTransform(d, 0, 0, d, 0, 0); c.clearRect(0, 0, ganz, h);
    c.font = `11px ${farben.schrift}`; c.textBaseline = 'alphabetic';
    for (let i = 0; i < 16; i += 1) {
      const x = scharf(xVon(i * SECHZEHNTEL, b), d), viertel = i % 4 === 0;
      c.fillStyle = viertel ? farben.linie : farben.leise; c.globalAlpha = viertel ? 0.8 : 0.45;
      c.fillRect(x, h - (viertel ? 9 : 5), eins(d), viertel ? 9 : 5);
      if (viertel) { c.globalAlpha = 1; c.fillStyle = farben.leise; c.fillText(String(i / 4 + 1), x + 4, h - 4); }
    }
    const weg = (v) => xVon(2 * halb * v, b), von = weg(SCHWUNG_MIN), bis = weg(SCHWUNG_MAX), farbe = zug ? farben.jetzt : farben.linie;
    c.globalAlpha = 0.5; c.fillStyle = farben.leise; c.fillRect(von, 6.5, bis - von, 1);
    for (const r of SCHWUNG_RASTEN) c.fillRect(scharf(weg(r), d), 4, eins(d), 6);
    const x = weg(stand.on ? stand.amount : SCHWUNG_MIN);
    c.globalAlpha = 1; c.fillStyle = farbe;
    c.fillRect(von, 6, x - von, 2);
    c.beginPath(); c.moveTo(x - 4.5, 1); c.lineTo(x + 4.5, 1); c.lineTo(x + 4.5, 7.5); c.lineTo(x, 13); c.lineTo(x - 4.5, 7.5); c.closePath(); c.fill();
    if (kopfTick !== null) { c.fillStyle = farben.jetzt; c.fillRect(xVon(kopfTick, b) - 1, h - 9, 2, 9); }
  }

  function zeichne(o) {
    farben ?? leseFarben();
    const { b, h, d } = mass, n = zeilen.length, c = stift;
    const laeuft = o?.spielt && o.klingt === gezeigtesMuster && Number.isFinite(o.klingtTick);
    const kopfTick = laeuft && o.klingtTick - taktNr * TAKT < TAKT ? o.klingtTick - taktNr * TAKT : null;
    raeume(); zeichneAchse(kopfTick);
    c.setTransform(d, 0, 0, d, 0, 0); c.clearRect(0, 0, b, h);
    if (!n) return;
    const hoch = h / n, halb = RASTER_TICKS[stand.grid] ?? SECHZEHNTEL;
    for (let i = 0; i < 16; i += 1) {
      c.fillStyle = i % 4 === 0 ? farben.gitter : farben.fein;
      c.fillRect(scharf(xVon(i * SECHZEHNTEL, b), d), 0, eins(d), h);
    }
    zeilen.forEach((z, nr) => {
      const oben = scharf(nr * hoch, d), unten = scharf((nr + 1) * hoch, d) - eins(d), anteil = stand.tracks[z.id] ?? 1;
      const spurTon = tonVon(z.k);
      if (nr) { c.fillStyle = farben.fein; c.fillRect(0, oben - eins(d), b, eins(d)); }
      if (z.id === gewaehlteSpur?.id) { c.fillStyle = farben.fein; c.fillRect(0, oben, b, unten - oben); }
      // Der Weg von der geraden zur klingenden Stelle, leiser als jeder Schlag.
      if (stand.on && anteil > 0) {
        c.fillStyle = farben.gitter; c.globalAlpha = 0.65;
        for (let tick = halb; tick < TAKT; tick += 2 * halb) { const von = xVon(tick, b), bis = xVon(schwungStelle(tick, stand, anteil), b); if (bis - von >= 0.5) c.fillRect(von, oben, bis - von, unten - oben); }
        c.globalAlpha = 1;
      }
      // Die Noten wie ein Schlag: vorn so hoch wie stark, nach rechts läuft er über seine Länge aus. Was klingt, steht auf dem
      // Papier wie im Raster voll in seiner Farbe, weiß umrandet, vorn Bernstein; auf dem Glas leuchtet es in Bernstein.
      for (const note of z.noten) {
        const stelle = schwungStelle(tickVon(note.start) - taktNr * TAKT, stand, anteil), x = Math.round(xVon(stelle, b) * d) / d;
        const staerke = (note.velocity ?? 100) / 127, hoehe = Math.max(3, (unten - oben - 3) * (0.3 + 0.7 * staerke));
        const alter = kopfTick === null ? -1 : kopfTick - stelle, klingt = alter >= 0 && alter < 200;
        const dauer = Math.max(6, Math.min(b - x, tickVon(note.duration) / SECHZEHNTEL * (b - FELDRAND) / 16 - 3));
        const fuss = unten - eins(d), spitze = scharf(fuss - hoehe, d);
        c.beginPath(); c.moveTo(x, spitze); c.quadraticCurveTo(x + 0.18 * dauer, fuss - 1.5, x + dauer, fuss - 1.5); c.lineTo(x + dauer, fuss); c.lineTo(x, fuss); c.closePath();
        // Runde Ecken: Die spitze oben links liefe sonst als Nadel bis in die Zeile darüber.
        if (klingt && farben.hell) { c.strokeStyle = '#fff'; c.lineWidth = 3; c.lineJoin = 'round'; c.stroke(); }
        c.fillStyle = klingt && !farben.hell ? farben.jetzt : spurTon;
        c.globalAlpha = klingt ? 1 : 0.55; c.fill();
        c.globalAlpha = 1; if (klingt && farben.hell) c.fillStyle = farben.bernstein;
        c.fillRect(x, spitze, scharf(2.5, d), fuss - spitze);
      }
    });
    if (kopfTick !== null) { c.fillStyle = farben.jetzt; c.fillRect(xVon(kopfTick, b) - 1, 0, 2, h); }
  }
  function takte() {
    bild = 0;
    if (!sichtbar || !wurzel.isConnected || !mass.b) return;
    const o = ort();
    if (o?.spielt && takt() !== taktNr) lies();
    zeichne(o);
    if (welle.male(performance.now()) || o?.spielt) wecke();
  }
  function wecke() { if (!bild && sichtbar) bild = requestAnimationFrame(takte); }

  // Verborgen liest er nichts: Beim Öffnen holt `sieh` den Stand.
  const folge = () => { if (sichtbar) { lies(); wecke(); } };
  const ab = [schreibweg()?.abonniere?.(folge), (hol(studio.ort) ?? editor()?.ort)?.abonniere?.(folge)];
  zeigePinsel(); lies(true);
  return {
    // Beim Öffnen gilt er als im Bild, bis der Browser anderes sagt: Er malt sofort, nicht erst nach dessen Meldung.
    sichtbar(ja) { offen = ja; if (ja) imBild = true; sieh(); },
    /** Einmal gemalt, bevor jemand den Reiter öffnet. */
    vorbauen() { lies(); if (mass.b) zeichne(ort()); },
    auswahl() { lies(); },
    weg() {
      for (const f of ab) f?.();
      messer.disconnect(); waechter.disconnect(); themenwache.disconnect(); abWelle?.(); welle.weg();
      if (bild) cancelAnimationFrame(bild);
      wurzel.remove();
    },
  };
}

dockReiterAnmelden({ id: 'schwung', name: 'Schwung', symbol: 'schwung', reihe: 60, bauen: ruesteSchwung });
