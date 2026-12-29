// Die Engine stellt den Plan aus. Ein Fenster bestaetigt ausschliesslich seinen Stand.
import { fokusParken } from './fokus-parken.js';

/** So oft fragt ein laufender Auftrag selbst nach seinem Fortschritt. */
const FORTSCHRITT_MS = 1000;
const key = (s, ids) => JSON.stringify([s.name, s.revision, s.editRevision, s.nr, s.absicht,
  s.ungesichert, s.konflikt, ids]);

export function umkehrController(h) {
  let nummer = 0, plan = null, lauf = null, beendet = false;
  const bild = () => { const s = h.stand(); return { s, key: key(s, h.wahl()) }; };
  const gilt = a => !beendet && a.nummer === nummer && a.key === bild().key;
  function verwerfen() { ++nummer; plan = null; h.zeigen({ phase: 'bereit' }); }
  async function planen(optionen, regenerieren = false) {
    if (lauf || beendet) return false;
    const b = bild(), ids = h.wahl();
    if (!b.s.name || !b.s.revision || b.s.ungesichert || b.s.konflikt || b.s.absicht === null || ids.length !== 1) {
      h.zeigen({ phase: 'fehler', text: 'Einen einzelnen Clip wählen; das Projekt muss gesichert sein.' }); return false;
    }
    const a = { ...b, nummer: ++nummer, clip: ids[0], optionen: structuredClone(optionen), regenerieren };
    plan = null; h.zeigen({ phase: 'plant' });
    try {
      const d = await h.fragen(a.s, { tat: 'ableitungPlanen', clip: a.clip, optionen: a.optionen, regenerieren });
      if (!gilt(a)) return false;
      if (d?.plan?.v !== 1 || d.plan.projekt !== a.s.name || d.plan.revision !== a.s.revision
          || !Number.isSafeInteger(d.plan.editRevision) || d.plan.editRevision < 0
          || Number.isSafeInteger(a.s.editRevision) && d.plan.editRevision !== a.s.editRevision
          || !Number.isSafeInteger(d.plan.frames) || d.plan.frames < 1) {
        throw Error('Renderplan gehört nicht zum angezeigten Projektstand.');
      }
      plan = { ...a, native: d.plan }; h.zeigen({ phase: 'plan', plan: d.plan, text: d.hinweis }); return true;
    } catch (e) { if (gilt(a)) h.zeigen({ phase: 'fehler', text: String(e.message || e) }); return false; }
  }
  async function rendern() {
    const a = plan;
    if (lauf || !a || !gilt(a)) return false;
    // Nummer wird vom Browser je Seite nie wieder verwendet; die Engine weist Wiederholungen ab.
    const auftrag = h.auftragsnummer();
    lauf = { ...a, auftrag, abbruch: false }; plan = null;
    h.zeigen({ phase: 'rechnet', laeuft: true, frames: 0, framesGesamt: a.native.frames });
    const bindung = Object.freeze({ ...a.s, editRevision: a.native.editRevision, clip: a.clip, gilt: () => gilt(a) });
    let schluss = 'Beendet.';
    // Der Fortschritt kommt von selbst.
    const takt = (h.wiederhole ?? setInterval)(() => { void status(); }, FORTSCHRITT_MS);
    takt?.unref?.(); // Nur in Node (Modellproben): Ein offener Auftrag hält den Prozess nicht fest.
    try {
      const ok = await h.uebernehmen({ tat: a.regenerieren ? 'ableitungRegenerieren' : 'ableitungRendern',
        clip: a.clip, optionen: a.optionen, plan: a.native, auftrag }, bindung);
      schluss = ok === false ? 'Nicht eingesetzt.' : 'Liegt als neuer Clip · Strg + Z nimmt ihn zurück';
      return ok !== false;
    } catch (e) { schluss = String(e.message || e); return false; }
    finally { (h.beendeWiederholung ?? clearInterval)(takt); lauf = null; if (!beendet) h.zeigen({ phase: 'bereit', text: schluss }); }
  }
  let fragt = false;
  async function status(abbrechen = false) {
    const a = lauf;
    if (!a || (fragt && !abbrechen)) return;
    if (abbrechen) a.abbruch = true;
    fragt = true;
    try {
      const d = await h.fragen(a.s, { tat: abbrechen ? 'ableitungAbbrechen' : 'ableitungStatus', auftrag: a.auftrag });
      if (lauf !== a || !gilt(a)) return;
      // Solange der Auftrag läuft, bleibt das Formular gesperrt — auch nach „Abbrechen“.
      h.zeigen({ ...d, laeuft: true, abbruch: a.abbruch,
        text: d.meldung || (a.abbruch || d.phase === 'abgebrochen' ? 'Wird abgebrochen …' : '') });
    } catch (e) { if (lauf === a && gilt(a)) h.zeigen({ phase: 'rechnet', laeuft: true, abbruch: a.abbruch, text: String(e.message || e) }); }
    finally { fragt = false; }
  }
  return { planen, rendern, status, verwerfen,
    /** Die Abtastrate der Quelle aus dem letzten gültigen Plan (für die Blenden in ms). */
    planRate: () => plan?.native?.rate ?? null,
    auffrischen() { if (plan && !gilt(plan)) verwerfen(); },
    beenden() { beendet = true; ++nummer; plan = null; },
  };
}

let steuerung = null;
export function umkehrAuffrischen() { steuerung?.auffrischen(); }

/** Eine Wahl aus zwei bis vier Tasten; `.value` wie ein Auswahlfeld. */
function wahl(name, paare) {
  const e = document.createElement('div'); e.className = 'insp-segment'; e.setAttribute('role', 'group'); e.setAttribute('aria-label', name);
  let wert = paare[0][0];
  const zeige = () => { for (const b of e.children) b.setAttribute('aria-pressed', String(b.dataset.wert === wert)); };
  for (const [w, text, titel] of paare) {
    const b = document.createElement('button'); b.type = 'button'; b.className = 'insp-seg'; b.dataset.wert = w; b.textContent = text; if (titel) b.title = titel;
    b.addEventListener('click', () => { if (wert === w) return; wert = w; zeige(); e.dispatchEvent(new Event('change', { bubbles: true })); });
    e.append(b);
  }
  zeige();
  return { element: e, get value() { return wert; }, set value(w) { wert = w; zeige(); } };
}

/** Die Absagen der Engine in den Worten dieses Feldes. */
const klar = (text) => (/nicht genug Platz/.test(text) ? 'Davor ist kein Platz: „Am Anfang“ wählen oder den Clip nach rechts schieben' : text);

/** Rückwärts, mit Hall oder Echo als neuer Clip: die Wahl, ein Knopf, eine Zeile Stand. */
export function ruesteUmkehr(h) {
  const inhalt = document.getElementById('schnitt-umkehr-feld');
  if (!inhalt || !h.umkehrTat || !h.umkehrAdresse) return;
  const neu = (art, klasse, text = '') => { const e = document.createElement(art); e.className = klasse; if (text) e.textContent = text; return e; };
  const art = wahl('Was klingt', [['original', 'Clip'], ['hall', 'Hall', 'Mit dem Hall der Spur'], ['echo', 'Echo', 'Mit dem Echo der Spur'], ['hallEcho', 'Beides', 'Hall und Echo der Spur']]);
  const richtung = wahl('Richtung', [['rueckwaerts', 'Rückwärts'], ['vorwaerts', 'Vorwärts']]);
  const anteil = wahl('Anteil', [['gesamt', 'Mit Clip', 'Der Clip und sein Effekt'], ['nass', 'Nur Effekt', 'Nur was Hall und Echo dazutun']]);
  const position = wahl('Lage', [['davor', 'Endet davor', 'Endet, wo der Clip beginnt: der Sog in den Einsatz'], ['einsatz', 'Am Anfang', 'Beginnt, wo der Clip beginnt']]);
  const zahl = (name, einheit, max, wert, schritt, titel) => {
    const l = neu('label', 'insp-umkehr-zahl'), e = document.createElement('input');
    e.type = 'number'; e.min = '0'; e.max = String(max); e.step = String(schritt); e.value = String(wert); l.title = titel;
    l.append(neu('span', 'insp-bez', name), e, neu('span', 'insp-einheit', einheit));
    return { element: l, feld: e, get value() { return e.value; } };
  };
  const fahne = zahl('Ausklang', 's', 10, 2, 0.1, 'So lange klingen Hall und Echo nach');
  // Blenden in Millisekunden: Die Frames rechnet die Seite mit der Abtastrate der Quelle, die der Plan nennt.
  const ein = zahl('Ein', 'ms', 90000, 0, 10, 'Einblende des neuen Clips');
  const aus = zahl('Aus', 'ms', 90000, 0, 10, 'Ausblende des neuen Clips');
  const mix = wahl('Mischung', [['aus', 'Wie die Spur', 'Hall und Echo so stark wie auf der Spur'], ['an', 'Eigene', 'Eine eigene Stärke für Hall und Echo']]);
  const staerke = zahl('Stärke', '%', 100, 50, 1, 'Anteil von Hall und Echo');
  const zahlen = neu('div', 'insp-umkehr-zahlen'); zahlen.append(ein.element, aus.element, fahne.element, staerke.element);
  const taste = (text, id, titel) => { const b = neu('button', 'ansicht-knopf', text); b.type = 'button'; b.id = id; if (titel) b.title = titel; return b; };
  const los = taste('Als neuen Clip', 'schnitt-umkehr-uebernehmen', 'Rechnet und legt das Ergebnis auf eine neue Spur; Strg + Z nimmt es zurück');
  const erneuern = taste('Neu rechnen', 'schnitt-umkehr-erneuern', 'Die gewählte Ableitung mit diesen Werten neu rechnen');
  const stop = taste('Abbrechen', 'schnitt-umkehr-abbrechen');
  const knoepfe = neu('div', 'schnitt-stems-knoepfe insp-umkehr-taten'); knoepfe.append(los, erneuern, stop);
  const balken = document.createElement('progress'); balken.className = 'insp-umkehr-balken'; balken.max = 1; balken.hidden = true; balken.setAttribute('aria-label', 'Fortschritt');
  const stand = neu('p', 'schnitt-stems-stand'); stand.setAttribute('role', 'status');
  inhalt.append(richtung.element, art.element, anteil.element, mix.element, position.element, zahlen, knoepfe, balken, stand);
  /** Anteil, Mischung, Stärke und Ausklang gelten nur mit Hall oder Echo. */
  const passe = () => {
    const nass = art.value !== 'original';
    for (const e of [anteil.element, mix.element, fahne.element]) e.hidden = !nass;
    staerke.element.hidden = !nass || mix.value !== 'an';
  };
  passe();
  // Der ganze Clip rückwärts beginnt, wo er liegt; Hall und Echo rückwärts sind der Sog davor. Eine eigene Wahl bleibt stehen.
  let lageGewaehlt = false;
  position.value = 'einsatz';
  position.element.addEventListener('change', () => { lageGewaehlt = true; });
  art.element.addEventListener('change', () => { if (!lageGewaehlt) position.value = art.value === 'original' ? 'einsatz' : 'davor'; });
  let auftrag = Math.floor(Math.random() * 0x70000000) + 1;
  steuerung = umkehrController({
    stand: h.herkunftStand, wahl: () => h.gewaehlteClips().map(c => c.id),
    auftragsnummer: () => ++auftrag,
    fragen: async (s, body) => {
      const rumpf = h.mitKanonischenClips ? await h.mitKanonischenClips(s.name, body) : body;
      const a = await fetch(h.umkehrAdresse(s.name, s.revision), { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify(rumpf) });
      if (!a.ok) throw Error(await a.text()); return a.json();
    },
    uebernehmen: h.umkehrTat,
    zeigen: b => {
      // `laeuft`: ein Auftrag besteht noch, auch nach „Abbrechen“.
      const aktiv = b.laeuft === true || ['plant', 'rechnet', 'uebernimmt'].includes(b.phase);
      for (const e of inhalt.querySelectorAll('input, .insp-seg')) e.disabled = aktiv;
      los.disabled = erneuern.disabled = aktiv;
      los.hidden = erneuern.hidden = aktiv; stop.hidden = !aktiv;
      stop.disabled = b.laeuft !== true || b.abbruch === true;
      const rechnet = b.phase === 'rechnet' && b.framesGesamt > 0;
      balken.hidden = !rechnet; if (rechnet) balken.value = (b.frames ?? 0) / b.framesGesamt;
      stand.textContent = klar(b.text || '') || ({ plant: 'Wird vorbereitet …', rechnet: 'Wird gerechnet …', uebernimmt: 'Wird eingesetzt …' }[b.phase] ?? '');
    },
  });
  const optionen = (rate = 0) => ({ art: art.value, rueckwaerts: richtung.value === 'rueckwaerts', nurNass: anteil.value === 'nass',
    fahneS: art.value === 'original' ? 0 : Number(fahne.value), einblendFrames: Math.round(Number(ein.value) * rate / 1000),
    ausblendFrames: Math.round(Number(aus.value) * rate / 1000), position: position.value,
    aufbau: art.value !== 'original' && mix.value === 'an' ? { wert: Number(staerke.value) / 100, ziele: [] } : null });
  /** Die Abtastrate je Quelldatei, sobald ein Plan sie genannt hat. */
  const rateJePfad = new Map();
  async function planeMitZeit(regenerieren) {
    const clip = h.gewaehlteClips()[0], blenden = Number(ein.value) > 0 || Number(aus.value) > 0;
    let rate = clip ? rateJePfad.get(clip.pfad) : undefined;
    if (!rate && blenden) {
      // Die Rate der Quelle kennt erst der Plan: einmal ohne Blenden fragen.
      if (!await steuerung.planen(optionen(0), regenerieren)) return false;
      rate = steuerung.planRate();
      if (clip && rate) rateJePfad.set(clip.pfad, rate);
    }
    return steuerung.planen(optionen(rate ?? 0), regenerieren);
  }
  // Ein Knopf, der sich während seiner Tat sperrt, gibt den Fokus ans Feld statt an <body>, danach zurück.
  const mitFokus = (knopf, tat) => { const zurueck = fokusParken(knopf, inhalt); void Promise.resolve(tat()).finally(zurueck); };
  /** Planen und gleich rechnen: Der Plan bindet den angezeigten Stand, das Ergebnis ist ein Rückgängig-Schritt. */
  const mache = async (regenerieren) => { if (await planeMitZeit(regenerieren)) await steuerung.rendern(); };
  inhalt.addEventListener('change', () => { passe(); steuerung.verwerfen(); });
  los.addEventListener('click', () => mitFokus(los, () => mache(false)));
  erneuern.addEventListener('click', () => mitFokus(erneuern, () => mache(true)));
  stop.addEventListener('click', () => mitFokus(stop, () => steuerung.status(true)));
  window.addEventListener('pagehide', e => { if (!e.persisted) steuerung.beenden(); });
  steuerung.verwerfen();
}
