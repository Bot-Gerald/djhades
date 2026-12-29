import { warpTaktBeiQuelle } from './schnitt-warp-modell.js';
/**
 * Die Werkzeuge der Schnittfläche — Rasten, Verbinden, Slip, Marken.
 *
 * Eine eigene Datei, weil `schnitt.js` zeichnet und hier gerechnet wird.
 */

import { symbol } from './symbole.js';
import {
  raste, RASTER_FEIN, SCHLAEGE_JE_TAKT,
  // Die Kollisionsregel: Das Modell hält die geltende Regel, diese Datei legt sie ab.
  KOLLISIONSREGELN, KOLLISION_RUECKEN,
} from './schnitt-modell.js';

/** Wo die Magnetstellung liegt. Eigener Schlüssel, nichts vom Modell. */
export const MAGNET_SCHLUESSEL = 'hades-schnitt-rasten';

/**
 * Wo die Kollisionsregel liegt. Eigener Schlüssel — und wie die Magnete eine Einstellung der Oberfläche,
 * kein Teil des Dokuments.
 */
export const KOLLISION_SCHLUESSEL = 'hades-schnitt-kollision';

/** Liest die Kollisionsregel. */
export function leseKollisionsregel(speicher = globalThis.localStorage) {
  try {
    const roh = speicher?.getItem(KOLLISION_SCHLUESSEL);
    return KOLLISIONSREGELN.includes(roh) ? roh : KOLLISION_RUECKEN;
  } catch {
    // Privater Modus oder Schrott in der Ablage.
    return KOLLISION_RUECKEN;
  }
}

/** Schreibt sie zurück. Ohne Speicher gilt sie eben nur für diese Sitzung. */
export function schreibeKollisionsregel(regel, speicher = globalThis.localStorage) {
  try {
    speicher?.setItem(KOLLISION_SCHLUESSEL, KOLLISIONSREGELN.includes(regel) ? regel : KOLLISION_RUECKEN);
  } catch {
    // siehe oben
  }
}

/**
 * Die drei Magnete, deren Stellen aus dem Modell kommen (`schnappstellen`),
 * in der Reihenfolge, in der sie in der Leiste stehen.
 *
 * Der dritte ist die Regionsgrenze.
 */
export const MAGNET_ARTEN = [
  { schluessel: 'kante', kurz: 'Kante', name: 'an einer Clipkante' },
  { schluessel: 'marke', kurz: 'Marke', name: 'an einer Marke' },
  { schluessel: 'region', kurz: 'Region', name: 'an einer Regionsgrenze' },
];

/**
 * Die eine Rasterstufe — was im Rastermenü steht, in dieser Reihenfolge.
 *
 * `'auto'` folgt dem Zoom (`autoRasterTeilung` in `schnitt-sicht.js`): Man rastet
 * an dem, was man sieht und mit der Maus treffen kann. Eine Zahl ist Teile je
 * Takt — dieselbe Einheit wie `raste(wert, teilung)` im Modell (1 = Takt, 4 =
 * Viertel, 16 = Sechzehntel).
 */
export const RASTER_WAHL = Object.freeze(['auto', 1, 2, 4, 8, 16, 32, 0]);

export function rasterWahlName(stufe) {
  if (stufe === 'auto') return 'Auto';
  if (stufe === 0) return 'Aus';
  return stufe === 1 ? 'Takt' : `1/${stufe}`;
}

function stufeSauber(roh) {
  if (roh === 'auto') return 'auto';
  // Nur Zahl oder Text: `Number(true)` wäre 1 und `Number([])` 0 — beides eine Stufe, die niemand gewählt hat.
  if ((typeof roh !== 'number' && typeof roh !== 'string') || roh === '') return null;
  const zahl = Number(roh);
  return RASTER_WAHL.includes(zahl) ? zahl : null;
}

function stufeAusSchaltern(q) {
  if (q.fein === true) return RASTER_FEIN;
  if (q.schlag === true) return SCHLAEGE_JE_TAKT;
  if (q.takt === true) return 1;
  return 0;
}

/**
 * Die Vorgabe: Das Raster folgt dem Zoom, sonst rastet nichts.
 *
 * Wer die Stufe je selbst gestellt hat, behält seine (`magneteSauber`).
 */
export function magneteVorgabe() {
  return { stufe: 'auto', kante: false, marke: false, region: false };
}

/**
 * Eine gültige `stufe` gewinnt. Das Ergebnis trägt nur noch die Stufe und die drei
 * Modellmagnete.
 */
export function magneteSauber(roh) {
  const q = roh && typeof roh === 'object' ? roh : {};
  const m = { stufe: stufeSauber(q.stufe) ?? stufeAusSchaltern(q) };
  for (const art of MAGNET_ARTEN) m[art.schluessel] = q[art.schluessel] === true;
  return m;
}

/** Stellt die Rasterstufe. Eine unbekannte Stufe ändert nichts. */
export function setzeRasterStufe(magnete, stufe) {
  const sauber = magneteSauber(magnete);
  const neu = stufeSauber(stufe);
  return neu === null ? sauber : { ...sauber, stufe: neu };
}

/** Schaltet einen der drei Modellmagnete um. Ein unbekannter Schlüssel ändert nichts. */
export function schalteMagnet(magnete, schluessel) {
  const sauber = magneteSauber(magnete);
  if (!MAGNET_ARTEN.some((art) => art.schluessel === schluessel)) return sauber;
  return { ...sauber, [schluessel]: !sauber[schluessel] };
}

/**
 * Die Teilung, an der gerade gerastet wird — Teile je Takt, 0 = frei.
 *
 * „Auto“ braucht den Zoom, und den kennt dieses Modul nicht: Wer ihn hat,
 * löst mit `loeseMagnete` auf und reicht das Ergebnis weiter. Ohne
 * Auflösung gilt bei „Auto“ der ganze Takt — die gröbste Stufe, die bei
 * jedem Zoom sichtbar ist; so rastet eine Rechnung ohne Bildschirm (ein Test,
 * ein Aufruf vor dem ersten Zeichnen) nie feiner, als man es sehen könnte.
 */
export function rasterTeilung(magnete) {
  const stufe = magneteSauber(magnete).stufe;
  // Eine feste Stufe gilt selbst: Ein `teilung` von einer früheren Auflösung, das ein Spread mitgeschleppt hat, darf nie
  // gegen sie gewinnen.
  if (stufe !== 'auto') return stufe;
  return Number.isFinite(magnete?.teilung) && magnete.teilung > 0 ? magnete.teilung : 1;
}

/** Wie eine aufgelöste Teilung heißt — für die Anzeige neben „Auto“. */
export function teilungName(teilung) {
  if (!(teilung > 0)) return 'Aus';
  if (teilung < 1) return `${Math.round(1 / teilung)} Takte`;
  return teilung === 1 ? 'Takt' : `1/${teilung}`;
}

/**
 * Löst „Auto“ für einen Zoom auf: dieselbe Stellung, dazu `teilung` als Zahl.
 *
 * @param {object} magnete Die Stellung.
 * @param {number} autoTeilung Was „Auto“ bei diesem Zoom heißt (Teile je Takt).
 */
export function loeseMagnete(magnete, autoTeilung) {
  const sauber = magneteSauber(magnete);
  const teilung = sauber.stufe === 'auto'
    ? (Number.isFinite(autoTeilung) && autoTeilung > 0 ? autoTeilung : 1)
    : sauber.stufe;
  return { ...sauber, teilung };
}

/** Liest die Magnetstellung — bei Schrott oder ohne Speicher die Vorgabe. */
export function leseMagnete(speicher = globalThis.localStorage) {
  try {
    const roh = speicher?.getItem(MAGNET_SCHLUESSEL);
    if (!roh) return magneteVorgabe();
    return magneteSauber(JSON.parse(roh));
  } catch {
    // Privater Modus oder Schrott in der Ablage.
    return magneteVorgabe();
  }
}

/** Schreibt sie zurück. Ohne Speicher gilt sie eben nur für diese Sitzung. */
export function schreibeMagnete(magnete, speicher = globalThis.localStorage) {
  try {
    speicher?.setItem(MAGNET_SCHLUESSEL, JSON.stringify(magneteSauber(magnete)));
  } catch {
    // siehe oben
  }
}

/**
 * Welche Rasterstufe gerade gilt — Teile je Takt, 0 = aus.
 */
export function rasterStufe(magnete) {
  return rasterTeilung(magnete);
}

/**
 * Die feinste eingeschaltete Gitterstufe — für Längen.
 *
 * Eine Länge ist keine Position, und deshalb steht hier eine eigene
 * Antwort: Der Kürzungsgriff und der Blendengriff rasten auf ein Gitter,
 * aber niemals auf eine fremde Clipkante — „drei Takte lang, weil dort
 * drüben ein Clip anfängt" wäre keine Auskunft, sondern ein Zufall.
 */
export function laengenTeilung(magnete) {
  return rasterStufe(magnete);
}

/**
 * Alle Stellen, die Modellmagnete anbieten — Clipkanten und Marken.
 *
 * @param {object} modell Die Fläche.
 * @param {object} magnete Welche Magnete an sind.
 * @param {Set<string>|string|null} ausser Kennungen, deren Kanten nicht
 *   zählen — der Clip, den man gerade zieht, darf nicht an sich selbst
 *   rasten (er stünde dann fest).
 * @returns {number[]}
 */
export function schnappstellen(modell, magnete, ausser = null) {
  const stellen = [];
  const raus = ausser instanceof Set ? ausser : new Set(ausser ? [ausser] : []);
  if (magnete.kante && Array.isArray(modell?.clips)) {
    for (const c of modell.clips) {
      if (raus.has(c.id)) continue;
      stellen.push(c.startTakt, raste(c.startTakt + c.laengeTakte, 0));
    }
  }
  if (magnete.marke && Array.isArray(modell?.marken)) {
    for (const k of modell.marken) stellen.push(k.takt);
  }
  // Beide Kanten je Region. Eine Region ist eine Strecke; wer an ihr rasten
  // will, meint ihren Anfang oder ihr Ende — dieselbe Rechnung wie bei der Clipkante
  // darüber.
  if (magnete.region && Array.isArray(modell?.regionen)) {
    for (const r of modell.regionen) stellen.push(r.vonTakt, r.bisTakt);
  }
  return stellen;
}

/**
 * Rastet einen Taktwert auf die nächstgelegene Stelle, die ein
 * eingeschalteter Magnet anbietet.
 *
 * Ist keiner an (oder hält jemand Alt), bleibt der Wert, wie er ist — nur
 * auf die Speichergenauigkeit des Modells gerundet, genau wie `raste(x, 0)`.
 *
 * Bei Gleichstand gewinnt das Gitter vor einer Clipkante oder Marke — es steht
 * zuerst.
 *
 * @param {number} wert Freier Taktwert.
 * @param {object} magnete Die Stellung — für „Auto“ aufgelöst (`loeseMagnete`).
 * @param {number[]} stellen Was `schnappstellen()` geliefert hat.
 */
export function rasteAuf(wert, magnete, stellen = []) {
  const w = Number(wert);
  if (!Number.isFinite(w)) return 0;
  const m = magneteSauber(magnete);
  const teilung = rasterTeilung(magnete);
  let beste = null;
  const halte = (k) => {
    if (!Number.isFinite(k)) return;
    if (beste === null || Math.abs(k - w) < Math.abs(beste - w)) beste = k;
  };
  if (teilung > 0) halte(raste(w, teilung));
  if (m.kante || m.marke || m.region) for (const s of stellen) halte(s);
  return raste(beste === null ? w : beste, 0);
}

/**
 * Die nächste Stelle in eine Richtung — Clipkanten und Marken.
 *
 * Steht hier und nicht in `schnitt.js`, weil es dieselbe Frage ist wie bei den
 * Magneten: „welche Stellen gibt es".
 *
 * @param {number} takt Wo der Kopf steht.
 * @param {number} richtung `1` vorwärts, `-1` zurück.
 * @param {number[]} stellen Alle Kandidaten, unsortiert.
 * @returns {number|null} `null`, wenn in dieser Richtung nichts mehr kommt.
 */
export function naechsteStelle(takt, richtung, stellen) {
  const eps = 1e-6;
  let beste = null;
  for (const s of stellen) {
    if (!Number.isFinite(s)) continue;
    if (richtung > 0 ? s <= takt + eps : s >= takt - eps) continue;
    if (beste === null || (richtung > 0 ? s < beste : s > beste)) beste = s;
  }
  return beste;
}

/**
 * Baut die Schalterleiste für die Magnete.
 *
 * Sie steht in der Ecke der Zeitachse.
 *
 * In der Ecke steht „Raster · Auto · 1/4“ — was gilt, liest man, ohne etwas aufzuklappen.
 *
 * @param {object} magnete Die Stellung, die gezeigt wird.
 * @param {(schluessel: string) => void} beiKlick Was ein Klick auf einen Modellmagneten auslöst.
 * @param {(stufe: string) => void} beiStufe Was eine Wahl der Stufe auslöst (der `value` des Radios).
 * @param {((text: string|null) => void)|null} [beiHinweis] Zeigt beim Überfahren oder Antabben des Knopfes einen
 *   Satz flüchtig in der Fußzeile; `null` nimmt ihn zurück. Der Knopf trägt kein `title`.
 * @returns {HTMLElement}
 */
export function baueRastenleiste(magnete, beiKlick, beiStufe, beiHinweis = null) {
  const kasten = document.createElement('div');
  kasten.className = 'schnitt-rasten';
  kasten.setAttribute('role', 'group');
  kasten.setAttribute('aria-label', 'Woran gerastet wird');

  const feld = document.createElement('div');
  feld.id = 'schnitt-raster-feld';
  feld.className = 'schnitt-rasterfeld';
  feld.setAttribute('popover', '');

  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.id = 'schnitt-raster-knopf';
  knopf.className = 'schnitt-rasterwahl';
  knopf.setAttribute('popovertarget', feld.id);
  knopf.setAttribute('aria-haspopup', 'true');
  // Kein `title`: Den Namen trägt das `aria-label` aus `zeigeMagnete`, den Satz zeigt die Fußzeile beim Überfahren.
  if (beiHinweis) {
    const sagen = () => beiHinweis('Raster — woran Clips, Schnitte und Marken einrasten · Alt beim Ziehen hebt es auf');
    const schweigen = () => beiHinweis(null);
    knopf.addEventListener('pointermove', sagen);
    knopf.addEventListener('focus', sagen);
    knopf.addEventListener('pointerleave', schweigen);
    knopf.addEventListener('blur', schweigen);
  }
  const wort = document.createElement('span');
  wort.className = 'schnitt-rasterwahl-wort';
  wort.textContent = 'Raster';
  const ist = document.createElement('b');
  ist.id = 'schnitt-raster-ist';
  ist.className = 'schnitt-rasterwahl-ist';
  knopf.append(symbol('magnet', 14), wort, ist, symbol('ab', 12));

  const stufen = document.createElement('fieldset');
  stufen.className = 'schnitt-rasterfeld-stufen';
  const stufenName = document.createElement('legend');
  stufenName.textContent = 'Raster';
  stufen.append(stufenName);
  for (const stufe of RASTER_WAHL) {
    const zeile = document.createElement('label');
    zeile.className = 'schnitt-rasterfeld-stufe';
    const radio = document.createElement('input');
    radio.type = 'radio';
    radio.name = 'schnitt-raster';
    radio.value = String(stufe);
    const name = document.createElement('span');
    name.textContent = rasterWahlName(stufe);
    zeile.append(radio, name);
    if (stufe === 'auto') {
      const dazu = document.createElement('small');
      dazu.id = 'schnitt-raster-auto';
      dazu.textContent = 'folgt dem Zoom';
      zeile.append(dazu);
    }
    radio.addEventListener('change', () => beiStufe(radio.value));
    // Die Maus hat gewählt und ist fertig; die Pfeiltasten wählen weiter (`detail` ist bei ihnen 0).
    radio.addEventListener('click', (e) => { if (e.detail > 0) feld.hidePopover(); });
    stufen.append(zeile);
  }

  const auch = document.createElement('fieldset');
  auch.className = 'schnitt-rasterfeld-auch';
  const auchName = document.createElement('legend');
  auchName.textContent = 'Zusätzlich einrasten';
  auch.append(auchName);
  for (const art of MAGNET_ARTEN) {
    const schalter = document.createElement('button');
    schalter.type = 'button';
    schalter.className = 'schnitt-rasten-knopf';
    schalter.dataset.magnet = art.schluessel;
    schalter.textContent = art.name;
    schalter.setAttribute('aria-pressed', String(magnete[art.schluessel] === true));
    schalter.addEventListener('click', () => beiKlick(art.schluessel));
    auch.append(schalter);
  }

  const hinweis = document.createElement('p');
  hinweis.className = 'schnitt-rasterfeld-hinweis';
  const alt = document.createElement('kbd');
  alt.textContent = 'Alt\u2060';
  hinweis.append(alt, ' beim Ziehen: frei, ohne Raster');
  feld.append(stufen, auch, hinweis);

  // Unter den Knopf, linksbündig. Vor dem Öffnen gesetzt (`beforetoggle`), sonst stünde das Feld ein Bild lang in der
  // Fenstermitte, wo der Browser ein `popover` von sich aus hinlegt.
  feld.addEventListener('beforetoggle', (e) => {
    if (e.newState !== 'open') return;
    const k = knopf.getBoundingClientRect();
    feld.style.setProperty('left', `${Math.max(4, k.left)}px`);
    feld.style.setProperty('top', `${k.bottom + 4}px`);
  });
  feld.addEventListener('toggle', (e) => {
    const offen = e.newState === 'open';
    knopf.setAttribute('aria-expanded', String(offen));
    if (!offen) return;
    // Erst jetzt hat das Feld eine Breite: nie über den rechten Fensterrand hinaus.
    const f = feld.getBoundingClientRect();
    if (f.right > window.innerWidth - 4) feld.style.setProperty('left', `${Math.max(4, window.innerWidth - f.width - 4)}px`);
    (feld.querySelector('input:checked') ?? feld.querySelector('input'))?.focus();
  });
  // Das offene Feld behält seine Tasten — dasselbe Muster wie der Ebenenschirm und der Warp-Dialog
  // (`stopPropagation` am Feld).
  feld.addEventListener('keydown', (e) => {
    e.stopPropagation();
    const fertig = e.key === 'Escape' || (e.key === 'Enter' && e.target instanceof HTMLInputElement);
    if (!fertig) return;
    e.preventDefault();
    feld.hidePopover();
    knopf.focus();
  });
  knopf.setAttribute('aria-expanded', 'false');

  kasten.append(knopf, feld);
  return kasten;
}

/**
 * Zeigt die Stellung an der Leiste: den Knopf, die Radios und `aria-pressed`
 * der drei Schalter. Bei „Auto“ steht am Knopf, was Auto gerade heißt
 * („Auto · 1/4“) — sonst wüsste man erst nach dem Loslassen, woran man
 * gerastet hat. Sind Modellmagnete an, trägt der Knopf `data-auch` (ein
 * Punkt) und sagt es in seinem Namen ganz.
 */
export function zeigeMagnete(magnete, wurzel = document) {
  for (const knopf of wurzel.querySelectorAll('[data-magnet]')) {
    knopf.setAttribute('aria-pressed', String(magnete[knopf.dataset.magnet] === true));
  }
  const knopf = wurzel.querySelector('#schnitt-raster-knopf');
  if (!knopf) return;
  const sauber = magneteSauber(magnete);
  for (const radio of wurzel.querySelectorAll('input[name="schnitt-raster"]')) {
    radio.checked = radio.value === String(sauber.stufe);
  }
  const aufgeloest = sauber.stufe === 'auto' && Number.isFinite(magnete?.teilung);
  const istText = aufgeloest ? `Auto · ${teilungName(magnete.teilung)}` : rasterWahlName(sauber.stufe);
  const ist = wurzel.querySelector('#schnitt-raster-ist');
  if (ist && ist.textContent !== istText) ist.textContent = istText;
  const auto = wurzel.querySelector('#schnitt-raster-auto');
  const autoText = aufgeloest ? `folgt dem Zoom · jetzt ${teilungName(magnete.teilung)}` : 'folgt dem Zoom';
  if (auto && auto.textContent !== autoText) auto.textContent = autoText;
  const auch = MAGNET_ARTEN.filter((art) => sauber[art.schluessel]).map((art) => art.name);
  knopf.dataset.auch = String(auch.length > 0);
  knopf.setAttribute('aria-label',
    `Raster: ${istText.replace(' · ', ', zurzeit ')}${auch.length ? `; zusätzlich ${auch.join(', ')}` : ''}`);
}

// ── Slice-Werkzeuge: Einsätze, Nulldurchgänge, Ausschnitt
//
// Warum hier und nicht in `schnitt-modell.js`. Die Grenze ist dieselbe wie
// oben bei den Magneten: Was in der Datei landet — Clips, Marken — gehört ins
// Modell.

/** Wo die Slice-Einstellung liegt. Eigener Schlüssel, nichts vom Modell. */
export const SLICE_SCHLUESSEL = 'hades-schnitt-slices';

/**
 * `empfindlichkeit: 0,5` trifft in der Engine Wert für Wert die Spitzenauswahl,
 * die schon in den Onset-Ticks der Kachel steckt; `abstandMs: 30` ist deren
 * `MINDEST_ABSTAND_S`. Und `nullrasten` ist aus.
 */
export function sliceWahlVorgabe() {
  return { empfindlichkeit: 0.5, abstandMs: 30, nullrasten: false };
}

export function sliceWahlSauber(roh) {
  const q = roh && typeof roh === 'object' ? roh : {};
  const v = sliceWahlVorgabe();
  const e = Number(q.empfindlichkeit);
  const a = Number(q.abstandMs);
  return {
    empfindlichkeit: Number.isFinite(e) ? Math.min(1, Math.max(0, e)) : v.empfindlichkeit,
    // Eine Millisekunde ist die feinste Stufe, die die Engine annimmt
    // (`Slicewahl::sauber`), zehn Sekunden die gröbste.
    abstandMs: Number.isFinite(a) ? Math.min(10000, Math.max(1, Math.round(a))) : v.abstandMs,
    nullrasten: q.nullrasten === true,
  };
}

/** Liest sie — bei Schrott oder ohne Speicher die Vorgabe. */
export function leseSliceWahl(speicher = globalThis.localStorage) {
  try {
    const roh = speicher?.getItem(SLICE_SCHLUESSEL);
    if (!roh) return sliceWahlVorgabe();
    return sliceWahlSauber(JSON.parse(roh));
  } catch {
    // Privater Modus oder Schrott in der Ablage.
    return sliceWahlVorgabe();
  }
}

/** Schreibt sie zurück. Ohne Speicher gilt sie eben nur für diese Sitzung. */
export function schreibeSliceWahl(wahl, speicher = globalThis.localStorage) {
  try {
    speicher?.setItem(SLICE_SCHLUESSEL, JSON.stringify(sliceWahlSauber(wahl)));
  } catch {
    // siehe oben
  }
}

/**
 * Rechnet eine QUELLsekunde in einen Takt der Fläche um.
 *
 * Die eine Richtung, in der ein Einsatz auf die Fläche kommt. Ein Clip zeigt
 * seine Quelle ab `quelleStartS`; mit Tempo-Angleich ist eine Quellsekunde
 * `dehnung` Flächensekunden lang.
 *
 * @param {number} quelleS Stelle in der Quelldatei, in Sekunden.
 * @param {{startTakt:number, quelleStartS:number}} clip
 * @param {number} dehnung `clipDehnung(clip, tempo)`
 * @param {number} sekundenJeTakt `takteInSekunden(1, tempo)`
 * @returns {number|null} `null`, wenn die Zahlen keinen Takt ergeben.
 */
export function quellSekundeInTakt(quelleS, clip, dehnung, sekundenJeTakt, uhr = null) {
  const s = Number(quelleS);
  const start = Number(clip?.startTakt);
  const d = Number(dehnung);
  const jt = Number(sekundenJeTakt);
  if (!Number.isFinite(s) || !Number.isFinite(start)) return null;
  if (!Number.isFinite(d) || d <= 0 || !Number.isFinite(jt) || jt <= 0) return null;
  return start + warpTaktBeiQuelle(clip,s,uhr || 240/jt,d);
}

/**
 * Welche Einsätze in diesem Clip liegen — als absolute Takte.
 *
 * Die Kanten fallen weg, und zwar mit Abstand. Ein Einsatz genau auf der
 * Clipkante ist kein Schnitt, sondern die Kante selbst; einer ein
 * Sechzehntelmillisekunde daneben ergäbe einen Slice, den das Modell wegen seiner
 * Mindestlänge ohnehin ablehnt (`teilKlage`).
 *
 * @param {number[]} einsaetzeS Quellsekunden, aufsteigend.
 * @param {{startTakt:number, laengeTakte:number, quelleStartS:number}} clip
 * @param {number} dehnung
 * @param {number} sekundenJeTakt
 * @param {number} randTakte Wie weit ein Einsatz von einer Kante weg sein muss.
 * @returns {number[]}
 */
export function einsaetzeImClip(einsaetzeS, clip, dehnung, sekundenJeTakt, randTakte = 0, uhr = null) {
  if (!Array.isArray(einsaetzeS) || !clip) return [];
  const von = Number(clip.startTakt);
  const bis = von + Number(clip.laengeTakte);
  if (!Number.isFinite(von) || !Number.isFinite(bis)) return [];
  const raus = [];
  for (const s of einsaetzeS) {
    const t = quellSekundeInTakt(s, clip, dehnung, sekundenJeTakt, uhr);
    if (t === null) continue;
    if (t <= von + randTakte || t >= bis - randTakte) continue;
    raus.push(t);
  }
  return raus;
}

/**
 * Der nächstgelegene Nulldurchgang in einem `HWS1`-Fenster.
 *
 * Warum der linke Kanal entscheidet. Ein Stereosignal hat zwei Nulldurchgänge,
 * und sie liegen selten auf demselben Sample; einen gemeinsamen gibt es im
 * Allgemeinen nicht.
 *
 * @param {Int16Array} werte Verschachtelt L,R — die Sicht aus `liesSamples`.
 * @param {number} erstesFrame Frame-Nummer des ersten Wertepaars.
 * @param {number} zielFrame Wo gesucht wird.
 * @param {number} weite Wie viele Frames nach jeder Seite höchstens.
 * @returns {number|null} Frame-Nummer, oder `null`, wenn keiner in Reichweite.
 */
export function nullDurchgang(werte, erstesFrame, zielFrame, weite) {
  if (!werte || !werte.length) return null;
  const n = Math.floor(werte.length / 2);
  const mitte = Math.round(zielFrame - erstesFrame);
  if (!Number.isFinite(mitte)) return null;
  const w = Math.max(0, Math.round(weite));
  // Beide Richtungen zugleich, damit wirklich der nächstgelegene
  // gewinnt: Erst links, dann rechts wäre eine Rangfolge, die niemand
  // gemeint hat.
  for (let d = 0; d <= w; d += 1) {
    for (const i of d === 0 ? [mitte] : [mitte - d, mitte + d]) {
      if (i <= 0 || i >= n) continue;
      const a = werte[(i - 1) * 2];
      const b = werte[i * 2];
      if ((a <= 0 && b > 0) || (a >= 0 && b < 0)) return erstesFrame + i;
    }
  }
  return null;
}
