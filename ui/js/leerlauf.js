// Vorarbeit in der Ruhe: Was der nächste Klick zeigt, ist schon gebaut.
//
// `imLeerlauf(kennung, tat, reihe)` stellt eine Vorarbeit an, die kleinste `reihe` zuerst.

/** So viel muss ein Bild übrig lassen, damit ein Schritt beginnt. */
const FREI_MS = 6;
/** Im Lauf muss die Lücke größer sein, dazwischen bleiben Bilder ganz frei, und ein längerer Schritt kommt dort kein zweites Mal vor. */
const FREI_LAUF_MS = 8, PAUSE_LAUF_MS = 50, HOECHSTENS_LAUF_MS = 9;
/** Ein voller Bildschirm lässt je Bild weniger übrig: Nach so vielen vergeblichen Bildern geht es trotzdem einen Schritt weiter. */
const GEDULD = 20;
/** Nach einem Griff gehört die nächste Zeit seiner Antwort. */
const NACH_GRIFF_MS = 350;
/** So bald fragt wartende Vorarbeit nach, ob sie weiter darf; je länger sie wartet, desto seltener. */
const FRAGE_MS = 300, FRAGE_HOECHSTENS_MS = 2400;

/** `{ kennung, tat, reihe, imLauf, lauf }`, nach `reihe` geordnet; `lauf` ist der begonnene Iterator. */
let schlange = [];
let ruht = () => false;
let uhr = 0, unterwegs = false, vergeblich = 0, frage = FRAGE_MS, griffBis = 0, zeiger = false, hoert = false;
const tasten = new Set();

function hoere() {
  if (hoert || typeof globalThis.addEventListener !== 'function') return;
  hoert = true;
  const am = { capture: true, passive: true }, griff = () => { griffBis = performance.now() + NACH_GRIFF_MS; };
  const wenn = (art, tut) => globalThis.addEventListener(art, tut, am);
  wenn('pointerdown', () => { zeiger = true; griff(); });
  for (const art of ['pointerup', 'pointercancel']) wenn(art, () => { zeiger = false; griff(); });
  // Außerhalb des Fensters losgelassen meldet niemand; die nächste Bewegung ohne Taste sagt es.
  wenn('pointermove', (e) => { if (zeiger && !e.buttons) zeiger = false; });
  wenn('wheel', griff);
  wenn('keydown', (e) => { tasten.add(e.code); griff(); });
  wenn('keyup', (e) => { tasten.delete(e.code); griff(); });
  wenn('blur', () => { zeiger = false; tasten.clear(); });
}

function plane(ms = 0) {
  if (uhr || unterwegs || !schlange.length) return;
  if (ms) { uhr = setTimeout(() => { uhr = 0; plane(); }, ms); return; }
  unterwegs = true;
  // Erst das nächste Bild, dann seine Restzeit: So liegt zwischen zwei Schritten immer eine gesetzte Seite.
  requestAnimationFrame(() => requestIdleCallback(schritt));
}

function schritt(frist) {
  unterwegs = false;
  if (!schlange.length) return;
  const lage = zeiger || tasten.size || performance.now() < griffBis ? false : ruht(), spielt = lage === 'lauf';
  const a = spielt ? schlange.find((x) => x.imLauf) : schlange[0];
  if (!lage || !a) { plane(frage); frage = Math.min(FRAGE_HOECHSTENS_MS, frage * 1.5); return; }
  frage = FRAGE_MS;
  if (spielt && frist.timeRemaining() < FREI_LAUF_MS) { plane(PAUSE_LAUF_MS); return; }
  if (!spielt && frist.timeRemaining() < FREI_MS && (vergeblich += 1) < GEDULD) { plane(); return; }
  vergeblich = 0;
  const von = performance.now();
  let fertig = true;
  try {
    if (a.lauf === undefined) a.lauf = a.tat() ?? null;
    if (typeof a.lauf?.next === 'function') fertig = a.lauf.next().done === true;
  } catch (fehler) {
    // Der Klick baut es dann selbst und zeigt den Fehler dort, wo er hingehört.
    console.error(`Vorarbeit „${a.kennung}“ abgebrochen`, fehler);
  }
  performance.measure?.(`vorab ${a.kennung}`, { start: von });
  if (fertig) schlange = schlange.filter((x) => x !== a);
  if (spielt && performance.now() - von > HOECHSTENS_LAUF_MS) a.imLauf = false;
  plane(spielt ? PAUSE_LAUF_MS : 0);
}

/** Wer das Studio hält, sagt hier, ob Vorarbeit weitergehen darf: `true` in der Ruhe, `'lauf'` im laufenden Stück, sonst `false`. */
export function leerlaufRuhe(fn) { ruht = fn; }

/**
 * Stellt eine Vorarbeit an. Dieselbe Kennung ersetzt die vorige, auch eine angefangene.
 * @param {string} kennung
 * @param {() => (Iterator<any>|void)} tat
 * @param {number} [reihe]
 * @param {{ imLauf?: boolean }} [wie] `imLauf`: Jeder Schritt ist klein genug, um auch im laufenden Stück zu geschehen
 */
export function imLeerlauf(kennung, tat, reihe = 50, { imLauf = false } = {}) {
  if (typeof globalThis.requestIdleCallback !== 'function') return;
  hoere();
  for (const a of schlange) if (a.kennung === kennung) a.lauf?.return?.();
  schlange = [...schlange.filter((a) => a.kennung !== kennung), { kennung, tat, reihe, imLauf }].sort((a, b) => a.reihe - b.reihe);
  plane();
}

export const leerlaufWartet = () => schlange.length;

/**
 * Tut etwas gleich nach dem nächsten Bild der Seite, spätestens am Anfang des übernächsten: Erst sieht man die Antwort, dann kommt der
 * Rest. Keine Uhr: Nach einem Klick lässt der Browser Uhren warten, bis das Bild auf dem Schirm steht, etwa zwei Bilder lang. Ohne
 * Bilder (Proben in Node) geschieht es sofort.
 */
export function nachDemBild(tat) {
  const bild = globalThis.requestAnimationFrame;
  if (typeof bild !== 'function') { tat(); return; }
  bild(() => {
    let getan = false;
    const einmal = () => { if (!getan) { getan = true; tat(); } };
    globalThis.scheduler?.postTask?.(einmal, { priority: 'user-blocking' })?.catch?.((fehler) => { console.error('Nach dem Bild', fehler); });
    bild(einmal);
  });
}
