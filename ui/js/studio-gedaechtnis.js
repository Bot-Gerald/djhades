// Das Gedächtnis des Studios. Daraus holt das Band einen Moment zurück (`rueckschau-band.js`).
import { abonniere } from './abgriff.js';
import { handAusBefehl } from './hand-werte.js';
import { bpmVon } from './muster-tempo.js';

/** So viele Takte bleiben, bei 142 BPM viereinhalb Minuten. */
export const TAKTE_MAX = 160;
/** Je Takt sechzehn Zellen mit Tal und Spitze. */
export const ZELLEN = 16;
const SCHLAG = 960, TAKT = 4 * SCHLAG, ZELLE = TAKT / ZELLEN;
/** Weiter daneben ist ein Sprung und keine Ungenauigkeit des Kopfs: ein halber Schlag. */
const SPRUNG = SCHLAG / 2;
/** Dichter stehen die Werte einer Hand nicht (ms). */
const HAND_RASTER = 30;
/** So lange nach dem Loslassen kann die Quittung noch unterwegs sein (ms). */
const QUITTUNG_MS = 4000;

const rest = (a, b) => ((a % b) + b) % b;
const letzterVor = (liste, moment) => liste.findLast((x) => x.zeit <= moment) ?? null;

/**
 * @typedef {{ nr: number, eins: number, ab: number, bis: number, ticks: number, fuge: boolean, tal: Float32Array,
 *   spitze: Float32Array, summe: Float32Array, zahl: Uint16Array }} Takt `eins`: wann seine Eins zu hören war; `ab` und `bis`:
 *   was von ihm gespielt wurde; `fuge`: Davor war Stille oder ein Sprung; `√(summe / zahl)`: wie laut sie im Mittel war.
 */
export function erstelleGedaechtnis() {
  /** @type {Takt[]} */
  const takte = [];
  const klang = [], staende = [];
  /** Der Inhalt eines Stands steht in einem Baum. */
  let inhalt = null, rueck = [], vor = [], gesprungen = false;
  const schritt = (vater, marke) => ({ vater, marke, tiefe: (vater?.tiefe ?? -1) + 1 });
  /** Je Spur und Regler `{ spur, kennung, frei, punkte: [{ zeit, wert, haelt, bahnen, fuehrt }] }`; `frei`:
     Beim Anfassen lief an ihm keine Fahrt. */
  const hand = new Map();
  let lauf = null, naechste = 0, zelle = -1;

  function altesVergessen() {
    if (takte.length <= TAKTE_MAX) return;
    takte.splice(0, takte.length - TAKTE_MAX);
    const ab = takte[0].ab;
    for (const liste of [klang, staende]) while (liste[1]?.zeit <= ab) liste.shift();
    for (const [schluessel, h] of hand) {
      while (h.punkte[1]?.zeit <= ab) h.punkte.shift();
      if (h.punkte.length === 1 && h.punkte[0].haelt === false && h.punkte[0].zeit < ab) hand.delete(schluessel);
    }
  }

  return {
    takte, staende,
    /** Je Bild, solange etwas klingt: welches Muster, wo darin, wann, und wie viele Ticks eine Millisekunde hat; `kreis`: welche
     *  Ticks des Musters gerade kreisen (`seq-ort.js`). `true`: Ein neuer Takt hat begonnen. */
    bild({ muster, kette = false, tick, zeit, jeMs, kreis = null }) {
      if (!muster || !Number.isFinite(tick) || !(jeMs > 0)) { lauf = null; return false; }
      const phase = rest(tick, TAKT);
      let fuge = !lauf;
      if (!lauf) lauf = { ort: naechste * TAKT + phase };
      else {
        // Der Kopf sagt genau, wo im Takt es steht, die Uhr, in welchem.
        const uhr = lauf.ort + (zeit - lauf.zeit) * jeMs, daneben = rest(phase - uhr + TAKT / 2, TAKT) - TAKT / 2;
        // Wo keine ganzen Takte kreisen, sagt der Kopf nichts über die Eins. Danach liegt sie wieder, wo sie im Muster liegt.
        if (kreis && (kreis.bis - kreis.von) % TAKT && tick >= kreis.von && tick < kreis.bis) lauf.ort = uhr;
        else if (Math.abs(daneben) <= SPRUNG) lauf.ort = Math.max(lauf.ort, uhr + daneben);
        else { fuge = true; lauf.ort = naechste * TAKT + phase; }
      }
      lauf.zeit = zeit;
      const nr = Math.floor(lauf.ort / TAKT), eins = zeit - (lauf.ort - nr * TAKT) / jeMs, da = takte.at(-1);
      const neu = !da || da.nr !== nr;
      if (neu) {
        fuge ||= !da || nr !== da.nr + 1;
        if (da && !fuge) da.bis = eins;
        takte.push({ nr, eins, ab: fuge ? zeit : eins, bis: zeit, ticks: jeMs, fuge,
          tal: new Float32Array(ZELLEN), spitze: new Float32Array(ZELLEN), summe: new Float32Array(ZELLEN), zahl: new Uint16Array(ZELLEN) });
        naechste = nr + 1;
        altesVergessen();
      } else da.bis = zeit;
      const was = klang.at(-1);
      if (was?.muster !== muster || was.kette !== kette) klang.push({ zeit: neu && !fuge ? eins : zeit, muster, kette });
      return neu;
    },
    /** Eine Messung der Summe (`abgriff.js`). */
    welle(m) {
      const fein = m.huelleFein, n = fein ? fein.length / 2 : 0;
      if (!lauf || !n || !(m.huelleS > 0) || !(m.bpm > 0) || !Number.isFinite(m.tick)) return false;
      // Die Messung zählt im Plan, der Kopf im Muster: Um ganze Schläge dürfen beide auseinanderliegen.
      const ende = m.tick + Math.round((lauf.ort - m.tick) / SCHLAG) * SCHLAG, breit = m.huelleS * m.bpm / 60 * SCHLAG;
      for (let i = 0; m.da && i < n; i += 1) {
        const z = Math.floor((ende - breit * (1 - (i + 0.5) / n)) / ZELLE), nr = Math.floor(z / ZELLEN);
        const t = takte.at(-1)?.nr === nr ? takte.at(-1) : takte.at(-2)?.nr === nr ? takte.at(-2) : null;
        if (!t) continue;
        const k = z - nr * ZELLEN;
        t.tal[k] = Math.min(t.tal[k], fein[2 * i]); t.spitze[k] = Math.max(t.spitze[k], fein[2 * i + 1]);
        t.summe[k] += ((fein[2 * i + 1] - fein[2 * i]) / 2) ** 2; t.zahl[k] += 1;
      }
      const jetzt = Math.floor(ende / ZELLE), neu = jetzt !== zelle;
      zelle = jetzt;
      return neu;
    },
    /** Das Projekt trägt ab jetzt diese Nummer. `marke` nennt den Schritt. */
    stand(zeit, nummer, marke = '', art = 'schritt') {
      if (staende.at(-1)?.nummer === nummer) return;
      const sprung = typeof art === 'number', davor = inhalt;
      if (!davor) inhalt = schritt(null, '');
      else if (art === 'zurueck') {
        vor.push(davor);
        // Ein Schritt von vor dem ersten Bild.
        if (!rueck.length) { davor.marke ||= marke; davor.vater ??= { vater: null, marke: '', tiefe: davor.tiefe - 1 }; }
        inhalt = rueck.pop() ?? davor.vater;
      } else if (art === 'vor') { rueck.push(davor); inhalt = vor.pop() ?? schritt(davor, marke); }
      else {
        // Ein Sprung nach einem Sprung ersetzt ihn: Zurück führt weiter ins Jetzt von davor.
        if (!sprung || !gesprungen) rueck.push(davor);
        vor = [];
        inhalt = (sprung ? staende.findLast((s) => s.nummer <= art)?.inhalt : null) ?? schritt(davor, marke);
      }
      gesprungen = sprung;
      staende.push({ zeit, nummer, inhalt });
    },
    /** Ein Wert, den die Hand gesendet hat (`handAusBefehl`). `haelt`: `true` im Zug, `false` am Ende, `null` ohne diese Angabe. */
    griff(zeit, spur, kennung, wert, haelt = null, { bahnen = [], fuehrt = false } = {}) {
      const schluessel = `${spur}|${kennung}`;
      let h = hand.get(schluessel);
      if (!h) hand.set(schluessel, h = { spur, kennung, frei: false, punkte: [] });
      const { punkte } = h, vor = punkte.at(-2), letzt = punkte.at(-1);
      const imZug = letzt?.haelt === true || (letzt?.haelt === null && zeit - letzt.zeit < QUITTUNG_MS);
      if (!imZug) h.frei = !bahnen.length;
      fuehrt ||= h.frei && bahnen.length > 0;
      // Beim Loslassen ist die Fahrt im Projekt oft schon aus.
      if (haelt === false && imZug && !bahnen.length) bahnen = letzt.bahnen;
      // Im Zug genügt ein Wert je 30 ms; das Ende steht immer da.
      if (letzt && letzt.haelt === haelt && haelt !== false && letzt.fuehrt === fuehrt && vor && letzt.zeit - vor.zeit < HAND_RASTER) punkte.pop();
      punkte.push({ zeit, wert, haelt, bahnen, fuehrt });
    },

    moment: (t, a) => Math.min(t.bis, Math.max(t.ab, t.eins + a * TAKT / t.ticks)),
    klangBei: (moment) => letzterVor(klang, moment) ?? klang[0] ?? null,
    nummerBei: (moment) => (letzterVor(staende, moment) ?? staende[0])?.nummer ?? null,
    /** Was dieser Moment vom Stand von jetzt trennt, als Marken: `ohne` fiele fort, `wieder` käme zurück. */
    weg(moment) {
      let a = inhalt, b = (letzterVor(staende, moment) ?? staende[0])?.inhalt ?? a;
      const ohne = [], wieder = [];
      while (a !== b && a && b) {
        if (a.tiefe >= b.tiefe) { ohne.push(a.marke); a = a.vater; } else { wieder.unshift(b.marke); b = b.vater; }
      }
      return { ohne, wieder };
    },
    /** Alle anderen Werte trägt der Stand selbst. */
    handBei(moment) {
      const geschrieben = letzterVor(staende, moment)?.zeit ?? -Infinity, aus = [];
      // Das nächste Schreiben. Steht es noch aus, zählt die Zeit bis jetzt.
      const bis = staende.find((s) => s.zeit > moment)?.zeit ?? Math.max(moment, takte.at(-1)?.bis ?? moment);
      for (const { spur, kennung, punkte } of hand.values()) {
        const p = letzterVor(punkte, moment);
        if (!p || p.fuehrt) continue;
        const inDerHand = p.haelt === true || (p.haelt === null && p.zeit > geschrieben && punkte.some((q) => q.zeit > p.zeit && q.zeit <= bis));
        if (inDerHand || (p.zeit > geschrieben && bis - p.zeit < QUITTUNG_MS)) aus.push({ spur, kennung, wert: p.wert, bahnen: p.bahnen });
      }
      return aus;
    },
  };
}

/** So viele Stücke behalten ihr Gedächtnis: Wer kurz ein anderes öffnet, findet seine Takte wieder. */
const STUECKE = 3;
const RUHE_MS = 500;
/** So beginnt die Marke, die die Engine einem Sprung gibt (`stand_tat.rs`). */
const SPRUNGWORT = 'So war es';
const laeufe = new WeakMap();

/**
 * Hört im Studio mit, ein Lauf je Studio. `jetzt()` ist das Gedächtnis des offenen Stücks (`null`: keins, oder ein Deck ist
 * gewählt); `hoere(fn)` meldet `'takt'`, `'zelle'` und `'stand'`; `gesendet(b)` nimmt jeden Befehl der Oberfläche.
 * @param {object} studio das Objekt der Dockreiter: `beiBild`, `editor`, `adresse`
 */
export function begleite(studio) {
  const da = laeufe.get(studio);
  if (da) return da;
  const stuecke = new Map(), hoerer = new Set(), uhr = () => performance.now();
  /** `springt`: die Nummer, zu der gerade gesprungen wird. */
  let g = null, ab = null, bildUm = 0, verlauf = null, springt = null;
  const melde = (was) => { for (const fn of hoerer) fn(was); };
  const projekt = () => ((studio.adresse?.() ?? 'global') === 'global' ? studio.schreibweg?.projekt?.() ?? null : null);

  /** Welches Stück offen ist und welche Nummer es trägt. Beides ändert sich selten, gefragt wird je Bild. */
  function abgleichen() {
    const p = projekt(), name = p ? studio.editor?.projektName?.() ?? null : null;
    if (!name) { if (g) { g = null; melde('stand'); } return null; }
    let neu = stuecke.get(name);
    if (!neu) {
      stuecke.set(name, neu = erstelleGedaechtnis());
      if (stuecke.size > STUECKE) stuecke.delete([...stuecke.keys()].find((n) => stuecke.get(n) !== g && n !== name));
    }
    const gewechselt = neu !== g, andere = neu.staende.at(-1)?.nummer !== p.editRevision;
    g = neu;
    if (!gewechselt && !andere) return p;
    const v = studio.editor?.verlaufStand?.() ?? null, war = gewechselt ? null : verlauf;
    verlauf = v;
    if (andere) {
      let art = 'schritt';
      if (springt !== null && v?.marke?.startsWith(SPRUNGWORT)) { art = springt; springt = null; }
      else if (war && v?.wiederholen > war.wiederholen) art = 'zurueck';
      else if (war?.wiederholen > 0 && v?.wiederholen === war.wiederholen - 1 && v.marke === war.markeVor) art = 'vor';
      g.stand(uhr(), p.editRevision, (art === 'zurueck' ? v.markeVor : v?.marke) ?? '', art);
    }
    melde('stand');
    return p;
  }
  function hoerZu(ja) {
    if (ja === !!ab) return;
    // Dieselbe Quelle wie das Laufband der Griffe: Beide teilen sich eine Verbindung, und wer leiser hört, macht die Takte nicht kleiner.
    if (ja) ab = abonniere({ quelle: 'studio' }, (m) => {
      if (uhr() - bildUm > RUHE_MS) { hoerZu(false); return; }
      if (g?.welle(m)) melde('zelle');
    }, { bilder: 30 });
    else { ab(); ab = null; }
  }

  studio.beiBild?.((o) => {
    bildUm = uhr();
    const p = abgleichen(), klingt = p && o.klingt && Number.isFinite(o.klingtTick) ? o.klingt : null;
    const bpm = bpmVon(p, 'global', klingt);
    const neu = g?.bild({ muster: klingt, kette: Number.isInteger(o.kette?.glied), tick: o.klingtTick, zeit: bildUm, jeMs: bpm * SCHLAG / 60000,
      kreis: studio.ort?.aktuell?.()?.kreis ?? null });
    hoerZu(!!klingt);
    if (neu) melde('takt');
  });
  studio.schreibweg?.abonniere?.(() => { abgleichen(); });

  const lauf = {
    jetzt: () => g,
    hoere(fn) { hoerer.add(fn); return () => hoerer.delete(fn); },
    /** Das nächste Schreiben mit dem Wort eines Sprungs führt zu dieser Nummer; `null`:
       Er kam nicht zustande. */
    springe(nummer) { springt = nummer; },
    gesendet(b) {
      const p = g && b ? projekt() : null;
      if (!p) return;
      const zeit = uhr(), wo = { muster: g.klangBei(zeit)?.muster ?? null, kette: studio.editor?.kettenLage?.() ?? null };
      for (const h of handAusBefehl(p, b, wo)) g.griff(zeit, h.spur, h.kennung, h.wert, h.haelt, h);
    },
  };
  laeufe.set(studio, lauf);
  return lauf;
}
