// Herkunft kommt aus den tatsächlichen Renderleases der Engine. Diese Karte
// beobachtet; sie schreibt weder Herkunft noch Projektzustand.
import { ruesteUmkehr, umkehrAuffrischen } from './schnitt-umkehr.js';
const ZUSTAENDE = new Set(['gueltig', 'veraltet', 'unbekannt', 'nichtverfuegbar']);
const ids = a => Array.isArray(a) && a.every(x => typeof x === 'string' && x.length > 0);
const schluessel = (s, wahl) => JSON.stringify([s.name, s.revision, s.nr, s.absicht,
  s.editRevision ?? null, s.ungesichert, s.konflikt, [...wahl].sort()]);

export function herkunftAntwortGilt(d, s) {
  return d?.v === 1 && d.projekt === s.name && d.revision === s.revision
    && Number.isSafeInteger(d.editRevision) && d.editRevision >= 0
    && (!Number.isSafeInteger(s.editRevision) || d.editRevision === s.editRevision)
    && Array.isArray(d.quellen) && d.quellen.every(q => typeof q?.sourceId === 'string'
      && q.sourceId.length > 0 && typeof q.operation === 'string' && ZUSTAENDE.has(q.status)
      && ids(q.clipIds) && ids(q.trackIds) && (q.regeneration === null
        || (q.regeneration?.tat === 'tonhoeheRegenerieren' && ids(q.regeneration.clipIds)
          && q.regeneration.clipIds.every(id => q.clipIds.includes(id)))));
}

/** Der asynchrone Besitzer; auch die Probe benutzt diesen Controller. */
export function ableitungsController(h) {
  let nr = 0, key = '', aktuell = null, request = null, beendet = false, schreibt = false;
  const basis = () => ({ ...h.stand() });
  const gilt = (n, k) => !beendet && n === nr && k === schluessel(basis(), h.wahl());
  async function auffrischen(neu = false) {
    if (beendet) return;
    const s = basis(), k = schluessel(s, h.wahl());
    if (!neu && key === k) return;
    key = k; aktuell = null;
    request?.abort(); request = null;
    const n = ++nr;
    if (!s.name) { h.zeigen({ phase: 'leer', quellen: [] }); return; }
    if (!s.revision || s.absicht === null || s.ungesichert || s.konflikt) {
      h.zeigen({ phase: 'warten', quellen: [] }); return;
    }
    const controller = new AbortController(); request = controller;
    const timeout = setTimeout(() => controller.abort(), 10000);
    h.zeigen({ phase: 'pruefen', quellen: [] });
    try {
      const d = await h.laden(s, controller.signal);
      if (!gilt(n, k)) return;
      if (!herkunftAntwortGilt(d, s)) throw Error('Die Herkunftsantwort gehört nicht zum angezeigten Projektstand.');
      aktuell = { n, k, d, s };
      h.zeigen({ phase: 'bereit', quellen: d.quellen });
    } catch (e) {
      if (gilt(n, k)) h.zeigen({ phase: 'fehler', quellen: [], text: String(e?.message || e) });
    } finally {
      clearTimeout(timeout);
      if (request === controller) request = null;
    }
  }
  async function regenerieren(sourceId, clipId) {
    const a = aktuell;
    if (schreibt || !a || !gilt(a.n, a.k)) return false;
    const q = a.d.quellen.find(q => q.sourceId === sourceId);
    if (q?.status === 'nichtverfuegbar' || !q?.regeneration?.clipIds.includes(clipId)) return false;
    schreibt = true; aktuell = null;
    h.zeigen({ phase: 'schreiben', quellen: [], text: 'Tonhöhe wird bewusst neu erzeugt …' });
    const bindung = Object.freeze({ name: a.d.projekt, revision: a.d.revision,
      editRevision: a.d.editRevision, nr: a.s.nr, absicht: a.s.absicht, clip: clipId,
      sourceId, gilt: () => gilt(a.n, a.k) });
    let erfolg;
    try { erfolg = await h.regenerieren(clipId, bindung); }
    finally { schreibt = false; if (!beendet) await auffrischen(true); }
    return erfolg !== false;
  }
  return { auffrischen, regenerieren, beenden() {
    beendet = true; ++nr; aktuell = null; request?.abort(); request = null;
  } };
}

let karte = null;
export function ableitungAuffrischen(neu = false) { umkehrAuffrischen(); return karte?.auffrischen(neu); }

export function ruesteAbleitungen(h) {
  if (karte) throw Error('Die Herkunftskarte ist bereits gerüstet.');
  const nachbar = document.getElementById('schnitt-quelle');
  if (!nachbar?.parentNode) return;
  ruesteUmkehr(h);
  const wurzel = document.createElement('section');
  wurzel.id = 'schnitt-ableitungen'; wurzel.className = 'schnitt-quelle'; wurzel.hidden = true;
  wurzel.setAttribute('aria-labelledby', 'schnitt-ableitungen-titel');
  const titel = document.createElement('h2');
  titel.id = 'schnitt-ableitungen-titel'; titel.className = 'schnitt-quelle-titel'; titel.textContent = 'Abgeleitetes Material';
  const stand = document.createElement('p');
  stand.id = 'schnitt-ableitungen-stand'; stand.className = 'schnitt-quelle-text'; stand.setAttribute('role', 'status');
  const liste = document.createElement('div'); liste.id = 'schnitt-ableitungen-liste';
  liste.style.maxHeight = '12rem'; liste.style.overflowY = 'auto';
  liste.tabIndex = 0; liste.setAttribute('aria-label', 'Material und betroffene Clips');
  const pruefen = document.createElement('button');
  pruefen.type = 'button'; pruefen.className = 'knopf knopf-still'; pruefen.id = 'schnitt-ableitungen-pruefen'; pruefen.textContent = 'Herkunft prüfen';
  const name = c => c.name || String(c.pfad).split(/[\\/]/).pop() || c.id;
  const satz = {
    gueltig: 'Gültig — entspricht der geprüften Herkunft.',
    veraltet: 'Veraltet — die ursprüngliche Quelle hat sich geändert. Die bisherige Ableitung bleibt erhalten.',
    unbekannt: 'Herkunft unbekannt — keine prüfbare Renderfassung festgehalten.',
    nichtverfuegbar: 'Quelle nicht verfügbar — die Herkunft lässt sich jetzt nicht prüfen.',
  };
  function zeigen(b) {
    // Nur zeigen, was jemand entscheiden muss: Material, dessen Quelle sich geändert hat oder fehlt. Gültiges braucht keine Zeile.
    const strittig = b.quellen.filter(q => q.status !== 'gueltig');
    wurzel.hidden = strittig.length === 0 && b.phase !== 'schreiben';
    pruefen.disabled = ['pruefen', 'schreiben', 'warten'].includes(b.phase);
    stand.textContent = b.phase === 'warten' ? 'Erst sichern und einen offenen Projektkonflikt klären, dann die Herkunft prüfen.'
      : b.phase === 'pruefen' ? 'Herkunft wird geprüft …'
      : b.phase === 'fehler' ? `Herkunft nicht geprüft: ${b.text}`
      : b.phase === 'schreiben' ? b.text
      : '';
    liste.replaceChildren();
    const clips = h.modell().clips;
    for (const q of strittig) {
      const betroffene = clips.filter(c => q.clipIds.includes(c.id));
      const zeile = document.createElement('section'); zeile.className = 'schnitt-quelle';
      const text = document.createElement('p'); text.className = 'schnitt-quelle-text';
      const art = {freeze:'Eingefroren',tonhoehe:'Tonhöhe',spektrumDaempfung:'Spektrum-Dämpfung',stems:'Stems',stimme:'Stimme (Aglaope)',raumEchoRueckwaerts:'Umgekehrt'}[q.operation] ?? 'Ableitung';
      text.textContent = `${art}: ${satz[q.status]}`;
      const betroffen = document.createElement('p'); betroffen.className = 'schnitt-quelle-text';
      const sichtbar = betroffene.map(c => `„${name(c)}“ (Spur ${c.spur + 1})`);
      const verdeckt = q.clipIds.length - betroffene.length;
      betroffen.textContent = 'Betrifft: ' + sichtbar.join('; ') + (verdeckt ? `${sichtbar.length ? '; ' : ''}${verdeckt} nicht dargestellte Clips` : '');
      zeile.append(text, betroffen);
      if (q.operation === 'freeze') {
        const hinweis = document.createElement('p'); hinweis.className = 'schnitt-quelle-text';
        hinweis.textContent = 'Bewusst erneuern: In der Spur erst Auftauen, dann Einfrieren. Die ursprünglichen Clips kommen zurück.';
        zeile.append(hinweis);
      }
      if (['spektrumDaempfung', 'stems', 'stimme'].includes(q.operation)) {
        const hinweis = document.createElement('p'); hinweis.className = 'schnitt-quelle-text';
        hinweis.textContent = 'Bewusst erneuern: Die ursprüngliche Quelle wählen und die Bearbeitung erneut ausführen. Die bisherige Datei bleibt erhalten.';
        zeile.append(hinweis);
      }
      for (const id of q.regeneration?.clipIds ?? []) {
        const c = betroffene.find(c => c.id === id);
        if (!c) continue; // Keine unsichtbare oder fremde Clipadresse bedienen.
        const knopf = document.createElement('button'); knopf.type = 'button'; knopf.className = 'knopf knopf-still';
        knopf.textContent = `Neu erzeugen: ${name(c)}`;
        knopf.disabled = q.status === 'nichtverfuegbar';
        knopf.addEventListener('click', () => { void karte.regenerieren(q.sourceId, id).catch(e => h.melde(String(e?.message || e))); });
        zeile.append(knopf);
      }
      liste.append(zeile);
    }
  }
  wurzel.append(titel, stand, liste, pruefen); nachbar.parentNode.insertBefore(wurzel, nachbar);
  karte = ableitungsController({
    stand: h.herkunftStand,
    wahl: () => h.gewaehlteClips().map(c => c.id),
    zeigen,
    regenerieren: h.regenerieren,
    laden: async (s, signal) => {
      const antwort = await fetch(`/projekt?name=${encodeURIComponent(s.name)}&format=herkunft&token=${encodeURIComponent(h.token())}`, { cache: 'no-store', signal });
      if (!antwort.ok) throw Error(`Die Engine antwortet mit ${antwort.status}.`);
      if (antwort.headers.get('x-hades-revision') !== s.revision) throw Error('Die Projektfassung hat sich geändert; Ansicht neu laden.');
      return antwort.json();
    },
  });
  pruefen.addEventListener('click', () => { void karte.auffrischen(true); });
  const focus = () => { void karte.auffrischen(true); };
  const quellenAus = h.quellenwechsel(focus);
  window.addEventListener('focus', focus);
  window.addEventListener('pagehide', e => { if (!e.persisted) { karte.beenden(); quellenAus(); window.removeEventListener('focus', focus); } });
  void karte.auffrischen();
}
