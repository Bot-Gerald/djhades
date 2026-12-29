// Live gespielt, als Ablauf behalten. Wer im Lauf Muster wechselt, Spuren stummschaltet und das Filter fährt, spielt das Stück
// schon, und wer baut, während es läuft, spielt sein Intro.
import { clubKennung, clubWert } from './clubfilter-fahrt.js';
import { stueck } from './fahrt-abschnitt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { ausduennen } from './fahrt-rechnung.js';
import { FILTER, FILTER_REGLER, mitLinie } from './seq-ablauf-fahrt-modell.js';
import { GLIEDER_MAX, MAL_MAX, TAKT, pausenSchreiben, tickVon } from './seq-ablauf-modell.js';
import { bpmVon, tore } from './seq-mixer-modell.js';
import { seqBesitzer } from './seq-projekt.js';

const SCHLAG = TAKT / 4, ACHT = 8 * TAKT;
/** So viele Pausen trägt ein Teil höchstens (`PatternRepeat::PAUSES_MAX` in der Engine). */
const PAUSEN_MAX = 256;
/** So lange nach einem Wechsel kann der Kopf noch im alten Muster stehen (ms). */
const ANLAUF_MS = 250;
/** Kürzer ist es ein Ruckler. */
const FORT_MS = 8000;
const STILLSTAND = SCHLAG / 4;
const BAULUECKE = 4 * TAKT;
/** Weiter zurück reicht der Mitschnitt nicht: bei 142 BPM knapp vier Stunden. */
const REICHT = 8192 * TAKT;
/** Gerafft steht dasselbe höchstens so oft hintereinander, und länger wird ein Stück daraus nicht (bei 142 BPM gut sieben Minuten). */
const GLEICHE = 2, STUECK_HOECHSTENS = 256 * TAKT;
/** Ab hier ist es eine andere Stellung des Filters. */
const FILTER_ANDERS = 0.02;
/** Der Drop im Stück: gleich 200 Hz, bis 800 Hz am letzten Schlag vor der Eins (`clubfilterHz`), und auf der Eins ist es aus. */
const DROP_AB = 0.42, DROP_BIS = 0.62;

const rest = (a, b) => ((a % b) + b) % b, rund = (tick, auf) => Math.round(tick / auf) * auf, ganz = (tick) => rund(tick, TAKT);
const gleich = (a, b) => a.size === b.size && [...a].every((x) => b.has(x));

// ── Zuhören ────────────────────────────────────────────────────────────────

/** @param {(muster: string) => number} laengeVon Länge eines Musters in Ticks
   @param {object} [alt] ein früherer (`merke`), der weitergeht */
export function erstelleMitschnitt(laengeVon, alt = null) {
  /**
   * Teile `{ muster, von, ab }`, `ab` ist, wie weit im Muster er einsetzte; je Spur, wann sie schwieg `[von, bis, durch eine
   * Taste]`.
   */
  const teile = alt?.teile ?? [], still = new Map(alt?.still), linie = alt?.linie ?? [], drops = alt?.drops ?? [];
  let ort = alt?.ort ?? 0, letzt = null, phase = 0, anlauf = { stelle: 0, zeit: 0 };
  /** `kreisAb`: seit wann ein Stück des Musters kreist; `eins`: wo der letzte volle
     Durchgang begann. */
  let verschoben = false, kreisAb = null, eins = 0;
  let beginn = null;
  let offen = new Set(alt?.offen), tasten = new Set(alt?.tasten), bekannt = alt?.bekannt ? new Set(alt.bekannt) : null;
  /** Im Stand geändert: Es gilt ab dem nächsten Ton. */
  let danach = null, filterDanach = null;
  let aufEins = null, spannt = null, duenn = 0;
  const spurStill = (id) => still.get(id) ?? still.set(id, []).get(id);

  function wende(stelle, [ids, alle, taste]) {
    if (alle) {
      if (bekannt) for (const id of alle) if (!bekannt.has(id)) { spurStill(id).push([0, null, false]); offen.add(id); }
      bekannt = new Set([...(bekannt ?? []), ...alle]);
    }
    for (const id of ids) if (!offen.has(id)) spurStill(id).push([stelle, null, taste.has(id)]);
    for (const id of offen) if (!ids.has(id)) { const l = spurStill(id).at(-1); l[1] = Math.max(l[0], stelle); }
    offen = ids; tasten = taste;
  }
  function punkt(t, x) {
    const l = linie.at(-1);
    if (l) {
      if (Math.abs(l.x - x) < 0.002) return;
      t = Math.max(t, l.t);
      if (t - l.t > STILLSTAND) linie.push({ t: t - 1, x: l.x });
    }
    linie.push({ t, x });
    if (linie.length - duenn >= 512) { linie.push(...ausduennen(linie.splice(duenn), 0.004)); duenn = linie.length - 1; }
  }
  function kuerze(stelle) {
    for (const liste of still.values()) for (const b of liste) { b[0] = Math.min(b[0], stelle); if (b[1] !== null) b[1] = Math.min(b[1], stelle); }
    const x = linie.at(-1)?.x;
    while (linie.at(-1)?.t >= stelle) linie.pop();
    duenn = Math.min(duenn, linie.length);
    if (x !== undefined) punkt(stelle, x);
    while (drops.at(-1)?.eins > stelle) drops.pop();
  }
  /** Alles ab `ab` liegt um `um` später. */
  function schiebe(ab, um) {
    const hin = (t) => (t !== null && t >= ab ? t + um : t);
    for (const liste of still.values()) for (const b of liste) { b[0] = hin(b[0]); b[1] = hin(b[1]); }
    // Ein Drop behält seine Länge.
    for (const d of drops) if (d.eins >= ab) { d.von += um; d.eins += um; }
    if (spannt !== null) spannt += um;
    const i = linie.findIndex((q) => q.t >= ab);
    if (i < 0) return;
    for (let k = i; k < linie.length; k++) linie[k].t += um;
    if (i > 0) { linie.splice(i, 0, { t: linie[i].t - 1, x: linie[i - 1].x }); duenn = Math.min(duenn, i); }
  }
  /**
   * Nach einem Sprung beginnt an `naht` das Muster von vorn, oder ein anderes kommt: Der Durchgang davor wird voll, und zwar vor dem
   * Kreis; was auf seiner Eins geschah, bleibt dort. Gibt die Stelle, an der es weitergeht.
   */
  function schliesse(naht, lang) {
    const ueber = rest(naht - eins, lang), stelle = naht - ueber + (ueber < lang / 4 - SCHLAG / 4 ? 0 : lang);
    if (stelle < naht) kuerze(stelle); else schiebe(Math.max((kreisAb ?? naht) - TAKT / 2, eins + TAKT / 2), stelle - naht);
    if (aufEins) aufEins.t = stelle;
    verschoben = false; kreisAb = null;
    return stelle;
  }

  return {
    /**
     * Je Bild: welches Muster klingt, an welcher Stelle, wann, und wie viele Ticks eine Millisekunde hat; `kreis`: welche seiner
     * Ticks gerade kreisen (`seq-ort.js`).
     */
    bild(muster, tick, zeit, tickJeMs, kreis = null) {
      const war = letzt && zeit - letzt.zeit < FORT_MS ? letzt : null, t = teile.at(-1);
      beginn = null;
      if (!muster || !Number.isFinite(tick)) {
        letzt = spannt = null;
        if (aufEins) { filterDanach = aufEins.x; aufEins = null; }
        return false;
      }
      const weg = war ? (zeit - war.zeit) * tickJeMs : 0, lang = laengeVon(muster), hier = lang > 0 ? rest(tick, lang) : 0;
      letzt = { muster, zeit };
      if (war?.muster === muster) {
        const davor = ort;
        ort += weg;
        const soll = tick - phase, kopf = lang > 0 ? soll + lang * Math.round((ort - soll) / lang) : ort;
        if (Math.abs(kopf - ort) < SCHLAG / 2) {
          ort = kopf;
          if (hier < ort - davor) {
            if (verschoben) { beginn = schliesse(ort - hier, lang); ort = beginn + hier; phase = tick - ort; }
            kreisAb = null; eins = ort - hier;
          }
        } else {
          if (zeit - anlauf.zeit < ANLAUF_MS) { ort = anlauf.stelle + hier; if (t.von === anlauf.stelle) t.ab = hier; } else verschoben = true;
          phase = tick - ort;
        }
      } else {
        let stelle;
        if (!war && t?.muster === muster && lang > 0) {
          // Nach einem Halt beginnt ein neuer Durchgang.
          const n = (ort - t.von) / lang;
          stelle = verschoben ? schliesse(ort, lang) : t.von + lang * (danach && !gleich(danach[0], offen) ? Math.ceil(n - 0.02) : Math.round(n));
          if (stelle < ort) kuerze(stelle);
        } else {
          // Ein Wechsel liegt auf einem ganzen Takt. Fing das Muster in dieser Lücke von vorn an, ist sein Kopf schon so weit.
          stelle = Math.max(t?.von ?? 0, ganz(ort + weg - (tick <= weg ? tick : 0)));
          if (verschoben && laengeVon(t.muster) > 0) stelle = schliesse(stelle, laengeVon(t.muster));
          if (t?.muster !== muster) teile.push({ muster, von: stelle, ab: hier });
        }
        verschoben = false; kreisAb = null; eins = stelle;
        beginn = stelle; anlauf = { stelle, zeit }; ort = stelle + hier; phase = tick - ort;
        if (danach) { const d = danach; danach = null; wende(stelle, d); }
        if (filterDanach !== null) { punkt(stelle, filterDanach); filterDanach = null; }
      }
      if (kreis && hier >= kreis.von && hier < kreis.bis) kreisAb ??= ort;
      if (aufEins && ort >= aufEins.t) { punkt(aufEins.t, aufEins.x); aufEins = null; }
      return beginn !== null;
    },
    /** Bei jeder Änderung: die Spuren, die jetzt schweigen; `alle`, die es gibt; `durchTaste`, welche davon stumm geschaltet sind und
     *  nicht bloß keine Noten haben. */
    stumm(ids, alle = null, durchTaste = ids) {
      const was = [new Set(ids), alle && [...alle], new Set(durchTaste)];
      if (letzt) wende(beginn ?? ort, was); else danach = was;
    },
    /** Das Filter steht auf `x`, sofort oder ab der nächsten Eins. */
    filter(x, eins = false) {
      if (!letzt) { filterDanach = x; return; }
      aufEins = eins ? { t: (Math.floor(ort / TAKT) + 1) * TAKT, x } : null;
      if (!eins) punkt(beginn ?? ort, x);
    },
    /** Der Drop: Er `'spannt'`, solange er gehalten wird, und `'landet'` auf der nächsten Eins. */
    drop(was) {
      if (!letzt) return;
      if (was === 'spannt') { spannt ??= ort; return; }
      if (was === 'landet' && spannt !== null) drops.push({ von: spannt, eins: Math.ceil((ort + SCHLAG / 16) / TAKT) * TAKT });
      spannt = null;
    },
    takte: () => Math.max(0, ort / TAKT),
    /** Alles, was er braucht, um später weiterzugehen; gleich als JSON zu schreiben, denn die Listen leben weiter. */
    merke: () => ({ teile, still: [...still], linie, drops, ort, offen: [...offen], tasten: [...tasten], bekannt: bekannt && [...bekannt] }),
    stand() {
      const letzter = teile.at(-1), ende = letzter ? Math.max(ganz(ort), letzter.von + TAKT) : 0, ab = ende - REICHT;
      const liste = teile.map((t, i) => ({ ...t, bis: teile[i + 1]?.von ?? ende })).filter((t) => t.bis > t.von && t.bis > ab);
      const erster = liste[0], lang = erster ? laengeVon(erster.muster) : 0;
      if (lang > 0 && erster.von < ab) Object.assign(erster, { von: erster.von + lang * Math.ceil((ab - erster.von) / lang), ab: 0 });
      const stumme = new Map(still), pausen = new Map(), nie = new Set();
      if (bekannt) for (const id of danach?.[1] ?? []) if (!bekannt.has(id)) stumme.set(id, [[0, null, false]]);
      for (const [id, bereiche] of stumme) {
        const l = [];
        for (const [a, b, taste] of bereiche) {
          const auf = (b ?? ende) - a < TAKT ? SCHLAG : TAKT, von = rund(a, auf), bis = b === null ? ende : Math.min(ende, rund(b, auf));
          if (bis > von && (taste || von <= 0 || b === null || bis - von >= BAULUECKE)) l.push([von, bis]);
        }
        if (l.length === 1 && l[0][0] <= 0 && l[0][1] >= ende && tasten.has(id)) nie.add(id); else if (l.length) pausen.set(id, l);
      }
      return { teile: liste.filter((t) => t.bis > t.von), pausen, nie, linie: linie.slice(), drops: drops.slice() };
    },
  };
}

// ── Legen ──────────────────────────────────────────────────────────────────

/**
 * Was die Rechnung vom Projekt braucht: `takteVon` und `platzVon` eines Musters, ob eine Spur darin Noten hat (`spielt`), welche
 * das sind (`spurenIn`), die Spuren der Kick und wo das Filter steht, wenn nichts es fährt.
 */
export function mitschnittZiel(projekt, adresse = 'global', kick = []) {
  const { muster } = seqBesitzer(projekt, adresse), von = (id) => muster.find((m) => m.id === id);
  return { takteVon: (id) => tickVon(von(id)?.length) / TAKT, platzVon: (id) => muster.findIndex((m) => m.id === id),
    spielt: (id, spur) => !!von(id) && mitNoten(von(id)).has(spur), spurenIn: (id) => [...mitNoten(von(id) ?? {})], kick,
    filter: clubWert(projekt, clubKennung(projekt, adresse), FILTER) ?? 0 };
}
/** Die Spuren, die in einem Muster Noten haben; einmal je Musterstand. */
const MIT_NOTEN = new WeakMap();
function mitNoten(muster) {
  let da = MIT_NOTEN.get(muster);
  if (!da) MIT_NOTEN.set(muster, da = new Set((muster.notes ?? []).map((n) => n.trackId)));
  return da;
}

/** Der erste Punkt der Linie hinter `t`. */
function punktNach(linie, t) {
  let a = -1, b = linie.length;
  while (b - a > 1) { const m = (a + b) >> 1; if (linie[m].t <= t) a = m; else b = m; }
  return b;
}
/** Der Wert des Filters an der Stelle `t`; ohne Punkte `sonst`. */
function filterBei(linie, t, sonst) {
  const b = punktNach(linie, t), p = linie[b - 1], q = linie[b];
  return p ? (q && q.t > p.t ? p.x + (q.x - p.x) * (t - p.t) / (q.t - p.t) : p.x) : q?.x ?? sonst;
}
/** Was das Filter in einem Abschnitt tat, ab seinem Anfang. Was im Stück länger dauert als gehört, hält den letzten Wert. */
function filterIn(linie, { von, bis, lang }, sonst) {
  const weit = Math.min(lang, bis - von), schluss = filterBei(linie, von + weit - 1, sonst), aus = [{ t: 0, x: filterBei(linie, von, sonst) }];
  for (let i = punktNach(linie, von); linie[i]?.t < von + weit - 1; i++) aus.push({ t: linie[i].t - von, x: linie[i].x });
  aus.push({ t: weit - 1, x: schluss });
  if (weit < lang) aus.push({ t: lang - 1, x: schluss });
  return aus;
}
/** Wann die Spuren in einem Teil schweigen, ab seinem Anfang. Spuren ohne Noten in seinem Muster brauchen keine Pause. */
function stillIn(pausen, { muster, von, bis }, lang, spielt) {
  const still = new Map();
  for (const [id, liste] of pausen) {
    if (!spielt(muster, id)) continue;
    const l = liste.filter(([a, b]) => a < bis && b > von).map(([a, b]) => [Math.max(0, a - von), b >= bis ? lang : Math.min(lang, b - von)]).filter(([a, b]) => b > a);
    if (l.length) still.set(id, l);
  }
  return still;
}
/** Die Pausen von `ab` bis `bis`, gezählt ab `ab`. */
const pausenZwischen = (pausen, ab, bis) => new Map([...pausen].flatMap(([id, liste]) => {
  const l = liste.filter(([a, b]) => b > ab && a < bis).map(([a, b]) => [Math.max(ab, a) - ab, Math.min(bis, b) - ab]);
  return l.length ? [[id, l]] : [];
}));
/** Sammelt Bereiche je Spur; `vereint` ordnet sie am Ende einmal und legt zusammen, was sich berührt. */
const sammle = (karte, id, a, b) => { const l = karte.get(id); if (l) l.push([a, b]); else karte.set(id, [[a, b]]); };
function vereint(karte) {
  return new Map([...karte].map(([id, liste]) => {
    const aus = [];
    for (const [a, b] of liste.sort((x, y) => x[0] - y[0])) { const l = aus.at(-1); if (l && a <= l[1]) l[1] = Math.max(l[1], b); else aus.push([a, b]); }
    return [id, aus];
  }));
}

/**
 * Abschnitte hintereinander als Teile in der Form des Ablaufs. Ein Abschnitt ist `{ muster, von, bis, lang, still, drops }`.
 */
function legen(abschnitte, linie, { takteVon, platzVon, filter = 0, kick = [], spurenIn = () => [] }) {
  const bloecke = [];
  for (const a of abschnitte) {
    let b = bloecke.at(-1);
    if (b?.muster !== a.muster) bloecke.push(b = { muster: a.muster, lang: 0, pausen: new Map(), punkte: [] });
    for (const [id, liste] of a.still) for (const [von, bis] of liste) sammle(b.pausen, id, b.lang + von, b.lang + bis);
    b.punkte.push(...filterIn(linie, a, filter).map((q) => ({ t: q.t + b.lang, x: q.x })));
    for (const d of a.drops) {
      // Das Filter nimmt den Bass, die Kick setzt aus, und einen Schlag vor der Eins schweigt alles.
      const eins = b.lang + d.eins, ab = eins - d.lang, [davor, danach] = [ab, eins].map((t) => filterBei(b.punkte, t, filter));
      for (const id of kick) sammle(b.pausen, id, ab, eins);
      for (const id of spurenIn(a.muster)) sammle(b.pausen, id, eins - SCHLAG, eins);
      b.punkte = [...b.punkte.filter((q) => q.t < ab), { t: ab, x: davor }, { t: ab + SCHLAG / 4, x: DROP_AB }, { t: eins - SCHLAG, x: DROP_BIS }, { t: eins - 1, x: DROP_BIS },
        ...(d.eins < a.lang ? [{ t: eins, x: danach }] : []), ...b.punkte.filter((q) => q.t > eins)];
    }
    b.lang += a.lang;
  }
  const aus = [];
  for (const b of bloecke) {
    const takte = takteVon(b.muster), einer = takte * TAKT, alle = vereint(b.pausen);
    let fein = 0.01, punkte = ausduennen(b.punkte, fein);
    while (punkte.length > PUNKTE_MAX) punkte = ausduennen(punkte, fein *= 2);
    punkte = punkte.map((q) => ({ t: Math.round(q.t), w: Math.round(q.x * 1000) / 1000, kurve: 'linear' })).filter((q, i, l) => q.t !== l[i + 1]?.t);
    for (let ab = 0, mal; ab < b.lang; ab += mal * einer) {
      mal = Math.min(MAL_MAX, Math.round((b.lang - ab) / einer));
      let pausen = pausenZwischen(alle, ab, ab + mal * einer);
      while (mal > 1 && pausenSchreiben(pausen).length > PAUSEN_MAX) { mal = Math.ceil(mal / 2); pausen = pausenZwischen(alle, ab, ab + mal * einer); }
      const bis = ab + mal * einer, hier = bis - ab === b.lang ? punkte : stueck(punkte, FILTER_REGLER, ab, bis - 1).map((q) => ({ ...q, t: q.t - ab }));
      const g = { platz: platzVon(b.muster), muster: b.muster, takte, mal, name: '', pausen, fahrten: [], rest: {} };
      // Stand das Filter da, wo es ohnehin steht, braucht der Teil keine Linie, und eine Fahrt seines Musters gilt weiter.
      aus.push(hier.some((q) => Math.abs(q.w - filter) > 0.004) ? mitLinie(g, hier) : g);
    }
  }
  return aus.slice(-GLIEDER_MAX);
}

/**
 * Teile in der Form des Ablaufs, wie gespielt.
 */
export function gliederAusMitschnitt({ teile, pausen, linie = [], drops = [] }, ziel) {
  const verschmolzen = [];
  for (const t of teile) { const l = verschmolzen.at(-1); if (l?.muster === t.muster) l.bis = t.bis; else verschmolzen.push({ ...t }); }
  return legen(verschmolzen.flatMap((t) => {
    const einer = ziel.takteVon(t.muster) * TAKT;
    if (!(einer > 0) || ziel.platzVon(t.muster) < 0) return [];
    const lang = einer * Math.max(1, Math.round((t.bis - t.von) / einer));
    return [{ ...t, lang, still: stillIn(pausen, t, lang, ziel.spielt ?? (() => true)), drops: drops.filter((d) => d.eins > t.von && d.eins <= t.bis).map((d) => {
      const eins = d.eins === t.bis ? lang : Math.min(lang, d.eins - t.von);
      return { eins, lang: Math.min(eins, Math.max(TAKT, ganz(d.eins - d.von))) };
    }) }];
  }), linie, ziel);
}

/**
 * Dasselbe gerafft. Gerechnet wird in Abschnitten von acht Takten (ein längeres Muster ist selbst einer): Wer mindestens einen halben
 * lang schwieg, setzt am Anfang eines Abschnitts aus und wieder ein.
 */
export function raffen({ teile, pausen, linie = [], drops = [] }, ziel) {
  const spielt = ziel.spielt ?? (() => true), alle = [];
  for (const t of teile) {
    const einer = ziel.takteVon(t.muster) * TAKT;
    if (!(einer > 0) || ziel.platzVon(t.muster) < 0) continue;
    if (t.bis - t.von - (t.ab ?? 0) < ACHT / 2) continue;
    const lang = einer * Math.ceil(ACHT / einer - 1e-9), n = Math.max(1, Math.round((t.bis - t.von) / lang)), still = new Map();
    for (const [id, liste] of stillIn(pausen, t, n * lang, spielt)) for (const [a, b] of liste) {
      const von = rund(a, lang), bis = rund(b, lang), rastet = b - a >= lang / 2 && bis > von;
      sammle(still, id, rastet ? von : a, rastet ? bis : b);
    }
    const eigene = Array.from({ length: n }, (_, k) => {
      const von = t.von + k * lang;
      return { muster: t.muster, von, bis: Math.max(von + 1, Math.min(t.bis, von + lang)), lang, still: new Map(), drops: [] };
    });
    for (const [id, liste] of vereint(still)) for (const [a, b] of liste) for (let k = Math.floor(a / lang); k * lang < b; k++) sammle(eigene[k].still, id, Math.max(0, a - k * lang), Math.min(lang, b - k * lang));
    for (const d of drops) if (d.eins > t.von && d.eins <= t.bis) {
      eigene[Math.min(n, Math.max(1, Math.round((d.eins - t.von) / lang))) - 1].drops = [{ eins: lang, lang: Math.min(lang, Math.max(TAKT, ganz(d.eins - d.von))) }];
    }
    alle.push(...eigene);
  }
  const ganzStill = (e, id) => !!e.still.get(id)?.some(([a, b]) => a <= 0 && b >= e.lang);
  const schweigt = (e) => !!ziel.spurenIn && ziel.spurenIn(e.muster).every((id) => ganzStill(e, id));
  alle.forEach((e, i) => {
    // Wer das Filter einen Wimpernschlag nach der Eins loslässt, meinte die Eins.
    const fahrt = filterIn(linie, e, ziel.filter ?? 0), ab = SCHLAG / 2, bis = e.lang - ab, bei = (t) => filterBei(fahrt, t, 0);
    const werte = [bei(ab), ...fahrt.filter((q) => q.t > ab && q.t < bis).map((q) => q.x), bei(bis)], tief = Math.min(...werte), hoch = Math.max(...werte);
    e.lebt = hoch - tief > FILTER_ANDERS || e.drops.length > 0;
    e.marke = e.lebt ? `${i}` : JSON.stringify([e.muster, Math.round(tief / FILTER_ANDERS), [...e.still].sort(([a], [b]) => (a < b ? -1 : 1))]);
  });
  let aus = ohneGleiche(alle.filter((e) => !schweigt(e)), GLEICHE);
  const zuLang = () => aus.reduce((s, e) => s + e.lang, 0) > STUECK_HOECHSTENS;
  if (!zuLang()) return legen(aus, linie, ziel);
  aus = ohneGleiche(aus, 1);
  // Von jeder Besetzung bleibt der erste Abschnitt: So baute das Stück sich auf.
  const da = new Set();
  for (const e of aus) { const wer = JSON.stringify([e.muster, [...e.still.keys()].filter((id) => ganzStill(e, id)).sort()]); e.fest = !da.has(wer); da.add(wer); }
  for (let i = 1; zuLang() && i < aus.length - 1;) {
    if (!aus[i].lebt && !aus[i].fest && aus[i - 1].marke === aus[i + 1].marke) { aus.splice(i, 2); i = Math.max(1, i - 1); } else i++;
  }
  // Dann von der Mitte her. Anfang und Schluss bleiben.
  while (zuLang() && aus.length > 1) {
    const frei = aus.filter((e) => !e.fest), wahl = frei.length ? frei : aus.length > 2 ? aus.slice(1, -1) : aus;
    aus.splice(aus.indexOf(wahl[wahl.length >> 1]), 1);
  }
  return legen(ohneGleiche(aus, GLEICHE), linie, ziel);
}
function ohneGleiche(abschnitte, hoechstens) {
  const aus = [];
  let zahl = 0;
  for (const e of abschnitte) { zahl = aus.at(-1)?.marke === e.marke ? zahl + 1 : 1; if (zahl <= hoechstens) aus.push(e); }
  return aus;
}

// ── Im Studio ──────────────────────────────────────────────────────────────

/** So viele Stücke behalten ihren Mitschnitt: Wer kurz ein anderes öffnet, verliert nichts. */
const STUECKE = 3;
/** Der Mitschnitt des offenen Stücks übersteht ein Neuladen der Seite: im Sitzungsspeicher, alle paar Takte und beim Gehen. */
const MERKPLATZ = 'hades-mitschnitt', MERKE_ALLE = 16;
const laeufe = new WeakMap();
function sitzungsspeicher() { try { return globalThis.sessionStorage ?? null; } catch { return null; } }

/**
 * Hört vom ersten Ton an mit, ein Lauf je Studio. Ein übernommener Mitschnitt bleibt liegen, bis wieder gespielt wird; dann beginnt
 * ein neuer.
 * @param {object} studio das Objekt der Dockreiter
 * @param {() => number} [uhr] Millisekunden; Uhr und Speicher stellen nur Proben
 */
export function begleiteMitschnitt(studio, uhr = () => performance.now(), speicher = sitzungsspeicher()) {
  const da = laeufe.get(studio);
  if (da) return da;
  const stuecke = new Map(), hoerer = new Set(), adresse = () => studio.adresse?.() ?? 'global';
  const projekt = () => studio.schreibweg?.projekt?.() ?? null;
  const frisch = (alt = null) => ({ m: erstelleMitschnitt((id) => tickVon(projekt()?.patterns.find((x) => x.id === id)?.length), alt), fertig: alt?.fertig ?? null, gehoert: [], takt: -1, filter: null });
  function gemerkt(schluessel) {
    try { const m = JSON.parse(speicher.getItem(MERKPLATZ)); return m?.schluessel === schluessel ? { ...m.stand, fertig: m.fertig } : null; } catch { return null; }
  }
  function merken() {
    const schluessel = [...stuecke.keys()].find((s) => stuecke.get(s) === hier);
    try { if (schluessel) speicher.setItem(MERKPLATZ, JSON.stringify({ schluessel, fertig: hier.fertig, stand: hier.m.merke() })); } catch { /* kein Speicher oder kein Platz */ }
  }
  globalThis.addEventListener?.('pagehide', merken);
  let hier = null, haelt = false, gesucht = {}, fassung = 0;
  const melde = () => { fassung += 1; for (const fn of hoerer) fn(); };
  /** Der Sequenzer dieses Stands, einmal je Stand gesucht; `null`, wo keiner ist (ein Deck ohne eigenen). */
  function besitzerVon(p) {
    const a = adresse();
    if (gesucht.p !== p || gesucht.a !== a) {
      let b = null;
      try { b = p && seqBesitzer(p, a); } catch { /* Hier spielt nichts, also gibt es nichts mitzuschneiden. */ }
      gesucht = { p, a, b };
    }
    return gesucht.b;
  }

  function oeffne(p) {
    const name = p ? studio.editor?.projektName?.() ?? null : null, schluessel = name && `${adresse()}|${name}`;
    const neu = schluessel ? stuecke.get(schluessel) ?? stuecke.set(schluessel, frisch(gemerkt(schluessel))).get(schluessel) : null;
    if (neu === hier) return;
    hier?.m.bild(null);
    hier = neu; haelt = false;
    if (stuecke.size > STUECKE) stuecke.delete([...stuecke.keys()].find((s) => stuecke.get(s) !== neu));
    melde();
  }
  /** Was gerade schweigt und wo das Filter steht, wenn sich Projekt, Stummtasten oder Muster änderten. */
  function hoere(p, b, muster, beginnt) {
    const auf = studio.editor?.tore?.() ?? null, [altesP, alteTore, altesMuster] = hier.gehoert;
    if (!beginnt && p === altesP && auf === alteTore && muster === altesMuster) return;
    hier.gehoert = [p, auf, muster];
    const offen = auf ?? tore(p, adresse()), noten = mitNoten(b.muster.find((x) => x.id === muster) ?? {});
    const alle = b.spuren.map((s) => s.id), taste = alle.filter((id) => offen.get(id) === false);
    hier.m.stumm(new Set([...taste, ...alle.filter((id) => !noten.has(id))]), alle, taste);
    const w = clubWert(p, clubKennung(p, adresse()), FILTER) ?? null;
    if (w !== null && w !== hier.filter && !haelt) hier.m.filter(w);
    hier.filter = w;
  }

  studio.beiBild?.((o) => {
    const p = projekt(), b = besitzerVon(p);
    oeffne(b && p);
    if (!hier) return;
    // Das Stück selbst zu hören ist kein Spielen: Daraus würde nur noch einmal dasselbe.
    const muster = o.spielt && !Number.isInteger(o.kette?.glied) ? o.klingt ?? null : null;
    if (hier.fertig) {
      // Läuft das Muster noch, bis die Engine das Stück spielt, ist das kein neues Spiel.
      if (!muster) hier.fertig = 'ruht';
      if (hier.fertig !== 'ruht' || !muster) return;
      Object.assign(hier, frisch()); hoere(p, b, muster, true);
    }
    const beginnt = hier.m.bild(muster, o.klingtTick, uhr(), bpmVon(p, adresse(), muster) * TAKT / 240000, studio.ort?.aktuell?.()?.kreis ?? null);
    hoere(p, b, muster ?? b.zustand.playingPatternId, beginnt);
    const takt = Math.floor(hier.m.takte());
    if (muster && takt !== hier.takt) { hier.takt = takt; if (takt % MERKE_ALLE === 0) merken(); melde(); }
  });

  const lauf = {
    stand: () => hier?.m.stand() ?? null,
    /** Zählt mit jeder Meldung weiter: Solange sie gleich bleibt, kommt dasselbe Stück heraus. */
    fassung: () => fassung,
    /** Meldet jeden Takt und jeden Wechsel des Stücks. */
    hoere(fn) { hoerer.add(fn); return () => hoerer.delete(fn); },
    /** Übernommen: Spielt er weiter, beginnt ein neuer Mitschnitt. */
    uebernommen() { if (hier) hier.fertig = 'klingt'; },
    /** Ab jetzt neu. */
    vonVorn() { if (hier) { Object.assign(hier, frisch()); merken(); melde(); } },
    /** Jeder Befehl der Oberfläche: das Filter unter der Hand und der Drop. */
    gesendet(b) {
      if (!hier) return;
      if (b?.type === 'seqMixRegler' && b.regler === FILTER && (b.seqDeck ?? 'global') === adresse()) {
        haelt = b.griff === true;
        hier.m.filter(b.wert, !!b.start);
      } else if (b?.ort === 'studio' && b.griff === 'drop' && b.type === 'griffHalten') hier.m.drop('spannt');
      else if (b?.ort === 'studio' && b.type === 'griffLoesen' && (b.griff ?? 'drop') === 'drop') hier.m.drop(b.landen ? 'landet' : 'ab');
    },
  };
  laeufe.set(studio, lauf);
  return lauf;
}
