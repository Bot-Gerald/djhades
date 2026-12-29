// Die Uhr zwischen Engine und Bild.
//
// Rein: kein DOM, kein Zeitgeber; die Zeiten kommen als `performance.now()` herein.

export const HOER_AB_MS = 15;
/** Mehr meldet kein Gerät; ein größerer Wert ist eine kaputte Uhr und ändert nichts. */
const HOER_HOECHSTENS_MS = 1500;
/** Springt die Latenz um mehr als das (anderes Gerät), gilt sie sofort; darunter gleitet sie mit einem Fünftel je Bericht. */
const HOER_SPRUNG_MS = 40;
/** Ändert die Engine ihren Vorrat, rechnet sie einen Augenblick lang voraus oder gar nicht: So viele Berichte gilt die Latenz roh. */
const VORRAT_BERICHTE = 3;
/**
 * Trägt der Vorrat einen Halt, meldet der Block danach eine viel kleinere Latenz, obwohl der Ton durchläuft. Bei gleichem Vorrat gilt
 * eine kleinere darum erst, wenn so viele Berichte hintereinander sie nennen.
 */
const KLEINER_BERICHTE = 4;

/** Der Versatz zwischen gemeldeter und gehörter Stelle in Millisekunden. */
export function erstelleHoerVersatz() {
  let ms = 0, vorrat = null, roh = 0, kleiner = 0;
  return {
    /** `vorratMs`: wie viel davon die Engine selbst vorhält. */
    melde(latenzMs, vorratMs) {
      if (!Number.isFinite(latenzMs) || latenzMs < 0 || latenzMs > HOER_HOECHSTENS_MS) return ms;
      const soll = latenzMs < HOER_AB_MS ? 0 : latenzMs;
      if (Number.isFinite(vorratMs)) {
        if (vorrat !== null && vorratMs !== vorrat) roh = VORRAT_BERICHTE;
        vorrat = vorratMs;
        kleiner = roh === 0 && soll < ms ? kleiner + 1 : 0;
        if (kleiner > 0 && kleiner < KLEINER_BERICHTE) return ms;
      }
      ms = roh > 0 || Math.abs(soll - ms) > HOER_SPRUNG_MS || ms === 0 || soll === 0 ? soll : ms + (soll - ms) * 0.2;
      if (roh > 0) roh -= 1;
      return ms;
    },
    ms: () => ms,
  };
}

/** So viele Berichte tragen die Uhr (rund 1,2 s). */
const UHR_FENSTER = 12;
/** Liegen so viele Berichte hintereinander gleichmäßig später, hat die Ausgabe selbst ausgesetzt: neue Basis. */
const UHR_VERSCHOBEN = 4, UHR_VERSCHOBEN_MS = 60, UHR_STABIL_MS = 30;

/** Rechnet Geräteframes in `performance.now()`-Zeit um.
 *
 * Ankunft minus Framezeit schwankt nur nach oben (Leitung, Hauptfaden); das Minimum eines kurzen Fensters ist die wahre
 * Lage, und ein Schub gestauter Berichte ändert daran nichts. Setzt dagegen die Ausgabe aus, liegen alle folgenden
 * Berichte um denselben Betrag später: Dann gilt nach vier Berichten die neue Lage. */
export function erstelleBerichtsuhr() {
  let strom = null, rate = 0, basis = 0, abstaende = [];
  return {
    /** Nimmt einen Bericht auf: `frame` ist der Anfang des zuletzt begonnenen Blocks. `false`, wenn er nichts sagt. */
    bericht(stromNr, frame, abtastrate, jetzt) {
      if (!(abtastrate > 0) || !Number.isFinite(frame) || !Number.isFinite(jetzt)) return false;
      if (stromNr !== strom || abtastrate !== rate) { strom = stromNr; rate = abtastrate; abstaende = []; }
      abstaende.push(jetzt - frame / abtastrate * 1000);
      if (abstaende.length > UHR_FENSTER) abstaende.shift();
      basis = Math.min(...abstaende);
      const letzte = abstaende.slice(-UHR_VERSCHOBEN), frueh = Math.min(...letzte);
      if (letzte.length === UHR_VERSCHOBEN && frueh > basis + UHR_VERSCHOBEN_MS && Math.max(...letzte) - frueh < UHR_STABIL_MS) {
        abstaende = letzte; basis = frueh;
      }
      return true;
    },
    zeit: (stromNr, frame) => stromNr === strom && abstaende.length && Number.isFinite(frame) ? frame / rate * 1000 + basis : null,
    /** Millisekunden je Frame dieses Stroms, `null` ohne Rate. */
    jeFrame: stromNr => stromNr === strom && rate > 0 ? 1000 / rate : null,
    leeren() { strom = null; rate = 0; abstaende = []; },
  };
}

/** Der Bericht als Eingabe der Uhr: `ereignisse.geraeteframe` steht am Ende des begonnenen Blocks (`ende`), sein Anfang
 * liegt eine Blocklänge davor (`frame`). Ohne Ereignisleitung (kein Audio, ältere Engine) `null`. */
export function berichtsframe(status) {
  const ende = status?.ereignisse?.geraeteframe, strom = status?.ereignisse?.streamEpoche, rate = status?.audio?.abtastrate;
  if (!Number.isFinite(ende) || !(rate > 0)) return null;
  const block = Number.isFinite(status.audio.pufferFrames) ? status.audio.pufferFrames : 0;
  return { strom, frame: Math.max(0, ende - block), ende, rate };
}

// ── Die gehörte Stelle eines Decks ───────────────────────────────────

/** Weiter zurück als der größte Versatz liest niemand; ältere Berichte fallen weg. */
const VERLAUF_MS = HOER_HOECHSTENS_MS + 500;
/** Ab dieser Abweichung zwischen Fortschreibung und nächstem Bericht ist es ein Sprung (Hotcue, Seek, Cue, Stopp). */
const SPRUNG_S = 0.15;

const falte = (x, s) => (s && x >= s.bis ? s.von + (x - s.von) % (s.bis - s.von) : x);

/**
 * Die Deckposition, die jetzt zu hören ist.
 *
 * Eine bloße Rechnung „Stelle minus Latenz“ ginge an jeder Naht fehl. Es gilt: Eine Schleife wird gehört — nach ihrem
 * Rücksprung klingt noch ihr Ende, also zeigt der Kopf es.
 */
export function erstelleHoerLage(rate) {
  let punkte = [], dauer = null;
  const vor = (p, t) => falte(p.pos + (t - p.t) / 1000 * p.rate, p.schleife);
  /** Passt `b` zur Fortschreibung von `a`? Start und Halt liegen irgendwo zwischen beiden. */
  function gesprungen(a, b) {
    const weg = (b.t - a.t) / 1000 * Math.max(a.rate, b.rate);
    if (a.rate > 0 !== b.rate > 0) return b.pos < a.pos - SPRUNG_S || b.pos - a.pos > weg + SPRUNG_S;
    const d = Math.abs(b.pos - vor(a, b.t)), l = a.schleife ? a.schleife.bis - a.schleife.von : 0;
    return Math.min(d, l ? Math.abs(l - d) : d) > SPRUNG_S;
  }
  return {
    /** Ein Statusbericht dieses Decks, `t` seine Entstehungszeit. Ein anderer Titel beginnt neu. */
    bericht(deck, t) {
      const pos = deck?.positionS;
      if (!deck?.hatTrack || !Number.isFinite(pos) || !Number.isFinite(t)) { punkte = []; dauer = null; return; }
      if (deck.dauerS !== dauer) { dauer = deck.dauerS; punkte = []; }
      const { loopVonS: von, loopBisS: bis } = deck, a = punkte.at(-1);
      const schleife = deck.loopAn && bis > von && pos >= von && pos < bis ? { von, bis } : null;
      // Die Uhr kann eine Entstehungszeit um Millisekunden verschieben; überholen dürfen Berichte einander nicht.
      const b = { t: a ? Math.max(t, a.t) : t, pos, rate: rate(deck), schleife, sprung: false };
      if (a) {
        if (!a.schleife && schleife && a.pos >= von && a.pos < bis) a.schleife = schleife;
        b.sprung = gesprungen(a, b);
      }
      punkte.push(b);
      while (punkte.length > 2 && punkte[1].t < t - VERLAUF_MS) punkte.shift();
    },
    verschiebe(ms) { for (const p of punkte) p.t -= ms; },
    /** Die gehörte Stelle in Dateisekunden, `null` ohne Bericht. */
    lies(jetzt, versatzMs) {
      const t = jetzt - versatzMs;
      let i = punkte.length - 1;
      if (i < 0) return null;
      for (; i > 0 && punkte[i].t > t; i--) if (punkte[i].sprung) return punkte[i].pos;
      const a = punkte[i], b = punkte[i + 1];
      if (a.t > t) return a.pos;
      if (!b) return vor(a, t);
      if (!(a.rate > 0) && b.rate > 0) return Math.max(a.pos, b.pos - (b.t - t) / 1000 * b.rate);
      if (a.rate > 0 && !(b.rate > 0)) return Math.min(a.pos + (t - a.t) / 1000 * a.rate, b.pos);
      return vor(a, t);
    },
    /** Rollt nach dem Anhalten noch aus, was schon in der Ausgabe liegt? Dann braucht die Anzeige weiter Bilder. */
    rollt(jetzt, versatzMs) {
      const t = jetzt - versatzMs;
      let i = punkte.length - 1;
      if (i < 0 || punkte[i].rate > 0) return false;
      while (i > 0 && !(punkte[i - 1].rate > 0)) { if (punkte[i].sprung) return false; i--; }
      return i > 0 && !punkte[i].sprung && punkte[i].t > t;
    },
  };
}

/** Der gehörte Kopf einer Ansicht, die ihre gerechnete Stelle selbst fortschreibt: Ohne Versatz ist es wörtlich diese.
 * `halteMs` nach dem letzten Bericht steht er wie sie; weiter zu laufen wäre erfunden. */
export function gehoerterKopf(pult, deck, jetzt, { gerechnetS, berichtMs, halteMs, dauerS }) {
  const s = pult.position(deck, Math.min(jetzt, berichtMs + halteMs));
  if (s === null) return gerechnetS;
  return dauerS > 0 ? Math.min(s, dauerS) : s;
}

/** Messwerte, die erst gelten, wenn man sie hört: `nimm` legt einen mit seiner Hörzeit zurück, `faellig` gibt alle heraus,
 * die `jetzt` klingen, in ihrer Reihenfolge. */
export function erstelleHoerSchlange() {
  let warten = [];
  return {
    nimm(wert, ab) { warten.push({ wert, ab }); },
    faellig(jetzt) {
      const n = warten.findIndex((w) => w.ab > jetzt);
      return warten.splice(0, n < 0 ? warten.length : n).map((w) => w.wert);
    },
    leeren() { warten = []; },
  };
}

// ── Der gehörte Schritt des Rasters ────────────────────────────

/** So viele Schritte Abweichung sind ein Neustart oder ein Tempowechsel und keine Unschärfe. */
const SCHRITT_SPRUNG = 2;
/** Nennt die Engine länger denselben Schritt, steht das Raster (es klingt eine Zeitlinie, `laeuft` gilt für beide). */
const SCHRITT_STEHT = 1.6;

/** Der Schritt (ab 0), der jetzt zu hören ist, aus `sequenzer.schritt` und `sequenzer.bpm`.
 *
 * Der Bericht nennt nur, welcher Schritt läuft, nicht wie weit er ist. Darum führt diese Rechnung eine eigene Lage, und
 * jeder Bericht klemmt sie in den Schritt, den er nennt: Nach wenigen Berichten stimmt sie auf Millisekunden, und die Marke
 * rückt gleichmäßig vor, statt an jedem Bericht um einen Schritt zu zittern. */
export function erstelleHoerSchritt(schritte = 16) {
  const falten = x => ((x % schritte) + schritte) % schritte;
  let st = null, gezeigt = null;
  return {
    bericht(sequenzer, t) {
      const g = sequenzer?.schritt, jeMs = sequenzer?.bpm * 4 / 60000;
      if (!sequenzer?.laeuft || !Number.isInteger(g) || !(jeMs > 0)) { st = null; gezeigt = null; return; }
      const seit = st?.g === g ? st.seit : t;
      let x = st ? st.x + Math.max(0, t - st.t) * jeMs : g + 0.5;
      const d = falten(g + 0.5 - x + schritte / 2) - schritte / 2;
      if (Math.abs(d) > SCHRITT_SPRUNG) { x = g + 0.5; gezeigt = null; } else if (Math.abs(d) > 0.5) x += d - Math.sign(d) * 0.5;
      st = { x, t, jeMs, g, seit, steht: (t - seit) * jeMs > SCHRITT_STEHT };
    },
    /** `null` ohne Bericht. */
    lies(jetzt, versatzMs) {
      if (!st) return null;
      if (st.steht) return st.g;
      const weg = Math.min((schritte - 1) / st.jeMs, jetzt - st.t) - versatzMs;
      let n = falten(Math.floor(Math.max(0, st.x + weg * st.jeMs)));
      // Die erste Schätzung liegt bis zu einem halben Schritt daneben; ihre Korrektur geht nie rückwärts.
      if (gezeigt !== null && falten(gezeigt - n) === 1) n = gezeigt;
      gezeigt = n;
      return n;
    },
  };
}

// ── Das Pult ─────────────────────────────────────────────────────────

/**
 * Was das Pult für seine Anzeige braucht: Uhr, Versatz, je Deck die gehörte Stelle, dazu den gehörten Rasterschritt.
 * Solange der Versatz 0 ist (unter 15 ms Latenz), antwortet es mit `null`, und das Pult rechnet mit der gemeldeten
 * Stelle.
 */
export function erstelleHoerPult(rate, schritte = 16) {
  const uhr = erstelleBerichtsuhr(), versatz = erstelleHoerVersatz(), decks = new Map(), raster = erstelleHoerSchritt(schritte);
  return {
    /** Jeder Statusbericht; `sequenzer` ist der gezeigte (global oder der eines Decks), `jetzt` seine Ankunft. Antwortet
     * mit der Zeit, zu der man hört, was er misst; ohne Versatz mit `jetzt`. */
    bericht(status, sequenzer, jetzt) {
      const vorher = versatz.ms(), mehr = versatz.melde(status.audio?.ausgabelatenzMs, status.audio?.vorratMs) - vorher;
      if (mehr !== 0) for (const lage of decks.values()) lage.verschiebe(mehr);
      const f = berichtsframe(status);
      if (f) uhr.bericht(f.strom, f.frame, f.rate, jetzt);
      // Position und Schritt gelten am Ende des Blocks (`melde` in `audio/callback.rs`).
      const t = (f ? uhr.zeit(f.strom, f.ende) : null) ?? jetzt;
      for (const d of status.decks ?? []) {
        if (typeof d?.deck !== 'string') continue;
        if (!decks.has(d.deck)) decks.set(d.deck, erstelleHoerLage(rate));
        decks.get(d.deck).bericht(d, t);
      }
      raster.bericht(sequenzer, t);
      return versatz.ms() > 0 ? t + versatz.ms() : jetzt;
    },
    /** Eine neue Verbindung, vielleicht eine neu gestartete Engine: Uhr und Verlauf beginnen von vorn. */
    leeren() { uhr.leeren(); decks.clear(); raster.bericht(null, 0); },
    position: (deck, jetzt) => (versatz.ms() > 0 ? decks.get(deck)?.lies(jetzt, versatz.ms()) ?? null : null),
    schritt: jetzt => (versatz.ms() > 0 ? raster.lies(jetzt, versatz.ms()) : null),
    /** Rollt ein angehaltenes Deck noch aus (dieses oder irgendeines)? Dann braucht es weiter Bilder. */
    rollt: (jetzt, deck = null) => versatz.ms() > 0
      && [...decks].some(([k, d]) => (deck === null || k === deck) && d.rollt(jetzt, versatz.ms())),
  };
}
