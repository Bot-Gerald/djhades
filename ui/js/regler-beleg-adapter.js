// Aufrufe aus der bestehenden WS-/Statusstrecke. Kein Timer, Poll, DOM oder Fremdpaket.
const QUITTUNG_FELDER = ['nummer', 'streamGeneration', 'annahmeNs', 'schluessel', 'sitzung', 'auftrag'];
const ganz = (n) => Number.isSafeInteger(n) && n >= 0;
const positiv = (n) => ganz(n) && n > 0;
const gleicheQuittung = (a, b) => !!a && !!b && QUITTUNG_FELDER.every((f) => a[f] === b[f]);
const gueltigeQuittung = (q) => !!q && QUITTUNG_FELDER.every((f) => ganz(q[f]))
  && positiv(q.nummer) && positiv(q.streamGeneration) && positiv(q.sitzung);

export function reglerBelegeNeu(maxOffen = 128) {
  if (!positiv(maxOffen) || maxOffen > 512) throw new RangeError('Beleggrenze 1 bis 512');
  const offen = new Map();
  const letzte = new Map();
  let epoche = 0;
  let stream = 0;
  let sitzung = 0;
  function abschluss(p, art, grund, zeile) {
    const aktuell = letzte.get(p.schluessel) === p.id;
    offen.delete(p.id);
    if (aktuell) letzte.delete(p.schluessel);
    return { id: p.id, schluessel: p.schluessel, wert: p.wert, art, grund, aktuell, zeile };
  }
  function leeren(grund) {
    const result = [...offen.values()].map((p) => abschluss(p, 'unbekannt', grund));
    letzte.clear();
    return result;
  }
  return {
    verbindung(neueEpoche, neuerStream) {
      if (!positiv(neueEpoche) || !ganz(neuerStream) || neueEpoche < epoche) return [];
      if (neueEpoche === epoche && neuerStream === stream) return [];
      const result = leeren('Verbindung oder Audiostream hat gewechselt');
      epoche = neueEpoche; stream = neuerStream; sitzung = 0;
      return result;
    },
    vormerken({ id, schluessel, wert, herzschlag, jetzt }) {
      if (!positiv(epoche) || !positiv(stream) || !positiv(id) || !ganz(herzschlag)
          || !ganz(jetzt) || typeof schluessel !== 'string' || schluessel.length > 160
          || offen.has(id) || offen.size >= maxOffen) return false;
      const p = { id, schluessel, wert, herzschlag, jetzt, epoche, stream, quittung: null };
      offen.set(id, p); letzte.set(schluessel, id);
      return true;
    },
    annahme(nachricht, vonEpoche) {
      if (vonEpoche !== epoche || nachricht?.type !== 'reglerAntwort') return null;
      const p = offen.get(nachricht.id);
      if (!p || p.epoche !== vonEpoche || nachricht.streamGeneration !== p.stream) return null;
      if (nachricht.angenommen === false) return abschluss(p, 'abgewiesen', nachricht.message || 'Auftrag abgewiesen');
      const q = nachricht.quittung;
      if (nachricht.angenommen !== true || !gueltigeQuittung(q) || q.auftrag !== p.id
          || q.streamGeneration !== p.stream || q.sitzung !== nachricht.sitzung
          || (sitzung && sitzung !== q.sitzung)) return abschluss(p, 'unbekannt', 'Eigener Annahmebeleg fehlt oder widerspricht');
      sitzung = q.sitzung;
      if (p.quittung && !gleicheQuittung(p.quittung, q)) return abschluss(p, 'unbekannt', 'Annahmebeleg hat gewechselt');
      p.quittung = { ...q };
      return { id: p.id, art: 'angenommen', aktuell: letzte.get(p.schluessel) === p.id };
    },
    abschluesse(nachricht, vonEpoche) {
      const result = [];
      if (vonEpoche !== epoche || nachricht?.type !== 'reglerAbschluesse'
          || nachricht.streamGeneration !== stream || nachricht.sitzung !== sitzung
          || !Array.isArray(nachricht.zeilen) || nachricht.zeilen.length > 64) return result;
      for (const z of nachricht.zeilen) {
        const p = offen.get(z?.quittung?.auftrag);
        if (!p || !p.quittung || !gleicheQuittung(p.quittung, z.quittung)) continue;
        let art = 'unbekannt';
        let grund = 'Audioanwendung nicht einzeln bestätigt';
        if (z.ende === 'angewendet' && z.callbackStream === p.stream
            && positiv(z.ordnungsnummer) && positiv(z.herzschlag) && z.herzschlag > p.herzschlag
            && positiv(z.frames) && positiv(z.rate) && ganz(z.terminalNs) && z.terminalNs >= p.quittung.annahmeNs) {
          art = 'angewendet'; grund = 'Eigener Auftrag im fertigen Audioblock angewendet';
        } else if (z.ende === 'ersetzt' && ganz(z.nachfolger) && ganz(z.terminalNs)
            && z.terminalNs >= p.quittung.annahmeNs) {
          art = 'ersetzt'; grund = 'Zielwert durch einen späteren Auftrag ersetzt';
        } else if (z.ende === 'abgewiesen') {
          // angenommene Own-Antwort und spätere Ablehnung widersprechen: kein Rückschluss auf Audio.
          grund = 'Audiobeleg widerspricht der eigenen Annahme';
        }
        result.push(abschluss(p, art, grund, z));
      }
      return result;
    },
    abriss(vonEpoche) {
      if (vonEpoche !== epoche) return [];
      const result = leeren('Verbindung unterbrochen'); stream = 0; sitzung = 0;
      return result;
    },
    ablaufen(jetzt, frist = 2000) {
      if (!ganz(jetzt) || !positiv(frist)) return [];
      return [...offen.values()].filter((p) => jetzt - p.jetzt >= frist)
        .map((p) => abschluss(p, 'unbekannt', 'Einzelner Audiobeleg noch nicht angekommen'));
    },
    get offen() { return offen.size; },
  };
}
