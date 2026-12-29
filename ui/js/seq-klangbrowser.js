// Der Reiter „Klänge“ des Studio-Docks: alles, was eine Spur spielen kann, an einem Ort.
//
// Links die Spur, an der man arbeitet, und acht Familien.
import { werkPreset } from './geraet-katalog.js';
import { musterSchreibweg } from './geraet-musterklang.js';
import { getEnginePalette } from './klangpalette.js';
import { KLANGFAMILIEN, anderesGeraet, aufDieseSpur, dunkelZuerst, einfacheKlaenge, familie, geraeteKlaenge, guete, klanggruppen, klangphrase, neuerSpurname, notenbild, passendeSpur, platzFuer, widerspruch, zeigt } from './klang-liste.js';
import { klangName } from './klang-name.js';
import { phraseAuf } from './klangprobe.js';
import { ruesteVorhoeren } from './klang-vorhoeren.js';
import { stelleWahl, strecker } from './leichte-anzeige.js';
import { anspielen } from './geraet-regler.js';
import { SEQ_VORGABE_STIMMEN } from './protocol.js';
import { seqEditorStatus } from './seq-adresse.js';
import { GERAETE_VORLAGEN, geraetBild, geraetFarbeVon, geraeteListe, notenFarbe } from './seq-geraete-rack.js';
import { bpmVon } from './muster-tempo.js';
import { spurenVon } from './seq-mixer-modell.js';
import { symbol } from './symbole.js';
import { tonartVon } from './tonart.js';

const SCHLUESSEL = 'hades-klaenge-hoeren', ORDNUNG = 'hades-klaenge-dunkel-zuerst', PHRASE = 'hades-klaenge-mit-phrase';
/** So viel Zeit je Bild gehört dem Zeichnen der Kacheln. */
const MAL_MS = 6;
/** Zeigt „Diese Spur“ nur wenige Klänge, bekommen sie die Fläche: bis zu so vielen steht die Liste in dieser Stufe (`seq-klaenge.css`). */
const STUFEN = [[6, 'gross'], [15, 'mittel'], [24, 'hoch']];
/** Ab dieser Breite hat eine Kachel Platz für das ausführliche Bild. */
const AUSFUEHRLICH_PX = 160;
/** So lange muss das Projekt gesperrt sein, bis die Tasten es zeigen: Jedes Sichern sperrt für einen Augenblick. */
const SPERRE_MS = 600;
/** So lange wartet „Zurück“ höchstens, bis das Sichern davor fertig ist. */
const ZURUECK_WARTET_MS = 3000;
/** Eine neue Spur ist gewählt, bevor die Engine es meldet; ein Bericht dazwischen nennt noch einmal die alte. */
const SPRUNG_MS = 600;

/** Die wählbaren Einträge des Klangwählers einer Spur, in seiner Reihenfolge. */
export function seqBrowserEintraege(select) {
  return [...(select?.options ?? [])].filter((o) => !o.disabled && !['eigen', 'stumm', 'sample'].includes(o.value))
    .map((o) => ({ wert: o.value, name: o.textContent.trim(), gruppe: o.parentElement?.label || 'Instrumente' }));
}

/** K im Studio: die Schreibmarke ins Suchfeld, sobald der Reiter zu sehen ist. Was drinsteht, ist markiert; wer tippt, ersetzt es. */
export function klangSuche(wurzel) {
  let bilder = 0;
  const hin = () => {
    const feld = wurzel.querySelector('.kl-suchfeld');
    if (feld?.getBoundingClientRect().width > 0) { feld.focus({ preventScroll: true }); feld.select(); } else if (bilder++ < 60) requestAnimationFrame(hin);
  };
  hin();
}

const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });
function taste(klasse, zeichen, wort = '') {
  const k = el('button', klasse);
  k.type = 'button';
  k.append(symbol(zeichen, 16));
  if (wort) k.append(el('span', '', wort));
  return k;
}
/** Eine Taste, die in der zweiten Zeile sagt, was sie trifft oder warum sie nicht geht. */
function tat(zeichen, wort) {
  const k = taste('kl-tat', zeichen), kasten = el('span', 'kl-tatwort'), titel = el('span', 'kl-tatname', wort), satz = el('span', 'kl-tatsatz');
  kasten.append(titel, satz);
  k.append(kasten);
  return { k, titel, satz };
}
const schreibe = (e, text) => { if (e.textContent !== text) e.textContent = text; };
const setze = (e, name, wert) => { if (e.getAttribute(name) !== wert) e.setAttribute(name, wert); };
const zwei = (nr) => String(nr + 1).padStart(2, '0');
/** Länger wartet die Zeile „kommt“ nicht auf eine neue Spur. */
const KOMMT_MS = 3000;

/**
 * Der Reiter für `seq-dock-register.js`.
 * @param {{ klangwahl: (nr: number) => HTMLSelectElement|null, darf: (still?: boolean) => boolean, neueSpur: (wert: string) => boolean,
 *   geraetAnlegen: (e: object) => Promise<unknown>, insRaster?: () => void, spurMitPhrase?: (e: object, lokal: Function) => Promise<unknown>,
 *   geraeteSatz?: () => string, stimmenzahl?: HTMLElement|null, hoechstens: number }} haken `klangwahl` ist der Klangwähler der Spur,
 *   `darf(true)` fragt nur und meldet nichts, `neueSpur` legt eine Spur mit einem einfachen Klang an, `geraetAnlegen` eine mit Gerät und
 *   Preset, `spurMitPhrase` schreibt eine fertige Fassung mit Spur und Noten; `insRaster` gibt den Tasten danach ihren Platz im Raster;
 *   `geraeteSatz` sagt, warum der Katalog der Geräte fehlt; `stimmenzahl` ist die Zeile mit der Zahl der Spuren
 */
export function klaengeReiter(haken) {
  return { id: 'klaenge', name: 'Klänge', symbol: 'klang', reihe: 15, bauen: (ziel, studio) => baueKlaenge(ziel, studio, haken) };
}

function baueKlaenge(flaeche, studio, { klangwahl, darf, neueSpur, geraetAnlegen, insRaster = () => {}, spurMitPhrase = null, geraeteSatz = () => '', stimmenzahl = null, hoechstens }) {
  // ── Links ──
  const seite = el('section', 'kl-seite'), suchfeld = el('label', 'kl-suche'), suche = el('input', 'kl-suchfeld');
  Object.assign(suche, { type: 'search', placeholder: 'Suchen', autocomplete: 'off', spellcheck: false });
  suche.setAttribute('aria-label', 'Klänge suchen');
  // Die Tastenkappe steht nur im leeren Feld ohne Schreibmarke: Sie sagt, wie man hinkommt.
  suche.title = 'Klänge suchen (K)\nEnter hört an, Umschalt + Enter legt eine neue Spur an';
  const kappe = el('kbd', 'kl-kappe', 'K');
  kappe.setAttribute('aria-hidden', 'true');
  suchfeld.append(symbol('suche', 16), suche, kappe);
  const suchzeile = el('div', 'kl-suchzeile'), ordnung = taste('kl-ordnung', 'dunkelhell');
  ordnung.title = 'Dunkle Klänge zuerst, dann immer heller';
  ordnung.setAttribute('aria-label', 'Nach Helligkeit ordnen');
  suchzeile.append(suchfeld, ordnung);
  const sichten = el('div', 'kl-sichten'), sichtKnoepfe = new Map();
  sichten.setAttribute('role', 'group');
  sichten.setAttribute('aria-label', 'Klangfamilie');
  for (const f of [{ id: 'spur', name: 'Diese Spur', symbol: 'klang', farbe: null }, ...KLANGFAMILIEN]) {
    const k = taste(`kl-sicht kl-sicht-${f.id}`, f.symbol), wort = el('span', 'kl-wort', f.name), zahl = el('span', 'kl-zahl');
    if (f.farbe) k.style.setProperty('--kl-farbe-platte', `var(--${notenFarbe(f.farbe)})`);
    k.append(wort, zahl);
    k.addEventListener('click', () => stelleSicht(f.id));
    sichten.append(k);
    sichtKnoepfe.set(f.id, { k, zahl });
  }
  const spurKnopf = sichtKnoepfe.get('spur').k, spurName = el('span', 'kl-spurname');
  spurKnopf.querySelector('.kl-wort').append(spurName);
  seite.append(suchzeile, sichten);

  // ── Mitte ──
  const mitte = el('section', 'kl-mitte'), liste = el('div', 'kl-liste'), leer = el('p', 'kl-leer');
  liste.setAttribute('role', 'listbox');
  liste.setAttribute('aria-label', 'Klänge');
  leer.hidden = true;
  mitte.append(liste, leer);

  // ── Rechts ──
  const rechts = el('section', 'kl-wahl'), schirm = el('div', 'kl-schirm'), grossBild = el('canvas', 'kl-bild'), grossLauf = el('i', 'kl-lauf');
  schirm.append(grossBild, grossLauf);
  const titel = el('div', 'kl-titel'), name = el('strong', 'kl-name'), herkunft = el('span', 'kl-herkunft');
  titel.append(name, herkunft);
  const hoerzeile = el('div', 'kl-hoerzeile'), hoeren = taste('kl-taste kl-hoeren', 'spiel', 'Anhören'), vonSelbst = taste('kl-taste kl-vonselbst', 'kopfhoerer', 'beim Wählen');
  vonSelbst.title = 'Beim Wählen gleich anhören';
  vonSelbst.setAttribute('aria-label', vonSelbst.title);
  hoerzeile.append(hoeren, vonSelbst);
  const auf = tat('ablage', 'Auf diese Spur'), neu = tat('plus', 'Neue Spur');
  // Der Schalter am Griff „Neue Spur“: Die gehörte Phrase kommt gleich mit ins Muster.
  const neuzeile = el('div', 'kl-neuzeile'), phraseKnopf = taste('kl-taste kl-phrase', 'noten', 'Phrase');
  phraseKnopf.setAttribute('aria-label', 'Neue Spur mit der gehörten Phrase');
  // Eine neue Spur ist leer. Solange sie es ist, steht hier an der Stelle des Schalters, was als Nächstes auf sie gehört.
  const weiter = taste('kl-taste kl-weiter', 'noten', 'Phrase');
  weiter.hidden = true;
  neuzeile.append(neu.k, phraseKnopf, weiter);
  // Liegt der Klang auf einer Spur, steht an der Stelle der Taste, wo und statt welchem, und daneben der Weg zurück.
  const liegt = el('div', 'kl-liegt'), liegtWort = el('span', 'kl-tatname'), liegtSatz = el('span', 'kl-tatsatz'), liegtKasten = el('span', 'kl-tatwort');
  const zurueck = taste('kl-taste kl-zurueck', 'zurueck', 'Zurück');
  liegtKasten.setAttribute('role', 'status');
  liegtKasten.append(liegtWort, liegtSatz);
  let liegtBild = symbol('haken', 16), liegtZeichen = 'haken';
  liegt.append(liegtBild, liegtKasten, zurueck);
  // Passt er nicht zu dem, was die Spur spielt, steht da, warum, und erst danach der Griff, der es trotzdem tut.
  const wider = el('div', 'kl-wider'), widerSatz = el('span', 'kl-widersatz'), trotzdem = taste('kl-taste kl-trotzdem', 'ablage', 'Trotzdem auf diese Spur');
  wider.append(widerSatz, trotzdem);
  const satz = el('p', 'kl-satz');
  satz.setAttribute('role', 'status');
  rechts.append(schirm, titel, hoerzeile, liegt, auf.k, neuzeile, wider, satz);
  if (stimmenzahl) rechts.append(stimmenzahl);
  const spurWeg = stimmenzahl?.querySelector('#seq-stimme-weg') ?? null;

  const wurzel = el('div', 'kl');
  wurzel.append(seite, mitte, rechts);
  flaeche.append(wurzel);

  // ── Stand ──
  let nr = studio.stimme(), offen = false, sicht = 'spur', vorSuche = 'spur';
  /** Das Projekt, dessen erste Ansicht schon gewählt ist (`beginne`). */
  let begonnen = null;
  let vorabSpur = null;
  let katalog = null, optionen = -1, eigene = {}, eintraege = [], gruppen = [], kacheln = new Map();
  let gewaehlt = null, aktivId = null, spurMarke = '', tatMarke = '', tatBestand = null, meldung = null, beschaeftigt = false, zuSeit = 0;
  let maleKlang = null, probe = null, hoertProbe = null, hoert = true, mitPhrase = true, hoerWort = 'hoeren', probtKachel = null, probenMuster = null;
  /** Wohin der gewählte Klang gehört (`zielVon`). */
  let ziel = { nr: -1, name: '', liegt: false, hier: { geht: false, grund: '' }, wider: '', sample: false };
  /** „Zurück“ nimmt genau das zurück. */
  let ergebnis = null, entsteht = null;
  /** Die neue Spur ist bestellt, aber die Engine kennt sie noch nicht. */
  const kommt = () => !!entsteht && performance.now() - entsteht.seit < KOMMT_MS;
  /** Eben zurückgestellt: `{ nr, probe, liegt }`. */
  let eben = null;
  /** Alle Kacheln in einem Block, dunkel zuerst (`helle`); sonst steht jede bei ihrem Gerät. */
  let dunkelVorn = false, helle = null;
  /** Beim Suchen stehen die Gruppen nach ihrem besten Treffer (`ordneTreffer`), sonst null. */
  let treffer = null, gesucht = '';
  const bloecke = () => (dunkelVorn ? [helle] : treffer ?? gruppen);
  try {
    hoert = globalThis.localStorage?.getItem(SCHLUESSEL) !== 'aus';
    dunkelVorn = globalThis.localStorage?.getItem(ORDNUNG) === 'an';
    mitPhrase = globalThis.localStorage?.getItem(PHRASE) !== 'aus';
  } catch { /* Vorgabe: hören an, nach Gerät geordnet, neue Spuren mit ihrer Phrase */ }
  const aktivZeichen = el('span', 'kl-aktiv'), kachelLauf = el('i', 'kl-lauf'), laeufe = [strecker(kachelLauf), strecker(grossLauf)];
  aktivZeichen.append(symbol('haken', 16));

  // Dieselbe Sicht wie das Gerätefenster: das bearbeitete Muster mit seinem eigenen Klang.
  const ort = () => studio.ort?.aktuell?.() ?? null;
  const weg = musterSchreibweg(studio.schreibweg, () => ort()?.musterId ?? null, () => ({ spielt: !!ort()?.spielt, musterId: ort()?.klingt ?? null }));
  const artInfo = (art) => katalog?.geraetearten?.find((a) => a.art === art) ?? null;
  const geraetJetzt = (n = nr) => {
    const g = studio.geraetDerSpur(n);
    return g ? geraeteListe(weg.projekt()).find((x) => x.id === g.t.geraet.id) ?? g.t.geraet : null;
  };
  const deck = () => (studio.adresse() === 'global' ? '' : studio.adresse());
  /** Der Klang auf Probe im laufenden Beat. `presetLive` kommt mit den Gerätefenstern nach. */
  let presetLive = null;
  const beat = ruesteVorhoeren({ sende: studio.sende, presetLive: (...a) => presetLive?.(...a) ?? false, projekt: () => weg.projekt(), katalog: () => katalog, adresse: studio.adresse,
    sequenzer: () => seqEditorStatus(studio.status(), deck()), musterKlang: () => weg.musterKlangAktiv(), schuetze: (n) => studio.klangAufProbe?.(n) });
  const wahlWort = (n) => `einfach:${klangwahl(n)?.value ?? ''}`;
  /** Die Kennung des Klangs, der auf einer Spur liegt; null, wenn keiner der Liste es ist. Ein Klang auf Probe liegt dort nicht. */
  function klangDerSpur(n = nr) {
    const geraet = geraetJetzt(n);
    if (!geraet) return (beat.nr() === n && beat.liegt()) || (eben?.nr === n && eben.probe === wahlWort(n) ? eben.liegt : wahlWort(n));
    const p = geraet.preset;
    if (!p) return null;
    return `${p.quelle}:${geraet.art}:${p.quelle === 'werk' ? werkPreset(artInfo(geraet.art), p.kennung)?.kennung ?? p.kennung : p.kennung}`;
  }
  /** Womit die Ansicht „Diese Spur“ beginnt: ihr Klang, bei verstellten Reglern die Klangart, von der er kommt. */
  const anfangDerSpur = () => kacheln.get(klangDerSpur())?.e ?? kacheln.get(`einfach:${klangwahl(nr)?.dataset?.klang ?? ''}`)?.e ?? null;
  /** Wie der Klang einer Spur heißt; bei verstellten Reglern die Klangart, von der er kommt. */
  function klangWort(n) {
    const e = kacheln.get(klangDerSpur(n))?.e;
    if (e) return e.name;
    return geraetJetzt(n) ? 'eigene Einstellung' : klangName(spurenVon(weg.projekt(), studio.adresse())[n]?.content?.instrument);
  }
  /** Wo eine Spur steht und wie sie heißt; ein Gerät spielt auf mehreren. */
  const spurWort = (n) => studio.geraetDerSpur(n)?.name ?? `${zwei(n)} · ${studio.name(n)}`;
  const bearbeitung = () => weg.projekt()?.editRevision ?? 0;
  /** Ob das Ergebnis noch der letzte Schritt im Stück ist: Danach nähme „Zurück“ etwas anderes. */
  const gilt = () => !!ergebnis && bearbeitung() <= ergebnis.stand + ergebnis.schritte;
  /** Die Vorschau übernimmt den Ausgang: nur, wenn sonst nichts spielt. */
  function laeuftEtwas() {
    const s = studio.status();
    return !!ort()?.spielt || !!s?.sequenzer?.laeuft || !!s?.schnitt?.laeuft || Object.values(s?.decks ?? {}).some((d) => d?.laeuft);
  }
  const istZu = () => zuSeit > 0 && performance.now() - zuSeit > SPERRE_MS;

  // ── Bilder: nur was zu sehen ist, in kleinen Stücken ──
  const schlange = new Set(), nachTeil = new WeakMap();
  let malt = false, breite = 0;
  const sieht = new IntersectionObserver((stand) => {
    for (const x of stand) {
      const k = nachTeil.get(x.target), { width: b, height: h } = x.boundingClientRect;
      if (!x.isIntersecting || !b) { schlange.delete(k); continue; }
      if (k.gemalt) continue;
      Object.assign(k, { b, h });
      schlange.add(k);
    }
    male();
  }, { root: mitte, rootMargin: '90px 0px' });
  function male() {
    if (malt || !schlange.size || !maleKlang) return;
    malt = true;
    requestAnimationFrame(() => {
      malt = false;
      const ende = performance.now() + MAL_MS;
      for (const k of schlange) {
        schlange.delete(k);
        k.gemalt = true;
        // Fertig gemalt gibt es nichts mehr zu melden.
        sieht.unobserve(k.bild);
        // Ein Gerät ohne eigenen Zeichner zeigt sein Zeichen, nie eine leere Fläche.
        if (!zeichne(k.bild, k.b, k.h, k.e, k.gruppe.farbe(), { gross: k.b >= AUSFUEHRLICH_PX, worte: false }) && !k.ersatz) k.glas.append(k.ersatz = ersatz(k));
        if (performance.now() > ende) break;
      }
      male();
    });
  }
  function ersatz(k) {
    const zeichen = el('span', 'kl-ersatz');
    zeichen.append(symbol(k.gruppe.bild, 16));
    return zeichen;
  }
  let grossErsatz = null;
  function zeichne(bild, b, h, e, farbe, art) {
    const d = globalThis.devicePixelRatio || 1;
    bild.width = Math.round(b * d);
    bild.height = Math.round(h * d);
    const g = bild.getContext('2d');
    g.scale(d, d);
    return maleKlang(g, b, h, e, katalog, { farbe, ...art });
  }
  function neuMalen() {
    sieht.disconnect();
    schlange.clear();
    for (const k of kacheln.values()) { k.gemalt = false; sieht.observe(k.bild); }
    zeichneGross();
  }
  const misst = new ResizeObserver(([x]) => {
    const b = Math.round(x.contentRect.width);
    if (b && b !== breite) { breite = b; neuMalen(); }
  });
  misst.observe(liste);
  // Das große Bild hat die Höhe, die ihm der Reiter lässt.
  const misstGross = new ResizeObserver(() => zeichneGross());
  misstGross.observe(schirm);

  // ── Liste ──
  /** Der eine Block für alle Kacheln, von dunkel bis hell. Er leiht sie sich von den Gruppen. */
  function baueHelle() {
    const block = el('div', 'kl-gruppe'), kopf = el('div', 'kl-gruppenkopf'), feld = el('div', 'kl-kacheln'), zeichen = el('span', 'kl-gruppenbild');
    block.setAttribute('role', 'group');
    block.setAttribute('aria-label', 'Von dunkel bis hell');
    block.style.setProperty('--kl-farbe-platte', 'var(--druck)');
    zeichen.append(symbol('dunkelhell', 16));
    kopf.append(zeichen, el('span', 'kl-gruppenname', 'Dunkel'), el('span', 'kl-gruppenzweites', 'bis hell'));
    block.append(kopf, feld);
    return { g: null, block, feld, kacheln: [...kacheln.values()].sort((a, b) => dunkelZuerst(a.e, b.e)) };
  }
  /** Stellt die Kacheln an ihren Platz: beim Gerät oder in der Reihe von dunkel bis hell. */
  function ordne() {
    for (const b of [...gruppen, helle]) b.block.hidden = true;
    for (const b of bloecke()) b.feld.append(...b.kacheln.map((k) => k.knopf));
    setze(ordnung, 'aria-pressed', String(dunkelVorn));
  }
  function baueGruppe(g, kacheln) {
    const block = el('div', 'kl-gruppe'), kopf = el('div', 'kl-gruppenkopf'), feld = el('div', 'kl-kacheln');
    const zeichen = el('span', 'kl-gruppenbild'), wort = el('span', 'kl-gruppenname'), zweites = el('span', 'kl-gruppenzweites');
    const ton = g.art ? geraetFarbeVon(g.art, katalog) : null, info = artInfo(g.art), aufGlas = ton ? `var(--${ton}-display)` : 'var(--display-signal)';
    block.setAttribute('role', 'group');
    block.style.setProperty('--kl-farbe', aufGlas);
    block.style.setProperty('--kl-farbe-platte', ton ? `var(--${notenFarbe(ton)})` : 'var(--druck)');
    kopf.append(zeichen, wort, zweites);
    if (info?.untertitel) kopf.title = info.untertitel;
    let farbe = '';
    const gr = { g, block, feld, wort, zweites, zeichen, bild: g.art ? geraetBild(info?.front, g.art) : 'familieeinfach', gezeigt: '', kacheln: [],
      farbe: () => (farbe ||= getComputedStyle(block).getPropertyValue('--kl-farbe').trim()) };
    for (const e of g.eintraege) {
      const knopf = el('button', 'kl-kachel'), glas = el('span', 'kl-glas'), bild = el('canvas', 'kl-bild'), zeile = el('span', 'kl-kachelname', e.name);
      knopf.type = 'button';
      knopf.tabIndex = -1;
      knopf.title = `${e.name} · ${e.satz ?? (e.quelle === 'einfach' ? e.wort : e.gruppenname)}`;
      knopf.style.setProperty('--kl-farbe', aufGlas);
      knopf.setAttribute('role', 'option');
      knopf.setAttribute('aria-selected', 'false');
      glas.append(bild);
      if (e.quelle === 'vorlage') { const fx = el('span', 'kl-mitfx'); fx.append(symbol('drive', 16)); zeile.append(fx); }
      knopf.append(glas, zeile);
      feld.append(knopf);
      const k = { e, knopf, glas, bild, zeile, gruppe: gr, gemalt: false, b: 0, h: 0 };
      nachTeil.set(bild, k);
      nachTeil.set(knopf, k);
      gr.kacheln.push(k);
      kacheln.set(e.id, k);
    }
    block.append(kopf, feld);
    return gr;
  }
  /** In der Ansicht der Spur steht vorn, was mit ihrem Klang verwandt ist, und bei einem gehaltenen Ton stehen die Trommeln
   * am Ende: Wer am E-Piano arbeitet, sucht selten eine Kick. Umgestellt wird mit der Spur und der Ansicht, nicht, wenn sich
   * der Klang unter der Hand ändert. */
  let vorn = null;
  function stelleVorn() {
    const f = sicht === 'spur' ? anfangDerSpur()?.familie ?? null : null;
    if (f === vorn) return;
    vorn = f;
    const stelle = (g) => (g.g.familie === f ? 0 : g.g.familie === 'trommeln' ? 2 : 1);
    gruppen = f ? [...gruppen].sort((a, b) => stelle(a) - stelle(b)) : klangreihe;
    treffer = null;
    liste.append(...gruppen.map((g) => g.block), helle.block);
  }
  /**
   * Wer sucht, findet zuerst, was so heißt, dann Gerät und Klangart, zuletzt Nebenwörter (`guete`); gleich Gutes behält seine
   * Reihenfolge. Ohne Suchtext steht alles wieder an seinem Platz. Umgehängt wird nur, was anders stehen muss: Eine Kachel, die
   * der Baum neu einhängt, verlöre den Fokus.
   */
  function ordneTreffer(text) {
    if (!text && !gesucht) return;
    gesucht = text;
    const vorher = bloecke(), wert = new Map();
    const gut = (k) => { let w = wert.get(k.e.id); if (w === undefined) wert.set(k.e.id, w = guete(k.e, text)); return w; };
    for (const b of [...gruppen, helle]) {
      b.alle ??= b.kacheln;
      const neu = text ? [...b.alle].sort((x, y) => gut(y) - gut(x)) : b.alle;
      if (neu.every((k, i) => k === b.kacheln[i])) continue;
      b.kacheln = neu;
      if (vorher.includes(b)) b.feld.append(...neu.map((k) => k.knopf));
    }
    const reihe = text ? [...gruppen].sort((x, y) => gut(y.kacheln[0]) - gut(x.kacheln[0])) : gruppen;
    if (reihe.some((g, i) => g !== (treffer ?? gruppen)[i])) liste.append(...reihe.map((g) => g.block), helle.block);
    treffer = text ? reihe : null;
  }
  const erster = () => bloecke().flatMap((g) => g.kacheln).find((k) => !k.knopf.hidden)?.e ?? null;
  let klangreihe = [];
  function baueListe() { for (const _ of baueListeSchritte()); }
  /** Die Liste, Gruppe für Gruppe: im Klick in einem Zug, in der Ruhe mit einer Pause nach jeder (`vorbauen`). */
  function* baueListeSchritte() {
    const wahl = klangwahl(nr), neuerKatalog = studio.katalog(), zahl = wahl?.options?.length ?? 0;
    const neueEintraege = [...geraeteKlaenge(neuerKatalog, eigene, GERAETE_VORLAGEN), ...einfacheKlaenge(seqBrowserEintraege(wahl), getEnginePalette())];
    katalog = neuerKatalog;
    const neueKacheln = new Map(), neueGruppen = [];
    for (const g of klanggruppen(neueEintraege)) { neueGruppen.push(baueGruppe(g, neueKacheln)); yield; }
    optionen = zahl; eintraege = neueEintraege; kacheln = neueKacheln;
    klangreihe = gruppen = neueGruppen;
    helle = baueHelle();
    treffer = null;
    gesucht = '';
    liste.replaceChildren(...gruppen.map((g) => g.block), helle.block);
    vorn = null;
    ordne();
    stelleVorn();
    gewaehlt = kacheln.get(gewaehlt?.id)?.e ?? null;
    aktivId = null;
    spurMarke = '';
    probtKachel = null;
    neuMalen();
    zeichneBeat();
    // Welche Kacheln zu sehen sind, stellt `takt`: Die Spur gilt ihm als neu.
    takt();
  }
  /** Der Kopf einer Gruppe nennt, was die Ansicht nicht schon sagt: in einer Familie das Gerät, sonst die Familie. */
  function beschrifte(gr, sucht) {
    const { g } = gr, f = familie(g.familie), nachFamilie = !sucht && (sicht === 'spur' || sicht === 'einfach');
    const wort = nachFamilie ? f.name : g.quelle === 'einfach' ? 'Einfach' : g.name;
    const zweites = g.quelle === 'eigen' ? 'eigene' : sucht ? f.name : !nachFamilie && g.spuren > 1 ? `${g.spuren} Spuren` : '';
    const zeichen = nachFamilie ? f.symbol : gr.bild, marke = `${wort}|${zweites}|${zeichen}`;
    if (marke === gr.gezeigt) return;
    gr.gezeigt = marke;
    gr.wort.textContent = wort;
    gr.zweites.textContent = zweites;
    gr.zeichen.replaceChildren(symbol(zeichen, 16));
    gr.block.setAttribute('aria-label', zweites ? `${wort}, ${zweites}` : wort);
  }
  function zeigeSicht() {
    const text = suche.value.trim(), geraetArt = studio.geraetDerSpur(nr)?.art ?? null, liegt = klangDerSpur();
    let sichtbar = 0;
    ordneTreffer(text);
    for (const gr of bloecke()) {
      let da = 0;
      for (const k of gr.kacheln) {
        const an = zeigt(k.e, { sicht, suche: text, geraetArt, liegt });
        if (k.knopf.hidden === an) k.knopf.hidden = !an;
        da += an ? 1 : 0;
      }
      gr.block.hidden = !da;
      if (da && gr.g) beschrifte(gr, text !== '');
      sichtbar += da;
    }
    stelleStufe(sicht === 'spur' && !text ? STUFEN.find(([bis]) => sichtbar <= bis)?.[1] ?? '' : '');
    for (const [id, s] of sichtKnoepfe) {
      const zahl = eintraege.reduce((n, e) => n + (zeigt(e, { sicht: id, suche: text, geraetArt, liegt }) ? 1 : 0), 0);
      schreibe(s.zahl, String(zahl));
      s.k.dataset.leer = String(!zahl);
      setze(s.k, 'aria-pressed', String(id === sicht));
    }
    leer.hidden = sichtbar > 0;
    leer.textContent = text ? `Nichts gefunden zu „${text}“` : katalog ? 'Hier ist noch kein Klang' : geraeteSatz();
  }
  /** Gemalt wird in der neuen Größe, nicht gestreckt. */
  function stelleStufe(stufe) {
    if ((liste.dataset.stufe ?? '') === stufe) return;
    if (stufe) liste.dataset.stufe = stufe; else delete liste.dataset.stufe;
    neuMalen();
  }
  /** Rechts steht immer ein Klang, den die Mitte zeigt: der gewählte, sonst der auf der Spur, sonst der erste. */
  function waehleSichtbaren(vorzug = gewaehlt) {
    const zeigbar = (e) => (e && kacheln.get(e.id)?.knopf.hidden === false ? e : null);
    waehle(zeigbar(vorzug) ?? zeigbar(anfangDerSpur()) ?? erster(), { rolle: true });
  }
  /** Wohin die Mitte rollt, stellt erst das nächste Bild, kurz bevor es malt. */
  let rollt = null;
  function rolleHin({ oben = false } = {}) {
    if (rollt) { rollt.oben ||= oben; return; }
    rollt = { oben };
    (globalThis.requestAnimationFrame ?? ((f) => f()))(() => {
      if (rollt.oben) mitte.scrollTop = 0;
      rollt = null;
      kacheln.get(gewaehlt?.id)?.knopf.scrollIntoView({ block: 'nearest' });
    });
  }
  const projektMarke = () => { const p = weg.projekt(); return p ? String(p.id ?? studio.projektName?.() ?? '') : null; };
  /**
   * Der erste Blick in ein Projekt: Eine leere Spur ohne Gerät beginnt mit der Familie ihres Klangs, und dort stehen die Geräte vorn.
   * Jede andere Spur beginnt bei sich. Danach bleibt die Ansicht, die man wählt.
   */
  function beginne() {
    const marke = projektMarke();
    if (!katalog || marke === null || marke === begonnen) return false;
    begonnen = marke;
    if (suche.value.trim()) return false;
    const leer = !studio.geraetDerSpur(nr) && !stueck().einfach.find((s) => s.nr === nr)?.noten;
    sicht = vorSuche = (leer && anfangDerSpur()?.familie) || 'spur';
    stelleVorn();
    zeigeSicht();
    rolleHin({ oben: true });
    if (sicht !== 'spur') waehle(erster(), { rolle: true });
    return true;
  }
  function stelleSicht(id) {
    sicht = id;
    vorSuche = id;
    begonnen = projektMarke();
    stelleVorn();
    zeigeSicht();
    rolleHin({ oben: true });
    waehleSichtbaren(id === 'spur' ? anfangDerSpur() : gewaehlt);
  }

  // ── Wahl ──
  function waehle(e, { hoere = false, rolle = false, fokus = false, nach = 0 } = {}) {
    if (e !== gewaehlt) {
      const alt = kacheln.get(gewaehlt?.id);
      if (alt) { alt.knopf.setAttribute('aria-selected', 'false'); alt.knopf.tabIndex = -1; }
      gewaehlt = e;
      meldung = null;
      zeichneGross();
      zeichneTaten();
    }
    const k = kacheln.get(e?.id);
    if (!k) return;
    k.knopf.setAttribute('aria-selected', 'true');
    k.knopf.tabIndex = 0;
    if (rolle) rolleHin();
    if (fokus) k.knopf.focus({ preventScroll: true });
    // Auf Probe ist immer der gewählte Klang: Zeigt die Mitte einen anderen, ist die Probe vorbei.
    if (hoere && hoert) hoereAn(e, nach); else if (beat.id() !== e.id) stelleZurueck();
  }
  function zeichneGross() {
    const e = gewaehlt, k = kacheln.get(e?.id);
    schreibe(name, e?.name ?? '');
    schreibe(herkunft, !e ? '' : e.quelle === 'einfach' ? `Einfacher Klang · ${e.wort}` : `${e.gruppenname} · ${e.quelle === 'eigen' ? 'eigenes Preset' : e.wort}`);
    herkunft.title = e?.satz ?? herkunft.textContent;
    if (!k || !maleKlang || !grossBild.clientWidth) return;
    schirm.style.setProperty('--kl-farbe', k.gruppe.farbe());
    grossErsatz?.remove();
    grossErsatz = zeichne(grossBild, grossBild.clientWidth, grossBild.clientHeight, e, k.gruppe.farbe(), { gross: true }) ? null : ersatz(k);
    if (grossErsatz) schirm.append(grossErsatz);
  }

  // ── Rechts: was geht ──
  /** Geräte spielen nur im globalen Sequenzer. */
  const nurGlobal = (e) => e.quelle !== 'einfach' && studio.adresse() !== 'global';
  /**
   * Wohin der Klang gehört: auf die gewählte Spur, wenn er dort klingt und zu dem passt, was sie spielt, sonst auf eine, die
   * ihn schon spielt. `nr` -1 heißt: auf eine neue. `wider` sagt, was auf der gewählten dagegen spricht.
   */
  function zielVon(e) {
    const g = studio.geraetDerSpur(nr), hier = e ? aufDieseSpur(e, g ? { art: g.art, name: g.name } : null) : { geht: false, grund: '' };
    if (!e || e.id === aktivId) return { nr: e ? nr : -1, name: '', liegt: !!e, hier, wider: '', sample: false };
    const { geraete, einfach } = stueck(), spur = einfach.find((s) => s.nr === nr), wider = hier.geht ? widerspruch(e, spur) : '';
    if (hier.geht && !wider) return { nr, name: '', liegt: false, hier, wider, sample: false };
    const dort = nurGlobal(e) ? null : anderesGeraet(e, geraete) ?? passendeSpur(e, einfach, nr);
    return { nr: dort?.nr ?? -1, name: !dort ? '' : dort.art ? dort.name : studio.name(dort.nr), liegt: !!dort && klangDerSpur(dort.nr) === e.id, hier, wider, sample: !!spur?.sample };
  }
  /** Je Rolle die Spur des Klangs, der auf der Spur `n` liegt; null, solange das Stück sie nicht führt oder sie schon Noten hat.
   * Je Projektstand einmal gelesen. */
  let leerStand = null;
  function leereRollen(n) {
    const p = weg.projekt();
    if (leerStand && leerStand.p === p && leerStand.n === n) return leerStand.rollen;
    const g = geraetJetzt(n), rollen = g ? g.rollen.map((r) => [r.rolle, r.spur]) : [['', spurenVon(p, studio.adresse())[n]?.id]], da = new Set(rollen.map(([, id]) => id));
    const leer = !!p && !da.has(undefined) && !p.patterns.some((m) => m.notes.some((x) => da.has(x.trackId)));
    leerStand = { p, n, rollen: leer ? Object.fromEntries(rollen) : null };
    return leerStand.rollen;
  }
  /** Ein Trommelgerät führt beim Anhören alles vor; ins Muster kommt nur sein Grundbeat (`phraseImMuster`). */
  const istKit = (e) => (e?.spuren ?? 1) > 1 && e.art !== 'transitionfx';
  /** Was auf die leere neue Spur gehört: die Phrase, mit der sich ihr Klang vorstellt, sonst eine Idee aus dem Reiter daneben. */
  function zeichneWeiter(war) {
    const leer = war?.neu && studio.adresse() === 'global' ? leereRollen(war.nr) : null;
    const phrase = !!leer && (war.e.art !== 'slicer' || !!probe?.aufnahme()) && klangphrase(war.e, katalog).noten.length > 0;
    weiter.hidden = !leer;
    weiter.disabled = beschaeftigt;
    const wort = !phrase ? 'ideen' : istKit(war.e) ? 'beat' : 'phrase';
    if (!leer || weiter.dataset.art === wort) return;
    weiter.dataset.art = wort;
    weiter.replaceChildren(symbol(phrase ? 'noten' : 'ideen', 16), el('span', '', phrase ? 'Phrase' : 'Ideen'));
    weiter.title = { beat: 'Den Grundbeat des Geräts auf die neuen Spuren legen', phrase: 'Die gehörte Phrase auf die neue Spur legen, in der gewählten Tonart', ideen: 'Im Reiter Ideen eine Figur für die neue Spur würfeln' }[wort];
  }
  weiter.addEventListener('click', (ev) => {
    // Der zweite Klick eines Doppelklicks auf „Neue Spur“ meint nicht diesen Griff.
    if (ev.detail > 1) return;
    const war = ergebnis, rollen = war && !beschaeftigt ? leereRollen(war.nr) : null;
    if (!rollen) return;
    if (weiter.dataset.art === 'ideen') { studio.waehleReiter('ideen'); return; }
    void fuehre('Nicht geschrieben', async () => {
      // „Zurück“ nimmt danach beides, die Phrase und die Spur.
      ergebnis = { ...war, schritte: war.schritte + 1 };
      await weg.dokument(phraseAuf(war.e, katalog, rollen, { muster: ort()?.musterId, tonart: tonartVon(weg.projekt()) }));
    });
  });
  function zeichneTaten() {
    const e = gewaehlt, belegt = studio.stimmen(), frei = Math.max(0, hoechstens - belegt), zu = beschaeftigt || istZu(), laeuft = laeuftEtwas();
    ziel = zielVon(e);
    const probt = !!e && beat.id() === e.id, war = gilt() && ergebnis.nr === nr && ergebnis.e.id === e?.id ? ergebnis : null, da = war?.nr ?? (ziel.liegt ? ziel.nr : -1);
    const platz = !e ? { geht: false, grund: '' } : nurGlobal(e) ? { geht: false, grund: 'Geräte spielen im globalen Sequenzer' } : platzFuer(e, belegt, hoechstens);
    const neues = kommt() ? entsteht : null, bildDa = neues ? 'plus' : 'haken';
    zeichneWeiter(neues ? null : war);
    liegt.hidden = da < 0 && !neues;
    liegt.dataset.kommt = String(!!neues);
    if (liegtZeichen !== bildDa) { const b = symbol(bildDa, 16); liegtBild.replaceWith(b); liegtBild = b; liegtZeichen = bildDa; }
    if (neues) {
      // Der Druck wirkt im nächsten Bild: Was kommt und wohin, steht an der Stelle, an der gleich das Ergebnis steht.
      schreibe(liegtWort, `${neues.e.quelle === 'einfach' ? neues.e.name : neues.e.gruppenname} kommt`);
      schreibe(liegtSatz, neues.neu > 1 ? `Spuren ${zwei(neues.ab)} bis ${zwei(neues.ab + neues.neu - 1)}` : `Spur ${zwei(neues.ab)}`);
      liegtKasten.title = `${liegtWort.textContent}, ${liegtSatz.textContent}`;
      zurueck.hidden = true;
    } else if (da >= 0) {
      schreibe(liegtWort, `Liegt auf ${spurWort(da)}`);
      const hiess = war?.hiess && war.hiess !== studio.name(da) && war.hiess !== war.vorher ? `, hieß ${war.hiess}` : '';
      schreibe(liegtSatz, !war ? '' : war.neu ? `${war.neu > 1 ? `${war.neu} neue Spuren` : 'neue Spur'}${weiter.hidden ? '' : ', noch leer'}` : `statt ${war.vorher}${hiess}`);
      liegtKasten.title = [liegtWort.textContent, liegtSatz.textContent].filter(Boolean).join(', ');
      zurueck.hidden = !war;
      zurueck.disabled = beschaeftigt;
    }
    auf.k.hidden = !!neues || da >= 0 || (ziel.nr < 0 && ziel.wider !== '');
    auf.k.disabled = zu || ziel.nr < 0;
    schreibe(auf.titel, probt && beat.nr() === ziel.nr ? 'Behalten' : ziel.name ? `Auf ${ziel.name}` : 'Auf diese Spur');
    schreibe(auf.satz, ziel.nr < 0 ? ziel.hier.grund : ziel.nr === nr ? spurWort(nr) : `${zwei(ziel.nr)} · ${studio.name(ziel.nr)}`);
    auf.k.title = auf.satz.textContent;
    neu.k.disabled = zu || !platz.geht;
    schreibe(neu.titel, (e?.spuren ?? 1) > 1 ? 'Neue Spuren' : 'Neue Spur');
    // Ohne Platz gehört die Zeile dem Grund; der Sequenzer eines Decks nimmt Spuren nur ohne Noten.
    phraseKnopf.hidden = !platz.geht || studio.adresse() !== 'global' || !weiter.hidden;
    phraseKnopf.setAttribute('aria-pressed', String(mitPhrase));
    phraseKnopf.title = istKit(e) ? (mitPhrase ? 'Der Grundbeat des Geräts kommt mit ins Muster' : 'Neue Spuren bleiben leer. Drücken: Der Grundbeat kommt mit')
      : mitPhrase ? 'Die gehörte Phrase kommt mit ins Muster, in der gewählten Tonart' : 'Neue Spur bleibt leer. Drücken: Die gehörte Phrase kommt mit';
    schreibe(neu.satz, !platz.geht ? platz.grund : e.spuren > 1 ? `${e.spuren} auf einmal, ${frei} frei` : `noch ${frei} frei`);
    neu.k.title = `${neu.titel.textContent} (Umschalt + Enter)\n${neu.satz.textContent}`;
    // Vorleser hören, was entsteht: Dies ist auch der Weg, ein Gerät einzusetzen.
    if (e) setze(neu.k, 'aria-label', `${neu.titel.textContent}: ${e.quelle === 'einfach' ? e.name : `Gerät ${e.gruppenname} einsetzen, ${e.name}`}, ${neu.satz.textContent}`);
    wider.hidden = !ziel.wider || da === nr;
    schreibe(widerSatz, ziel.wider ? `${spurWort(nr)} ${ziel.wider}.` : '');
    trotzdem.hidden = ziel.sample;
    trotzdem.disabled = zu;
    // Ein Griff ist der naheliegende: dorthin, wo der Klang passt, sonst auf eine neue Spur. Liegt er, ist nichts mehr zu tun.
    const haupt = da >= 0 && (war || da === nr) ? null : !auf.k.hidden && !auf.k.disabled ? auf : !neu.k.disabled ? neu : null;
    for (const t of [auf, neu]) t.k.dataset.haupt = String(t === haupt);
    zeichneHoeren(hoertProbe ? 'stopp' : probt ? 'zurueck' : 'hoeren');
    const klingbar = !!e && kannProben(e, hoerSpur());
    hoeren.disabled = !hoertProbe && !probt && (!e || (laeuft ? !klingbar || ziel.liegt : !probe));
    vonSelbst.setAttribute('aria-pressed', String(hoert));
    schreibe(satz, meldung?.text ?? (probt ? probenSatz() : laeuft && da < 0 && e && !klingbar ? warumNicht(e)
      : e?.art === 'slicer' && probe && !probe.aufnahme() ? (laeuft ? 'Ohne Aufnahme bleibt Kokytos still. Im Gerät nimmst du sie auf.' : 'Zum Anhören singt eine Übungsstimme. Im Gerät nimmst du deine auf.')
        : frei === 0 && !war ? 'Platz schafft ein Gerät, das du im Raster mit seinen Spuren entfernst.' : ''));
    satz.dataset.art = meldung?.art ?? '';
  }
  /** Was zur Probe zu sagen ist: wo sie klingt, wenn nicht auf der gewählten Spur, und was die Tasten tun. */
  function probenSatz() {
    const wo = beat.nr() === nr ? 'im Beat' : `auf ${spurWort(beat.nr())}`;
    return beat.nr() === ziel.nr ? `Auf Probe ${wo}. Enter behält ihn, Esc stellt zurück.` : 'Nur zum Anhören auf dieser Spur. Esc stellt zurück.';
  }
  const sage = (text, art = '') => { meldung = { text, art }; zeichneTaten(); };

  /** Was im Stück schon da ist: die Geräte mit ihrer ersten Spur und die einfachen Spuren mit Klang und Noten, dazu, was im
   * bearbeiteten Muster spielt. Je Projektstand und Muster einmal gelesen. */
  let bestand = null;
  function stueck() {
    const p = weg.projekt(), muster = ort()?.musterId ?? null, zahl = studio.stimmen();
    if (bestand && bestand.p === p && bestand.muster === muster && bestand.zahl === zahl) return bestand;
    const noten = notenbild(p?.patterns, muster), spuren = spurenVon(p, studio.adresse()), je = new Map(), einfach = [];
    for (let i = 0; i < zahl; i++) {
      const g = studio.geraetDerSpur(i), spielt = noten.get(g ? g.t.spur?.id : spuren[i]?.id);
      if (!g) {
        const klang = spuren[i]?.content?.instrument;
        if (klang) einfach.push({ nr: i, klang: klang.name, sample: !!klang.sampleSourceId, ...spielt });
        continue;
      }
      const da = je.get(g.t.geraet.id) ?? { nr: i, name: g.name, art: g.art, spielt: false };
      if (spielt?.spielt) da.spielt = true;
      je.set(g.t.geraet.id, da);
    }
    return (bestand = { p, muster, zahl, geraete: [...je.values()], einfach });
  }

  /** Führt eine Tat aus, während der die Tasten ruhen; ein Fehler steht als Satz darunter. */
  async function fuehre(vorsilbe, was) {
    halteAn();
    if (beschaeftigt) return;
    if (!darf()) { sage('Das Projekt sichert gerade. Gleich noch einmal.'); return; }
    beschaeftigt = true;
    meldung = null;
    zeichneTaten();
    let fehler = null;
    try { await was(); } catch (f) { fehler = `${vorsilbe}: ${f?.message ?? f}`; }
    beschaeftigt = false;
    if (fehler) { ergebnis = entsteht = null; sage(fehler, 'schlecht'); } else { zeichneTaten(); takt(); }
    // Der Griff ist fort, sobald er getan hat, was er soll.
    const hand = document.activeElement;
    if (!hand || hand === document.body || (rechts.contains(hand) && hand.closest('[hidden]'))) kacheln.get(gewaehlt?.id)?.knopf.focus({ preventScroll: true });
  }
  /** Legt den gewählten Klang auf die Spur `n`. Ist es nicht die gewählte, wird sie es, und der Klang geht denselben Weg. */
  function lege(n) {
    const e = gewaehlt;
    if (!e || n < 0) return;
    clearTimeout(hoerUhr);
    void fuehre('Nicht geladen', async () => {
      // Ein Klang auf Probe liegt dort nicht.
      const geraet = geraetJetzt(n), lag = klangDerSpur(n);
      const getan = { e, nr: n, zuvor: nr, vorher: klangWort(n), hiess: geraet ? '' : studio.name(n), stand: bearbeitung(), schritte: 1, neu: 0, um: performance.now() };
      if (beat.id() !== null && beat.nr() !== n) stelleZurueck();
      if (eben?.nr === n) eben = null;
      ergebnis = getan;
      if (n !== nr) { if (studio.waehle(n) === false) throw new Error('die Spur lässt sich gerade nicht wählen'); nr = n; }
      // Im Lauf klingt er schon oder gleich auf der Spur; dann fehlt nur noch das Sichern.
      if (beat.id() !== e.id && kannProben(e, n)) beat.beginne(e, n, geraet, lag);
      const klingt = beat.id() === e.id;
      if (!geraet) {
        if (klingt) { behalte(); studio.klangGeaendert(); return; }
        const wahl = klangwahl(n);
        if (!wahl || wahl.disabled) throw new Error('die Spur nimmt gerade keinen Klang an');
        stelleWahl(wahl, e.wert);
        wahl.dispatchEvent(new Event('change', { bubbles: true }));
        studio.klangGeaendert();
        return;
      }
      if (!klingt && e.quelle === 'werk' && weg.liveErlaubt()) presetLive?.(studio.sende, weg.projekt(), geraet, e.kennung);
      try { await weg.tat({ tat: 'geraetPreset', geraet: geraet.id, quelle: e.quelle, kennung: e.kennung }); } catch (f) { stelleZurueck(); throw f; }
      if (klingt) behalte();
    });
  }
  /** Enter behält, was auf Probe klingt, oder legt den Klang auf die gewählte Spur. Führt der gefüllte Griff woandershin,
   * zeigt Enter erst auf ihn; das zweite Enter löst ihn aus. */
  function beiEnter() {
    if (!auf.k.hidden && !auf.k.disabled && (ziel.nr === nr || (beat.id() === gewaehlt?.id && beat.nr() === ziel.nr))) lege(ziel.nr); else zeigeGriff();
  }
  /** Der gefüllte Griff bekommt den Fokus und einen Rahmen, bis man ihn verlässt. */
  function zeigeGriff() {
    const griff = [auf.k, neu.k].find((k) => k.dataset.haupt === 'true');
    if (!griff) return;
    griff.dataset.gezeigt = 'true';
    griff.addEventListener('blur', () => { delete griff.dataset.gezeigt; }, { once: true });
    griff.focus({ preventScroll: true });
  }
  function neueSpurAnlegen() {
    const e = gewaehlt;
    if (!e || neu.k.disabled) return;
    stelleZurueck();
    void fuehre('Nicht angelegt', async () => {
      // Ein eigenes Preset kommt in einem zweiten Schritt auf das neue Gerät.
      const phrase = mitPhrase && studio.adresse() === 'global' && !!probe && !!spurMitPhrase;
      entsteht = { e, ab: studio.stimmen(), zuvor: nr, vorher: '', hiess: '', stand: bearbeitung(), schritte: e.quelle === 'eigen' && !phrase ? 2 : 1, neu: e.spuren, seit: performance.now() };
      zeichneTaten();
      if (phrase) {
        const stueck = studio.schreibweg.projekt();
        await spurMitPhrase(e, await probe.alsSpur(e, katalog, stueck, { muster: ort()?.musterId, tonart: tonartVon(stueck) }));
      } else if (e.quelle !== 'einfach') await geraetAnlegen(e, neuerSpurname(e, weg.projekt()));
      else if (!neueSpur(e.wert)) throw new Error('die Engine nimmt gerade keine neue Spur an');
    });
  }
  /** Umschalt + Enter, überall im Reiter: dieselbe Tat wie der Griff „Neue Spur“. Danach gehören die Tasten dem Raster: Leertaste
   * startet, ein Pfeil führt in die Zellen der neuen Spur. Geht es nicht, steht da, warum. */
  function neueSpurPerTaste() {
    if (!gewaehlt) return;
    if (neu.k.disabled) { sage(beschaeftigt || istZu() ? 'Das Projekt sichert gerade. Gleich noch einmal.' : neu.satz.textContent, 'schlecht'); return; }
    insRaster();
    neueSpurAnlegen();
  }
  async function nimmZurueck() {
    const was = ergebnis;
    if (!gilt() || was.nr !== nr || beschaeftigt) return;
    // Das Übernehmen sichert noch einen Augenblick. Zurück wartet darauf, statt abzusagen.
    for (const ende = performance.now() + ZURUECK_WARTET_MS; !darf(true) && performance.now() < ende;) await new Promise((ok) => { setTimeout(ok, 40); });
    await fuehre('Nicht zurückgenommen', async () => {
      ergebnis = null;
      for (let i = 0; i < was.schritte; i++) await studio.editor.verlaufFahren('rueckgaengig');
      if (was.zuvor !== nr && was.zuvor < studio.stimmen()) studio.waehle(was.zuvor);
      const wo = was.hiess ? `${zwei(was.nr)} · ${was.hiess}` : spurWort(was.nr);
      meldung = { text: was.neu ? `Zurückgenommen. ${was.neu > 1 ? 'Die neuen Spuren sind' : 'Die neue Spur ist'} wieder fort.` : `Zurückgenommen. ${wo} spielt wieder ${was.vorher}.`, art: '' };
    });
  }

  // ── Anhören ──
  let hoerUhr = 0;
  function spiele(e, nach = 0) {
    clearTimeout(hoerUhr);
    if (!probe || !e) return;
    hoerUhr = setTimeout(() => { if (offen && !laeuftEtwas()) void probe.spiele(e, katalog); }, nach);
  }
  function halteAn() {
    clearTimeout(hoerUhr);
    probe?.stoppe();
  }
  /** Die Spur, auf der ein Klang im Beat zu hören ist: sein Ziel, sonst die gewählte, solange sie ihn überhaupt spielen kann. */
  const hoerSpur = () => (ziel.nr >= 0 ? ziel.nr : ziel.hier.geht ? nr : -1);
  /** Ob der Klang im laufenden Beat auf Spur `n` klingen kann, ohne dass etwas geschrieben wird. */
  function kannProben(e, n) {
    if (!ort()?.spielt || n < 0) return false;
    const g = studio.geraetDerSpur(n);
    if (!aufDieseSpur(e, g ? { art: g.art, name: g.name } : null).geht) return false;
    return g ? !!presetLive && e.quelle === 'werk' && weg.liveErlaubt() : klangwahl(n)?.dataset?.sample !== 'true';
  }
  /** Warum ein Klang im Lauf nicht zu hören ist. */
  function warumNicht(e) {
    if (!ort()?.spielt) return 'Anhören geht, wenn nichts läuft.';
    if (hoerSpur() < 0 || ziel.sample) return 'Im Lauf klingt nur, was auf eine Spur im Stück passt.';
    if (e.quelle === 'eigen') return 'Ein eigenes Preset klingt, sobald es auf der Spur liegt.';
    return 'Gerade klingt ein anderes Muster als das, das du bearbeitest.';
  }
  /** Anhören, wie es gerade geht: im Lauf auf Probe auf seiner Spur, sonst mit seiner Phrase. */
  function hoereAn(e, nach = 0) {
    if (!laeuftEtwas()) { spiele(e, nach); return; }
    clearTimeout(hoerUhr);
    if (nach) hoerUhr = setTimeout(() => { if (offen && gewaehlt?.id === e.id) probiere(e); }, nach); else probiere(e);
  }
  function probiere(e) {
    if (beat.id() === e.id) return;
    const n = hoerSpur();
    // Der Klang, der dort liegt, ist keine Probe: Ihn zu wählen heißt zurück.
    if (ziel.liegt || !kannProben(e, n)) { stelleZurueck(); return; }
    if (beat.beginne(e, n, geraetJetzt(n), klangDerSpur(n))) {
      probenMuster = weg.musterId();
      // Schweigt die Spur in diesem Muster, meldet sich der Klang mit einem Ton.
      const p = weg.projekt(), spur = spurKennung(p, n);
      if (spur && !p?.patterns?.find((m) => m.id === ort()?.musterId)?.notes?.some((n) => n.trackId === spur)) anspielen(studio.sende, p, spur, e.familie === 'trommeln' || e.familie === 'bass' ? 36 : 48, 100, 420);
    }
    zeichneBeat();
  }
  function spurKennung(p, n) {
    if (studio.adresse() !== 'global') return studio.geraetDerSpur(n)?.t.spur?.id ?? null;
    return p?.globalSequencer?.trackIds?.[n] ?? null;
  }
  function behalte() {
    beat.behalte();
    zeichneBeat();
  }
  function stelleZurueck() {
    clearTimeout(hoerUhr);
    const war = { nr: beat.nr(), probe: beat.id(), liegt: beat.liegt() };
    if (!beat.zurueck()) return;
    eben = war;
    zeichneBeat();
  }
  /** Die Kachel auf Probe leuchtet wie eine, die gerade klingt; ihr Balken steht voll. */
  function zeichneBeat() {
    const k = kacheln.get(beat.id()) ?? null;
    if (probtKachel !== k) {
      if (probtKachel) delete probtKachel.knopf.dataset.klingt;
      probtKachel = k;
      if (k) { k.knopf.dataset.klingt = 'true'; k.glas.append(kachelLauf); laeufe[0](1); } else if (!hoertProbe) { kachelLauf.remove(); laeufe[0](0); }
    }
    laeufe[1](k && gewaehlt === k.e ? 1 : 0);
    zeichneTaten();
  }
  /** Dieselbe Taste hört an, hält die Phrase an oder stellt die Probe zurück. */
  function zeichneHoeren(zustand) {
    if (hoerWort === zustand) return;
    hoerWort = zustand;
    const [zeichen, wort] = { hoeren: ['spiel', 'Anhören'], stopp: ['halt', 'Stopp'], zurueck: ['zurueck', 'Zurück'] }[zustand];
    hoeren.replaceChildren(symbol(zeichen, 16), el('span', '', wort));
  }
  /** Der Stand der Hörprobe: Balken an Kachel und Bild, Wort der Taste, Satz bei einem Fehler. */
  function zeichneProbe() {
    const p = probe.bild(), an = p.phase === 'baut' || p.phase === 'spielt', k = (an && kacheln.get(p.id)) || null;
    if (hoertProbe !== k) {
      if (hoertProbe) delete hoertProbe.knopf.dataset.klingt;
      hoertProbe = k;
      if (k) { k.knopf.dataset.klingt = 'true'; k.glas.append(kachelLauf); } else if (!probtKachel) kachelLauf.remove();
      zeichneTaten();
    }
    if (probtKachel) return;
    laeufe[0](p.anteil);
    laeufe[1](k && p.id === gewaehlt?.id ? p.anteil : 0);
    if (p.phase === 'fehler' && meldung?.text !== p.satz) sage(p.satz, 'schlecht');
  }

  // ── Je Statusbericht: nur, was sich geändert hat ──
  function takt() {
    if (!offen) return;
    const wahl = klangwahl(nr);
    if (studio.katalog() !== katalog || (wahl?.options?.length ?? 0) !== optionen) { baueListe(); void ladeEigene(); return; }
    let frisch = beginne();
    zuSeit = darf(true) ? 0 : zuSeit || performance.now();
    const laeuft = laeuftEtwas();
    if (laeuft && hoertProbe) halteAn();
    if (beat.id()) {
      // Die Probe gehört dem laufenden Muster. Steht es, oder klingt ein anderes mit eigenem Klang, ist sie vorbei.
      if (!ort()?.spielt || (weg.musterKlangAktiv() && (weg.musterId() !== probenMuster || !weg.liveErlaubt()))) { stelleZurueck(); frisch = false; } else beat.takt();
      if (!beat.id()) zeichneBeat();
    }
    if (entsteht && nr >= entsteht.ab && studio.stimmen() > entsteht.ab) { ergebnis = { ...entsteht, nr, um: performance.now() }; entsteht = null; }
    if (ergebnis && !gilt()) ergebnis = null;
    if (eben && eben.probe !== wahlWort(eben.nr)) eben = null;
    const g = studio.geraetDerSpur(nr), liegtDort = klangDerSpur(), spur = `${nr}|${g?.t.geraet.id ?? ''}`, voll = `${zwei(nr)} · ${studio.name(nr)}`;
    if (liegtDort !== aktivId) {
      aktivId = liegtDort;
      const k = kacheln.get(liegtDort);
      if (k) k.zeile.append(aktivZeichen); else aktivZeichen.remove();
    }
    if (spur !== spurMarke) {
      spurMarke = spur;
      spurKnopf.querySelector('.sym').replaceWith(symbol(g?.symbol ?? 'klang', 16));
      spurKnopf.style.setProperty('--kl-farbe-platte', g ? `var(--${notenFarbe(geraetFarbeVon(g.art, katalog))})` : 'var(--druck)');
      if (!frisch) { stelleVorn(); zeigeSicht(); }
      // Folgt die Spur dem Klang, den man gerade übernimmt, bleibt er der gewählte.
      const bleibt = !!gewaehlt && (beat.id() === gewaehlt.id || (ergebnis?.e.id === gewaehlt.id && (ergebnis.nr === nr || performance.now() - ergebnis.um < SPRUNG_MS)));
      if (bleibt) rolleHin(); else if (sicht === 'spur' || !gewaehlt) waehleSichtbaren(anfangDerSpur());
    }
    schreibe(spurName, voll);
    spurKnopf.title = voll;
    zeichneSpurWeg();
    // Was zur Spur passt, hängt an ihren Noten; wohin der Klang sonst gehört, an dem, was dort liegt.
    const marke = [spur, voll, studio.adresse(), liegtDort, ziel.nr < 0 || ziel.nr === nr ? '' : klangDerSpur(ziel.nr), gewaehlt?.id, studio.stimmen(), laeuft, ort()?.spielt && weg.liveErlaubt(), istZu(), wahl?.dataset?.sample, !!ergebnis, !!ergebnis?.neu && !!leereRollen(ergebnis.nr), kommt(), gewaehlt?.art === 'slicer' && !!probe?.aufnahme()].join('|');
    if (marke !== tatMarke || bestand !== tatBestand) { tatMarke = marke; zeichneTaten(); tatBestand = bestand; }
  }

  /** Der Papierkorb neben der Zahl nennt die Spur, die er nimmt. Die ersten vier Spuren bleiben, dort fehlt er. Gehört die letzte
   * einem Gerät, nimmt er sie nicht und sagt, was statt seiner geht. */
  let spurBleibt = '';
  function zeichneSpurWeg() {
    if (!spurWeg) return;
    const letzte = studio.stimmen() - 1, g = letzte < SEQ_VORGABE_STIMMEN ? null : studio.geraetDerSpur(letzte);
    spurBleibt = g ? `Spur ${zwei(letzte)} gehört zu ${g.name}. Das Gerät geht als Ganzes, über sein Menü im Raster.` : '';
    const satzWeg = spurBleibt || `Letzte Spur entfernen: ${zwei(letzte)} · ${studio.name(letzte)}`;
    spurWeg.hidden = letzte < SEQ_VORGABE_STIMMEN;
    setze(spurWeg, 'aria-disabled', String(!!spurBleibt));
    setze(spurWeg, 'aria-label', satzWeg);
    setze(spurWeg, 'title', satzWeg);
  }
  // Vor den Hörern, die die Spur wirklich nehmen: Sonst verlöre die Engine eine Stimme, die das Gerät noch braucht.
  spurWeg?.addEventListener('click', (e) => { if (spurBleibt) { e.stopImmediatePropagation(); sage(spurBleibt); } }, true);

  let eigeneSeit = 0;
  /** Eigene Presets liegen als Dateien bei der Engine; gelesen wird beim Öffnen des Reiters. */
  async function ladeEigene(vorab = false) {
    const k = katalog ?? (vorab ? studio.katalog() : null);
    if (!k || performance.now() - eigeneSeit < 3000) return;
    eigeneSeit = performance.now();
    const paare = await Promise.all(k.geraetearten.map(async ({ art }) => {
      try {
        const r = await studio.holen(`/beatgeraet-presets?art=${encodeURIComponent(art)}`, { cache: 'no-store' });
        return [art, r.ok ? ((await r.json())?.eigene ?? []).map((p) => ({ name: p.name })) : []];
      } catch { return [art, []]; }
    }));
    const da = Object.fromEntries(paare.filter(([, l]) => l.length));
    if (JSON.stringify(da) === JSON.stringify(eigene)) return;
    eigene = da;
    // Ohne Katalog gilt die Liste als nicht gebaut: Die Vorarbeit baut sie gleich danach, sonst der nächste Klick.
    if (vorab) katalog = null; else baueListe();
  }

  // ── Hand und Tasten ──
  const kachelVon = (teil) => nachTeil.get(teil?.closest?.('.kl-kachel')) ?? null;
  liste.addEventListener('click', (ev) => {
    const k = kachelVon(ev.target);
    // Der zweite Klick eines Doppelklicks lässt ihn weiterklingen. Ein eigener Klick auf den Klang, der läuft, hält ihn an.
    if (!k || ev.detail > 1) return;
    if (k === hoertProbe) halteAn(); else waehle(k.e, { hoere: true });
  });
  // Auch ein Doppelklick hört nur an. Er zeigt auf den Griff, der den Klang ins Stück bringt.
  liste.addEventListener('dblclick', (ev) => { if (kachelVon(ev.target)) zeigeGriff(); });
  liste.addEventListener('keydown', (ev) => {
    const k = kachelVon(ev.target);
    if (!k || ev.ctrlKey || ev.altKey || ev.metaKey) return;
    if (ev.key === 'Enter' && !ev.shiftKey) { ev.preventDefault(); ev.stopPropagation(); beiEnter(); return; }
    const reihe = bloecke().flatMap((g) => g.kacheln).filter((x) => !x.knopf.hidden), i = reihe.indexOf(k);
    let zu = { ArrowRight: reihe[i + 1], ArrowLeft: reihe[i - 1], Home: reihe[0], End: reihe.at(-1) }[ev.key];
    if (ev.key === 'ArrowDown' || ev.key === 'ArrowUp') {
      const hier = k.knopf.getBoundingClientRect();
      let kuerzeste = Infinity;
      for (const x of reihe) {
        const r = x.knopf.getBoundingClientRect(), hoch = ev.key === 'ArrowDown' ? r.top - hier.top : hier.top - r.top;
        const strecke = hoch * 4 + Math.abs(r.left - hier.left);
        if (hoch > 4 && strecke < kuerzeste) { kuerzeste = strecke; zu = x; }
      }
    } else if (!['ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(ev.key)) return;
    ev.preventDefault();
    ev.stopPropagation();
    if (zu) waehle(zu.e, { hoere: true, rolle: true, fokus: true, nach: 130 });
  });
  suche.addEventListener('input', () => {
    // Suchen heißt überall suchen; eine Familie grenzt danach ein.
    sicht = suche.value.trim() ? null : vorSuche;
    zeigeSicht();
    rolleHin({ oben: true });
    // Vorgewählt ist der beste Treffer, nicht der Klang von vorhin, den das Wort zufällig auch trifft.
    waehleSichtbaren(suche.value.trim() ? erster() : gewaehlt);
  });
  suche.addEventListener('keydown', (ev) => {
    // Escape leert das Feld, das zweite verlässt es: Dann startet die Leertaste wieder. Enter hört den besten Treffer an und
    // steht dann auf ihm: Von dort wandern die Pfeile, und das zweite Enter nimmt ihn.
    if (ev.key === 'Escape' && !suche.value) { suche.blur(); return; }
    if (ev.key === 'Escape') { suche.value = ''; suche.dispatchEvent(new Event('input')); }
    else if (ev.key === 'ArrowDown' || (ev.key === 'Enter' && !ev.shiftKey)) waehle(gewaehlt, { hoere: true, rolle: true, fokus: true });
    else return;
    ev.preventDefault();
    ev.stopPropagation();
  });
  ordnung.addEventListener('click', () => {
    dunkelVorn = !dunkelVorn;
    try { globalThis.localStorage?.setItem(ORDNUNG, dunkelVorn ? 'an' : 'aus'); } catch {  }
    ordne();
    zeigeSicht();
    waehleSichtbaren();
  });
  wurzel.addEventListener('keydown', (ev) => {
    if (ev.key === 'Enter' && ev.shiftKey && !ev.ctrlKey && !ev.altKey && !ev.metaKey) {
      ev.preventDefault();
      ev.stopPropagation();
      if (!ev.repeat) neueSpurPerTaste();
      return;
    }
    if (ev.key !== 'Escape' || (!hoertProbe && !beat.id())) return;
    ev.preventDefault();
    ev.stopPropagation();
    halteAn();
    stelleZurueck();
  });
  // Die Hand ist beim Hören oft woanders, am Raster oder am Mixer: Escape stellt auch von dort zurück.
  const fern = (ev) => { if (ev.key === 'Escape' && !ev.defaultPrevented && beat.id()) { ev.preventDefault(); stelleZurueck(); } };
  globalThis.addEventListener?.('keydown', fern);
  globalThis.addEventListener?.('pagehide', stelleZurueck);
  hoeren.addEventListener('click', () => { if (hoertProbe) halteAn(); else if (beat.id()) stelleZurueck(); else if (gewaehlt) hoereAn(gewaehlt); });
  vonSelbst.addEventListener('click', () => {
    hoert = !hoert;
    try { globalThis.localStorage?.setItem(SCHLUESSEL, hoert ? 'an' : 'aus'); } catch {  }
    zeichneTaten();
  });
  phraseKnopf.addEventListener('click', () => {
    mitPhrase = !mitPhrase;
    try { globalThis.localStorage?.setItem(PHRASE, mitPhrase ? 'an' : 'aus'); } catch {  }
    zeichneTaten();
  });
  auf.k.addEventListener('click', () => { if (!auf.k.disabled) lege(ziel.nr); });
  neu.k.addEventListener('click', neueSpurAnlegen);
  trotzdem.addEventListener('click', () => lege(nr));
  // Der zweite Klick eines Doppelklicks auf den Griff trifft schon „Zurück“: Er zählt nicht.
  zurueck.addEventListener('click', (ev) => { if (!(ev.detail > 1)) void nimmZurueck(); });

  const abStatus = studio.beiStatus(() => {
    if (!offen) return;
    if (document.documentElement.hasAttribute('data-studio-offen')) takt(); else { if (hoertProbe) halteAn(); stelleZurueck(); }
  });
  void import('./geraet-fensterebene.js').then((m) => { presetLive = m.presetLive; zeichneTaten(); });
  void import('./klang-bild.js').then((m) => { maleKlang = m.maleKlang; male(); zeichneGross(); });
  void import('./klangprobe.js').then((m) => {
    const { aufnahmeDes, effektpaarVon } = m;
    probe = m.ruesteKlangprobe({ holen: studio.holen, geaendert: zeichneProbe, aufnahme: () => aufnahmeDes(weg.projekt(), studio.geraetDerSpur(nr)?.t.geraet.id),
      tempo: () => bpmVon(studio.schreibweg?.projekt?.()), paar: () => effektpaarVon(studio.schreibweg?.projekt?.()) });
    zeichneTaten();
  });

  function nimmSpur(neueNr) {
    // Wer auf die Spur geht, auf der die Probe klingt, behält sie im Ohr.
    if (neueNr !== nr && neueNr !== beat.nr()) stelleZurueck();
    // Womit der Reiter beginnt, sagt die Spur beim ersten Blick (`beginne`). Vorgebaut ist er für die von vorhin.
    if (vorabSpur !== null && vorabSpur !== neueNr) begonnen = null;
    vorabSpur = null;
    nr = neueNr;
  }
  return {
    sichtbar(ja, stimme) {
      offen = ja;
      if (!ja) { halteAn(); stelleZurueck(); return undefined; }
      if (Number.isInteger(stimme)) nimmSpur(stimme);
      takt();
      void ladeEigene();
      return stimme;
    },
    /** Baut die Liste und malt die Kacheln der Spur, bevor jemand den Reiter öffnet. Eigene Presets kommen zuerst: Sie gehören hinein. */
    * vorbauen(neueNr) {
      if (Number.isInteger(neueNr)) nr = neueNr;
      if (!studio.katalog()) return;
      let gelesen = false; void ladeEigene(true).finally(() => { gelesen = true; });
      for (let i = 0; i < 40 && !gelesen; i += 1) yield;
      if (offen) return;
      if (katalog !== studio.katalog() || (klangwahl(nr)?.options?.length ?? 0) !== optionen) for (const _ of baueListeSchritte()) { yield; if (offen) return; }
      yield;
      if (offen) return;
      offen = true; try { takt(); } finally { offen = false; }
      vorabSpur = nr;
      // Die Kacheln malen sich in eigenen Stücken, sobald sie gesetzt sind.
      for (let i = 0; i < 24 && !offen && (i < 4 || malt || schlange.size); i += 1) yield;
    },
    auswahl(neueNr) { nimmSpur(neueNr); takt(); },
    weg() { stelleZurueck(); globalThis.removeEventListener?.('keydown', fern); globalThis.removeEventListener?.('pagehide', stelleZurueck); abStatus(); halteAn(); probe?.weg(); sieht.disconnect(); misst.disconnect(); misstGross.disconnect(); flaeche.replaceChildren(); },
  };
}
