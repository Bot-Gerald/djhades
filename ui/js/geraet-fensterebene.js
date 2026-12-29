// Die Ebene der Gerätefenster über dem Studio: öffnen, schließen, nach vorn, klemmen, Lage merken, Laufpunkt.
//
// Eine Ebene, viele Fenster.
import { geraeteArt } from './geraet-katalog.js';
import { erstelleFensterRahmen, musterMarke } from './geraet-fenster.js';
import { erstellePresetleiste } from './presetleiste.js';
import { TAKT_TICKS, SCHRITT_TICKS } from './geraet-noten.js';
import { frontTrommel } from './geraet-front-trommel.js';
import { frontAcid } from './geraet-front-acid.js';
import { frontLethe } from './geraet-front-lethe.js';
import { frontElysion } from './geraet-front-elysion.js';
import { frontPhlegethon } from './geraet-front-phlegethon.js';
import { frontStyx } from './geraet-front-styx.js';
import { frontThrenos } from './geraet-front-threnos.js';
import { frontKlangbank } from './geraet-front-klangbank.js';
import { frontHekate } from './geraet-front-hekate.js';
import { frontKokytos } from './geraet-front-kokytos.js';
import { frontEmpusa } from './geraet-front-empusa.js';
import { frontTantalos } from './geraet-front-tantalos.js';
import {
  adresseVonSpur, fahrtenZeichnen, musterJetzt, rolleZuSpur, setzeAnspielen, setzeTransportLauf, werteAusEreignis, zuegeBeenden,
} from './geraet-regler.js';
import { eigenerKlang, musterSchreibweg } from './geraet-musterklang.js';
import { flaecheSichtbar } from './sicht-melder.js';
import { imLeerlauf } from './leerlauf.js';
import { neueId, stimmwahl } from './protocol.js';
import { symbol } from './symbole.js';
import { zubehoerFuer } from './geraet-zubehoer.js';

export const FRONTEN = Object.freeze({
  trommel: frontTrommel, acid: frontAcid, lethe: frontLethe, thanatos: frontTrommel, elysion: frontElysion, phlegethon: frontPhlegethon,
  styx: frontStyx, threnos: frontThrenos, klangbank: frontKlangbank, hekate: frontHekate, kokytos: frontKokytos,
  tantalos: frontTantalos, empusa: frontEmpusa,
});

/** Abstand eines Fensters zum Rand des Studios in Pixeln. */
const RAND = 8;
/** So viele Rahmen bleiben im Dock gebaut: Platz für jede Geräteart. */
const DOCK_GEBAUT = 16;
/** Der Platz der Gerätrahmen in der Vorarbeit: nach den ersten vier Reitern, vor dem Rest (`VORAB` in `seq-dock.js`). */
const VORAB_REIHE = 3.5;
/** Danach die Rollen neben der, die im Dock steht. */
const NACHBARN_REIHE = 3.6;
/** Versatz, mit dem neue Fenster gestaffelt öffnen. */
const STAFFEL = 28;

/**
 * Klemmt eine Fensterlage in einen Rahmen: Das Fenster bleibt ganz darin; ist es größer, steht es links oben.
 * @param {{x:number,y:number}} lage
 * @param {{breite:number,hoehe:number}} groesse
 */
export function klemmeLage(lage, groesse, rahmen) {
  const maxX = rahmen.rechts - RAND - groesse.breite;
  const maxY = rahmen.unten - RAND - groesse.hoehe;
  const minX = rahmen.links + RAND;
  const minY = rahmen.oben + (Number.isFinite(rahmen.randOben) ? rahmen.randOben : RAND);
  return {
    x: Math.max(minX, Math.min(Number.isFinite(lage.x) ? lage.x : minX, maxX)),
    y: Math.max(minY, Math.min(Number.isFinite(lage.y) ? lage.y : minY, maxY)),
  };
}

/** Liest den Lagespeicher; Unlesbares gilt als leer. */
function liesSpeicher(schluessel) {
  try {
    const roh = globalThis.localStorage?.getItem(schluessel);
    const wert = roh ? JSON.parse(roh) : {};
    return wert && typeof wert === 'object' && !Array.isArray(wert) ? wert : {};
  } catch {
    return {};
  }
}

/** Der Satz einer abgewiesenen Antwort (`{ satz }`, `{ fehler }` oder Text), sonst der HTTP-Status. */
async function satzAus(antwort) {
  let text = '';
  try { text = await antwort.text(); } catch { /* ohne Rumpf */ }
  try {
    const j = JSON.parse(text);
    return j.satz || j.fehler || j.meldung || `HTTP ${antwort.status}`;
  } catch {
    return text.trim() || `HTTP ${antwort.status}`;
  }
}

/**
 * Ein Werkspreset sofort hören: `seqGeraetPresetLive` mit der Stimme jeder Rolle, die eine Spur hat. Die Engine
 * baut den Satz aus dem Katalog; die Tat danach schreibt das Projekt. Ohne Spur: nichts (false).
 */
export function presetLive(sende, projekt, geraet, kennung) {
  const rollen = {};
  let seqDeck = null;
  for (const [rolle, spur] of Object.entries(rolleZuSpur(geraet))) {
    const a = adresseVonSpur(projekt, spur);
    if (!a) continue;
    rollen[rolle] = stimmwahl(a.stimme);
    seqDeck = a.seqDeck;
  }
  if (!Object.keys(rollen).length) return false;
  sende({ type: 'seqGeraetPresetLive', id: neueId(), art: geraet.art, preset: kennung, rollen, seqDeck });
  return true;
}

/**
 * Sichern braucht die Werte des Geräts; die liefert die Front (`presetWerte()`), denn nur sie hält Projekt- und
 * Live-Stand zusammen. Ein Werkspreset klingt vor der Tat schon live.
 */
function presetWegeVorgabe({ schreibweg, sende = () => {}, holen = (...a) => globalThis.fetch(...a) }) {
  const art = (a) => encodeURIComponent(a);
  return {
    async eigenePresets(geraeteArtKennung) {
      const r = await holen(`/beatgeraet-presets?art=${art(geraeteArtKennung)}`, { cache: 'no-store' });
      if (!r.ok) return [];
      const j = await r.json();
      return Array.isArray(j?.eigene) ? j.eigene : [];
    },
    // Live nur, wenn das bearbeitete Muster klingt: Sonst bekäme das klingende Muster das Preset.
    presetTat(geraet, wahl) {
      if (wahl.quelle === 'werk' && (schreibweg?.liveErlaubt?.() ?? true)) presetLive(sende, schreibweg?.projekt?.(), geraet, wahl.kennung);
      schreibweg?.tat?.({ tat: 'geraetPreset', geraet: geraet.id, quelle: wahl.quelle, kennung: wahl.kennung });
    },
    presetZurueck(geraet) {
      const p = geraet.preset;
      if (!p) return;
      if (p.quelle === 'werk' && (schreibweg?.liveErlaubt?.() ?? true)) presetLive(sende, schreibweg?.projekt?.(), geraet, p.kennung);
      schreibweg?.tat?.({ tat: 'geraetPreset', geraet: geraet.id, quelle: p.quelle, kennung: p.kennung });
    },
    async presetSichern(geraet, name, { ersetzen }, front) {
      const werte = front?.presetWerte?.();
      if (!werte) return { ok: false, satz: 'Dieses Fenster kann seine Werte noch nicht sichern' };
      const adresse = `/beatgeraet-preset?art=${art(geraet.art)}&name=${encodeURIComponent(name)}${ersetzen ? '' : '&neu=1'}`;
      const r = await holen(adresse, { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(werte) });
      return r.ok ? { ok: true } : { ok: false, satz: await satzAus(r) };
    },
    async presetLoeschen(geraet, name) {
      await holen(`/beatgeraet-preset?art=${art(geraet.art)}&name=${encodeURIComponent(name)}`, { method: 'DELETE' });
    },
  };
}

/**
 * @param {HTMLElement} studioWurzel
 * @param {{ katalog: object, schreibweg?: object, sende?: Function, ort?: object, klaviatur?: object,
 * speicherSchluessel?: string, fronten?: Record<string, Function>, ortText?: Function, holen?: Function,
 * eigenePresets?: (art: string) => Promise<object[]>, presetTat?: (geraet: object, wahl: object) => void,
 * presetSichern?: Function, presetLoeschen?: Function, presetZurueck?: Function }} optionen Ohne die
 * `preset*`-Rückrufe gelten die Wege aus `presetWegeVorgabe`.
 */
export function erstelleFensterebene(studioWurzel, optionen) {
  const {
    katalog, sende = () => {}, ort = null, klaviatur = null,
    speicherSchluessel = 'hades-geraetefenster', ortText = null, holen,
  } = optionen;
  // Klang je Muster: Sicht und Taten im bearbeiteten Muster, Live-Werte nur im klingenden; ohne Teilbaum
  // durchgereicht. Was klingt, sagt der Ort des Studios (`spielt`, `klingt`).
  const schreibweg = musterSchreibweg(optionen.schreibweg ?? null, (p) => musterJetzt(ort, p).id, () => {
    const o = ort?.aktuell?.();
    return { spielt: !!o?.spielt, musterId: o?.klingt ?? null };
  });
  const fronten = { ...FRONTEN, ...(optionen.fronten ?? {}) };
  const wege = { ...presetWegeVorgabe({ schreibweg, sende, holen }) };
  for (const k of ['eigenePresets', 'presetTat', 'presetSichern', 'presetLoeschen', 'presetZurueck']) {
    if (typeof optionen[k] === 'function') wege[k] = optionen[k];
  }
  const ac = new AbortController();
  const s = { signal: ac.signal };
  const ebene = document.createElement('div');
  ebene.className = 'geraet-ebene';
  studioWurzel.append(ebene);

  /** id → Fensterzustand. */
  const fenster = new Map();
  /** Reihenfolge von hinten nach vorn. */
  let reihe = [];
  let projektName = null;
  let letztesBild = null;
  /** Das Dock des Studios (`dockAn`), sonst null. */
  let dock = null;
  /** Rahmen im Dock, der zuletzt gezeigte hinten. */
  let dockReihe = [];
  const imDock = (f) => f.format === 'dock';
  /** Liegt der Reiter „Gerät“ vorn? */
  let dockSieht = true;
  /** Verborgen: der Rahmen selbst, oder im Dock der Reiter, in dem er liegt. */
  const ruht = (f) => f.rahmen.element.hidden || (!dockSieht && imDock(f));

  const geraeteDesProjekts = () => schreibweg?.projekt?.()?.extensions?.beatgeraete?.liste ?? [];
  const geraetVon = (id) => geraeteDesProjekts().find((g) => g.id === id) ?? null;
  /** Der gemerkte Zustand einer Front oder die Vorgabe. */
  const zustandAus = (alt) => ({ rolle: alt?.rolle ?? null, ansicht: alt?.ansicht ?? null, takt: alt?.takt ?? 1, anspielen: alt?.anspielen !== false });
  /** Dieselbe Quelle für die Front eines Rahmens: Solange er verborgen ist, hört sie nichts. `nachholen`: der letzte Ruf wartet
   *  in `f.offen`, bis der Rahmen wieder zu sehen ist (`zeigeRahmen`). */
  const leise = (f, quelle, nachholen = true) => quelle && { __proto__: quelle, abonniere(fn) {
    const ab = quelle.abonniere?.((...a) => { if (!ruht(f)) fn(...a); else if (nachholen) f.offen.set(fn, a); });
    return () => { f.offen.delete(fn); ab?.(); };
  } };

  /** Die Unterkante der Kopfzeile oder `null`, wenn das Studio keine zeigt: Kein Fenster legt sich darüber. */
  function kopfbandUnten() {
    const r = studioWurzel.querySelector?.('.seq-werkleiste')?.getBoundingClientRect?.();
    return r && r.height > 0 ? r.bottom : null;
  }

  /**
   * Der Rahmen, in dem Fenster stehen: das Studio, geschnitten mit dem Browserfenster. Oben beginnt er an der
   * Unterkante von Kopfband und Reiterzeile: Kein Fenster, auch kein gemerktes, legt sich über Musterleiste,
   * Transport, Reiter oder Laufband. Dort hängt es bündig (`randOben` 0): Mit `--s2` Abstand ragten die Knöpfe der
   * Rack-Kopfzeile, die 5 px unter der Reiterzeile beginnt, oben halb über den Fensterkopf.
   */
  function rahmen() {
    const r = studioWurzel.getBoundingClientRect();
    const kopf = kopfbandUnten();
    return {
      links: Math.max(0, r.left),
      oben: Math.max(0, r.top, kopf ?? 0),
      rechts: Math.min(window.innerWidth, r.right || window.innerWidth),
      unten: Math.min(window.innerHeight, r.bottom || window.innerHeight),
      randOben: kopf !== null ? 0 : RAND,
    };
  }

  /** Die Größe ohne die Höhenbremse: Ein Fenster, dessen Inhalt rollt, misst so hoch, wie es ungebremst wäre. */
  function groesseVon(f) {
    const r = f.rahmen.element.getBoundingClientRect();
    const inhalt = f.rahmen.inhalt;
    const verdeckt = inhalt && !inhalt.hidden ? Math.max(0, (inhalt.scrollHeight || 0) - (inhalt.clientHeight || 0)) : 0;
    return { breite: r.width, hoehe: r.height + verdeckt };
  }

  /** Das Abstandsmaß `--s2` des Studios (8 px), mit dem die Vorgabelage von Kopfband und Klangspalte abrückt. */
  function abstandS2() {
    const wert = parseFloat(globalThis.getComputedStyle?.(studioWurzel)?.getPropertyValue?.('--s2') ?? '');
    return Number.isFinite(wert) && wert >= 0 ? wert : RAND;
  }

  /**
   * Muster („M1“) und voller Ort im Fuß aus dem Ort des Studios: beim Öffnen und bei jeder Meldung des Orts, nicht erst
   * mit dem ersten Laufbild. Der Rahmen schreibt nur, was sich geändert hat.
   */
  function zeigeOrt(f) {
    // Der Klangort im Kopf auch ohne Ort (Prüfgerüst): Er kommt aus dem Projekt.
    f.rahmen.klang?.(schreibweg?.lage?.() ?? null);
    const o = ort?.aktuell?.();
    if (!o) return;
    f.rahmen.muster(musterMarke(o));
    if (ortText) f.rahmen.ort(ortText(o));
  }

  // ── Lagespeicher ───────────────────────────────────────────────────────────────────────────────────
  function merke() {
    if (!projektName) return;
    const alles = liesSpeicher(speicherSchluessel);
    const eintraege = { ...(alles[projektName] || {}) };
    // Geschlossene Fenster behalten ihre Lage (beim nächsten Öffnen stehen sie dort), offen = false.
    for (const [id, e] of Object.entries(eintraege)) if (!fenster.has(id)) eintraege[id] = { ...e, offen: false };
    for (const [id, f] of fenster) {
      if (imDock(f)) {
        // Die Lage des letzten Fensters bleibt: Dorthin geht es beim Herauslösen zurück.
        eintraege[id] = { ...(eintraege[id] ?? {}), offen: false, frei: false, rolle: f.zustand.rolle ?? null,
          ansicht: f.zustand.ansicht ?? null, takt: f.zustand.takt ?? null, anspielen: f.zustand.anspielen !== false };
        continue;
      }
      eintraege[id] = { x: Math.round(f.wunsch.x), y: Math.round(f.wunsch.y), offen: true, frei: dock !== null, zu: f.zu, z: reihe.indexOf(id) + 1,
        rolle: f.zustand.rolle ?? null, ansicht: f.zustand.ansicht ?? null, takt: f.zustand.takt ?? null,
        anspielen: f.zustand.anspielen !== false };
    }
    alles[projektName] = eintraege;
    try {
      globalThis.localStorage?.setItem(speicherSchluessel, JSON.stringify(alles));
    } catch {
      // Voller oder gesperrter Speicher: Die Fenster gehen weiter, nur das Neuladen vergisst die Lage.
    }
  }

  function gemerkt(id) {
    return projektName ? liesSpeicher(speicherSchluessel)[projektName]?.[id] ?? null : null;
  }

  /**
   * Der Schalter „Beim Ziehen im Stand anspielen“ in der Presetleiste eines Trommelgeräts und des Chors: Symbol `anspielen`,
   * gedrückt = an (Vorgabe). Gemerkt im Zustand des Fensters; er geht mit dem Fenster.
   */
  function anspielSchalter(f) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'gf-werkzeug gf-anspielen';
    b.append(symbol('anspielen', 14));
    b.setAttribute('aria-label', 'Beim Ziehen im Stand anspielen');
    const zeige = () => {
      const an = f.zustand.anspielen !== false;
      b.setAttribute('aria-pressed', String(an));
      b.title = an ? `Anspielen beim Ziehen: an — im Stand ${{ threnos: 'singt der Chor, solange man greift', hekate: 'klingt der Satz, solange man greift', kokytos: 'klingt der Schnipsel, dessen Grenze man zieht' }[f.artInfo?.front] ?? 'spielt ein Trommelknopf seine Rolle an'}`
        : 'Anspielen beim Ziehen: aus';
    };
    b.addEventListener('click', () => {
      f.zustand.anspielen = f.zustand.anspielen === false;
      setzeAnspielen(f.id, f.zustand.anspielen);
      zeige();
      merke();
    }, s);
    zeige();
    f.rahmen.presetPlatz.append(b);
  }

  // ── Reihenfolge ────────────────────────────────────────────────────────────────────────────────────
  function nummeriere() {
    reihe.forEach((id, i) => fenster.get(id)?.rahmen.setzeEbene(i + 1));
    ebene.dataset.offen = String(reihe.length);
  }

  function nachVorn(id, { speichern = true } = {}) {
    if (!fenster.has(id)) return false;
    if (reihe[reihe.length - 1] === id) return true;
    reihe = reihe.filter((x) => x !== id).concat(id);
    nummeriere();
    if (speichern) merke();
    return true;
  }

  /**
   * Zeigt das Fenster an `lage`, ins Studio geklemmt.
   */
  function setzeLage(f, lage) {
    if (imDock(f) && !f.gehoben) return;
    const r = rahmen();
    const groesse = groesseVon(f);
    f.lage = klemmeLage(lage, groesse, r);
    f.rahmen.setzeLage(f.lage);
    // Ein Fenster, das höher ist als der Platz unter dem Kopfband, bleibt oben stehen und rollt seinen Inhalt
    // (`.geraet-inhalt` rollt schon), statt über das Kopfband zu wandern oder unten abgeschnitten zu werden.
    const platz = Math.floor(r.unten - RAND - f.lage.y);
    const bremse = r.unten > r.oben && groesse.hoehe > platz + 0.5 ? `${Math.max(160, platz)}px` : '';
    if (f.bremse !== bremse) { f.bremse = bremse; f.rahmen.element.style.maxHeight = bremse; }
  }

  // ── Öffnen und Schließen ───────────────────────────────────────────────────────────────────────────
  function oeffne(geraetId, ausloeser = null, { gemerkterZustand = undefined, speichern = true, insDock = false, vorab = false, rolle = null } = {}) {
    const offen = fenster.get(geraetId);
    if (offen && imDock(offen)) return true;
    if (offen) {
      if (ausloeser) offen.ausloeser = ausloeser;
      if (offen.zu) einklappen(geraetId, false);
      nachVorn(geraetId);
      offen.rahmen.griff.focus({ preventScroll: true });
      return true;
    }
    const geraet = geraetVon(geraetId);
    if (!geraet) return false;
    const artInfo = geraeteArt(katalog, geraet.art);
    const alt = gemerkterZustand === undefined ? gemerkt(geraetId) : gemerkterZustand;
    const f = { id: geraetId, geraet, artInfo, ausloeser, format: insDock ? 'dock' : 'fenster', zu: !insDock && Boolean(alt?.zu), lage: { x: 0, y: 0 }, wunsch: { x: 0, y: 0 },
      // Kommt er zu einer Spur, beginnt die Front gleich mit deren Rolle: Sonst baute sie erst die gemerkte und dann noch einmal.
      zustand: zustandAus(rolle ? { ...alt, rolle } : alt), offen: new Map(),
      front: null, leiste: null,
      // Niemand hat hier eine Spur gewählt: Eine Rolle, mit der die Front beginnt, bleibt unter sich.
      rolleVonAussen: vorab,
      schritt: undefined, ort: undefined };
    f.rahmen = erstelleFensterRahmen({
      geraet,
      artInfo,
      beiSchliessen: () => schliesse(f.id),
      beiEinklappen: (zu) => einklappen(f.id, zu),
      beiFormat: dock ? () => (imDock(f) ? herausloesen(f) : andocken(f)) : null,
      zug: {
        lies: () => {
          if (!imDock(f)) return { ...f.lage };
          const r = f.rahmen.element.getBoundingClientRect();
          return { x: r.left, y: r.top };
        },
        vorschau: (lage, laeuft) => {
          if (imDock(f)) { heben(f, laeuft === false ? null : lage); return; }
          zeigeDockziel(laeuft !== false && ueberDock(lage));
          setzeLage(f, lage); f.wunsch = f.lage;
        },
        ablegen: (lage) => {
          zeigeDockziel(false);
          if (imDock(f)) { heben(f, null); if (!ueberDock(lage)) herausloesen(f, lage); return; }
          if (ueberDock(lage)) { andocken(f); return; }
          setzeLage(f, lage); f.wunsch = f.lage; merke();
        },
      },
    });
    f.rahmen.format(f.format);
    f.gezeigt = { name: geraet.name, preset: JSON.stringify(geraet.preset ?? null) };
    fenster.set(geraetId, f);
    if (vorab) {
      // Verborgen, bevor er im Dokument steht. Hinten in der Reihe ist vorn: Der gezeigte Rahmen bleibt der letzte.
      f.rahmen.element.dataset.vorab = 'true'; f.rahmen.element.hidden = true;
      dockReihe.unshift(geraetId); dock.wirt.append(f.rahmen.element);
    } else if (insDock) { dockReihe.push(geraetId); dock.wirt.append(f.rahmen.element); }
    else { reihe.push(geraetId); ebene.append(f.rahmen.element); }

    f.leiste = erstellePresetleiste(f.rahmen.presetPlatz, {
      art: geraet.art,
      katalog,
      aktiv: geraet.preset ?? null,
      eigene: () => wege.eigenePresets(geraet.art),
      beiWahl: (wahl) => wege.presetTat(f.geraet, wahl),
      beiSichern: (name, o) => wege.presetSichern(f.geraet, name, o, f.front),
      beiLoeschen: (name) => wege.presetLoeschen(f.geraet, name),
      beiZurueck: () => wege.presetZurueck(f.geraet),
    });
    setzeAnspielen(geraetId, f.zustand.anspielen);
    if (['trommel', 'thanatos', 'threnos', 'hekate', 'kokytos'].includes(artInfo?.front)) anspielSchalter(f);

    const baue = artInfo ? fronten[artInfo.front] : null;
    if (baue) {
      f.ctx = {
        geraet, artInfo, katalog, schreibweg: leise(f, schreibweg), sende, klaviatur: leise(f, klaviatur, false), ort: leise(f, ort),
        // Der Chor: der Stand der Klangbänke, der Raum (Send) ins Projekt.
        holen, klangGeaendert: optionen.klangGeaendert,
        zustand: f.zustand,
        merke: (teil) => {
          const vorher = f.zustand.rolle;
          Object.assign(f.zustand, teil); merke();
          // Eine Rolle im Gerät ist eine Spur im Studio: Die Wahl geht in beide Richtungen.
          if (imDock(f) && teil?.rolle && teil.rolle !== vorher && !f.rolleVonAussen) dock?.beiRolle?.(f.geraet, teil.rolle);
        },
      };
      f.front = baue(f.rahmen.inhalt, f.ctx);
      // Die Farbe des Rahmens folgt seiner Front (`geraet.css`). Er sagt selbst, welche er trägt: Ein `:has()` durchsuchte ihn bei jedem
      // Einfügen ganz.
      f.rahmen.element.dataset.front = f.rahmen.inhalt.querySelector?.('.gf')?.className ?? '';
      if (!insDock) zubehoerBauen(f);
    } else {
      const satz = document.createElement('p');
      satz.className = 'geraet-satz';
      satz.textContent = artInfo ? 'Für diese Geräteart fehlt die Front in dieser Fassung.' : 'Diese Fassung kennt diese Geräteart nicht.';
      f.rahmen.inhalt.append(satz);
    }

    f.rahmen.setzeZu(f.zu);
    f.rahmen.schreibstand(schreibweg?.zustand?.() ?? null);
    zeigeOrt(f);
    f.rolleVonAussen = false;
    if (insDock) { if (letztesBild) zeichneFenster(f, letztesBild); return true; }
    nummeriere();
    // Erst messen, wenn der Inhalt steht: geklemmt wird mit der echten Größe. Die Vorgabe: links an der Kante des
    // Arbeitsraums rechts der Klangspalte, um `--s2` abgerückt, oben bündig unter der Reiterzeile; weitere Fenster
    // gestaffelt.
    const r = rahmen();
    const n = reihe.length - 1;
    const s2 = abstandS2();
    const arbeit = studioWurzel.querySelector?.('.seq-arbeitsraum > .seq-editor')?.getBoundingClientRect?.();
    const links = arbeit && arbeit.width > 0 ? arbeit.left + s2 : r.links + 24;
    const oben = kopfbandUnten() !== null ? r.oben : r.oben + 64;
    const vorgabe = { x: links + STAFFEL * n, y: oben + STAFFEL * n };
    // Auch eine gemerkte Lage gilt erst unter dem Kopfband.
    f.wunsch = alt && Number.isFinite(alt.x)
      ? { x: alt.x, y: Number.isFinite(alt.y) ? Math.max(alt.y, r.oben + r.randOben) : alt.y } : vorgabe;
    setzeLage(f, f.wunsch);
    // Nach dem ersten Layout noch einmal: Erst dann stehen Größe des Inhalts und Rahmen des Studios fest.
    requestAnimationFrame(() => { if (fenster.get(f.id) === f) setzeLage(f, f.wunsch); });
    if (letztesBild) zeichneFenster(f, letztesBild);
    if (speichern) merke();
    if (ausloeser !== null) f.rahmen.griff.focus({ preventScroll: true });
    return true;
  }

  /** Das Zubehör hängt am Fuß des Fensters; im Dock gibt es keinen, dort stehen dieselben Griffe in ihrem Reiter. */
  function zubehoerBauen(f) {
    if (f.zubehoer || !f.front) return;
    const { geraet, artInfo } = f;
    f.zubehoer = zubehoerFuer(geraet, artInfo).map((z) => {
      const platz = document.createElement('div');
      platz.className = 'geraet-zubehoer-teil'; platz.dataset.zubehoer = z.id;
      f.rahmen.zubehoer.append(platz);
      try {
        return z.bauen(platz, { geraet, artInfo, katalog, schreibweg, sende, werte: () => f.front?.presetWerte?.() ?? null });
      } catch { platz.remove(); return null; }
    });
  }
  function zubehoerWeg(f) {
    for (const z of f.zubehoer ?? []) z?.weg?.();
    f.zubehoer = null; f.rahmen.zubehoer.replaceChildren();
  }

  /** Nimmt den Rahmen samt Front, Presetleiste und Zubehör aus dem Dokument und aus beiden Reihen. */
  function abreissen(f) {
    zubehoerWeg(f);
    f.front?.zerstoere?.();
    f.leiste?.zerstoere();
    f.rahmen.zerstoere();
    fenster.delete(f.id);
    reihe = reihe.filter((x) => x !== f.id);
    dockReihe = dockReihe.filter((x) => x !== f.id);
  }

  // ── Dock ──
  /** Liegt der Kopf eines Rahmens an dieser Stelle über dem Dock? Gemessen nur in einem Zug. */
  function ueberDock(lage) {
    if (!dock) return false;
    const r = dock.naht.getBoundingClientRect();
    return lage.y + 16 > r.top;
  }
  function zeigeDockziel(ja) {
    if (!dock) return;
    const neu = String(Boolean(ja));
    if (studioWurzel.dataset.dockZiel !== neu) studioWurzel.dataset.dockZiel = neu;
  }
  /** Ein Zug aus dem Dock: Der Rahmen löst sich als Fenster vom Grund (`position: fixed`), bleibt aber im DOM stehen. */
  function heben(f, lage) {
    const el = f.rahmen.element;
    if (!lage) {
      if (!f.gehoben) return;
      f.gehoben = false; f.rahmen.format('dock');
      for (const k of ['position', 'zIndex', 'left', 'top', 'maxHeight']) el.style[k] = '';
      f.bremse = ''; delete studioWurzel.dataset.dockHebt;
      zeigeDockziel(false);
      return;
    }
    if (!f.gehoben) {
      f.gehoben = true; f.rahmen.format('fenster');
      el.style.position = 'fixed'; el.style.zIndex = '40'; studioWurzel.dataset.dockHebt = 'true';
    }
    zeigeDockziel(ueberDock(lage));
    setzeLage(f, lage);
  }
  function herausloesen(f, lage = null) {
    const alt = gemerkt(f.id), r = rahmen();
    dockReihe = dockReihe.filter((x) => x !== f.id);
    zeigeRahmen(f, true);
    f.format = 'fenster'; f.rahmen.format('fenster'); zubehoerBauen(f);
    reihe.push(f.id); ebene.append(f.rahmen.element); nummeriere();
    f.wunsch = lage ?? (Number.isFinite(alt?.x) ? { x: alt.x, y: alt.y } : { x: r.links + 24 + STAFFEL * reihe.length, y: r.oben + 24 });
    setzeLage(f, f.wunsch); f.wunsch = f.lage;
    merke();
    f.rahmen.griff.focus({ preventScroll: true });
    dock?.beiFrei?.(f.id, true);
  }
  function andocken(f) {
    if (!dock) return;
    if (f.zu) einklappen(f.id, false);
    reihe = reihe.filter((x) => x !== f.id);
    const el = f.rahmen.element;
    for (const k of ['left', 'top', 'maxHeight', 'zIndex']) el.style[k] = '';
    f.bremse = ''; f.format = 'dock'; f.rahmen.format('dock'); zubehoerWeg(f);
    dockReihe.push(f.id); dock.wirt.append(el); nummeriere(); merke();
    dock.beiFrei?.(f.id, false);
    dock.zeigen?.(f.geraet, f.zustand.rolle ?? null);
  }
  /** Zeigt oder verbirgt einen Rahmen im Dock. */
  function zeigeRahmen(f, an) {
    const el = f.rahmen.element;
    if (el.hidden === !an) return;
    el.hidden = !an;
    if (!ruht(f)) holeNach(f);
    flaecheSichtbar(el, an);
  }
  function holeNach(f) {
    f.schritt = undefined;
    const offen = [...f.offen];
    f.offen.clear();
    for (const [fn, a] of offen) fn(...a);
    folge(f); zeigeOrt(f);
  }
  /** Je Geräteart des Stücks ein Rahmen, bevor der erste Klick ihn braucht: gebaut, einmal unsichtbar gesetzt, dann verborgen. */
  function* rahmenVorab() {
    const steht = (g) => [...fenster.values()].some((f) => imDock(f) && f.geraet.art === g.art && f.front?.neuesGeraet);
    // Ist ein anderer Reiter offen, setzt der Browser die Rahmen nur, wenn er ihre Seite mitsetzen darf.
    const seite = dock?.wirt.closest?.('.seq-dockflaeche');
    try {
      if (seite) seite.dataset.vorab = 'true';
      for (const { id } of geraeteDesProjekts()) {
        const g = geraetVon(id);
        if (!dock || !g || fenster.has(id) || gemerkt(id)?.frei || steht(g)) continue;
        if (dockReihe.length >= DOCK_GEBAUT) return;
        // Lässt sich eine Front nicht bauen, bleibt kein halber Rahmen stehen: Der Klick versucht es neu und zeigt den Fehler.
        try { oeffne(id, null, { insDock: true, speichern: false, vorab: true }); } catch (fehler) { if (fenster.has(id)) abreissen(fenster.get(id)); throw fehler; }
        yield; yield;
        delete fenster.get(id)?.rahmen.element.dataset.vorab;
      }
    } finally { if (seite) delete seite.dataset.vorab; }
  }
  /** Ein gebauter Rahmen derselben Geräteart bekommt dieses Gerät; `null`, wenn keiner da ist oder seine Front es nicht kann. */
  function widme(geraetId) {
    const geraet = geraetVon(geraetId);
    const war = geraet && dockReihe.findLast((id) => { const x = fenster.get(id); return x.geraet.art === geraet.art && x.front?.neuesGeraet; });
    if (!war) return null;
    const f = fenster.get(war);
    zuegeBeenden({ live: false });
    fenster.delete(war); fenster.set(geraetId, f);
    dockReihe[dockReihe.indexOf(war)] = geraetId;
    f.id = geraetId; f.geraet = f.ctx.geraet = geraet;
    Object.assign(f.zustand, zustandAus(gemerkt(geraetId)));
    setzeAnspielen(geraetId, f.zustand.anspielen);
    f.offen.clear();
    f.schritt = undefined;
    f.rahmen.geraet(geraet);
    f.front.neuesGeraet();
    folge(f); zeigeOrt(f);
    // Steht der Rahmen schon da, malen seine Bilder jetzt, nicht erst im nächsten Bild der Seite.
    if (!ruht(f)) flaecheSichtbar(f.rahmen.element, true);
    return f;
  }
  /**
   * Legt das Gerät ins Dock und zeigt seine Rolle; `null` verbirgt alle. Gibt `'dock'`, `'frei'` (steht als Fenster) oder
   * `null` (kein Gerät) zurück.
   */
  function dockZeige(geraetId, rolle = null) {
    if (!dock) return null;
    if (geraetId && !fenster.has(geraetId) && !widme(geraetId) && !oeffne(geraetId, null, { insDock: true, speichern: false, rolle })) geraetId = null;
    for (const id of dockReihe) zeigeRahmen(fenster.get(id), id === geraetId);
    if (!geraetId) return null;
    const f = fenster.get(geraetId);
    const frei = !imDock(f);
    if (rolle && f.zustand.rolle !== rolle) {
      f.rolleVonAussen = true;
      try { f.front?.waehleRolle?.(rolle); } finally { f.rolleVonAussen = false; }
    }
    if (frei) return 'frei';
    dockReihe = dockReihe.filter((x) => x !== geraetId).concat(geraetId);
    while (dockReihe.length > DOCK_GEBAUT) abreissen(fenster.get(dockReihe[0]));
    if (letztesBild) zeichneFenster(f, letztesBild);
    imLeerlauf('nachbarn', () => (fenster.get(geraetId) === f ? f.front?.nachbarn?.() : null), NACHBARN_REIHE);
    return 'dock';
  }

  function schliesse(geraetId, { fokus = true } = {}) {
    const f = fenster.get(geraetId);
    if (!f) return false;
    // Vor dem Abreißen fragen: Mit dem fokussierten Knopf ginge der Fokus sonst schon an den Körper.
    const hatteFokus = f.rahmen.element.contains(document.activeElement);
    abreissen(f);
    nummeriere();
    merke();
    if (fokus && hatteFokus) {
      const ziel = f.ausloeser?.isConnected ? f.ausloeser : null;
      if (ziel) ziel.focus({ preventScroll: true });
      else {
        const vorn = fenster.get(reihe[reihe.length - 1]);
        vorn?.rahmen.griff.focus({ preventScroll: true });
      }
    }
    return true;
  }

  function einklappen(geraetId, zu) {
    const f = fenster.get(geraetId);
    if (!f) return;
    f.zu = Boolean(zu);
    f.rahmen.setzeZu(f.zu);
    f.schritt = undefined;
    if (!f.zu && letztesBild) zeichneFenster(f, letztesBild);
    setzeLage(f, f.wunsch);
    merke();
  }

  // ── Bild ───────────────────────────────────────────────────────────────────────────────────────────
  function zeichneFenster(f, bild) {
    if (ruht(f)) return;
    const laeuft = Boolean(bild?.laeuft);
    f.rahmen.laeuft(laeuft);
    if (f.zu) return;
    const tick = Number(bild?.tick) || 0;
    const schritt = laeuft ? Math.floor((tick % TAKT_TICKS) / SCHRITT_TICKS) + 1 : null;
    const takt = Math.floor(tick / TAKT_TICKS) + 1;
    if (schritt !== f.schritt || takt !== f.takt) {
      f.schritt = schritt;
      f.takt = takt;
      f.front?.laufpunkt?.(schritt, takt);
      zeigeOrt(f);
    }
  }

  // ── Tastatur und Zeiger an der Ebene ───────────────────────────────────────────────────────────────
  ebene.addEventListener('pointerdown', (e) => {
    const el = e.target.closest?.('[data-geraet-fenster]');
    if (el) nachVorn(el.dataset.geraetFenster);
  }, { signal: ac.signal, capture: true });
  ebene.addEventListener('focusin', (e) => {
    const el = e.target.closest?.('[data-geraet-fenster]');
    if (el) nachVorn(el.dataset.geraetFenster);
  }, s);
  // Escape: ein offenes Menü schließt sein Besitzer (Presetleiste, Knopffeld, Front) und hält das Ereignis an;
  // kommt es hier an, schließt das Fenster und gibt den Fokus an den Auslöser zurück.
  ebene.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    const el = e.target.closest?.('[data-geraet-fenster]');
    if (!el) return;
    const f = fenster.get(el.dataset.geraetFenster);
    if (!f) return;
    if (f.leiste?.menueOffen() || f.front?.menueOffen?.()) return;
    e.preventDefault();
    e.stopPropagation();
    schliesse(f.id);
  }, s);
  window.addEventListener('resize', () => {
    for (const f of fenster.values()) setzeLage(f, f.wunsch);
    if (reihe.length) merke();
  }, s);
  // Jede Änderung am Schreibweg (eigene, bestätigte, fremde): Schreibstand, Name und Presetherkunft aus dem Projekt.
  // Nur bei Ereignissen, nie je Bild; die Schreiber schreiben nur, was sich geändert hat.
  function folge(f) {
    f.rahmen.schreibstand(schreibweg?.zustand?.() ?? null);
    f.rahmen.klang?.(schreibweg?.lage?.() ?? null);
    const g = geraetVon(f.id);
    if (!g) return;
    // Verglichen wird mit dem zuletzt Gezeigten, nicht mit dem Objekt: Ein Projekt, das an Ort und Stelle
    // geändert wird, sähe sonst immer gleich aus.
    const preset = JSON.stringify(g.preset ?? null);
    if (g.name !== f.gezeigt.name) f.rahmen.name(g.name);
    if (preset !== f.gezeigt.preset) f.leiste?.setzeAktiv(g.preset ?? null);
    f.gezeigt = { name: g.name, preset };
    f.geraet = g;
  }
  const zuSehen = () => [...fenster.values()].filter((f) => !ruht(f));
  const abmelden = schreibweg?.abonniere?.(() => { for (const f of zuSehen()) folge(f); });

  // Musterwechsel, Länge, Lauf: Der Ort meldet nur Änderungen (je Schritt höchstens einmal). Ein anderes bearbeitetes
  // Muster: Jeder laufende Zug endet und behält sein Muster, dann lesen Knöpfe, Presetleiste und Kopf das neue.
  let bearbeitet = ort?.aktuell?.()?.musterId ?? null;
  const ortAbmelden = ort?.abonniere?.((o) => {
    const neu = o?.musterId ?? null;
    if (neu !== bearbeitet) {
      const war = bearbeitet;
      bearbeitet = neu;
      if (war !== null) zuegeBeenden();
      schreibweg?.melde?.('muster');
    }
    for (const f of zuSehen()) zeigeOrt(f);
  });

  return {
    element: ebene,
    /** Vorgabe ist das Dock: Nur ein herausgelöstes Gerät kommt als Fenster nach vorn. */
    oeffne(geraetId, ausloeser = null) {
      const f = fenster.get(geraetId);
      if (dock && !(f && !imDock(f)) && !gemerkt(geraetId)?.frei) {
        const geraet = geraetVon(geraetId);
        if (!geraet) return false;
        dock.zeigen?.(geraet, null);
        return true;
      }
      return oeffne(geraetId, ausloeser);
    },
    /** Gibt der Ebene das Dock: `wirt` (Fläche für die Rahmen), `naht` (seine Oberkante), `zeigen(geraet, rolle)`,
     *  `beiRolle(geraet, rolle)`, `beiFrei(id, frei)`. */
    dockAn(d) { dock = d; },
    /** Der Reiter „Gerät“ kommt nach vorn oder geht: So lange ruht auch der gezeigte Rahmen, vorn holt er nach. */
    dockSichtbar(ja) {
      if (ja === dockSieht) return;
      dockSieht = ja;
      if (ja) for (const f of fenster.values()) if (imDock(f) && !ruht(f)) { holeNach(f); if (letztesBild) zeichneFenster(f, letztesBild); }
    },
    dockZeige,
    /** Holt ein herausgelöstes Gerät zurück ins Dock. */
    dockHole(geraetId) { const f = fenster.get(geraetId); if (f && !imDock(f)) andocken(f); },
    schliesse: (geraetId) => schliesse(geraetId),
    nachVorn: (geraetId) => nachVorn(geraetId),
    /** Offene Fenster von hinten nach vorn: `[{ geraetId, x, y, zu, z }]`. */
    offene: () => reihe.map((id, i) => {
      const f = fenster.get(id);
      return { geraetId: id, x: f.lage.x, y: f.lage.y, zu: f.zu, z: i + 1 };
    }),
    /**
     * Aus der Zeichenschleife: `{ laeuft, tick, musterId, spielt, klingt, klingtTick }`. Die sichtbaren Knöpfe (Fenster
     * und Inspektor) zeigen im Lauf den Wert einer Fahrt; ohne Lauf kostet das nichts.
     */
    zeichne(bild) {
      letztesBild = bild;
      // Der Lauf selbst, nicht die Sichtbarkeit des Kopfes: Nur im Stand wird angespielt.
      setzeTransportLauf(Boolean(bild?.spielt ?? bild?.laeuft));
      for (const f of fenster.values()) zeichneFenster(f, bild);
      fahrtenZeichnen(bild);
    },
    /**
     * `seqGeraetWerte`: einmal in die Live-Tafel der Seite, dann an Fronten, die mehr wollen. Das Ereignis nennt den
     * Grundklang: Hat das bearbeitete Muster einen eigenen Klang, gilt es hier nicht.
     */
    werteEmpfangen(ereignis) {
      const roh = optionen.schreibweg?.projekt?.();
      if (!ereignis?.seqDeck && eigenerKlang(roh, schreibweg?.musterId?.())) return;
      werteAusEreignis(ereignis, schreibweg?.projekt?.());
      for (const f of fenster.values()) f.front?.werte?.(ereignis);
    },
    /**
     * Anderes Projekt: alle Fenster zu, dann die gemerkten des neuen Projekts wieder auf, in ihrer Reihenfolge.
     */
    projektGewechselt(name) {
      for (const f of [...fenster.values()]) abreissen(f);
      reihe = []; dockReihe = [];
      projektName = name ?? null;
      const gespeichert = projektName ? liesSpeicher(speicherSchluessel)[projektName] || {} : {};
      const offen = Object.entries(gespeichert).filter(([, e]) => e?.offen && (!dock || e.frei)).sort((a, b) => (a[1].z ?? 0) - (b[1].z ?? 0));
      for (const [id, e] of offen) oeffne(id, null, { gemerkterZustand: e, speichern: false });
      nummeriere();
      imLeerlauf('geraete', rahmenVorab, VORAB_REIHE);
    },
    zerstoere() {
      for (const id of [...fenster.keys()]) schliesse(id, { fokus: false });
      abmelden?.();
      ortAbmelden?.();
      ac.abort();
      ebene.remove();
    },
  };
}
