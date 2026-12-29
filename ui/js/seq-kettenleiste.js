// Kettenleiste des Studios: die Musterkette als Reihe von Blöcken in der Reiterzeile, an der Stelle des Laufbands. Ein
// Glied ist ein Block, seine Breite ist seine Dauer (Takte × Wiederholungen).
import { symbol } from './symbole.js';
import { strecker } from './leichte-anzeige.js';

export const KETTE_MIN_BREITE = 24;
export const WIEDERHOLUNGEN_MIN = 1;
export const WIEDERHOLUNGEN_MAX = 64;
export const KETTE_MAX_GLIEDER = 64;
/** Ab so vielen Pixeln Bewegung ist ein Druck auf eine Kachel ein Zug, darunter bleibt er der Klick (Musterwahl). */
export const ZUG_SCHWELLE = 6;
const KETTE_VOLL = `Kette voll (${KETTE_MAX_GLIEDER}): zuerst ein Glied löschen`;
/** Abstand zwischen zwei Blöcken in Pixeln. */
const LUECKE = 2;
/** Ab dieser Blockbreite steht „×N“, ab der zweiten das 16-Punkt-Bild des Musters. */
const BREITE_MAL = 40, BREITE_BILD = 64;
/** Was ein Block mindestens braucht: Platz für seine Nummer, dazu für „×N“, sobald er sich wiederholt. */
const bedarf = (g, min) => (min > 0 && g?.wiederholungen > 1 ? Math.max(min, g.wiederholungen > 9 ? 52 : 44) : min);

/** Gültig ist eine ganze Zahl von 1 bis 64: `seqKetteSetzen` weist 0 und 65 ab. */
export function wiederholungGueltig(n) {
  return Number.isInteger(n) && n >= WIEDERHOLUNGEN_MIN && n <= WIEDERHOLUNGEN_MAX;
}

/**
 * Lage der Blöcke in ganzen Pixeln, relativ zur Bahn: Breite nach Takte × Wiederholungen. Passt die Mindestbreite für
 * einen Block nicht, sind alle Blöcke gleich breit (eine Kette aus 1 × 1 und 15 × 64 bleibt so bedienbar). Reicht auch das
 * nicht, bekommt jeder, was er zum Lesen braucht; die Kette ist dann breiter als ihre Bahn und rollt.
 * @param {{takte:number, wiederholungen:number}[]} glieder
 * @param {number} breite Breite der Bahn in Pixeln
 * @returns {{x:number, w:number}[]}
 */
export function kettenLayout(glieder, breite, { min = KETTE_MIN_BREITE, luecke = LUECKE } = {}) {
  const n = Array.isArray(glieder) ? glieder.length : 0;
  if (!n || !(breite > 0)) return [];
  const netto = Math.max(0, breite - luecke * (n - 1));
  const gewichte = glieder.map(g => {
    const t = Number(g?.takte), w = Number(g?.wiederholungen);
    return t > 0 && w > 0 ? t * w : 0;
  });
  const summe = gewichte.reduce((a, b) => a + b, 0);
  const braucht = glieder.map(g => bedarf(g, min)), passt = a => a.every((x, i) => x * netto >= braucht[i]);
  let anteile = summe > 0 ? gewichte.map(w => w / summe) : null;
  if (!anteile || !passt(anteile)) anteile = glieder.map(() => 1 / n);
  const lage = [];
  if (!passt(anteile)) {
    const rest = Math.floor(Math.max(0, netto - braucht.reduce((a, b) => a + b, 0)) / n);
    let x = 0;
    for (const b of braucht) { lage.push({ x, w: b + rest }); x += b + rest + luecke; }
    return lage;
  }
  let bisher = 0;
  for (const [i, a] of anteile.entries()) {
    const x = Math.round(bisher * netto) + luecke * i;
    bisher += a;
    lage.push({ x, w: Math.max(0, Math.round(bisher * netto) + luecke * i - x) });
  }
  return lage;
}

/** Hält eine Lage die Regel von `kettenLayout` ein? Jeder Block ist mindestens `min` breit, oder alle sind gleich
 * breit (± 1 px Rundung). Für Proben und als Kontrolle gegen eine falsche Mindestbreite. */
export function layoutGueltig(lage, { min = KETTE_MIN_BREITE } = {}) {
  if (!Array.isArray(lage) || !lage.length) return true;
  if (lage.every(b => b.w >= min)) return true;
  const w = lage.map(b => b.w);
  return Math.max(...w) - Math.min(...w) <= 1;
}

/** Index, an dem ein neues Glied eingefügt wird, wenn der Zeiger bei `x` (Pixel relativ zur Bahn) losgelassen wird:
 * hinter jedem Block, dessen Mitte links von `x` liegt. Leere Kette: 0. */
export function einfuegeStelle(x, lage) {
  if (!Array.isArray(lage) || !Number.isFinite(x)) return 0;
  let i = 0;
  for (const b of lage) { if (x > b.x + b.w / 2) i++; else break; }
  return i;
}

/** Wo die Einfügemarke für Index `i` steht (Pixel relativ zur Bahn): mitten in der Lücke davor. */
export function einfuegeX(i, lage) {
  if (!Array.isArray(lage) || !lage.length || i <= 0) return 0;
  if (i >= lage.length) { const b = lage[lage.length - 1]; return b.x + b.w + 1; }
  return Math.round((lage[i - 1].x + lage[i - 1].w + lage[i].x) / 2);
}

/** Wiederholungen nach einem Zug an der rechten Kante. Immer 1 bis 64. */
export function wiederholungenAusZug(start, dx, schritt) {
  const s = Number.isInteger(start) ? start : WIEDERHOLUNGEN_MIN;
  const roh = schritt > 0 && Number.isFinite(dx) ? s + Math.round(dx / schritt) : s;
  return Math.min(WIEDERHOLUNGEN_MAX, Math.max(WIEDERHOLUNGEN_MIN, roh));
}

/** Die Glieder, wie `ketteSchreiben` sie nimmt. */
export function gliederZumSchreiben(glieder) {
  return (Array.isArray(glieder) ? glieder : []).map(({ platz, wiederholungen, name, pausen, rest }) =>
    ({ platz, wiederholungen, ...(name ? { name } : {}), ...(pausen?.length ? { pausen } : {}), ...(rest ? { rest } : {}) }));
}

/** Ein neues Glied (Platz `platz`, einmal) an der Stelle `i` eingefügt. */
export function gliedEinfuegen(glieder, i, platz) {
  const neu = gliederZumSchreiben(glieder);
  neu.splice(Math.max(0, Math.min(neu.length, i)), 0, { platz, wiederholungen: 1 });
  return neu;
}

/**
 * Text für Vorleser und Zeiger: „Glied 2: Muster 3, 4 ×, 16 Takte“. Trägt der Teil im Ablauf einen Namen oder
 * Pausen, stehen sie dabei: Sonst sagte hier nichts, warum eine Spur gerade schweigt.
 */
export function gliedText(i, g) {
  const takte = Math.round((Number(g.takte) || 0) * g.wiederholungen * 10) / 10;
  return `${g.name ? `${g.name} (Glied ${i + 1})` : `Glied ${i + 1}`}: Muster ${g.platz + 1}, ${g.wiederholungen} ×, ${String(takte).replace('.', ',')} Takte${g.pausen?.length ? ', mit Pausen' : ''}`;
}

/**
 * Baut die Leiste in `wirt` (vom Editor angelegt und in die Reiterzeile gehängt).
 * @param {HTMLElement} wirt
 * @param {{kacheln:() => HTMLElement[], schreiben:(glieder:{platz:number,wiederholungen:number}[], an:boolean) => void,
 * waehle:(platz:number) => void, startpunkt:(schritt:number|null, platz?:number) => void, bedienbar:() => boolean,
 * belegt:() => number[], melde:(satz:string) => void}} rueckrufe `belegt` nennt die Plätze, in denen etwas steht
 * @returns {{zeichne:(stand:object) => void, kopf:(lage:object|null) => void, anhaengen:(platz:number) => boolean,
 * zerstoere:() => void}}
 */
export function ruesteKettenleiste(wirt, { kacheln = () => [], schreiben = () => {}, waehle = () => {},
  startpunkt = () => {}, bedienbar = () => true, belegt = () => [], melde = () => {} } = {}) {
  const doc = wirt.ownerDocument ?? globalThis.document;
  const fenster = doc.defaultView ?? globalThis;
  const el = (tag, klasse, text = '') => Object.assign(doc.createElement(tag), { className: klasse, textContent: text });
  const sym = name => { try { return symbol(name, 16, doc); } catch { return null; } };
  wirt.setAttribute('role', 'group');
  wirt.setAttribute('aria-label', 'Musterkette');
  const schalter = el('button', 'seq-kettenleiste-schalter'); schalter.type = 'button';
  const bahn = el('div', 'seq-kettenleiste-bahn');
  const leer = el('span', 'seq-kettenleiste-leer', 'Kachel hierher ziehen');
  const reihe = el('div', 'seq-kettenleiste-reihe');
  const streifen = el('span', 'seq-kettenleiste-streifen'); streifen.setAttribute('aria-hidden', 'true');
  // Die Füllung wandert im Lauf: je Balken ein Strecker, angelegt, wenn er zum ersten Mal läuft.
  const strecken = new WeakMap(), fuelle = (balken, anteil) => {
    let s = strecken.get(balken);
    if (!s) strecken.set(balken, s = strecker(balken));
    s(anteil);
  };
  const startmarke = el('span', 'seq-kettenleiste-start'); startmarke.hidden = true;
  startmarke.setAttribute('aria-hidden', 'true');
  const marke = el('span', 'seq-kettenleiste-einfuegen'); marke.hidden = true; marke.setAttribute('aria-hidden', 'true');
  const vorschau = el('span', 'seq-kettenleiste-vorschau'); vorschau.hidden = true; vorschau.setAttribute('aria-hidden', 'true');
  const zugwert = el('span', 'seq-kettenleiste-zugwert'); zugwert.hidden = true; zugwert.setAttribute('aria-hidden', 'true');
  bahn.append(leer, reihe, startmarke, marke, vorschau);
  const plus = el('button', 'seq-kettenleiste-plus'); plus.type = 'button';
  const plusBild = sym('plus'); if (plusBild) plus.append(plusBild);
  // Streifen und Zugwert stehen vor der Bahn, nicht in ihr: Sie rollen nicht mit, und die Bahn schneidet sie nicht ab.
  wirt.append(schalter, bahn, plus, streifen, zugwert);

  let stand = { glieder: [], an: false, platz: 0, start: null };
  let lage = [], bloecke = [], breite = 0, fensterBeiLayout = 0;
  let zug = null, nachZug = false, abgewiesen = false, schlucken = false, fokusNach = -1;
  let schalterMerk = '', kopfArt = 0, kopfIndex = -1, kopfPx = -1;
  /** Wie weit die Kette gerollt ist und wie breit sie ist; gemerkt statt gelesen, denn der Abspielkopf fragt im Lauf. */
  let rollt = 0, weite = 0, gebaut = [];
  const angebunden = new WeakSet();

  // ── Zeichnen: nur bei neuen Daten oder anderer Breite, nie je Bild ──
  let gesehen = -1;
  function messen() { breite = gesehen >= 0 ? gesehen : Math.floor(bahn.clientWidth || 0); fensterBeiLayout = fenster.innerWidth || 0; }
  function schalterZeichnen() {
    const leerKette = !stand.glieder.length;
    const art = abgewiesen ? 'verbindet' : 'musterfolge';
    const text = abgewiesen ? 'Kette: wartet auf den laufenden Schreibgriff' : stand.an && !leerKette ? 'Kette ausschalten'
      : leerKette && belegt().length > 1 ? 'Alle belegten Muster der Reihe nach spielen' : 'Musterkette spielen';
    const satz = abgewiesen ? '' : stand.an && !leerKette ? '\nDann läuft wieder nur das gewählte Muster' : '\nStrg + Klick auf ein Muster hängt es hinten an';
    const key = `${art}|${stand.an}|${text}|${stand.platz}|${stand.glieder.length}|${stand.glieder.at(-1)?.platz}`;
    if (key === schalterMerk) return;
    schalterMerk = key;
    const bild = sym(art);
    schalter.replaceChildren(...(bild ? [bild] : []));
    schalter.setAttribute('aria-pressed', String(stand.an && !leerKette));
    schalter.setAttribute('aria-label', text); schalter.title = text + satz;
    schalter.dataset.leer = String(leerKette); schalter.dataset.wartet = String(abgewiesen);
    const nr = stand.platz + 1, voll = stand.glieder.length >= KETTE_MAX_GLIEDER;
    const plusText = voll ? KETTE_VOLL : stand.glieder.at(-1)?.platz === stand.platz ? `Muster ${nr} noch einmal` : `Muster ${nr} anhängen`;
    plus.setAttribute('aria-label', plusText); plus.title = plusText; plus.disabled = voll;
  }
  function bauen() {
    const vorher = bloecke.indexOf(doc.activeElement);
    const g = stand.glieder;
    lage = kettenLayout(g, breite);
    weite = lage.length ? lage.at(-1).x + lage.at(-1).w : 0;
    bloecke = g.map((glied, i) => {
      const l = lage[i] ?? { x: 0, w: 0 };
      const b = el('button', 'seq-kettenblock'); b.type = 'button';
      b.dataset.glied = String(i);
      b.dataset.bearbeitet = String(glied.platz === stand.platz);
      b.dataset.aus = String(!stand.an);
      b.style.left = `${l.x}px`; b.style.width = `${l.w}px`;
      const text = gliedText(i, glied);
      b.setAttribute('aria-label', text); b.title = text;
      const lauf = el('span', 'seq-kettenblock-lauf'); lauf.setAttribute('aria-hidden', 'true');
      b.append(lauf, el('span', 'seq-kettenblock-nr', glied.platz >= 0 ? String(glied.platz + 1) : '?'));
      if (l.w >= BREITE_MAL && glied.wiederholungen > 1) b.append(el('span', 'seq-kettenblock-mal', `×${glied.wiederholungen}`));
      if (l.w >= BREITE_BILD && Array.isArray(glied.punkte)) {
        const bild = el('span', 'seq-platz-bild'); bild.setAttribute('aria-hidden', 'true');
        for (let s = 0; s < 16; s++) { const p = el('i', ''); p.dataset.an = String(!!glied.punkte[s]); bild.append(p); }
        b.append(bild);
      }
      const kante = el('span', 'seq-kettenblock-kante'); kante.setAttribute('aria-hidden', 'true');
      kante.title = 'Ziehen: Wiederholungen';
      b.append(kante);
      return b;
    });
    reihe.replaceChildren(...bloecke);
    leer.hidden = g.length > 0;
    wirt.dataset.leer = String(!g.length);
    wirt.dataset.an = String(stand.an && g.length > 0);
    // Die Startmarke beim ersten Vorkommen des bearbeiteten Musters.
    const s = stand.start, sl = s && lage[s.glied], sg = s && g[s.glied];
    if (sl && sg && Number(sg.takte) > 0) {
      const eine = sl.w / Math.max(1, sg.wiederholungen);
      const x = sl.x + Math.min(eine, Math.max(0, (s.schritt / (sg.takte * 16)) * eine));
      startmarke.style.left = `${Math.round(x)}px`; startmarke.hidden = false;
    } else startmarke.hidden = true;
    if (kopfIndex >= 0) warteZeigen(-1);
    kopfArt = 0; kopfIndex = -1; kopfPx = -1; fuelle(streifen, 0);
    schalterZeichnen();
    const ziel = fokusNach >= 0 ? fokusNach : vorher;
    fokusNach = -1;
    if (ziel >= 0 && bloecke.length && (vorher >= 0 || doc.activeElement === doc.body)) {
      bloecke[Math.min(ziel, bloecke.length - 1)].focus?.({ preventScroll: true });
    }
    // Was eben dazukam oder sich änderte, ist zu sehen, auch hinter dem Rand der Bahn.
    const neu = g.map(x => `${x.platz}×${x.wiederholungen}`), anders = gebaut.length ? neu.findIndex((x, i) => x !== gebaut[i]) : -1;
    gebaut = neu;
    rollt = klemme(rollt); if (anders >= 0) zeigeBlock(anders);
    raender();
  }
  const klemme = x => Math.max(0, Math.min(x, weite - breite));
  function raender() {
    wirt.dataset.davor = String(rollt > 1); wirt.dataset.dahinter = String(rollt < weite - breite - 1);
  }
  /** Rollt nur, wenn der Block nicht ganz im Bild steht; ein halber Nachbar bleibt sichtbar und zeigt, dass es weitergeht. */
  function zeigeBlock(i) {
    const l = lage[i], rand = KETTE_MIN_BREITE / 2;
    if (!l || weite <= breite) return;
    const ziel = klemme(l.x < rollt + rand ? l.x - rand : l.x + l.w > rollt + breite - rand ? l.x + l.w - breite + rand : rollt);
    if (ziel === rollt) return;
    rollt = ziel; bahn.scrollLeft = ziel; raender();
  }
  bahn.addEventListener('scroll', () => { rollt = bahn.scrollLeft || 0; raender(); }, { passive: true });
  // Das bloße Rad rollt: hier die Kette, denn in ihrer Zeile gibt es nichts Senkrechtes.
  bahn.addEventListener('wheel', e => {
    if (e.ctrlKey || weite <= breite) return;
    e.preventDefault(); bahn.scrollLeft = klemme(rollt + (e.deltaY || e.deltaX) * (e.deltaMode === 1 ? 33 : 1));
  }, { passive: false });
  function zeichne(neu) {
    if (neu) {
      stand = { glieder: Array.isArray(neu.glieder) ? neu.glieder : [], an: !!neu.an,
        platz: Number.isInteger(neu.platz) ? neu.platz : 0, start: neu.start ?? null };
    }
    ruesteKacheln();
    if (zug?.art === 'kante') { nachZug = true; return; }
    messen(); bauen();
  }
  // Die Breite der Bahn: neu gerechnet nur bei anderer Fensterbreite oder beim ersten Sichtbarwerden — ein Wort, das
  // daneben erscheint, darf die Blöcke nicht springen lassen. Gemerkt wird sie immer: Das nächste Zeichnen übernimmt sie.
  const RO = fenster.ResizeObserver;
  const beobachter = typeof RO === 'function' ? new RO(() => {
    const b = gesehen = Math.floor(bahn.clientWidth || 0);
    if (b === breite || (breite > 0 && b > 0 && (fenster.innerWidth || 0) === fensterBeiLayout)) return;
    if (zug?.art === 'kante') { nachZug = true; return; }
    messen(); bauen();
  }) : null;
  beobachter?.observe(bahn);

  // ── Abspielkopf: je Bild gerufen, geschrieben nur bei neuem Pixel ──
  function kopf(k) {
    if (abgewiesen && bedienbar()) { abgewiesen = false; schalterZeichnen(); }
    let art = 0, index = -1, px = -1;
    if (k && Number.isInteger(k.glied) && bloecke[k.glied]) {
      art = 1; index = k.glied; px = Math.round(Math.min(1, Math.max(0, k.anteil)) * (lage[k.glied]?.w ?? 0));
    } else if (k && Number.isFinite(k.streifen)) {
      art = 2; px = Math.round(Math.min(1, Math.max(0, k.streifen)) * breite);
    }
    if (art === kopfArt && index === kopfIndex && px === kopfPx) return;
    if (kopfArt === 1 && bloecke[kopfIndex] && (art !== 1 || index !== kopfIndex)) {
      const b = bloecke[kopfIndex]; b.dataset.laeuft = 'false'; fuelle(b.firstChild, 0);
    }
    if (kopfArt === 2 && art !== 2) fuelle(streifen, 0);
    if (art === 1) {
      const b = bloecke[index], w = lage[index]?.w || 1;
      if (b.dataset.laeuft !== 'true') b.dataset.laeuft = 'true';
      fuelle(b.firstChild, px / w);
    } else if (art === 2) fuelle(streifen, px / Math.max(1, breite));
    if (art !== kopfArt || index !== kopfIndex) { warteZeigen(art === 1 ? index : -1); if (art === 1) zeigeBlock(index); }
    kopfArt = art; kopfIndex = index; kopfPx = px;
  }
  /** Das Muster nach dem klingenden Glied wartet sichtbar an seiner Kachel; geschrieben nur beim Gliedwechsel. */
  function warteZeigen(i) {
    const g = stand.glieder, n = g.length;
    let naechster = -1;
    for (let s = 1; i >= 0 && s <= n; s++) { const k = g[(i + s) % n]; if (k && k.wiederholungen > 0) { naechster = k.platz === g[i].platz ? -1 : k.platz; break; } }
    kacheln().forEach((k, nr) => { const w = String(nr === naechster); if (k?.dataset && (k.dataset.seqWartet ?? 'false') !== w) k.dataset.seqWartet = w; });
  }

  // ── Bedienung ──
  function abweisen() { abgewiesen = true; schalterZeichnen(); }
  const klickFaenger = e => {
    if (!schlucken) return;
    schlucken = false; e.stopImmediatePropagation(); e.preventDefault();
  };
  fenster.addEventListener?.('click', klickFaenger, true);
  function klickSchlucken() { schlucken = true; fenster.setTimeout?.(() => { schlucken = false; }, 0); }
  function schreibe(glieder, an) {
    if (!bedienbar()) { abweisen(); return false; }
    schreiben(gliederZumSchreiben(glieder), an && glieder.length > 0);
    return true;
  }
  // Eine leere Kette beginnt mit allem, was da ist: Aus einem einzigen Muster klänge sie wie keine.
  schalter.addEventListener('click', () => {
    const g = stand.glieder, alle = g.length ? [] : belegt().slice(0, KETTE_MAX_GLIEDER);
    schreibe(g.length ? g : (alle.length ? alle : [stand.platz]).map(platz => ({ platz, wiederholungen: 1 })), !(stand.an && g.length));
  });
  /** Ein Muster hinten an (Plus, Strg + Klick auf seine Kachel). Dasselbe noch einmal zählt sein Glied hoch: ×2, ×3. */
  function anhaengen(platz) {
    const g = stand.glieder, letztes = g.at(-1), an = g.length ? stand.an : true;
    if (letztes?.platz === platz && letztes.wiederholungen < WIEDERHOLUNGEN_MAX) {
      return schreibe(g.map(x => x === letztes ? { ...x, wiederholungen: x.wiederholungen + 1 } : x), an);
    }
    if (g.length >= KETTE_MAX_GLIEDER) { melde(KETTE_VOLL); return false; }
    return schreibe(gliedEinfuegen(g, g.length, platz), an);
  }
  plus.addEventListener('click', () => anhaengen(stand.platz));
  bahn.addEventListener('click', e => {
    const b = e.target.closest?.('.seq-kettenblock');
    if (!b) return;
    const g = stand.glieder[Number(b.dataset.glied)];
    if (!g || g.platz < 0) return;
    // Klick auf einen Block: sein Muster bearbeiten und den Startpunkt an seinen Anfang — gesetzt erst, wenn das
    // Muster gebunden ist (der Editor wartet darauf).
    waehle(g.platz);
    startpunkt(0, g.platz);
  });
  // Nur die leere Bahn nimmt den Startpunkt zurück: Auf einem Block hat ihn der erste Klick eben gesetzt.
  bahn.addEventListener('dblclick', e => { e.preventDefault(); if (!e.target.closest?.('.seq-kettenblock')) startpunkt(null); });
  bahn.addEventListener('keydown', e => {
    const b = e.target.closest?.('.seq-kettenblock');
    if (!b || e.ctrlKey || e.altKey || e.metaKey) return;
    const i = Number(b.dataset.glied), g = stand.glieder[i];
    if (!g) return;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      const ziel = bloecke[i + (e.key === 'ArrowLeft' ? -1 : 1)];
      e.preventDefault(); e.stopPropagation(); ziel?.focus?.(); return;
    }
    let neu = null;
    if (e.key === '+' || e.key === '=') {
      if (g.wiederholungen < WIEDERHOLUNGEN_MAX) neu = stand.glieder.map((x, j) => j === i ? { ...x, wiederholungen: x.wiederholungen + 1 } : x);
      fokusNach = i;
    } else if (e.key === '-' || e.key === '−' || e.key === '_') {
      if (g.wiederholungen > WIEDERHOLUNGEN_MIN) neu = stand.glieder.map((x, j) => j === i ? { ...x, wiederholungen: x.wiederholungen - 1 } : x);
      fokusNach = i;
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      neu = stand.glieder.filter((_, j) => j !== i);
      fokusNach = Math.max(0, Math.min(i, neu.length - 1));
    } else return;
    e.preventDefault(); e.stopPropagation();
    if (neu) schreibe(neu, stand.an); else fokusNach = -1;
  });

  // Rechte Kante ziehen = Wiederholungen.
  function zugZeigen() {
    const l = lage[zug.i];
    vorschau.style.left = `${l.x}px`; vorschau.style.width = `${Math.round(zug.schritt * zug.n)}px`; vorschau.hidden = false;
    zugwert.textContent = `×${zug.n}`;
    zugwert.style.left = `${Math.round(zug.links + l.x - rollt + Math.min(zug.schritt * zug.n, Math.max(l.w, 1)) / 2)}px`;
    zugwert.hidden = false;
  }
  bahn.addEventListener('pointerdown', e => {
    const kante = e.target.closest?.('.seq-kettenblock-kante');
    if (!kante || e.button !== 0 || zug) return;
    const i = Number(kante.parentElement?.dataset.glied), g = stand.glieder[i], l = lage[i];
    if (!g || !l) return;
    e.preventDefault(); e.stopPropagation();
    if (!bedienbar()) { abweisen(); return; }
    zug = { art: 'kante', i, x0: e.clientX, start: g.wiederholungen, n: g.wiederholungen, id: e.pointerId,
      schritt: l.w / Math.max(1, g.wiederholungen), links: bahn.offsetLeft || 0 };
    kante.setPointerCapture?.(e.pointerId);
    wirt.dataset.zug = 'kante';
    zugZeigen();
  });
  bahn.addEventListener('pointermove', e => {
    if (zug?.art !== 'kante' || e.pointerId !== zug.id) return;
    const n = wiederholungenAusZug(zug.start, e.clientX - zug.x0, zug.schritt);
    if (n !== zug.n) { zug.n = n; zugZeigen(); }
  });
  const kanteEnde = (e, gilt) => {
    if (zug?.art !== 'kante' || e.pointerId !== zug.id) return;
    const z = zug; zug = null;
    vorschau.hidden = zugwert.hidden = true; delete wirt.dataset.zug;
    klickSchlucken();
    const g = stand.glieder[z.i];
    if (gilt && g && z.n !== g.wiederholungen && wiederholungGueltig(z.n)) {
      fokusNach = z.i;
      schreibe(stand.glieder.map((x, j) => j === z.i ? { ...x, wiederholungen: z.n } : x), stand.an);
    }
    if (nachZug) { nachZug = false; messen(); bauen(); }
  };
  bahn.addEventListener('pointerup', e => kanteEnde(e, true));
  bahn.addEventListener('pointercancel', e => kanteEnde(e, false));

  // Kachel in die Leiste ziehen = neues Glied an der Einfügemarke. Kein setPointerCapture auf der Kachel: Unter
  // 6 px bleibt der Druck der Klick (Musterwahl), nach einem Zug schluckt die Leiste den Klick in der Erfassungsphase.
  function markeZeigen(stelle) {
    if (stelle === null) { marke.hidden = true; delete wirt.dataset.ziel; return; }
    marke.style.left = `${einfuegeX(stelle, lage)}px`; marke.hidden = false; wirt.dataset.ziel = 'true';
  }
  function kachelAufraeumen() {
    fenster.removeEventListener?.('pointermove', kachelZug, true);
    fenster.removeEventListener?.('pointerup', kachelEnde, true);
    fenster.removeEventListener?.('pointercancel', kachelAbbruch, true);
    zug?.geist?.remove?.();
    markeZeigen(null); delete wirt.dataset.zug;
    zug = null;
  }
  function kachelZug(e) {
    if (zug?.art !== 'kachel' || e.pointerId !== zug.id) return;
    if (!zug.aktiv) {
      if (Math.hypot(e.clientX - zug.x0, e.clientY - zug.y0) < ZUG_SCHWELLE) return;
      zug.aktiv = true;
      zug.geist = el('span', 'seq-kettenleiste-geist', String(zug.nr + 1));
      zug.geist.setAttribute('aria-hidden', 'true');
      doc.body.append(zug.geist);
      wirt.dataset.zug = 'kachel';
      fenster.getSelection?.()?.removeAllRanges?.();
    }
    e.preventDefault();
    zug.geist.style.transform = `translate(${Math.round(e.clientX + 10)}px, ${Math.round(e.clientY + 10)}px)`;
    const r = wirt.getBoundingClientRect(), rb = bahn.getBoundingClientRect();
    // Ohne Kette liegt der Ablageplatz als Fläche neben dem schmalen Zeichen: Beides zählt.
    const drin = e.clientX >= Math.min(r.left, rb.left) && e.clientX <= Math.max(r.right, rb.right) && e.clientY >= r.top - 8 && e.clientY <= r.bottom + 8;
    zug.stelle = drin && stand.glieder.length < KETTE_MAX_GLIEDER ? einfuegeStelle(e.clientX - rb.left + rollt, lage) : null;
    markeZeigen(zug.stelle);
  }
  function kachelEnde(e) {
    if (zug?.art !== 'kachel' || e.pointerId !== zug.id) return;
    const z = zug; kachelAufraeumen();
    if (!z.aktiv) return;
    klickSchlucken();
    if (z.stelle === null || z.stelle === undefined) return;
    schreibe(gliedEinfuegen(stand.glieder, z.stelle, z.nr), stand.glieder.length ? stand.an : true);
  }
  function kachelAbbruch(e) { if (zug?.art === 'kachel' && e.pointerId === zug.id) kachelAufraeumen(); }
  function kachelDruck(e, k) {
    if (e.button !== 0 || zug) return;
    const nr = Number(k.dataset.platz);
    if (!Number.isInteger(nr)) return;
    zug = { art: 'kachel', nr, x0: e.clientX, y0: e.clientY, id: e.pointerId, aktiv: false, geist: null, stelle: null };
    fenster.addEventListener('pointermove', kachelZug, true);
    fenster.addEventListener('pointerup', kachelEnde, true);
    fenster.addEventListener('pointercancel', kachelAbbruch, true);
  }
  function ruesteKacheln() {
    for (const k of kacheln() ?? []) {
      if (angebunden.has(k) || typeof k.addEventListener !== 'function') continue;
      angebunden.add(k);
      k.addEventListener('pointerdown', e => kachelDruck(e, k));
    }
  }
  function zerstoere() {
    if (zug?.art === 'kachel') kachelAufraeumen();
    fenster.removeEventListener?.('click', klickFaenger, true);
    beobachter?.disconnect();
  }
  schalterZeichnen();
  return { zeichne, kopf, anhaengen, zerstoere };
}
