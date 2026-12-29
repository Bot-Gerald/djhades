// Pumpe und Würfe je Spur: Echo, Raum und Einsinken zur Kick.
//
// Pumpen stellt, wie tief eine Spur bei jeder Kick einsinkt: Zeigen, Hören, Behalten — im Zug leichte Befehle
// `seqMixRegler`, beim Loslassen eine Tat `seqMix`.
import { zubehoerAnmelden } from './geraet-zubehoer.js';
import { liveZug } from './live-zug.js';
import { geraeteListe } from './seq-geraete-rack.js';
import { flaeche } from './seq-mixer-bilder.js';
import {
  PUMPEN_AN_DB, aendertMix, anschlagNeu, anzeigeWert, bpmVon, griffBefehle, griffWerte, mixLokal, mixRumpf, mixVon, pumpForm, pumpKurve, reglerBefehl,
  reglerWert, spurRumpf, spurenVon, spurwerte,
} from './seq-mixer-modell.js';
import { symbol } from './symbole.js';
import { beobachteEreignisse } from './websocket.js';
import { FEIN } from './rad-regel.js';

const TIEFE_MAX = 30;
/** Zwei Tipper in dieser Zeit rasten ein; ein Tipper ist kürzer als `TIPP_MS`. */
const DOPPEL_MS = 380, TIPP_MS = 260;
/** Weg der Hand für die ganze Dosis. */
const WEG_PX = 120;
/** Ein Rückweg, der leiser steht, gibt beim Wurf keinen Ton zurück; dann gilt für die Sitzung 0 dB. */
const RUECKWEG_STUMM_DB = -40;

export const WUERFE = Object.freeze({
  delay: Object.freeze({art: 'delay', name: 'Echo', bild: 'echo', code: 'KeyZ', zeichen: 'Y', start: 0.85, rueckweg: 'delay.levelDb'}),
  raum: Object.freeze({art: 'raum', name: 'Raum', bild: 'raum', code: 'KeyX', zeichen: 'X', start: 0.85, rueckweg: 'hall.levelDb'}),
  duckDb: Object.freeze({art: 'duckDb', name: 'Tiefer', bild: 'pumpen', code: 'KeyC', zeichen: 'C', start: 0.5, rueckweg: null}),
});
/** Der Buchstabe, der auf dieser Tastatur wirklich auf der Taste steht. */
const zeichen = new Map(Object.values(WUERFE).map(w => [w.art, w.zeichen]));
const NACH_TASTE = new Map(Object.values(WUERFE).map(w => [w.code, w]));

/** Drei Formen des Einsinkens, gerechnet am Schlag: Sie bleiben bei jedem Tempo dieselbe Bewegung. */
export const FORMEN = Object.freeze([
  Object.freeze({id: 'kurz', name: 'Kurz', satz: 'Kurz: schnappt zurück, macht nur der Kick Platz', attack: 1, halten: 0.03, rueck: 0.24, curve: 0.45}),
  Object.freeze({id: 'rund', name: 'Rund', satz: 'Rund: atmet bis zum Offbeat zurück', attack: 3, halten: 0.06, rueck: 0.52, curve: 0.1}),
  Object.freeze({id: 'lang', name: 'Lang', satz: 'Lang: kommt erst kurz vor der nächsten Kick zurück', attack: 6, halten: 0.14, rueck: 0.78, curve: -0.25}),
]);
const klemme = (w, a, b) => Math.max(a, Math.min(b, w));
const auf = (w, s) => { const f = 10 ** s; return Math.round(w * f) / f; };

/** Die vier Reglerwerte einer Form bei diesem Tempo, in den Grenzen der Engine. */
export function formWerte(form, bpm) {
  const schlag = 60000 / (bpm > 0 ? bpm : 120);
  return {'duck.attackMs': form.attack, 'duck.holdMs': auf(klemme(schlag * form.halten, 0, 200), 1),
    'duck.releaseMs': auf(klemme(schlag * form.rueck, 10, 1000), 1), 'duck.curve': form.curve};
}
/** Was ein Druck auf eine Form stellt: ihre Werte im Tempo dieses Stücks. */
export const formImStueck = (projekt, besitzer, form) => formWerte(form, bpmVon(projekt, besitzer));
/** Welche Form die Werte eines Mixes sind; keine, wenn jemand sie im Mixer von Hand gestellt hat. */
export function formVon(kurve, bpm) {
  const treffer = FORMEN.find(f => {
    const w = formWerte(f, bpm);
    return Math.abs(kurve.releaseMs / w['duck.releaseMs'] - 1) < 0.06 && Math.abs(kurve.holdMs - w['duck.holdMs']) < 6
      && Math.abs(kurve.curve - w['duck.curve']) < 0.06;
  });
  return treffer?.id ?? null;
}
/** Die Spur, zu der gepumpt wird: die Kick mit den meisten Schlägen; ohne Kick keine. Eine Kick ist, was so heißt oder so klingt. */
export function kickFinden(projekt, besitzer) {
  const kicks = spurenVon(projekt, besitzer).filter(t => /kick|bassdrum/i.test(t.name ?? '') || /kick$/i.test(t.content.instrument?.name ?? ''));
  if (kicks.length < 2) return kicks[0]?.id ?? null;
  const zahl = new Map(kicks.map(k => [k.id, 0]));
  for (const m of projekt?.patterns ?? []) for (const n of m.notes ?? []) if (zahl.has(n.trackId)) zahl.set(n.trackId, zahl.get(n.trackId) + 1);
  return kicks.reduce((a, b) => zahl.get(b.id) > zahl.get(a.id) ? b : a).id;
}

// ── Das Studio, an dem alles hängt ──────────────────────────────────────────────

/** @type {{schreibweg: object, sende: Function, ort?: object, stimme?: () => number, besitzer?: () => string, karte?: Element}|null} */
let studio = null;
let abStudio = [];
const griffe = new Set();      // alle eingehängten Fassungen (Zubehör und Zeilenköpfe)
const wuerfe = new Map();      // laufende Würfe, Schlüssel `art|Spuren`
const staerke = {delay: WUERFE.delay.start, raum: WUERFE.raum.start, duckDb: WUERFE.duckDb.start};

const projekt = () => studio?.schreibweg?.projekt?.() ?? null;
const besitzer = () => studio?.besitzer?.() || 'global';
const senden = b => studio ? studio.sende(b) : false;
const bpm = p => bpmVon(p, besitzer());
const kurveVon = p => ({attackMs: reglerWert(p, besitzer(), 'duck.attackMs'), holdMs: reglerWert(p, besitzer(), 'duck.holdMs'),
  releaseMs: reglerWert(p, besitzer(), 'duck.releaseMs'), curve: reglerWert(p, besitzer(), 'duck.curve')});
/** Dieselbe Kurve, wie diese Spuren sie hören: Eine eigene Pumplänge streckt sie. */
export const kurveFuer = (p, ids) => pumpForm(kurveVon(p), anzeigeWert('duckLaenge', [...grundwerte(p, 'duckLaenge', ids).values()]), 60000 / bpm(p));
const quelleVon = p => mixVon(p, besitzer()).duckQuelle ?? null;
const spurName = (p, id) => spurenVon(p, besitzer()).find(t => t.id === id)?.name ?? '';

/** Vom Studio gerufen, sobald Schreibweg und Draht stehen. Ein zweiter Ruf ersetzt den ersten. */
export function wuerfeAnschliessen(o) {
  for (const f of abStudio) f?.();
  studio = o; abStudio = [];
  if (o?.schreibweg?.abonniere) abStudio.push(o.schreibweg.abonniere(() => {
    // Ein Klangladen kann den Live-Stand zurückstellen: Was noch gehalten wird, geht noch einmal hinaus.
    for (const w of wuerfe.values()) w.zug.wert(w.wert);
    auffrischen();
  }));
  let lief = null;
  if (o?.ort?.abonniere) abStudio.push(o.ort.abonniere(s => { const l = `${!!s?.spielt}|${s?.klingt}|${s?.musterId}`; if (l !== lief) { lief = l; auffrischen(); } }));
  auffrischen();
}

let frischBestellt = 0;
/** Alle Fassungen zeigen den Stand neu, höchstens einmal je Bild. */
function auffrischen() {
  if (frischBestellt || !griffe.size) return;
  frischBestellt = requestAnimationFrame(() => {
    frischBestellt = 0;
    // Das Raster wirft Zeilen beim Rollen weg, ohne zu fragen.
    for (const g of [...griffe]) if (g.element.isConnected) g.stelle(); else g.weg?.();
    wach();
  });
}

// ── Würfe ───────────────────────────────────────────────────────────────────

const schluessel = (art, ids) => `${art}|${ids.join()}`;
const grundwerte = (p, art, ids) => {
  const nach = new Map(spurenVon(p, besitzer()).map(t => [t.id, t]));
  return new Map(ids.filter(id => nach.has(id)).map(id => [id, spurwerte(p, besitzer(), nach.get(id))[art]]));
};
const verpasst = new Map();    // Rückwege, die ohne Verbindung nicht ankamen
const letzterTipp = new Map(); // für den Doppeltipp

/** Der Befehl, der eine Spur zur Quelle des Pumpens macht (nur am Klang). */
function quelleSenden(p, id) {
  const b = griffBefehle(p, 'duckDb', new Map([[id, 0]]))[0];
  if (b) senden({...b, regler: 'duck.source', wert: 1});
}

/** `zeit` ist die Zeit des Ereignisses, nicht die seiner Verarbeitung: Ein beschäftigtes Bild macht keinen Doppeltipp kaputt. */
function wurfBeginnt(art, ids, name, zeit = performance.now()) {
  const p = projekt(), k = schluessel(art, ids);
  if (!p || !ids.length) return null;
  let w = wuerfe.get(k);
  if (w) { w.gehalten = true; w.seit = zeit; w.bewegt = false; w.warRast = w.rast; return w; }
  const def = WUERFE[art];
  if (art === 'duckDb' && !quelleVon(p)) {
    const kick = kickFinden(p, besitzer());
    if (!kick) { blase.zeige({bild: def.bild, name, wert: 'keine Kick'}); return null; }
    quelleSenden(p, kick);
  }
  if (def.rueckweg && reglerWert(p, besitzer(), def.rueckweg) <= RUECKWEG_STUMM_DB) senden(reglerBefehl(besitzer(), def.rueckweg, 0));
  const grund = Math.max(0, ...grundwerte(p, art, ids).values());
  // Tiefer heißt tiefer als jetzt: mindestens 10 dB unter dem gespeicherten Einsinken.
  const wert = art === 'duckDb' ? Math.min(TIEFE_MAX, Math.max(grund + 10, staerke.duckDb * TIEFE_MAX)) : Math.max(grund, staerke[art]);
  w = {k, art, ids, name, def, wert, grund, gehalten: true, rast: false, warRast: false, bewegt: false, seit: zeit};
  w.zug = liveZug({element: null, sende: senden, beiFehler: () => verpasst.set(k, w),
    // `null` ist der Rückweg: der Wert aus dem Projekt, je Spur ihrer.
    live: x => { const q = projekt(); if (!q) return null; const g = grundwerte(q, art, ids);
      return griffBefehle(q, art, x === null ? g : new Map([...g].map(([id, b]) => [id, Math.max(b, x)]))); }});
  verpasst.delete(k); wuerfe.set(k, w); w.zug.wert(wert); wurfZeigen(w);
  return w;
}
function wurfDosiert(w, dy) {
  const voll = w.art === 'duckDb' ? TIEFE_MAX : 1;
  w.bewegt = true;
  w.wert = klemme(w.wert - dy / WEG_PX * voll, w.grund, voll);
  staerke[w.art] = klemme(w.wert / voll, 0.1, 1);
  w.zug.wert(w.wert); wurfZeigen(w);
}
function wurfLos(w, jetzt = performance.now()) {
  if (!w || !wuerfe.has(w.k) || !w.gehalten) return;
  const tipp = jetzt - w.seit < TIPP_MS && !w.bewegt;
  w.gehalten = false;
  if (w.warRast && w.bewegt) { wurfZeigen(w); return; }                       // eingerastet und neu dosiert: bleibt
  if (!w.warRast && tipp && jetzt - (letzterTipp.get(w.k) ?? -1e9) < DOPPEL_MS + TIPP_MS) {
    w.rast = true; letzterTipp.delete(w.k); wurfZeigen(w); return;
  }
  if (tipp && !w.warRast) letzterTipp.set(w.k, jetzt); else letzterTipp.delete(w.k);
  wurfEndet(w);
}
function wurfEndet(w) {
  if (!wuerfe.delete(w.k)) return;
  w.gehalten = w.rast = false; w.zug.abbrechen(null);
  for (const g of griffe) g.wurf?.(w, false);
  blase.weg();
}
function wurfZeigen(w) {
  for (const g of griffe) g.wurf?.(w, true);
  const a = ankerVon(w);
  if (a?.offen) blase.weg(0); else blase.zeige({bild: w.def.bild, name: w.name, wert: wurfText(w), rast: w.rast, anker: a?.el});
  wach();
}
const wurfText = w => w.art === 'duckDb' ? `−${Math.round(w.wert)} dB` : `${Math.round(w.wert * 100)} %`;
/** Wo der Wurf zu sehen ist: an der offenen Leiste (dort steht die Zahl auf der Taste) oder an seiner Zeile. */
function ankerVon(w) {
  let el = null;
  for (const g of griffe) if (schluessel(w.art, g.ziele(w.art)) === w.k && g.element.isConnected) { if (g.sichtbar) return {offen: true}; if (g.zeile) el = g.pumpe; }
  return el ? {el} : null;
}
/** Alles trocken: Fokus weg, Seite weg, Verbindung neu. */
export function alleLos() { for (const w of [...wuerfe.values()]) wurfEndet(w); tasteHaelt = null; }

/** Wie lange die Fahne klingt, bis sie rund 25 dB leiser ist; daran verglimmt die Taste. */
function fahneMs(art) {
  const p = projekt(); if (!p || art === 'duckDb') return 260;
  if (art === 'raum') return klemme(reglerWert(p, besitzer(), 'hall.decaySeconds') * 420, 300, 5000);
  const fb = klemme(reglerWert(p, besitzer(), 'delay.feedback'), 0.02, 0.92), schritt = reglerWert(p, besitzer(), 'delay.timeBeats') * 60000 / bpm(p);
  return klemme(schritt * (1 + Math.log(0.056) / Math.log(fb)), 300, 5000);
}

// ── Pumpen: ein Griff, der bleibt ──────────────────────────────────────────────

/** Der Zug an der Tiefe einer Fassung. `zeige(tiefe)` malt sofort, gesichert wird beim Loslassen. */
export function pumpZug(g, zeige) {
  let alt = null, wert = 0, uhr = 0, letzte = PUMPEN_AN_DB, neueQuelle = null, folgt = null;
  const amKlang = regler => { for (const [k, w] of Object.entries(regler ?? {})) senden(reglerBefehl(besitzer(), k, w)); };
  /** Es bleibt doch beim Alten: Der Klang folgt dem Anschlag wieder so, wie es im Projekt steht. */
  const nichtNeu = () => { const p = projekt(); amKlang(folgt && Object.fromEntries(Object.keys(folgt).map(k => [k, reglerWert(p, besitzer(), k)]))); neueQuelle = folgt = null; };
  const stand = () => { const p = projekt(); return p ? [...grundwerte(p, 'duckDb', g.ziele('duckDb'))] : []; };
  const tief = () => anzeigeWert('duckDb', stand().map(([, x]) => x)) || 0;
  const zug = liveZug({element: null, sende: senden, beiFehler: satz => g.melde(satz),
    live: w => { const p = projekt(); return p && alt ? griffBefehle(p, 'duckDb', griffWerte('duckDb', alt, w)) : null; },
    ende: w => {
      const werte = griffWerte('duckDb', alt ?? stand(), w), rumpf = spurRumpf(besitzer(), g.name(), 'duckDb', werte);
      // Das erste Pumpen eines Stücks folgt dem Anschlag, wie im Mixer und in derselben Tat.
      if (neueQuelle && w > 0) { rumpf.duckQuelle = neueQuelle; if (folgt) rumpf.regler = folgt; neueQuelle = folgt = null; } else nichtNeu();
      alt = null; void tat(g, rumpf);
    }});
  const beginnt = () => {
    clearTimeout(uhr);
    if (alt) return wert;
    alt = stand(); wert = tief(); return wert;
  };
  const setze = w => {
    const p = projekt(); if (pumpGrund(p, g.ziele('duckDb'))) return;
    wert = auf(klemme(w, 0, TIEFE_MAX), 1);
    if (wert > 0 && p && !quelleVon(p) && !neueQuelle) {
      neueQuelle = kickFinden(p, besitzer());
      if (neueQuelle) { quelleSenden(p, neueQuelle); folgt = anschlagNeu(mixVon(p, besitzer())); amKlang(folgt); }
    }
    if (wert > 0) letzte = wert;
    zeige(wert); zug.wert(wert);
    if (!g.sichtbar) blase.zeige({bild: 'pumpen', name: g.name(), wert: wert > 0 ? `−${wert.toLocaleString('de-DE')} dB` : 'aus', anker: g.pumpe ?? null});
  };
  const endet = () => { clearTimeout(uhr); if (alt) zug.ende(wert); blase.weg(700); };
  return {beginnt, setze, endet, tief,
    bricht() { clearTimeout(uhr); if (!alt) return; const w = anzeigeWert('duckDb', alt.map(([, x]) => x)) || 0; zug.abbrechen(w); alt = null; nichtNeu(); zeige(w); blase.weg(); },
    aus() { if (tief() > 0) { letzte = tief(); beginnt(); setze(0); endet(); } },
    schalte() { const an = tief() > 0; if (an) letzte = tief(); beginnt(); setze(an ? 0 : letzte); endet(); },
    schritt(d) { const war = alt ? wert : beginnt(); setze(war + d); clearTimeout(uhr); uhr = setTimeout(endet, 450); },
    get offen() { return !!alt; }, get wert() { return alt ? wert : tief(); },
    zerstoere() { endet(); }};
}
async function tat(g, rumpf) {
  const p = projekt(); if (!p) return;
  if (!aendertMix(p, rumpf)) { auffrischen(); return; }
  try { await studio.schreibweg.tat(rumpf, mixLokal(rumpf)); } catch (e) { g.melde(String(e?.message ?? e)); auffrischen(); }
}
function formSetzen(g, form) {
  const p = projekt(); if (!p) return;
  const regler = formImStueck(p, besitzer(), form);
  for (const [k, w] of Object.entries(regler)) senden(reglerBefehl(besitzer(), k, w));
  void tat(g, mixRumpf(besitzer(), {name: `Pumpen ${form.name.toLowerCase()}`, regler}));
}

// ── Die eine große Anzeige über dem Finger ──────────────────────────────────────

const blase = (() => {
  let el = null, bild = null, name, wert, uhr = 0, bildName = '';
  const baueEin = () => {
    el = document.createElement('div'); el.className = 'wurf-blase'; el.setAttribute('aria-hidden', 'true');
    bild = document.createElement('span'); name = document.createElement('span'); wert = document.createElement('b');
    name.className = 'wurf-blase-name'; el.append(bild, name, wert); document.body.append(el);
  };
  return {
    zeige(o) {
      if (!el) baueEin();
      clearTimeout(uhr); uhr = 0;
      if (bildName !== o.bild) { bildName = o.bild; bild.replaceChildren(symbol(o.bild, 18)); el.dataset.art = o.bild; }
      if (name.textContent !== o.name) name.textContent = o.name ?? '';
      if (wert.textContent !== o.wert) wert.textContent = o.wert;
      el.dataset.rast = String(!!o.rast);
      if (el.dataset.da !== 'ja' || o.anker !== el._anker) {
        const r = o.anker?.isConnected ? o.anker.getBoundingClientRect() : null, b = el.offsetWidth, h = el.offsetHeight;
        const x = r ? r.left + r.width / 2 - b / 2 : (innerWidth - b) / 2, y = r ? (r.top > h + 60 ? r.top - h - 8 : r.bottom + 8) : 96;
        el.style.translate = `${Math.round(klemme(x, 8, innerWidth - b - 8))}px ${Math.round(y)}px`; el._anker = o.anker ?? null;
      }
      el.dataset.da = 'ja';
      if (!o.anker && !o.rast && !wuerfe.size) this.weg(1200);
    },
    weg(ms = 160) { if (el) { clearTimeout(uhr); uhr = setTimeout(() => { if (!wuerfe.size || ![...wuerfe.values()].some(w => w.gehalten)) el.dataset.da = 'nein'; }, ms); } },
  };
})();

// ── Bausteine ────────────────────────────────────────────────────────────────

const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});

/** Eine Halte-Taste: drücken wirft, hoch und runter dosiert, loslassen ist trocken. Leertaste und Enter halten auch. */
function wurfTaste(g, art, klein) {
  const def = WUERFE[art], k = baue('button', `wurf-taste${klein ? ' wurf-klein' : ''}`);
  k.type = 'button'; k.dataset.wurf = art; k.setAttribute('aria-pressed', 'false');
  k.append(baue('i', 'wurf-glut'), baue('i', 'wurf-stand'), symbol(def.bild, klein ? 14 : 18));
  if (!klein) { const t = baue('span', 'wurf-wort', def.name), c = baue('kbd', 'wurf-kuerzel', zeichen.get(art)); k.append(t, c); }
  let w = null, zeiger = -1, y = 0;
  const los = e => { zeiger = -1; const x = w; w = null; if (x) wurfLos(x, e?.timeStamp); };
  k.addEventListener('pointerdown', e => {
    if (e.button !== 0 || zeiger !== -1) return;
    e.preventDefault(); e.stopPropagation();
    w = wurfBeginnt(art, g.ziele(art), g.name(), e.timeStamp); if (!w) return;
    zeiger = e.pointerId; y = e.clientY; try { k.setPointerCapture(e.pointerId); } catch { /* pointerup am Fenster löst */ }
  });
  k.addEventListener('pointermove', e => {
    if (e.pointerId !== zeiger || !w) return;
    if (e.pointerType === 'mouse' && e.buttons === 0) { los(e); return; }
    const dy = e.clientY - y; if (Math.abs(dy) < (w.bewegt ? 1 : 4)) return;
    y = e.clientY; wurfDosiert(w, dy * (e.shiftKey ? FEIN : 1));
  });
  for (const t of ['pointerup', 'pointercancel', 'lostpointercapture']) k.addEventListener(t, e => { if (e.pointerId === zeiger) los(e); });
  k.addEventListener('contextmenu', e => { if (w) e.preventDefault(); });
  k.addEventListener('keydown', e => {
    if (e.key === 'Escape' && wuerfe.size) { e.preventDefault(); e.stopPropagation(); w = null; alleLos(); return; }
    if (w && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) { e.preventDefault(); e.stopPropagation(); wurfDosiert(w, e.key === 'ArrowUp' ? -6 : 6); return; }
    if (e.key !== ' ' && e.key !== 'Enter') return;
    e.preventDefault(); e.stopPropagation(); if (!e.repeat && !w) w = wurfBeginnt(art, g.ziele(art), g.name(), e.timeStamp);
  });
  k.addEventListener('keyup', e => { if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); if (zeiger === -1) los(e); } });
  k.addEventListener('blur', () => { if (zeiger === -1) los(); });
  return k;
}
function tasteZeigen(k, w, an) {
  if (!k) return;
  if (k.classList.contains('wurf-mini')) { k.dataset.wurfAn = String(an); return; }
  k.dataset.an = String(an); k.dataset.rast = String(an && w.rast); k.setAttribute('aria-pressed', String(an));
  if (an) k.style.setProperty('--stand', String(w.art === 'duckDb' ? w.wert / TIEFE_MAX : w.wert));
  else { k.style.setProperty('--fahne', `${Math.round(fahneMs(w.art))}ms`); }
  const wort = k.querySelector('.wurf-wort'); if (wort) wort.textContent = an ? wurfText(w) : w.def.name;
}
const TASTEN_SATZ = {
  delay: 'Echo-Wurf: solange du hältst, geht der Klang ins Echo; hoch und runter dosiert, zweimal tippen rastet ein',
  raum: 'Raum-Wurf: solange du hältst, geht der Klang in den Raum; hoch und runter dosiert, zweimal tippen rastet ein',
  duckDb: 'Tiefer einsinken: solange du hältst, macht der Klang der Kick mehr Platz; hoch und runter dosiert, zweimal tippen rastet ein',
};
function tasteBeschriften(k, art, name) {
  const satz = `${TASTEN_SATZ[art]} (Taste ${zeichen.get(art)})`;
  if (k.title !== satz) k.title = satz;
  const l = `${name}: ${WUERFE[art].name}-Wurf halten`; if (k.getAttribute('aria-label') !== l) k.setAttribute('aria-label', l);
}

/** Ziehen, Klick und Tasten an der Pumpe; dieselbe Hand groß und klein. */
function pumpeBedienen(el, p, wegPx) {
  let zeiger = -1, y = 0, w0 = 0, weg = 0, bewegt = false;
  const schluss = (e, gut) => {
    if (e.pointerId !== zeiger) return; zeiger = -1; delete el.dataset.zieht;
    if (!gut) p.bricht(); else if (bewegt) p.endet(); else { p.bricht(); p.schalte(); }
  };
  el.addEventListener('pointerdown', e => {
    if (e.button !== 0 || zeiger !== -1 || el.getAttribute('aria-disabled') === 'true') return;
    e.preventDefault(); e.stopPropagation(); el.focus({preventScroll: true});
    zeiger = e.pointerId; y = e.clientY; weg = 0; bewegt = false; w0 = p.beginnt(); el.dataset.zieht = 'ja';
    try { el.setPointerCapture(e.pointerId); } catch { /* ohne Capture bleibt der Klick */ }
  });
  el.addEventListener('pointermove', e => {
    if (e.pointerId !== zeiger) return;
    if (e.pointerType === 'mouse' && e.buttons === 0) { schluss(e, true); return; }
    weg += (e.clientY - y) * (e.shiftKey ? FEIN : 1); y = e.clientY;
    if (!bewegt && Math.abs(weg) < 3) return;
    // Nach unten ziehen drückt die Kurve hinunter: Die Hand geht dahin, wohin das Bild geht.
    bewegt = true; p.setze(w0 + weg / wegPx * TIEFE_MAX);
  });
  el.addEventListener('pointerup', e => schluss(e, true));
  el.addEventListener('pointercancel', e => schluss(e, false));
  el.addEventListener('keydown', e => {
    if (e.key === 'Escape' && zeiger !== -1) { e.preventDefault(); e.stopPropagation(); schluss({pointerId: zeiger}, false); return; }
    if (el.getAttribute('aria-disabled') === 'true') return;
    const s = {ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1, PageDown: 6, PageUp: -6}[e.key];
    if (s) { e.preventDefault(); e.stopPropagation(); p.schritt(s * (e.shiftKey ? FEIN : 1)); return; }
    if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); p.schalte(); }
    if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); e.stopPropagation(); p.aus(); }
  });
}
function pumpeRuesten(el) {
  el.tabIndex = 0; el.setAttribute('role', 'slider'); el.setAttribute('aria-orientation', 'vertical');
  el.setAttribute('aria-valuemin', '0'); el.setAttribute('aria-valuemax', String(TIEFE_MAX));
}
function pumpeWerte(el, tiefe, grund, name) {
  const satz = grund ?? 'Pumpen: Klick schaltet, nach unten ziehen lässt den Klang bei jeder Kick tiefer einsinken';
  if (el.title !== satz) el.title = satz;
  el.setAttribute('aria-disabled', String(!!grund)); el.setAttribute('aria-label', `${name}: Pumpen`);
  el.setAttribute('aria-valuenow', String(Math.round(tiefe))); el.setAttribute('aria-valuetext', grund ?? (tiefe > 0 ? `${auf(tiefe, 1).toLocaleString('de-DE')} Dezibel` : 'aus'));
  el.dataset.an = String(tiefe > 0);
}
/** Warum hier nicht gepumpt wird, sonst null. */
function pumpGrund(p, ids) {
  if (!p) return 'Pumpen: noch kein Projekt offen';
  const kick = quelleVon(p) ?? kickFinden(p, besitzer());
  if (!kick) return 'Pumpen: In diesem Projekt gibt es keine Kick, zu der es atmen könnte';
  return ids.length ? null : 'Diese Spur ist die Kick: Zu ihr sinken die anderen ein';
}
const ohneKick = (p, ids) => { const q = p ? quelleVon(p) ?? kickFinden(p, besitzer()) : null; return ids.filter(id => id !== q); };

// ── Das Bild: ein Takt, der zur Kick einsinkt ─────────────────────────────────────

const kickSpeicher = new WeakMap();
/** Die Schläge der Quelle in einem Muster, in Vierteln, aufsteigend. */
function kicksVon(p, musterId) {
  const id = quelleVon(p) ?? kickFinden(p, besitzer());
  let je = kickSpeicher.get(p); if (!je) kickSpeicher.set(p, je = new Map());
  const k = `${musterId}|${id}`; let l = je.get(k);
  if (!l) {
    const m = p.patterns?.find(x => x.id === musterId), ppq = p.ppq || 960;
    l = {liste: (m?.notes ?? []).filter(n => n.trackId === id && !n.mute).map(n => (n.start?.tick ?? 0) / ppq).sort((a, b) => a - b), laenge: (m?.length?.tick ?? 0) / ppq};
    je.set(k, l);
  }
  return l;
}
/** Das Einsinken in dB an der Stelle `beat` (0 offen). `kicks` aus `kicksVon`. */
export function sinkt({liste, laenge}, beat, kurve, tiefe, schlagMs) {
  if (!(tiefe > 0) || !liste.length) return 0;
  let a = 0, b = liste.length;
  while (a < b) { const m = (a + b) >> 1; if (liste[m] <= beat + 1e-6) a = m + 1; else b = m; }
  const seit = a ? beat - liste[a - 1] : laenge > 0 ? beat + laenge - liste[liste.length - 1] : Infinity;
  if (!Number.isFinite(seit)) return 0;
  return -20 * Math.log10(Math.max(1e-6, pumpKurve(kurve, tiefe, seit * schlagMs)));
}

const JETZT = [248, 172, 61];
const rgba = ([r, g, b], a) => `rgba(${r},${g},${b},${a})`;
/** Eine Farbe aus dem Stilblatt als [r, g, b]: Der Verlauf unter der Kurve braucht dieselbe Farbe mit Deckkraft. */
function farbeLesen(element, eigenschaft) {
  const probe = document.createElement('canvas').getContext('2d'); probe.fillStyle = '#8b887f';
  const wert = getComputedStyle(element).getPropertyValue(eigenschaft).trim(); if (wert) probe.fillStyle = wert;
  probe.fillRect(0, 0, 1, 1); return [...probe.getImageData(0, 0, 1, 1).data].slice(0, 3);
}
/** Die Kurve über einen Takt: oben offen, unten −30 dB; eine Linie je 10 dB, je Schlag eine. */
function pumpeMalen(f, farbe, d) {
  const {ctx, b, h} = f, oben = 6, unten = h - 6, beats = 4, start = Math.floor(d.beat / beats) * beats;
  const n = Math.ceil(b / 1.5), y = db => oben + (unten - oben) * Math.min(1, db / TIEFE_MAX), x = beat => (beat - start) / beats * b;
  // Im Stand und in Takten ohne Kick zeigt die Kurve, wie sie zu einer Kick je Schlag aussieht.
  const echt = d.laeuft || d.kicks.liste.some(k => k >= start && k < start + beats);
  const kicks = echt ? d.kicks : {liste: [0, 1, 2, 3], laenge: 4}, an = d.tiefe > 0, zeigt = an ? d.tiefe : PUMPEN_AN_DB;
  ctx.clearRect(0, 0, b, h);
  ctx.fillStyle = 'rgba(255,255,255,.07)';
  for (let s = 1; s < beats; s++) ctx.fillRect(Math.round(b * s / beats), oben, 1, unten - oben);
  for (let db = 0; db <= TIEFE_MAX; db += 10) ctx.fillRect(0, Math.round(y(db)), b, 1);
  const weg = new Path2D();
  for (let i = 0; i <= n; i++) weg[i ? 'lineTo' : 'moveTo'](b * i / n, y(sinkt(kicks, start + Math.min(beats - 1e-4, beats * i / n), d.kurve, zeigt, d.schlagMs)));
  if (an) {
    const koerper = new Path2D(weg); koerper.lineTo(b, unten); koerper.lineTo(0, unten); koerper.closePath();
    const v = ctx.createLinearGradient(0, oben, 0, unten); v.addColorStop(0, rgba(farbe, 0.16)); v.addColorStop(1, rgba(farbe, 0));
    ctx.fillStyle = v; ctx.fill(koerper);
  }
  ctx.lineJoin = 'round'; ctx.lineWidth = an ? 1.75 : 1.25; ctx.setLineDash(an ? [] : [3, 4]);
  ctx.strokeStyle = rgba(farbe, an ? 1 : 0.45); ctx.stroke(weg); ctx.setLineDash([]);
  if (d.laeuft) {
    const px = x(d.beat);
    ctx.fillStyle = rgba(JETZT, 0.8); ctx.fillRect(px - 0.5, oben, 1, unten - oben);
    if (an) { ctx.fillStyle = '#fff'; ctx.beginPath(); ctx.arc(px, y(sinkt(kicks, d.beat, d.kurve, d.tiefe, d.schlagMs)), 3.5, 0, 7); ctx.fill(); }
  }
}

// ── Die gemeinsame Zeichenschleife ─────────────────────────────────────────────

let bildNr = 0;
function wach() { if (!bildNr && typeof requestAnimationFrame === 'function') bildNr = requestAnimationFrame(bild); }
function bild() {
  bildNr = 0;
  const p = projekt(), o = studio?.ort?.aktuell?.(); if (!p || !griffe.size) return;
  const laeuft = !!o?.spielt && o.klingtTick != null && o.klingt != null, muster = laeuft ? o.klingt : o?.musterId;
  const ppq = o?.ppq || p.ppq || 960, beat = laeuft ? o.klingtTick / ppq : 0;
  const lage = {laeuft, beat, kicks: kicksVon(p, muster), kurve: kurveVon(p), schlagMs: 60000 / bpm(p)};
  let weiter = false;
  for (const g of griffe) if (g.sichtbar && g.male) weiter = g.male(lage) || weiter;
  if (laeuft && weiter) wach();
}

// ── Fassung 1: die Leiste unter der Gerätefront ───────────────────────────────────

/** Welche Geräte ihre Leiste offen haben; gilt für die Sitzung. */
const offen = new Set();

function geraetLeiste(ziel, kontext) {
  if (!studio && kontext.schreibweg) wuerfeAnschliessen({schreibweg: kontext.schreibweg, sende: kontext.sende, ort: kontext.ort});
  const kennung = kontext.geraet.id, wurzel = baue('div', 'wurf-leiste'); wurzel.id = `wurf-leiste-${++zaehler}`;
  wurzel.setAttribute('role', 'group'); wurzel.setAttribute('aria-label', 'Pumpen und Würfe'); wurzel.hidden = true;
  const geraet = () => geraeteListe(projekt()).find(g => g.id === kennung) ?? kontext.geraet;
  const spuren = () => { const da = new Set(projekt()?.tracks?.map(t => t.id)); return (geraet().rollen ?? []).map(r => r.spur).filter(id => da.has(id)); };
  let farbe = null, eigen = null, tiefe = 0, meldeUhr = 0, neuMalen = true;
  const g = {
    element: wurzel, sichtbar: false, tasten: {},
    // Ein Trommelgerät wirft und pumpt alles außer der Kick; eine einzelne Trommel hat ihre Griffe im Raster.
    ziele: art => { const ids = spuren(); return art === 'duckDb' || ids.length > 1 ? ohneKick(projekt(), ids) : ids; },
    name: () => geraet().name,
    melde(satz) { meldung.textContent = satz; meldung.hidden = !satz; clearTimeout(meldeUhr); if (satz) meldeUhr = setTimeout(() => { meldung.hidden = true; }, 5000); },
  };
  // Der Chip im Fuß: zeigt die Tiefe, ziehen stellt sie, ein Klick öffnet die Leiste.
  const chip = baue('button', 'wurf-chip'), chipKurve = kurvenSvg(26, 12), chipWert = baue('span', 'wurf-chip-wert');
  chip.type = 'button'; chip.setAttribute('aria-controls', wurzel.id); chip.append(chipKurve.svg, chipWert);
  const fuss = ziel.closest?.('[data-geraet-fenster]')?.querySelector('.geraet-fuss'), vorn = fuss?.firstElementChild;
  if (vorn) vorn.after(chip); else ziel.append(chip);

  const pumpe = baue('div', 'wurf-pumpe'), canvas = baue('canvas', 'wurf-bild'), zahl = baue('output', 'wurf-zahl');
  canvas.setAttribute('aria-hidden', 'true'); pumpe.append(canvas, zahl); pumpeRuesten(pumpe); g.pumpe = chip;
  const f = flaeche(canvas);
  const zug = pumpZug(g, w => { tiefe = w; zahlSetzen(); neuMalen = true; wach(); });
  pumpeBedienen(pumpe, zug, 110); pumpeBedienen(chip, {...zug, schalte: () => { oeffnen(!offen.has(kennung)); kontext.neuMessen?.(); }}, 110);
  const zahlSetzen = () => {
    const t = tiefe > 0 ? `−${auf(tiefe, tiefe < 10 ? 1 : 0).toLocaleString('de-DE')} dB` : 'aus';
    if (zahl.textContent !== t) zahl.textContent = t;
    const c = tiefe > 0 ? t : 'Pumpen'; if (chipWert.textContent !== c) chipWert.textContent = c;
    chip.dataset.an = String(tiefe > 0);
  };
  const formen = baue('div', 'wurf-formen'), formKnoepfe = new Map();
  formen.setAttribute('role', 'group'); formen.setAttribute('aria-label', 'Form des Pumpens, gilt für alle Spuren');
  for (const form of FORMEN) {
    const k = baue('button', 'wurf-form'), w = formWerte(form, 135), bildchen = kurvenSvg(26, 14); k.type = 'button';
    bildchen.stelle({attackMs: w['duck.attackMs'], holdMs: w['duck.holdMs'], releaseMs: w['duck.releaseMs'], curve: w['duck.curve']}, 60000 / 135, 24);
    k.title = `${form.satz}. Gilt für alle Spuren.`; k.setAttribute('aria-label', `Form ${form.name}`);
    k.append(bildchen.svg); k.addEventListener('click', () => { formSetzen(g, form); g.stelle(); }); formen.append(k); formKnoepfe.set(form.id, k);
  }
  const tasten = baue('div', 'wurf-tasten');
  for (const art of Object.keys(WUERFE)) { const k = wurfTaste(g, art, false); g.tasten[art] = k; tasten.append(k); }
  const meldung = baue('p', 'wurf-meldung'); meldung.setAttribute('role', 'alert'); meldung.hidden = true;
  wurzel.append(pumpe, formen, tasten, meldung); ziel.append(wurzel);
  function oeffnen(an) {
    if (an) offen.add(kennung); else offen.delete(kennung);
    wurzel.hidden = !an; g.sichtbar = an; chip.setAttribute('aria-expanded', String(an));
    if (an) { neuMalen = true; g.stelle(); wach(); }
  }

  g.stelle = () => {
    const p = projekt(), name = g.name(), ids = g.ziele('duckDb'), grund = pumpGrund(p, ids);
    if (!zug.offen) tiefe = grund ? 0 : zug.tief();
    zahlSetzen(); pumpeWerte(pumpe, tiefe, grund, name);
    chip.title = grund ?? 'Pumpen und Würfe: Klick öffnet, nach unten ziehen lässt den Klang bei jeder Kick tiefer einsinken';
    chip.setAttribute('aria-label', `${name}: Pumpen und Würfe, ${tiefe > 0 ? `${auf(tiefe, 1).toLocaleString('de-DE')} Dezibel` : 'aus'}`);
    eigen = p ? kurveFuer(p, ids) : null;
    if (p) chipKurve.stelle(eigen, 60000 / bpm(p), tiefe || PUMPEN_AN_DB);
    neuMalen = true;
    if (!g.sichtbar) return;
    const jetzt = p ? formVon(kurveVon(p), bpm(p)) : null;
    for (const [id, k] of formKnoepfe) { k.setAttribute('aria-pressed', String(id === jetzt)); k.disabled = !!grund; }
    for (const art of Object.keys(WUERFE)) {
      const k = g.tasten[art], z = g.ziele(art), da = !!p && z.length > 0; tasteBeschriften(k, art, name); k.disabled = !da;
      const w = da ? Math.max(0, ...grundwerte(p, art, z).values()) : 0;
      k.style.setProperty('--grund', String(art === 'duckDb' ? w / TIEFE_MAX : w));
    }
  };
  // Im Stand steht das Bild: gemalt wird nur, wenn sich etwas geändert hat.
  g.male = lage => {
    if (!f.messen() || (!lage.laeuft && !neuMalen && !f.neu)) return true;
    farbe ??= farbeLesen(wurzel, '--wurf-licht'); f.neu = neuMalen = false; pumpeMalen(f, farbe, {...lage, kurve: eigen ?? lage.kurve, tiefe}); return true;
  };
  g.wurf = (w, an) => { if (schluessel(w.art, g.ziele(w.art)) === w.k) tasteZeigen(g.tasten[w.art], w, an); };
  const h = einhaengen(g, () => { zug.zerstoere(); chip.remove(); });
  chip.addEventListener('pointerenter', () => { unterZeiger = g; }); chip.addEventListener('pointerleave', () => { if (unterZeiger === g) unterZeiger = null; });
  oeffnen(offen.has(kennung));
  return h;
}
let zaehler = 0;
/** Eine kleine Kurve: ein Schlag, von der Kick bis kurz vor die nächste. */
function kurvenSvg(b, h) {
  const NS = 'http://www.w3.org/2000/svg', svg = document.createElementNS(NS, 'svg'), pfad = document.createElementNS(NS, 'path');
  svg.setAttribute('viewBox', `0 0 ${b} ${h}`); svg.setAttribute('width', String(b)); svg.setAttribute('height', String(h)); svg.setAttribute('aria-hidden', 'true'); svg.append(pfad);
  let marke = '';
  return {svg, stelle(kurve, schlagMs, tiefe) {
    const m = `${Math.round(tiefe * 2)}|${Object.values(kurve).join()}|${Math.round(schlagMs)}`; if (m === marke) return; marke = m;
    const n = 20, ab = b * 0.16; let d = 'M1 1.5';
    for (let i = 0; i <= n; i++) {
      const db = -20 * Math.log10(Math.max(1e-6, pumpKurve(kurve, tiefe, i / n * 0.98 * schlagMs + kurve.attackMs)));
      d += `L${(ab + (b - 1 - ab) * i / n).toFixed(1)} ${(1.5 + (h - 3) * Math.min(1, db / 24)).toFixed(1)}`;
    }
    pfad.setAttribute('d', d);
  }};
}

// ── Fassung 2: drei Griffe im Zeilenkopf ─────────────────────────────────────────

/**
 * Pumpen, Echo und Raum für eine Spur, 22 px hoch, für den Kopf einer Rasterzeile. Zu sehen sind sie nur an der Zeile
 * unter dem Zeiger und an der gewählten; mit dem Zeiger über dem Kopf gelten auch die Tasten Y, X und C dieser Spur.
 * @param {HTMLElement} ziel wohin die Griffe kommen
 * @param {number|string} stimme Nummer der Spur ab 0 oder ihre Kennung
 * @param {{wuerfe?: boolean}} [o] `wuerfe: false` lässt Echo und Raum weg (26 statt 74 px breit)
 * @returns {{element: HTMLElement, stelle: () => void, weg: () => void}}
 */
export function spurGriffe(ziel, stimme, {wuerfe: mitWuerfen = true} = {}) {
  const wurzel = baue('span', 'wurf-kopf'); wurzel.setAttribute('role', 'group');
  const id = () => typeof stimme === 'string' ? stimme : spurenVon(projekt(), besitzer())[stimme]?.id ?? null;
  const ids = () => { const x = id(); return x ? [x] : []; };
  const g = {element: wurzel, sichtbar: false, zeile: true, tasten: {}, ziele: art => art === 'duckDb' ? ohneKick(projekt(), ids()) : ids(),
    name: () => spurName(projekt(), id()), melde: satz => { blase.zeige({bild: 'pumpen', name: g.name(), wert: satz, anker: wurzel}); blase.weg(3000); }};
  if (mitWuerfen) for (const art of ['delay', 'raum']) { const k = wurfTaste(g, art, true); k.tabIndex = -1; g.tasten[art] = k; wurzel.append(k); }
  const pumpe = baue('span', 'wurf-mini'), kurve = kurvenSvg(24, 14); pumpeRuesten(pumpe); pumpe.tabIndex = -1; pumpe.append(kurve.svg);
  g.pumpe = pumpe; g.tasten.duckDb = pumpe; wurzel.append(pumpe); ziel.append(wurzel);
  const zeichne = w => { const p = projekt(); if (p) kurve.stelle(kurveFuer(p, g.ziele('duckDb')), 60000 / bpm(p), w || PUMPEN_AN_DB); pumpe.dataset.an = String(w > 0); };
  const zug = pumpZug(g, zeichne);
  pumpeBedienen(pumpe, zug, 90);
  g.stelle = () => {
    const p = projekt(), name = g.name(), grund = pumpGrund(p, g.ziele('duckDb')), tiefe = grund ? 0 : zug.wert;
    wurzel.setAttribute('aria-label', `${name}: Pumpen und Würfe`);
    zeichne(tiefe); pumpeWerte(pumpe, tiefe, grund, name);
    if (mitWuerfen) for (const art of ['delay', 'raum']) {
      const k = g.tasten[art]; tasteBeschriften(k, art, name); k.disabled = !p || !ids().length;
      k.style.setProperty('--grund', String(p ? Math.max(0, ...grundwerte(p, art, ids()).values()) : 0));
    }
  };
  g.wurf = (w, an) => { if (schluessel(w.art, g.ziele(w.art)) === w.k) tasteZeigen(g.tasten[w.art], w, an); };
  const h = einhaengen(g, () => zug.zerstoere());
  // Der ganze Zeilenkopf zählt als Griff für die Tasten: zeigen und Y halten. Die Schritte nicht, dort ist X der Akzent.
  ziel.addEventListener('pointerenter', () => { unterZeiger = g; }); ziel.addEventListener('pointerleave', () => { if (unterZeiger === g) unterZeiger = null; });
  return {element: wurzel, stelle: g.stelle, weg: h.weg};
}

function einhaengen(g, beiWeg) {
  g.element._wurfGriff = g; griffe.add(g);
  g.element.addEventListener('pointerenter', () => { unterZeiger = g; }); g.element.addEventListener('pointerleave', () => { if (unterZeiger === g) unterZeiger = null; });
  g.stelle();
  g.weg = () => {
    if (!griffe.delete(g)) return;
    for (const w of [...wuerfe.values()]) if (w.gehalten && !w.taste && schluessel(w.art, g.ziele(w.art)) === w.k) wurfEndet(w);
    if (unterZeiger === g) unterZeiger = null; beiWeg?.(); g.element.remove();
  };
  return {weg: g.weg};
}

// ── Tasten Y, X, C (untere Reihe links; gemeint ist der Platz, nicht der Buchstabe) ────────────────────

let unterZeiger = null, tasteHaelt = null, tasteY = null;
/** Schreibt gerade jemand, oder spielt die Tastatur Töne? */
function tastaturBelegt(e) {
  const z = e.target?.closest ? e.target : document.activeElement;
  if (z?.closest?.('input:not([type="range"]):not([type="checkbox"]):not([type="radio"]), textarea, select, [contenteditable=""], [contenteditable="true"], [role="menu"]')) return true;
  return !!z?.closest?.('#seq-klaviatur-huelle') || !!document.querySelector('[data-tastenklaviatur="an"]');
}
/** Wem die Taste gilt: der Fassung unter dem Zeiger, dem Gerätefenster mit dem Fokus, sonst der gewählten Spur. */
function tastenZiel(art) {
  if (unterZeiger) return {ids: unterZeiger.ziele(art), name: unterZeiger.name()};
  const fenster = document.activeElement?.closest?.('[data-geraet-fenster]');
  if (fenster) for (const g of griffe) if (fenster.contains(g.element)) return {ids: g.ziele(art), name: g.name()};
  const p = projekt(), s = spurenVon(p, besitzer())[studio?.stimme?.() ?? -1];
  if (!s) return null;
  return {ids: art === 'duckDb' ? ohneKick(p, [s.id]) : [s.id], name: s.name};
}
/** Über einem Griff gilt die Taste immer (Fangphase); sonst gehen Piano Roll und Schrittfeld vor: X ist dort der Akzent. */
function tasteRunter(e) {
  const def = NACH_TASTE.get(e.code);
  if (!def || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || !studio || tastaturBelegt(e)) return;
  if (studio.karte && !studio.karte.getClientRects().length) return;
  if (tasteHaelt?.def === def) { e.preventDefault(); return; }
  if (e.repeat) return;
  const z = tastenZiel(def.art); if (!z?.ids.length) return;
  e.preventDefault(); if (unterZeiger) e.stopImmediatePropagation();
  if (tasteHaelt) wurfLos(tasteHaelt.w, e.timeStamp);
  const w = wurfBeginnt(def.art, z.ids, z.name, e.timeStamp); if (w) { tasteHaelt = {def, w}; tasteY = null; }
}
function einrichten() {
  const fenster = globalThis.window; if (!fenster?.addEventListener) return;
  fenster.addEventListener('keydown', e => { if (unterZeiger) tasteRunter(e); if (e.key === 'Escape' && wuerfe.size) { alleLos(); e.preventDefault(); e.stopPropagation(); } }, true);
  fenster.addEventListener('keydown', e => { if (!e.defaultPrevented) tasteRunter(e); });
  fenster.addEventListener('keyup', e => { if (tasteHaelt?.def.code === e.code) { const w = tasteHaelt.w; tasteHaelt = null; wurfLos(w, e.timeStamp); } }, true);
  fenster.addEventListener('pointermove', e => {
    if (!tasteHaelt?.w.gehalten) return;
    if (tasteY !== null && e.clientY !== tasteY && e.buttons === 0) wurfDosiert(tasteHaelt.w, e.clientY - tasteY);
    tasteY = e.clientY;
  }, {passive: true});
  fenster.addEventListener('blur', alleLos); fenster.addEventListener('pagehide', alleLos);
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') alleLos(); });
  // Eine andere Spur gewählt? Die Leisten der Trommelgeräte folgen ihr.
  let gesehen = null;
  document.addEventListener('click', () => requestAnimationFrame(() => { const s = studio?.stimme?.(); if (s !== gesehen) { gesehen = s; auffrischen(); } }), {passive: true});
  // Die Engine behält den letzten Live-Wert, wenn die Leitung reißt: Nach dem Wiederkommen geht alles auf den Projektstand.
  beobachteEreignisse(ereignis => {
    if (ereignis?.type !== 'hello') return false;
    setTimeout(() => { alleLos(); for (const w of verpasst.values()) w.zug.endeSenden(null); verpasst.clear(); }, 0);
    return false;
  });
  // Auf jeder Tastatur steht der Buchstabe da, der wirklich auf der Taste ist.
  void navigator.keyboard?.getLayoutMap?.().then(karte => {
    for (const w of Object.values(WUERFE)) { const z = karte.get(w.code); if (z) zeichen.set(w.art, z.toUpperCase()); }
    for (const g of griffe) for (const [art, k] of Object.entries(g.tasten)) { const c = k.querySelector?.('.wurf-kuerzel'); if (c) c.textContent = zeichen.get(art); }
    auffrischen();
  }).catch(() => {});
}
if (typeof document !== 'undefined') einrichten();

zubehoerAnmelden({id: 'wuerfe', reihe: 20, bauen: geraetLeiste});
