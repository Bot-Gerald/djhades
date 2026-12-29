/**
 * Die Musterkarte über dem Rack: das ganze Muster in einem Streifen, darauf der gezeigte Ausschnitt, der Startpunkt, was kreist, und der
 * Abspielkopf. Ein Klick springt hin, Ziehen schiebt den Ausschnitt, das Rad blättert. An seinen Kanten wird er länger oder kürzer: Das Rack
 * zeigt mehr oder weniger Takte; ein Doppelklick stellt es zurück.
 */
import { musterStriche, zeichneMusterBild } from './muster-bild.js';
import { laeufer } from './leichte-anzeige.js';
import { nachDemBild } from './leerlauf.js';

export const KARTE_BILD_PX = 22;

/** Der Abstand der Taktzahlen: die kleinste Zweierpotenz ab vier Takten, bei der zwei Zahlen `platz` Pixel auseinander stehen. */
export function taktAbstand(takte, breite, platz = 46) {
  let n = 4;
  while (n < takte && n / takte * breite < platz) n *= 2;
  return n;
}
/** Der Anfang des Ausschnitts unter einer Stelle (`anteil` 0…1): ein Klick wählt die Seite, in der sie liegt. `griff` ist
 * beim Ziehen der Abstand der Hand vom linken Rand; dann rastet der nächste Takt ein. Die letzte Seite ist immer voll. */
export function seiteAn(anteil, schritte, seitenBreite, griff = null) {
  const letzte = Math.max(0, Math.ceil(schritte / 16) * 16 - seitenBreite);
  const start = griff === null ? Math.floor(anteil * schritte / seitenBreite) * seitenBreite : Math.round((anteil - griff) * schritte / 16) * 16;
  return Math.max(0, Math.min(letzte, start));
}

/** `springe(start)` stellt den ersten gezeigten Schritt, `zoome(schritte, halt, lage)` die Länge des Ausschnitts (`null`: von
 * selbst); der Schritt `halt` bleibt dabei im Bild, mit `lage` an seinem linken (0) oder rechten Rand (1). */
export function erstelleMusterkarte({springe, zoome = () => {}}) {
  const el = (tag, klasse) => { const e = document.createElement(tag); e.className = klasse; return e; };
  const wurzel = el('div', 'seq-karte'), kopf = el('div', 'seq-karte-kopf'), feld = el('div', 'seq-karte-feld');
  const zahlen = el('div', 'seq-karte-zahlen'), bild = el('canvas', 'seq-karte-bild'), fenster = el('div', 'seq-karte-fenster');
  const start = el('div', 'seq-karte-start'), lauf = el('div', 'seq-karte-lauf'), laufKopf = laeufer(lauf), kreis = el('div', 'seq-karte-kreis');
  for (const e of [zahlen, bild, fenster, kreis, start, lauf]) e.setAttribute('aria-hidden', 'true');
  start.hidden = lauf.hidden = kreis.hidden = wurzel.hidden = true;
  feld.tabIndex = 0;
  feld.setAttribute('role', 'slider'); feld.setAttribute('aria-valuemin', '1');
  feld.setAttribute('aria-label', 'Stelle im Muster: Pfeile blättern, Pos1 und Ende springen an die Ränder');
  feld.append(zahlen, bild, fenster, kreis, start, lauf); wurzel.append(kopf, feld);

  let m = null, gemalt = '', gemaltFuer = null, gemaltesMuster = null, wartet = false, gezaehlt = '', kreist = null;
  const setze = (e, name, wert) => { if (e.style[name] !== wert) e.style[name] = wert; };
  const attribut = (name, wert) => { if (feld.getAttribute?.(name) !== wert) feld.setAttribute(name, wert); };

  function male() {
    if (!wartet) return;
    wartet = false;
    if (!m || wurzel.hidden) return;
    const stil = globalThis.getComputedStyle?.(wurzel), toene = new Map();
    const farbe = name => {
      if (!toene.has(name)) toene.set(name, stil?.getPropertyValue?.(`--${name}`)?.trim() || stil?.color || '#999');
      return toene.get(name);
    };
    zeichneMusterBild(bild, musterStriche(m.muster, m.farben), {breite: m.breite, hoehe: KARTE_BILD_PX, dichte: Math.min(3, globalThis.devicePixelRatio || 1), farbe});
    setze(bild, 'width', `${m.breite}px`);
  }
  /**
   * Gesetzt mit `left`, nicht verschoben: Jede Verschiebung wäre für den Browser ein eigenes Stück, das er beim Einteilen der Seite
   * in Ebenen einzeln prüft. Die Schilder bleiben über einen Musterwechsel stehen.
   */
  function zahlenSetzen(takte) {
    const abstand = taktAbstand(takte, m.breite), da = [...zahlen.children];
    let nr = 0;
    for (let t = 0; t < takte; t += abstand, nr += 1) {
      const z = da[nr] ?? el('span', 'seq-karte-takt'), wort = String(t + 1);
      if (z.textContent !== wort) z.textContent = wort;
      setze(z, 'left', `${Math.round(t / takte * m.breite)}px`);
      if (!da[nr]) zahlen.append(z);
    }
    for (const z of da.slice(nr)) z.remove();
  }

  function kreisZeigen() {
    const da = !!kreist && !!m && m.breite > 0 && kreist.von < m.schritte;
    if (kreis.hidden === da) kreis.hidden = !da;
    if (!da) return;
    const px = s => Math.min(m.schritte, s) / m.schritte * m.breite, klingt = String(kreist.klingt);
    setze(kreis, 'width', `${Math.max(3, px(kreist.bis) - px(kreist.von)).toFixed(1)}px`); setze(kreis, 'transform', `translateX(${px(kreist.von).toFixed(1)}px)`);
    if (kreis.dataset.klingt !== klingt) kreis.dataset.klingt = klingt;
  }

  /**
   * Der Stand: `{muster, farben, schritte, seitenStart, seitenBreite, selbst, breite, hell}`. Gemalt wird nur Neues: neue Noten in
   * einer freien Minute des Browsers, ein anderes Muster gleich im nächsten Bild.
   */
  function zeige(neu) {
    m = neu;
    const da = m.breite > 0;
    if (wurzel.hidden === da) { wurzel.hidden = !da; gemalt = ''; }
    if (!da) return;
    const takte = Math.ceil(m.schritte / 16), ende = Math.min(m.schritte, m.seitenStart + m.seitenBreite);
    const b = Math.max(8, (ende - m.seitenStart) / m.schritte * m.breite), x = Math.min(m.breite - b, m.seitenStart / m.schritte * m.breite);
    setze(fenster, 'width', `${b.toFixed(1)}px`); setze(fenster, 'transform', `translateX(${x.toFixed(1)}px)`);
    kreisZeigen();
    attribut('aria-valuemax', String(takte)); attribut('aria-valuenow', String(Math.floor(m.seitenStart / 16) + 1));
    attribut('aria-valuetext', `Takt ${Math.floor(m.seitenStart / 16) + 1} bis ${Math.ceil(ende / 16)} von ${takte}`);
    const marke = `${m.breite}|${m.schritte}|${m.hell}|${[...m.farben].map(([id, f]) => `${id}:${f}`).join()}`;
    if (marke === gemalt && gemaltFuer === m.muster?.notes) return;
    // Die Taktzahlen hängen nur an Breite und Länge: Eine ausgeblendete Spur baut sie nicht neu.
    if (`${m.breite}|${takte}` !== gezaehlt) { gezaehlt = `${m.breite}|${takte}`; zahlenSetzen(takte); }
    const id = m.muster?.id ?? null, anderes = gemaltesMuster !== null && gemaltesMuster !== id, schon = wartet;
    gemalt = marke; gemaltFuer = m.muster?.notes; gemaltesMuster = id;
    wartet = true;
    if (anderes) nachDemBild(male);
    else if (!schon) (globalThis.requestIdleCallback ?? (f => f()))(male, {timeout: 300});
  }

  const anteil = e => { const k = feld.getBoundingClientRect(); return Math.max(0, Math.min(1, (e.clientX - k.left) / Math.max(1, k.width))); };
  const seitenEnde = () => Math.min(m.schritte, m.seitenStart + m.seitenBreite);
  /** Die Kante des Ausschnitts unter der Hand: außen sechs Pixel, innen drei, damit auch ein schmaler zu greifen ist. */
  const kanteAn = e => {
    if (!m) return '';
    const x = anteil(e) * m.breite, von = m.seitenStart / m.schritte * m.breite, bis = seitenEnde() / m.schritte * m.breite;
    return m.seitenStart > 0 && x > von - 6 && x < von + 3 ? 'links' : x > bis - 3 && x < bis + 6 ? 'rechts' : '';
  };
  const kanteZeigen = k => { if ((feld.dataset.kante ?? '') !== k) feld.dataset.kante = k; };
  feld.addEventListener('pointermove', e => { if (!feld.dataset.zieht) kanteZeigen(kanteAn(e)); });
  feld.addEventListener('pointerleave', () => { if (!feld.dataset.zieht) kanteZeigen(''); });
  feld.addEventListener('dblclick', () => { if (m) zoome(null, m.seitenStart, 0); });
  feld.addEventListener('pointerdown', e => {
    if (e.button !== 0 || !m) return;
    e.preventDefault(); feld.focus({preventScroll: true});
    let a = anteil(e);
    const kante = kanteAn(e), fest = kante === 'links' ? seitenEnde() : m.seitenStart;
    if (!kante && (a < m.seitenStart / m.schritte || a > seitenEnde() / m.schritte)) springe(seiteAn(a, m.schritte, m.seitenBreite));
    const griff = a - m.seitenStart / m.schritte, ende = new AbortController();
    try { feld.setPointerCapture(e.pointerId); } catch { /* Zeiger schon fort */ }
    feld.dataset.zieht = 'true';
    feld.addEventListener('pointermove', x => {
      a = anteil(x);
      // Die gegenüberliegende Kante bleibt im Bild; die Länge rastet auf die Stufen des Racks.
      if (kante) { zoome(kante === 'links' ? fest - a * m.schritte : a * m.schritte - fest, fest, kante === 'links' ? 1 : 0); return; }
      const ziel = seiteAn(a, m.schritte, m.seitenBreite, griff);
      if (ziel !== m.seitenStart) springe(ziel);
    }, {signal: ende.signal});
    const los = () => { delete feld.dataset.zieht; kanteZeigen(''); ende.abort(); };
    for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) feld.addEventListener(art, los, {signal: ende.signal});
  });
  // Ein Rastschritt des Rads ist eine Seite, mit Strg eine Zoomstufe; ein Tastfeld sammelt, bis einer voll ist.
  let rad = 0;
  wurzel.addEventListener('wheel', e => {
    if (!m) return;
    e.preventDefault();
    rad += (e.deltaY || e.deltaX) * (e.deltaMode === 1 ? 33 : 1);
    if (Math.abs(rad) < 50) return;
    if (e.ctrlKey || e.metaKey) { zoome(m.seitenBreite * (rad > 0 ? 2 : 0.5), feld.contains(e.target) ? Math.floor(anteil(e) * m.schritte) : null); rad = 0; return; }
    springe(m.seitenStart + Math.sign(rad) * m.seitenBreite); rad = 0;
  }, {passive: false});
  feld.addEventListener('keydown', e => {
    if (!m || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === '+' || e.key === '-') { e.preventDefault(); e.stopPropagation(); zoome(m.seitenBreite * (e.key === '-' ? 2 : 0.5)); return; }
    const seiten = {ArrowLeft: -1, ArrowRight: 1, PageUp: -4, PageDown: 4}[e.key];
    const ziel = seiten ? m.seitenStart + seiten * m.seitenBreite : e.key === 'Home' ? 0 : e.key === 'End' ? m.schritte : null;
    if (ziel === null) return;
    e.preventDefault(); e.stopPropagation();
    springe(ziel);
  });

  const stelle = (e, schritt) => {
    const da = !!m && !wurzel.hidden && Number.isFinite(schritt) && schritt >= 0 && schritt < m.schritte;
    if (e.hidden === da) e.hidden = !da;
    return da ? schritt / m.schritte * m.breite : NaN;
  };
  return {element: wurzel, kopf, zeige,
    /** Der Abspielkopf in Sechzehnteln; er wandert von selbst und wird nur nachgestellt. */
    lauf(schritt) { const x = stelle(lauf, schritt); if (Number.isFinite(x)) laufKopf.setze(x); else laufKopf.halte(); },
    /** Was kreist, `{von, bis, klingt}` in Sechzehnteln, sonst `null`: So findet man es auch, wenn das Rack woanders steht. */
    kreis(neu) { kreist = neu; kreisZeigen(); },
    startpunkt(schritt) { const x = stelle(start, schritt); if (Number.isFinite(x)) setze(start, 'transform', `translateX(${Math.round(x * 2) / 2}px)`); },
  };
}
