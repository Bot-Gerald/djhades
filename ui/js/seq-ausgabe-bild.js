// Was gleich hinausgeht, als Bild: das ganze Stück auf einem Glas, jedes Kettenglied so breit, wie es lang ist, jede Note in
// der Farbe ihrer Spur. Stumme Spuren und Pausen fehlen: Was hier nicht steht, klingt in der Datei nicht.
import { musterStriche, spurFarben } from './muster-bild.js';
import { pausenLesen, pausiert } from './seq-ablauf-modell.js';
import { seqBesitzer } from './seq-projekt.js';
import { displayFarbe } from './geraet-fenster.js';
import { schieber, strecker } from './leichte-anzeige.js';
import { folgeBpm } from './muster-tempo.js';

/** Abstände der Zeitmarken in Sekunden, vom feinsten zum gröbsten. */
const ZEITSCHRITTE = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];

/** Die Spuren, die im Export klingen: mit einem Solo nur die Solospuren, sonst alle, die an und nicht stumm sind. */
export function klingendeSpuren(spuren) {
  const an = spuren.filter((s) => s.enabled !== false), solo = an.filter((s) => s.channel?.solo === true);
  return solo.length ? solo : an.filter((s) => s.channel?.mute !== true);
}

/**
 * Ein Durchlauf als Rechnung ohne Leinwand: Glieder mit Anfang und Länge in Takten, Striche in 0 bis 1 über die ganze Länge.
 * `null`, solange kein Projekt bekannt oder die Folge leer ist.
 * @returns {{takte:number, bpm:number, kette:boolean, glieder:{von:number,takte:number,mal:number,nr:number,name:string}[], striche:object[]}|null}
 */
export function ausgabeBild(kontext) {
  const stand = kontext?.stand;
  if (!stand?.projekt) return null;
  const { zustand: z, spuren, muster } = seqBesitzer(stand.projekt, stand.adresse || 'global'), takt = stand.projekt.ppq * 4;
  const kette = !!z.chainEnabled && !!z.chain?.length;
  // Null Durchgänge heißt: Das Glied ist ausgelassen, der Export rechnet es nicht.
  const folge = (kette ? z.chain : [{ patternId: z.playingPatternId }]).flatMap((g) => {
    const platz = muster.findIndex((m) => m.id === g.patternId), mal = g.repeats ?? 1;
    return platz < 0 || mal < 1 ? [] : [{ platz, takte: (muster[platz].length?.tick ?? 0) / takt, mal, name: g.name ?? '', pausen: pausenLesen(g.pauses) }];
  });
  const takte = folge.reduce((n, g) => n + g.takte * g.mal, 0);
  if (!(takte > 0)) return null;
  const farben = spurFarben(stand.projekt, spuren), hoerbar = new Set(klingendeSpuren(spuren).map((s) => s.id));
  for (const id of [...farben.keys()]) if (!hoerbar.has(id)) farben.delete(id);
  const bilder = new Map(), striche = [], glieder = [];
  let von = 0;
  for (const g of folge) {
    if (!bilder.has(g.platz)) bilder.set(g.platz, musterStriche(muster[g.platz], farben, stand.projekt.ppq));
    for (let d = 0; d < g.mal; d += 1) {
      for (const s of bilder.get(g.platz)) {
        if (g.pausen.size && pausiert(g.pausen, s.spur, (d + s.x) * g.takte * takt)) continue;
        striche.push({ ...s, x: (von + (d + s.x) * g.takte) / takte, b: s.b * g.takte / takte });
      }
    }
    glieder.push({ von, takte: g.takte * g.mal, mal: g.mal, nr: g.platz + 1, name: g.name });
    von += g.takte * g.mal;
  }
  return { takte, bpm: folgeBpm(stand.projekt, stand.adresse), kette, glieder, striche };
}

/** Zeitmarken über `sekunden` auf `breite` Pixeln: der feinste Schritt, bei dem jede Marke ihren Platz hat. */
export function zeitmarken(sekunden, breite, platz = 64) {
  if (!(sekunden > 0) || !(breite > 0)) return [];
  const schritt = ZEITSCHRITTE.find((s) => s / sekunden * breite >= platz) ?? ZEITSCHRITTE.at(-1), marken = [];
  for (let s = 0; s < sekunden - schritt * 0.4 || !marken.length; s += schritt) {
    marken.push({ bei: s / sekunden, text: `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}` });
  }
  return marken;
}

/** Das Glas mit Bild, Gliedern, Zeit und Kopf. `zeige(kontext, laeufe)` zeichnet nur, wenn sich etwas geändert hat. */
export function baueAusgabeBild() {
  const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });
  const element = baue('div', 'seq-ausgabe-bild'), oben = baue('div', 'seq-ausgabe-glieder'), feld = baue('div', 'seq-ausgabe-feld');
  const leinwand = baue('canvas', ''), fertig = baue('span', 'seq-ausgabe-fertigteil'), kopf = baue('span', 'seq-ausgabe-kopf'), zeit = baue('div', 'seq-ausgabe-zeit');
  element.setAttribute('role', 'img');
  feld.append(leinwand, fertig, kopf);
  element.append(oben, feld, zeit);
  const schiebe = schieber(kopf), strecke = strecker(fertig);
  let gezeigt = '', stand, bild = null, laeufe = 1, breite = 0, hoehe = 0, anteil = null;

  const lege = (el, von, laenge = null) => { el.style.left = `${von * 100}%`; if (laenge !== null) el.style.width = `${laenge * 100}%`; return el; };

  function zeichne() {
    const g = leinwand.getContext?.('2d');
    if (!g || !breite || !hoehe) return;
    const dichte = Math.min(3, globalThis.devicePixelRatio || 1), stil = getComputedStyle(document.documentElement), toene = new Map();
    const ton = (n) => { if (!toene.has(n)) toene.set(n, stil.getPropertyValue(`--${displayFarbe(n)}`).trim() || '#d8d2c3'); return toene.get(n); };
    leinwand.width = Math.round(breite * dichte); leinwand.height = Math.round(hoehe * dichte);
    if (!bild) return;
    // Ein Durchlauf wird einmal gezeichnet und dann nebeneinandergelegt: Sechzehn Durchläufe kosten soviel wie einer.
    const je = leinwand.width / laeufe, h = leinwand.height, eins = document.createElement('canvas');
    eins.width = Math.max(1, Math.ceil(je)); eins.height = h;
    const c = eins.getContext('2d'), rand = Math.round(4 * dichte), hoch = h - 2 * rand;
    for (const s of bild.striche) {
      // Ein Ton ist hier eine Linie, kein Block: So bleiben die Töne eines Akkords einzeln zu sehen.
      const dick = s.ton ? Math.min(s.h * hoch, 5 * dichte) : s.h * hoch;
      c.globalAlpha = s.staerke; c.fillStyle = ton(s.farbe);
      c.fillRect(s.x * je, rand + Math.round((s.y + s.h / 2) * hoch - dick / 2), Math.max(dichte * 0.75, s.b * je - dichte * 0.5), Math.max(dichte, Math.round(dick)));
    }
    for (let n = 0; n < laeufe; n += 1) g.drawImage(eins, Math.round(n * je), 0);
    // Die Fugen: fein zwischen Gliedern, deutlicher zwischen Durchläufen.
    g.fillStyle = stil.getPropertyValue('--display-schrift').trim() || '#d8d2c3';
    for (let n = 0; n < laeufe; n += 1) {
      for (const [i, t] of bild.glieder.entries()) {
        if (!n && !i) continue;
        g.globalAlpha = i ? 0.16 : 0.34;
        g.fillRect(Math.round((n + t.von / bild.takte) * je), 0, Math.max(1, Math.round(dichte)), h);
      }
    }
    g.globalAlpha = 1;
  }

  function beschrifte() {
    if (!bild) { oben.replaceChildren(); zeit.replaceChildren(); return; }
    const worte = [];
    for (let n = 0; n < laeufe; n += 1) {
      for (const t of bild.glieder) {
        // Unter 20 px steht nichts: Eine halbe Ziffer liest niemand.
        if (t.takte / bild.takte / laeufe * breite < 20) continue;
        const el = lege(baue('span', ''), (n + t.von / bild.takte) / laeufe, t.takte / bild.takte / laeufe);
        el.append(baue('b', '', String(t.nr)), t.name || (t.mal > 1 ? `×${t.mal}` : ''));
        worte.push(el);
      }
    }
    oben.replaceChildren(...worte);
    zeit.replaceChildren(...zeitmarken(bild.takte * laeufe * 240 / bild.bpm, breite).map((m) => lege(baue('span', '', m.text), m.bei)));
  }

  function lauf() {
    const da = anteil !== null;
    if (da !== (element.dataset.rechnet === 'true')) { if (da) element.dataset.rechnet = 'true'; else delete element.dataset.rechnet; }
    if (da && breite) { schiebe(Math.round(anteil * breite)); strecke(anteil); }
  }

  const alles = () => { zeichne(); beschrifte(); lauf(); };
  if (typeof ResizeObserver === 'function') {
    new ResizeObserver((e) => {
      const m = e.at(-1).contentRect, b = Math.round(m.width), h = Math.round(m.height);
      if (b === breite && h === hoehe) return;
      breite = b; hoehe = h; alles();
    }).observe(feld);
  }
  return {
    element,
    /** Zeichnet neu bei anderem Projektstand, anderer Zahl der Durchläufe oder anderem Erscheinungsbild. */
    zeige(kontext, zahl = 1) {
      const neu = kontext?.stand ?? null, schluessel = `${zahl}|${document.documentElement?.dataset?.thema ?? ''}`;
      if (neu === stand && schluessel === gezeigt) return;
      if (neu !== stand) { try { bild = ausgabeBild(kontext); } catch { bild = null; } }
      stand = neu; gezeigt = schluessel; laeufe = Math.max(1, Number(zahl) || 1);
      element.hidden = !bild;
      alles();
    },
    nenne(text) { if (element.getAttribute('aria-label') !== text) element.setAttribute('aria-label', text); },
    /** Wie weit die Engine ist, 0 bis 1; `null` nimmt den Kopf weg. */
    rechnet(wert) { const w = wert === null ? null : Math.max(0, Math.min(1, wert)); if (w !== anteil) { anteil = w; lauf(); } },
  };
}
