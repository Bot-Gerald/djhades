// Die Bühne des Studios: das laufende Stück als Galaxie der 3D-Ansicht. Gezeichnet wird in `buehne.js` mit demselben Zeichner wie am
// Deck.
import { BAENDER } from './abgriff.js';
import { schwungStelle, schwungVon } from './schwung-stelle.js';
import { pausenLesen, pausiert } from './seq-ablauf-modell.js';
import { bpmVon, klangGruppe, mixVon } from './seq-mixer-modell.js';
import { seqBesitzer } from './seq-projekt.js';
import {
  BAHN_FELDER, EINSATZ, GRENZE_BASS_HZ, GRENZE_HOEHEN_HZ, HOCH_FELDER, LEBEN, TON, W, Ebenenrechner, ereignisLeuchtet, huelleUndAnzeige,
  VORSCHAU, neueGalaxie, radiusFuerZeile, setze, zuendeKick, zufall,
} from './welle3d-galaxie.js';
import { hzFuerZeile, zeileFuerHz } from './welle3d-szene.js';

/** Ticks je Takt und je Sekunde bei einem Schlag je Minute. */
const TAKT = 3840, TICKS_JE_BPM_S = 16;
/** Bezug der Zeilen: dieselbe Achse wie am Deck bei 48 kHz. */
const HZ_MAX = 24000;
/** Der untere Rand der Leuchtkraft in dBFS, die Vorgabe des Decks. */
const BODEN_DB = -72;
/** So lange gilt ein Messbild als jetzt, und so lange klingt das Stück nach dem letzten Ton noch. */
const FRISCH_MS = 400;
/** Leiser schlägt nichts an; so lange wartet ein Anschlag darauf, hörbar zu werden (eine Fläche schwillt an). */
const HOERBAR_DB = -60, WARTEN_S = 0.8;
const RUECKBLICK_S = 0.1;
/** Näher zusammen ist es derselbe Ton (eine Zeile ist rund ein Halbton). */
const GLEICH_ZEILEN = 0.55;
/** Ein Stern, der wieder anschlägt, überspringt sein Aufglühen. Dann der Puls: so hell steht er, so viel kommt mit dem Anschlag dazu,
 * so schnell geht es wieder. */
const EINSTIEG_S = 0.06, STEHT = 0.72, AKZENT = 0.5, AKZENT_S = 0.09;
/** So weit neben dem Anschlag zählt eine Note noch zu ihm (rund 25 ms), und so viele Töne hat ein Akkord höchstens. */
const NOTE_TICKS = 60, AKKORD_MAX = 4;
/** Kick und Bass gelten ab diesem Pegel als da; gesucht wird ihr Einsatz so viele Takte voraus. */
const TIEF_DB = -50, VORAUS_TAKTE = 4;
/** So viel stärker als Mitte und Höhen sind die Tiefen einer Trommel, die nur dem Kern gehört: ein Grollen wirft keine Funken. */
const NUR_TIEF = 30;
/**
 * Der Drop: So eng zieht ein gehaltener den Ring in seinen sechzehn Schlägen, und so kurz vor dem Einschlag ist die nächste Kick die
 * neue.
 */
const DROP_ENG = 0.78, DROP_SCHLAEGE = 16, EINSCHLAG_MS = 90;

/** Leistung zu jedem Byte des Spektrums: 0 = still, 255 = 0 dBFS. */
const LEISTUNG = Float64Array.from({ length: 256 }, (_, b) => (b ? 10 ** ((b / 255 * 96 - 96) / 10) : 0));
/**
 * Dieselbe Musik steht am Deck höher: Es misst mit halb so langem Fenster und nimmt das Maximum aus vier Rahmen, das hebt Kurzes und
 * Breites. Der Unterschied je Ebene, gerechnet an einem Beat aus Kick, Bass, Akkord, Clap und Hats, als Leistung.
 */
const WIE_AM_DECK = Object.freeze({ bass: 10 ** 0.47, beat: 10 ** 0.72, melodie: 10 ** 0.11, hoehen: 10 ** 0.39 });
const bandLage = (hz) => BAENDER * Math.log(hz / 20) / Math.log(1000);
const bandHz = (i) => 20 * 1000 ** ((i + 0.5) / BAENDER);
/** Das erste Band der Mitte und das erste der Höhen: Ein Band gehört dorthin, wo seine Mitte liegt. */
export const MITTE_AB = Math.ceil(bandLage(GRENZE_BASS_HZ) - 0.5), HOEHEN_AB = Math.ceil(bandLage(GRENZE_HOEHEN_HZ) - 0.5);
const klemme = (x, a, b) => Math.min(b, Math.max(a, x));
const notenHz = (n) => 440 * 2 ** ((n - 69) / 12);

// ── Das Stück ──────────────────────────────────────────────────────────────

const RANG = { kick: 0, bass: 1, ton: 2, trommel: 3 };
const tickVon = (t) => (t?.tick ?? 0) + (t?.subTick ?? 0) / 4294967296;
/** Das Grollen heißt oft nach der Kick, gehört aber zum Bass: Mit ihm blitzte der Kern bei jedem Sechzehntel. */
const istKick = (s) => { const k = s.content?.instrument?.name ?? ''; return !/rumble/i.test(k) && (/kick$/i.test(k) || /^kick/i.test(s.name ?? '')); };

/**
 * Die Noten eines Musters je Spur, dort, wo sie klingen. Ein Stand wird nie verändert, nur ersetzt: Was der Agent nicht angefasst
 * hat, ist schon gelesen.
 */
const gelesen = new WeakMap();
function notenVon(muster, je) {
  const da = gelesen.get(muster);
  if (da?.je === je) return da.nach;
  const nach = new Map(), schwung = schwungVon(muster);
  for (const n of muster.notes ?? []) {
    if (!nach.has(n.trackId)) nach.set(n.trackId, []);
    nach.get(n.trackId).push({ tick: schwungStelle(tickVon(n.start) * je, schwung, schwung.tracks?.[n.trackId] ?? 1), note: n.pitch, spur: n.trackId });
  }
  for (const l of nach.values()) l.sort((a, b) => a.tick - b.tick);
  gelesen.set(muster, { je, nach });
  return nach;
}

/**
 * Was die Bühne vom Projekt wissen muss, einmal je Fassung gerechnet: je Spur ihre Rolle und ihren Arm, je Muster ihre Noten dort, wo
 * sie klingen, und die Folge der Muster. Wirft wie `seqBesitzer`, wenn das Projekt an dieser Adresse keinen Sequenzer hat.
 */
export function stueckVon(projekt, adresse = 'global') {
  const { spuren, muster, zustand } = seqBesitzer(projekt, adresse), je = 960 / (projekt.ppq || 960);
  const kicks = new Set(spuren.filter(istKick).map((s) => s.id));
  if (!kicks.size) kicks.add(mixVon(projekt, adresse).duckQuelle);
  const solo = spuren.some((s) => s.channel?.solo === true);
  let arme = 0;
  const liste = spuren.map((s, nr) => {
    const gruppe = klangGruppe(s), art = kicks.has(s.id) ? 'kick' : gruppe === 'trommeln' ? 'trommel' : gruppe === 'bass' ? 'bass' : 'ton';
    return { id: s.id, nr, art, arm: art === 'kick' || art === 'trommel' ? 0 : arme++ % 2, stumm: s.channel?.mute === true || (solo && s.channel?.solo !== true), noten: new Map() };
  });
  const mustern = new Map();
  for (const m of muster) {
    const noten = notenVon(m, je), tief = [];
    for (const s of liste) {
      const l = noten.get(s.id);
      if (!l) continue;
      s.noten.set(m.id, l);
      if (!s.stumm && (s.art === 'kick' || s.art === 'bass')) tief.push(...l);
    }
    mustern.set(m.id, { id: m.id, name: m.name, laenge: Math.max(1, tickVon(m.length) * je), tief: tief.sort((a, b) => a.tick - b.tick) });
  }
  const folge = !zustand.chainEnabled ? [] : (zustand.chain ?? []).map((g) => ({ muster: g.patternId, mal: Math.max(0, g.repeats ?? 1), pausen: pausenLesen(g.pauses) }));
  return { spuren: liste, muster: mustern, bpm: bpmVon(projekt, adresse), folge: folge.some((g) => g.mal) ? folge : [] };
}

/**
 * Welche Spuren gemessen werden, höchstens `platz`: zuerst, was im klingenden Muster spielt, Kick und Bass vor den Melodien, die Trommeln
 * zuletzt, sonst die vollere. Was erst später drankommt, füllt auf; so ist es beim Musterwechsel schon da.
 */
export function quellenVon(stueck, klingt, platz = 15) {
  const zahl = (s) => s.noten.get(klingt)?.length ?? 0, alle = (s) => { let n = 0; for (const l of s.noten.values()) n += l.length; return n; };
  return stueck.spuren.filter((s) => s.noten.size).map((s) => ({ s, da: zahl(s) > 0 ? 0 : 1, n: zahl(s) || alle(s) }))
    .sort((a, b) => a.da - b.da || RANG[a.s.art] - RANG[b.s.art] || b.n - a.n || a.s.nr - b.s.nr).slice(0, platz).map((x) => x.s);
}

/**
 * In wie vielen Ticks setzt Kick oder Bass ein? `wo` ist die klingende Stelle: Glied der Folge samt Wiederholung (ohne Kette -1), Muster und
 * Tick darin. Pausen des Ablaufs und stumme Spuren zählen nicht.
 */
export function bisEinsatz(stueck, { glied = -1, mal = 0, muster, tick }, hoechstens = VORAUS_TAKTE * TAKT) {
  const inKette = stueck.folge[glied]?.muster === muster, folge = inKette ? stueck.folge : [{ muster, mal: 1, pausen: null }];
  let g = inKette ? glied : 0, runde = inKette ? mal : 0, ab = tick, weg = -tick;
  while (weg <= hoechstens) {
    const m = stueck.muster.get(folge[g].muster);
    if (!m) return null;
    for (const n of m.tief) {
      if (n.tick <= ab || (folge[g].pausen && pausiert(folge[g].pausen, n.spur, runde * m.laenge + n.tick))) continue;
      return weg + n.tick <= hoechstens ? weg + n.tick : null;
    }
    weg += m.laenge; ab = -1; runde += 1;
    // Ein Glied ohne Wiederholungen klingt nie; das klingende selbst hat eine, die Suche endet also.
    if (runde >= folge[g].mal) { runde = 0; do g = (g + 1) % folge.length; while (!folge[g].mal); }
  }
  return null;
}

// ── Der Klang ──────────────────────────────────────────────────────────────

/** Wo die feinen Felder der Bahnen und des Rands im Spektrum des Abgriffs liegen: Band davor, Anteil des nächsten. Über 20 kHz misst
 * der Abgriff nichts; dort bleibt es dunkel. */
function felderLagen(anzahl, hzBei) {
  const band = new Int16Array(anzahl), teil = new Float64Array(anzahl);
  for (let k = 0; k < anzahl; k += 1) {
    const lage = bandLage(hzBei((k + 0.5) / anzahl)) - 0.5, i = Math.floor(lage);
    band[k] = i >= 0 && i < BAENDER - 1 ? i : -1;
    teil[k] = lage - i;
  }
  return { band, teil };
}

/** Eine gemessene Spur. */
const neueQuelle = (s) => ({ s, p: new Float64Array(BAENDER), db: -120, tief: 0, mitte: 0, hoch: 0, zeile: 0, zahl: null, anUm: NaN, erkanntUm: 0, hz: NaN, tick: NaN });

/** Der Klang der Bühne: nimmt Messbilder des Abgriffs, `plane` macht daraus je Bild den Zustand `z` der Galaxie. */
export function erstelleBuehnenKlang() {
  const z = neueGalaxie(), rechner = new Ebenenrechner(0, 2 * HZ_MAX, HZ_MAX), { bass, hoehen } = rechner.grenzen;
  z.rechnerGrenzen = rechner.grenzen;
  const bahnen = felderLagen(BAHN_FELDER, (u) => hzFuerZeile(bass + u * (hoehen - bass), HZ_MAX));
  const rand = felderLagen(HOCH_FELDER, (u) => hzFuerZeile(hoehen + u * rechner.nh, HZ_MAX));
  const summe = new Float64Array(BAENDER), melodie = new Float64Array(BAENDER), anteil = new Float64Array(BAENDER).fill(1), ton = new Float64Array(BAENDER), schlag = new Float64Array(BAENDER);
  const raster = { intervalS: 0.5, beatsPerBar: 4 }, kommt = { inS: 0, takte: 0 };
  const quellen = new Map(), sternSpur = new Int32Array(z.toene.length).fill(-1), sternHell = new Float64Array(z.toene.length), sternUm = new Float64Array(z.toene.length);
  let stueck = null, bpm = NaN, neu = false, summeMs = -1e9, klangMs = -1e9, planTick = NaN;
  let tiefUm = 0, einsatzUm = NaN, gesuchtUm = -1e9, naehe = 0, naeheAb = 0, restAb = 0;

  /** Der Klang aller Quellen als ein Bild: vier Ebenen, die Bahnen und der Rand. */
  function mische() {
    ton.fill(0); schlag.fill(0);
    let tief = 0, unten = 0;
    for (const q of quellen.values()) {
      const nach = q.s.art === 'kick' || q.s.art === 'trommel' ? schlag : ton;
      for (let i = 0; i < HOEHEN_AB; i += 1) nach[i] += q.p[i];
      if (q.s.art !== 'kick') for (let i = 0; i < MITTE_AB; i += 1) unten += q.p[i];
    }
    for (let i = 0; i < MITTE_AB; i += 1) tief += summe[i];
    tief *= WIE_AM_DECK.bass / MITTE_AB;
    z.roh[W.BASS] = tief; z.roh[W.STEHEND] = Math.min(tief, unten * WIE_AM_DECK.bass / MITTE_AB); z.roh[W.KICK] = tief - z.roh[W.STEHEND];
    let mel = 0, beat = 0, hoch = 0;
    for (let i = MITTE_AB; i < HOEHEN_AB; i += 1) {
      // Klingt nur noch der Hall, gehört er, wem er eben gehörte.
      if (ton[i] + schlag[i] > 1e-8) anteil[i] = ton[i] / (ton[i] + schlag[i]);
      melodie[i] = anteil[i] * summe[i];
      mel += melodie[i]; beat += summe[i] - melodie[i];
    }
    for (let i = HOEHEN_AB; i < BAENDER; i += 1) hoch += summe[i];
    z.roh[W.MELODIE] = mel * WIE_AM_DECK.melodie / (HOEHEN_AB - MITTE_AB);
    z.roh[W.BEAT] = beat * WIE_AM_DECK.beat / (HOEHEN_AB - MITTE_AB);
    z.roh[W.HOEHEN] = hoch * WIE_AM_DECK.hoehen / (BAENDER - HOEHEN_AB);
    for (let k = 0; k < BAHN_FELDER; k += 1) {
      const i = bahnen.band[k], t = bahnen.teil[k];
      z.bahnRoh[k] = i < 0 ? 0 : (melodie[i] * (1 - t) + melodie[i + 1] * t) * WIE_AM_DECK.melodie;
    }
    for (let k = 0; k < HOCH_FELDER; k += 1) {
      const i = rand.band[k], t = rand.teil[k];
      z.hochRoh[k] = i < 0 ? 0 : (summe[i] * (1 - t) + summe[i + 1] * t) * WIE_AM_DECK.hoehen;
    }
  }

  /** Ein Ton zündet seinen Stern, oder er lässt den wieder aufleuchten, der dort schon steht. */
  function stern(s, hz, hell, um) {
    if (!(hz >= GRENZE_BASS_HZ && hz < GRENZE_HOEHEN_HZ)) return;
    const zeile = zeileFuerHz(hz, HZ_MAX);
    let platz = -1, aeltester = 0;
    for (let i = 0; i < z.toene.length && platz < 0; i += 1) {
      const p = z.toene[i];
      if (sternSpur[i] === s.nr && Math.abs(p.zeile - zeile) < GLEICH_ZEILEN && z.zeit - p.t0 < 0.9 * p.leben) platz = i;
      else if (p.t0 < z.toene[aeltester].t0) aeltester = i;
    }
    if (platz < 0) {
      platz = aeltester;
      const p = z.toene[platz], saat = 97 * s.nr + Math.round(zeile);
      // Der Platz hängt nur an Spur und Tonhöhe: Nach einer Pause zündet derselbe Ton an derselben Stelle.
      p.t0 = um; p.leben = TON.leben; p.zeile = zeile;
      p.radius = radiusFuerZeile(zeile, rechner.grenzen) + 0.008 * (zufall(saat, 78) - 0.5);
      p.phase = s.arm * Math.PI + 0.24 * (zufall(saat, 77) - 0.5);
      sternSpur[platz] = s.nr;
      z.zaehler.toene += 1;
    } else z.toene[platz].t0 = um - EINSTIEG_S;
    sternHell[platz] = hell; sternUm[platz] = um;
  }

  /** Die Töne eines Anschlags: der Akkord, der dort im Muster steht, gestimmt nach dem Ton, den das Gerät nennt; ohne Note dieser Ton. */
  function toene(q, ort, um) {
    // Heller als im Deck: Dort trägt der Median die Töne, hier meint jeder Stern eine Note, die man finden will.
    const hell = klemme((q.db + 60) / 34, 0.55, 1.4), liste = q.s.noten.get(ort?.klingt), laenge = stueck?.muster.get(ort?.klingt)?.laenge;
    let von = -1, bis = -1;
    if (liste && laenge && Number.isFinite(q.tick) && Number.isFinite(planTick) && Number.isFinite(ort.klingtTick)) {
      // Der Plan zählt über die ganze Folge, das Muster ab seinem Anfang; dazwischen liegen ganze Viertel.
      const versatz = 960 * Math.round((planTick - ort.klingtTick) / 960), stelle = (((q.tick - versatz) % laenge) + laenge) % laenge;
      let naechste = Infinity;
      for (let i = 0; i < liste.length; i += 1) {
        const weit = Math.abs(liste[i].tick - stelle), d = Math.min(weit, laenge - weit);
        if (d > NOTE_TICKS || d > naechste + 1) continue;
        if (d < naechste - 1) von = i;
        naechste = Math.min(naechste, d); bis = i;
      }
    }
    if (von < 0) { stern(q.s, q.hz, hell, um); return; }
    // Viele Geräte klingen um ganze Oktaven neben ihrer Note; das gilt dann dem ganzen Akkord. Jeder andere Abstand ist ein Gleiten, das
    // noch unterwegs ist: Es zählt, wohin.
    let oktaven = Infinity;
    if (q.hz > 0) for (let i = von; i <= bis; i += 1) {
      const d = (69 + 12 * Math.log2(q.hz / 440) - liste[i].note) / 12, ganz = Math.round(d);
      if (Math.abs(d - ganz) < 0.05 && Math.abs(ganz) < Math.abs(oktaven)) oktaven = ganz;
    }
    if (oktaven === Infinity) oktaven = 0;
    for (let i = von, n = 0; i <= bis && n < AKKORD_MAX; i += 1, n += 1) stern(q.s, notenHz(liste[i].note + 12 * oktaven), hell, um);
  }

  /** Ein wartender Anschlag zündet, sobald er zu hören ist. */
  function zuende(q, ort, jetztMs) {
    if (q.db < HOERBAR_DB) { if (jetztMs - q.erkanntUm > 1000 * WARTEN_S) q.anUm = NaN; return; }
    const alt = Math.max(0, jetztMs - q.anUm) / 1000, um = z.zeit - (alt <= RUECKBLICK_S ? alt : 0), art = q.s.art;
    q.anUm = NaN;
    if (art === 'kick') { if (um - z.letzterKickWand >= EINSATZ.kick.sperreS) zuendeKick(z, um, klemme((q.db + 36) / 30, 0.25, 1), bpm); return; }
    if (art !== 'trommel') { toene(q, ort, um); return; }
    if (q.tief > NUR_TIEF * Math.max(q.mitte, q.hoch)) return;
    const hell = klemme((q.db + 42) / 30, 0.25, 1);
    if (q.hoch > q.mitte) {
      if (um - z.letzter.glitzer < EINSATZ.glitzer.sperreS) return;
      setze(z.glitzer, z.naechster, 'glitzer', um, hell, LEBEN.glitzer);
      z.letzter.glitzer = um; z.zaehler.glitzer += 1;
    } else if (um - z.letzter.beat >= EINSATZ.beat.sperreS) {
      setze(z.funken, z.naechster, 'funken', um, hell, LEBEN.funke, q.zeile);
      z.letzter.beat = um; z.zaehler.beat += 1;
    }
  }

  /** Der Ring des Drops: Gehalten wird er mit jedem Schlag enger und wartet, losgelassen schließt er sich von dort auf die Eins. */
  function spanne({ lage, schlaege, restMs }) {
    if (lage === 'landet' && restMs !== null) {
      if (!restAb) { restAb = Math.max(1, restMs); naeheAb = naehe; }
      naehe = 1 - (1 - naeheAb) * Math.min(1, restMs / restAb);
      // Die Kick auf dieser Eins schlägt ein, als wäre sie lange fort gewesen.
      if (restMs < EINSCHLAG_MS) z.letzterKickWand = -1e9;
    } else { restAb = 0; naehe = Math.max(naehe, DROP_ENG * Math.min(1, Math.max(0, schlaege ?? 0) / DROP_SCHLAEGE)); }
    return (1 - naehe) * VORSCHAU.scheinTakte * 4 * raster.intervalS;
  }

  /** Was kommt: Schweigen Kick und Bass seit einem Takt, steht in `z.kommt`, wann der erste von beiden einsetzt. Der Drop geht vor. */
  function vorschau(ort, drop) {
    let inS = NaN;
    if (drop && drop.lage !== 'ruht') { inS = spanne(drop); einsatzUm = NaN; gesuchtUm = -1e9; }
    else {
      naehe = restAb = 0;
      if (z.zeit - gesuchtUm >= 0.25) {
        gesuchtUm = z.zeit;
        einsatzUm = NaN;
        if (stueck && z.laeuft && bpm > 0 && ort?.klingt && Number.isFinite(ort.klingtTick) && !ort.kreis && z.zeit - tiefUm >= 0.95 * 240 / bpm) {
          const kette = ort.kette, g = stueck.folge[kette?.glied];
          const ticks = bisEinsatz(stueck, { glied: g ? kette.glied : -1, mal: g ? Math.floor(kette.anteil * g.mal + 1e-6) : 0, muster: ort.klingt, tick: ort.klingtTick });
          if (ticks !== null) einsatzUm = z.zeit + ticks / (TICKS_JE_BPM_S * bpm);
        }
      }
      inS = einsatzUm - z.zeit;
    }
    if (inS > 0) { kommt.inS = inS; kommt.takte = inS / (4 * raster.intervalS); z.kommt[0] = kommt; } else z.kommt[0] = null;
  }

  return {
    z, raster,
    /** Das Stück und die Spuren, die gemessen werden. Wer bleibt, behält seinen Stand. */
    setzeStueck(neues, liste) {
      stueck = neues;
      const alt = new Map(quellen);
      quellen.clear();
      for (const s of liste) { const q = alt.get(s.id) ?? neueQuelle(s); q.s = s; quellen.set(s.id, q); }
      if (!Number.isFinite(bpm)) bpm = neues.bpm;
      gesuchtUm = -1e9;
    },
    /** Ein Messbild der Summe. */
    nimmSumme(b, jetztMs) {
      for (let i = 0; i < BAENDER; i += 1) summe[i] = b.da ? LEISTUNG[b.spektrum[i]] : 0;
      neu = true; summeMs = jetztMs; planTick = b.tick;
      if (b.da) klangMs = jetztMs;
      if (b.bpm > 0) bpm = b.bpm;
    },
    /** Ein Messbild einer Spur. */
    nimmSpur(id, b, jetztMs) {
      const q = quellen.get(id);
      if (!q) return;
      let tief = 0, mitte = 0, hoch = 0, schwer = 0;
      for (let i = 0; i < BAENDER; i += 1) {
        const p = q.p[i] = b.da ? LEISTUNG[b.spektrum[i]] : 0;
        if (i < MITTE_AB) tief += p; else if (i < HOEHEN_AB) { mitte += p; schwer += p * i; } else hoch += p;
      }
      neu = true;
      q.db = b.da ? Math.max(b.spitzeL, b.spitzeR) : -120;
      q.tief = tief / MITTE_AB; q.mitte = mitte / (HOEHEN_AB - MITTE_AB); q.hoch = hoch / (BAENDER - HOEHEN_AB);
      if (mitte > 0) q.zeile = zeileFuerHz(bandHz(schwer / mitte), HZ_MAX);
      if ((q.s.art === 'kick' || q.s.art === 'bass') && q.db > TIEF_DB) tiefUm = z.zeit;
      const i = b.innen;
      if (!i) return;
      const an = q.zahl !== null && i.anschlaege !== q.zahl, seit = i.seitS >= 0 ? i.seitS : 0;
      if (i.tonHz > 0) q.hz = i.tonHz; else if (an) q.hz = NaN;
      if (an) { q.erkanntUm = jetztMs; q.anUm = jetztMs - 1000 * seit; q.tick = i.tick - seit * bpm * TICKS_JE_BPM_S; }
      q.zahl = i.anschlaege;
    },
    /**
     * Ein Bild planen. `ort`: was klingt und wo (`seq-ort.js`), dazu `kette` (`kettenLage` des Editors); `drop`: sein Stand
     * (`drop-flaeche.js`). Gibt zurück, ob gezeichnet werden muss: `false`, wenn die Galaxie ruht und schon geruht hat.
     */
    plane({ jetztMs, ort = null, ruhig = false, drop = null }) {
      const dt = z.letzteMs > 0 ? klemme((jetztMs - z.letzteMs) / 1000, 0, 0.25) : 1 / 60, warRuhig = z.ruht, sprung = z.frisch;
      z.letzteMs = jetztMs; z.zeit += dt; z.frisch = false;
      const da = jetztMs - summeMs <= FRISCH_MS;
      z.daten = da;
      z.laeuft = ort?.transport === true || jetztMs - klangMs <= FRISCH_MS;
      if (neu) { neu = false; mische(); }
      raster.intervalS = 60 / (bpm > 0 ? bpm : 120);
      for (const q of quellen.values()) if (q.anUm === q.anUm) zuende(q, ort, jetztMs);
      vorschau(ort, drop);
      huelleUndAnzeige(z, { dt, da, sprung, spielt: z.laeuft && da, bpm, ruhig, bodenDb: BODEN_DB, rechner });
      for (let i = 0; i < z.toene.length; i += 1) {
        const p = z.toene[i];
        if (sternSpur[i] < 0 || z.zeit - p.t0 >= p.leben) continue;
        // Fest auf seinem Arm: Er dreht mit dem Muster.
        p.dreh = z.dreh;
        p.staerke = sternHell[i] * (ruhig ? 1 : STEHT + AKZENT * Math.exp(-(z.zeit - sternUm[i]) / AKZENT_S));
      }
      z.ruht = z.aktiv === 0 && !ereignisLeuchtet(z);
      return !(z.ruht && warRuhig);
    },
  };
}
