// Was die Bibliothek über die Quelle eines Clips weiss — der Speicher hinter dem Quell-Abschnitt des Inspektors. Nicht zu
// verwechseln mit `schnitt-quelle.js` (eine fehlende Datei zuordnen).

/** Wie lange eine unbeantwortete Frage gilt, bevor sie fallengelassen wird. */
export const FRAGE_FRIST_MS = 8000;

/** Der Schlüssel eines Pfades: Schrägstriche vereinheitlicht, klein geschrieben (Windows-Pfade kennen keine Schreibung). */
export function pfadSchluessel(pfad) {
  return String(pfad ?? '').replace(/\\/g, '/').toLowerCase();
}

/**
 * Die Suche, die den Eintrag eines Pfades findet: der Ordner, und — wenn der Ordner mehr als eine Antwortseite hat — dazu die
 * Wörter des Dateinamens. Ein Wort mit Anführungszeichen oder Doppelpunkt fällt weg (die Suchsprache läse es als Feld).
 *
 * @param {string} pfad
 * @param {boolean} mitNamen
 * @returns {string}
 */
export function quellSuche(pfad, mitNamen) {
  const s = String(pfad ?? '').replace(/\\/g, '/');
  const i = s.lastIndexOf('/');
  const ordner = i > 0 ? s.slice(0, i) : '';
  const datei = s.slice(i + 1).replace(/\.[^./]+$/, '');
  const worte = mitNamen ? datei.split(/\s+/).filter((w) => w && !/["':]/.test(w)).slice(0, 3) : [];
  return [ordner ? `ordner:"${ordner}"` : '', ...worte].filter(Boolean).join(' ');
}

/**
 * @param {{
 *   sende: (bauer: (id: number) => object) => number|null,
 *   libList: (id: number, suche: string, playlist: null) => object,
 *   jetzt?: () => number,
 * }} h `sende` gibt die Nummer der Frage zurück, `null`, wenn gerade keine Verbindung steht.
 */
export function baueQuellinfo(h) {
  const jetzt = h.jetzt ?? (() => Date.now());
  /** pfadSchluessel → Eintrag der Bibliothek, oder `null` (gefragt und nicht gefunden). */
  const bekannt = new Map();
  /** Nummer der Frage → was sie wissen will. */
  const offen = new Map();
  let letzter = null;

  const merke = (liste) => {
    if (!Array.isArray(liste)) return;
    for (const e of liste) {
      if (e && typeof e.pfad === 'string') bekannt.set(pfadSchluessel(e.pfad), e);
    }
  };

  const fragt = (schluessel) => [...offen.values()].some((o) => o.schluessel === schluessel);

  const frage = (pfad, schluessel, stufe) => {
    const id = h.sende((nr) => h.libList(nr, quellSuche(pfad, stufe === 2), null));
    if (id === null || id === undefined) return;
    offen.set(id, { schluessel, pfad, stufe, seit: jetzt() });
  };

  return {
    /**
     * Was die Bibliothek über diesen Pfad weiss — und stösst die Frage an, wenn sie fällig ist.
     *
     * @param {string} pfad
     * @returns {{zustand: 'offen'|'da'|'fehlt', eintrag: object|null}}
     */
    lies(pfad) {
      const schluessel = pfadSchluessel(pfad);
      if (!schluessel) return { zustand: 'fehlt', eintrag: null };
      for (const [id, o] of offen) if (jetzt() - o.seit > FRAGE_FRIST_MS) offen.delete(id);
      const wechsel = schluessel !== letzter;
      letzter = schluessel;
      const hat = bekannt.has(schluessel);
      if ((!hat || wechsel) && !fragt(schluessel)) frage(pfad, schluessel, 1);
      if (!hat) return { zustand: 'offen', eintrag: null };
      const eintrag = bekannt.get(schluessel);
      return eintrag ? { zustand: 'da', eintrag } : { zustand: 'fehlt', eintrag: null };
    },

    merke,

    /**
     * Gehört diese Antwort dem Speicher? Wenn ja, ist sie hier verbraucht — die Seite lässt die Säule in Ruhe.
     *
     * @param {{id?: number, eintraege?: object[], treffer?: number}} ereignis
     * @returns {boolean}
     */
    nimm(ereignis) {
      const o = offen.get(ereignis?.id);
      if (!o) return false;
      offen.delete(ereignis.id);
      const liste = Array.isArray(ereignis.eintraege) ? ereignis.eintraege : [];
      merke(liste);
      if (bekannt.get(o.schluessel)) return true;
      const abgeschnitten = Number.isFinite(ereignis.treffer) && ereignis.treffer > liste.length;
      // Ein Ordner mit mehr Titeln als eine Antwortseite: ein zweites Mal mit den Wörtern des Namens, bevor „nicht da“ gilt.
      if (abgeschnitten && o.stufe === 1) frage(o.pfad, o.schluessel, 2);
      else bekannt.set(o.schluessel, null);
      return true;
    },

    /** Das Fenster hat den Fokus zurück: Beim nächsten Blick wird neu gefragt, auch für den Pfad, der gewählt bleibt. */
    veraltet() {
      letzter = null;
    },

    offeneFragen() {
      return offen.size;
    },
  };
}
