// Die Bahn „Chance“ unter den Noten: je Note eine Säule, so hoch wie ihre Chance, und darunter auf Glas die nächsten vier
// Runden. Gefüllt klingt, gestrichelt fällt aus.
import { symbol } from './symbole.js';
import { ziehe } from './ziehen.js';
import { legeWort } from './leinwand-wort.js';
import { laeufer } from './leichte-anzeige.js';
import { leseFarben, rastVon, zeichneZeitraster } from './rolle-zeichner.js';
import { BILD_SCHRITT, ART_GEIST, ART_GEWAEHLT, pxJeTick, saeulenBreite, saeulenTreffer, tickAusX, xAusTick } from './rolle-kern.js';
import { streicheAnschlag, strichNoten } from './rolle-gesten.js';
import { seqBesitzer } from './seq-projekt.js';
import { seqFreiePlaetze, seqMusterKopieren } from './seq-musterwerkzeuge.js';
import { seqSperrHinweis } from './seq-sperrhinweis.js';
import { glasFarbe } from './seq-fahrt-modell.js';
import { RUNDEN_WAHL, SICHER, chanceAendern, chanceVon, festeRunde, hatZufall, neueSaat, rundeAendern, rundeText, trifft } from './noten-wurf.js';

/** Höhen der beiden Bilder und einer Rundenzeile; das Stilblatt nennt dieselben. */
const SAEULEN_PX = 44, ZEILE_PX = 12, RAND_PX = 3, RUNDEN = 4, GLAS_PX = RUNDEN * ZEILE_PX + 2 * RAND_PX;
const RAUM_PX = SAEULEN_PX - 5;
const SCHRIFT = '600 11px "Bahnschrift", "Segoe UI Variable Text", "Segoe UI", sans-serif';
/** Ein Zug rastet auf ganze Fünfer, Alt lässt frei; die Pfeiltasten gehen in Einern. */
const RAST = 5;

/**
 * Das Projekt mit einer Runde des Musters auf Platz `von` als festem Muster auf Platz `ziel`: nur, was in ihr klingt, ohne
 * Zufall, sonst eine vollständige Kopie. Die Quelle bleibt.
 */
export function rundeAlsMuster(projekt, adresse, von, ziel, runde) {
  const quelle = seqBesitzer(projekt, adresse).muster[von];
  if (!quelle || !seqFreiePlaetze(projekt, adresse, von).includes(ziel)) return null;
  // Gewürfelt wird mit den Kennungen der Quelle; die Kopie bekommt neue.
  const mit = noten => m => (m.id === quelle.id ? {...m, notes: noten} : m);
  const p = {...projekt, patterns: projekt.patterns.map(mit(festeRunde(quelle.notes, quelle.groove?.seed ?? 0, runde)))};
  seqMusterKopieren(p, adresse, von, ziel, 'vollstaendig');
  const neu = seqBesitzer(p, adresse).muster[ziel].id;
  return {...p, patterns: p.patterns.map(mit(quelle.notes)).map(m => (m.id === neu ? {...m, name: `${quelle.name} Runde ${runde + 1}`} : m))};
}

/**
 * @param {object} w der Wirt (`seq-notenraster.js`): `rolle`; `frei()` (nichts gesperrt, keine Geste), `geste(an)`; `muster()`,
 *   `spurId()`, `ppq()`, `laenge()`; `gewaehlt()`, `eigene()` (Noten der bearbeiteten Spur); `schreibe({weg, setzen}, text)`,
 *   `melde(text)`; `unten()` (Höhe des Werts an der Hand); `fahrten` (die Quelle des Studios, `null` ohne eigenes Muster).
 */
export function erstelleChanceBahn(w) {
  const {rolle, fahrten} = w;
  const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});
  const taste = (klasse, wort, zeichen, tat) => {
    const k = el('button', `seq-chance-taste ${klasse}`); k.type = 'button';
    if (zeichen) k.append(symbol(zeichen, 16));
    k.append(el('span', '', wort)); k.addEventListener('click', tat);
    return k;
  };
  const wurzel = el('div', 'seq-chance'); wurzel.hidden = true;

  // ── Leiste: in welcher Runde, neuer Wurf, Runde behalten ──
  const leiste = el('div', 'seq-chance-leiste'), wahl = el('div', 'seq-chance-wahl');
  wahl.setAttribute('role', 'group'); wahl.setAttribute('aria-label', 'In welcher Runde die gewählten Noten klingen');
  const wahlTasten = RUNDEN_WAHL.map(r => {
    const k = taste('', r ? r.join(':') : 'jede Runde', null, () => {
      if (!w.frei()) return;
      const setzen = rundeAendern(w.gewaehlt(), r);
      if (setzen.length) void w.schreibe({weg: [], setzen}, r ? `Klingt in Runde ${r[0]} von ${r[1]}` : 'Klingt in jeder Runde');
    });
    k.dataset.runde = r ? r.join(':') : '';
    k.setAttribute('aria-label', r ? `Nur in Runde ${r[0]} von je ${r[1]}` : 'In jeder Runde');
    wahl.append(k); return k;
  });
  const wurf = taste('', 'Neuer Wurf', 'chance', () => { void wuerfle(); });
  const behalten = taste('', 'Runde 1 behalten', 'nadelfest', () => { void behalte(); }), behaltenWort = behalten.querySelector('span');
  const taten = el('div', 'seq-chance-taten'); taten.append(wurf, behalten); taten.hidden = !fahrten?.dokument;
  leiste.append(wahl, taten);

  // ── Säulen ──
  const titel = el('div', 'seq-chance-titel'), zahl = el('b', 'seq-velocity-zahl');
  titel.title = 'Chance: Ziehen hebt, quer malt, Umschalt zieht gerade'; titel.append(symbol('chance', 16), zahl);
  const bahn = el('div', 'seq-chance-bahn');
  bahn.tabIndex = 0; bahn.setAttribute('role', 'slider'); bahn.setAttribute('aria-valuemin', '1'); bahn.setAttribute('aria-valuemax', String(SICHER));
  bahn.setAttribute('aria-orientation', 'vertical'); bahn.setAttribute('aria-label', 'Chance der gewählten Noten in Prozent');
  const saeulen = el('canvas', 'seq-velocity-leinwand'); saeulen.setAttribute('aria-hidden', 'true'); bahn.append(saeulen);

  // ── Vier Runden ──
  const nummern = el('div', 'seq-chance-nummern'); nummern.setAttribute('aria-hidden', 'true');
  const ziffern = Array.from({length: RUNDEN}, () => { const z = el('span', ''); nummern.append(z); return z; });
  const glas = el('div', 'seq-chance-glas'), rundenbild = el('canvas', 'seq-velocity-leinwand'), kopf = el('div', 'seq-chance-kopf');
  rundenbild.setAttribute('aria-hidden', 'true'); kopf.setAttribute('aria-hidden', 'true'); kopf.hidden = true;
  glas.tabIndex = fahrten?.dokument ? 0 : -1; glas.setAttribute('role', 'spinbutton'); glas.setAttribute('aria-label', 'Runde zum Behalten');
  glas.setAttribute('aria-valuemin', '1'); glas.setAttribute('aria-valuenow', '1'); glas.append(rundenbild, kopf);
  const kopfLauf = laeufer(kopf);
  wurzel.append(leiste, titel, bahn, nummern, glas);

  let bild = null, farben = null, thema = '', laufRunde = null, block = 0, gemerkt = null, kopfTick = null, taetig = false, musterId = null;
  /** Was die Taste nach dem Behalten kurz sagt: wo die Runde jetzt steht. */
  let erledigt = '', erledigtUhr = 0;
  const saat = () => w.muster()?.groove?.seed ?? 0;
  /** Welche Runde „behalten“ meint: die angeklickte, sonst die laufende, im Stand die erste. */
  const zielRunde = () => gemerkt ?? laufRunde ?? 0;

  function lieseFarben() {
    const jetzt = document.documentElement.dataset.thema ?? '';
    if (farben && thema === jetzt) return farben;
    thema = jetzt;
    const stil = getComputedStyle(wurzel), f = (name, sonst) => stil.getPropertyValue(name).trim() || sonst;
    farben = {...leseFarben(wurzel), glas: f('--display', '#0c0c0b'), knochen: f('--display-signal', '#d8d2c3'), klang: f('--rolle-glasfarbe', f('--display-signal', '#d8d2c3'))};
    return farben;
  }
  function passe(leinwand, breite, hoehe) {
    const d = window.devicePixelRatio || 1, b = Math.round(breite * d), h = Math.round(hoehe * d);
    if (leinwand.width !== b || leinwand.height !== h) {
      leinwand.width = b; leinwand.height = h; leinwand.style.width = `${b / d}px`; leinwand.style.height = `${h / d}px`;
    }
    const g = leinwand.getContext('2d');
    g.setTransform(d, 0, 0, d, 0, 0); g.clearRect(0, 0, breite, hoehe);
    return g;
  }
  /** Wem die Bahn gilt: den Noten der gezeigten Stimme und dem, was gewählt ist. */
  function eigen() {
    const zeile = rolle.ansicht() === 'trommel' ? rolle.zeileVon(w.spurId()) : null;
    return (daten, o) => daten[o + 6] === ART_GEWAEHLT || (daten[o + 6] !== ART_GEIST && (zeile === null || daten[o + 5] === zeile));
  }
  const kopfY = chance => SAEULEN_PX - chance / SICHER * RAUM_PX;

  function zeichneSaeulen() {
    const {sicht, noten: {anzahl, daten}} = bild, f = lieseFarben(), g = passe(saeulen, sicht.breite, SAEULEN_PX), meins = eigen();
    zeichneZeitraster(g, bild, f, 0, SAEULEN_PX, window.devicePixelRatio || 1);
    g.globalAlpha = f.hell ? 0.16 : 0.13; g.fillStyle = f.schrift; g.fillRect(0, Math.round(kopfY(50)), sicht.breite, 1); g.globalAlpha = 1;
    const rast = rastVon(window.devicePixelRatio || 1), b = saeulenBreite(sicht, window.devicePixelRatio || 1), beginne = [], worte = [];
    // Was immer klingt, steht blass; was ausfallen kann, voll in der Farbe der Spur, Gewähltes in Signal. Eine Füllung je Schicht.
    for (const [gewaehlt, offen] of [[false, false], [false, true], [true, false], [true, true]]) {
      const farbe = gewaehlt ? f.signal : f.spur, saeule = new Path2D(), kante = new Path2D(), fahne = new Path2D();
      for (let k = 0; k < anzahl; k++) {
        const o = k * BILD_SCHRITT, chance = daten[o + 11], runde = daten[o + 12];
        if (!meins(daten, o) || (daten[o + 6] === ART_GEWAEHLT) !== gewaehlt || (chance < SICHER || runde > 0) !== offen) continue;
        const x = daten[o], y = rast(kopfY(chance));
        saeule.rect(x, y, b, SAEULEN_PX - y); kante.rect(x, y, b, rast(2));
        if (daten[o + 2] > b + 7) fahne.rect(x + b, y, daten[o + 2] - b, rast(1));
        beginne.push(x);
        if (offen) worte.push({x: x + b + 3, y: Math.max(10, Math.min(SAEULEN_PX - 4, y + 9)), text: [runde ? `${runde >> 4}:${runde & 15}` : '', chance < SICHER ? String(chance) : ''].filter(Boolean).join(' ')});
      }
      g.fillStyle = farbe; g.globalAlpha = offen ? 1 : gewaehlt ? 0.5 : 0.26; g.fill(saeule);
      g.globalAlpha = offen ? 0.55 : 0.35; g.fill(fahne);
      g.fillStyle = (gewaehlt ? f.signalKante : f.spurKante) ?? farbe; g.globalAlpha = offen ? 1 : 0.45; g.fill(kante);
    }
    g.globalAlpha = 1;
    // Der Wert steht neben der Säule, wo bis zur nächsten Platz für ihn ist.
    beginne.sort((p, q) => p - q); worte.sort((p, q) => p.x - q.x);
    let bis = -Infinity, i = 0;
    for (const {x, y, text} of worte) {
      const ende = x + text.length * 6 + 1;
      while (i < beginne.length && beginne[i] < x) i++;
      if (x < bis || (i < beginne.length && beginne[i] < ende)) continue;
      legeWort(g, SCHRIFT, text, x, y, f.schrift, 'left', 'alphabetic'); bis = ende;
    }
  }

  function zeichneRunden() {
    const {sicht, noten: {anzahl, daten, ids}} = bild, f = lieseFarben(), g = passe(rundenbild, sicht.breite, GLAS_PX), meins = eigen(), s = saat();
    g.fillStyle = f.glas; g.fillRect(0, 0, sicht.breite, GLAS_PX);
    zeichneZeitraster(g, bild, {schrift: f.knochen, hell: false}, 0, GLAS_PX, window.devicePixelRatio || 1);
    const hier = laufRunde === null ? -1 : laufRunde - block, ziel = zielRunde() - block;
    if (hier >= 0 && hier < RUNDEN) { g.globalAlpha = 0.1; g.fillStyle = f.knochen; g.fillRect(0, RAND_PX + hier * ZEILE_PX, sicht.breite, ZEILE_PX); }
    const immer = new Path2D(), voll = new Path2D(), dran = new Path2D(), leer = new Path2D();
    for (let k = 0; k < anzahl; k++) {
      const o = k * BILD_SCHRITT;
      if (!meins(daten, o)) continue;
      const chance = daten[o + 11], runde = daten[o + 12], offen = chance < SICHER || runde > 0, x = daten[o] + 1, b = Math.max(3, daten[o + 2] - 2);
      for (let r = 0; r < RUNDEN; r++) {
        const y = RAND_PX + r * ZEILE_PX + 2, h = ZEILE_PX - 4;
        if (!offen) immer.rect(x, y, b, h);
        else if (trifft(ids[k], chance, runde >> 4 || 1, runde & 15 || 1, s, block + r)) (r === hier || hier < 0 ? dran : voll).rect(x, y, b, h);
        else if (b >= 7) leer.rect(x + 0.5, y + 0.5, b - 1, h - 1);
        else leer.rect(x + 0.5, y + h - 1.5, b - 1, 0.01);
      }
    }
    g.fillStyle = f.klang; g.globalAlpha = 0.34; g.fill(immer);
    g.globalAlpha = 0.62; g.fill(voll); g.globalAlpha = 1; g.fill(dran);
    g.strokeStyle = f.klang; g.lineWidth = 1; g.setLineDash([2, 2]); g.globalAlpha = 0.6; g.stroke(leer); g.setLineDash([]);
    // Die gemerkte Runde trägt oben und unten eine feine Kante: Sie wird behalten.
    if (gemerkt !== null && ziel >= 0 && ziel < RUNDEN) {
      g.globalAlpha = 0.8; g.fillStyle = f.knochen;
      for (const y of [RAND_PX + ziel * ZEILE_PX, RAND_PX + (ziel + 1) * ZEILE_PX - 1]) g.fillRect(0, y, sicht.breite, 1);
    }
    g.globalAlpha = 1;
  }

  /** Nummern, Ziel und Taten; nur was sich geändert hat. */
  function beschrifte() {
    ziffern.forEach((z, r) => {
      const text = String(block + r + 1), jetzt = String(block + r === laufRunde), ziel = String(block + r === gemerkt);
      if (z.textContent !== text) z.textContent = text;
      if (z.dataset.jetzt !== jetzt) z.dataset.jetzt = jetzt;
      if (z.dataset.ziel !== ziel) z.dataset.ziel = ziel;
    });
    const nr = String(zielRunde() + 1), wort = erledigt || `Runde ${nr} behalten`;
    if (behaltenWort.textContent !== wort) behaltenWort.textContent = wort;
    if (glas.getAttribute('aria-valuenow') !== nr) glas.setAttribute('aria-valuenow', nr);
  }
  function setzeKopf() {
    const s = rolle.sicht(), x = s && kopfTick !== null && laufRunde !== null ? xAusTick(s, w.ppq(), kopfTick) : NaN, an = x >= 0 && x <= s.breite;
    if (kopf.hidden === an) kopf.hidden = !an;
    if (!an) { kopfLauf.halte(); return; }
    const oben = `${RAND_PX + (laufRunde - block) * ZEILE_PX}px`;
    if (kopf.style.top !== oben) kopf.style.top = oben;
    kopfLauf.setze(x);
  }

  // ── Taten ──
  async function tue(tat) {
    if (taetig || !w.frei()) return;
    taetig = true; stelle();
    try { await tat(); } catch (e) { w.melde(e.message); } finally { taetig = false; stelle(); }
  }
  const wuerfle = () => tue(async () => {
    const id = fahrten.musterId(), neu = neueSaat(); if (!id) return;
    const fertig = fahrten.schreibe({tat: 'musterWurf', ziel: {muster: id}, geltung: 'quelle', saat: neu},
      p => ({...p, patterns: p.patterns.map(m => (m.id === id ? {...m, groove: {...m.groove, seed: neu}} : m))}));
    w.melde('Neu gewürfelt'); rolle.neuZeichnen();
    await fertig;
  });
  const behalte = () => tue(async () => {
    const p = fahrten.projekt(), adresse = fahrten.adresse(), id = fahrten.musterId(), runde = zielRunde(); if (!p || !id) return;
    const von = seqBesitzer(p, adresse).muster.findIndex(m => m.id === id), ziel = seqFreiePlaetze(p, adresse, von)[0];
    if (ziel === undefined) throw Error('Alle acht Muster sind belegt. Zuerst eines leeren, dann behalten.');
    await fahrten.dokument(q => rundeAlsMuster(q, adresse, von, ziel, runde));
    w.melde(`Runde ${runde + 1} steht fest auf Muster ${ziel + 1}`);
    erledigt = `Steht auf Muster ${ziel + 1}`; clearTimeout(erledigtUhr);
    erledigtUhr = setTimeout(() => { erledigt = ''; beschrifte(); }, 4000);
    merke(null);
  });

  /** Eine Taste an oder gesperrt; der Hinweis sagt, was sie tut, oder warum gerade nicht. */
  function sperre(k, an, warum, tut) {
    k.disabled = !an; seqSperrHinweis(k, an ? '' : warum);
    if (an && k.title !== tut) k.title = tut;
  }
  /** Werte und Sperren nach einer geänderten Auswahl oder Quelle. `anker` ist die zuletzt gewählte Note. */
  let auswahl = [], anker = null, wuerfelt = false;
  function stelle(neu = null) {
    if (neu) {
      ({auswahl, anker, wuerfelt} = neu);
      const id = w.muster()?.id ?? null;
      if (id !== musterId) { musterId = id; if (gemerkt !== null) merke(null); }
    }
    const chance = auswahl.length && anker ? chanceVon(anker) : null, text = chance === null ? '' : `${chance} %`;
    if (zahl.textContent !== text) zahl.textContent = text;
    bahn.setAttribute('aria-valuenow', String(chance ?? 0));
    bahn.setAttribute('aria-valuetext', chance === null ? 'keine Note gewählt' : `${chance} Prozent${auswahl.length > 1 ? `, ${auswahl.length} Noten` : ''}`);
    const runden = new Set(auswahl.map(rundeText));
    for (const k of wahlTasten) {
      k.setAttribute('aria-pressed', String(runden.size === 1 && runden.has(k.dataset.runde)));
      sperre(k, auswahl.length > 0, 'Zuerst in der Rolle Noten wählen', k.getAttribute('aria-label'));
    }
    sperre(wurf, wuerfelt && !taetig, wuerfelt ? '' : 'Noch klingt jede Note immer: zuerst eine Säule herunterziehen', 'Andere Noten fallen aus, die Chancen bleiben');
    sperre(behalten, wuerfelt && !taetig, wuerfelt ? '' : 'Noch klingt jede Runde gleich', 'Als festes Muster auf den nächsten freien Platz; dieses würfelt weiter');
  }

  // ── Säulen: heben, malen und Tasten, wie in der Anschlagbahn ──
  let druck = null;
  const wertBei = (rand, e) => {
    const roh = (rand.bottom - e.clientY) / RAUM_PX * SICHER, rast = e.altKey ? 1 : RAST;
    return Math.max(1, Math.min(SICHER, Math.round(roh / rast) * rast));
  };
  const stelleVon = (rand, e) => ({tick: tickAusX(rolle.sicht(), w.ppq(), e.clientX - rand.left), wert: wertBei(rand, e)});
  /** Ab hier malt der Zug: Die Auswahl steht wieder wie vor dem Druck und grenzt ihn ein, wenn er in ihr ansetzt. */
  function beginneStrich(z) {
    const px = pxJeTick(rolle.sicht(), w.ppq());
    rolle.setzeAuswahl(z.vorher, z.vorherAnker);
    z.heben = null;
    z.strich = {noten: strichNoten(w.eigene(), w.gewaehlt(), z.stelle.tick, 24 / px), breit: 8 / px, letzte: z.stelle, werte: new Map(), gerade: false};
  }
  function streiche(z, e) {
    const s = z.strich, stelle = stelleVon(z.rand, e);
    s.gerade = !!e.shiftKey;
    if (s.gerade) s.werte = streicheAnschlag(s.noten, z.stelle, stelle, s.breit);
    else streicheAnschlag(s.noten, s.letzte, stelle, s.breit, s.werte);
    s.letzte = stelle; z.x = e.clientX;
  }
  const aenderung = z => ({weg: [], setzen: z.strich ? chanceAendern(z.strich.noten.filter(n => z.strich.werte.has(n.id)), {werte: z.strich.werte})
    : chanceAendern(z.heben.noten, {d: z.wert - z.heben.basis})});
  function zeige(z) {
    rolle.vorschau(aenderung(z));
    const anzahl = z.heben?.noten.length;
    rolle.hand(`${z.strich ? z.strich.letzte.wert : z.wert} %`, z.strich ? (z.strich.gerade ? 'Gerade' : 'Kurve') : anzahl > 1 ? `${anzahl} Noten` : 'Chance', z.x, w.unten());
  }
  bahn.addEventListener('pointerdown', e => { druck = e.button === 0 && w.frei() ? e : null; }, true);
  ziehe(bahn, {
    aktiv: () => w.frei(), einheit: 1, schwelle: 2,
    lies() {
      const e = druck; druck = null; if (!e || !bild || !rolle.sicht()) return null;
      const rand = bahn.getBoundingClientRect(), id = saeulenTreffer(bild, e.clientX - rand.left, eigen(), window.devicePixelRatio || 1), n = id && rolle.note(id), stelle = stelleVon(rand, e);
      const z = {rand, stelle, wert: stelle.wert, vorher: rolle.auswahl(), vorherAnker: rolle.anker(), x: e.clientX, heben: null, strich: null};
      if (n) {
        if (!rolle.auswahlMenge().has(id)) rolle.setzeAuswahl([id], id);
        z.heben = {noten: w.gewaehlt(), basis: chanceVon(n)};
      } else {
        beginneStrich(z);
        if (!z.strich.noten.length) return null;
      }
      w.geste(true); zeige(z);
      return z;
    },
    bewege(z, dx, dy, e) {
      z.wert = wertBei(z.rand, e);
      if (!z.strich && Math.abs(dx) > 10 && Math.abs(dx) > Math.abs(dy)) beginneStrich(z);
      if (z.strich) streiche(z, e);
      return z;
    },
    vorschau(z, laeuft, info) {
      if (!info?.abgebrochen) { zeige(z); return; }
      rolle.hand(); rolle.vorschau(null); rolle.setzeAuswahl(z.vorher, z.vorherAnker); w.geste(false);
    },
    ablegen(z) {
      rolle.hand(); rolle.vorschau(null); w.geste(false);
      const a = aenderung(z);
      if (a.setzen.length) void w.schreibe(a, 'Chance geändert');
      bahn.focus({preventScroll: true});
    },
  });
  bahn.addEventListener('keydown', e => {
    const d = {ArrowUp: 1, ArrowDown: -1, PageUp: 10, PageDown: -10}[e.key];
    if (!d && e.key !== 'Home' && e.key !== 'End') return;
    e.preventDefault(); e.stopImmediatePropagation();
    if (!w.frei()) return;
    const noten = w.gewaehlt();
    if (!noten.length) { w.melde('Keine Note gewählt – in der Rolle eine Note wählen.'); return; }
    const setzen = chanceAendern(noten, e.key === 'Home' ? {wert: 1} : e.key === 'End' ? {wert: SICHER} : {d});
    if (setzen.length) void w.schreibe({weg: [], setzen}, 'Chance geändert');
  }, true);

  // ── Runde merken: ein Klick auf ihre Zeile, noch einmal nimmt es zurück ──
  function merke(runde) { gemerkt = runde; beschrifte(); if (bild && !wurzel.hidden) zeichneRunden(); }
  if (fahrten?.dokument) {
    glas.addEventListener('pointerdown', e => {
      if (e.button !== 0) return;
      const r = block + Math.max(0, Math.min(RUNDEN - 1, Math.floor((e.clientY - glas.getBoundingClientRect().top - RAND_PX) / ZEILE_PX)));
      merke(gemerkt === r ? null : r);
    });
    glas.addEventListener('keydown', e => {
      const d = {ArrowUp: -1, ArrowDown: 1}[e.key];
      if (!d && e.key !== 'Escape') return;
      if (e.key === 'Escape' && gemerkt === null) return;
      e.preventDefault(); e.stopPropagation();
      merke(d ? Math.max(block, Math.min(block + RUNDEN - 1, zielRunde() + d)) : null);
    });
  }
  beschrifte(); stelle();

  return {
    wurzel, bahn,
    /** `auswahl` und `anker` der Rolle; `wuerfelt`: Irgendeine Note des Musters kann ausfallen. */
    stelle,
    /** Nach jedem Bild der Rolle: dieselben Noten, dieselbe Lage. */
    zeichne(neu) { bild = neu; if (wurzel.hidden) return; zeichneSaeulen(); zeichneRunden(); setzeKopf(); },
    zeige(an) { wurzel.hidden = !an; },
    /** Die Farbe der Spur; auf dem Glas steht sie in ihrer hellen Fassung. */
    farbe(farbe) { wurzel.style.setProperty('--rolle-glasfarbe', glasFarbe(farbe)); farben = null; },
    /** Der Abspielkopf im gezeigten Muster und die wievielte Runde er spielt (ab 0); `null` = es klingt nicht. */
    kopf(tick, runde) {
      kopfTick = tick;
      const neu = tick !== null && Number.isSafeInteger(runde) && runde >= 0 ? runde : null;
      if (neu !== laufRunde) {
        laufRunde = neu;
        const start = Math.floor((neu ?? 0) / RUNDEN) * RUNDEN;
        if (start !== block) { block = start; gemerkt = null; }
        beschrifte();
        if (bild && !wurzel.hidden) zeichneRunden();
      }
      if (!wurzel.hidden) setzeKopf();
    },
    runde: () => laufRunde,
    /** Klingt die Note in der laufenden Runde? Im Stand gilt jede als klingend. */
    klingt: note => laufRunde === null || !hatZufall(note) || trifft(note.id, chanceVon(note), note.runde?.a ?? 1, note.runde?.b ?? 1, saat(), laufRunde),
  };
}
