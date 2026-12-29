// Die Form „Aufbau“ des Reiters „Ideen“: ein Bild der letzten Takte vor der Eins, je Zutat eine Zeile.
//
// Links schaltet man, rechts steht, was wirklich entsteht: Knochen ist, was das Stück schon spielt, Farbe, was dazukommt,
// blass, was dafür geht.
import { wertBei } from './fahrt-abschnitt.js';
import { adresseVonSpur } from './geraet-regler.js';
import { tickVon } from './geraet-noten.js';
import { legeWort, zahlBreite } from './leinwand-wort.js';
import { erstelleHoerer } from './noten-hoerer.js';
import { erstelleRadweg, FEIN, stelltMitRad } from './rad-regel.js';
import { stelleVon, text } from './seq-fahrt-modell.js';
import { LAENGEN, REZEPTE, SCHEITEL, SCHLAG, STILLE, STUFEN, ZUTATEN, aufbauLokal, baueAufbau, filterVon, scheitelLage, vorgabe } from './spielhilfe-aufbau.js';
import { TAKT_TICKS } from './spielhilfe-uebergang.js';
import { symbol } from './symbole.js';
import { trommelSymbol } from './trommel-symbole.js';

// ── Der Einstieg aus der Taktwahl ──
let wunsch = null;
const offene = new Set();
/** Öffnet die Form mit genau diesen Takten (Ticks); ist der Reiter noch nicht gebaut, wartet der Wunsch auf ihn. */
export function aufbauOeffnen(bereich) { wunsch = bereich; for (const h of offene) h(); }
/** Meldet Wünsche; ein wartender kommt sofort. */
export function beiAufbauWunsch(h) {
  const nimm = () => { if (wunsch) { const w = wunsch; wunsch = null; h(w); } };
  offene.add(nimm); nimm();
  return () => offene.delete(nimm);
}

const KOPF = 17, LINKS = 10, RECHTS = 10, SCHRIFT = '10px Bahnschrift, "Segoe UI", sans-serif', WERT = '600 11px Bahnschrift, "Segoe UI", sans-serif';
/** Wie hoch jede Zeile ist; dieselben Zahlen stehen im CSS (`.na-koepfe`). */
const HOCH = Object.freeze({ filter: 3.4, kick: 1, bass: 1, wirbel: 1.35, anlauf: 1.1, stille: 1 }), FLACH = Object.freeze({ filter: 1.6, kick: 1, bass: 1, wirbel: 1.2, anlauf: 1, stille: 1 });
/** Ein niedriges Dock: Unter der ersten Höhe trägt der Kopf nur noch den Namen, unter der zweiten teilen sich die Zeilen den Platz. */
const NIEDRIG_PX = 268, FLACH_PX = 167;
const NAMEN = Object.freeze({ filter: 'Filter', kick: 'Kick', bass: 'Bass', wirbel: 'Wirbel', anlauf: 'Anlauf\u2060', stille: 'Stille' });
const SAETZE = Object.freeze({
  filter: 'die Fahrt am Hauptfilter der gewählten Spur; sie beginnt und endet am eingestellten Wert\nIm Bild ziehen: Scheitel und Tiefe',
  kick: 'die Kick geht im letzten Teil heraus\nIm Bild ziehen: ab wann',
  bass: 'der Bass geht im letzten Teil heraus und kommt auf der Eins zurück\nIm Bild ziehen: ab wann',
  wirbel: 'Snare oder Clap immer dichter, der Anschlag steigt\nIm Bild auf und ab ziehen: wie dicht',
  anlauf: 'Rauschen steigt bis zur Eins, dort schlägt es ein',
  stille: 'der letzte Schlag schweigt, nur der Anlauf darf durch\nIm Bild ziehen: wie lang',
});
/** Eine Raste am Rad ist feiner als eine Pfeiltaste. */
const RAD = 0.3;
const klemme = (x, a, b) => Math.min(b, Math.max(a, x));
const NS = 'http://www.w3.org/2000/svg';

/** Ein Rezept als kleines Bild: dieselben Zeichen wie auf dem Glas. Die Fahrt liegt in beiden Richtungen da; das Stilblatt zeigt
 * die, die das Filter der gewählten Spur wirklich nimmt (`data-fahrt`). */
function rezeptBild(id) {
  const s = document.createElementNS(NS, 'svg');
  for (const [k, v] of Object.entries({ viewBox: '0 0 132 38', 'aria-hidden': 'true', focusable: 'false', class: 'na-rezeptbild' })) s.setAttribute(k, v);
  const pfad = (d, klasse) => { const e = document.createElementNS(NS, 'path'); e.setAttribute('d', d); e.setAttribute('class', klasse); s.append(e); };
  const striche = (liste, unten) => liste.map(([x, h]) => `M${x} ${unten}v${-h}`).join('');
  const fahrt = (aussen, scheitel) => { for (const [a, s, klasse] of [[aussen, scheitel, 'na-r-zu'], [scheitel, aussen, 'na-r-auf']]) pfad(`M2 ${a}C40 ${a} 52 ${s} 78 ${s}S112 ${a} 122 ${a}`, `na-r-filter ${klasse}`); };
  if (id === 'fahrt') fahrt(8, 31);
  if (id === 'bruch') { pfad(striche([[4, 17], [20, 17], [36, 17]], 34), 'na-r-da'); pfad(striche([[52, 9], [60, 11], [68, 13], [72, 15], [76, 17], [80, 19], [84, 21], [88, 23], [92, 25]], 34), 'na-r-schlag'); }
  if (id === 'gross') {
    fahrt(3, 13);
    pfad(striche([[4, 4], [20, 5], [36, 6], [52, 7], [60, 7], [68, 8], [76, 8], [82, 9], [87, 9], [92, 10], [96, 10], [100, 10]], 25), 'na-r-schlag');
    pfad('M3 32.5L122 28.5v8z', 'na-r-keil');
  }
  pfad('M128 1v36', 'na-r-linie');
  return s;
}

/**
 * Baut die Fläche. `neu`, `taste` und `wort` kommen aus dem Reiter, damit alles dieselben Tasten trägt.
 * @param {{ neu: Function, taste: Function, wort: Function, studio: object, weg: () => object, latenz: () => number }} o
 */
export function baueAufbauflaeche({ neu, taste, wort, studio, weg, latenz }) {
  let lage = null, a = null, takte = 8, gewaehlt = null, z = null, hoert = false, gut = '', schlecht = '', zug = null, b = 0, h = 0, dichte = 1, gezeichnet = NaN, laufnr = 0, fuer = null;
  const zutat = (an) => Object.fromEntries(ZUTATEN.map((k) => [k, { an: an.includes(k) }]));
  let anAus = zutat(ZUTATEN);

  const formPlatz = neu('div', 'na-formplatz');
  const laengen = LAENGEN.map((n) => taste('nt-seg na-laenge', `${n === 1 ? 'Letzter Takt' : `Letzte ${n} Takte`}: so lang ist der Aufbau`, String(n), () => { gewaehlt = null; takte = n; neuBereich(); }));
  const wahlTaste = taste('nt-seg na-laenge', 'Gewählte Takte: der Bereich kommt aus der Taktwahl', '', () => {});
  const laengenReihe = neu('div', 'nt-segment', ...laengen, wahlTaste); laengenReihe.setAttribute('role', 'radiogroup'); laengenReihe.setAttribute('aria-label', 'Länge in Takten');
  const kopf = neu('div', 'nt-zeile nt-kopf', formPlatz, neu('div', 'nt-zeile', wort('Takte'), laengenReihe));

  const rezepte = REZEPTE.map((r) => taste('na-rezept', `${r.name}: stellt Länge und Zutaten`, [wort(r.name, 'na-rezeptname'), rezeptBild(r.id)], () => { anAus = zutat(r.an); if (!gewaehlt) takte = r.takte; neuBereich(); }));
  const zeichenVon = { filter: () => symbol('tiefpass', 18), kick: () => trommelSymbol('kick', 18), bass: () => symbol('familiebass', 18), wirbel: () => symbol('wirbel', 18), anlauf: () => symbol('fxriser', 18), stille: () => symbol('stumm', 18) };
  const unter = {}, koepfe = Object.fromEntries(ZUTATEN.map((k) => {
    unter[k] = wort('', 'na-unter');
    const t = taste('na-zutat', `${NAMEN[k]}: ${SAETZE[k]}`, [zeichenVon[k](), wort(NAMEN[k], 'na-name'), unter[k]], () => schalte(k)); t.dataset.zutat = k;
    t.addEventListener('keydown', (e) => { const d = { ArrowUp: [0, 1], ArrowDown: [0, -1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[e.key]; if (!d && e.key !== 'Delete') return; e.preventDefault(); e.stopPropagation(); if (d) stelle(k, d[0], d[1], e.shiftKey ? FEIN : 1); else zurVorgabe(k); });
    return [k, t];
  }));
  const leinwand = neu('canvas', 'na-leinwand'); leinwand.setAttribute('role', 'img');
  const bildKasten = neu('div', 'na-bild', leinwand), glas = neu('div', 'nt-display na-glas', neu('div', 'na-koepfe', ...Object.values(koepfe)), bildKasten);
  const satz = neu('p', 'nt-satz na-satz'); satz.setAttribute('role', 'status');
  const mithoeren = taste('na-hoeren', 'Mithören: Wirbel, Anlauf und Einschlag klingen im Lauf mit', symbol('kopfhoerer', 16), () => { hoert = !hoert; if (!hoert) still(); gut = schlecht = ''; plane(); zeige(); });
  const uebernehmen = taste('nt-uebernehmen na-uebernehmen', 'Übernehmen: schreibt alles in einem Schritt, Strg+Z nimmt es zurück', 'Übernehmen', schreibe);
  const wurzel = neu('section', 'nt-aufbau', kopf, neu('div', 'na-tafel', neu('div', 'na-rezepte', ...rezepte), glas), neu('div', 'nt-zeile nt-fuss na-fuss', satz, mithoeren, uebernehmen));
  wurzel.setAttribute('aria-label', 'Aufbau');

  // ── Bereich und Rechnung ──
  const muster = () => lage?.projekt?.patterns?.find((m) => m.id === lage.musterId) ?? null;
  function bereich() {
    const L = tickVon(muster()?.length) || TAKT_TICKS;
    if (gewaehlt && gewaehlt.muster === lage?.musterId && gewaehlt.von < L) return { von: Math.max(0, Math.round(gewaehlt.von)), bis: Math.min(L, Math.round(gewaehlt.bis)), laenge: L };
    gewaehlt = null;
    return { von: Math.max(0, L - takte * TAKT_TICKS), bis: L, laenge: L };
  }
  /** Ein anderer Bereich bringt seine Vorgaben mit; was an und aus ist, bleibt. */
  function neuBereich() { z = null; gut = schlecht = ''; rechne(); }
  function rechne(neueLage = lage) {
    lage = neueLage; a = null;
    if (!lage?.projekt || !muster()) { fuer = z = null; gut = schlecht = ''; plane(); zeige(); return; }
    const { von, bis } = bereich(), grund = vorgabe(bis - von), wo = `${lage.projekt.id ?? ''}/${lage.musterId}`;
    // Ein Muster anderer Länge macht den Bereich kürzer oder länger, ohne dass jemand eine Länge drückt. In einem anderen Muster
    // steht auch das Filter anders.
    if (z && fuer.weite !== bis - von) z = null; else if (z && fuer.muster !== wo) z = { ...z, filter: grund.filter };
    if (fuer && fuer.muster !== wo) gut = schlecht = '';
    fuer = { weite: bis - von, muster: wo };
    z ??= Object.fromEntries(ZUTATEN.map((k) => [k, grund[k]]));
    const nr = ++laufnr; let i = 0;
    a = baueAufbau({ ...lage, spurId: lage.spur?.id ?? null, von, bis, zutaten: Object.fromEntries(ZUTATEN.map((k) => [k, { ...z[k], an: anAus[k].an }])),
      kennung: () => `vorschlag:${nr}:${++i}`, kennungFahrt: () => `vorschlag-fahrt:${nr}:${++i}` });
    if (gut && !a.leer) gut = '';
    plane(); zeige();
  }
  /** Der nächste Klang mit Filter, wenn die gewählte Spur keines hat: der erste, der im Bereich spielt. */
  function andereSpur() {
    const ids = lage.projekt.globalSequencer?.trackIds ?? [], jeId = new Map(lage.projekt.tracks.map((t) => [t.id, t])), spielt = new Set(a.danach.map((n) => n.trackId));
    const taugt = ids.map((id, nr) => ({ nr, t: jeId.get(id) })).filter((x) => x.t && filterVon(lage.katalog, x.t));
    return taugt.find((x) => spielt.has(x.t.id)) ?? taugt[0] ?? null;
  }
  function schalte(k) {
    if (!a) return;
    if (k === 'filter' && a.filter.wechseln) { const s = andereSpur(); if (s) { anAus.filter.an = true; studio.waehleStimme?.(s.nr); } return; }
    if (a[k].grund) return;
    anAus[k] = { an: !anAus[k].an }; gut = schlecht = ''; rechne();
  }
  /** Ein Schritt am Griff einer Zeile: `dx` und `dy` in Rasten, `f` macht ihn feiner (Rad, Umschalt). */
  function stelle(k, dx, dy, f) {
    if (!a || a[k].grund || k === 'anlauf') return;
    if (k === 'filter') setze(k, { scheitel: z.filter.scheitel + 0.05 * dx * f, ziel: a.filter.ziel + 0.05 * dy * f });
    if (k === 'kick' || k === 'bass') setze(k, { weite: z[k].weite + (dy - dx) * (f < 1 ? SCHLAG / 4 : SCHLAG) });
    if (k === 'wirbel') setze(k, { dichte: z.wirbel.dichte + dx + dy });
    if (k === 'stille') setze(k, { weite: z.stille.weite + (dy - dx) * (f < 1 ? SCHLAG / 4 : SCHLAG / 2) });
  }
  function setze(k, w) {
    const weite = a.bis - a.von, neuer = { ...z[k], ...w };
    if (k === 'filter') Object.assign(neuer, { scheitel: klemme(neuer.scheitel, ...SCHEITEL), ziel: neuer.ziel === null ? null : klemme(neuer.ziel, 0, 1) });
    if (k === 'kick' || k === 'bass') neuer.weite = klemme(neuer.weite, SCHLAG / 4, weite);
    if (k === 'wirbel') neuer.dichte = klemme(Math.round(neuer.dichte), 1, STUFEN.length);
    if (k === 'stille') neuer.weite = klemme(neuer.weite, SCHLAG / 4, Math.min(STILLE[1], weite / 2));
    z = { ...z, [k]: neuer }; anAus[k] = { an: true }; gut = schlecht = ''; rechne();
  }

  // ── Anzeigen ──
  const setzeText = (e, t) => { if (e.textContent !== t) e.textContent = t; };
  const attribut = (e, k, v) => { if (e.getAttribute(k) !== v) e.setAttribute(k, v); };
  const zahl = (n) => String(Math.round(n * 100) / 100).replace('.', ',');
  const dauer = (ticks) => (ticks >= TAKT_TICKS && ticks % TAKT_TICKS === 0 ? `${ticks / TAKT_TICKS} ${ticks === TAKT_TICKS ? 'Takt' : 'Takte'}` : ticks % 480 === 0 ? `${ticks === 480 ? '½' : zahl(ticks / SCHLAG)} ${ticks <= SCHLAG ? 'Schlag' : 'Schläge'}` : `${zahl(ticks / 240)} Schritte`);
  function taktText() {
    const von = a.von / TAKT_TICKS + 1, bis = a.bis / TAKT_TICKS;
    if (!Number.isInteger(von) || !Number.isInteger(bis)) return `ab Takt ${Math.floor(von)}, ${dauer(a.bis - a.von)}`;
    return von === bis ? `Takt ${von}` : `Takt ${von}–${bis}`;
  }
  /** Bekommt ein Anlauf an anderer Stelle die neue Dauer mit, steht es da, bevor jemand übernimmt. */
  function mitText() {
    const { mit, mitMuster } = a.anlauf; if (!mit.length && !mitMuster) return '';
    const wo = mit.length > 3 ? `an ${mit.length} anderen Stellen` : mit.length ? `in Takt ${mit.join(' und ')}` : mitMuster === 1 ? 'in einem anderen Muster' : `in ${mitMuster} anderen Mustern`;
    return `; der Anlauf ${wo} dauert dann auch ${dauer(a.bis - a.von)}`;
  }
  /** Fährt das Filter auf dem Bass und der schweigt vor dem Scheitel, hört man ihn nicht. */
  function stummText() {
    const faehrt = anAus.filter.an && !a.filter.grund, geht = anAus.bass.an && !a.bass.grund && a.bass.hier.some((s) => s.id === lage.spur?.id);
    return faehrt && geht && a.bass.ab <= a.filter.scheitelTick ? '; der Bass geht vor dem Scheitel der Fahrt heraus' : '';
  }
  /** Wo die Eins liegt: im selben Muster, beim nächsten Durchlauf oder im Muster, das der Ablauf danach spielt. */
  function einsText() {
    if (a.bis < a.laenge) return `, die Eins ist Takt ${Math.floor(a.bis / TAKT_TICKS) + 1}`;
    const { folger } = a.anlauf; if (!folger.length) return ', die Eins ist der nächste Durchlauf';
    const plaetze = lage.projekt.globalSequencer?.state?.patternIds ?? [];
    return `, die Eins ist Muster ${folger.map((id) => plaetze.indexOf(id) + 1).join(' und ')}${anAus.anlauf.an && !a.anlauf.grund && a.anlauf.spuren.impact ? ', dort schlägt es ein' : ''}`;
  }
  function zeige() {
    const da = !!a, imMuster = Math.floor((tickVon(muster()?.length) || TAKT_TICKS) / TAKT_TICKS);
    laengen.forEach((t, i) => { t.disabled = LAENGEN[i] > imMuster; attribut(t, 'aria-pressed', String(!gewaehlt && Math.min(takte, imMuster) === LAENGEN[i])); });
    wahlTaste.hidden = !gewaehlt; attribut(wahlTaste, 'aria-pressed', 'true'); if (gewaehlt && da) setzeText(wahlTaste, taktText());
    rezepte.forEach((t, i) => attribut(t, 'aria-pressed', String(ZUTATEN.every((k) => anAus[k].an === REZEPTE[i].an.includes(k)) && (!!gewaehlt || Math.min(takte, imMuster) === Math.min(REZEPTE[i].takte, imMuster)))));
    if (da) {
      const ids = lage.projekt.globalSequencer?.trackIds ?? [], spurName = (s) => (s ? studio.name?.(ids.indexOf(s.id)) ?? s.name ?? '' : '');
      const steht = { filter: a.filter.grund ? '' : `${spurName(lage.spur)}${a.filter.spielt ? '' : ', schweigt hier'}`, kick: a.kick.hier.map(spurName).join(', '), bass: a.bass.hier.map(spurName).join(', '), wirbel: spurName(a.wirbel.spur), anlauf: a.anlauf.geraet?.name ?? '', stille: 'alle Spuren' };
      const andere = a.filter.wechseln ? andereSpur() : null;
      for (const k of ZUTATEN) {
        const t = koepfe[k];
        setzeText(unter[k], k === 'filter' && andere ? `→ ${spurName(andere.t)}` : a[k].grund ? '' : steht[k]); attribut(t, 'aria-pressed', String(anAus[k].an && !a[k].grund)); attribut(t, 'aria-disabled', String(!!a[k].grund && !andere)); attribut(t, 'data-grund', String(!!a[k].grund));
        const titel = a[k].grund ? `${NAMEN[k]}: ${a[k].grund}${k === 'filter' && andere ? `\nKlick wählt ${spurName(andere.t)}` : ''}` : `${NAMEN[k]}: ${SAETZE[k]}`; if (t.title !== titel) t.title = titel;
      }
      attribut(leinwand, 'aria-label', `Aufbau ${taktText()}: ${ZUTATEN.filter((k) => anAus[k].an && !a[k].grund).map((k) => NAMEN[k]).join(', ') || 'keine Zutat'}`);
    }
    else for (const k of ZUTATEN) { setzeText(unter[k], ''); attribut(koepfe[k], 'aria-pressed', 'false'); attribut(koepfe[k], 'aria-disabled', 'true'); attribut(koepfe[k], 'data-grund', 'true'); }
    if (da && a.filter.param) { const h0 = stelleVon(a.filter.param, a.filter.anfang); wurzel.dataset.fahrt = scheitelLage(h0) > h0 ? 'auf' : 'zu'; }
    uebernehmen.disabled = !da || a.leer; attribut(mithoeren, 'aria-pressed', String(hoert));
    const nurHoeren = `Es klingen ${da && a.anlauf.folger.length ? 'Wirbel und Anlauf' : 'Wirbel, Anlauf und Einschlag'}; alles andere erst nach dem Übernehmen`;
    setzeText(satz, schlecht || gut || (!da ? 'Zuerst ein Stück öffnen' : hoert ? nurHoeren : `${taktText()}${einsText()}${mitText()}${stummText()}`));
    satz.dataset.art = schlecht ? 'schlecht' : gut ? 'gut' : '';
    gezeichnet = NaN; ruhebild(); zeichne(letzterTick);
  }

  async function schreibe() {
    if (!a || a.leer) return;
    // Der Vorschlag trägt vorläufige Kennungen. Geschrieben wird mit frischen: Zwei Aufbauten im selben Stück dürfen sich keine teilen.
    const { von, bis } = a, frisch = weg().neueKennung;
    const jetzt = baueAufbau({ ...lage, noten: weg().noten(lage.musterId), projekt: weg().projekt(), spurId: lage.spur?.id ?? null, von, bis, zutaten: a.zutaten, kennung: frisch, kennungFahrt: () => `fahrt:${frisch()}` });
    // Ein Doppelklick kommt, bevor der Reiter den neuen Stand gelesen hat: Ein zweites, leeres Schreiben läge als eigener Schritt
    // über dem ersten, und Strg+Z nähme nur ihn zurück.
    if (jetzt.leer) return;
    still();
    try { const los = weg().dokument(aufbauLokal(jetzt)); gut = 'Geschrieben, Strg+Z nimmt alles zurück'; schlecht = ''; zeige(); await los; }
    catch (e) { gut = ''; schlecht = String(e?.message ?? e); zeige(); }
  }

  // ── Mithören: je Spur ein eigener Hörer, denn ein Plan hat genau eine Adresse ──
  const hoerer = ['wirbel', 'riser', 'impact'].map(() => erstelleHoerer((x) => studio.sende(x), { latenzMs: latenz }));
  const still = () => hoerer.forEach((x) => x.still());
  function plane() {
    const neueNoten = new Set(a?.noten.setzen.map((n) => n.id) ?? []), spuren = [a?.wirbel.spur?.id, a?.anlauf.spuren.riser, a?.anlauf.spuren.impact];
    hoerer.forEach((x, i) => {
      const adresse = hoert && a && spuren[i] ? adresseVonSpur(lage.projekt, spuren[i]) : null;
      const noten = adresse ? a.danach.filter((n) => n.trackId === spuren[i] && neueNoten.has(n.id)) : [];
      x.setze(noten.length ? { adresse, laenge: a.laenge, noten: noten.map((n) => ({ start: tickVon(n.start), dauer: tickVon(n.duration), ton: n.pitch, staerke: n.velocity })) } : null);
    });
  }

  // ── Das Bild ──
  const ruhe = document.createElement('canvas');
  const zeilen = () => { const teil = h < FLACH_PX ? FLACH : HOCH, summe = ZUTATEN.reduce((s, k) => s + teil[k], 0), hoch = Math.max(0, h - KOPF); let y = KOPF; return Object.fromEntries(ZUTATEN.map((k) => { const zh = hoch * teil[k] / summe, r = { y, h: zh }; y += zh; return [k, r]; })); };
  const nach = () => klemme((a.bis - a.von) / 8, SCHLAG, TAKT_TICKS), px = () => (b - LINKS - RECHTS) / (a.bis - a.von + nach()), x = (t) => LINKS + (t - a.von) * px();
  /** Was hinter der Linie klingt; am Musterende ist es der Anfang: der eigene oder, folgt im Ablauf ein anderes Muster, dessen. */
  const dahinter = (t) => (a.bis >= a.laenge ? (t < nach() ? t + a.bis : null) : t >= a.bis && t < a.bis + nach() ? t : null);
  const filterY = (zl, hoehe) => { const rand = Math.min(17, zl.h * 0.3); return zl.y + rand + (1 - hoehe) * (zl.h - 2 * rand); };

  const notenDahinter = () => (a.anlauf.folger.length ? lage.projekt.patterns.find((m) => m.id === a.anlauf.folger[0])?.notes ?? [] : lage.noten);

  function ruhebild() {
    if (!(b > 40 && h > 60)) return;
    ruhe.width = Math.round(b * dichte); ruhe.height = Math.round(h * dichte);
    const c = ruhe.getContext('2d'); if (!c || !a) return;
    c.setTransform(dichte, 0, 0, dichte, 0, 0);
    const st = getComputedStyle(wurzel), tinte = st.getPropertyValue('--nt-tinte').trim() || '216, 210, 195', aus = (name, sonst) => st.getPropertyValue(name).trim() || sonst;
    const t = (alpha) => `rgba(${tinte}, ${alpha})`, jetzt = aus('--nt-jetzt', '#e6a23c'), glas = aus('--nt-display', '#141412'), farben = { filter: aus('--nt-farbe', t(1)), kick: aus('--na-schlag', '#ff6b3d'), bass: aus('--na-bass', '#35d7ff'), wirbel: aus('--na-schlag', '#ff6b3d'), anlauf: aus('--na-keil', '#ffd53d'), stille: t(1) };
    const zl = zeilen(), linie = Math.round(x(a.bis)) + 0.5, an = (k) => anAus[k].an && !a[k].grund, hand = (k) => (zug?.k === k ? jetzt : farben[k]);
    const strich = (farbe, breit = 1, alpha = 1) => { c.strokeStyle = farbe; c.lineWidth = breit; c.globalAlpha = alpha; c.stroke(); c.globalAlpha = 1; };
    const senkrecht = (xx, y0, y1) => { c.beginPath(); c.moveTo(xx, y0); c.lineTo(xx, y1); };
    const griff = (k, xx, yy) => { c.fillStyle = hand(k); c.fillRect(Math.round(xx) - 2.5, Math.round(yy) - 7, 5, 14); };
    const wortAn = (s, xx, yy, farbe, wo = 'left', schrift = SCHRIFT) => legeWort(c, schrift, s, xx, yy, farbe, wo, 'middle');

    /** Ein Wert neben seinem Griff, auf einem Stück Glas: Was darunter liegt, liefe sonst durch die Ziffern. */
    const schild = (s, xx, yy, farbe, rechts = true) => { const breit = zahlBreite(WERT, s) + 8, x0 = rechts ? xx : xx - breit; c.fillStyle = glas; c.fillRect(Math.round(x0), Math.round(yy) - 8, Math.round(breit), 16); wortAn(s, x0 + 4, yy + 0.5, farbe, 'left', WERT); };

    // Taktstriche, Schläge und die Fugen zwischen den Zeilen
    c.fillStyle = t(0.035); c.fillRect(linie, 0, b - linie, h);
    const schlagPx = px() * SCHLAG;
    for (let s = Math.ceil(a.von / SCHLAG) * SCHLAG; s < a.bis + nach(); s += SCHLAG) {
      const takt = s % TAKT_TICKS === 0; if (!takt && schlagPx < 14) continue;
      senkrecht(Math.round(x(s)) + 0.5, takt ? 4 : KOPF, h); strich(t(takt ? 0.17 : 0.06));
      if (takt && s < a.bis) wortAn(String(s / TAKT_TICKS + 1), x(s) + 5, KOPF / 2 + 0.5, t(0.6));
    }
    for (const k of ZUTATEN) { c.beginPath(); c.moveTo(0, Math.round(zl[k].y) + 0.5); c.lineTo(b, Math.round(zl[k].y) + 0.5); strich(t(0.13)); }

    // Filter: die Fahrt über dem, was dort jetzt gilt
    const f = a.filter, r = zl.filter;
    if (f.param) {
      // Die Leiter des Reglers steht hinter der Linie, wo die Zeile sonst leer wäre.
      const weit = Math.abs(filterY(r, stelleVon(f.param, 1000)) - filterY(r, stelleVon(f.param, 100))) >= 14;
      if (f.param.einheit === 'Hz' && weit) for (const [hz, wie] of [[100, '100'], [1000, '1k'], [10000, '10k']]) {
        if (!(hz > f.param.min && hz < f.param.max)) continue;
        const yy = Math.round(filterY(r, stelleVon(f.param, hz))) + 0.5; c.beginPath(); c.moveTo(0, yy); c.lineTo(b - 34, yy); strich(t(0.07)); wortAn(wie, b - 8, yy, t(0.5), 'right');
      }
      const kurve = (punkte, von, bis) => { const heraus = []; for (let xx = x(von); xx <= x(bis) + 0.01; xx += 2) { const tick = a.von + (xx - LINKS) / px(), w = wertBei(punkte, f.param, Math.min(tick, a.laenge)); heraus.push([xx, filterY(r, stelleVon(f.param, w))]); } return heraus; };
      const zeichneKurve = (p) => { c.beginPath(); p.forEach(([xx, yy], i) => (i ? c.lineTo(xx, yy) : c.moveTo(xx, yy))); };
      const alt = kurve(f.alt, a.von, a.bis);
      if (an('filter')) {
        const neuK = kurve(f.punkte, a.von, a.bis - 2);
        zeichneKurve(neuK); for (const [xx, yy] of [...alt].reverse()) c.lineTo(xx, yy); c.closePath(); c.fillStyle = farben.filter; c.globalAlpha = 0.13; c.fill(); c.globalAlpha = 1;
        zeichneKurve(alt); strich(t(0.34)); zeichneKurve(neuK); c.lineJoin = 'round'; strich(farben.filter, 2);
        const sx = x(f.scheitelTick), sy = filterY(r, stelleVon(f.param, f.scheitel)), auf = f.scheitel >= f.anfang;
        c.fillStyle = hand('filter'); c.fillRect(Math.round(sx) - 4.5, Math.round(sy) - 4.5, 9, 9);
        if (h < FLACH_PX) schild(text(f.param, f.scheitel), sx + 8, r.y + r.h / 2, hand('filter'));
        else wortAn(text(f.param, f.scheitel), klemme(sx, LINKS + 60, linie - 60), klemme(sy + (auf ? -12 : 13), r.y + 8, r.y + r.h - 7), hand('filter'), 'center', WERT);
      } else { zeichneKurve(alt); strich(t(0.8), 1.5); }
      const y0 = filterY(r, stelleVon(f.param, f.anfang)), y1 = filterY(r, stelleVon(f.param, f.ende)), tiefer = an('filter') && f.scheitel >= f.anfang, neben = (y) => klemme(tiefer ? y + 11 : y - 10, r.y + 7, r.y + r.h - 6);
      if (h >= FLACH_PX) { wortAn(text(f.param, f.anfang), LINKS + 4, neben(y0), t(0.8)); wortAn(text(f.param, f.ende), linie - 6, neben(y1), t(0.8), 'right'); }
    }

    // Schläge: was bleibt in Knochen, was dazukommt in Farbe, was geht blass
    const danach = notenDahinter(), bleibt = new Set(a.danach.map((n) => n.id)), stufig = zl.wirbel.h >= 34;
    /** So hoch ist der lauteste Schlag; über dem Wirbel stehen die Stufen, wenn die Zeile sie trägt. */
    const saeule = (zeile) => Math.max(5, zeile.h - (zeile === zl.wirbel && stufig ? 23 : zeile.h < 24 ? 7 : 12));
    const balken = (zeile, tick, staerke, farbe, alpha, breit = 2) => { const hh = saeule(zeile) * (0.25 + 0.75 * staerke / 127); c.fillStyle = farbe; c.globalAlpha = alpha; c.fillRect(Math.round(x(tick)) , Math.round(zeile.y + zeile.h - 5 - hh), breit, Math.round(hh)); c.globalAlpha = 1; };
    const schlaege = (zeile, spuren) => { const ids = new Set(spuren.map((s) => s.id)); for (const n of lage.noten) { if (!ids.has(n.trackId)) continue; const s = tickVon(n.start); if (s >= a.von && s < a.bis) balken(zeile, s, n.velocity, t(1), bleibt.has(n.id) ? 0.85 : 0.2); }
      for (const n of danach) { const d = ids.has(n.trackId) ? dahinter(tickVon(n.start)) : null; if (d !== null) balken(zeile, d, n.velocity, t(1), 0.85); } };
    for (const teil of ['kick', 'bass']) {
      const k = zl[teil], xx = Math.round(x(a[teil].ab)) + 0.5;
      if (!a[teil].grund) schlaege(k, a[teil].hier);
      if (!an(teil)) continue;
      c.beginPath(); c.moveTo(xx, k.y + k.h - 4.5); c.lineTo(linie, k.y + k.h - 4.5); strich(hand(teil), 1.5); senkrecht(xx, k.y + 4, k.y + k.h - 4); strich(hand(teil), 1.5); griff(teil, xx, k.y + k.h / 2);
      schild(dauer(z[teil].weite), xx + 5, k.y + k.h / 2 - 1, hand(teil));
    }
    if (a.wirbel.spur) schlaege(zl.wirbel, [a.wirbel.spur]);
    if (an('wirbel')) {
      const w = zl.wirbel; for (const s of a.wirbel.schlaege) balken(w, s.t, s.staerke, farben.wirbel, 1, px() * s.dauer < 4 ? 1 : 2);
      if (stufig) for (const s of a.wirbel.stufen) if (x(s.bis) - x(s.t) > 26) wortAn(STUFEN[s.stufe][1], x(s.t) + 1, w.y + 9, t(0.62));
      const letzter = a.wirbel.schlaege.at(-1), ende = x(a.wirbel.stufen.at(-1)?.bis ?? a.bis); if (letzter) { c.fillStyle = hand('wirbel'); c.fillRect(Math.round(ende) - 7, Math.round(w.y + w.h - 5 - saeule(w) * (0.25 + 0.75 * letzter.staerke / 127)) - 3, 14, 5); }
    }
    // Anlauf: der Keil bis zur Linie, dahinter der Einschlag
    if (!a.anlauf.grund) {
      const k = zl.anlauf, mitte = k.y + k.h / 2, hoch = k.h / 2 - 5, farbe = an('anlauf') ? farben.anlauf : t(1), alpha = an('anlauf') ? 1 : 0.2;
      c.beginPath(); c.moveTo(x(a.von), mitte); c.lineTo(linie, mitte - hoch); c.lineTo(linie, mitte + hoch); c.closePath(); if (an('anlauf')) { c.fillStyle = farbe; c.globalAlpha = 0.14; c.fill(); } strich(farbe, 1.5, alpha);
      const ab = Math.min(b - RECHTS, x(a.bis + Math.min(nach(), SCHLAG * 2))); c.beginPath();
      for (const seite of [-1, 1]) for (let i = 0; i <= 16; i++) { const xx = linie + (ab - linie) * i / 16, yy = mitte + seite * hoch * Math.exp(-3.2 * i / 16); if (i) c.lineTo(xx, yy); else c.moveTo(xx, yy); } strich(farbe, 1.5, alpha);
      if (an('anlauf')) wortAn(`${dauer(a.bis - a.von)}, ${zahl(Math.round(a.anlauf.sekunden * 10) / 10)} s`, LINKS + 4, k.y + 10, farbe, 'left', WERT);
    }
    // Stille: wie viele Spuren je Sechzehntel klingen, und die Lücke darin
    let fein = 240; while (fein > 60 && px() * fein > 9) fein /= 2;
    const s0 = zl.stille, felder = Math.ceil((a.bis - a.von + nach()) / fein), je = (liste) => {
      const zahlen = new Uint16Array(felder), frei = new Set([a.anlauf.spuren.riser, a.anlauf.spuren.tonriser]), trage = (von, bis) => { for (let i = Math.max(0, Math.floor(von / fein)); i < Math.min(felder, Math.ceil(bis / fein)); i++) zahlen[i]++; };
      for (const n of liste) { if (frei.has(n.trackId)) continue; const s = tickVon(n.start), e = s + Math.max(60, tickVon(n.duration)); if (s < a.bis && e > a.von) trage(s - a.von, Math.min(e, a.bis) - a.von); }
      for (const n of danach) { const d = frei.has(n.trackId) ? null : dahinter(tickVon(n.start)); if (d !== null) trage(d - a.von, d - a.von + tickVon(n.duration)); }
      return zahlen;
    };
    const vorher = je(lage.noten), nachher = je(a.danach), groesste = Math.max(1, ...vorher, ...nachher), feldPx = px() * fein;
    for (let i = 0; i < felder; i++) for (const [zahlen, alpha] of [[vorher, 0.12], [nachher, 0.46]]) { if (!zahlen[i]) continue; const hh = Math.max(5, s0.h - 11) * Math.sqrt(zahlen[i] / groesste); c.fillStyle = t(alpha); c.fillRect(x(a.von + i * fein), s0.y + s0.h - 5 - hh, Math.max(1, feldPx - 1), hh); }
    if (an('stille')) { const xx = Math.round(x(a.stille.ab)) + 0.5; senkrecht(xx, s0.y + 4, s0.y + s0.h - 4); strich(hand('stille'), 1.5); griff('stille', xx, s0.y + s0.h / 2); const wie = dauer(z.stille.weite), innen = linie - xx > zahlBreite(WERT, wie) + 18; schild(wie, xx + (innen ? 5 : -5), s0.y + s0.h / 2, hand('stille'), innen); }

    // Was es hier nicht gibt, sagt warum: in seiner eigenen, leeren Zeile
    for (const k of ZUTATEN) if (a[k].grund) wortAn(h < NIEDRIG_PX ? `${a[k].grund} ${unter[k].textContent}` : a[k].grund, LINKS + 4, k === 'filter' && f.param ? r.y + r.h - 9 : zl[k].y + zl[k].h / 2 + 0.5, t(0.62));

    // Die Eins
    senkrecht(linie, 0, h); strich(t(0.95), 2);
    wortAn(a.bis >= a.laenge ? '1' : String(Math.floor(a.bis / TAKT_TICKS) + 1), linie + 6, KOPF / 2 + 0.5, t(1), 'left', WERT);
    gezeichnet = NaN;
  }

  let letzterTick = null;
  /** Legt das Ruhebild auf und die gehörte Stelle darüber. */
  function zeichne(tick) {
    letzterTick = tick;
    if (hoert && lage) for (const l of hoerer) l.bild(tick, lage.bpm);
    if (!(b > 40 && h > 60)) return;
    // Ohne Stück ist das Glas leer: Das letzte Bild gehörte zu einem anderen.
    if (!a) { leinwand.getContext('2d')?.clearRect(0, 0, leinwand.width, leinwand.height); gezeichnet = NaN; return; }
    const wo = tick === null || tick === undefined ? null : tick >= a.von && tick < a.bis ? x(tick) : dahinter(tick) !== null ? x(dahinter(tick)) : null, z0 = wo === null ? -1 : Math.round(wo * dichte);
    if (z0 === gezeichnet) return;
    gezeichnet = z0;
    const c = leinwand.getContext('2d'); if (!c) return;
    c.setTransform(1, 0, 0, 1, 0, 0); c.clearRect(0, 0, leinwand.width, leinwand.height); if (ruhe.width) c.drawImage(ruhe, 0, 0);
    if (z0 >= 0) { c.fillStyle = getJetzt(); c.fillRect(z0, 0, Math.round(1.5 * dichte), leinwand.height); }
  }
  let jetztFarbe = '';
  const getJetzt = () => (jetztFarbe ||= getComputedStyle(wurzel).getPropertyValue('--nt-jetzt').trim() || '#e6a23c');

  // ── Die Hand im Bild ──
  const zeileBei = (e) => { const r = leinwand.getBoundingClientRect(), y = e.clientY - r.top, zl = zeilen(); return ZUTATEN.find((k) => y >= zl[k].y && y < zl[k].y + zl[k].h) ?? null; };
  const stellbar = (k) => !!k && !!a && k !== 'anlauf' && !a[k].grund;
  const zurVorgabe = (k) => { if (stellbar(k)) setze(k, vorgabe(a.bis - a.von)[k]); };
  /** Escape nimmt den laufenden Zug zurück und sonst nichts. */
  const abbruch = (e) => { if (e.key !== 'Escape' || !zug) return; e.preventDefault(); e.stopPropagation(); ({ z, anAus } = zug.vorher); zugAus(); rechne(); };
  const zugAus = () => { zug = null; globalThis.removeEventListener('keydown', abbruch, true); };
  const ZEIGER = { filter: 'move', kick: 'ew-resize', bass: 'ew-resize', wirbel: 'ns-resize', stille: 'ew-resize' };
  leinwand.addEventListener('pointerdown', (e) => {
    const k = zeileBei(e); if (e.button !== 0 || !stellbar(k)) return;
    zug = { k, id: e.pointerId, x: e.clientX, y: e.clientY, dx: 0, dy: 0, start: { ...z[k], ziel: a.filter.ziel }, vorher: { z, anAus: { ...anAus } }, los: false };
    globalThis.addEventListener('keydown', abbruch, true);
    try { leinwand.setPointerCapture?.(e.pointerId); } catch { /* Der Zeiger ist schon weg. */ }
    zeige();
  });
  leinwand.addEventListener('pointermove', (e) => {
    if (!zug) { const k = zeileBei(e), c = stellbar(k) ? ZEIGER[k] : 'default'; if (leinwand.style.cursor !== c) leinwand.style.cursor = c; return; }
    if (e.pointerId !== zug.id) return;
    const f = e.shiftKey ? FEIN : 1; zug.dx += (e.clientX - zug.x) * f; zug.dy += (e.clientY - zug.y) * f; zug.x = e.clientX; zug.y = e.clientY;
    if (!zug.los && Math.abs(zug.dx) + Math.abs(zug.dy) < 3 * f) return;
    zug.los = true;
    const { k, start, dx, dy } = zug, ticks = dx / px(), raste = (v, r) => Math.round(v / r) * r;
    if (k === 'filter') setze(k, { scheitel: start.scheitel + ticks / (a.bis - a.von), ziel: start.ziel - dy / Math.max(20, zeilen().filter.h - 34) });
    if (k === 'kick' || k === 'bass') setze(k, { weite: raste(start.weite - ticks, e.shiftKey ? SCHLAG / 4 : SCHLAG) });
    if (k === 'wirbel') setze(k, { dichte: start.dichte - dy / 14 });
    if (k === 'stille') setze(k, { weite: raste(start.weite - ticks, e.shiftKey ? SCHLAG / 4 : SCHLAG / 2) });
  });
  for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) leinwand.addEventListener(art, (e) => { if (zug && e.pointerId === zug.id) { zugAus(); zeige(); } });
  leinwand.addEventListener('dblclick', (e) => { zurVorgabe(zeileBei(e)); });
  const radweg = erstelleRadweg();
  leinwand.addEventListener('wheel', (e) => { if (!stelltMitRad(e)) return; e.preventDefault(); const k = zeileBei(e); if (!stellbar(k)) return; const n = radweg(e, k); if (n) stelle(k, 0, Math.sign(n), e.shiftKey ? FEIN : RAD); }, { passive: false });

  const messer = new ResizeObserver((liste) => { for (const e of liste) { const { width, height } = e.contentRect; b = width; h = height; dichte = Math.min(2, globalThis.devicePixelRatio || 1); leinwand.width = Math.round(b * dichte); leinwand.height = Math.round(h * dichte); wurzel.dataset.hoehe = h <= 60 ? 'zu' : h < FLACH_PX ? 'flach' : h < NIEDRIG_PX ? 'niedrig' : ''; } gezeichnet = NaN; ruhebild(); zeichne(letzterTick); });
  messer.observe(bildKasten);

  return {
    wurzel, formPlatz, rechne, zeichne, still,
    /** Genau diese Takte, aus der Taktwahl; alles an, was das Stück hergibt. */
    nimm({ von, bis, muster: id }) { gewaehlt = { von, bis, muster: id }; anAus = zutat(ZUTATEN); z = null; gut = schlecht = ''; },
    /** Hell und dunkel: Die Farben stehen im Stilblatt. */
    farben() { jetztFarbe = ''; ruhebild(); gezeichnet = NaN; zeichne(letzterTick); },
    /** Eine andere Spur bringt ihr eigenes Filter mit, also auch ihren eigenen Scheitel. */
    andereSpur() { if (z) z = { ...z, filter: vorgabe(1).filter }; gut = schlecht = ''; },
    weg() { still(); if (zug) zugAus(); messer.disconnect(); },
  };
}
