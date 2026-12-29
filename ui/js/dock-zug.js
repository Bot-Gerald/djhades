// Während die Hand am Dock zieht, behalten die Bilder darin ihre Bildpunkte.
//
// Jede neue Höhe legte sonst alle Leinwände neu an: Der Browser gibt ihren Speicher auf der Grafikkarte frei, holt neuen und
// zeichnet jedes Bild von vorn.

/** So lange muss die Hand stillhalten, bis die Bilder schon vor dem Loslassen scharf werden. */
const RUHE_MS = 110;
/** Weiter wird kein Bild gestreckt: Wer das zugeklappte Dock aufzieht, sähe sonst drei Bildzeilen auf zweihundert. */
const HOECHSTENS = 2;

let zieht = false, uhr = 0;
const wartende = new Set();

function loese() {
  clearTimeout(uhr);
  zieht = false;
  const alle = [...wartende];
  wartende.clear();
  for (const hole of alle) hole();
}

/** Vom Griff des Docks: `true` bei jeder neuen Höhe, `false` beim Loslassen, wenn die Höhe feststeht. */
export function dockBewegt(ja) {
  if (!ja) { loese(); return; }
  clearTimeout(uhr);
  zieht = true;
  uhr = setTimeout(loese, RUHE_MS);
}

/**
 * Ein `ResizeObserver` für Leinwände, die ihr Stylesheet auf die Größe ihres Platzes zieht (`width:100%`, `height:100%`).
 * Er meldet wie jeder andere, nur ruht er, solange am Dock gezogen wird, und holt danach jedes wartende Maß einmal nach,
 * nach dem Setzen der Seite und vor dem Malen: Zwischen gestreckt und scharf liegt kein leeres Bild.
 * @param {(eintraege: ResizeObserverEntry[]) => void} ruf
 */
export function groessenWaechter(ruf) {
  const wie = new WeakMap(), hoehe = new WeakMap(), offen = new Set();
  const waechter = new ResizeObserver((liste) => {
    const jetzt = [];
    for (const e of liste) {
      const h = e.contentRect?.height ?? 0, war = hoehe.get(e.target) ?? 0;
      if (zieht && war > 0 && h > war / HOECHSTENS && h < war * HOECHSTENS) { offen.add(e.target); wartende.add(hole); continue; }
      offen.delete(e.target);
      hoehe.set(e.target, h);
      jetzt.push(e);
    }
    if (jetzt.length) ruf(jetzt);
  });
  function hole() {
    for (const el of offen) if (wie.has(el)) { waechter.unobserve(el); waechter.observe(el, wie.get(el)); }
    offen.clear();
  }
  return {
    observe(el, o) { waechter.observe(el, o); wie.set(el, o); },
    unobserve(el) { wie.delete(el); offen.delete(el); waechter.unobserve(el); },
    disconnect() { offen.clear(); wartende.delete(hole); waechter.disconnect(); },
  };
}
