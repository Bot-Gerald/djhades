// Die Front der Trommelgeräte Kerberos, Hypnos, Thanatos und Asphodelos: ein Instrument zum Spielen.
//
// Oben die Modulwand der gewählten Stimme: links der ganze Schlag als Schwingung, dann je Reglergruppe ein eigenes Bild,
// rechts Ausgang und Kit.
import * as N from './geraet-noten.js';
import { klingt } from './noten-wurf.js';
import * as W from './geraet-werkzeuge.js';
import { abonniere } from './abgriff.js';
import './geraet-bild-trommel.js';
import { formZeichen } from './geraet-bild-tonkurve.js';
import { baueInstrument, rollenSpeicher } from './geraet-instrument.js';
import { hzText } from './frequenz.js';
import { konstanten, runde, stufenVon } from './geraet-katalog.js';
import { bahnenImMuster } from './geraet-musterklang.js';
import {
  PEGEL_PARAM, abgriffVonSpur, abonniereLive, anspielen, baueKnopf, erstelleMenue, geraetWerteAus, ersterTakt, liveWert, musterJetzt, musterMarke, rasterTakt, rolleZuSpur,
  spurWert, stimmeVonSpur, werteLokal,
} from './geraet-regler.js';
import { neueId, stimmwahl } from './protocol.js';
import { erstelleSchlagSchreiber } from './schlag-schreiber.js';
import { schlagWort } from './schlag-name.js';
import { leuchte } from './leichte-anzeige.js';
import { trommelPlan } from './trommel-plan.js';
import { vorDerForm } from './kick-stift.js';
import { FORMEN, ZEICHNEN, formWerte } from './tonkurve.js';
import { bpmVon } from './muster-tempo.js';
import { grollenWieKick, kickGrundton } from './trommel-modell.js';
import { erstelleSchlagwahl } from './trommel-schlagwahl.js';
import { TAKTE_IM_BLICK, erstelleSchritte, erstelleTaktband, schlagBloecke, seitenTakt } from './trommel-schritte.js';
import { trommelSymbol } from './trommel-symbole.js';

/** Eine Kennung für neue Noten: aus dem Schreibweg, sonst eine eigene. */
function kennungsquelle(schreibweg) {
  let n = 0;
  return () => schreibweg?.neueKennung?.() ?? `geraet-note:${Date.now().toString(36)}-${(n += 1)}`;
}

/** Ein Werkzeugknopf der Front. */
export function werkzeug(eltern, text, beschriftung, klasse = '') {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = `gf-werkzeug ${klasse}`.trim();
  b.textContent = text;
  if (beschriftung) b.setAttribute('aria-label', beschriftung);
  eltern.append(b);
  return b;
}

/**
 * Der Takt-Blätterer `‹ [takt] 1/2 ›` aus dem Baustein `geraet-werkzeuge.js` (feste Breite für „16/16“, Pfeile 24 px);
 * die Grenzen sperren die Pfeile. Charon (`geraet-front-acid.js`) benutzt ihn mit.
 */
export function taktBlaetterer(eltern, beiRichtung) {
  const b = W.blaetterer(eltern, { symbolName: 'takt', beschriftung: 'Takt', zurueck: 'Voriger Takt', vor: 'Nächster Takt',
    beiRichtung, klasse: 'gf-takt' });
  b.wert.classList.add('gf-takt-text');
  return {
    zeige(n, von) {
      b.zeige(W.blaettererText(n, von), { amAnfang: n <= 1, amEnde: n >= von, satz: `Takt ${n} von ${von}` });
    },
  };
}

/**
 * Eine Meldezeile der Front (gesperrte Handlung, Begrenzung): ein Satz, kein Dialog. Hängt die Front beim Aufbau
 * noch nicht im Fenster, sucht sie den Platz beim ersten Satz. Der volle Satz steht im `title` (der Fuß kürzt mit
 * Ellipse).
 */
export function meldezeile(eltern) {
  const zeile = document.createElement('p');
  zeile.className = 'gf-meldung';
  zeile.setAttribute('role', 'status');
  const platzSuchen = () => eltern.closest?.('.geraet-fenster')?.querySelector('.geraet-meldeplatz') ?? null;
  let platz = platzSuchen();
  (platz ?? eltern).append(zeile);
  return (satz) => {
    if (!platz) {
      platz = platzSuchen();
      if (platz) platz.append(zeile);
    }
    const text = satz ?? '';
    if (zeile.textContent === text) return;
    zeile.textContent = text;
    if (text) zeile.title = text; else zeile.removeAttribute('title');
  };
}

/** Die Werkzeuge der Trommelfront: die vier gemeinsamen und das Klappen (Schlag mit Nachschlag). */
const WERKZEUGE = Object.freeze([...W.MALWERKZEUGE.slice(0, 3), 'klappen', 'radierer']);

/** Ab dieser Breite stehen alle Module einer Stimme in einer Reihe, darunter in zweien. */
const QUER_AB = 1120;
/**
 * Was jede Trommelfront von der letzten weiß, damit sie beim Bau nichts ausmessen muss: die Form je Ort (Dock oder Fenster), die
 * Farbe der Familie je Thema und der Platz des Musters auf einer Taste. Der Beobachter berichtigt es noch im selben Bild.
 */
const GEMERKT = { form: new Map(), farbe: new Map(), muster: new Map() };
const themaJetzt = () => document.documentElement?.dataset?.thema ?? '';
/** Beim Trommeln baut sich die Wand erst um, wenn die Hand so lange ruht (ms): Kein Schlag wartet auf sie. */
const RUHE_MS = 110;
/** Das Muster auf einer Taste. */
const MUSTER_HOCH = 11, MUSTER_RAND = 24, TASTEN_LUECKE = 4;
/**
 * Die Schläge einer Stimme als Blöcke auf ihrer Taste; auf jedem leeren Viertel liegt ein Strich auf dem Boden.
 * @param {({ noteId?: string|null, frei?: boolean, velocity?: number }|null)[]} zellen
 * @param {number} b
 * @param {number} h der Platz in Gerätepixeln
 */
export function tastenMuster(zellen, b, h) {
  const je = b / Math.max(1, zellen.length), strich = Math.max(1, Math.floor(je) - 1);
  const an = schlagBloecke(zellen.map((z) => (z?.noteId || z?.frei ? z.velocity || 100 : 0)), b, h).map(([x, y, w, hoch]) => `M${x} ${y}h${w}v${hoch}h-${w}z`).join('');
  const aus = zellen.map((z, i) => (i % 4 || z?.noteId || z?.frei ? '' : `M${Math.round(i * je)} ${h - 1}h${strich}v1h-${strich}z`)).join('');
  return { an, aus };
}
/** Je Sechzehntel eines Musters der stärkste Anschlag einer Spur, 0 bis 127: was das Taktband von ihr zeigt. */
export function anschlaegeJeSchritt(noten, spurId, takte) {
  const je = new Uint8Array(takte * N.SCHRITTE_JE_TAKT), breit = N.TAKT_TICKS / N.SCHRITTE_JE_TAKT;
  for (const n of noten) {
    if (n.trackId !== spurId) continue;
    const i = Math.floor(N.tickVon(n.start) / breit);
    if (i >= 0 && i < je.length) je[i] = Math.max(je[i], Math.min(127, Number(n.velocity) || 100));
  }
  return je;
}

/**
 * Die Trommelfront: Modulwand oben, Schlagflächen in der Mitte, Schritte unten.
 * @param {HTMLElement} huelle Inhalt des Fensters
 * @param {{ geraet: object, artInfo: object, katalog: object, schreibweg: object, sende: Function, ort?: object,
 *           zustand: { rolle?: string|null, ansicht?: string|null, takt?: number }, merke: (teil: object) => void }} ctx
 */
export function frontTrommel(huelle, ctx) {
  const { artInfo, katalog, schreibweg, sende = () => {}, ort } = ctx;
  const ac = new AbortController();
  const s = { signal: ac.signal };
  const konst = konstanten(katalog);
  const kennung = kennungsquelle(schreibweg);
  const geraetJetzt = () => schreibweg?.projekt?.()?.extensions?.beatgeraete?.liste?.find((g) => g.id === ctx.geraet.id)
    ?? ctx.geraet;
  const rollen = (artInfo.rollen ?? []).map((r) => ({ ...r, spur: rolleZuSpur(geraetJetzt())[r.rolle] ?? null }));
  const mitSpur = rollen.filter((r) => r.spur);
  let gewaehlt = rollen.find((r) => r.rolle === ctx.zustand.rolle && r.spur) ?? mitSpur[0] ?? rollen[0];
  let ansicht = ctx.zustand.ansicht === 'alle' ? 'alle' : 'eins';
  let takt = ersterTakt(ort?.aktuell?.(), ctx.zustand.takt);
  let mitziehen = true;
  let laufTakt = null;
  let laufSchritt = null;
  let mitschneiden = false;
  let farbe = GEMERKT.farbe.get(themaJetzt()) ?? '#c97f58';
  const knoepfe = new Set();
  const tafel = (klangart) => katalog?.klangarten?.find((k) => k.name === klangart)?.parameter ?? [];
  const tafeln = new Map(rollen.map((r) => [r.rolle, tafel(r.klangart)]));
  const projekt = () => schreibweg?.projekt?.();

  const teil = (eltern, klasse, art = 'div') => {
    const e = document.createElement(art);
    e.className = klasse;
    eltern.append(e);
    return e;
  };
  const wurzel = document.createElement('div');
  wurzel.className = 'gf gf-trommel tf';
  const platzName = () => huelle.closest?.('.geraet-fenster')?.dataset?.format ?? '';
  wurzel.dataset.form = GEMERKT.form.get(platzName()) ?? 'quer';
  wurzel.dataset.ansicht = ansicht;
  huelle.classList?.add('gi-huelle');
  huelle.append(wurzel);
  const oben = teil(wurzel, 'tf-oben');
  const felle = teil(wurzel, 'tf-felle');
  const schritte = teil(wurzel, 'tf-schritte');
  const melde = meldezeile(schritte);

  const wertVon = (r) => (id) => {
    const p = tafeln.get(r.rolle)?.find((x) => x.id === id);
    if (!p) return undefined;
    return (r.spur ? liveWert(r.spur, id) ?? spurWert(projekt(), r.spur, id) : undefined) ?? p.vorgabe;
  };

  // ── Die Schlagflächen ────────────────────────────────────────────────────────────────────────────
  felle.setAttribute('role', 'group');
  felle.setAttribute('aria-label', 'Trommeln: oben laut, unten leise');
  felle.style.setProperty('--tf-spalten', String(rollen.length));
  const svgTeil = (eltern, art, klasse) => {
    const e = document.createElementNS('http://www.w3.org/2000/svg', art);
    if (klasse) e.setAttribute('class', klasse);
    eltern.append(e);
    return e;
  };
  /** rolle → { feld, knopf, licht, reihe } */
  const pads = new Map();
  let musterPlatz = GEMERKT.muster.get(platzName()) ?? { b: 100, h: MUSTER_HOCH }, reihen = null;
  rollen.forEach((r) => {
    const feld = teil(felle, 'tf-pad');
    feld.dataset.rolle = r.rolle;
    const knopf = teil(feld, 'tf-fell', 'button');
    knopf.type = 'button';
    knopf.dataset.rolle = r.rolle;
    knopf.dataset.anspielen = r.rolle;
    knopf.setAttribute('aria-label', `${r.anzeigename} anspielen und wählen`);
    const licht = teil(knopf, 'tf-licht', 'i');
    const wort = document.createElement('span');
    wort.className = 'tf-padname';
    wort.textContent = schlagWort(r.anzeigename);
    knopf.append(trommelSymbol(r.rolle, 14), wort);
    const svg = svgTeil(feld, 'svg', 'tf-reihe');
    svg.setAttribute('preserveAspectRatio', 'none');
    svg.setAttribute('aria-hidden', 'true');
    const reihe = { svg, aus: svgTeil(svg, 'path', 'tf-reihe-aus'), an: svgTeil(svg, 'path', 'tf-reihe-an'), stand: '' };
    pads.set(r.rolle, { feld, knopf, licht, reihe, wort, schlag: null });
    if (!r.spur) {
      knopf.disabled = true;
      knopf.title = `${r.anzeigename}: ohne Spur`;
      feld.dataset.ohneSpur = 'ja';
      return;
    }
    knopf.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      if (e.shiftKey) { waehle(r); return; }
      const k = knopf.getBoundingClientRect();
      const tiefe = Math.min(1, Math.max(0, (e.clientY - k.top) / Math.max(1, k.height)));
      schlage(r, Math.round(127 - 92 * Math.max(0, tiefe - 0.12) / 0.88));
      waehle(r, { gespielt: true });
    }, s);
    // Klick von der Tastatur (Enter): `detail` ist dann 0; der Zeiger hat schon beim Drücken geschlagen.
    knopf.addEventListener('click', (e) => { if (e.detail === 0) { schlage(r, 100); waehle(r); } }, s);
    knopf.addEventListener('contextmenu', (e) => { e.preventDefault(); waehle(r); }, s);
    const pegel = baueKnopf(feld, {
      geraet: ctx.geraet, geraetJetzt, artInfo, rollen: [r.rolle], param: { ...PEGEL_PARAM }, schreibweg, sende,
      nameZeigen: false, beschriftung: `${r.anzeigename} Pegel`, beiHinweis: (satz) => melde(satz),
    });
    pegel.element.classList.add('tf-pegel');
    knoepfe.add(pegel);
  });

  // ── Echte Aufnahmen: Welchen Schlag eine Taste spielt, ist wählbar; Name und Bild der Taste folgen ihm ──
  const schlagParam = tafel(rollen[0]?.klangart).find((p) => p.id === 'sample.hit') ?? null;
  const schlagNamen = stufenVon(schlagParam)?.map((x) => x.name) ?? [];
  const schlagVon = (r) => Math.round(wertVon(r)('sample.hit') ?? 0);
  const nameVon = (r) => (schlagParam && schlagVon(r) ? schlagNamen[schlagVon(r)] : null) ?? r.anzeigename;
  function zeigePadnamen() {
    if (!schlagParam) return;
    for (const r of mitSpur) {
      const p = pads.get(r.rolle), name = nameVon(r);
      if (p.schlag === name) continue;
      p.schlag = name;
      p.wort.textContent = schlagWort(name);
      p.knopf.title = name;
      p.knopf.setAttribute('aria-label', `${name} anspielen und wählen`);
      p.knopf.querySelector('.sym')?.replaceWith(trommelSymbol(r.rolle, 14, name));
    }
    if (!wand?.schlagwahl || gebaut !== gewaehlt) return;
    wand.schlagwahl.zeige(schlagVon(gewaehlt));
    const zeichen = trommelSymbol(gewaehlt.rolle, 15, nameVon(gewaehlt));
    wand.stimmZeichen.replaceWith(zeichen);
    wand.stimmZeichen = zeichen;
  }

  // Folgt der Ton des Kicks der Note, hängen Tonlinie, Notenname und Obertöne an der Note, die er spielt: der zuletzt
  // gehörten.
  const folgtNote = (r) => Boolean(tafeln.get(r?.rolle)?.some((p) => p.id === 'vcokick.followNote'));
  let kickNote = { liste: null, spur: null, note: 36 };
  function noteVon(r) {
    const liste = notenAlle();
    if (kickNote.liste !== liste || kickNote.spur !== r.spur) {
      let erste = null;
      for (const n of liste) if (n.trackId === r.spur && Number.isFinite(n.pitch) && (!erste || n.start.tick < erste.start.tick)) erste = n;
      kickNote = { liste, spur: r.spur, note: erste?.pitch ?? konst.trommelTonhoehe ?? 36 };
    }
    return kickNote.note;
  }
  function merkeNote(r, note) {
    if (r !== gebaut || !folgtNote(r) || !Number.isFinite(note) || noteVon(r) === note) return;
    kickNote.note = note;
    if (wertVon(r)('vcokick.followNote') >= 0.5) wand?.instrument.aktualisiere();
  }
  /** Ein Schlag der Hand: Ton und Licht im selben Augenblick; beim Mitschneiden auch eine Note. */
  function schlage(r, staerke) {
    anspielen(sende, projekt(), r.spur, konst.trommelTonhoehe ?? 36, staerke);
    merkeNote(r, konst.trommelTonhoehe ?? 36);
    zeigeSchlag(r, staerke);
    if (mitschneiden && laufTakt !== null) schneideMit(r, staerke);
  }
  /** Das Licht der Taste leuchtet so hell wie der Anschlag und fällt in 240 ms: nur Deckkraft, nichts wandert. */
  function zeigeSchlag(r, staerke) {
    const hoehe = Math.min(1, staerke / 127);
    const p = pads.get(r.rolle);
    if (p?.licht) {
      p.leuchtet ??= leuchte(p.licht, 240);
      p.leuchtet.blitz(0.35 + 0.65 * hoehe);
    }
  }

  // Mitschneiden: Der Schlag landet auf dem nächsten Schritt. Liegt der noch vor dem Kopf, wird erst geschrieben, wenn er
  // vorbei ist — sonst klänge derselbe Schlag zweimal.
  const schrittMs = () => 15000 / Math.max(40, bpmVon(projekt(), 'global', muster()?.id));
  let schrittSeit = 0;
  function schneideMit(r, staerke) {
    const m = muster();
    const anteil = (performance.now() - schrittSeit) / schrittMs();
    const jetzt = (laufTakt - 1) * 16 + (laufSchritt - 1);
    const vor = anteil > 0.5;
    const ziel = (jetzt + (vor ? 1 : 0)) % (m.takte * 16);
    const schreiben = () => schreibe(N.trommelMalen(notenAlle(), { kennung, konst,
      aenderungen: [{ spurId: r.spur, takt: Math.floor(ziel / 16) + 1, schritt: ziel % 16 + 1, velocity: staerke }] }));
    if (vor) setTimeout(() => { if (!ac.signal.aborted) schreiben(); }, schrittMs() * (1.25 - anteil) + 40); else schreiben();
  }

  /**
   * Form nach Platz: alle Module in einer Reihe oder in zweien. Die Höhe gibt das Stilblatt vor. Die Breite bringt der Beobachter mit.
   */
  function ordne(eintraege) {
    const breit = eintraege.find((e) => e.target === huelle)?.borderBoxSize?.[0]?.inlineSize;
    if (!breit) return;
    const thema = themaJetzt();
    if (!GEMERKT.farbe.has(thema)) {
      const stil = getComputedStyle(wurzel), neu = (stil.getPropertyValue('--geraet-farbe-display') || stil.getPropertyValue('--geraet-farbe')).trim();
      if (neu) GEMERKT.farbe.set(thema, neu);
    }
    messeTasten(breit);
    const form = breit >= QUER_AB ? 'quer' : 'hoch', neu = GEMERKT.farbe.get(thema);
    GEMERKT.form.set(platzName(), form);
    if (wurzel.dataset.form !== form) { wurzel.dataset.form = form; raeumeWaende(); baueKlang(); }
    if (neu && neu !== farbe) {
      farbe = neu;
      zeige();
    }
  }

  // ── Die gewählte Stimme: ihre Modulwand ──────────────────────────────────────────────────────────
  /** Die Regler des ganzen Kits, je mit den Stimmen, die sie angehen. */
  const kit = (artInfo.gruppenregler ?? []).flatMap((g) => {
    const ziel = (g.rollen === 'alle' ? mitSpur : mitSpur.filter((r) => g.rollen.includes(r.rolle))).map((r) => r.rolle);
    const p = tafeln.get(ziel[0])?.find((x) => x.id === g.param);
    return ziel.length && p ? [{ id: `kit:${g.param}`, param: { ...p, name: g.anzeigename }, rollen: ziel }] : [];
  });
  /** `wand`: was zur gezeigten Stimme gehört, ihr Instrument samt Schlagwahl, Zeichen und Taste in seinem Kopf (`baueWand`). */
  let wand = null, gebaut = null, vorab = null, wahlUhr = 0;
  /** Hört einer eben gespielten Stimme schon zu, bevor ihre Wand steht: So ist dieser Schlag von Anfang an im Bild. */
  function hoereVor(r) {
    vorab?.ab?.();
    const schreiber = erstelleSchlagSchreiber(), q = ansicht === 'alle' ? null : abgriffVonSpur(projekt(), r.spur);
    vorab = { schreiber, ab: q ? abonniere(q, (d) => { if (!d.absage) schreiber.nimm(d, performance.now()); }, { bilder: 60 }) : null };
  }
  const waende = rollenSpeicher({ baue: baueWand, weg: (w) => { w.schlagwahl?.weg(); w.instrument.zerstoere(); } });
  /** Eine andere Form: Keine gebaute Wand passt mehr. */
  function raeumeWaende() { waende.leere(); wand = null; }
  /** Zeigt die Wand der gewählten Stimme; gebaut wird sie nur beim ersten Mal. */
  function baueKlang() {
    clearTimeout(wahlUhr);
    gebaut = gewaehlt;
    wand = waende.zeige(gebaut?.spur ? gebaut : null);
    vorab?.ab?.();
    vorab = null;
    if (wand) { zeigeWieKick(); zeigeFormen(); zeigePadnamen(); }
  }
  /** Die Wand einer Stimme mit allem, was in ihrem Kopf steht, auch einer, die gerade keiner sieht. */
  function baueWand(r) {
    const w = { instrument: null, schlagwahl: null, stimmZeichen: null, wieKick: null, formen: null };
    const schreiber = (r === gewaehlt ? vorab?.schreiber : null) ?? erstelleSchlagSchreiber();
    const plan = trommelPlan(r, tafeln.get(r.rolle), artInfo.gruppenregler ?? []);
    const eigene = folgtNote(r) ? { 'spur.note': () => (kickNote.spur === r.spur ? kickNote.note : noteVon(r)) } : null;
    // Unter „Ton“ steht der Ton, der klingt: beim Folgen die Note in der Oktave, die der Regler wählt.
    if (eigene) plan.worte = { 'vcokick.tuneHz': (hz) => hzText(kickGrundton(noteVon(r), hz, wertVon(r)('vcokick.followNote') ?? 0), 1) };
    w.instrument = baueInstrument(oben, ctx, { ...plan, eineReihe: wurzel.dataset.form === 'quer' }, {
      geraetJetzt, spurId: () => r.spur, rolle: r, name: r.anzeigename, melde: (satz) => melde(satz), kit, schreiber, eigene, tipp: () => schlage(r, 100),
      kopfteil: (kopf, g) => { if (g.kennung === 'schlag') baueStimmkopf(kopf, r, w); else if (g.kennung === 'klang' && r.klangart === 'kickrumble') baueWieKick(kopf, r, w); else if (g.kennung === 'ton') baueFormen(kopf, r, w); },
    });
    return w;
  }
  /** Der Kopf des ersten Moduls nennt die Stimme; bei echten Aufnahmen steht dort die Wahl des Schlags. */
  function baueStimmkopf(kopf, r, w) {
    w.stimmZeichen = trommelSymbol(r.rolle, 15, nameVon(r));
    kopf.prepend(w.stimmZeichen);
    if (!schlagParam) return;
    kopf.querySelector('.gi-name')?.remove();
    w.schlagwahl = erstelleSchlagwahl(kopf, { namen: schlagNamen, signal: ac.signal,
      beiWahl(nr) { stelle(r, 'sample.hit', nr); w.schlagwahl.zeige(nr); schlage(r, 110); } });
  }
  // Das Grollen auf den Ton der Kick stellen: eine Taste neben „Ton“, eine Tat.
  const kickRolle = mitSpur.find((r) => r.klangart === 'vcokick') ?? null;
  const kickTon = () => (kickRolle ? kickGrundton(noteVon(kickRolle), wertVon(kickRolle)('vcokick.tuneHz'), wertVon(kickRolle)('vcokick.followNote') ?? 0) : null);
  const tonDanach = (r) => grollenWieKick(kickTon(), wertVon(r)('rumble.tuneHz'), tafeln.get(r.rolle).find((p) => p.id === 'rumble.tuneHz'));
  function baueWieKick(kopf, r, w) {
    const box = teil(kopf, 'gi-wahl', 'span'), knopf = teil(box, 'gf-werkzeug', 'button');
    knopf.type = 'button';
    knopf.dataset.tat = 'wieKick';
    const wort = document.createElement('span');
    wort.className = 'gi-kurz';
    wort.textContent = 'wie Kick';
    knopf.append(trommelSymbol('kick', 13), wort);
    knopf.addEventListener('click', () => { const hz = tonDanach(r); if (hz !== null) stelle(r, 'rumble.tuneHz', hz); }, s);
    w.wieKick = { knopf, r };
    zeigeWieKick(w);
  }
  function zeigeWieKick(w = wand) {
    if (!w?.wieKick) return;
    const { knopf, r } = w.wieKick, hz = tonDanach(r), kick = kickTon();
    if (knopf.disabled !== (hz === null)) knopf.disabled = hz === null;
    W.benenne(knopf, kick === null ? 'Dieses Gerät hat keine Kick' : hz === null ? `Ton wie die Kick: ${hzText(kick, 1)}` : `Ton der Kick übernehmen: ${hzText(hz, 1)}`);
  }

  // Fertige Formen der gezeichneten Tonfahrt, je eine Taste mit ihrer eigenen Linie. Ein Druck legt sie auf die Kick, wie sie ist: Ton,
  // Anfang und Dauer bleiben.
  const formJetzt = (r, form) => {
    const lies = wertVon(r), start = Math.min(48, lies('vcokick.sweepSemitones') + lies('vcokick.snapSemitones')), tafel = tafeln.get(r.rolle);
    return Object.fromEntries(Object.entries(formWerte(form, start)).map(([id, w]) => [id, runde(tafel.find((p) => p.id === id), w)]));
  };
  function baueFormen(kopf, r, w) {
    if (!tafeln.get(r.rolle)?.some((p) => p.id === ZEICHNEN)) return;
    const box = teil(kopf, 'gi-wahl');
    box.setAttribute('role', 'group');
    box.setAttribute('aria-label', 'Form der Tonfahrt');
    kopf.querySelector(`[data-knopf="${r.rolle}/${ZEICHNEN}"]`)?.after(box);
    w.formen = { r, knoepfe: FORMEN.map((form) => {
      const knopf = teil(box, 'gf-werkzeug', 'button');
      knopf.type = 'button';
      knopf.dataset.form = form.kennung;
      knopf.append(formZeichen(form));
      W.benenne(knopf, `${form.name}: ${form.satz}`);
      knopf.addEventListener('click', () => {
        if (knopf.getAttribute('aria-pressed') !== 'true') {
          vorDerForm(wertVon(r), { projekt: projekt(), geraet: geraetJetzt(), spur: r.spur, muster: schreibweg?.musterId?.() ?? null });
          stelleAlle(r, formJetzt(r, form));
        }
        if (laufTakt === null) schlage(r, 110);
      }, s);
      return { form, knopf };
    }) };
    zeigeFormen(w);
  }
  function zeigeFormen(w = wand) {
    if (!w?.formen) return;
    const { r, knoepfe } = w.formen, lies = wertVon(r), an = lies(ZEICHNEN) >= 0.5;
    for (const { form, knopf } of knoepfe) {
      const da = String(an && Object.entries(formJetzt(r, form)).every(([id, x]) => Math.abs(lies(id) - x) < 1e-6));
      if (knopf.getAttribute('aria-pressed') !== da) knopf.setAttribute('aria-pressed', da);
    }
  }

  /** Stellt Regler ohne Zug: sofort zu hören, wenn das bearbeitete Muster klingt, geschrieben als eine Tat darin. */
  function stelleAlle(r, werte) {
    const stimmeNr = stimmeVonSpur(projekt(), r.spur), id = muster().id;
    if (stimmeNr && (schreibweg?.liveErlaubt?.() ?? true)) for (const [param, wert] of Object.entries(werte)) sende({ type: 'seqGeraetParam', id: neueId(), stimme: stimmwahl(stimmeNr), param, wert });
    const rumpf = { tat: 'geraetWerte', geraet: ctx.geraet.id, werte: { [r.rolle]: werte } };
    if (id) rumpf.muster = id;
    const aus = Object.keys(werte).flatMap((param) => bahnenImMuster(projekt(), [r.spur], param, id));
    if (aus.length) rumpf.fahrtenAus = aus;
    schreibweg?.tat?.(rumpf, werteLokal(geraetJetzt(), rumpf));
    wand?.instrument.aktualisiere();
    zeigeWieKick();
    zeigeFormen();
    zeigePadnamen();
  }
  const stelle = (r, param, wert) => stelleAlle(r, { [param]: wert });

  function waehle(r, { fokusFeld = false, gespielt = false } = {}) {
    if (!r?.spur || r === gewaehlt) { if (fokusFeld) feld?.fokus(); return; }
    gewaehlt = r;
    ctx.merke({ rolle: r.rolle });
    zeigeWahl();
    clearTimeout(wahlUhr);
    // Nach einem Schlag der Hand baut sich eine neue Wand erst um, wenn sie ruht; eine, die schon steht, kommt sofort.
    if (!gespielt || waende.hat(r.rolle)) { baueWahl(); if (fokusFeld) feld.fokus(); return; }
    hoereVor(r);
    wahlUhr = setTimeout(baueWahl, RUHE_MS);
  }
  function baueWahl() {
    if (gebaut !== gewaehlt) baueKlang();
    baueFeld();
  }
  function zeigeWahl() {
    for (const [rolle, p] of pads) {
      p.knopf.setAttribute('aria-pressed', String(rolle === gewaehlt?.rolle));
      if (rolle === gewaehlt?.rolle) p.feld.dataset.gewaehlt = 'ja'; else delete p.feld.dataset.gewaehlt;
    }
  }

  // ── Werkzeugzeile ────────────────────────────────────────────────────────────────────────────────
  const leiste = teil(schritte, 'gf-leiste tf-werkzeuge');
  const ansichtWahl = W.umschalter(leiste, {
    beschriftung: 'Ansicht der Schritte', wert: ansicht, beiWahl: (a) => setzeAnsicht(a), eintraege: [
      { wert: 'eins', symbol: 'einspur', beschriftung: 'Ein Instrument' },
      { wert: 'alle', symbol: 'allespuren', beschriftung: 'Alle Instrumente' },
    ] });
  let malwerkzeug = WERKZEUGE.includes(ctx.zustand.werkzeug) ? ctx.zustand.werkzeug : 'stift';
  let wirbelZahl = Math.min(4, Math.max(2, Number(ctx.zustand.wirbel) || 2));
  const malWahl = W.umschalter(leiste, {
    beschriftung: 'Malwerkzeug', wert: malwerkzeug, klasse: 'gf-malwerkzeuge', beiWahl: (w) => waehleWerkzeug(w), eintraege: [
      { wert: 'stift', symbol: 'stift', beschriftung: 'Schlag setzen (senkrecht ziehen: Anschlag)' },
      { wert: 'akzent', symbol: 'akzent', beschriftung: 'Akzent' },
      { wert: 'wirbel', symbol: 'wirbel', beschriftung: 'Wirbel' },
      { wert: 'klappen', symbol: 'klappen', beschriftung: 'Klappen: Schlag mit Nachschlag' },
      { wert: 'radierer', symbol: 'radierer', beschriftung: 'Radierer' },
    ] });
  const wirbelKnopf = malWahl.knoepfe.get('wirbel');
  wirbelKnopf.classList.add('gf-wirbelknopf');
  const wirbelZahlFeld = teil(wirbelKnopf, 'gf-wirbelzahl', 'span');
  wirbelZahlFeld.setAttribute('aria-hidden', 'true');
  function zeigeWirbel() {
    wirbelZahlFeld.textContent = `×${wirbelZahl}`;
    W.benenne(wirbelKnopf, `Wirbel ×${wirbelZahl} (erneuter Klick zählt weiter)`);
  }
  zeigeWirbel();
  function waehleWerkzeug(w) {
    // Ein erneuter Klick auf den gewählten Wirbel zählt weiter: ×2 → ×3 → ×4 → ×2.
    if (w === 'wirbel' && malwerkzeug === 'wirbel') wirbelZahl = W.naechsteWirbelzahl(wirbelZahl);
    malwerkzeug = w;
    malWahl.setze(w);
    zeigeWirbel();
    feldPlatz.dataset.werkzeug = w;
    ctx.merke({ werkzeug: w, wirbel: wirbelZahl });
  }
  const mitKnopf = W.symbolKnopf(leiste, 'aufnahme', 'Mitschneiden: Schläge im Lauf ins Muster schreiben', 'tf-mitschneiden');
  mitKnopf.setAttribute('aria-pressed', 'false');
  mitKnopf.addEventListener('click', () => {
    mitschneiden = !mitschneiden;
    mitKnopf.setAttribute('aria-pressed', String(mitschneiden));
    melde(mitschneiden && laufTakt === null ? 'Mitschneiden wartet auf den Start' : '');
  }, s);
  const blaetterer = W.blaetterer(leiste, { symbolName: 'takt', beschriftung: 'Takt', zurueck: 'Zwei Takte zurück', vor: 'Zwei Takte vor',
    beiRichtung: (r) => blaettere(r), klasse: 'gf-takt tf-takt' });
  const band = erstelleTaktband(leiste, { beiWahl: (t) => geheZu(t) });
  const rechts = teil(leiste, 'gf-leiste-rechts');
  const vorlagenGruppe = teil(rechts, 'gf-vorlagen');
  vorlagenGruppe.setAttribute('role', 'group');
  vorlagenGruppe.setAttribute('aria-label', 'Mustervorlagen');
  const vorlagenKnoepfe = (artInfo.vorlagen ?? []).map((v) => {
    const b = teil(vorlagenGruppe, 'gf-werkzeug gf-vorlage', 'button');
    b.type = 'button';
    b.dataset.vorlage = v.name;
    b.append(W.vorlagenSvg(v));
    W.benenne(b, `Vorlage ${v.name}`);
    b.addEventListener('click', () => {
      if (b.getAttribute('aria-disabled') === 'true') { melde(b.dataset.grund); return; }
      schreibe(N.vorlageAnwenden(v, { rolleZuSpur: rolleZuSpur(geraetJetzt()), musterTakte: muster().takte, notenDerSpuren: notenAlle(), kennung }));
    }, s);
    return { b, v };
  });
  const fuellenGruppe = teil(rechts, 'gf-fuellen gf-symbolgruppe');
  fuellenGruppe.setAttribute('role', 'group');
  fuellenGruppe.setAttribute('aria-label', 'Muster füllen');
  const fuellenKnoepfe = [
    { ziel: 'bisEnde', b: W.symbolKnopf(fuellenGruppe, 'fuellen', 'Bis zum Musterende füllen', 'gf-fuellen-knopf') },
    { ziel: 'jederZweite', b: W.symbolKnopf(fuellenGruppe, 'jederzweite', 'Jedes zweite Mal füllen', 'gf-fuellen-knopf') },
  ];
  for (const { ziel, b } of fuellenKnoepfe) {
    b.dataset.ziel = ziel;
    b.addEventListener('click', () => {
      if (b.getAttribute('aria-disabled') === 'true') { melde(b.dataset.grund); return; }
      const m = muster();
      const r = N.taktFuellen(notenAlle(), { spurIds: ansicht === 'alle' ? spurIds() : [gewaehlt.spur], quellTakt: seitenTakt(takt),
        quellTakte: Math.min(TAKTE_IM_BLICK, m.takte), ziel, musterTakte: m.takte, kennung });
      if (!r.weg.length && !r.setzen.length) { melde('Nichts zu füllen: hinter diesen Takten liegt kein Takt'); return; }
      schreibe(r);
    }, s);
  }
  /** Name eines Füllknopfs: Was er füllt, folgt der Ansicht (ein Instrument oder alle). */
  const fuellenName = (ziel) => {
    const wer = ansicht === 'alle' ? 'Alle Instrumente' : (gewaehlt?.anzeigename ?? '');
    return ziel === 'bisEnde' ? `${wer}: diese Takte bis zum Musterende wiederholen` : `${wer}: diese Takte jedes zweite Mal wiederholen`;
  };
  function zeigeLeiste() {
    const gesperrt = notenAlle().length ? N.SAETZE.nichtLeer : null;
    for (const { b, v } of vorlagenKnoepfe) W.sperre(b, gesperrt, `Vorlage ${v.name}`);
    const grund = muster().takte <= TAKTE_IM_BLICK ? 'Hinter diesen Takten liegt kein weiterer' : null;
    for (const { ziel, b } of fuellenKnoepfe) W.sperre(b, grund, fuellenName(ziel));
  }
  const feldPlatz = teil(schritte, 'tf-feldplatz');
  feldPlatz.dataset.werkzeug = malwerkzeug;

  // Das Schrittmenü (Rechtsklick, Kontextmenütaste): Akzent, Wirbel, Klappen, In der Rolle zeigen, Löschen.
  let menueZiel = null;
  const menueAnker = document.createElement('span');
  menueAnker.hidden = true;
  wurzel.append(menueAnker);
  const schrittMenue = erstelleMenue(wurzel, {
    knopf: menueAnker,
    eintraege: () => {
      if (!menueZiel) return [];
      const { spurId, takt: t, schritt } = menueZiel;
      const zelle = N.trommelZellen(notenAlle(), { spurId, takt: t, konst })[schritt - 1];
      const ohne = zelle.noteId || zelle.frei ? null : 'Auf diesem Schritt liegt kein Schlag';
      const nurRaster = zelle.frei ? N.SAETZE.frei : ohne;
      const wirbel = (n) => ({ text: n === 1 ? 'Wirbel aus' : `Wirbel ×${n}`, gesperrt: nurRaster,
        tat: () => schreibe(N.trommelWirbel(notenAlle(), { spurId, takt: t, schritt, ratchet: n })) });
      return [
        { text: zelle.akzent ? 'Akzent lösen' : 'Akzent', gesperrt: nurRaster,
          tat: () => schreibe(N.trommelAkzent(notenAlle(), { spurId, takt: t, schritt, konst })) },
        wirbel(2), wirbel(3), wirbel(4), wirbel(1),
        { text: zelle.klapp ? 'Klappen aus' : 'Klappen', gesperrt: nurRaster,
          tat: () => schreibe(N.trommelKlappen(notenAlle(), { spurId, takt: t, schritt, kennung, konst })) },
        { text: 'In der Rolle zeigen', tat: () => wurzel.dispatchEvent(new CustomEvent('geraet-rolle-zeigen', {
          bubbles: true, detail: { trackId: spurId, tick: N.schrittTick(t, schritt), musterId: muster().id } })) },
        { text: 'Löschen', gesperrt: ohne, tat: () => schreibe({ weg: zelle.noteIds ?? [zelle.noteId].filter(Boolean), setzen: [] }) },
      ];
    },
  });

  // ── Daten ────────────────────────────────────────────────────────────────────────────────────────
  const muster = () => musterJetzt(ort, projekt());
  const spurIds = () => mitSpur.map((r) => r.spur);
  // Dieselbe Liste, solange sich Quelle und Spuren nicht ändern: Dann gelten auch die je Spur sortierten Noten aus
  // `geraet-noten.js` weiter, statt bei jedem Taktwechsel neu gerechnet zu werden. Nur gelesen.
  let notenMerk = { quelle: null, ids: null, liste: [] };
  const notenAlle = () => {
    const id = muster().id;
    if (!id) return [];
    const quelle = schreibweg?.noten?.(id) ?? [];
    const ids = spurIds().join('|');
    if (notenMerk.quelle === quelle && notenMerk.ids === ids) return notenMerk.liste;
    const eigen = new Set(spurIds());
    notenMerk = { quelle, ids, liste: quelle.filter((n) => eigen.has(n.trackId)) };
    return notenMerk.liste;
  };
  function schreibe(r) {
    if (r?.gesperrt) { melde(r.gesperrt); return false; }
    if (!r || (!r.weg?.length && !r.setzen?.length)) return false;
    const id = muster().id;
    if (!id) { melde('Kein Muster gewählt'); return false; }
    melde(r.hinweis ?? '');
    schreibweg.aendereNoten({ ziel: { muster: id }, weg: r.weg ?? [], setzen: r.setzen ?? [] });
    zeige();
    return true;
  }

  // ── Schrittfeld ──────────────────────────────────────────────────────────────────────────────────
  let feld = null;
  function baueFeld() {
    const hatteFokus = feld?.element.contains(document.activeElement);
    const spalte = feld?.fokusSpalte?.() ?? 0;
    feld?.zerstoere();
    const zeile = (r) => ({ spur: r.spur, name: r.anzeigename, rolle: r.rolle, symbol: () => trommelSymbol(r.rolle, 14) });
    feld = erstelleSchritte(feldPlatz, {
      name: ctx.geraet.name, matrix: ansicht === 'alle', gewaehlt: gewaehlt?.spur,
      zeilen: (ansicht === 'alle' ? mitSpur : [gewaehlt].filter((r) => r?.spur)).map(zeile),
      werkzeug: () => malwerkzeug, beiHandlung: handle, auffrischen: zeige,
    });
    zeige();
    feld.fokusAuf(spalte);
    if (hatteFokus) feld.fokus();
    zeigeLauf();
  }

  let bandMerk = { noten: null, takte: 0, spur: null, schlaege: null };
  /** Die gewählte Stimme über das ganze Muster; nur bei neuen Noten oder einer anderen Stimme gerechnet. */
  function schlaegeImMuster(noten, takte) {
    const spur = gewaehlt?.spur ?? null;
    if (bandMerk.noten !== noten || bandMerk.takte !== takte || bandMerk.spur !== spur) bandMerk = { noten, takte, spur, schlaege: anschlaegeJeSchritt(noten, spur, takte) };
    return bandMerk.schlaege;
  }

  function zeige() {
    if (!feld) return;
    const noten = notenAlle();
    const m = muster();
    if (takt > m.takte) { takt = m.takte; ctx.merke({ takt }); }
    const seite = seitenTakt(takt);
    const imBlick = Math.min(TAKTE_IM_BLICK, Math.max(1, m.takte));
    const takte = Array.from({ length: imBlick }, (_, i) => seite + i);
    const leer = Array(16).fill(null);
    const zeilen = {};
    for (const r of mitSpur) zeilen[r.spur] = takte.flatMap((t) => (t > m.takte ? leer : N.trommelZellen(noten, { spurId: r.spur, takt: t, konst })));
    zeigeReihen(zeilen);
    feld.zeige({ spalten: imBlick * 16, vonTakt: seite, takte: m.takte, zeilen,
      akzent: takte.flatMap((t) => (t > m.takte ? leer : N.akzentZeile(noten, { takt: t, konst }))) });
    const bis = Math.min(m.takte, seite + imBlick - 1);
    blaetterer.zeige(`${seite === bis ? seite : `${seite}–${bis}`}/${m.takte}`, { amAnfang: seite <= 1, amEnde: bis >= m.takte,
      satz: `Takt ${seite} bis ${bis} von ${m.takte}` });
    band.zeige({ schlaege: schlaegeImMuster(noten, m.takte), takte: m.takte, von: seite, imBlick, farbe });
    if (band.element.hidden !== m.takte <= TAKTE_IM_BLICK) band.element.hidden = m.takte <= TAKTE_IM_BLICK;
    zeigeLeiste();
    merkeSchlaege(laufTakt ?? takt, noten);
  }

  /** Unter jedem Namen das Muster der Stimme in den gezeigten Takten; schreibt nur, was sich ändert. */
  function zeigeReihen(zeilen) {
    reihen = zeilen;
    const { b, h } = musterPlatz;
    for (const r of mitSpur) {
      const reihe = pads.get(r.rolle)?.reihe;
      if (!reihe) continue;
      const { an, aus } = tastenMuster(zeilen[r.spur] ?? [], b, h);
      const stand = `${b}|${h}|${an}|${aus}`;
      if (reihe.stand === stand) continue;
      reihe.stand = stand;
      reihe.svg.setAttribute('viewBox', `0 0 ${b} ${h}`);
      reihe.an.setAttribute('d', an);
      reihe.aus.setAttribute('d', aus);
    }
  }
  /** Die Blöcke liegen auf ganzen Gerätepixeln, auch bei 125 %: Ihr Platz ist so breit, wie er Pixel hat. */
  function messeTasten(breit) {
    const d = globalThis.devicePixelRatio || 1, taste = (breit - TASTEN_LUECKE * (rollen.length - 1)) / rollen.length;
    const b = Math.max(16, Math.floor((taste - MUSTER_RAND) * d)), h = Math.round(MUSTER_HOCH * d);
    if (b === musterPlatz.b && h === musterPlatz.h && felle.style.getPropertyValue('--tf-muster-b')) return;
    musterPlatz = { b, h };
    GEMERKT.muster.set(platzName(), musterPlatz);
    felle.style.setProperty('--tf-muster-b', `${b / d}px`);
    felle.style.setProperty('--tf-muster-h', `${h / d}px`);
    if (reihen) zeigeReihen(reihen);
  }

  // ── Der Lauf: welche Stimme schlägt auf welchem Schritt ──────────────────────────────────────────
  let schlagTakt = null;
  let schlaege = new Map();
  function merkeSchlaege(t, noten = notenAlle()) {
    schlaege = new Map(mitSpur.map((r) => [r.rolle, N.trommelZellen(noten, { spurId: r.spur, takt: t, konst })]));
    schlagTakt = t;
  }
  /** Ist diese Note in der laufenden Runde dran? Was ausfällt, schlägt auch im Bild nicht. */
  function dran(note) {
    const o = ort?.aktuell?.();
    return !Number.isInteger(o?.runde) || klingt(note, projekt()?.patterns?.find((m) => m.id === o.musterId)?.groove?.seed ?? 0, o.runde);
  }
  function laufSchlaege() {
    for (const r of mitSpur) {
      const z = schlaege.get(r.rolle)?.[laufSchritt - 1];
      if (!z?.noteId || (z.zufall && !dran(z.zufall))) continue;
      zeigeSchlag(r, z.velocity || 100);
      if (r === gebaut && folgtNote(r)) merkeNote(r, notenAlle().find((n) => n.id === z.noteId)?.pitch);
      for (let q = 1; q < z.ratchet; q += 1) setTimeout(() => zeigeSchlag(r, (z.velocity || 100) * 0.8), schrittMs() * q / z.ratchet);
    }
  }
  function zeigeLauf() {
    const seite = seitenTakt(takt);
    const i = laufTakt === null ? null : (laufTakt - seite) * 16 + laufSchritt - 1;
    feld?.laufpunkt(i !== null && i >= 0 && i < TAKTE_IM_BLICK * 16 ? i : null, dran);
    band.lauf(laufTakt, laufSchritt);
  }

  const ortVon = (spalte) => ({ takt: seitenTakt(takt) + Math.floor(spalte / 16), schritt: spalte % 16 + 1 });

  function handle(h) {
    const noten = notenAlle();
    if (h.art === 'zug') {
      schreibe(N.trommelMalen(noten, { kennung, konst, aenderungen: h.aenderungen.map((a) => {
        const o = ortVon(a.spalte);
        // Ein neuer Schlag auf einem voll betonten Schritt ist betont wie seine Nachbarn.
        const voll = a.velocity === 100 && !a.weg && N.akzentZeile(noten, { takt: o.takt, konst })[o.schritt - 1]?.stand === 'voll'
          && !N.trommelZellen(noten, { spurId: a.spur, takt: o.takt, konst })[o.schritt - 1].noteId;
        return { spurId: a.spur, ...o, weg: a.weg, velocity: voll ? N.AKZENT_WERT : a.velocity };
      }) }));
    } else if (h.art === 'werkzeug') {
      const o = { spurId: h.spur, ...ortVon(h.spalte), konst };
      if (h.werkzeug === 'klappen') { if (schreibe(N.trommelKlappen(noten, { ...o, kennung }))) probe(h.spur, 100); return; }
      const zelle = N.trommelZellen(noten, o)[o.schritt - 1];
      const tat = W.werkzeugHandlung(h.werkzeug, zelle, { wirbel: wirbelZahl }).tat;
      if (tat === 'gesperrt') { melde(N.SAETZE.frei); return; }
      const voll = N.akzentZeile(noten, o)[o.schritt - 1]?.stand === 'voll';
      const ja = schreibe(N.trommelWerkzeug(noten, { ...o, werkzeug: h.werkzeug, ratchet: wirbelZahl, akzentVoll: voll, kennung }));
      if (ja && (tat === 'setzen' || tat === 'akzentSetzen' || tat === 'wirbelSetzen')) probe(h.spur, voll || tat === 'akzentSetzen' ? 127 : 100);
    } else if (h.art === 'akzentZeile') {
      schreibe(N.akzentSchalten(noten, { ...ortVon(h.spalte), konst }));
    } else if (h.art === 'anspielen') {
      probe(h.spur, h.staerke);
    } else if (h.art === 'gesperrt') {
      melde(N.SAETZE.frei);
    } else if (h.art === 'zeile') {
      if (h.spur) { waehle(mitSpur.find((x) => x.spur === h.spur)); return; }
      const i = mitSpur.indexOf(gewaehlt);
      waehle(mitSpur[Math.max(0, Math.min(mitSpur.length - 1, i + h.richtung))], { fokusFeld: true });
    } else if (h.art === 'takt') {
      blaettere(h.richtung);
    } else if (h.art === 'menue') {
      menueZiel = { spurId: h.spur, ...ortVon(h.spalte) };
      schrittMenue.oeffne({ an: h.zelle, x: h.x, y: h.y });
    }
  }
  /** Ein Schlag, den das Schrittfeld gesetzt hat, klingt einmal an (nicht beim Mitschneiden doppelt). */
  function probe(spur, staerke) {
    const r = mitSpur.find((x) => x.spur === spur);
    if (!r) return;
    anspielen(sende, projekt(), spur, konst.trommelTonhoehe ?? 36, staerke);
    zeigeSchlag(r, staerke);
  }

  function setzeAnsicht(a) {
    ansicht = a;
    wurzel.dataset.ansicht = a;
    ansichtWahl.setze(a);
    ctx.merke({ ansicht: a });
    baueFeld();
  }
  function geheZu(t) {
    const neu = seitenTakt(Math.max(1, Math.min(muster().takte, t)));
    if (neu === seitenTakt(takt)) return;
    takt = neu;
    // Wer im Lauf von Hand blättert, will diese Takte sehen.
    if (laufTakt !== null) mitziehen = false;
    ctx.merke({ takt });
    zeige();
    zeigeLauf();
  }
  const blaettere = (richtung) => geheZu(seitenTakt(takt) + richtung * TAKTE_IM_BLICK);

  // ── Zusammensetzen ───────────────────────────────────────────────────────────────────────────────
  zeigeWahl();
  baueKlang();
  baueFeld();
  const groesse = new ResizeObserver(ordne);
  groesse.observe(huelle);

  const abLive = abonniereLive((spur, id) => { if (id === 'sample.hit') zeigePadnamen(); else if (/^(rumble|vcokick)\.(tuneHz|followNote)$/.test(id)) zeigeWieKick(); });

  // Jede Änderung am Schreibweg (eigene, bestätigte, fremde) und jeder Musterwechsel: Zellen und Knöpfe neu lesen.
  // Nur bei Ereignissen, nie je Bild; die Schreiber im Feld und an den Knöpfen schreiben nur, was sich ändert.
  const abSchreibweg = schreibweg?.abonniere?.(() => {
    zeige();
    for (const k of knoepfe) k.aktualisiere();
    if (gebaut && folgtNote(gebaut)) noteVon(gebaut);
    wand?.instrument.aktualisiere();
    zeigeWieKick();
    zeigeFormen();
    zeigePadnamen();
  });
  // Nur ein Musterwechsel zeichnet neu: Der Ort meldet auch jeden Schrittwechsel, den Lauf setzt `laufpunkt` aus
  // der Zeichenschleife.
  let ortMarke = musterMarke(ort?.aktuell?.()), ortTakt = rasterTakt(ort?.aktuell?.());
  const abOrt = ort?.abonniere?.((stand) => {
    const m = musterMarke(stand), t = rasterTakt(stand), geblaettert = t !== null && t !== ortTakt && !stand.laeuft;
    ortTakt = t;
    if (m !== ortMarke) {
      ortMarke = m;
      zeige();
      if (gebaut && folgtNote(gebaut)) { noteVon(gebaut); wand?.instrument.aktualisiere(); }
      zeigeWieKick();
    }
    // Im Stand blättert das Feld mit dem Raster darüber. Umgekehrt nicht: Wer hier blättert, sieht oben weiter seine Takte.
    if (geblaettert) geheZu(t);
  });

  return {
    waehleRolle(rolle) { const r = rollen.find((x) => x.rolle === rolle); if (r && r !== gewaehlt) waehle(r); },
    /** Vorarbeit in der Ruhe: die Wände der Stimmen daneben. */
    nachbarn: () => waende.nachbarn(mitSpur),
    laufpunkt(schritt, laufend) {
      if (schritt === null) {
        laufTakt = null; laufSchritt = null; mitziehen = true; zeigeLauf();
        return;
      }
      const m = muster();
      laufTakt = ((Math.max(1, laufend) - 1) % m.takte) + 1;
      laufSchritt = schritt;
      schrittSeit = performance.now();
      if (mitziehen && seitenTakt(laufTakt) !== seitenTakt(takt)) { takt = laufTakt; zeige(); }
      if (schlagTakt !== laufTakt) merkeSchlaege(laufTakt);
      zeigeLauf();
      laufSchlaege();
    },
    menueOffen: () => schrittMenue.offen(),
    presetWerte: () => geraetWerteAus(projekt(), geraetJetzt(), katalog),
    zerstoere() {
      abSchreibweg?.();
      abOrt?.();
      abLive();
      groesse.disconnect();
      clearTimeout(wahlUhr);
      vorab?.ab?.();
      raeumeWaende();
      for (const k of knoepfe) k.zerstoere();
      schrittMenue.zerstoere();
      feld?.zerstoere();
      band.zerstoere();
      ac.abort();
      wurzel.remove();
    },
  };
}
