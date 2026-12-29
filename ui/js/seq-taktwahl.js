/**
 * Takte über alle Spuren: im Spurenraster ein Stück Zeit wählen und mit einem Griff leeren, wiederholen oder kopieren, auch
 * in ein anderes Muster.
 *
 * Gewählt wird durch Ziehen auf den Taktzahlen oder mit dem Zeichen über den Spurnamen; die Griffe hängen im Lineal am Ende
 * der Wahl. Jeder Griff baut eine neue Rolle und geht als eine Änderung in den Schreibweg, ist also ein Schritt zurück.
 */
import { setzen } from './piano-roll.js';
import { schritteZeit } from './piano-roll-quelle.js';
import { spurGeraete } from './seq-geraete-rack.js';
import { KREIS_TASTE } from './seq-kreis-modell.js';
import { notenJeSpur } from './seq-rackbild.js';

/** Wer so viel vor der Linie beginnt (in Schritten), gehört zu dem, was an der Linie anfängt: ein vorgezogener Schlag. */
const FRUEH = 0.25;
/** Ab so vielen Schritten gilt ein Ton als gehalten: Er kommt hinter einer Lücke wieder. Bis zu einem Schritt ist ein
 * Überhang eine Bindung zum nächsten Ton. */
const GEHALTEN_AB = 4, BINDUNG_BIS = 1;
const NAH = 1e-6;
const einzelschlag = n => n.original?.mode === 'oneShot';

/** Legt `n` noch einmal auf seine Spur, mit anderer Lage und Länge; alles andere nimmt die Kopie mit. */
function legeKopie(rolle, n, schritt, dauer, modus) {
  const r = setzen({...rolle, trackId: n.trackId}, schritt, n.pitch, 1, n.velocity);
  if (r.noten.length === rolle.noten.length) return rolle;
  const {id, velocity} = r.noten.at(-1), lang = Math.min(dauer, rolle.schritte - schritt);
  const original = {ratchet: 1, releaseVelocity: 0, mode: modus ?? 'gate', ...n.original, id, trackId: n.trackId, pitch: n.pitch, velocity,
    start: schritteZeit(schritt, rolle.ppq), duration: schritteZeit(lang, rolle.ppq), originalStart: null};
  return {...r, noten: [...r.noten.slice(0, -1), {...n, id, schritt, dauer: lang, velocity, original}]};
}

/** Was in der Zeit beginnt, geht; was hineinklingt, endet an der Linie; ein gehaltener Ton kommt dahinter wieder. */
function leere(rolle, trifft, von, bis) {
  const kante = bis >= rolle.schritte - NAH ? bis : bis - FRUEH, noten = [], reste = [];
  let anders = false;
  for (const n of rolle.noten) {
    const ende = n.schritt + n.dauer;
    if (n.schritt >= kante || ende <= von + NAH || !trifft(n)) { noten.push(n); continue; }
    anders = true;
    if (n.schritt < von - FRUEH) noten.push({...n, dauer: von - n.schritt});
    if (ende - bis >= GEHALTEN_AB - NAH && !einzelschlag(n)) reste.push([n, ende - bis]);
  }
  if (!anders) return rolle;
  let neu = {...rolle, noten};
  for (const [n, dauer] of reste) neu = legeKopie(neu, n, bis, dauer);
  return {...neu, trackId: rolle.trackId};
}

/** Leert die Schritte `von` bis `bis` auf den Spuren der Menge `spuren`. Steht dort nichts, kommt dieselbe Rolle zurück. */
export const seqTakteLeeren = (rolle, spuren, von, bis) => leere(rolle, n => spuren.has(n.trackId), von, bis);

/** Was in der Zeit `von` bis `bis` spielt, als Stück ab null: `[Note, Lage im Stück, Länge]`. Ein Ton, der über das Ende
 * hinausklingt, endet dort; ein gehaltener, der hineinklingt, beginnt am Anfang. */
function stueck(rolle, spuren, von, bis, nicht = () => false) {
  // Am Ende des Musters gehört auch das letzte Stück Schritt dazu, wie in `leere`: Ausschneiden nähme sonst Noten mit, die fehlen.
  const teile = [], kante = bis >= rolle.schritte - NAH ? bis : bis - FRUEH;
  for (const n of rolle.noten) {
    const ende = n.schritt + n.dauer;
    if (!spuren.has(n.trackId) || n.schritt >= kante || nicht(n)) continue;
    if (n.schritt >= von - FRUEH) teile.push([n, n.schritt - von, ende - bis > BINDUNG_BIS + NAH ? bis - n.schritt : n.dauer]);
    else if (!einzelschlag(n) && Math.min(ende, bis) - von >= GEHALTEN_AB - NAH) teile.push([n, 0, Math.min(ende, bis) - von]);
  }
  return teile;
}
/** Legt ein Stück ab `ziel` auf die Spuren von `modus` (Spur auf Notenart). Was vor dem Muster begänne, beginnt mit ihm. */
function legeStueck(rolle, teile, ziel, modus) {
  let neu = rolle;
  for (const [n, versatz, dauer] of teile) {
    const schritt = Math.max(0, ziel + versatz);
    neu = legeKopie(neu, n, schritt, Math.max(Math.min(dauer, FRUEH), dauer - (schritt - ziel - versatz)), modus.get(n.trackId));
  }
  return neu;
}

/** Merkt sich die gewählte Zeit aller Spuren: Länge, Noten und die Namen der Spuren. Fahrten gehören nicht dazu. */
export const seqTakteMerken = (rolle, stimmen, von, bis) => ({laenge: bis - von,
  teile: stueck(rolle, new Set(stimmen.map(s => s.id)), von, bis), namen: new Map(stimmen.map(s => [s.id, s.name]))});

/**
 * Legt das Gemerkte ab `ziel` ins Muster. Passt es nicht hinein, bleibt alles, wie es ist. Spuren, die es hier nicht gibt,
 * bleiben weg; `seqTakteOhneSpur` nennt sie.
 */
export function seqTakteEinlegen(rolle, stimmen, ablage, ziel) {
  const bis = ziel + ablage.laenge, modus = new Map(stimmen.map(s => [s.id, s.noteMode]));
  if (!(ablage.laenge > 0) || ziel < 0 || bis > rolle.schritte + NAH) return rolle;
  const neu = legeStueck(leere(rolle, n => modus.has(n.trackId), ziel, bis), ablage.teile.filter(([n]) => modus.has(n.trackId)), ziel, modus);
  return neu === rolle ? rolle : {...neu, trackId: rolle.trackId};
}
/** Die Namen der gemerkten Spuren mit Noten, die es unter `stimmen` nicht gibt. */
export function seqTakteOhneSpur(stimmen, ablage) {
  const da = new Set(stimmen.map(s => s.id));
  return [...new Set(ablage.teile.map(([n]) => n.trackId))].filter(id => !da.has(id)).map(id => ablage.namen.get(id) ?? 'Spur');
}

/** Legt die gewählte Zeit noch einmal dahinter. Ein Ton, der über die ganze Stelle dahinter klingt, bleibt in einem Stück. */
export function seqTakteDoppeln(rolle, stimmen, von, bis) {
  const weite = bis - von, ziel = bis + weite;
  if (!(weite > 0) || ziel > rolle.schritte + NAH) return rolle;
  const modus = new Map(stimmen.map(s => [s.id, s.noteMode]));
  const davor = n => n.schritt < bis - FRUEH, ende = n => n.schritt + n.dauer;
  const bleibt = n => davor(n) && (ende(n) >= ziel - NAH || ende(n) <= bis + BINDUNG_BIS + NAH);
  const neu = legeStueck(leere(rolle, n => modus.has(n.trackId) && !bleibt(n), bis, ziel),
    stueck(rolle, modus, von, bis, n => ende(n) >= ziel - NAH), bis, modus);
  return neu === rolle ? rolle : {...neu, trackId: rolle.trackId};
}

/** Trommelgeräte mit einer Kick und die Synthesizer, auf denen ein Bass liegen kann. Alle anderen Geräte sind keins von beidem. */
const TROMMELN = new Set(['analogdrums', 'lightdrums', 'clubdrums']), SYNTHS = new Set(['acidbass', 'monosynth', 'supersaw', 'wavetable', 'stringbass', 'phasesynth']);
const KICK = /kick|bass ?drum|\bbd\b|rumble|grollen/i, BASS = /bass|tiefe|\bsub\b/i;
/** Bis zu diesem mittleren Ton ist eine Synthlinie ein Bass, gleich wie sie heißt. */
const TIEF_BIS = 40, KANN_BIS = 48;
const ohneZahl = name => String(name ?? '').replace(/\s*\d+$/, '').toLowerCase();

/** Welche Spuren ein Griff meint: Kick samt Grollen, oder der Bass. Es entscheidet das Gerät, dann der Name, dann die Lage.
 * Trägt kein Spurname das Wort, ist die tiefste Linie eines unbenannten Synthesizers der Bass. */
export function seqTaktSpuren(stimmen, art, noten = [], geraete = []) {
  const zu = spurGeraete(geraete), kick = [], bass = [], offen = [];
  const mitte = s => { const l = notenJeSpur(noten, s.id).map(n => n.pitch).sort((a, b) => a - b); return l.length ? l[l.length >> 1] : Infinity; };
  for (const s of stimmen) {
    const teil = zu.get(s.id), g = teil?.geraet, klang = s.spur?.sampleName ? '' : s.spur?.content?.instrument?.name ?? '';
    if (g && TROMMELN.has(g.art)) { if (teil.rolle === 'kick' || teil.rolle === 'rumble') kick.push(s); continue; }
    if (g && !SYNTHS.has(g.art)) continue;
    const tief = klang === 'bass' || klang === 'sub';
    if (!g && !tief && (klang === 'kick' || KICK.test(s.name))) { kick.push(s); continue; }
    if (tief || BASS.test(`${s.name} ${g?.name ?? ''}`) || ((g || klang === 'acid') && mitte(s) <= TIEF_BIS)) bass.push(s);
    else if (g && ohneZahl(g.name) === ohneZahl(s.name) && mitte(s) <= KANN_BIS) offen.push(s);
  }
  if (art === 'kick') return kick;
  if (bass.some(s => mitte(s) < Infinity)) return bass;
  const tiefste = Math.min(...offen.map(mitte));
  return [...bass, ...offen.filter(s => mitte(s) === tiefste)];
}

/** „1 Takt“, „2 Schläge“: Wie lang die Wahl ist. */
export function seqTaktText({von, bis}) {
  const n = bis - von;
  if (n % 16 === 0) return `${n / 16} ${n === 16 ? 'Takt' : 'Takte'}`;
  return n % 4 === 0 ? `${n / 4} ${n === 4 ? 'Schlag' : 'Schläge'}` : `${String(Math.round(n * 100) / 100).replace('.', ',')} Schritte`;
}

/** Breite der Griffleiste, dieselbe Zahl steht im CSS (`.seq-step-taktgriffe`). */
const LEISTE_PX = 324;
/** Unter so vielen Pixeln je Schlag rastet der Zug auf ganze Takte. */
const SCHLAG_MIN_PX = 14;

const EINFUEGEN = 'Noten aller Spuren: Kopieren Strg + C, Ausschneiden Strg + X, Einfügen Strg + V, Wiederholen Strg + D\nEinfügen geht auch in ein anderes Muster. Fahrten gehen nicht mit';

/**
 * Die Bedienung am Raster. `lage()` nennt Rolle, Ausschnitt und Startpunkt, `spuren()` die Stimmen, die gewählte Spur und die Geräte;
 * `schreibe` nimmt die neue Rolle, `hand` schreibt neben den Zeiger. `kreis` lässt die Wahl kreisen: `schalte(wahl)`, `folge(wahl)`
 * nach dem Loslassen, `offen()` nennt, was kreist.
 */
export function erstelleTaktwahl({knopfBauen, trommel, zeiten, lage, spuren, bedienbar, schreibe, melde, hand, handWeg, fokus, springe, aufbau = null, kreis = null}) {
  const el = (klasse, tag = 'div') => Object.assign(document.createElement(tag), {className: klasse});
  const band = el('seq-step-taktwahl'), marke = el('seq-step-taktmarke'), griffe = el('seq-step-taktgriffe'), wort = el('seq-step-takttext', 'span');
  for (const e of [band, marke]) { e.hidden = true; e.setAttribute('aria-hidden', 'true'); }
  griffe.hidden = true; griffe.setAttribute('role', 'toolbar'); griffe.setAttribute('aria-label', 'Gewählte Takte'); wort.title = EINFUEGEN; griffe.append(wort);
  const attribut = (e, name, wert) => { if (e.getAttribute?.(name) !== wert) e.setAttribute(name, wert); };
  const zeige = (e, ja) => { if (e.hidden === ja) e.hidden = !ja; };
  const tasten = {};
  for (const [art, bild] of [...(kreis ? [['kreis', 'schleife']] : []), ['kick', trommel], ['bass', 'familiebass'], ['nur', 'einspur'], ['alle', 'weg'], ['doppeln', 'doppeln'], ...(aufbau ? [['aufbau', 'aufbau']] : []), ['ende', 'x']]) {
    const k = tasten[art] = knopfBauen('seq-step-taktgriff', bild, art); k.dataset.takt = art;
    k.addEventListener('click', e => tat(art, e)); griffe.append(k);
  }
  // Der eine Griff, der nichts ändert und den man am häufigsten drückt, trägt sein Wort.
  if (kreis) tasten.kreis.append(Object.assign(el('seq-step-taktwort', 'span'), {textContent: 'Kreis'}));
  const knopf = knopfBauen('knopf knopf-still seq-step-symbol', 'region', 'Takte über alle Spuren wählen');
  knopf.title = 'Takte über alle Spuren wählen\nOder auf den Taktzahlen ziehen. Dann: Kick oder Bass heraus, leeren, wiederholen, kopieren (Strg + C)';
  knopf.addEventListener('click', () => {
    if (!bedienbar()) return;
    if (wahl) { tat('ende'); return; }
    // Ohne Zug ist es der letzte gezeigte Takt: Dort liegt fast jeder Bruch.
    const {rolle, start, spalten} = lage(), ende = Math.min(Math.ceil(rolle.schritte), start + spalten);
    wahl = {von: Math.max(start, ende - 16), bis: ende}; hin = null; zeichne(); fokus();
  });
  const LINEAL_SATZ = 'Startpunkt setzen (Klick)\nZiehen wählt Takte über alle Spuren';
  zeiten.title = LINEAL_SATZ;

  let wahl = null, zug = null, gezogen = false, gezeichnet = '', gezeichneteRolle = null, steht = false;
  /** `ablage`: die gemerkten Takte, sie überleben den Musterwechsel. */
  let ablage = null, gelegt = null, hin = null;
  /** Wohin Einfügen legt: an den eben gesetzten Startpunkt, sonst an die Wahl, sonst an den Startpunkt oder die gezeigte Seite. */
  function einfuegeStelle({start, breite, startpunkt = null}) {
    const am = s => { const t = breite * 4 >= SCHLAG_MIN_PX ? 4 : 16; return Math.floor(s / t) * t; };
    if (hin !== null) return am(hin);
    if (wahl) return gelegt && gelegt.von === wahl.von && gelegt.bis === wahl.bis ? wahl.bis : wahl.von;
    return am(startpunkt ?? start);
  }

  /** Die Spuren eines Griffs, die in der Wahl wirklich spielen. */
  function treffer(art, {rolle}, {stimmen, gewaehlt, geraete}) {
    const spielt = new Set(rolle.noten.filter(n => n.schritt < wahl.bis && n.schritt + n.dauer > wahl.von).map(n => n.trackId));
    const wer = art === 'alle' ? stimmen : art === 'nur' ? stimmen.filter(s => s.id !== gewaehlt?.id) : seqTaktSpuren(stimmen, art, rolle.noten, geraete);
    return wer.filter(s => spielt.has(s.id));
  }
  /** Name einer Spur wie im Raster: Trägt ein Gerät nur eine, heißt sie wie das Gerät. */
  function namen(liste, geraete) {
    const zu = spurGeraete(geraete), je = liste.map(s => { const g = zu.get(s.id)?.geraet; return g && g.rollen.filter(r => r?.spur).length === 1 ? g.name : s.name; });
    return je.length > 4 ? `${je.slice(0, 3).join(', ')} und ${je.length - 3} weitere` : je.join(', ');
  }
  /** Kreisen genau die gewählten Takte? */
  const kreistHier = () => { const k = wahl && kreis?.offen(); return !!k && k.von === wahl.von && k.bis === wahl.bis; };
  /** Warum ein Griff hier nichts tut, sonst `null`. */
  function grund(art, l, s) {
    if (art === 'doppeln') return wahl.bis + (wahl.bis - wahl.von) > l.rolle.schritte + NAH ? 'Dahinter ist im Muster kein Platz' : null;
    if (art === 'ende' || art === 'aufbau' || art === 'kreis' || treffer(art, l, s).length) return null;
    return {kick: 'Hier spielt keine Kick', bass: 'Hier spielt kein Bass', nur: 'Hier spielt sonst nichts', alle: 'Hier ist alles leer'}[art];
  }
  function beschrifte(l, s) {
    const satz = {kick: 'Kick herausnehmen', bass: 'Bass herausnehmen', nur: `Nur „${s.gewaehlt?.name ?? 'die gewählte Spur'}“ stehen lassen`,
      alle: 'Alle Spuren leeren (Entf)', doppeln: 'Dahinter wiederholen', aufbau: 'Aufbau bis hierher: Filterfahrt, Kick und Bass heraus, Wirbel, Anlauf, Stille', ende: 'Wahl aufheben (Escape)',
      kreis: `${kreistHier() ? 'Kreis aus' : 'Diese Takte kreisen lassen'} (${KREIS_TASTE})`};
    if (tasten.kreis) attribut(tasten.kreis, 'aria-pressed', String(kreistHier()));
    for (const [art, k] of Object.entries(tasten)) {
      const nein = grund(art, l, s), wen = !nein && (art === 'kick' || art === 'bass') ? `: ${namen(treffer(art, l, s), s.geraete)}` : '';
      const text = nein ? `${satz[art]} – ${nein}` : `${satz[art]}${wen}`;
      if (k.title !== text) { k.title = text; k.setAttribute('aria-label', text); }
      attribut(k, 'aria-disabled', String(!!nein));
    }
  }
  /** Die Wahl auf der gezeigten Seite: ein Schleier über den Spuren, ihre Marke im Lineal, die Griffe daneben. */
  function zeichne() {
    const l = lage(), {rolle, start, spalten, breite, kopf} = l, ende = start + spalten;
    if (wahl && rolle && wahl.bis > Math.ceil(rolle.schritte)) wahl = wahl.von < rolle.schritte ? {von: wahl.von, bis: Math.ceil(rolle.schritte)} : null;
    const s = wahl ? spuren() : null, neu = wahl ? `${wahl.von}|${wahl.bis}|${start}|${spalten}|${breite}|${kopf}|${!!zug}|${s.gewaehlt?.id}|${kreistHier()}` : '';
    if (neu === gezeichnet && (!wahl || rolle === gezeichneteRolle)) return;
    gezeichnet = neu; gezeichneteRolle = rolle;
    const da = !!wahl && !!rolle && wahl.von < ende && wahl.bis > start;
    attribut(knopf, 'aria-pressed', String(!!wahl));
    // Wer gerade gewählt hat, kennt den Weg: Der Hinweis des Lineals läge sonst nach dem Loslassen auf den Spuren.
    if (steht !== !!wahl) { steht = !!wahl; zeiten.title = steht ? '' : LINEAL_SATZ; }
    zeige(band, da); zeige(marke, da); zeige(griffe, da && !zug);
    if (!da) return;
    const links = kopf + (Math.max(wahl.von, start) - start) * breite, rechts = kopf + (Math.min(wahl.bis, ende) - start) * breite, rand = kopf + spalten * breite;
    for (const e of [band, marke]) { e.style.left = `${links}px`; e.style.width = `${rechts - links}px`; }
    griffe.style.left = `${rechts + LEISTE_PX <= rand ? rechts : links - LEISTE_PX >= kopf ? links - LEISTE_PX : Math.max(kopf, rand - LEISTE_PX)}px`;
    wort.textContent = seqTaktText(wahl);
    if (!zug) beschrifte(l, s);
  }

  const imBild = () => { const {start, spalten} = lage(); return !!wahl && wahl.von < start + spalten && wahl.bis > start; };
  /** Keine Taste ändert Takte, die man nicht sieht: Der erste Druck holt die Wahl ins Bild, der zweite wirkt. */
  function holeWahl() {
    if (!wahl || imBild() || !bedienbar()) return false;
    const von = Math.floor(wahl.von / 16) + 1, bis = Math.ceil(wahl.bis / 16);
    springe(wahl.von);
    melde?.(`Gewählt ${von === bis ? `ist Takt ${von}` : `sind Takt ${von} bis ${bis}`}: noch einmal drücken`);
    return true;
  }
  /** Kopieren und Ausschneiden merken sich die Wahl, Einfügen legt sie ab: ein Griff, ein Schritt zurück. */
  function ablegen(art) {
    if (!bedienbar()) return;
    const l = lage(), s = spuren();
    if (art !== 'einfuegen') {
      const nein = grund('alle', l, s); if (nein) { melde?.(nein); return; }
      const neu = seqTakteMerken(l.rolle, s.stimmen, wahl.von, wahl.bis);
      // Ragt nur ein Ton herein, wäre das Stück leer, und Einfügen löschte bloß sein Ziel.
      if (!neu.teile.length) { melde?.('Hier beginnt kein Ton'); return; }
      ablage = neu; hin = null;
      gelegt = art === 'kopieren' ? {...wahl} : null;
      if (art === 'ausschneiden') tat('alle');
      melde?.(`${seqTaktText(wahl)} ${art === 'kopieren' ? 'kopiert' : 'ausgeschnitten'}: Noten aller Spuren, ohne Fahrten`);
      return;
    }
    const von = einfuegeStelle(l), bis = von + ablage.laenge, lang = seqTaktText({von, bis}), fehlt = seqTakteOhneSpur(s.stimmen, ablage);
    if (bis > l.rolle.schritte + NAH) { melde?.(`Hier ist im Muster kein Platz für ${lang}`); return; }
    if (fehlt.length && ablage.teile.every(([n]) => !s.stimmen.some(x => x.id === n.trackId))) { melde?.('Die kopierten Spuren gibt es hier nicht'); return; }
    const neu = seqTakteEinlegen(l.rolle, s.stimmen, ablage, von);
    wahl = {von, bis}; gelegt = {...wahl}; hin = null;
    void schreibe(neu); zeichne();
    if (von >= l.start + l.spalten || von < l.start) springe(von);
    fokus();
    const weitere = fehlt.length > 3 ? `${fehlt.slice(0, 3).join(', ')} und ${fehlt.length - 3} weitere` : fehlt.join(', ');
    melde?.(`${lang} eingefügt${fehlt.length ? ` · hier ohne Spur: ${weitere}` : ''}`);
  }

  function tat(art, e = null) {
    if (!wahl || !bedienbar()) return;
    if (art === 'ende') {
      // Escape kommt auch mitten im Ziehen: Ohne das Ende des Zugs wählte die nächste Bewegung der Hand gleich wieder.
      if (zug) { zug = null; handWeg(); }
      wahl = null; zeichne(); fokus(); return;
    }
    // Der Aufbau ändert hier noch nichts: Er öffnet sein Bild mit genau diesen Takten.
    if (art === 'aufbau') { aufbau({von: wahl.von, bis: wahl.bis}); return; }
    if (art === 'kreis') { kreis.schalte({von: wahl.von, bis: wahl.bis}); zeichne(); fokus(); return; }
    const l = lage(), s = spuren(), {von, bis} = wahl, nein = grund(art, l, s);
    if (nein) {
      melde?.(nein);
      if (e?.clientX) { hand(e, nein); const uhr = setTimeout(handWeg, 1400); uhr.unref?.(); }
      return;
    }
    const neu = art === 'doppeln' ? seqTakteDoppeln(l.rolle, s.stimmen, von, bis) : seqTakteLeeren(l.rolle, new Set(treffer(art, l, s).map(x => x.id)), von, bis);
    // Nach dem Wiederholen liegt die Wahl auf der Kopie: Ein zweiter Druck legt die nächste dahinter.
    if (art === 'doppeln') { wahl = {von: bis, bis: 2 * bis - von}; hin = null; }
    void schreibe(neu); zeichne();
    if (art === 'doppeln' && wahl.von >= l.start + l.spalten) springe(wahl.von);
    fokus();
  }

  // Ziehen auf den Taktzahlen wählt am Schlag, weit herausgezoomt am Takt; ein Klick bleibt der Startpunkt.
  const stelle = e => {
    const {rolle, start, spalten, breite} = lage(), k = zeiten.getBoundingClientRect?.() ?? {left: 0, width: 0};
    const roh = start + (e.clientX - k.left) / (k.width > 0 ? k.width / spalten : breite);
    return Math.max(start, Math.min(Math.ceil(rolle.schritte) - NAH, start + spalten - NAH, roh));
  };
  function ziehen(e) {
    if (!zug || e.pointerId !== zug.id) return;
    if (!gezogen && Math.abs(e.clientX - zug.x) < 4) return;
    gezogen = true;
    const b = stelle(e), {rolle, breite} = lage(), t = breite * 4 >= SCHLAG_MIN_PX ? 4 : 16;
    wahl = {von: Math.floor(Math.min(zug.a, b) / t) * t, bis: Math.min(Math.ceil(rolle.schritte), (Math.floor(Math.max(zug.a, b) / t) + 1) * t)};
    hin = null;
    zeichne(); hand(e, seqTaktText(wahl));
  }
  zeiten.addEventListener('pointerdown', e => {
    gezogen = false;
    if (e.button !== 0 || !bedienbar()) return;
    zug = {id: e.pointerId, x: e.clientX, a: stelle(e)};
    try { zeiten.setPointerCapture?.(e.pointerId); } catch { /* Der Zeiger ist schon weg. */ }
    if (e.shiftKey) { gezogen = true; ziehen(e); }
  });
  zeiten.addEventListener('pointermove', ziehen);
  for (const art of ['pointerup', 'pointercancel']) zeiten.addEventListener(art, e => {
    if (!zug || e.pointerId !== zug.id) return;
    zug = null; if (!gezogen) return;
    handWeg(); zeichne(); fokus();
    if (art === 'pointerup' && wahl) kreis?.folge({von: wahl.von, bis: wahl.bis});
  });

  return {band, marke, griffe, knopf, zeichne,
    /** Hat die letzte Bewegung auf den Taktzahlen gewählt? Dann setzt ihr Klick keinen Startpunkt. */
    gezogen: () => gezogen,
    /** Solange die Wahl im Bild steht, blättert der Lauf nicht unter ihr weg. */
    haelt: imBild,
    /** Ein anderes Muster: Wahl und Zug enden, und was an der Hand steht, geht mit. */
    vergiss() { if (zug) handWeg(); wahl = zug = gelegt = hin = null; },
    wahl: () => wahl,
    vergissAblage() { ablage = gelegt = null; },
    startGesetzt(schritt) { hin = schritt ?? 0; },
    /** Leert die Wahl, wenn sie im Bild steht. */
    entferne() { if (!imBild()) return false; tat('alle'); return true; },
    /** Strg + C, X, V und D. Ohne Wahl und ohne Gemerktes gehört die Taste dem Browser, ebenso bei markiertem Text. */
    strgTaste(e) {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || !lage().rolle) return false;
      const k = String(e.key).toLowerCase(), art = k === 'c' ? 'kopieren' : k === 'x' ? 'ausschneiden' : k === 'v' ? 'einfuegen' : k === 'd' ? 'doppeln' : null;
      if (!art || !(k === 'v' ? ablage : wahl)) return false;
      if ((k === 'c' || k === 'x') && globalThis.getSelection?.()?.isCollapsed === false) return false;
      if (e.repeat || ((k === 'x' || k === 'd') && holeWahl())) return true;
      if (k === 'd') tat(art); else ablegen(art);
      return true;
    },
    /** Entf leert die Wahl, Escape hebt sie auf; in der Zelle des Rasters gehört Entf der Zelle. */
    taste(e, inZelle) {
      if (!wahl) return false;
      if (e.key === 'Escape') { tat('ende'); return true; }
      if (inZelle || !['Delete', 'Backspace'].includes(e.key)) return false;
      if (!e.repeat && !holeWahl()) tat('alle');
      return true;
    }};
}
