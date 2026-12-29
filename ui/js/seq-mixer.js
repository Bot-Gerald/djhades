/**
 * Die Mixerseite des Studios.
 *
 * Aufbau, dem Signal nach von links nach rechts: die Kanalzüge, die Rückwege Raum, Echo und Glanz, das Pumpen, das Weichen, die
 * Summe. Alles liegt offen; nichts klappt auf und zu.
 */
import {abonniere} from './abgriff.js';
import { spektrum, stereobild } from './abgriff-bild.js';
import { meldeGriff, ruesteDrehregler } from './drehregler.js';
import { formatiere, runde } from './geraet-katalog.js';
import { musterSchreibweg } from './geraet-musterklang.js';
import { werteLokal } from './geraet-regler.js';
import { erstelleNahtMessung, naehteVon, ratGriff, ratZur } from './kick-bass.js';
import { handlage } from './leichte-anzeige.js';
import { istGehalten, liveZug } from './live-zug.js';
import { nurMusterwahl } from './seq-projekt.js';
import { STIMMFARBEN, geraetBild, geraetFarbeVon, geraetKatalogFront, notenFarbe, zeigeMenue } from './seq-geraete-rack.js';
import { spurSymbol } from './seq-schrittraster.js';
import { kickFinden } from './spur-wuerfe.js';
import { griff } from './seq-mixer-griff.js';
import { wegBild, wegSkala, wegspeicher, wegzeit } from './effekt-weg.js';
import { echoBild, nahtBild, neigungsBild, pegelBild, pegelWand, pumpenBild, raumBild, weichenBild } from './seq-mixer-bilder.js';
import {
  BAENDER, GLANZ_VORLAGEN, KLANG_REGLER, PUMPEN_AN_DB, REGLER, SPUR_REGLER, SUMME_PRESETS, WEICH_REZEPTE, WEICH_TIEFEN, aendertMix, anzeigeWert, bpmVon, faderAnteil, faderDb,
  griffBefehle, griffWerte, klangAnzeige, klangBefehle, klangGriff, klangHandwerte, klangKurve, klangText, klangwerte, liesSpur, mixAnwenden, mixLokal, mixRumpf, mixVon, neigungsEcken,
  reglerBefehl, reglerWert, rollZiel, spurRumpf, spurText, spurwerte, spurenVon, torBefehle, tore, wertText, wischWahl, zuegeVon, zustandVon,
} from './seq-mixer-modell.js';
import { PEGEL_STILL, pegelmessung } from './seq-pegelmessung.js';
import { neueId } from './protocol.js';
import { tonhoeheName } from './tonart.js';
import { oeffneZahlfeld } from './zahlfeld.js';
import { effektName } from './schnitt-fx-modell.js';
import { FX_BILD } from './schnitt-fx-modell.js';
import { symbol } from './symbole.js';
import { anschlagNeu, breiteZahl, pumpForm, pumpGipfel, schlagMsVon } from './seq-mixer-modell.js';
import { breitGriff, breiteBefehle, breiteRumpf, breiteWerte, offeneWeiten } from './seq-breite.js';
import { pumpGriff } from './seq-mixer-pumpgriff.js';

const OFFEN_SCHLUESSEL = 'hades-seq-mixer-offen';
const WEG_NAME = Object.freeze({raum: 'Raum', delay: 'Echo', glanz: 'Glanz', pumpen: 'Pumpen', weichen: 'Weichen'});
/** Die Zeilen der Tabelle: Kennung am Zug, gedrucktes Wort, das Feld rechts, das dazu gehört. */
const ZEILEN = Object.freeze([['raum', 'Raum', 'raum'], ['delay', 'Echo', 'delay'], ['glanz', 'Glanz', 'glanz'], ['duckDb', 'Pumpen', 'pumpen'],
  ['duckLaenge', 'Länge', 'pumpen'],
  ['pan', 'Pan', null], ['breite', 'Breite', null]]);
/** Darüber der Klangzug der Spur (EQ und Filter), der als Klang der Spur gesichert wird, nicht als Mix. */
const KLANG = Object.freeze(Object.keys(KLANG_REGLER)), ALLE_REGLER = Object.freeze({...SPUR_REGLER, ...KLANG_REGLER});
/** Die gedruckte Skala der Fader; dieselben Stellen tragen in jedem Zug eine feine Linie. */
const SKALA = Object.freeze([6, 0, -6, -12, -24, -48]);
/**
 * Diese Linien als ein Hintergrund der Bahn. Die Stelle ist die der Kappe, `8px + (1 − Anteil) · (100 % − 16px)`; ein Prozent zählt
 * beim Hintergrund ohne die Dicke der Linie.
 */
const STRICHE = SKALA.map(db => { const r = 1 - faderAnteil(db), f = `var(--${db === 0 ? 'gedaempft' : 'druck'})`; return `linear-gradient(${f}, ${f}) 0 calc(${100 * r}% + ${8 - 15 * r}px) / 26px 1px no-repeat`; }).join(', ');
/** Ein stiller Zug tritt zurück, sein Pegel mit ihm: dasselbe Maß wie `.mx-zug[data-zu]` im Stilblatt. */
const STILL_DECK = 0.55;
/** So lange baut der erste Klick, bis das erste Bild kommt, und so lange jedes Bild danach (ms). */
const BAU_KLICK_MS = 8, BAU_BILD_MS = 6;
/** Der leise Schritt des Rasters: So stark ist der gepunktete Schlag im Bild des Pumpens. */
const LEISER_SCHLAG = 60;
/** Wie viele Effektzeichen in der Zeile „Effekte“ nebeneinander passen. */
const FX_PLATZ = Object.freeze({zug: 4, rolle: 3});
const GERAETE = Object.freeze([
  {id: 'raum', regler: ['hall.decaySeconds', 'hall.size', 'hall.predelayMs', 'hall.width', 'hall.lowCutHz', 'hall.highCutHz', 'hp.hz', 'hall.levelDb'],
    flaeche: ['hall.decaySeconds', 'hall.size']},
  {id: 'delay', regler: ['delay.timeBeats', 'delay.feedback', 'delay.width', 'delay.fbHighPassHz', 'delay.fbLowPassHz', 'delay.levelDb'],
    flaeche: ['delay.timeBeats', 'delay.feedback']},
  {id: 'glanz', regler: ['melinoe.decaySeconds', 'melinoe.shimmer', 'melinoe.sparkle', 'melinoe.size', 'melinoe.width', 'melinoe.highCutHz', 'melinoe.duckDb', 'melinoe.levelDb'],
    flaeche: ['melinoe.decaySeconds', 'melinoe.shimmer']},
  {id: 'pumpen', regler: ['duck.attackMs', 'duck.holdMs', 'duck.releaseMs', 'duck.curve', 'duck.velocity', 'duckReturnDb'], flaeche: ['duck.releaseMs', 'duckReturnDb'], tief: true},
  {id: 'weichen', regler: [...WEICH_TIEFEN, 'weich.anstiegMs', 'weich.rueckkehrMs'], flaeche: ['weich.rueckkehrMs', 'weich.raumDb'], tief: true},
]);
const SUMMENREGLER = Object.freeze(['limit.boostDb', 'glue.thresholdDb', 'sat.driveDb', 'tilt.lowDb', 'tilt.highDb', 'limit.ceilingDbtp']);
const SUMME_BILD = Object.freeze({sauber: 'kurvegerade', dicht: 'kurveknie', hart: 'kurvehart'});

const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});
function tastknopf(klasse, bild, label, groesse = 14) {
  const k = baue('button', klasse); k.type = 'button'; k.append(typeof bild === 'string' ? symbol(bild, groesse) : bild); k.setAttribute('aria-label', label); k.title = label;
  return k;
}
const svgTeil = (tag, klasse) => { const el = document.createElementNS('http://www.w3.org/2000/svg', tag); el.setAttribute('class', klasse); return el; };
/** Wie lang das längste Wort eines Namens ist: Ab da wird enger gesetzt, denn gebrochen wird nur zwischen Wörtern. */
const worte = text => text.split(/[\s-]+/), langesWort = text => Math.max(...worte(text).map(w => w.length));
const gedrueckt = (k, an) => { const w = String(an); if (k.getAttribute('aria-pressed') !== w) k.setAttribute('aria-pressed', w); };

/**
 * @param {{host: HTMLElement, schreibweg: object, sende: Function, adresse: () => string, projektName: () => string|null,
 *   katalog: () => object|null, fenster: Function, waehle: Function, effekte?: (nr: number, knopf: HTMLElement) => void,
 *   klangGeaendert?: () => void, klangOffen?: () => boolean}} o  `klangGeaendert` sichert EQ und Filter mit dem Klang der Spuren,
 *   `klangOffen` sagt, ob davon noch etwas aussteht
 */
export function ruesteSeqMixer({host, schreibweg, sende, adresse, projektName, katalog, fenster, waehle, effekte = null, klangGeaendert = () => {}, klangOffen = () => true}) {
  const wurzel = baue('div', 'mx'), pult = baue('div', 'mx-pult'), reihe = baue('div', 'mx-zuege'), felder = baue('aside', 'mx-felder');
  const pegelflaeche = baue('canvas', 'mx-pegelwand'), wand = pegelWand(pegelflaeche); pegelflaeche.setAttribute('aria-hidden', 'true');
  wurzel.style.setProperty('--mx-reihen', String(1 + ZEILEN.length + (effekte ? 1 : 0))); wurzel.style.setProperty('--mx-striche', STRICHE);
  pult.setAttribute('role', 'group'); pult.setAttribute('aria-label', 'Kanalzüge'); felder.setAttribute('aria-label', 'Raum, Echo, Glanz, Pumpen, Weichen und Summe');
  const meldung = baue('p', 'mx-meldung'); meldung.setAttribute('role', 'alert'); meldung.hidden = true;
  // Die gedruckte Spalte: Namen der Zeilen und die Skala der Fader, einmal für alle Züge. Unten und oben die zwei Griffe,
  // die alle Züge betreffen.
  const druck = baue('div', 'mx-druck'), zeilenNamen = new Map();
  const alleAuf = tastknopf('mx-taste mx-alleauf', 'spuren', 'Alle Geräte aufklappen oder schließen', 15);
  const still = tastknopf('mx-taste mx-frei', 'solo', 'Stumm und Solo überall lösen', 14);
  // Der Name der Zeile „Breite“ ist selbst eine Taste: Sie macht das ganze Stück breit.
  const breitTaste = tastknopf('mx-breit', 'breite', 'Breite', 12); breitTaste.append(baue('span', '', 'Breite'));
  {
    const kopf = baue('div', 'mx-druck-kopf'), namen = baue('div', 'mx-tabelle'), skala = baue('div', 'mx-skala'), fuss = baue('div', 'mx-druck-fuss');
    kopf.append(alleAuf); fuss.append(still);
    for (const [art, wort] of [['eq', 'EQ'], ['filter', 'Filter']]) { const s = baue('span', '', wort); zeilenNamen.set(art, s); namen.append(s); }
    for (const [art, wort] of ZEILEN) { const s = art === 'breite' ? breitTaste : baue('span', '', wort); zeilenNamen.set(art, s); namen.append(s); }
    if (effekte) namen.append(baue('span', '', 'Effekte'));
    for (const db of SKALA) { const s = baue('span', '', db > 0 ? `+${db}` : String(db).replace('-', '−')); s.style.setProperty('--anteil', String(faderAnteil(db))); skala.append(s); }
    druck.append(kopf, namen, skala, baue('span', 'mx-druck-db', 'dB'), fuss);
  }
  pult.append(druck, reihe);
  // Die Hülle misst Breite und Höhe (Container), das Innere richtet sich danach: flach im Dock, hoch als ganze Seite.
  const innen = baue('div', 'mx-innen'); innen.append(pult, felder, meldung); wurzel.append(innen); host.append(wurzel);

  // Rollen: Gerollt wird, wenn der Browser die Seite gesetzt hat und bevor er sie zeigt; genau dann meldet sich der Beobachter.
  let roll = 0, rollNach = null, hol = false, selbst = null;
  const gesetzt = new ResizeObserver(() => {
    const breite = pult.clientWidth; if (!breite) return;
    if (rollNach !== null) { pult.scrollLeft = rollNach; rollNach = null; }
    if (!hol) return;
    hol = false;
    // Ist das Gerät aufgeklappt, steht der Zug der Spur hinter dem des Geräts und geht vor. Unter der Hand rollt nichts weg.
    const el = zuege.findLast(z => z.spuren.some(s => s.nr === gewaehlt))?.el.huelle;
    if (!el || wurzel.querySelector('[data-zieht], [data-handelt]')) return;
    const ziel = rollZiel({links: pult.scrollLeft, breite, druck: druck.offsetWidth, x: el.offsetLeft - pult.offsetLeft, b: el.offsetWidth});
    if (ziel !== null) pult.scrollLeft = ziel;
  });
  const nachDemSetzen = () => { gesetzt.unobserve(pult); gesetzt.observe(pult); };
  pult.addEventListener('scroll', () => { roll = pult.scrollLeft; }, {passive: true});
  /** Eine Wahl aus dem Mixer selbst: Der Zug steht schon unter dem Zeiger und bleibt, wo er ist. */
  const waehleHier = nr => { selbst = nr; waehle(nr); };

  const adr = () => adresse() || 'global';
  const projekt = () => schreibweg.projekt?.() ?? null;
  /** `gezeigt`: der Stand, aus dem gezeichnet wird; `fertig`: derselbe, sobald alles von ihm dasteht. */
  let zuege = [], sichtbar = false, bauStand = '', gezeigt = null, fertig = null, ab = [], gewaehlt = null;
  const offen = new Set();
  const offenLesen = () => { offen.clear(); try { for (const id of JSON.parse(localStorage.getItem(OFFEN_SCHLUESSEL) ?? '{}')[projektName() ?? ''] ?? []) offen.add(id); } catch { /* alles zu */ } };
  const offenMerken = () => { try { const a = JSON.parse(localStorage.getItem(OFFEN_SCHLUESSEL) ?? '{}'); a[projektName() ?? ''] = [...offen]; localStorage.setItem(OFFEN_SCHLUESSEL, JSON.stringify(a)); } catch {  } };

  let meldeUhr = 0;
  const melde = satz => { meldung.textContent = satz; meldung.hidden = !satz; clearTimeout(meldeUhr); if (satz) meldeUhr = setTimeout(() => { meldung.hidden = true; }, 5000); };
  async function tat(rumpf) {
    const p = projekt();
    if (!p) return;
    if (!aendertMix(p, rumpf)) { stelle(true); return; }
    try { await schreibweg.tat(rumpf, mixLokal(rumpf)); } catch (fehler) { melde(String(fehler?.message ?? fehler)); stelle(true); }
  }

  // EQ und Filter stehen erst nach dem Klangsichern im Projekt.
  const klangHand = klangHandwerte(klangOffen);
  const klangVon = (spur) => klangHand.anwenden(spur.id, klangwerte(spur));
  function klangBehalten(feld, werte) {
    for (const t of spurenVon(projekt(), adr())) if (werte.has(t.id)) klangHand.merken(t.id, feld, klangwerte(t)[feld], werte.get(t.id));
    klangGeaendert();
  }

  // ── Ein Wert eines Zugs: Zug, Taste und Doppelklick gehen denselben Weg ──────────────────────
  function spurRegler(z, art, el) {
    const r = ALLE_REGLER[art], klang = art in KLANG_REGLER, breit = art === 'breite';
    let alt = null, wert = 0, uhr = 0, tafel = null;
    const zeigt = () => (klang ? klangAnzeige : anzeigeWert)(art, alt.map(([, x]) => x)), weiten = () => tafel ??= offeneWeiten(projekt(), adr(), katalog());
    const neu = w => breit ? breiteWerte(alt ?? lies(), w, weiten()) : (klang ? klangGriff : griffWerte)(art, alt ?? lies(), w);
    const lz = liveZug({element: el, sende, beiFehler: melde,
      live: w => breit ? breiteBefehle(projekt(), adr(), neu(w), weiten()) : (klang ? klangBefehle : griffBefehle)(projekt(), art, neu(w)),
      ende: w => { const werte = neu(w); alt = null; if (klang) klangBehalten(art, werte); else void tat(mitQuelle(breit ? breiteRumpf(projekt(), adr(), z.name, werte, weiten()) : spurRumpf(adr(), z.name, art, werte))); }});
    const lies = () => { const p = projekt(), nach = new Map(spurenVon(p, adr()).map(t => [t.id, t])); return z.spuren.filter(s => nach.has(s.id)).map(s => { const w = klang ? klangVon(nach.get(s.id)) : spurwerte(p, adr(), nach.get(s.id)); return [s.id, w[art], w.weite]; }); };
    const beginnt = () => { clearTimeout(uhr); if (!alt) { alt = lies(); tafel = null; } wert = zeigt(); return wert; };
    /** Pumpt die Spur mit diesem Wert? Die Länge allein braucht noch keinen Auslöser. */
    const pumpt = w => art === 'duckDb' ? w > 0 : z.werte.duckDb > 0;
    const setze = w => { wert = runde(r, w); if (art.startsWith('duck')) { if (pumpt(wert)) quelleHolen(); else quelleLassen(); } z.werte[art] = wert; zeichneWert(z, art); zeige(z, art); lz.wert(wert); };
    const endet = () => lz.ende(wert);
    const bricht = () => { clearTimeout(uhr); if (art.startsWith('duck')) quelleLassen(); if (alt) { const w = zeigt(); alt = null; z.werte[art] = w; zeichneWert(z, art); lz.abbrechen(w); } };
    /** Tasten und Rad: jeder Schritt klingt sofort, behalten wird eine Pause später als ein Schritt des Verlaufs. */
    const schrittweise = w => { const war = wert; if (!alt) beginnt(); else wert = war; setze(w(wert)); clearTimeout(uhr); uhr = setTimeout(endet, 450); };
    // Das Menü am Regler und die getippte Zahl.
    const jetzt = () => z.werte[art] ?? r.vorgabe, auf = w => { beginnt(); setze(w); endet(); }, text = w => spurText(art, w, z.filterArt);
    const sage = satz => melde(`${z.name}, ${r.name}: ${satz}`), nimm = (w, satz) => { auf(w); if (satz) sage(satz); };
    const hand = {parameter: r, wert: jetzt, vorgabe: () => r.vorgabe, text, zahl: () => text(jetzt()), lies: t => liesSpur(art, t, z.filterArt, jetzt()), sage,
      zurVorgabe: () => auf(r.vorgabe), tippe: t => { const x = hand.lies(t); if (x.ok) nimm(x.wert, x.satz); return x; }};
    meldeGriff(el, hand); if (art === 'pegelDb') meldeGriff(z.el.db, hand);
    /** Getippt wird dort, wo die Zahl steht: unter dem Fader. */
    const eingabe = () => {
      z.feld?.schliesse(); zeige(z, art);
      z.feld = oeffneZahlfeld(z.el.db, {klasse: 'mx-db mx-db-feld', name: `${z.name}: ${r.name} eingeben`, stand: z.el.db.textContent, lies: hand.lies, text, sage, nimm,
        zu: fokus => { z.feld = null; if (fokus && el.isConnected) el.focus({preventScroll: true}); else zeige(z); }});
    };
    return {beginnt, setze, endet, bricht, schrittweise, eingabe, vorgabe: () => auf(r.vorgabe), wert: () => wert,
      zerstoere: () => { clearTimeout(uhr); lz.zerstoere?.(); }};
  }

  /** Die Zahl unter dem Fader: der Wert, der gerade gilt, vom Regler unter der Hand (`z.zeigt`), sonst vom Pegel. */
  function zeigeZahl(z) {
    const a = z.zeigt ?? 'pegelDb', w = z.werte[a] ?? ALLE_REGLER[a].vorgabe;
    const text = a in KLANG_REGLER ? klangText(a, w, z.filterArt) : a === 'pegelDb' ? (w <= -60 ? '−∞' : wertText(SPUR_REGLER.pegelDb, w, formatiere).replace(/\s?dB$/, '')) : wertText(SPUR_REGLER[a], w, formatiere);
    if (z.el.db.textContent !== text) z.el.db.textContent = text;
    z.el.db.dataset.null = String(a === 'pegelDb' && w === 0);
  }
  /** Zeigt den Wert von `art`; der Name seiner Zeile links steht dann hell. */
  function zeige(z, art = null) {
    const band = BAENDER.includes(art);
    z.zeigt = art; z.el.db.dataset.hand = String(art !== null); zeigeZahl(z);
    // Der EQ ist eine Zeile mit drei Bändern: Ihr Name links nennt das Band unter der Hand.
    const eqName = zeilenNamen.get('eq'), wort = band ? KLANG_REGLER[art].name : 'EQ'; if (eqName.textContent !== wort) eqName.textContent = wort;
    for (const [k, s] of zeilenNamen) s.dataset.zeigt = String(k === (band ? 'eq' : art));
    const feld = ZEILEN.find(([k]) => k === art)?.[2];
    if (feld) felder.dataset.zeigt = feld; else delete felder.dataset.zeigt;
  }
  const anzeigen = (el, z, art) => {
    el.addEventListener('pointerenter', () => zeige(z, art)); el.addEventListener('focus', () => zeige(z, art));
    el.addEventListener('pointerleave', () => { if (!('zieht' in el.dataset)) zeige(z); }); el.addEventListener('blur', () => zeige(z));
  };

  // ── Züge ────────────────────────────────────────────────────────────────
  /** Die Farbe eines Zugs, dieselbe wie im Rack: die Familie seines Geräts, sonst die Stimmfarbe seines Platzes. */
  const farbeVon = z => `var(--${!z ? 'gedaempft' : notenFarbe(z.geraet ? geraetFarbeVon(z.geraet.art, katalog()) : STIMMFARBEN[z.spuren[0].nr % 8])})`;
  /** Der EQ als das, was er tut: die Klangkurve des Zugs, samt Filter. Drei Bänder nebeneinander, jedes genau dort, wo es
   * in der Kurve liegt; senkrecht ziehen stellt es, Doppelklick macht es neutral. */
  function eqZelle(z) {
    const el = baue('div', 'mx-eq'), svg = svgTeil('svg', 'mx-eq-bild'), flaeche = svgTeil('path', 'mx-eq-flaeche'), linie = svgTeil('path', 'mx-eq-linie');
    svg.setAttribute('viewBox', '0 0 100 100'); svg.setAttribute('preserveAspectRatio', 'none'); svg.setAttribute('aria-hidden', 'true'); svg.append(flaeche, linie); el.append(svg);
    for (const band of BAENDER) {
      const b = baue('i', 'mx-eq-band'), wort = KLANG_REGLER[band].name; b.dataset.band = band; b.tabIndex = 0; b.title = `${wort}: senkrecht ziehen, Doppelklick stellt neutral`;
      b.setAttribute('role', 'slider'); b.setAttribute('aria-orientation', 'vertical'); b.setAttribute('aria-label', `${z.name}: ${wort}`); b.setAttribute('aria-valuemin', '0'); b.setAttribute('aria-valuemax', '100');
      const r = spurRegler(z, band, b); z.regler.push(r);
      griff(b, {beginnt: r.beginnt, zieht: (w0, _dx, dy, e) => { const w = w0 - dy / 90; r.setze(!e.altKey && Math.abs(w - 0.5) < 0.025 ? 0.5 : w); },
        endet: r.endet, bricht: r.bricht, vorgabe: r.vorgabe, eingabe: r.eingabe, schritt: (sx, sy, f) => r.schrittweise(w => w + (sx + sy) * (f ? 0.01 : 0.05))});
      anzeigen(b, z, band); z.el[band] = b; el.append(b);
    }
    z.el.eq = {el, linie, flaeche}; return el;
  }
  /** Die Kurve neu zeichnen, wenn ein Band, der Filter oder seine Art sich geändert hat. */
  function zeichneKurve(z) {
    const w = Object.fromEntries(KLANG.map(k => [k, z.werte[k] ?? KLANG_REGLER[k].vorgabe])), stand = `${KLANG.map(k => w[k])} ${z.filterArt}`;
    if (stand === z.kurveStand) return;
    z.kurveStand = stand;
    const punkte = klangKurve(w, z.filterArt), weg = 'M' + punkte.map(([x, y]) => `${x} ${y}`).join('L');
    z.el.eq.linie.setAttribute('d', weg); z.el.eq.flaeche.setAttribute('d', `${weg}L100 50L0 50Z`);
    z.el.eq.el.dataset.an = String(KLANG.some(k => w[k] !== KLANG_REGLER[k].vorgabe));
    // Der Punkt am Band sitzt auf der Kurve, in der Mitte seines Bereichs.
    BAENDER.forEach((band, i) => z.el[band].style.setProperty('--hoehe', `${punkte[[4, 12, 20][i]][1]}%`));
  }
  /** Eine Zelle der Tabelle. Sends und Pumpen füllen von links, Pan geht von der Mitte weg, die Breite von der Mitte auf. */
  function zelle(z, art, wort) {
    const el = baue('div', 'mx-zelle'); el.dataset.art = art; el.tabIndex = 0; el.append(baue('i', ''));
    const spur = ALLE_REGLER[art], anteilig = art !== 'pan' && art !== 'duckDb', zweiseitig = art === 'pan' || art === 'filter';
    el.setAttribute('role', 'slider'); el.setAttribute('aria-label', `${z.name}: ${wort}`);
    el.setAttribute('aria-valuemin', String(spur.min * (anteilig || zweiseitig ? 100 : 1))); el.setAttribute('aria-valuemax', String(spur.max * (art === 'duckDb' ? 1 : 100)));
    const r = spurRegler(z, art, el); z.regler.push(r);
    const weite = {pan: 1 / 60, filter: 1 / 60, breite: 1 / 60, duckDb: 1 / 5}[art] ?? 1 / 90, fein = art === 'duckDb' ? [0.1, 1] : [0.01, 0.05];
    /** Pumpen: ein Klick schaltet zwischen aus und der letzten Tiefe; ohne Auslöser gilt der Vorschlag im Kopf, die Kick. */
    const schalte = () => {
      const an = z.werte.duckDb > 0, werte = griffWerte('duckDb', z.spuren.map(s => [s.id, 0]), an ? 0 : z.letzteTiefe || PUMPEN_AN_DB);
      if (an) z.letzteTiefe = z.werte.duckDb;
      if (!an) quelleHolen();
      const rumpf = mitQuelle(spurRumpf(adr(), z.name, 'duckDb', werte));
      for (const b of griffBefehle(projekt(), 'duckDb', werte)) sende(b);
      z.werte.duckDb = an ? 0 : z.letzteTiefe || PUMPEN_AN_DB; zeichneWert(z, 'duckDb'); zeige(z, 'duckDb'); void tat(rumpf);
    };
    if (art === 'duckLaenge') laengenHand(el, r); else
    // Der Filter rastet in der Mitte ein: Dort ist er aus.
    griff(el, {beginnt: r.beginnt, zieht: (w0, dx, dy, e) => { const w = w0 + (dx - dy) * weite; r.setze(art === 'filter' && !e.altKey && Math.abs(w) < 0.05 ? 0 : w); }, endet: r.endet, bricht: r.bricht, vorgabe: art === 'duckDb' ? null : r.vorgabe,
      klick: art === 'duckDb' ? schalte : null, eingabe: r.eingabe, schritt: (sx, sy, f) => r.schrittweise(w => w + (sx + sy) * fein[f ? 0 : 1])});
    anzeigen(el, z, art);
    el.title = {duckDb: 'Pumpen: Klick an oder aus, ziehen stellt die Tiefe', duckLaenge: 'Wie lange das Pumpen diese Spur hält: links kürzer, rechts länger, Doppelklick stellt 1', filter: 'Filter: nach links Tiefpass, nach rechts Hochpass, Doppelklick schaltet ihn aus', pan: 'Pan: ziehen, Doppelklick stellt die Mitte', breite: 'Breite: ziehen, Doppelklick stellt 100 %'}[art] ?? `${wort}: ziehen, Doppelklick schließt`;
    z.el[art] = el; return el;
  }
  /** Die Effektfolge des Zugs als kleine Zeichen. Ein Klick öffnet sie; hat das Gerät mehrere Spuren, klappt er sie auf,
   * denn die Folge gehört der einzelnen Spur. */
  function fxZelle(z, art, aufklappen) {
    const el = baue('button', 'mx-fx'); el.type = 'button';
    el.addEventListener('click', () => { if (aufklappen) aufklappen(); else { waehleHier(z.spuren[0].nr); effekte(z.spuren[0].nr, el); } });
    z.el.fx = el; z.fxPlatz = FX_PLATZ[art === 'rolle' ? 'rolle' : 'zug']; z.fxStand = null; return el;
  }
  function zeichneFx(z, spuren) {
    const nach = new Map();
    for (const s of spuren) for (const e of s?.channel?.effects ?? []) {
      const an = e.enabled !== false && e.bypassed !== true && Number(e.mix) > 0; nach.set(e.kind, (nach.get(e.kind) ?? false) || an);
    }
    const stand = JSON.stringify([...nach]); if (stand === z.fxStand) return;
    z.fxStand = stand;
    const arten = [...nach], zuviel = arten.length > z.fxPlatz, zeigen = zuviel ? arten.slice(0, z.fxPlatz - 1) : arten;
    z.el.fx.replaceChildren(...zeigen.map(([art, an]) => { const b = symbol(FX_BILD[art] ?? 'fx', 11); b.dataset.an = String(an); return b; }));
    if (zuviel) z.el.fx.append(baue('span', '', `+${arten.length - zeigen.length}`));
    if (!arten.length) z.el.fx.append(symbol('plus', 10));
    z.el.fx.dataset.leer = String(!arten.length);
    const satz = arten.length ? arten.map(([a, an]) => effektName(a) + (an ? '' : ' (aus)')).join(', ') : 'Effekt einsetzen';
    z.el.fx.title = satz; z.el.fx.setAttribute('aria-label', `${z.name}: ${satz}`);
  }
  function faderBahn(z) {
    const bahn = baue('div', 'mx-bahn'), platz = baue('i', 'mx-pegel'), el = baue('div', 'mx-fader'), kappe = baue('i', 'mx-kappe');
    el.tabIndex = 0; el.append(kappe);
    el.setAttribute('role', 'slider'); el.setAttribute('aria-orientation', 'vertical'); el.setAttribute('aria-valuemin', '-60'); el.setAttribute('aria-valuemax', '6');
    el.setAttribute('aria-label', `${z.name}: Pegel`);
    const r = spurRegler(z, 'pegelDb', el), lage = handlage(kappe); z.regler.push(r);
    // Unter der Hand bewegt sich nur die Kappe, das Stylesheet erfährt ihre Stelle beim Loslassen (`handlage`).
    const lass = () => { z.zieht = false; stelleFader(z); lage.lass(); };
    griff(el, {beginnt: () => ({a: faderAnteil(r.beginnt()), hoch: Math.max(80, el.clientHeight - 16), weg: `translateY(${kappe.offsetHeight}px)`}),
      zieht: (s, _dx, dy, e) => { const db = faderDb(s.a - dy / s.hoch); z.zieht = true; r.setze(!e.altKey && Math.abs(db) < 0.35 ? 0 : db); lage.setze(1 - faderAnteil(z.werte.pegelDb), 'translateY(0px)', s.weg); },
      endet: () => { lass(); r.endet(); }, bricht: () => { lass(); r.bricht(); }, vorgabe: r.vorgabe, eingabe: r.eingabe, schritt: (sx, sy, fein) => r.schrittweise(w => w + (sx + sy) * (fein ? 0.1 : 1))});
    anzeigen(el, z, 'pegelDb');
    z.el.db.addEventListener('click', r.eingabe);
    bahn.append(platz, el); z.el.pegelDb = el; z.pegel = wand.dazu(platz); return bahn;
  }
  function schalter(z, art, buchstabe, label) {
    const k = baue('button', `mx-${art}`, buchstabe); k.type = 'button'; k.setAttribute('aria-label', `${z.name}: ${label}`); k.title = `${label}, quer ziehen nimmt die nächsten mit`;
    k.addEventListener('click', e => {
      const p = projekt(), an = !z.werte[art], rumpf = spurRumpf(adr(), z.name, art, new Map(z.spuren.map(s => [s.id, an])));
      // Strg + Solo: nur dieser Zug.
      if (art === 'solo' && an && e.ctrlKey) for (const t of spurenVon(p, adr())) if (t.channel?.solo && !rumpf.spuren[t.id]) rumpf.spuren[t.id] = {solo: false};
      const neu = mixAnwenden(p, rumpf); if (!neu) return;
      for (const b of torBefehle(p, tore(p, adr()), tore(neu, adr()))) sende(b);
      void tat(rumpf);
    });
    z.el[art] = k; return k;
  }
  // ── Quer über M und S ziehen
  /**
   * Auf M oder S drücken und über die Züge ziehen. Zu hören ist es sofort, geschrieben wird beim Loslassen als eine Tat, nur
   * Escape verwirft. Solange der Zeiger den ersten Zug nicht verlässt, bleibt es der gewohnte Klick.
   */
  let wisch = null, klickSchlucken = false;
  function zeigeTor(z, auf) { const zu = String(z.spuren.every(s => auf.get(s.id) === false)); if (z.el.huelle.dataset.zu !== zu) z.el.huelle.dataset.zu = zu; }
  function zeigeTore(auf) { for (const z of zuege) zeigeTor(z, auf); }
  function wischBis(nr) {
    const w = wisch; if (nr === w.nr) return;
    w.nr = nr; w.gewischt = true;
    const {von, bis, ids, name} = wischWahl(zuege, w.start, nr); w.rumpf = spurRumpf(adr(), name, w.art, new Map(ids.map(id => [id, w.an])));
    const auf = tore(mixAnwenden(w.projekt, w.rumpf) ?? w.projekt, adr()); for (const b of torBefehle(w.projekt, w.auf, auf)) sende(b);
    w.auf = auf; zeigeTore(auf); zuege.forEach((z, i) => gedrueckt(z.el[w.art], i >= von && i <= bis ? w.an : z.werte[w.art]));
  }
  function wischEnde(gilt) {
    const w = wisch; if (!w) return;
    wisch = null; w.hoerer.abort(); if (!w.gewischt) return;
    // Der Klick, den der Browser gleich noch schickt, schaltete den ersten Zug zurück.
    klickSchlucken = true; setTimeout(() => { klickSchlucken = false; }, 0);
    if (gilt) { void tat(w.rumpf); return; }
    for (const b of torBefehle(w.projekt, w.auf, tore(w.projekt, adr()))) sende(b);
    stelle(true);
  }
  reihe.addEventListener('click', e => { if (klickSchlucken) { e.preventDefault(); e.stopPropagation(); } }, true);
  reihe.addEventListener('pointerdown', e => {
    if (e.button !== 0 || e.ctrlKey || e.altKey || wisch) return;
    const k = e.target.closest('.mx-tasten button'), start = k ? zuege.findIndex(z => z.el.stumm === k || z.el.solo === k) : -1, p = projekt(); if (start < 0 || !p) return;
    const art = zuege[start].el.solo === k ? 'solo' : 'stumm', hoerer = new AbortController(), am = {signal: hoerer.signal, capture: true}, meiner = x => x.pointerId === e.pointerId;
    wisch = {art, an: !zuege[start].werte[art], start, nr: start, projekt: p, auf: tore(p, adr()), rumpf: null, gewischt: false, hoerer};
    // Gemessen wird einmal, bei der ersten Bewegung; danach zählt nur noch, wie weit die Reihe gerollt ist.
    let rand = null, rollte = 0, lagen = [];
    const nrAn = x => {
      if (!rand) { rand = pult.getBoundingClientRect(); rollte = pult.scrollLeft; lagen = zuege.map(z => z.el.huelle.getBoundingClientRect()).map(r => [r.left, r.right]); }
      const hier = Math.max(rand.left + 1, Math.min(rand.right - 1, x)) + pult.scrollLeft - rollte; let nr = 0, weit = Infinity;
      for (const [i, [l, r]] of lagen.entries()) { const d = Math.max(l - hier, hier - r, 0); if (d < weit) { weit = d; nr = i; } }
      return nr;
    };
    document.addEventListener('pointermove', x => { if (!meiner(x)) return; if (x.buttons === 0) wischEnde(true); else wischBis(nrAn(x.clientX)); }, am);
    for (const ende of ['pointerup', 'pointercancel']) document.addEventListener(ende, x => { if (meiner(x)) wischEnde(true); }, am);
    document.addEventListener('keydown', x => { if (x.key === 'Escape' && wisch?.gewischt) { x.preventDefault(); x.stopPropagation(); wischEnde(false); } }, am);
    for (const fort of ['blur', 'pagehide']) window.addEventListener(fort, () => wischEnde(true), {signal: hoerer.signal});
  });
  function baueZug(quelle, art, farbe) {
    const el = baue('section', `mx-zug mx-${art}`); el.dataset.zug = quelle.id; el.style.setProperty('--zug-farbe', farbe); el.setAttribute('aria-label', quelle.name);
    const front = quelle.geraet ? geraetKatalogFront(quelle.geraet, katalog()) : null, bild = quelle.geraet ? geraetBild(front, quelle.geraet.art) : spurSymbol(spurenVon(projekt(), adr())[quelle.spuren[0].nr]);
    const db = baue('output', 'mx-db'); db.title = 'Pegel tippen';
    const z = {name: quelle.name, spuren: quelle.spuren, el: {huelle: el, db}, werte: {}, regler: [], letzteTiefe: 0};
    // Der Kopf: das Zeichen öffnet das Gerät, der Name wählt die Spur, die Zahl klappt die Spuren auf.
    const kopf = baue('header', 'mx-kopf'), name = baue('button', 'mx-name', quelle.name); name.type = 'button'; name.title = `${quelle.name} wählen, Doppelklick öffnet`;
    if (langesWort(quelle.name) >= (art === 'rolle' ? 8 : 10)) name.dataset.lang = '';
    // Zwei kurze Wörter stehen immer ganz da: Der Name braucht keinen Ausschnitt (`seq-mixer.css`).
    if (worte(quelle.name).length < 3 && langesWort(quelle.name) < 10) name.dataset.passt = '';
    const oeffne = () => { if (quelle.geraet) fenster(quelle.geraet, name); };
    name.addEventListener('click', () => waehleHier(quelle.spuren[0].nr)); name.addEventListener('dblclick', oeffne);
    if (art !== 'rolle') {
      const zeichen = tastknopf('mx-zeichen', bild, quelle.geraet ? `${quelle.name} öffnen` : quelle.name, 16); zeichen.disabled = !quelle.geraet;
      zeichen.addEventListener('click', () => { waehleHier(quelle.spuren[0].nr); oeffne(); }); kopf.append(zeichen);
      if (quelle.spuren.length > 1) {
        const auf = baue('button', 'mx-klapp'); auf.type = 'button'; auf.append(baue('span', '', String(quelle.spuren.length)), symbol(offen.has(quelle.id) ? 'links' : 'rechts', 10));
        auf.setAttribute('aria-expanded', String(offen.has(quelle.id))); auf.title = `${quelle.spuren.length} Spuren ${offen.has(quelle.id) ? 'schließen' : 'zeigen'}`; auf.setAttribute('aria-label', `${quelle.name}: ${auf.title}`);
        auf.addEventListener('click', () => { if (offen.has(quelle.id)) offen.delete(quelle.id); else offen.add(quelle.id); offenMerken(); bauStand = ''; stelle(true); });
        kopf.append(auf);
      }
    }
    kopf.append(name);
    const tabelle = baue('div', 'mx-tabelle'); tabelle.append(eqZelle(z), zelle(z, 'filter', 'Filter')); for (const [a, wort] of ZEILEN) tabelle.append(zelle(z, a, wort));
    if (effekte) tabelle.append(fxZelle(z, art, quelle.spuren.length > 1 ? () => { offen.add(quelle.id); offenMerken(); bauStand = ''; stelle(true); } : null));
    const tasten = baue('div', 'mx-tasten');
    tasten.append(schalter(z, 'stumm', 'M', 'Stumm'), schalter(z, 'solo', 'S', 'Solo'));
    el.append(kopf, tabelle, faderBahn(z), db, tasten);
    zuege.push(z); return el;
  }
  /** Baut die Züge. Jeder steht sofort mit seinen Werten da, und nach jedem darf eine Pause sein. */
  function* baueZuege(p, werte) {
    wischEnde(true); rollNach ??= roll;
    for (const z of zuege) for (const r of z.regler) r.zerstoere();
    zuege = []; wand.leere(); reihe.replaceChildren(pegelflaeche);
    const steht = (...a) => { const el = baueZug(...a), z = zuege.at(-1); stelleZug(z, werte); wahlVon(z); return el; };
    for (const quelle of zuegeVon(p, adr())) {
      const farbe = farbeVon(quelle), mehr = quelle.spuren.length > 1;
      const zug = steht(quelle, quelle.art, farbe);
      if (!mehr || !offen.has(quelle.id)) { reihe.append(zug); yield; continue; }
      const gruppe = baue('div', 'mx-gruppe'); gruppe.style.setProperty('--zug-farbe', farbe); gruppe.append(zug); reihe.append(gruppe); yield;
      for (const s of quelle.spuren) { gruppe.append(steht({id: s.id, name: s.name, geraet: quelle.geraet, spuren: [s]}, 'rolle', farbe)); yield; }
    }
    nachDemSetzen();
  }
  /** Die gewählte Spur des Studios: ihr Zug und der ihres Geräts stehen heller. */
  function wahlVon(z) { const an = String(z.spuren.some(s => s.nr === gewaehlt)); if (z.el.huelle.dataset.gewaehlt !== an) z.el.huelle.dataset.gewaehlt = an; }
  function zeigeWahl() { zuege.forEach(wahlVon); }
  function stelleFader(z) { z.el.pegelDb.style.setProperty('--anteil', String(faderAnteil(z.werte.pegelDb))); }
  function zeichneWert(z, art) {
    const w = z.werte[art], el = z.el[art];
    if (art === 'stumm' || art === 'solo') { gedrueckt(el, w); return; }
    if (art in KLANG_REGLER) {
      el.setAttribute('aria-valuetext', `${klangText(art, w, z.filterArt)}${art === 'filter' ? '' : ' dB'}`); el.setAttribute('aria-valuenow', String(Math.round(w * 100)));
      if (art === 'filter') { el.style.setProperty('--anteil', String(w)); el.dataset.an = String(w !== 0); }
      zeichneKurve(z); return;
    }
    const text = wertText(SPUR_REGLER[art], w, formatiere);
    el.setAttribute('aria-valuetext', text); el.setAttribute('aria-valuenow', String(art === 'pegelDb' || art === 'duckDb' ? w : Math.round(w * 100)));
    if (art === 'pegelDb') { if (!z.zieht) stelleFader(z); }
    else el.style.setProperty('--anteil', String(art === 'duckDb' ? Math.min(1, w / 24) : art === 'breite' ? w / 2 : art === 'duckLaenge' ? Math.log2(w) / 2 : w));
    if (art === 'duckDb') z.el.duckLaenge.dataset.aus = String(!(w > 0));
    const an = String(w !== SPUR_REGLER[art].vorgabe); if (el.dataset.an !== an) el.dataset.an = an;
  }

  // ── Rückwege, Pumpen, Weichen, Summe ──────────────────────────────────────────────────
  const knoepfe = new Map(), umschalter = [], bilder = {}, teile = {};
  /** Wie laut Raum, Echo und Glanz im Stück sind, über einen Takt gemessen. */
  const RUECKWEGE = Object.freeze(['raum', 'delay', 'glanz']), wege = [], wegZeit = wegzeit(); let wegOben = null;
  function maleWege(dt, tick) {
    let kopf = null, spitze = 0;
    if (tick !== null) { const [von, bis] = wegZeit.nimm(tick, dt, ort.bpm); for (const w of wege) w.s.schreibe(von, bis, pegel.summe, pegel[w.id]); kopf = bis; }
    for (const w of wege) spitze = Math.max(spitze, w.s.spitze());
    wegOben = wegSkala(wegOben, spitze); for (const w of wege) w.bild.zeichne(kopf, wegOben);
  }
  /** Ein Knopf an einer Tafelkennung; 0…1 steht als Prozent auf ihm. */
  function knopf(ziel, kennung, wort) {
    const r = REGLER[kennung], f = r.alsProzent ? 100 : 1;
    const par = r.alsProzent ? {...r, einheit: '%', min: r.min * 100, max: r.max * 100, vorgabe: r.vorgabe * 100, mitte: null, fein: 1} : r;
    const kasten = baue('div', 'mx-knopf'), h = baue('div', 'dreh'), feld = baue('input', ''), zeiger = baue('span', 'zeiger');
    feld.type = 'range'; feld.setAttribute('aria-label', `${wort}: ${r.name}`); zeiger.setAttribute('aria-hidden', 'true'); h.append(zeiger, feld);
    kasten.dataset.regler = kennung; kasten.append(h, baue('span', 'mx-knopf-name', r.name)); ziel.append(kasten);
    if (langesWort(r.name) >= 8) kasten.dataset.lang = '';
    if (kennung === 'hp.hz') kasten.title = 'Hochpass vor Raum, Echo und Glanz';
    const satz = {duckReturnDb: 'So tief pumpen Raum, Echo und Glanz mit',
      'duck.velocity': 'Bei 100 % zieht ein leiser Schlag auch nur leise, bei 0 % zieht jeder Schlag ganz'}[kennung]; if (satz) kasten.title = satz;
    const pumpt = kennung.startsWith('duck');
    const lz = liveZug({element: feld, sende, beiFehler: melde, live: w => reglerBefehl(adr(), kennung, w / f),
      ende: w => void tat(mitQuelle(mitFuehrung(mixRumpf(adr(), {name: null, regler: {[kennung]: runde({...r, stufen: r.stufen}, w / f)}}))))});
    const g = ruesteDrehregler(feld, {parameter: par, wert: reglerWert(projekt(), adr(), kennung) * f, vorgabe: par.vorgabe,
      beiZug: w => { if (pumpt) quelleHolen(); fuehrungHolen([kennung], [w / f]); lz.wert(w); bilderWach(); }, beiEnde: w => lz.ende(w), beiAbbruch: w => { quelleLassen(); fuehrungLassen(); lz.abbrechen(w); }});
    knoepfe.set(kennung, {feld, stelle: () => { if (!istGehalten(feld)) g.setze(reglerWert(projekt(), adr(), kennung) * f, {vonAussen: true}); }, live: () => g.wert() / f, setze: w => g.setze(w * f, {vonAussen: true})});
  }
  function wegTaste(ziel, kennung, bild, label, an = 1, aus = 0) {
    const k = tastknopf('mx-taste', bild, label);
    k.addEventListener('click', () => {
      const w = Math.abs(reglerWert(projekt(), adr(), kennung) - an) < 1e-6 ? aus : an;
      sende(reglerBefehl(adr(), kennung, w)); void tat(mixRumpf(adr(), {regler: {[kennung]: w}}));
    });
    umschalter.push(() => gedrueckt(k, Math.abs(reglerWert(projekt(), adr(), kennung) - an) < 1e-6)); ziel.append(k); return k;
  }
  /** Das Bild ist selbst ein Regler: waagerecht der erste, senkrecht der zweite Wert — zusammen eine Tat. `tief`: Die Kurve
   * hängt von oben, nach unten ziehen vertieft sie. */
  function bildGriff(canvas, kennungen, tief = false) {
    const [kx, ky] = kennungen, rx = REGLER[kx], ry = REGLER[ky];
    canvas.title = `Ziehen: ${rx.name} waagerecht, ${ry.name} senkrecht`;
    const kurve = (r, w, d) => { if (r.stufen) { const s = r.stufen.map(x => x.wert); let i = 0; s.forEach((x, n) => { if (Math.abs(x - w) < Math.abs(s[i] - w)) i = n; }); return s[Math.max(0, Math.min(s.length - 1, i + Math.round(d * 12)))]; }
      return runde(r, r.kurve === 'log' ? w * (r.max / r.min) ** d : w + (r.max - r.min) * d); };
    const lz = liveZug({element: canvas, sende, beiFehler: melde, live: w => [reglerBefehl(adr(), kx, w[0]), reglerBefehl(adr(), ky, w[1])],
      ende: w => void tat(mitQuelle(mitFuehrung(mixRumpf(adr(), {regler: {[kx]: w[0], [ky]: w[1]}}))))});
    const hand = canvas.nextElementSibling;
    const setze = w => { knoepfe.get(kx)?.setze(w[0]); knoepfe.get(ky)?.setze(w[1]); hand.textContent = `${wertText(rx, w[0], formatiere)} · ${wertText(ry, w[1], formatiere)}`; bilderWach(); };
    const aus = () => { hand.textContent = ''; }, hier = kx === 'duck.releaseMs' ? w => pumpHand(canvas, hand, w) : w => w;
    griff(canvas, hier({beginnt: () => { const a = [reglerWert(projekt(), adr(), kx), reglerWert(projekt(), adr(), ky)]; return {a, w: a}; },
      zieht: (s, dx, dy) => { s.w = [kurve(rx, s.a[0], dx / Math.max(120, canvas.clientWidth)), kurve(ry, s.a[1], (tief ? dy : -dy) / Math.max(80, canvas.clientHeight))]; setze(s.w); if (kx.startsWith('duck')) quelleHolen(); fuehrungHolen(kennungen, s.w); lz.wert(s.w); },
      endet: s => { aus(); lz.ende(s.w); }, bricht: s => { quelleLassen(); fuehrungLassen(); if (s) { setze(s.a); lz.abbrechen(s.a); } aus(); }}));
  }
  /** Welche Spur im Bild des Pumpens kräftig steht; die Hand am Bild zieht sie (`seq-mixer-pumpgriff.js`). */
  let pumpVorn = null;
  function pumpHand(canvas, hand, sonst) {
    const bild = bilder.pumpen; bilder.pumpen = {...bild, zeichne: (dt, d) => bild.zeichne(dt, pumpStand(d))};
    return pumpGriff({canvas, hand, sonst, mass: bild.mass, vorn: () => pumpVorn, projekt, adresse: adr, sende, melde, tat,
      // Welche Spur es ist, sagt ihr Zug: Dort steht die Tiefe unter dem Fader.
      stelleZug: (z, werte) => { if (!werte) { zeige(z); return; } Object.assign(z.werte, werte); for (const art of Object.keys(werte)) zeichneWert(z, art); zeige(z, 'duckDb'); bilderWach(); }});
  }
  function quelleSenden(id) {
    const b = id ? griffBefehle(projekt(), 'duckDb', new Map([[id, 0]]))[0] : null;
    sende(b ? {...b, regler: 'duck.source', wert: 1} : {type: 'seqMixRegler', id: neueId(), regler: 'duck.source', wert: 0, seqDeck: adr() === 'global' ? null : adr()});
  }
  /** Die Pumplänge am Zug läuft in Oktaven: nach links halb so lang, nach rechts doppelt, und sie rastet bei 1 ein. */
  function laengenHand(el, r) {
    const malZwei = o => Math.abs(o) < 0.06 ? 1 : 2 ** o;
    griff(el, {beginnt: r.beginnt, zieht: (w0, dx, dy) => r.setze(malZwei(Math.log2(w0) + (dx - dy) / 30)), endet: r.endet, bricht: r.bricht, vorgabe: r.vorgabe, eingabe: r.eingabe,
      schritt: (sx, sy, f) => r.schrittweise(w => malZwei(Math.log2(w) + (sx + sy) * (f ? 0.07 : 0.25)))});
  }
  /** Pumpt ein Stück zum ersten Mal, folgt es dem Anschlag; live und in derselben Tat. Was die Hand gerade selbst stellt, gilt. */
  function mitAnschlag(rumpf) {
    const neu = anschlagNeu(mixVon(projekt(), adr())); if (!neu) return rumpf;
    for (const [k, w] of Object.entries(neu)) if (!(k in (rumpf.regler ?? {}))) sende(reglerBefehl(adr(), k, w));
    rumpf.regler = {...neu, ...rumpf.regler}; return rumpf;
  }
  /**
   * Ohne Auslöser steht im Kopf des Pumpens die Kick als Vorschlag. Der erste Griff am Pumpen nimmt sie: zu hören ist sie
   * sofort, geschrieben wird sie in derselben Tat; wer abbricht, hat nichts gesetzt.
   */
  let quelleNeu = null;
  const kickVorschlag = p => mixVon(p, adr()).duckQuelle ? null : kickFinden(p, adr());
  function quelleHolen() { if (!quelleNeu && (quelleNeu = kickVorschlag(projekt()))) quelleSenden(quelleNeu); }
  function quelleLassen() { if (quelleNeu) quelleSenden(null); quelleNeu = null; }
  function mitQuelle(rumpf) { if (quelleNeu) { rumpf.duckQuelle = quelleNeu; mitAnschlag(rumpf); } quelleNeu = null; return rumpf; }
  /** Eine Zeile im Menü: Farbstrich des Geräts, Name, Haken am Rand, wenn sie gilt. */
  function menuezeile(k, wort, gilt, farbe = null) {
    k.classList.add('seq-geraete-eintrag'); if (farbe) { const i = baue('i', 'mx-menuepunkt'); i.style.setProperty('--zug-farbe', farbe); k.append(i); }
    k.append(baue('span', '', wort)); if (gilt) k.append(symbol('haken', 13));
  }
  function quellenMenue(ausloeser) {
    const p = projekt(), jetzt = mixVon(p, adr()).duckQuelle, setze = id => { quelleSenden(id); const rumpf = mixRumpf(adr(), {duckQuelle: id}); void tat(id ? mitAnschlag(rumpf) : rumpf); };
    // Schlagzeug nach Geräten, danach die einzelnen Spuren; nach höchstens achtzehn Zeilen beginnt die nächste Spalte.
    const eintraege = []; let spalte = 0, zeilen = 0;
    const rein = (gruppe, liste) => {
      if (zeilen && zeilen + Math.min(4, liste.length) + 1 > 18) { spalte++; zeilen = 0; }
      liste.forEach((e, i) => { if (zeilen >= 18) { spalte++; zeilen = 0; } zeilen += i && zeilen ? 1 : 2; eintraege.push({gruppe, spalte, ...e}); });
    };
    const zeile = (s, z, wort) => ({tat: () => setze(s.id), baue: k => menuezeile(k, wort, s.id === jetzt, farbeVon(z))});
    const alle = zuegeVon(p, adr());
    for (const z of alle.filter(x => x.spuren.length > 1)) {
      const spuren = z.spuren.filter(s => /kick|bass|snare|clap|tom|grollen/i.test(s.name) || s.id === jetzt);
      if (spuren.length) rein(z.name, spuren.map(s => zeile(s, z, s.name)));
    }
    const einzeln = alle.filter(x => x.spuren.length === 1);
    if (einzeln.length) rein('Spuren', einzeln.map(z => zeile(z.spuren[0], z, z.name)));
    rein('Aus', [{tat: () => setze(null), baue: k => menuezeile(k, 'Kein Auslöser', jetzt == null)}]);
    zeigeMenue(ausloeser, eintraege, {name: 'Auslöser des Pumpens'});
  }
  // ── Weichen: wer führt
  const fuehrende = p => { const m = mixVon(p, adr()).spuren ?? {}; return zuegeVon(p, adr()).filter(z => z.spuren.some(s => m[s.id]?.fuehrt === true)); };
  const istStimme = z => (z.geraet && geraetFarbeVon(z.geraet.art, katalog()) === 'familie-stimme') || /stimme|gesang|vocal|vox|chor/i.test(z.name);
  /** Wer eine Tiefe aufdreht, bevor eine Spur führt, bekommt die erste Stimme des Stücks dazu — live mit dem ersten Zug und in
   * derselben Tat. Gibt es keine, bittet der Kopf des Feldes darum. */
  let fuehrtNeu = null;
  const fuehrungSenden = (ids, an) => { for (const b of griffBefehle(projekt(), 'fuehrt', new Map(ids.map(id => [id, an ? 1 : 0])))) sende(b); };
  function fuehrungHolen(kennungen, werte) {
    if (fuehrtNeu || !kennungen.some((k, i) => WEICH_TIEFEN.includes(k) && werte[i] > 0)) return;
    const p = projekt(); if (!p || fuehrende(p).length) return;
    const z = zuegeVon(p, adr()).find(istStimme); if (!z) return;
    fuehrtNeu = z.spuren.map(s => s.id); fuehrungSenden(fuehrtNeu, true);
  }
  function fuehrungLassen() { if (fuehrtNeu) fuehrungSenden(fuehrtNeu, false); fuehrtNeu = null; }
  function mitFuehrung(rumpf) { if (fuehrtNeu) rumpf.spuren = Object.fromEntries(fuehrtNeu.map(id => [id, {fuehrt: true}])); fuehrtNeu = null; return rumpf; }
  /** Ein Rezept, sofort zu hören und ein Schritt: Führt noch niemand, führt danach die erste Stimme des Stücks. */
  function weichRezept(name, werte) {
    fuehrungHolen(Object.keys(werte), Object.values(werte)); for (const [k, w] of Object.entries(werte)) sende(reglerBefehl(adr(), k, w));
    void tat(mitFuehrung(mixRumpf(adr(), {name: `Weichen ${name}`, regler: {...werte}})));
  }
  /** Solange hier nichts eingestellt ist, zeigt das Glas gestrichelt, was das Feld täte, und bietet es für die erste Stimme an. */
  function weichVorschlag(schirm) {
    const [{name, werte}] = WEICH_REZEPTE, k = baue('button', 'mx-weichrat'), wem = baue('b', ''); k.type = 'button'; k.hidden = true; k.append('Platz für ', wem); schirm.append(k);
    k.addEventListener('click', () => weichRezept(name, werte));
    umschalter.push(() => {
      const p = projekt(), leer = !fuehrende(p).length && !WEICH_TIEFEN.some(r => reglerWert(p, adr(), r) > 0), z = leer ? zuegeVon(p, adr()).find(istStimme) : null;
      teile.weichLeer = leer; k.hidden = !z; if (!z || wem.textContent === z.name) return;
      wem.textContent = z.name; k.title = `Raum, Echo und Glanz weichen, solange ${z.name} klingt, und kommen in den Pausen wieder`;
    });
  }
  function weichenMenue(ausloeser) {
    const p = projekt(), alle = zuegeVon(p, adr()), fuehrt = new Set(fuehrende(p).map(z => z.id)), eintraege = [];
    // Die Stimmen stehen zuerst: Ihretwegen gibt es das Feld.
    const stimmen = alle.filter(istStimme), rest = alle.filter(z => !istStimme(z));
    for (const z of [...stimmen, ...rest]) eintraege.push({gruppe: istStimme(z) || !stimmen.length ? 'Platz für' : 'Andere Spuren', spalte: 0, baue: k => menuezeile(k, z.name, fuehrt.has(z.id), farbeVon(z)),
      tat: () => { const an = !fuehrt.has(z.id), ids = z.spuren.map(s => s.id); fuehrungSenden(ids, an); void tat(spurRumpf(adr(), z.name, 'fuehrt', new Map(ids.map(id => [id, an])))); }});
    const gleich = werte => Object.entries(werte).every(([k, w]) => Math.abs(reglerWert(p, adr(), k) - w) < 1e-6), aus = Object.fromEntries(WEICH_TIEFEN.map(k => [k, 0]));
    for (const {name, werte} of [...WEICH_REZEPTE, {name: 'Aus', werte: aus}]) eintraege.push({gruppe: 'Rezept', spalte: 1, baue: k => menuezeile(k, name, gleich(werte)),
      tat: () => weichRezept(name, werte)});
    zeigeMenue(ausloeser, eintraege, {name: 'Weichen: wem Raum, Echo und Glanz Platz machen'});
  }
  /** Die Taste im Kopf eines Feldes: welche Spur hier gilt, ein Klick wählt sie. Ohne Spur steht das Spurzeichen vor der Bitte. */
  function spurTaste(ziel, oeffne) {
    const q = baue('button', 'mx-quelle'), wort = baue('span', ''); q.type = 'button'; q.setAttribute('aria-haspopup', 'menu');
    q.append(baue('i', 'mx-menuepunkt'), symbol('spuren', 11), wort, symbol('ab', 9)); q.addEventListener('click', () => oeffne(q)); ziel.append(q);
    return {el: q, zeige(name, farbe, bitte, satz) {
      if (wort.textContent !== (name ?? bitte)) wort.textContent = name ?? bitte; q.dataset.leer = String(!name); q.style.setProperty('--zug-farbe', farbe); q.title = satz; q.setAttribute('aria-label', satz);
    }};
  }
  /**
   * Kick gegen Bass, groß über der Pumpkurve. Gehört wird nur, solange das Stück läuft und der Mixer zu sehen ist; danach bleibt
   * die letzte Messung dieses Musters matt stehen. Eine Welle oder ihr Name führt zum Zug ihrer Spur.
   */
  function nahtFeld(schirm) {
    const el = baue('div', 'mx-naht'), glas = baue('div', 'mx-nahtglas'), canvas = baue('canvas', 'mx-nahtbild'), zahl = baue('b', ''), rat = baue('button', 'mx-nahtrat'), bild = nahtBild(canvas);
    el.hidden = true; rat.type = 'button'; el.setAttribute('role', 'group'); el.setAttribute('aria-label', 'Kick gegen Bass'); glas.append(canvas); el.append(zahl, glas, rat); schirm.append(el);
    const messung = erstelleNahtMessung(), warte = globalThis.requestIdleCallback ?? (f => setTimeout(f, 60)), gemessen = new Map(); let plan = null, planMarke = '', ort_ = '', stand = null, ratMs = null, frisch = false, alt = false, abs = [], hoert = '';
    const musterJetzt = p => zustandVon(p, adr())?.selectedPatternId ?? null, kickWeg = musterSchreibweg(schreibweg, musterJetzt);
    const satz = w => `${w < 0 ? 'verliert' : 'gewinnt'} ${Math.abs(w).toFixed(1).replace('.', ',')} dB`;
    const namen = {kick: baue('button', 'mx-nahtname', 'Kick'), bass: baue('button', 'mx-nahtname', 'Bass')};
    const zeigeLage = () => { const n = stand; zahl.dataset.lage = !n || !frisch ? 'wartet' : n.db < -1.5 ? 'schluckt' : 'da'; };
    const zeigeNaht = n => {
      // Dieselbe Naht, dieselbe Zahl: Die Schrift steht still, solange sich nichts Hörbares ändert.
      if (n && stand && n.stelle === stand.stelle && !n.alle === !stand.alle && Math.abs(n.db - stand.db) < 0.2) { stand.kurven = n.kurven; zeigeLage(); return; }
      stand = n; const frei = n && Math.abs(n.db) < 0.5; zahl.textContent = !n ? 'Kick gegen Bass' : frei ? 'Kick und Bass frei' : `Bass ${satz(n.db)}`; zeigeLage(); rat.textContent = ''; rat.dataset.rat = 'false'; rat.disabled = true; ratMs = null;
      const kopf = n ? `Beim Einsatz auf ${tonhoeheName(n.bassNote)} ${frei ? 'stören sich Kick und Bass nicht' : `${satz(n.db).replace(' ', ' der Tiefbass ')}, weil Kick und Bass ${n.db < 0 ? 'gegeneinander' : 'miteinander'} schwingen`}.` : 'Kick gegen Bass: misst, sobald das Stück läuft.';
      zahl.title = kopf; if (!n) return;
      // Eine Messung von vorhin sagt nicht, was die Kick von jetzt braucht: Der Rat wartet auf die nächste.
      warte(() => { if (stand !== n || alt) return; const r = ratZur(plan, n); rat.textContent = r ? `Tonfahrt auf ${r.ms} ms` : frei ? '' : n.db > 0 ? 'sitzt' : ''; rat.dataset.rat = String(!!r); rat.disabled = !r; ratMs = r?.ms ?? null;
        const damit = r && (n.alle.length < 2 ? satz(r.db).replace(' ', ' der Tiefbass ') : r.db < 0 ? satz(r.db).replace(' ', ' der Tiefbass an keiner Stelle mehr als ') : satz(r.db).replace(' ', ' der Tiefbass überall mindestens '));
        rat.title = r ? `Klick stellt die Kick auf ${r.ms} statt ${Math.round(r.fahrt)} ms Tonfahrt: Damit ${damit}. Umschalt + Klick öffnet sie` : ''; });
    };
    const hoere = () => {
      const soll = sichtbar && plan && ort?.laeuft ? `${adr()} ${plan.kick.nr} ${plan.bass.nr}` : ''; if (soll === hoert) return;
      hoert = soll; for (const f of abs) f(); abs = []; if (!soll) { frisch = false; zeigeLage(); return; }
      abs = ['kick', 'bass'].map(wer => abonniere({quelle: 'spur', seqDeck: adr(), stimme: plan[wer].nr}, d => { if (d.absage) return; messung.nimm(wer, d); if (wer === 'bass') { const n = messung.lies(); if (n) { frisch = true; if (alt) { alt = false; stand = null; } zeigeNaht(n); gemessen.set(ort_, {naht: stand, marke: planMarke}); } } }, {bilder: 60}));
    };
    /** Der Zug der Kick oder des Basses. Steckt sie in einem zugeklappten Gerät, geht es auf. */
    const zumZug = wer => {
      const id = plan?.[wer].id, zug = id && zuegeVon(projekt(), adr()).find(z => z.spuren.some(s => s.id === id)); if (!zug) return null;
      if (zug.spuren.length > 1 && !offen.has(zug.id)) { offen.add(zug.id); offenMerken(); bauStand = ''; stelle(true); }
      const {nr} = zug.spuren.find(s => s.id === id); if (nr !== gewaehlt) waehle(nr); else { hol = true; nachDemSetzen(); }
      return zug;
    };
    for (const [wer, k] of Object.entries(namen)) { k.type = 'button'; k.dataset.wer = wer; k.addEventListener('click', () => zumZug(wer)); glas.append(k); }
    const amZeiger = e => { const r = canvas.getBoundingClientRect(); return bild.welche(e.clientX - r.left, e.clientY - r.top); };
    canvas.addEventListener('click', e => { const wer = amZeiger(e); if (wer) zumZug(wer); });
    canvas.addEventListener('pointermove', e => { const wer = amZeiger(e); for (const [w, k] of Object.entries(namen)) k.dataset.zeigt = String(w === wer); canvas.style.cursor = wer ? 'pointer' : ''; });
    canvas.addEventListener('pointerleave', () => { for (const k of Object.values(namen)) k.dataset.zeigt = 'false'; });
    rat.addEventListener('click', e => {
      const p = projekt(), griff_ = !e.shiftKey && plan && ratMs !== null ? ratGriff(p, plan.kick.id, ratMs, musterJetzt(p)) : null;
      if (!griff_) { const zug = zumZug('kick'); if (zug?.geraet) fenster(zug.geraet, rat); return; }
      for (const b of griff_.befehle) sende(b);
      Promise.resolve(kickWeg.tat(griff_.rumpf, werteLokal(griff_.geraet, griff_.rumpf))).catch(f => melde(String(f?.message ?? f)));
    });
    const nahtFolgt = () => {
      const p = projekt(), neu = naehteVon(p, adr()), marke = JSON.stringify(neu); if (marke === planMarke) return;
      planMarke = marke; plan = neu; messung.plane(neu); el.hidden = !neu; schirm.dataset.naht = String(!!neu);
      // Dasselbe Muster mit anderer Kick: Die alte Messung steht matt da, ohne Rat, bis die neue kommt.
      ort_ = `${projektName()} ${adr()} ${zustandVon(p, adr())?.selectedPatternId}`; const war = gemessen.get(ort_); frisch = false; stand = null; alt = !!war && war.marke !== marke; zeigeNaht(war?.naht ?? null);
      if (neu) for (const [wer, k] of Object.entries(namen)) { const name = spurenVon(p, adr())[neu[wer].nr].name; k.title = `${name}: zum Zug`; k.setAttribute('aria-label', k.title); }
      hoere();
    };
    umschalter.push(nahtFolgt);
    teile.naht = {hoere, folgt: nahtFolgt}; bilder.naht = {zeichne: () => bild.zeichne(stand?.kurven ?? null, !frisch, !!hoert)};
  }
  function feld(id, wort) {
    const g = baue('section', 'mx-feld'); g.dataset.weg = id; g.setAttribute('aria-label', wort);
    const kopf = baue('header', 'mx-feldkopf'), tasten = baue('div', 'mx-feldtasten'), schirm = baue('div', 'mx-schirm'), regler = baue('div', 'mx-regler');
    kopf.append(baue('h3', '', wort), tasten); g.append(kopf, schirm, regler); felder.append(g);
    return {g, tasten, schirm, regler};
  }
  /** Die Felder rechts entstehen einmal, eines nach dem anderen: in der Ruhe mit Pausen, im Klick der ganze Rest. */
  function* baueFelder() {
    for (const {id, regler, flaeche: griffe, tief} of GERAETE) {
      const wort = WEG_NAME[id], {tasten, schirm, regler: ziel} = feld(id, wort);
      if (RUECKWEGE.includes(id)) {
        const strecke = baue('canvas', 'mx-klang'), s = wegspeicher(); strecke.title = `Gemessen über einen Takt: hell das ganze Stück, blau ${wort} darin; die Zahl sagt, wie weit darunter`; strecke.setAttribute('aria-hidden', 'true');
        schirm.append(strecke); schirm.dataset.klang = 'true'; wege.push({id, s, bild: wegBild(strecke, s, {anteil: true, leer: id === RUECKWEGE[0]})});
      }
      const canvas = baue('canvas', 'mx-bild'); canvas.setAttribute('aria-label', `${wort}: Bild`); schirm.append(canvas, baue('output', 'mx-hand'));
      for (const kennung of regler) knopf(ziel, kennung, wort);
      if (id === 'delay') wegTaste(tasten, 'delay.mode', 'schieben', 'Pingpong: Echos wechseln links und rechts');
      if (id === 'glanz') {
        for (const v of GLANZ_VORLAGEN) {
          const t = tastknopf('mx-taste', v.bild, `Vorlage ${v.name}`); tasten.append(t);
          t.addEventListener('click', () => { for (const [kn, w] of Object.entries(v.werte)) sende(reglerBefehl(adr(), kn, w)); void tat(mixRumpf(adr(), {name: v.name, regler: {...v.werte}})); });
          umschalter.push(() => { const p = projekt(); gedrueckt(t, Object.entries(v.werte).every(([kn, w]) => Math.abs(reglerWert(p, adr(), kn) - w) < 1e-6)); });
        }
        wegTaste(tasten, 'melinoe.intervalSemitones', 'noten', 'Schimmer in Quinten statt Oktaven', 7, 12).classList.add('mx-trenner');
        wegTaste(tasten, 'melinoe.freeze', 'frost', 'Freeze: Der Glanz steht');
      }
      if (id === 'pumpen') { teile.quelle = spurTaste(tasten, quellenMenue); nahtFeld(schirm); }
      if (id === 'weichen') { teile.fuehrung = spurTaste(tasten, weichenMenue); weichVorschlag(schirm); }
      bilder[id] = {raum: raumBild, delay: echoBild, glanz: raumBild, pumpen: pumpenBild, weichen: weichenBild}[id](canvas);
      bildGriff(canvas, griffe, tief);
      yield;
    }
    // Die Summe: das Spektrum kommt vom Ausgang selbst; kennt die Engine den Weg nicht, steht dort die Klangneigung.
    const {g: s, tasten, schirm, regler: ziel} = feld('summe', 'Summe');
    const an = tastknopf('mx-taste mx-an', 'blitz', 'Summenkette an oder aus');
    an.addEventListener('click', () => { const m = mixVon(projekt(), adr()).summe ?? {}, neu = !m.aktiv, summe = {aktiv: neu}; if (neu && !m.preset) Object.assign(summe, {preset: 'sauber', fassung: 2});
      if (summe.preset) sende({type: 'seqSummePreset', id: neueId(), preset: summe.preset, seqDeck: adr() === 'global' ? null : adr()});
      sende({type: 'seqSummeAktiv', id: neueId(), an: neu, seqDeck: adr() === 'global' ? null : adr()}); void tat(mixRumpf(adr(), {summe})); });
    for (const name of Object.keys(SUMME_PRESETS)) {
      const t = tastknopf('mx-taste', SUMME_BILD[name], `Summe ${name}`); tasten.append(t);
      t.addEventListener('click', () => { sende({type: 'seqSummePreset', id: neueId(), preset: name, seqDeck: adr() === 'global' ? null : adr()}); void tat(mixRumpf(adr(), {summe: {preset: name}})); });
      umschalter.push(() => gedrueckt(t, mixVon(projekt(), adr()).summe?.preset === name));
    }
    an.classList.add('mx-trenner'); tasten.append(an);
    umschalter.push(() => { const m = mixVon(projekt(), adr()).summe; gedrueckt(an, m?.aktiv === true); s.dataset.aus = String(m?.aktiv !== true); });
    const linien = baue('canvas', 'mx-bild mx-spektrum'), neigung = baue('canvas', 'mx-bild mx-neigung'); linien.hidden = true;
    const buehne = baue('div', 'mx-schirm mx-buehne'), wolke = baue('canvas', 'mx-bild mx-stereobild'); buehne.append(wolke); schirm.append(neigung, linien); schirm.after(buehne);
    // Solange das Stück in der Mitte klebt, bietet das Glas selbst an, es breit zu machen: Dort sieht man, was dann geschieht.
    const auf = baue('button', 'mx-breitrat'); auf.type = 'button'; auf.hidden = true; auf.append(symbol('breite', 13), baue('span', '', 'Alles breit')); auf.title = 'Hats, Clap und Lead gehen nach links und rechts auf, Kick und Bass bleiben in der Mitte'; auf.addEventListener('click', () => oeffne()); buehne.append(auf); teile.oeffnen = auf;
    for (const [c, wort] of [[linien, 'Summe: Spektrum'], [neigung, 'Summe: Klangneigung'], [wolke, 'Summe: Stereobild']]) c.setAttribute('aria-label', wort);
    for (const kennung of SUMMENREGLER) knopf(ziel, kennung, 'Summe');
    // Der Summenzug ganz außen: links und rechts getrennt, die höchste Spitze darüber (ein Klick löscht sie).
    const zug = baue('section', 'mx-summenzug'), saeule = baue('canvas', 'mx-pegel'), spitze = baue('button', 'mx-spitze', '−∞'), bahn = baue('div', 'mx-summenbahn'); zug.setAttribute('aria-label', 'Summenpegel');
    spitze.type = 'button'; spitze.title = 'Höchste Spitze in dBFS, Klick löscht'; spitze.addEventListener('click', () => { teile.summe.halt = 0; });
    for (const db of SKALA) { const x = baue('span', '', db > 0 ? `+${db}` : String(db).replace('-', '−')); x.style.setProperty('--anteil', String(faderAnteil(db))); bahn.append(x); }
    bahn.append(saeule); zug.append(spitze, bahn); felder.append(zug);
    teile.summe = {bild: pegelBild(saeule, 2), spitze, halt: 0, neigung: neigungsBild(neigung), linien, neigungFlaeche: neigung, spektrum: spektrum(linien, {zahlen: true}), wolke: stereobild(wolke, {zahlen: true}), l: 0, r: 0, frisch: false, lebt: false, bei: 0};
  }

  // Der lebende Abgriff der Summe, nur solange die Seite zu sehen ist. Er nennt Spitzen in dBFS (still −120), die Säule rechnet linear.
  const linear = db => (db > -120 ? 10 ** (db / 20) : 0);
  let abgriffAb = null, abgriffVon = '';
  function abgriff(an) {
    const von = !an ? '' : adr() === 'global' ? 'studio' : 'summe';
    if (von === abgriffVon) return;
    abgriffAb?.(); abgriffAb = null; abgriffVon = von;
    if (von) abgriffAb = abonniere({quelle: von}, d => {
      const t = teile.summe; if (!t) return;
      const da = d.absage !== true; if (t.linien.hidden === da) { t.linien.hidden = !da; t.neigungFlaeche.hidden = da; }
      if (!da) { t.lebt = false; return; }
      t.lebt = true; t.bei = performance.now();
      // Mehrere Bilder in einem Bildschirmbild: Die lauteste Spitze gilt; ohne neues Bild bleibt die letzte stehen.
      const l = d.da ? linear(d.spitzeL) : 0, r = d.da ? linear(d.spitzeR) : 0;
      t.l = t.frisch ? Math.max(t.l, l) : l; t.r = t.frisch ? Math.max(t.r, r) : r; t.frisch = true;
      t.spektrum.zeige(d); t.wolke.zeige(d); if (d.da) bilderWach();
    }, {bilder: 60});
  }

  // ── Stand zeigen ────────────────────────────────────────────────────────────
  const felderBau = baueFelder();
  const bauMarke = p => JSON.stringify([adr(), projektName(), !!katalog(), [...offen], zuegeVon(p, adr()).map(z => [z.id, z.name, z.geraet?.art, z.spuren.map(s => [s.id, s.name])])]);
  /** Alles, was dastehen muss: die Züge dieses Projekts und die Felder. Hört es mittendrin auf,
   * gilt der Stand als nicht gebaut, und das nächste Mal beginnt mit frischen Zügen. */
  function* baueStand(p, werte) {
    if (bauMarke(p) !== bauStand) {
      if (JSON.parse(bauStand || '[]')[1] !== projektName()) { offenLesen(); quelleNeu = null; }
      bauStand = ''; yield* baueZuege(p, werte); bauStand = bauMarke(p);
    }
    while (!felderBau.next().done) yield;
  }
  /** Der Aufbau, der nach einem Klick noch läuft: Das erste Bild zeigt, was vorn steht, die nächsten den Rest. */
  let bau = null, bauBild = 0;
  const wahlSteht = () => gewaehlt === null || zuege.some(z => z.spuren.some(s => s.nr === gewaehlt));
  function baueWeiter(ms) {
    bauBild = 0; if (!bau) return;
    // Der gewählte Zug gehört ins erste Bild: Zu ihm rollt die Reihe, und danach soll sich nichts mehr verschieben.
    const bis = performance.now() + ms; let zuEnde = false;
    do zuEnde = bau.next().done === true; while (!zuEnde && (performance.now() < bis || !wahlSteht()));
    if (zuEnde) { bau = null; return; }
    // Das erste Bild nach dem Klick baut nicht mit.
    const naechstes = () => baueWeiter(BAU_BILD_MS);
    bauBild = requestAnimationFrame(ms === BAU_KLICK_MS ? () => { bauBild = requestAnimationFrame(naechstes); } : naechstes);
  }
  function baueNicht() { cancelAnimationFrame(bauBild); bauBild = 0; bau = null; }
  function stelle(erzwungen = false) {
    // Ein laufender Aufbau für diesen Stand kommt erst zu Ende, einer für einen anderen beginnt neu.
    if (bau) { if (gezeigt === projekt()) for (const _ of bau); baueNicht(); }
    for (const _ of stelleSchritte(erzwungen));
  }
  /** Was die Züge zeigen, je Spur einmal gelesen. */
  function werteAller(p) {
    const spuren = new Map(spurenVon(p, adr()).map(t => [t.id, t]));
    return {spuren, nach: new Map([...spuren].map(([id, t]) => [id, spurwerte(p, adr(), t)])), auf: tore(p, adr())};
  }
  function stelleZug(z, {spuren, nach, auf}) {
    const w = z.spuren.map(s => nach.get(s.id)).filter(Boolean), klang = z.spuren.map(s => spuren.get(s.id)).filter(Boolean);
    z.filterArt = klang[0]?.channel?.filter?.kind ?? 'sweep'; const kw = klang.map(klangVon);
    for (const art of KLANG) if (!istGehalten(z.el[art])) { z.werte[art] = klangAnzeige(art, kw.map(x => x[art])); zeichneWert(z, art); }
    for (const art of ['pegelDb', 'breite', 'pan', 'raum', 'delay', 'glanz', 'duckDb', 'duckLaenge']) if (!istGehalten(z.el[art])) { z.werte[art] = anzeigeWert(art, w.map(x => x[art])); zeichneWert(z, art); }
    if (!wisch?.gewischt) for (const art of ['stumm', 'solo']) { z.werte[art] = w.length > 0 && w.every(x => x[art]); zeichneWert(z, art); }
    if (z.el.fx) zeichneFx(z, z.spuren.map(s => spuren.get(s.id)));
    if (z.zeigt) zeigeZahl(z); else zeige(z);
    zeigeTor(z, wisch?.gewischt ? wisch.auf : auf);
  }
  /** Setzt alle Werte: im Klick in einem Zug, in der Ruhe mit einer Pause nach jedem Zug des Pults (`vorbauen`). */
  function* stelleSchritte(erzwungen) {
    const p = projekt();
    if (!p || !zustandVon(p, adr())) { wurzel.dataset.leer = 'true'; return; }
    delete wurzel.dataset.leer;
    if (!erzwungen && fertig && bauMarke(p) === bauStand) {
      if (p === fertig) return;
      // Nur ein anderes Muster gewählt: An den Zügen ändert das nichts, allein Kick gegen Bass misst ein anderes.
      if (nurMusterwahl(fertig, p)) { gezeigt = fertig = p; teile.naht?.folgt(); bilderWach(); return; }
    }
    fertig = null;
    const werte = werteAller(p), {spuren, nach} = werte, standen = new Set(zuege), alle = zuegeVon(p, adr());
    gezeigt = p;
    for (const _ of baueStand(p, werte)) yield;
    // Neue Züge stehen schon mit ihren Werten da.
    for (const z of zuege) if (standen.has(z)) { stelleZug(z, werte); yield; }
    for (const k of knoepfe.values()) k.stelle();
    yield;
    for (const f of umschalter) f();
    const id = mixVon(p, adr()).duckQuelle, q = teile.quelle, spur = id ? spuren.get(id) : null, zug = alle.find(z => z.spuren.some(s => s.id === id)), kick = spuren.get(kickVorschlag(p));
    q.zeige(spur?.name, farbeVon(zug), kick?.name ?? 'Auslöser', `Auslöser des Pumpens: ${spur?.name ?? (kick ? `${kick.name}, sobald etwas pumpt` : 'keiner')}`);
    q.el.dataset.bitte = String(!spur && !kick && [...nach.values()].some(w => w.duckDb > 0));
    // Wer beim Weichen führt; ist eine Tiefe gestellt und niemand führt, bittet der Kopf darum.
    const f = teile.fuehrung, fuehrt = fuehrende(p), bitte = !fuehrt.length && WEICH_TIEFEN.some(k => reglerWert(p, adr(), k) > 0);
    f.zeige(fuehrt.length > 1 ? `${fuehrt[0].name} +${fuehrt.length - 1}` : fuehrt[0]?.name, farbeVon(fuehrt[0]), 'Spur wählen',
      fuehrt.length ? `Raum, Echo und Glanz weichen: ${fuehrt.map(z => z.name).join(', ')}` : 'Weichen: Spur wählen, der Raum, Echo und Glanz Platz machen'); f.el.dataset.bitte = String(bitte);
    still.hidden = !zuege.some(z => z.werte.stumm || z.werte.solo); alleAuf.hidden = !alle.some(z => z.spuren.length > 1);
    fertig = p;
    bilderWach();
  }

  // ── Bilder und Pegel ──────────────────────────────────────────────────────────
  let bildNr = 0, wachBis = 0, letztesBild = 0, ort = null, ortSeit = 0, pegel = PEGEL_STILL;
  const messung = pegelmessung();
  const bilderWach = () => { wachBis = performance.now() + 900; if (sichtbar && !bildNr) bildNr = requestAnimationFrame(takt); };
  const wert = kennung => knoepfe.get(kennung)?.live() ?? REGLER[kennung].vorgabe;
  function takt(jetzt) {
    bildNr = 0;
    if (!sichtbar) return;
    if (document.visibilityState === 'hidden') { setTimeout(() => sichtbar && !bildNr && (bildNr = requestAnimationFrame(takt)), 500); return; }
    // In der Ruhe fragt hier niemand: Die Messung weckt, sobald etwas klingt.
    pegel = jetzt < wachBis ? messung.lies(adr(), jetzt) : PEGEL_STILL;
    // Jedes Bild: Eine Säule, die in Stufen fällt, sieht aus, als stocke der Ton. Gemalt wird nur, was sich geändert hat.
    const dt = Math.min(0.12, (jetzt - (letztesBild || jetzt - 17)) / 1000); letztesBild = jetzt;
    if (male(dt, jetzt) || ort?.laeuft) wachBis = jetzt + 900;
    if (jetzt < wachBis) bildNr = requestAnimationFrame(takt);
    else setTimeout(() => { if (sichtbar && !bildNr) bildNr = requestAnimationFrame(takt); }, 240);
  }
  function male(dt, jetzt) {
    let lebt = false;
    for (const z of zuege) {
      let p = 0; for (const s of z.spuren) p = Math.max(p, pegel.stimmen[s.nr] ?? 0);
      if (wand.zeichne(z.pegel, dt, p, jetzt, z.el.huelle.dataset.zu === 'true' ? STILL_DECK : 1)) lebt = true;
    }
    const beat = ort?.laeuft && Number.isFinite(ort.beat) ? ort.beat + Math.min(0.3, (jetzt - ortSeit) / 1000 * ort.bpm / 60) : 0, laeuft = ort?.laeuft === true;
    bilder.raum?.zeichne(dt, {pegel: pegel.raum, fahne: wert('hall.decaySeconds'), vorlaufS: wert('hall.predelayMs') / 1000, schimmer: 0});
    bilder.delay?.zeichne(dt, {pegel: pegel.delay, timeBeats: wert('delay.timeBeats'), feedback: wert('delay.feedback'), mode: reglerWert(gezeigt, adr(), 'delay.mode'), beat, laeuft});
    const freeze = reglerWert(gezeigt, adr(), 'melinoe.freeze') >= 0.5;
    bilder.glanz?.zeichne(dt, {pegel: pegel.glanz, fahne: wert('melinoe.decaySeconds'), vorlaufS: wert('melinoe.predelayMs') / 1000, schimmer: wert('melinoe.shimmer'), freeze});
    maleWege(dt, laeuft ? beat * 960 : null);
    let tiefe = 0; for (const z of zuege) tiefe = Math.max(tiefe, z.werte.duckDb ?? 0);
    bilder.pumpen?.zeichne(dt, {duck: pegel.duck, tiefe, rueckTiefe: wert('duckReturnDb'), quelle: !!(quelleNeu ?? mixVon(gezeigt, adr()).duckQuelle), schlagMs: 60000 / (laeuft ? ort.bpm : bpmVon(gezeigt, adr())), beat, laeuft,
      kurve: {attackMs: wert('duck.attackMs'), holdMs: wert('duck.holdMs'), releaseMs: wert('duck.releaseMs'), curve: wert('duck.curve')}});
    const fuehrt = fuehrtNeu !== null || Object.values(mixVon(gezeigt, adr()).spuren ?? {}).some(s => s?.fuehrt === true);
    const tiefen = WEICH_TIEFEN.map(wert), vor = WEICH_REZEPTE[0].werte;
    bilder.weichen?.zeichne(dt, {weich: pegel.weich, tiefen, fuehrt, kurve: {anstiegMs: wert('weich.anstiegMs'), rueckkehrMs: wert('weich.rueckkehrMs')},
      vorschlag: teile.weichLeer && !fuehrt && !tiefen.some(w => w > 0) ? {tiefen: WEICH_TIEFEN.map(k => vor[k]), kurve: {anstiegMs: vor['weich.anstiegMs'], rueckkehrMs: vor['weich.rueckkehrMs']}} : null});
    bilder.naht?.zeichne();
    if (teile.summe) maleSumme(dt, jetzt);
    for (const id of ['raum', 'delay', 'glanz', 'weichen']) if (bilder[id] && !bilder[id].ruht()) lebt = true;
    return lebt;
  }
  /** Kräftig steht die gewählte Spur in ihrer Tiefe und Länge (sonst die tiefste), fein stehen die anderen. Gemessen ist die
   * gemeinsame Kurve: Sie gilt den Räumen und jeder Spur ohne eigene Länge. */
  function pumpStand(d) {
    const grund = d.kurve, schlagMs = schlagMsVon(gezeigt, adr());
    let vorn = null, messTiefe = d.rueckTiefe; const andere = new Map();
    for (const z of zuege) {
      const tiefe = z.werte.duckDb ?? 0, laenge = z.werte.duckLaenge ?? 1; if (!(tiefe > 0)) continue;
      const e = {z, tiefe, laenge, gewaehlt: z.spuren.some(s => s.nr === gewaehlt)}; andere.set(`${tiefe} ${laenge}`, e);
      if (laenge === 1) messTiefe = Math.max(messTiefe, tiefe);
      if (!vorn || (e.gewaehlt !== vorn.gewaehlt ? e.gewaehlt : tiefe > vorn.tiefe)) vorn = e;
    }
    if (vorn) andere.delete(`${vorn.tiefe} ${vorn.laenge}`);
    pumpVorn = d.quelle && vorn ? {z: vorn.z, grund, schlagMs} : null;
    return {...d, tiefe: vorn?.tiefe ?? 0, messTiefe, schlagMs, grund, kurve: pumpForm(grund, vorn?.laenge ?? 1, schlagMs), leise: pumpGipfel(wert('duck.velocity'), LEISER_SCHLAG),
      andere: [...andere.values()].slice(0, 8).map(e => ({tiefe: e.tiefe, kurve: pumpForm(grund, e.laenge, schlagMs)}))};
  }
  function maleSumme(dt, jetzt) {
    const t = teile.summe;
    // L und R kommen vom Abgriff; ohne ihn zeigt der Summenpegel des Sequenzers beide Seiten gleich.
    const lebt = t.lebt && jetzt - t.bei < 400, l = lebt ? t.l : pegel.summe, r = lebt ? t.r : pegel.summe; t.frisch = false;
    t.bild.zeichne(dt, [l, r], jetzt); t.halt = Math.max(t.halt, l, r);
    if (!t.neigungFlaeche.hidden) t.neigung.zeichne({tief: wert('tilt.lowDb'), hoch: wert('tilt.highDb'), ...neigungsEcken(gezeigt, adr()), an: mixVon(gezeigt, adr()).summe?.aktiv === true});
    const db = 20 * Math.log10(t.halt + 1e-9), text = db < -60 ? '−∞' : db.toFixed(1).replace('.', ',').replace('-', '−');
    if (t.spitze.textContent !== text) t.spitze.textContent = text;
    const rot = String(db > -0.05); if (t.spitze.dataset.rot !== rot) t.spitze.dataset.rot = rot;
  }
  ab.push(messung.beiTon(() => { if (sichtbar) bilderWach(); }));
  // Das Rad rollt die Züge waagerecht; mit Strg stellt es den Regler darunter.
  pult.addEventListener('wheel', e => { if (e.ctrlKey || pult.scrollWidth <= pult.clientWidth || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return; e.preventDefault(); pult.scrollLeft += e.deltaY; }, {passive: false});
  alleAuf.addEventListener('click', () => {
    const mehr = zuegeVon(projekt(), adr()).filter(z => z.spuren.length > 1), zu = mehr.every(z => offen.has(z.id));
    offen.clear(); if (!zu) for (const z of mehr) offen.add(z.id); offenMerken(); stelle(true);
  });
  // ── Das ganze Stück öffnen
  /** Stellt die Regler „Breite“ aller Züge auf diese Weiten, ohne etwas zu senden: So gehen sie mit dem Klang zusammen auf. */
  const oeffner = breitGriff({projekt, adresse: adr, stueck: () => `${projektName()} ${adr()}`, katalog, sende, melde, tat, zeige: weiten => {
    const da = mixVon(projekt(), adr()).spuren ?? {};
    for (const z of zuege) if (z.spuren.some(s => weiten.has(s.id))) { z.werte.breite = Math.max(...z.spuren.map(s => weiten.has(s.id) ? 1 + weiten.get(s.id) : breiteZahl(da[s.id]))); zeichneWert(z, 'breite'); }
  }});
  let abZurueck = null;
  function oeffne() {
    // Strg+Z mitten im Aufgehen meint diesen Griff und nicht die Noten davor. Angemeldet erst hier: Der Reiter kann vor dem Editor stehen.
    abZurueck ??= schreibweg.vorZurueck?.({marke: 'Mixer: breit', da: oeffner.laeuft, tat: () => { if (!oeffner.zurueck()) return null; zeigeOeffner(); return true; }}) ?? null;
    if (!oeffner.druecke()) { melde('Hier wird nichts breiter: Kick und Bass bleiben in der Mitte'); return; }
    // Die Taste antwortet sofort, das Stück braucht einen Schlag; danach stellt `zeigeOeffner` beide nach dem Dokument.
    gedrueckt(breitTaste, breitTaste.getAttribute('aria-pressed') !== 'true'); if (teile.oeffnen) teile.oeffnen.hidden = true;
  }
  function zeigeOeffner() {
    // Solange es fährt, zeigt die Taste schon, wohin.
    if (oeffner.laeuft()) return;
    const o = oeffner.stand(), satz = o.offen ? 'Alles wieder in die Mitte' : 'Alles breit: Hats, Clap und Lead gehen nach links und rechts auf, Kick und Bass bleiben in der Mitte';
    gedrueckt(breitTaste, o.offen); if (breitTaste.title !== satz) { breitTaste.title = satz; breitTaste.setAttribute('aria-label', satz); }
    if (teile.oeffnen) teile.oeffnen.hidden = !o.rat;
  }
  umschalter.push(zeigeOeffner); ab.push(() => { oeffner.zerstoere(); abZurueck?.(); }); breitTaste.addEventListener('click', oeffne);
  still.addEventListener('click', () => {
    const p = projekt(), rumpf = {...spurRumpf(adr(), 'alle', 'stumm', new Map()), spuren: {}};
    for (const t of spurenVon(p, adr())) if (t.channel?.mute || t.channel?.solo) rumpf.spuren[t.id] = {stumm: false, solo: false};
    const neu = mixAnwenden(p, rumpf); if (!neu) return;
    for (const b of torBefehle(p, tore(p, adr()), tore(neu, adr()))) sende(b); void tat(rumpf);
  });

  return {
    /** Die Seite wird gezeigt oder verborgen; verborgen fragt und zeichnet hier nichts. */
    zeigen(an) {
      sichtbar = an; abgriff(an); teile.naht?.hoere();
      if (!an) { baueNicht(); cancelAnimationFrame(bildNr); bildNr = 0; return; }
      // Steht dieser Stand schon da, ist hier nichts zu tun: Verborgen ändert sich an den Zügen nichts.
      bau = stelleSchritte(false); baueWeiter(BAU_KLICK_MS);
      bilderWach(); hol = true; nachDemSetzen();
    },
    /** Baut die Seite für den ersten Klick, solange sie niemand sieht: Zug für Zug, Feld für Feld, dann die Werte, dann einmal
     * die Bilder. Gehört und gerechnet wird hier nichts. */
    * vorbauen() {
      // Kommt mittendrin eine Spur dazu, beginnt er von vorn; jeder andere Griff ändert an den Zügen nichts.
      for (let p = projekt(), fertig = false; !fertig; p = projekt()) {
        if (!p || !zustandVon(p, adr())) return;
        const marke = bauMarke(p), gilt = q => q === p || (!!q && bauMarke(q) === marke); fertig = true;
        for (const _ of baueStand(p, werteAller(p))) { yield; if (sichtbar) return; if (!gilt(projekt())) { fertig = false; break; } }
      }
      for (const _ of stelleSchritte(true)) { yield; if (sichtbar) return; }
      yield;
      if (!sichtbar && gezeigt) male(0, performance.now());
    },
    /** Je Bild des Studios: der Ort im Takt, und der Stand, wenn das Projekt sich geändert hat. */
    zeichne(bild) {
      if (!sichtbar) return;
      // Verglichen wird der Stand selbst; er wechselt nur mit seinem Inhalt. Auch das erste Laden kommt so an: Der Schreibweg meldet
      // Griffe und Gelesenes, aber nicht dieses.
      if (projekt() !== gezeigt) stelle();
      const p = gezeigt, ppq = p?.ppq || 960, tick = bild.klingtTick ?? bild.tick ?? 0, lief = ort?.laeuft === true, laeuft = bild.spielt === true;
      ort = {laeuft, beat: tick / ppq, bpm: bpmVon(p, adr(), bild.klingt)}; ortSeit = performance.now();
      if (laeuft !== lief) { bilderWach(); teile.naht?.hoere(); }
    },
    /** Die gewählte Spur des Studios (ab 0): ihr Zug steht heller und kommt ins Bild. */
    auswahl(nr) {
      if (nr === gewaehlt) return;
      const hier = nr === selbst; gewaehlt = nr; selbst = null; zeigeWahl();
      if (!hier) { hol = true; nachDemSetzen(); }
    },
    /** Katalog oder Adresse haben sich geändert. */
    neu() { bauStand = ''; quelleNeu = null; klangHand.leeren(); if (sichtbar) { abgriff(true); stelle(true); } },
    zerstoere() { sichtbar = false; baueNicht(); wand.weg(); wisch?.hoerer.abort(); wisch = null; gesetzt.disconnect(); abgriff(false); teile.naht?.hoere(); cancelAnimationFrame(bildNr); teile.summe?.spektrum.weg(); teile.summe?.wolke.weg(); for (const f of ab) f?.(); for (const z of zuege) for (const r of z.regler) r.zerstoere(); wurzel.remove(); },
  };
}
