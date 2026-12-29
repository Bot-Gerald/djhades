/**
 * Gemeinsame Spurauswahl aller Sequenzeransichten. Die Engine führt die bestätigte Wahl je Adresse. Ein eigener Klick wird
 * sofort gezeigt; ältere Statusbilder dürfen ihn nicht zurückdrehen.
 */
export function erstelleSeqStimmwahl(gedaechtnis = null) {
  const orte = new Map();
  let wahlen = [], gemerkt = {};
  try { const g = gedaechtnis?.lies?.(); if (g && typeof g === 'object') gemerkt = {...g}; } catch { /* ohne Gedächtnis: Vorgabe */ }
  const ort = deck => deck || '';
  const merke = (key, stimme) => { if (gemerkt[key] === stimme) return; gemerkt[key] = stimme; gedaechtnis?.schreibe?.(gemerkt); };
  const adresse = deck => deck ? deck.charCodeAt(0) - 97 : 255;
  function eintrag(deck, anzahl) {
    const key = ort(deck);
    if (!orte.has(key)) orte.set(key, {stimme: Math.min(3, anzahl - 1), nr: 0, wunsch: null, wartet: false,
      zurueckZu: Number.isInteger(gemerkt[key]) && gemerkt[key] >= 0 ? gemerkt[key] : null});
    const s = orte.get(key);
    if (s.stimme >= anzahl) { s.stimme = Math.max(0, anzahl - 1); s.nr = 0; }
    return s;
  }
  return {
    stimme: (deck, anzahl) => eintrag(deck, anzahl).stimme,
    bericht(bericht) { wahlen = Array.isArray(bericht?.wahlen) ? bericht.wahlen : []; },
    waehle(deck, stimme, anzahl, id) {
      if (!Number.isInteger(stimme) || stimme < 0 || stimme >= anzahl) return false;
      const s = eintrag(deck, anzahl);
      const alt = wahlen.find(w => w.adresse === adresse(deck));
      s.wunsch = {id, vorher: alt?.nr ?? 0,
        zurueck: s.wunsch?.zurueck ?? {stimme: s.stimme, nr: s.nr}};
      s.stimme = stimme; s.nr = 0; s.wartet = false; s.zurueckZu = null;
      merke(ort(deck), stimme);
      return true;
    },
    absage(id) {
      // Eine Absage ohne Kennung gehört keinem Wunsch; ohne die Frage nach `wunsch` träfe sie jeden Ort, der gerade keinen hat.
      for (const [key, s] of orte) if (s.wunsch && s.wunsch.id === id) {
        Object.assign(s, s.wunsch.zurueck); s.wunsch = null; merke(key, s.stimme);
      }
    },
    abgleichen(deck, anzahl, darfWechseln = () => true) {
      const s = eintrag(deck, anzahl);
      const w = wahlen.find(w => w.adresse === adresse(deck));
      s.wartet = false;
      if (s.zurueckZu !== null && s.zurueckZu < anzahl && (s.zurueckZu === s.stimme || darfWechseln())) { s.stimme = s.zurueckZu; s.nr = 0; s.zurueckZu = null; }
      if (!w || !Number.isInteger(w.nr) || w.nr <= 0 || !Number.isInteger(w.stimme) || w.stimme < 0) return;
      if (s.wunsch && w.nr === s.wunsch.vorher) return;
      if (w.stimme >= anzahl) { s.wartet = true; return; }
      if (w.nr === s.nr && w.stimme === s.stimme) return;
      if (w.stimme !== s.stimme && !darfWechseln()) { s.wartet = true; return; }
      s.stimme = w.stimme; s.nr = w.nr; s.wunsch = null; s.zurueckZu = null;
      merke(ort(deck), w.stimme);
    },
    anzeige(deck, anzahl) {
      const s = eintrag(deck, anzahl);
      return {adresse: adresse(deck), stimme: s.stimme, nr: s.nr, wartet: s.wartet};
    },
    verbindungReset() {
      // Nach einem Engine-Neustart kann dieselbe Nummer eine andere Wahl sein. Die Spur selbst bleibt gemeint.
      for (const s of orte.values()) { s.zurueckZu ??= s.stimme; s.nr = 0; s.wunsch = null; s.wartet = false; }
      wahlen = [];
    },
  };
}
