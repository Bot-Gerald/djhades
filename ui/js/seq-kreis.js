/**
 * Gewählte Takte kreisen: die Klammer in Raster und Noten und die eine Stelle, die Tasten, Griffe und Leitung verbindet.
 * Was gilt, entscheidet `seq-kreis-modell.js`; hier wird gezeigt, gezogen und gesendet.
 */
import { erstelleRadweg, stelltMitRad } from './rad-regel.js';
import { KREIS_TASTE, KUERZESTER, erstelleKreis, erstelleKreisrad, kreisLaenge, kreisText } from './seq-kreis-modell.js';
import { symbol } from './symbole.js';

/** Unter dieser Breite trägt die Klammer nur ihre Haken, sonst läge der Ausschalter über ihnen. */
const KNOPF_AB_PX = 56;
/** So lange steht nach einer Raste am Rad noch neben dem Zeiger, wie lang der Kreis jetzt ist. */
const HAND_MS = 900;

/** Das Schleifenzeichen an der Musterkachel `kachel`: voll, wo es kreist, hohl, wo es beim nächsten Start kreist. `stand` ist
 * `wo()`, `muster` die Kennung der Kachel. Geschrieben wird nur beim Wechsel. */
export function kreisAnKachel(kachel, muster, stand) {
  const wert = !stand || stand.muster !== muster ? 'false' : stand.klingt ? 'klingt' : 'scharf';
  if ((kachel.dataset.seqKreis ?? 'false') === wert) return;
  kachel.dataset.seqKreis = wert;
  if (wert === 'false' || kachel.querySelector?.('.seq-platz-kreis')) return;
  const marke = Object.assign(document.createElement('span'), {className: 'seq-platz-kreis'});
  marke.setAttribute('aria-hidden', 'true'); marke.append(symbol('schleife', 12));
  kachel.append(marke);
}

/**
 * Die Klammer über den kreisenden Takten: im Lineal ein Band mit zwei Haken, über den Spuren zwei feine Linien. Die Haken stellen
 * Anfang und Ende, das Band verschiebt beides, das Zeichen schaltet aus. Strg + Rad auf ihr, oder drehen, während die Hand sie
 * hält, macht den Kreis halb oder doppelt so lang.
 */
export function erstelleKreisklammer({lineal, flaeche, lage, setzen, aus, hand, handWeg}) {
  const el = (klasse, tag = 'span') => Object.assign(document.createElement(tag), {className: klasse});
  const klammer = el('seq-kreis', 'div'), feld = el('seq-kreis-feld', 'div'), knopf = el('seq-kreis-aus', 'button');
  const teile = {beide: el('seq-kreis-zug'), von: el('seq-kreis-ende'), bis: el('seq-kreis-ende')};
  for (const [art, e] of Object.entries(teile)) { e.dataset.art = art; e.title = `${art === 'beide' ? 'Kreis verschieben' : 'Kreis kürzer oder länger'} (Strg + Rad: halb oder doppelt so lang)`; }
  knopf.type = 'button'; knopf.title = `Kreis aus (${KREIS_TASTE})`; knopf.setAttribute('aria-label', knopf.title); knopf.append(symbol('schleife', 14));
  knopf.addEventListener('click', () => aus());
  for (const e of [klammer, feld]) e.hidden = true;
  feld.setAttribute('aria-hidden', 'true');
  klammer.append(teile.beide, teile.von, teile.bis, knopf);
  lineal.append(klammer); flaeche.append(feld);

  let stand = null, gezeichnet = '', zug = null;
  function zeichne() {
    const l = stand ? lage() : null, a = l ? Math.max(l.links, l.x(stand.von)) : 0, b = l ? Math.min(l.rechts, l.x(Math.min(stand.bis, l.ende))) : 0;
    const da = b - a >= 1, vorn = da && l.x(stand.von) >= l.links - 0.5, hinten = da && l.x(stand.bis) <= l.rechts + 0.5;
    const neu = da ? `${a.toFixed(1)}|${(b - a).toFixed(1)}|${vorn}|${hinten}|${stand.klingt}` : '';
    if (neu === gezeichnet) return;
    gezeichnet = neu;
    for (const e of [klammer, feld]) {
      if (e.hidden === da) e.hidden = !da;
      if (!da) continue;
      e.style.transform = `translateX(${a.toFixed(1)}px)`; e.style.width = `${(b - a).toFixed(1)}px`;
      e.dataset.klingt = String(stand.klingt); e.dataset.vorn = String(vorn); e.dataset.hinten = String(hinten);
    }
    knopf.hidden = b - a < KNOPF_AB_PX;
  }

  /** Wo der Kreis bei dieser Hand läge, am Raster. */
  function unterDerHand(l, s) {
    const {von, bis} = zug.alt, weite = bis - von, kurz = Math.max(KUERZESTER, l.rast), rund = x => Math.round(x / l.rast) * l.rast;
    if (zug.art === 'von') return {von: Math.max(0, Math.min(bis - kurz, rund(s))), bis};
    if (zug.art === 'bis') return {von, bis: Math.min(l.ende, Math.max(von + kurz, rund(s)))};
    const a = Math.max(0, Math.min(l.ende - weite, von + rund(s - zug.ab)));
    return {von: a, bis: a + weite};
  }
  function stelle(neu) { if (neu.von !== stand.von || neu.bis !== stand.bis) setzen(neu); }
  function beenden() {
    if (!zug) return;
    zug = null; delete klammer.dataset.zieht; handWeg();
    globalThis.removeEventListener?.('keydown', abbruch, true);
    globalThis.removeEventListener?.('wheel', dreht, true);
  }
  function abbruch(e) {
    if (e.key !== 'Escape' || !zug) return;
    e.preventDefault(); e.stopImmediatePropagation();
    const alt = zug.vorher; beenden(); if (stand) stelle(alt);
  }

  const rad = erstelleKreisrad(), radweg = erstelleRadweg();
  /** Halbiert steht das Ende der Klammer oft schon links von ihm; solange er sich nicht bewegt, gehört ihr das Rad trotzdem. */
  let ruht = null, handUhr = 0;
  function dreht(e) {
    if (zug && !(e.buttons & 1)) beenden();
    const l = stand && stelltMitRad(e) ? lage() : null;
    if (!l) return;
    const k = klammer.getBoundingClientRect(), {clientX: x, clientY: y} = e;
    const trifft = !klammer.hidden && x >= k.left - 6 && x <= k.right + 6 && y >= k.top && y <= k.bottom;
    if (!zug && !trifft && !(ruht && Math.hypot(x - ruht.x, y - ruht.y) < 3)) { ruht = null; return; }
    // Sonst zoomte dasselbe Rad auch noch die Fläche dahinter.
    e.preventDefault(); e.stopPropagation();
    ruht = {x, y};
    const richtung = Math.sign(radweg(e, klammer));
    if (!richtung) return;
    const neu = rad({von: stand.von, bis: stand.bis}, richtung, l.ende, e.timeStamp);
    if (neu) {
      // Ein Haken an der Hand risse das Ende sonst mit dem nächsten Zittern wieder zu ihr; das Band wandert mit der neuen Länge weiter.
      if (zug) Object.assign(zug, {alt: neu, ab: l.schritt(x), still: zug.art !== 'beide'});
      setzen(neu);
    }
    const jetzt = neu ?? stand;
    hand(e, kreisLaenge(jetzt), kreisText(jetzt));
    clearTimeout(handUhr); handUhr = setTimeout(() => { if (!zug) handWeg(); }, HAND_MS); handUhr?.unref?.();
  }
  lineal.addEventListener('wheel', dreht, {capture: true, passive: false});
  klammer.addEventListener('pointerdown', e => {
    e.stopPropagation();
    const art = e.target.dataset?.art, l = lage();
    if (e.button !== 0 || !art || !stand || !l) return;
    e.preventDefault();
    const alt = {von: stand.von, bis: stand.bis};
    zug = {id: e.pointerId, art, alt, vorher: alt, ab: l.schritt(e.clientX)};
    klammer.dataset.zieht = art;
    try { e.target.setPointerCapture?.(e.pointerId); } catch { /* Der Zeiger ist schon weg. */ }
    globalThis.addEventListener?.('keydown', abbruch, true);
    globalThis.addEventListener?.('wheel', dreht, {capture: true, passive: false});
  });
  klammer.addEventListener('pointermove', e => {
    if (!zug || e.pointerId !== zug.id) return;
    e.stopPropagation();
    if (zug.still) return;
    const l = lage(); if (!l || !stand) return;
    const neu = unterDerHand(l, l.schritt(e.clientX));
    stelle(neu); hand(e, kreisText(neu), '');
  });
  for (const art of ['pointerup', 'pointercancel']) klammer.addEventListener(art, e => { if (zug?.id === e.pointerId) { e.stopPropagation(); beenden(); } });
  // Im Lineal setzt ein Klick sonst den Startpunkt, ein Doppelklick nimmt ihn zurück.
  for (const art of ['click', 'dblclick']) klammer.addEventListener(art, e => e.stopPropagation());

  return {klammer, feld, zeichne,
    /** `{von, bis, klingt}` in Schritten des gezeigten Musters, sonst `null`. Derselbe Stand noch einmal kostet nichts. */
    zeige(neu) { if (neu === stand) return; stand = neu; if (!stand) beenden(); zeichne(); }};
}

/**
 * Das Kreisen des Studios. Je Adresse ein Kreis; gezeigt und bedient wird der des offenen Musters.
 *
 * `zeigt()`: was offen ist, `{adresse, projekt, muster, nr, schritte, ppq}` oder `null`.
 */
export function ruesteKreis({zeigt, lauf, kopfAus = () => {}, sende, wahl = () => null, hier = () => 0, ansichten = () => [], melde = () => {},
  starte = () => {}, uhr}) {
  const kreise = new Map();
  let gezeigt = null, bild = null;
  function kreisVon(z) {
    let k = kreise.get(z.adresse);
    if (!k) kreise.set(z.adresse, k = erstelleKreis({sende: ziel => sende(z.adresse, ziel), lauf: () => lauf(z.adresse), melde, ppq: () => zeigt()?.ppq ?? 960, ...(uhr ? {uhr} : {})}));
    return k;
  }
  /** Der Kreis im offenen Muster, sonst `null`. */
  function offen(z = zeigt()) {
    const w = z ? kreise.get(z.adresse)?.wunsch() ?? null : null;
    return w && w.projekt === z.projekt && w.muster === z.muster ? w : null;
  }
  /** Schreibt den Stand in alle Ansichten, wenn er sich geändert hat. `kopf`: der klingende Schritt im offenen Muster. */
  function zeige(kopf = null) {
    // Je Bild gerufen: Solange nie etwas kreiste, kostet das nichts.
    if (!kreise.size) return;
    const w = offen(), klingt = !!w && kopf !== null && kopf >= w.von && kopf < w.bis;
    if (w === gezeigt && klingt === !!bild?.klingt) return;
    gezeigt = w; bild = w ? {von: w.von, bis: w.bis, klingt} : null;
    for (const a of ansichten()) a.kreis?.(bild);
  }
  function setze({von, bis}) {
    const z = zeigt(); if (!z) return;
    const a = Math.max(0, von), b = Math.min(z.schritte, bis);
    if (b - a < KUERZESTER) { melde('Ein Kreis ist mindestens einen Schlag lang'); return; }
    const l = lauf(z.adresse), spielt = !!l && l.projekt === z.projekt && l.folge.some(g => g.muster === z.muster);
    kreisVon(z).setze({projekt: z.projekt, muster: z.muster, von: a, bis: b});
    // Die Klammer steht, bevor die Engine antwortet.
    zeige(bild?.klingt ? a : null);
    melde(`${kreisText({von: a, bis: b})} kreisen${l && !spielt ? `, sobald Muster ${z.nr} spielt` : ''}`);
    if (!l) starte();
  }
  function aus() {
    const z = zeigt(), k = z && kreise.get(z.adresse); if (!k) return false;
    const war = k.aus(); kopfAus(z.adresse); zeige();
    if (war) melde('Kreis aus');
    return war;
  }
  return {
    zeige, setze, aus,
    /** Kreist hier etwas, oder soll es? Auch in einem anderen Muster dieser Adresse. */
    an: () => { const z = zeigt(); return !!(z && kreise.get(z.adresse)?.wunsch()); },
    offen,
    /** Wo es an dieser Adresse kreist oder kreisen soll, auch in einem anderen Muster als dem offenen (`seq-kreis-modell.js`). */
    wo: () => { const z = kreise.size ? zeigt() : null; return (z && kreise.get(z.adresse)?.wo()) ?? null; },
    /** Der Kreis geht aus, sonst an: mit den gewählten Takten, dem letzten Kreis dieses Musters oder dem Takt, in dem man steht.
     * Kreist es in einem anderen Muster, endet das zuerst: Sonst ginge das Stück nicht weiter. */
    umschalten() {
      const z = zeigt(); if (!z) return;
      if (kreise.get(z.adresse)?.wunsch()) { aus(); return; }
      const takt = Math.floor(Math.max(0, Math.min(z.schritte - 1, hier())) / 16) * 16;
      setze(wahl() ?? kreisVon(z).letzter(z.projekt, z.muster) ?? {von: takt, bis: Math.min(z.schritte, takt + 16)});
    },
    /** Das Zeichen an der Taktwahl. */
    schalte(neu) { const w = offen(); if (w && w.von === neu.von && w.bis === neu.bis) aus(); else setze(neu); },
    /** Eben markiert: Reichen die Takte über den Kreis hinaus, zieht er mit. Liegen sie darin, bleibt er stehen, denn dort wird
     * gerade gearbeitet; enger wird er über das Zeichen an der Wahl und über seine Enden. */
    folge(neu) { const w = offen(); if (w && neu && (neu.von < w.von || neu.bis > w.bis)) setze(neu); },
    /** Ein Sprung im Stück, `takt` des Plans ab 0: Führt er aus dem Kreis, endet der. */
    springt(takt) {
      const z = zeigt(), k = z && lauf(z.adresse)?.kreis, t = (takt ?? 0) * 4 * (z?.ppq ?? 960);
      if (!k || t < k.von || t >= k.bis) aus();
    },
    /** Ein Startpunkt im offenen Muster: Liegt er nicht im Kreis, löst er ihn, wie ein Sprung im Stück. Sagt, ob er es tat. */
    startpunkt(schritt) {
      const w = offen();
      return w && schritt >= w.von && schritt < w.bis ? false : aus();
    },
    /** Ein Bericht oder eine Meldung der Engine. */
    bericht() {
      // Nach dem Neuladen kreist vielleicht noch, was diese Seite nie gesetzt hat.
      const z = zeigt(); if (z && lauf(z.adresse)?.kreis) kreisVon(z);
      for (const k of kreise.values()) k.folge();
    },
    vergissLeitung() { for (const k of kreise.values()) k.vergissLeitung(); },
  };
}
