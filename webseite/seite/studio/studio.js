// Das Studio der Seite: ein Druck auf das Bild eines Geräts, und das echte Gerät füllt den Schirm und spielt mit. Hier steht nur die Tür: das
// Blatt, der Name, Blättern und Schließen.

/** Die 18 Geräte in der Reihenfolge der Seite: Geräteart im Katalog und Name. */
const GERAETE = [['clubdrums', 'Thanatos'], ['analogdrums', 'Kerberos'], ['percussion', 'Asphodelos'], ['acidbass', 'Charon'], ['monosynth', 'Lethe'], ['phasesynth', 'Empusa'], ['stringbass', 'Tantalos'], ['wavetable', 'Phlegethon'], ['choir', 'Threnos'],
  ['supersaw', 'Makaria'], ['tutti', 'Hekate'], ['strings', 'Klotho'], ['brass', 'Misenos'], ['keys', 'Elpenor'], ['guitar', 'Tisiphone'], ['lightdrums', 'Hypnos'], ['slicer', 'Kokytos'], ['transitionfx', 'Styx']];
/** Die drei Stücke, in denen sie spielen können; das erste läuft, wenn das Blatt aufgeht. */
const STUECKE = [['spacerace', 'SpaceRace'], ['spacechase', 'SpaceChase'], ['spacedrive', 'SpaceDrive']];
const EN = document.documentElement.lang === 'en', wort = (de, en) => (EN ? en : de);
const zeichen = (pfad) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${pfad}"/></svg>`;
const NETZ = wort('Das kam nicht ganz an. Versuch es noch einmal.', 'That did not arrive completely. Try again.');
/** Das Blatt: eine Zeile, das Gerät, die Klaviatur. */
const GERUEST = `<div class="st-kopf">
  <button type="button" class="st-rund" data-teil="zu" aria-label="${wort('Schließen', 'Close')}">${zeichen('M6 6l12 12M18 6L6 18')}</button>
  <div class="st-name"><button type="button" class="st-rund" data-blatt="-1" aria-label="${wort('Voriges Gerät', 'Previous device')}">${zeichen('M14.5 5.5L8 12l6.5 6.5')}</button><h2 id="studio-name" data-teil="name" aria-live="polite"></h2><button type="button" class="st-rund" data-blatt="1" aria-label="${wort('Nächstes Gerät', 'Next device')}">${zeichen('M9.5 5.5L16 12l-6.5 6.5')}</button></div>
  <div class="st-lauf"><button type="button" class="st-start" data-teil="start">${zeichen('M8 5v14l11-7z')}<span>${wort('Anhören', 'Listen')}</span>${zeichen('M7 7h10v10H7z')}<span>${wort('Anhalten', 'Stop')}</span></button>
    <div class="st-titel" data-teil="titelwahl" role="group" aria-label="${wort('Stück', 'Song')}">${STUECKE.map(([k, titel], i) => `<button type="button" value="${k}" aria-pressed="${!i}" aria-label="${titel}" title="${titel}"><img src="${new URL(`../../bild/tracks/${k}.webp`, import.meta.url).href}" width="40" height="40" alt=""></button>`).join('')}</div>
    <button type="button" class="st-solo" data-teil="solo" aria-pressed="false">Solo</button>
    <label class="st-laut">${zeichen('M4 9.5h3.5L12 6v12l-4.5-3.5H4zM15.5 9.3a3.8 3.8 0 010 5.4M18 7a7 7 0 010 10')}<input type="range" min="0" max="100" value="80" data-teil="laut" aria-label="${wort('Lautstärke', 'Volume')}"></label></div>
</div>
<i class="st-linie" aria-hidden="true"></i>
<p class="st-hinweis" data-teil="hinweis" role="status" hidden></p>
<div class="st-fenster" data-teil="fenster"></div>
<div class="st-tasten" data-teil="tasten"></div>`;
/** Wer hier den Fokus hat, braucht die Pfeiltasten selbst: Regler, Felder, Listen und die Flächen im Gerät. */
const NIMMT_PFEILE = 'input, select, textarea, [contenteditable], [role="slider"], [role="gridcell"], [role="listbox"], [role="menu"], [tabindex]:not([data-teil="studio"])';

/**
 * Richtet das leere Blatt `wurzel` ein; `geweckt` ist der Ton, den die Seite beim Druck geweckt hat. Zurück kommt, womit die Seite es bedient: `oeffne(art)`, `schliesse()`, `offen()` (die Geräteart im Bild oder
 * `null`), `spielt()` und `beiLauf(fn)`, das bei jedem Anhören und Anhalten läuft.
 */
export function starteStudio(wurzel, geweckt = null) {
  wurzel.innerHTML = GERUEST;
  wurzel.tabIndex = -1;
  wurzel.setAttribute('aria-labelledby', 'studio-name');
  const teil = (name) => wurzel.querySelector(`[data-teil="${name}"]`), hoerer = new Set(), hinweis = teil('hinweis');
  let art = null, werkstatt = null, kommt = false, davor = null, still = [];

  /** Holt die Werkstatt, einmal. Geht es schief, sagt das Blatt, woran es liegt, und der nächste Druck versucht es neu. */
  async function hole() {
    kommt = true;
    wurzel.dataset.laedt = 'true';
    // Der Ton wird im selben Zug wie der Druck geweckt: Manche Browser erlauben es nur dann. Blieb er stumm, weckt ihn der nächste Druck.
    const kontext = geweckt ?? (globalThis.AudioContext ? new AudioContext({ latencyHint: 0.02 }) : null), wecke = () => void kontext?.resume();
    geweckt = null; wecke();
    for (const w of ['click', 'touchend', 'keydown']) wurzel.addEventListener(w, wecke);
    try {
      const { baueWerkstatt } = await import('./werkstatt.js');
      werkstatt = await baueWerkstatt(wurzel, { kontext, netz: NETZ, beiLauf: (ja) => { for (const f of hoerer) f(ja); } });
      if (art) werkstatt.oeffne(art);
    } catch (fehler) {
      console.error(fehler);
      void kontext?.close().catch(() => {});
      kommt = false;
      hinweis.textContent = globalThis.AudioWorkletNode && globalThis.WebAssembly && globalThis.DecompressionStream ? NETZ
        : isSecureContext ? wort('Dieser Browser kann die Geräte nicht spielen. Mit einem aktuellen Chrome, Edge, Firefox oder Safari geht es.', 'This browser cannot play the devices. A current Chrome, Edge, Firefox or Safari can.')
          : wort('Der Browser spielt die Geräte nur unter einer Adresse mit https.', 'The browser only plays the devices on an address with https.');
      hinweis.hidden = false;
    }
    for (const w of ['click', 'touchend', 'keydown']) wurzel.removeEventListener(w, wecke);
    delete wurzel.dataset.laedt;
  }

  function oeffne(neu) {
    const name = GERAETE.find(([a]) => a === neu)?.[1];
    if (!name) return;
    art = neu;
    teil('name').textContent = name;
    if (wurzel.hidden) {
      davor = document.activeElement;
      wurzel.hidden = false;
      // Die Seite dahinter ruht: Sie rollt nicht, und Tab bleibt im Blatt.
      document.documentElement.style.overflow = 'hidden';
      for (let e = wurzel; e !== document.body; e = e.parentElement) for (const g of e.parentElement.children) if (g !== e && !g.inert) { g.inert = true; still.push(g); }
      wurzel.focus({ preventScroll: true });
    }
    if (werkstatt) werkstatt.oeffne(neu); else if (!kommt) { hinweis.hidden = true; void hole(); }
  }
  function schliesse() {
    if (wurzel.hidden) return;
    art = null;
    werkstatt?.schliesse();
    wurzel.hidden = true; hinweis.hidden = true;
    document.documentElement.style.overflow = '';
    for (const g of still) g.inert = false;
    still = [];
    davor?.focus?.({ preventScroll: true });
  }
  const blaettere = (um) => oeffne(GERAETE[(GERAETE.findIndex(([a]) => a === art) + um + GERAETE.length) % GERAETE.length][0]);

  teil('zu').addEventListener('click', schliesse);
  for (const k of wurzel.querySelectorAll('[data-blatt]')) k.addEventListener('click', () => blaettere(Number(k.dataset.blatt)));
  document.addEventListener('keydown', (e) => {
    if (wurzel.hidden || e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.key === 'Escape') { e.preventDefault(); schliesse(); return; }
    const um = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (!um || e.target.closest?.(NIMMT_PFEILE)) return;
    e.preventDefault();
    blaettere(um);
  });
  return { oeffne, schliesse, offen: () => art, spielt: () => werkstatt?.spielt() ?? false, beiLauf(f) { hoerer.add(f); } };
}
