// Die Front einer Spur ohne Gerät: dieselbe Wand wie an den Geräten, mit Bild über jedem Knopf. Gestellt wird sie aus dem
// Bericht der Engine, geschrieben mit den Befehlen der Spur; einen zweiten Klangzustand gibt es nicht.
import { nimmtDateien } from './datei-einwurf.js';
import { ruesteDrehregler } from './drehregler.js';
import { berichtWert, einfachPlan, einfachTafel, filterVorgabe, notenHalt, reglerBefehl, WAHLEN } from './einfach-plan.js';
import { einfacherSchlag, FILTERARTEN, stellungNachArt } from './einfach-modell.js';
import { aufnahmeModell } from './geraet-bild-einfach.js';
import { sendWort } from './geraet-raum.js';
import { anspielen } from './geraet-regler.js';
import { flaecheSichtbar } from './sicht-melder.js';
import { baueWand } from './geraet-wand.js';
import { umschalter } from './geraet-werkzeuge.js';
import { einfacheKlaenge, istSchlag } from './klang-liste.js';
import { getEnginePalette } from './klangpalette.js';
import { stelleWahl } from './leichte-anzeige.js';
import { istGehalten, liveZug } from './live-zug.js';
import { neueId, seqChoke, seqKlangParam, seqMaskBit, seqSpielweise, seqVoiceFilter } from './protocol.js';
import { erstelleSchlagSchreiber } from './schlag-schreiber.js';
import { seqEditorStatus } from './seq-adresse.js';
import { seqBrowserEintraege } from './seq-klangbrowser.js';
import { spurenVon } from './seq-mixer-modell.js';
import { symbol } from './symbole.js';

/** So lange gilt ein Wert der Hand höchstens, ohne dass der Bericht ihn nennt. */
const HAND_MS = 900;
const MELDUNG_MS = 5000;

const el = (tag, klasse = '', text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });
function knopf(klasse, zeichen, name, groesse = 14) {
  const k = el('button', klasse);
  k.type = 'button';
  k.append(symbol(zeichen, groesse));
  benenne(k, name);
  return k;
}
function benenne(k, name) {
  if (k.getAttribute('aria-label') === name) return;
  k.setAttribute('aria-label', name);
  k.title = name;
}
const schreibe = (e, text) => { if (e.textContent !== text) e.textContent = text; };

/** Tasten mit einem kurzen Wort statt eines Bilds; sonst wie `umschalter`. */
function worttasten(eltern, { beschriftung, eintraege, wert, beiWahl }) {
  const box = el('div', 'gf-umschalter gf-symbolgruppe gi-wahl'), knoepfe = new Map();
  box.setAttribute('role', 'group');
  box.setAttribute('aria-label', beschriftung);
  for (const e of eintraege) {
    const b = el('button', 'gf-werkzeug'), wort = el('span', 'gi-kurz', e.kurz);
    b.type = 'button';
    b.dataset.kurz = 'ja';
    wort.setAttribute('aria-hidden', 'true');
    b.append(wort);
    benenne(b, e.beschriftung);
    b.addEventListener('click', () => beiWahl(e.wert));
    knoepfe.set(e.wert, b);
    box.append(b);
  }
  eltern.append(box);
  const setze = (w) => { for (const [k, b] of knoepfe) { const an = String(k === w); if (b.getAttribute('aria-pressed') !== an) b.setAttribute('aria-pressed', an); } };
  setze(wert);
  return { element: box, setze };
}

/**
 * Hält die Fronten der einfachen Klänge auf einer Fläche.
 * @param {HTMLElement} platz `.dock-geraet-front`
 * @param {object} studio was jeder Dockreiter bekommt (`seq-dock.js`)
 * @param {{ klangwahl: (nr: number) => HTMLSelectElement|null, sampleWahl?: (nr: number, knopf: HTMLElement) => void, einwurf?: () => object|null, beiArt?: () => void }} haken
 *   `klangwahl` ist der Klangwähler der Spur, `sampleWahl` öffnet die Wahl eines Samples; `einwurf` nennt den Weg einer Datei aus
 *   dem Explorer (`spur-einwurf.js`); `beiArt` meldet, dass auf der Spur jetzt etwas anderes liegt
 * @returns {{ zeige: (nr: number) => boolean, verberge: () => void, wach: (ja: boolean) => void, weg: () => void }}
 */
export function ruesteEinfachFront(platz, studio, { klangwahl, sampleWahl = null, einwurf = () => null, beiArt = () => {} }) {
  const fronten = new Map(), zuletzt = new Map();
  let jetzt = null, nr = null, gezeigt = null, wach = false;
  const deck = () => { const a = studio.adresse(); return !a || a === 'global' ? '' : a; };
  const seq = () => seqEditorStatus(studio.status(), deck());
  const artVon = (n) => { const s = seq(); return !s || n >= (s.stimmen ?? 0) ? null : seqMaskBit(s, 'clips', n) ? 'sample' : s.klaenge?.[n] ?? null; };
  const o = { studio, deck, seq, klangwahl, sampleWahl, einwurf, zuletzt };

  const ab = studio.beiStatus(() => {
    if (!wach || nr === null) return;
    if (artVon(nr) !== gezeigt) beiArt(); else jetzt?.folge();
  });
  return {
    /** Zeigt die Front der Spur; `false`, wenn auf ihr kein einfacher Klang liegt. */
    zeige(n) {
      nr = n;
      gezeigt = artVon(n);
      let f = gezeigt === null ? null : fronten.get(gezeigt);
      if (!f && gezeigt !== null && einfachPlan(gezeigt)) {
        f = baueFront(platz, gezeigt, o);
        fronten.set(gezeigt, f);
      }
      if (jetzt && jetzt !== f) jetzt.verberge();
      jetzt = f ?? null;
      jetzt?.zeige(n);
      return Boolean(jetzt);
    },
    verberge() { jetzt?.verberge(); jetzt = null; nr = null; },
    /** Ob der Reiter zu sehen ist: Verborgen folgt die Front dem Bericht nicht. */
    wach(ja) { wach = ja; if (ja) jetzt?.folge(); },
    weg() { ab?.(); for (const f of fronten.values()) f.weg(); fronten.clear(); jetzt = null; },
  };
}

function baueFront(platz, art, { studio, deck, seq, klangwahl, sampleWahl, einwurf, zuletzt }) {
  const plan = einfachPlan(art), lang = { s: 0.4 };
  let nr = 0;
  const haende = new Map(), jeId = new Map(), wahlen = [];
  const tafel = einfachTafel(art, () => wert('kanal.art') ?? 0), param = (id) => tafel.get(id) ?? null;

  // ── Kopf ────────────────────────────────────────────────────────────────────────────────────────────────────
  const rahmen = el('section', 'geraet-fenster');
  rahmen.dataset.format = 'dock';
  rahmen.dataset.einfach = art;
  rahmen.hidden = true;
  rahmen.setAttribute('aria-label', `${plan.name}: Klang der Spur`);
  if (plan.familie) for (const [name, ende] of [['--geraet-farbe', ''], ['--geraet-farbe-display', '-display'], ['--geraet-farbe-bogen', '-bogen']]) rahmen.style.setProperty(name, `var(--${plan.familie}${ende})`);
  const kopf = el('header', 'geraet-kopf'), griffPlatz = el('div', 'geraet-griff'), plakette = el('div', 'geraet-plakette');
  plakette.append(el('h2', 'geraet-name', plan.name));
  griffPlatz.append(plakette);
  const presetplatz = el('div', 'geraet-presetplatz'), leiste = el('div', 'presetleiste');
  const zurueck = knopf('preset-blatt', 'links', 'Voriger Klang'), vor = knopf('preset-blatt', 'rechts', 'Nächster Klang');
  const mitte = el('button', 'preset-liste-knopf'), name = el('output', 'preset-name'), nameWort = el('span'), punkt = el('span', 'preset-geaendert', '•');
  mitte.type = 'button';
  punkt.title = 'Von Hand geändert';
  name.append(nameWort, punkt);
  mitte.append(name);
  leiste.append(zurueck, mitte, vor);
  presetplatz.append(leiste);
  const knoepfe = el('div', 'geraet-kopfknoepfe'), meldung = el('span', 'ef-meldung');
  meldung.setAttribute('role', 'status');
  knoepfe.append(meldung);
  const probe = sampleWahl ? knopf('geraet-knopf-klein', 'welle', art === 'sample' ? 'Anderes Sample oder abnehmen' : 'Sample auf diese Spur laden', 16) : null;
  if (probe) { knoepfe.append(probe); probe.addEventListener('click', () => sampleWahl(nr, probe)); }
  kopf.append(griffPlatz, presetplatz, knoepfe);
  const inhalt = el('div', 'geraet-inhalt'), huelle = el('div', 'gi-huelle'), gf = el('div', 'gf'), eigene = el('div', 'gf-eigene-regler'), wurzel = el('div', 'gi');
  wurzel.dataset.form = 'wand';
  wurzel.dataset.geraet = 'einfach';
  eigene.append(wurzel);
  gf.append(eigene);
  huelle.append(gf);
  inhalt.append(huelle);
  rahmen.append(kopf, inhalt);
  platz.append(rahmen);
  nimmtDateien(rahmen, { wort: () => einwurf()?.wort(nr) ?? null, nimm: () => einwurf().nimm(nr) });

  let meldeUhr = 0;
  function melde(satz) {
    schreibe(meldung, satz);
    clearTimeout(meldeUhr);
    meldeUhr = setTimeout(() => schreibe(meldung, ''), MELDUNG_MS);
  }

  // ── Der Klang ───────────────────────────────────────────────────────────────────────────────────────────────
  const klaenge = () => einfacheKlaenge(seqBrowserEintraege(klangwahl(nr)), getEnginePalette()).filter((e) => e.klang === art);
  let klang = null, klangMarke = '';
  /** Die Regler, die der Klang selbst mitbringt, und ob sie auf den Werten von `soll` stehen. */
  const klangregler = plan.gruppen.filter((g) => g.kennung !== 'filter' && g.kennung !== 'ausgang').flatMap((g) => g.regler);
  const stehtAuf = (soll) => klangregler.every((id) => { const p = param(id); return Math.abs(klemmeAuf(p, wert(id)) - klemmeAuf(p, soll(id))) <= 0.004 * (p.max - p.min); });
  /** Welcher Klang auf der Spur liegt. Nach einer Änderung nennt der Bericht kein Preset mehr: Dann gilt das letzte. */
  function leseKlang() {
    const id = seq()?.presets?.[nr] ?? null, grund = id === null && stehtAuf((k) => param(k).vorgabe), marke = `${nr}|${id}|${grund}`;
    if (marke === klangMarke) return;
    klangMarke = marke;
    const liste = klaenge(), alt = zuletzt.get(nr);
    klang = (id !== null ? liste.find((e) => e.wert === `preset:${id}`) : grund ? null : liste.find((e) => e.id === alt?.id)) ?? liste.find((e) => e.grund) ?? null;
    if (id !== null || grund) zuletzt.set(nr, klang);
    schreibe(nameWort, klang?.name ?? plan.name);
    for (const [k, e] of jeId) e.griff.setzeVorgabe(vorgabe(k));
  }
  function vorgabe(id) {
    if (id === 'kanal.filter') return filterVorgabe(wert('kanal.art'));
    if (id === 'pegelDb') return Math.min(0, klang?.pegelDb ?? 0);
    return klang?.werte?.[id] ?? param(id)?.vorgabe ?? 0;
  }
  function waehle(e) {
    const wahl = klangwahl(nr);
    if (!wahl || wahl.disabled || !e) { melde('Der Klang lässt sich gerade nicht wechseln.'); return; }
    zuletzt.set(nr, e);
    haende.clear();
    stelleWahl(wahl, e.wert);
    wahl.dispatchEvent(new Event('change', { bubbles: true }));
  }
  function blaettere(richtung) {
    const liste = klaenge(), stelle = liste.findIndex((e) => e.id === klang?.id);
    if (liste.length) waehle(liste[(stelle + richtung + liste.length) % liste.length]);
  }
  zurueck.addEventListener('click', () => blaettere(-1));
  vor.addEventListener('click', () => blaettere(1));
  if (art === 'sample') { zurueck.style.visibility = vor.style.visibility = 'hidden'; }
  mitte.addEventListener('click', () => { if (art === 'sample' && sampleWahl) sampleWahl(nr, mitte); else studio.waehleReiter('klaenge'); });
  mitte.title = art === 'sample' ? 'Ein anderes Sample wählen' : 'Alle Klänge zeigen';

  // ── Werte ───────────────────────────────────────────────────────────────────────────────────────────────────
  /** Der Wert aus dem Bericht, sonst die Vorgabe. Die Tonhöhe eines Samples steht im Projekt. */
  function lies(id) {
    if (id === 'halt') return halt();
    if (id === 'lang') return lang.s;
    const w = berichtWert(seq(), nr, id);
    if (id === 'stimmung' && !Number.isFinite(w)) return studio.editor?.kanalTonhoehe?.(nr) ?? 0;
    return w ?? param(id)?.vorgabe ?? 0;
  }
  function wert(id) { const h = haende.get(id); return h ? h.w : lies(id); }
  const merke = (id, w) => haende.set(id, { w, bis: performance.now() + HAND_MS });
  const schicke = (befehl) => {
    if (studio.sende({ ...befehl, seqDeck: deck() || null }) === false) { melde('Nicht gesendet: keine Verbindung zur Engine.'); return false; }
    return true;
  };
  let haltMerk = {};
  /** Wie lange die Noten der Spur im bearbeiteten Muster liegen. */
  function halt() {
    const projekt = studio.schreibweg?.projekt?.() ?? null, muster = studio.ort?.aktuell?.()?.musterId ?? null, bpm = seq()?.bpm ?? 128;
    if (haltMerk.projekt !== projekt || haltMerk.muster !== muster || haltMerk.nr !== nr || haltMerk.bpm !== bpm) {
      const spur = spurenVon(projekt, studio.adresse())[nr]?.id;
      haltMerk = { projekt, muster, nr, bpm, s: notenHalt(art, projekt?.patterns?.find((p) => p.id === muster)?.notes?.filter((n) => n.trackId === spur) ?? [], bpm) };
    }
    return haltMerk.s;
  }

  let abWort = () => {};
  // ── Knöpfe und Tasten ───────────────────────────────────────────────────────────────────────────────────────
  function baueKnopf(eltern, id) {
    const p = param(id);
    if (!p) return null;
    const spalte = el('div', 'gf-knopf'), dreh = el('div', 'dreh'), regler = el('input'), zeiger = el('span', 'zeiger'), wort = el('span', 'gf-knopf-name', p.name);
    spalte.dataset.knopf = `einfach/${id}`;
    spalte.dataset.rang = plan.haupt.includes(id) ? 'haupt' : 'klein';
    regler.type = 'range';
    regler.setAttribute('aria-label', p.name);
    wort.setAttribute('aria-hidden', 'true');
    dreh.append(regler, zeiger);
    spalte.append(dreh, wort);
    eltern.append(spalte);
    if (id === 'raum') abWort = sendWort((w) => { wort.textContent = w; regler.setAttribute('aria-label', w); });
    const zug = liveZug({ sende: studio.sende, beiFehler: melde,
      live: (w) => { const b = reglerBefehl(id, nr, w, wert); return b && { ...b, seqDeck: deck() || null }; },
      ende(w) {
        if (id !== 'stimmung') { studio.klangGeaendert(); return; }
        // Die Tonhöhe eines Samples sichert der Editor, und er sagt, warum er es nicht kann.
        Promise.resolve(studio.editor?.tonhoeheSetzen?.(nr, w)).catch((e) => melde(e.message));
      } });
    const beiZug = (w) => { merke(id, w); zug.wert(w); wand.wache(); };
    const beiEnde = (w) => { merke(id, w); zug.ende(w); wand.wache(); };
    const beiAbbruch = (w) => { merke(id, w); zug.abbrechen(w); wand.wache(); };
    const griff = ruesteDrehregler(regler, { parameter: p, wert: wert(id), vorgabe: vorgabe(id), farbe: 'signal', beiZug, beiEnde, beiAbbruch, beiHinweis: melde });
    jeId.set(id, { element: spalte, param: p, griff, zug, wert: () => wert(id), gehalten: () => zug.laeuft || istGehalten(regler),
      hand: { zug(w) { griff.setze(w, { vonAussen: true }); beiZug(w); }, ende: beiEnde, abbruch(w) { griff.setze(w, { vonAussen: true }); beiAbbruch(w); } } });
    return spalte;
  }
  /** Die Tasten im Kopf eines Moduls. */
  function baueWahl(kopf, gruppe) {
    for (const id of gruppe.wahl) {
      const { name: beschriftung, vorwort, eintraege } = WAHLEN[id], w = { beschriftung, eintraege, wert: null, klasse: 'gi-wahl', beiWahl: (x) => stelleWahlen(id, x) };
      if (vorwort) kopf.append(Object.assign(el('span', 'ef-wort', vorwort), { title: beschriftung }));
      const u = eintraege[0].symbol ? umschalter(kopf, w) : worttasten(kopf, w);
      // Der Bericht rundet (2/3): Gemeint ist die nächste Taste.
      wahlen.push(() => { const x = wert(id); u.setze(typeof x === 'number' ? eintraege.reduce((a, e) => (Math.abs(e.wert - x) < Math.abs(a.wert - x) ? e : a)).wert : x); });
    }
  }
  function stelleWahlen(id, w) {
    if (w === wert(id)) return;
    if (id === 'kanal.art') {
      // Eine andere Art, dieselbe Ecke.
      const stellung = stellungNachArt(wert('kanal.filter'), wert(id), w);
      if (!schicke(seqVoiceFilter(neueId(), nr, stellung, wert('kanal.guete'), FILTERARTEN[w]))) return;
      merke('kanal.filter', stellung);
    } else if (!schicke(id === 'choke' ? seqChoke(neueId(), nr, w) : id === 'spielweise' ? seqSpielweise(neueId(), nr, w) : seqKlangParam(neueId(), nr, id, w))) return;
    merke(id, w);
    studio.klangGeaendert();
    folge();
  }

  // ── Wand ────────────────────────────────────────────────────────────────────────────────────────────────────
  const quelle = () => ({ quelle: 'spur', seqDeck: deck() || 'global', stimme: nr });
  const modell = art === 'sample' ? aufnahmeModell : istSchlag(art) ? (z) => einfacherSchlag(art, (id, sonst) => { const w = z.wert(id); return Number.isFinite(w) ? w : sonst; }) : undefined;
  const schlageAn = () => anspielen(studio.sende, studio.schreibweg?.projekt?.() ?? null, spurenVon(studio.schreibweg?.projekt?.() ?? null, studio.adresse())[nr]?.id, 36, 110);
  const wand = plan.gruppen.length ? baueWand(wurzel, {
    gruppen: plan.gruppen.map((g) => ({ ...g, r: { klang: art, lang, modell } })), wand: plan.wand, modell: 'einfach', knopf: baueKnopf, stufen: baueWahl, jeId, wert, param, preset: vorgabe, quelle,
    darf: () => Boolean(seq()), schreiber: erstelleSchlagSchreiber(), tipp: modell ? schlageAn : undefined,
    transport() {
      const ort = studio.ort?.aktuell?.();
      return { laeuft: Boolean(ort?.spielt ?? ort?.laeuft) && Number.isFinite(ort?.klingtTick), tick: ort?.klingtTick ?? null, bpm: seq()?.bpm ?? 128 };
    } }) : baueLeer();

  /** Eine Spur, auf der noch nichts klingt: zwei Wege zu einem Klang. */
  function baueLeer() {
    const feld = el('div', 'ef-leer'), satz = el('p', '', 'Auf dieser Spur klingt noch nichts');
    const taste = (zeichen, wort, tat) => { const k = el('button', 'knopf ef-taste'); k.type = 'button'; k.append(symbol(zeichen, 16), el('span', '', wort)); k.addEventListener('click', () => tat(k)); return k; };
    feld.append(satz, taste('klang', 'Klang wählen', () => studio.waehleReiter('klaenge')), ...(sampleWahl ? [taste('welle', 'Sample laden', (k) => sampleWahl(nr, k))] : []));
    wurzel.append(feld);
    leiste.hidden = true;
    probe?.remove();
    return { wache() {}, hoere() {}, weg() {} };
  }

  let artStand = null;
  /** Übernimmt, was der Bericht sagt. */
  function folge() {
    const jetzt = performance.now();
    for (const [id, h] of haende) {
      if (jeId.get(id)?.gehalten()) continue;
      const w = lies(id), p = param(id);
      if (jetzt > h.bis || (typeof w === 'number' && typeof h.w === 'number' ? Math.abs(w - h.w) <= (p ? 0.002 * (p.max - p.min) : 0.01) : w === h.w)) haende.delete(id);
    }
    if (art === 'sample') schreibe(nameWort, dateiname(seq()?.clipNamen?.[nr]) || 'Sample'); else leseKlang();
    for (const [id, k] of jeId) if (!haende.has(id)) k.griff.setze(lies(id), { vonAussen: true });
    for (const zeigeWahl of wahlen) zeigeWahl();
    // Mit der Art wechselt, was dieselbe Stellung bedeutet und wo sie ruht.
    if (jeId.has('kanal.filter') && wert('kanal.art') !== artStand) {
      artStand = wert('kanal.art');
      const { griff } = jeId.get('kanal.filter');
      griff.setze(wert('kanal.filter'), { vonAussen: true });
      griff.setzeVorgabe(vorgabe('kanal.filter'));
      griff.frische();
    }
    punkt.hidden = art === 'sample' || stehtAuf(vorgabe);
    wand.wache();
  }

  return {
    zeige(n) {
      const andere = n !== nr;
      if (andere) {
        // Was noch in der Hand liegt, gehört der Spur davor.
        for (const k of jeId.values()) k.griff.beendeHandlung();
        haende.clear();
        nr = n;
        lang.s = 0.4;
      }
      folge();
      wand.hoere();
      if (!rahmen.hidden) return;
      rahmen.hidden = false;
      flaecheSichtbar(rahmen, true);
    },
    verberge() {
      for (const k of jeId.values()) k.griff.beendeHandlung();
      rahmen.hidden = true;
      flaecheSichtbar(rahmen, false);
    },
    folge,
    weg() {
      clearTimeout(meldeUhr);
      abWort();
      wand.weg();
      for (const k of jeId.values()) { k.zug.zerstoere(); k.griff.zerstoere(); }
      rahmen.remove();
    },
  };
}
const klemmeAuf = (p, w) => Math.min(p.max, Math.max(p.min, w));
/** Der Name einer Datei ohne Ordner und Endung. */
const dateiname = (pfad) => String(pfad ?? '').split(/[\\/]/).pop().replace(/\.[a-z0-9]{2,4}$/i, '');
