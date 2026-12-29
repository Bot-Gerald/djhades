/**
 * Takte, die kreisen: was gewünscht ist, was die Engine meldet, und was daraus folgt. Ohne DOM; die Klammer und die Leitungen
 * stehen in `seq-kreis.js`, geprüft wird hier.
 *
 * Gewünscht wird in Schritten eines Musters, die Engine kreist in Ticks ihres Plans.
 */

/** Die Taste, die den Kreis schaltet, wie sie in Karte und Hinweisen steht. */
export const KREIS_TASTE = 'Umschalt + Leertaste';
/** So lange darf eine Antwort auf sich warten lassen, bevor wieder gilt, was die Engine meldet. */
const FRIST_MS = 1500;
/** Der kürzeste Kreis, ein Schlag. */
export const KUERZESTER = 4;
/** So dicht folgen die Rasten eines einzigen Schwungs am Rad aufeinander. */
const SCHWUNG_MS = 400;

/** „Takt 5 bis 8“, „Takt 5“, feiner „Schlag 5.2 bis 5.4“: was kreist, gezählt wie im Lineal. */
export function kreisText({von, bis}) {
  const reihe = (wort, a, b) => (a === b ? `${wort} ${a}` : `${wort} ${a} bis ${b}`);
  if (von % 16 === 0 && bis % 16 === 0) return reihe('Takt', von / 16 + 1, bis / 16);
  const schlag = s => `${Math.floor(s / 16) + 1}.${Math.floor(s % 16 / 4) + 1}`;
  return reihe('Schlag', schlag(von), schlag(Math.max(von, bis - 1)));
}

/** „4 Takte“, „1 Takt“, „2 Schläge“: wie lang er ist. */
export function kreisLaenge({von, bis}) {
  const n = bis - von, [zahl, eins, viele] = n % 16 === 0 ? [n / 16, 'Takt', 'Takte'] : [n / 4, 'Schlag', 'Schläge'];
  return `${String(zahl).replace('.', ',')} ${zahl === 1 ? eins : viele}`;
}

/** Die Durchgänge eines Musters in der Folge, je sein Anfang in Ticks des Plans. */
function* durchgaenge(folge, muster) {
  let ab = 0;
  for (const g of folge) for (let i = 0; i < g.wiederholungen; i++) {
    if (g.muster === muster) yield ab;
    ab += g.laenge;
  }
}

/** Schritte eines Musters als Ticks des Plans, am Durchgang, in dem `tick` steht, sonst am nächsten dahinter, sonst am ersten.
 * `null`: Das Muster spielt nicht mit, oder es bleibt weniger als ein Schlag. */
export function kreisTicks({von, bis}, {ppq, folge, muster, tick = null}) {
  const laenge = folge.find(g => g.muster === muster)?.laenge ?? 0;
  const a = Math.max(0, Math.round(von * ppq / 4)), b = Math.min(Math.round(bis * ppq / 4), Math.floor(laenge));
  if (b - a < ppq) return null;
  let wahl = null;
  for (const ab of durchgaenge(folge, muster)) {
    wahl ??= ab;
    if (tick === null || tick < ab + laenge) { wahl = ab; break; }
  }
  return wahl === null ? null : {von: wahl + a, bis: wahl + b};
}

/** Umgekehrt: was von einem Kreis in Ticks des Plans in dem Muster liegt, in seinen Schritten. `links` und `rechts` sagen, ob er
 * dort wirklich endet. `null`: Er liegt in keinem Durchgang dieses Musters. */
export function kreisSchritte(kreis, {ppq, folge, muster}) {
  const laenge = folge.find(g => g.muster === muster)?.laenge ?? 0;
  for (const ab of kreis && laenge > 0 ? durchgaenge(folge, muster) : []) {
    const a = Math.max(kreis.von, ab), b = Math.min(kreis.bis, ab + laenge);
    if (b > a) return {von: (a - ab) * 4 / ppq, bis: (b - ab) * 4 / ppq, links: a === kreis.von, rechts: b === kreis.bis};
  }
  return null;
}

/** Das Muster an einer Stelle des Plans. */
function musterBei(folge, tick) {
  let ab = 0;
  for (const g of folge) { ab += g.laenge * g.wiederholungen; if (tick < ab) return g.muster; }
  return null;
}

const gleich = (a, b) => !!a && !!b && Math.abs(a.von - b.von) < 1e-6 && Math.abs(a.bis - b.bis) < 1e-6;

/**
 * Halb oder doppelt so lang, ab seinem Anfang: `drehe(kreis, richtung, ende, zeit)` gibt den neuen Kreis oder `null`, wo es nicht
 * weitergeht; `richtung` ist −1 oder 1, `ende` das Ende des Musters. Er ist immer ganze Schläge lang, sonst stolperte die Kick: Drei
 * Schläge werden zwei und dann einer. Hinunter und hinauf führt derselbe Weg, und ein Schwung nach oben endet bei der Länge, mit der
 * man anfing.
 */
export function erstelleKreisrad() {
  let anfang = null, stufe = 0, gesetzt = null, zuletzt = -Infinity, heimgekehrt = false;
  return (kreis, richtung, ende, zeit) => {
    const imSchwung = zeit - zuletzt < SCHWUNG_MS;
    zuletzt = zeit;
    // Eine andere Hand hat ihn gestellt: Von dort aus wird neu gezählt.
    if (!gleich(kreis, gesetzt)) { anfang = kreis; stufe = 0; heimgekehrt = false; }
    if (richtung > 0 && stufe === 0 && heimgekehrt && imSchwung) return null;
    const schlaege = Math.round((anfang.bis - anfang.von) * 2 ** (stufe + richtung) / 4), platz = Math.floor((ende - kreis.von) / 4);
    const neu = {von: kreis.von, bis: kreis.von + 4 * Math.max(1, Math.min(platz, schlaege))};
    heimgekehrt = false;
    if (gleich(neu, kreis)) return null;
    stufe += richtung; heimgekehrt = richtung > 0 && stufe === 0; gesetzt = neu;
    return neu;
  };
}

/**
 * Der Kreis einer Adresse. `sende(ziel)` schickt `{von, bis}` in Ticks des Plans oder `null` für „aus“ und gibt ein Versprechen,
 * das scheitert, wenn die Engine ablehnt; `lauf()` nennt, was dort spielt (`liveAnzeige.lauf`): `{schluessel, gemessen, projekt,
 * folge, tick, kreis}` oder `null`.
 */
export function erstelleKreis({sende, lauf, melde = () => {}, ppq = () => 960, uhr = () => performance.now()}) {
  /** `{projekt, muster, von, bis}` in Schritten; `null`: Nichts kreist und nichts soll. */
  let wunsch = null;
  /** Der eigene Befehl, solange die Engine ihn noch nicht meldet: `{ziel, schluessel, zeit}`. */
  let unterwegs = null;
  let gemeldet = null, versucht = null;
  /** Der letzte Kreis je Muster: Aus und wieder an ist derselbe. */
  const letzte = new Map();
  const merke = w => { letzte.set(`${w.projekt}|${w.muster}`, {von: w.von, bis: w.bis}); };

  function schicke(ziel, l) {
    const befehl = unterwegs = {ziel, schluessel: l.schluessel, zeit: uhr()};
    if (ziel) versucht = l.schluessel;
    Promise.resolve(sende(ziel)).catch(fehler => {
      if (unterwegs !== befehl) return;
      unterwegs = null;
      if (ziel) { wunsch = null; melde(String(fehler?.message ?? fehler)); }
    });
  }
  /** Schickt den Wunsch, wenn sein Muster in diesem Lauf spielt. */
  function anstossen(l) {
    if (!wunsch || !l || l.projekt !== wunsch.projekt) return false;
    const ziel = kreisTicks(wunsch, {ppq: ppq(), folge: l.folge, muster: wunsch.muster, tick: l.tick});
    if (!ziel) return false;
    schicke(ziel, l);
    return true;
  }

  return {
    wunsch: () => wunsch,
    /** In welchem Muster es kreist, laut Engine, sonst, in welchem es kreisen soll: `{muster, klingt}`; `null`: in keinem. */
    wo() {
      const l = lauf(), muster = l?.kreis ? musterBei(l.folge, l.kreis.von) : null;
      return muster !== null ? {muster, klingt: true} : wunsch && {muster: wunsch.muster, klingt: false};
    },
    /** Diese Schritte kreisen, ab sofort oder ab dem nächsten Start. */
    setze(neu) {
      if (wunsch && gleich(wunsch, neu) && wunsch.muster === neu.muster && wunsch.projekt === neu.projekt) return;
      wunsch = {projekt: neu.projekt, muster: neu.muster, von: neu.von, bis: neu.bis};
      merke(wunsch);
      gemeldet = versucht = null;
      anstossen(lauf());
    },
    /** Das Stück läuft weiter, von da, wo es steht. */
    aus() {
      const l = lauf(), war = wunsch !== null;
      wunsch = gemeldet = null;
      if (l && (l.kreis || unterwegs?.ziel)) schicke(null, l);
      return war;
    },
    /** Der letzte Kreis dieses Musters, sonst `null`. */
    letzter: (projekt, muster) => letzte.get(`${projekt}|${muster}`) ?? null,
    /** Je Bericht der Engine: Sie hat recht, außer das Eigene ist noch unterwegs. */
    folge() {
      const l = lauf();
      if (!l) { unterwegs = gemeldet = versucht = null; return; }
      if (unterwegs) {
        const da = unterwegs.ziel ? gleich(l.kreis, unterwegs.ziel) : !l.kreis;
        if (!da && unterwegs.schluessel === l.schluessel && uhr() - unterwegs.zeit < FRIST_MS) return;
        unterwegs = null;
      }
      // Nach einem Plantausch sagt erst die erste Messung, ob er mitkam.
      if (l.kreis && !l.gemessen) return;
      const spielt = !!wunsch && l.projekt === wunsch.projekt && l.folge.some(g => g.muster === wunsch.muster);
      // Der neue Wunsch gilt einem Muster, das noch auf seine Eins wartet.
      if (l.kreis && wunsch && !spielt && gemeldet === null) return;
      if (l.kreis) {
        const muster = musterBei(l.folge, l.kreis.von), da = muster && kreisSchritte(l.kreis, {ppq: ppq(), folge: l.folge, muster});
        gemeldet = l.schluessel;
        // Neu geladen, oder jemand anderes hat ihn gesetzt.
        if (da && !(wunsch?.muster === muster && gleich(wunsch, da))) { wunsch = {projekt: l.projekt, muster, von: da.von, bis: da.bis}; merke(wunsch); }
        return;
      }
      if (!wunsch) return;
      if (gemeldet !== null && (gemeldet === l.schluessel || !spielt)) { wunsch = gemeldet = null; return; }
      if (spielt && versucht !== l.schluessel) anstossen(l);
    },
    /** Nach einem Verbindungsende. */
    vergissLeitung() { unterwegs = versucht = null; if (gemeldet !== null) gemeldet = ''; },
  };
}
