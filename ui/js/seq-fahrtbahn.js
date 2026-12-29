// Die Fahrtenbahn: was im Muster an Reglern fährt. Sie steht unter der Notenrolle auf derselben Zeitachse und als eigener Reiter im Dock.
import { ladeKatalog, stufenVon } from './geraet-katalog.js';
import { CLUB_NAME, CLUB_REGLER, clubKennung, clubZiel } from './clubfilter-fahrt.js';
import { fahrtKlang } from './fahrt-klang.js';
import { faehrtTiefpass, fahrtVorausbild, nurErsterDurchgang } from './fahrt-vorausbild.js';
import { fahrtWertBei } from './geraet-fahrtwert.js';
import { kettenfahrt } from './kettenfahrt.js';
import { laeufer, schieber, zahlBild, zeigerschild } from './leichte-anzeige.js';
import { nachDemBild } from './leerlauf.js';
import { token } from './websocket.js';
import { symbol } from './symbole.js';
import { trommelBild } from './trommel-symbole.js';
import { OHNE_TON, seqSpurBild } from './seq-schrittraster.js';
import { geraetBild, geraetKatalogFront, geraeteListe, spurGeraete } from './seq-geraete-rack.js';
import { farbWerte, feldTakte } from './rolle-zeichner.js';
import { fxAus, fxParam } from './effekt-fahrt.js';
import { FX_BILD, effektName, effektParameter } from './schnitt-fx-modell.js';
import { fahrtLokal, vermerke } from './fahrt-tat.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { schleifenBeenden } from './fahrt-rechnung.js';
import { klemmeSicht, zoomeSicht, pxJeTick, xAusTick, tickAusX } from './rolle-kern.js';
import { dockReiterAnmelden } from './seq-dock-register.js';
import { sichtVon } from './sicht-melder.js';
import { abgriffVonSpur, spurWert } from './geraet-regler.js';
import { musterSicht } from './geraet-musterklang.js';
import { bahnenVon, bahnDatensatz, fahrbareRegler, fahrtKennung, familieVon, glasFarbe, griffe, hoertBei, kopfWert, kopieFuer, neueBahn, offeneBahn, punktSetzen, punktVerschieben, stelleVon,
  wertVon, text, zugEinsetzen, naechsteKurve, KURVEN_NAMEN, PEGEL, reglerSymbol } from './seq-fahrt-modell.js';
import { mitWirkung, nachGruppen, planVon } from './regler-gruppen.js';
import { beiFahrtWahl, fahrtMerken, fahrtUnterHand, stehtFuer } from './rack-fahrt.js';
import { FEIN } from './rad-regel.js';

/** Breite der Liste im Dock und der Skala neben der Bahn; unter der Rolle ist die Skala so breit wie ihre Klaviatur. */
const LISTE_PX = 344, SKALA_DOCK = 46, SKALA_ROLLE = 72, RAND_RECHTS = 8;
/** Das kleine Bild einer Kurve in der Liste. */
const MINI_B = 64, MINI_H = 20;
const RAND_OBEN = 10, RAND_UNTEN = 8;
/** Das Schild am Zeiger; dieselben Maße stehen im Stylesheet (`.fahrt-blase`). */
const SCHILD_B = 340, SCHILD_H = 22;
/** Der dunkle Saum unter der Kurve, damit sie sich vom Klang abhebt; wie an der Filterecke in `fahrt-klang.js`. */
const SAUM_PX = 4;
/** Die Filterecke eines Geräts; an ihr steht die gemessene Ecke im Bild. */
const ECKE = 'filter.baseHz';
/** So viele Regler stehen als Taste bereit, jeder mit einem eigenen Zeichen. */
const SCHNELL = 7;
const RANG = ['fader', 'clubfilter', 'tiefpass', 'resonanz', 'huellkurvetiefe', 'drive', 'abklingen', 'stimmung', 'hochpass', 'breite'];
const el = (tag, klasse, inhalt = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: inhalt});
const klemme = (x, a, b) => Math.max(a, Math.min(b, x));
const ruhig = () => globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
const wort = (e, satz) => { if (e.textContent !== satz) e.textContent = satz; };
/** Setzt ein Zeichen nur, wenn sich sein Name geändert hat. */
const zeichen = (e, bild, groesse = 16) => {
  const name = bild?.trommel ? `t:${bild.trommel}` : bild?.symbol ?? bild ?? 'kurve';
  if (e.dataset.bild === name) return;
  e.dataset.bild = name; e.replaceChildren(bild?.trommel ? trommelBild(bild.trommel, groesse) : symbol(name, groesse));
};

/** Die Quelle des offenen Studios (`seq-editor-projekt.js`), damit der Dock-Reiter dieselben Fahrten zeigt. */
let quelleOffen = null;
const wartende = new Set();
export function fahrtQuelleMelden(quelle) { quelleOffen = quelle; for (const fn of [...wartende]) fn(quelle); }

/** Schreibt Bahnen eines Musters; `danach(erzwingen)` liest neu, sofort mit der Vorwegnahme und nach der Antwort. */
async function fahrtSchreiben(quelle, rumpf, satz, danach = () => {}) {
  if (!quelle.bereit()) { quelle.melde?.('Die Fahrt lässt sich gerade nicht ändern'); return false; }
  const auftrag = quelle.schreibe({tat: 'fahrtSetzen', ...rumpf}, fahrtLokal(rumpf));
  danach(true);
  if (satz) quelle.melde?.(satz);
  // Die Absage nennt der Schreibweg selbst; danach steht hier wieder der bestätigte Stand.
  try { await auftrag; } catch { /* steht im Fuß */ }
  danach(false);
  return true;
}

/** Die Bahnen des Docks, sobald der Reiter gebaut ist. */
let imDock = null;
/** Spur und Kennung aus der Marke am Knopf (`data-fahrt-ziel`: `<Spur>|<Kennung>`). */
const zielTeile = ziel => { const i = String(ziel ?? '').indexOf('|'); return i > 0 ? [ziel.slice(0, i), ziel.slice(i + 1)] : [null, '']; };
/**
 * Die Fahrt eines Reglers im bearbeiteten Muster, gesehen vom Regler aus.
 */
export const fahrtRegler = Object.freeze({
  bahn(ziel) {
    const [spur, kennung] = zielTeile(ziel);
    return spur && quelleOffen ? bahnenVon(quelleOffen.projekt(), quelleOffen.musterId(), null).find(b => b.spur === spur && b.kennung === kennung) ?? null : null;
  },
  /** `'an'`, `'aus'` oder `'keine'`; `null`, wenn dieser Regler nicht fahren kann. */
  stand(ziel) {
    const b = this.bahn(ziel), [spur, kennung] = zielTeile(ziel), p = quelleOffen?.projekt(), fx = fxAus(kennung);
    if (b) return b.an ? 'an' : 'aus';
    const geht = CLUB_REGLER[kennung] ? clubZiel(p, spur) : p?.tracks?.some(t => t.id === spur) && (!fx || fxParam(p, spur, fx));
    return quelleOffen?.musterId() && geht ? 'keine' : null;
  },
  schalte(ziel, name) {
    const b = this.bahn(ziel);
    return b ? fahrtSchreiben(quelleOffen, {muster: quelleOffen.musterId(), setzen: [bahnDatensatz(b, b.punkte, {an: !b.an})], weg: []}, `Fahrt ${name} ${b.an ? 'aus' : 'an'}`) : null;
  },
  /** Zeigt die Bahn im offenen Reiter „Fahrten“; ohne Bahn entsteht sie auf dem Wert, den der Regler gerade hat. */
  oeffne(ziel, {parameter, wert}) {
    const [spur, kennung] = zielTeile(ziel), fx = fxAus(kennung);
    // Ein Effektknopf zeigt Prozent, seine Bahn fährt den Anteil: Regler und Wert kommen dort aus dem Projekt.
    const param = fx ? fxParam(quelleOffen?.projekt(), spur, fx) : kennung === 'pegelDb' ? PEGEL : CLUB_REGLER[kennung] ?? parameter;
    return param ? imDock?.vonRegler(spur, kennung, param, fx ? param.vorgabe : wert) ?? false : false;
  },
  /** Die Kennung der Fahrt, die im Reiter gerade zu sehen ist, sonst `null`. */
  gezeigt: () => imDock?.gezeigt() ?? null,
  /** Erst das Ziel, dann der Reiter: So liest und zeichnet er einmal und zeigt nie erst eine andere. */
  zeige(id, aufmachen) {
    imDock?.meine(id);
    if (aufmachen() !== false) return imDock?.zeige(id) ?? false;
    imDock?.meine(null); return false;
  },
});

function zeichenKnopf(name, hinweis, tat) {
  const k = el('button', 'fahrt-knopf'); k.type = 'button'; if (name) k.append(symbol(name, 14));
  k.title = hinweis; k.setAttribute('aria-label', hinweis); k.addEventListener('click', e => { e.stopPropagation(); tat(e); });
  return k;
}

/** Die Zahlen an der Skala: Zehnerschritte in Hertz und Zeit, runde Dezibel, Stufen beim Namen, sonst Enden und Mitte. */
export function skalaVon(p) {
  const stufen = stufenVon(p);
  if (stufen) return stufen.length > 6 ? [] : stufen.map(s => [s.wert, s.name]);
  if (p.kurve === 'pegel') return [0, -6, -12, -24, -48].filter(w => w <= p.max).map(w => [w, String(w).replace('-', '−')]);
  if (p.kurve === 'log' && p.min > 0) {
    const s = [];
    for (let z = 10 ** Math.ceil(Math.log10(p.min)); z <= p.max; z *= 10) s.push([z, z >= 1000 ? `${z / 1000}k` : String(+z.toPrecision(3)).replace('.', ',')]);
    if (s.length > 1) return s;
  }
  const mitte = wertVon(p, 0.5);
  return [p.max, mitte, p.min].map(w => [w, text(p, w)]);
}

/**
 * Baut die Bahnen in `host`. `quelle`: `{projekt(), musterId(), muster(): [{id, nr, laenge}], spur(), schreibe(rumpf, lokal),
 * ort, kette(), bereit(), melde(text)}`; `zeit`: `{sicht(), ppq(), laenge(), raster(), setzeSicht(sicht)}`. `dock`: mit Liste und
 * eigener Zeitachse; `waehle(nr)` wählt im Studio die Spur einer geöffneten Bahn, `name(nr)` nennt sie wie das Rack, `ablauf()`
 * öffnet den Ablauf.
 */
export function fahrtBereich(host, quelle, zeit, {dock = false, waehle: waehleSpur = null, name: rackName = null, ablauf = null} = {}) {
  const ab = new AbortController(), an = {signal: ab.signal};
  let katalog = null, bahnen = [], gewaehlt = null, letzte = null, sichtbarkeit = true, bild = 0, lauf = 0, farbStand = 0;
  /** Die Regler statt der Bahn, nach einem Klick auf „Neue Fahrt“ oder das Plus am Kopf (`'hand'`), und für welche Spur. */
  let wunsch = '', fuer = null;
  /** Die Fahrt, die beim nächsten Lesen offen sein soll, und die Zeile der Liste, die beim nächsten Zeichnen ins Bild rollt. */
  let ziel = null, holen = null;
  let punktWahl = -1, geste = null, wartet = null, stand = null, farben = null;
  /** `stueck`: Statt ihrer fährt gerade das Stück. `gehtMit`: Unter ihr geht der Klang beim Ziehen mit (`faehrtTiefpass`). */
  const z = {bahn: null, punkte: null, zug: null, hoch: null, farbe: null, ueber: undefined, ueberMitte: undefined, stueck: false, bildDa: false, nurErster: false, gehtMit: false};
  /** Zeilen der Liste je Bahn. */
  const zeilen = new Map();
  host.classList.add('fahrten'); host.dataset.dock = String(dock);
  host.style.setProperty('--fa-liste', `${LISTE_PX}px`); host.style.setProperty('--fa-skala', `${dock ? SKALA_DOCK : SKALA_ROLLE}px`);

  // Kopf: Spur | Regler, Wert, Stelle | Lampe, Fahrt davor, Kopieren, Löschen | der Weg zum Stück | Regler dieser Spur
  const oben = el('div', 'fahrten-oben'), wer = el('div', 'fahrten-wer'), was = el('div', 'fahrten-was');
  const werBild = el('span', 'fahrten-zeichen'), werName = el('b', 'fahrten-spurname'), wasBild = el('span', 'fahrten-zeichen'), wasName = el('b', 'fahrten-regler');
  const wert = el('span', 'zahlbild fahrten-wert'), stelle = el('span', 'zahlbild fahrten-stelle'), taten = el('span', 'fahrten-taten'), ziele = el('span', 'fahrten-ziele');
  const zeigeWert = zahlBild(wert), zeigeStelle = zahlBild(stelle);
  const lampe = zeichenKnopf('', '', () => schalte(z.bahn)); lampe.classList.add('fahrt-lampe');
  const kopie = zeichenKnopf('kopie', 'Diese Fahrt auf ein anderes Muster kopieren', () => kopierWahl());
  // Am Regler holt „Schleife beenden“ es zurück, hier dieser Knopf.
  const davor = zeichenKnopf('verlauf', 'Die Fahrt zurückholen, die vorher an diesem Regler stand', () => holeDavor(z.bahn));
  taten.append(lampe, davor, kopie, ziele, zeichenKnopf('weg', 'Diese Fahrt löschen', () => loesche(z.bahn))); ziele.hidden = true;
  const stueckKnopf = el('button', 'fahrten-stueck'); stueckKnopf.type = 'button'; stueckKnopf.hidden = true; stueckKnopf.title = 'Hier klingt die Fahrt aus dem Reiter „Ablauf“, nicht diese';
  stueckKnopf.append(symbol('ablauf', 14), el('span', '', 'Hier fährt das Stück')); stueckKnopf.addEventListener('click', () => ablauf?.(), an);
  const schnell = el('span', 'fahrten-schnell'), schnellBild = el('span', 'fahrten-zeichen'), schnellWort = el('span', 'fahrten-schnellwort'), tastenfeld = el('span', 'fahrten-tasten');
  schnell.setAttribute('role', 'group');
  const alle = zeichenKnopf('plus', 'Alle Regler dieser Spur', e => wahlUmschalten(wunsch ? fuer : z.bahn?.spur ?? quelle.spur(), e)); alle.setAttribute('aria-expanded', 'false');
  schnell.append(schnellBild, schnellWort, tastenfeld, alle);
  for (const e of [werBild, wasBild, schnellBild]) e.setAttribute('aria-hidden', 'true');
  wer.append(werBild, werName); was.append(wasBild, wasName, wert, stelle, taten, stueckKnopf, schnell); oben.append(wer, was);

  // Darunter: die Liste, die Bahn mit Lineal und Skala, oder an ihrem Platz alle Regler
  const mitte = el('div', 'fahrten-mitte'), liste = el('div', 'fahrten-liste'), feld = el('div', 'fahrten-feld'), wahlFeld = el('div', 'fahrten-wahl');
  liste.setAttribute('role', 'group'); liste.setAttribute('aria-label', 'Fahrten des Musters');
  wahlFeld.setAttribute('role', 'group'); wahlFeld.setAttribute('aria-label', 'Regler für eine neue Fahrt');
  const lineal = el('canvas', 'fahrten-lineal'), skala = el('canvas', 'fahrten-skala'), flaeche = el('div', 'fahrt-flaeche');
  const vorausbild = el('canvas', 'fahrt-voraus'), klangbild = el('canvas', 'fahrt-klang'), leinwand = el('canvas', 'fahrt-bild'), nadel = el('div', 'fahrt-nadel'), hand = el('canvas', 'fahrt-blase');
  const kopfLinie = el('div', 'fahrten-kopf');
  // Chance, Runde und freie LFOs klingen in jeder Runde anders; das Bild zeigt die erste.
  const durchgang = el('span', 'fahrt-durchgang', 'Durchgang 1'); durchgang.hidden = true;
  for (const e of [lineal, skala, vorausbild, klangbild, leinwand, nadel, hand, kopfLinie]) e.setAttribute('aria-hidden', 'true');
  nadel.hidden = hand.hidden = kopfLinie.hidden = true;
  const kopfLauf = laeufer(kopfLinie), nadelLage = schieber(nadel, {hoch: true}), schild = zeigerschild(hand, SCHILD_B, SCHILD_H);
  flaeche.setAttribute('role', 'group'); flaeche.tabIndex = 0; flaeche.append(vorausbild, klangbild, leinwand, durchgang, nadel, hand);
  if (dock) feld.append(lineal);
  feld.append(skala, flaeche, kopfLinie);
  // Der Weg zu einer neuen Fahrt steht am Ende der Liste und nennt die Spur, für die er gilt.
  const dazu = el('button', 'fahrten-dazu'); dazu.type = 'button'; dazu.setAttribute('aria-expanded', 'false');
  const dazuBild = el('span', 'fahrten-zeichen'), dazuName = el('span', 'fahrten-dazuname');
  dazu.append(symbol('plus', 14), el('span', '', 'Neue Fahrt'), dazuBild, dazuName);
  dazu.addEventListener('click', e => wahlUmschalten(quelle.spur(), e), an);
  const spalte = el('div', 'fahrten-spalte'); spalte.append(liste, dazu);
  if (dock) mitte.append(spalte);
  mitte.append(feld, wahlFeld);
  host.replaceChildren(oben, mitte);
  const voraus = fahrtVorausbild(vorausbild, {
    hole: (suche, wie) => fetch(`/seq-klangbild?token=${encodeURIComponent(token())}&${suche}`, wie), melde: satz => quelle.melde?.(satz),
    veraltet: (von, bis) => klang.vergiss(von, bis), da: ja => { z.bildDa = ja; zeigeDurchgang(); plane(); }, nochmal: () => frageKlang(),
  });
  const klang = fahrtKlang(klangbild, (alterMs, daten) => {
    const o = quelle.ort?.aktuell?.(); if (!o?.spielt || o.klingt !== quelle.musterId() || !Number.isFinite(o.klingtTick)) return null;
    const tick = o.klingtTick - (alterMs && alterMs / 60_000 * daten.bpm * zeit.ppq()); return tick < 0 ? tick + zeit.laenge() : tick;
  }, {gemalt: voraus.gemessen});

  const spurIn = (p, id) => p?.tracks?.find(t => t.id === id);
  /** Die Spur mit dieser Kennung; am Clubfilter steht an ihrer Stelle sein Name (`musik`). */
  const spurVon = id => spurIn(quelle.projekt(), id) ?? (clubZiel(quelle.projekt(), id) ? {id, name: CLUB_NAME, musik: true} : null);
  /** Die Nummer einer Spur im globalen Sequenzer, wie Studio und Abgriff sie zählen; `null`, wenn sie dort nicht steht. */
  const nrVon = id => { const i = quelle.projekt()?.globalSequencer?.trackIds?.indexOf(id) ?? -1; return i < 0 ? null : i; };
  const rahmen = () => ({ppq: zeit.ppq(), laengeTicks: zeit.laenge()});

  /** Namen und Grenzen der Regler. Die Route verlangt das Token. */
  let fragt = false;
  function holeKatalog() {
    if (katalog || fragt) return;
    fragt = true;
    void ladeKatalog({holen: (adresse, o) => fetch(`${adresse}?token=${encodeURIComponent(token())}`, o)})
      .then(r => { fragt = false; if (r.ok && !ab.signal.aborted) { katalog = r.katalog; lies(true); } });
  }

  /** Der Name einer Spur, wie ihn das Rack zeigt, und ihr Zeichen. */
  const spurWort = id => { const nr = nrVon(id); return (nr !== null && rackName?.(nr)) || spurVon(id)?.name || ''; };
  const geraetVon = id => spurGeraete(geraeteListe(quelle.projekt())).get(id)?.geraet;
  const spurZeichen = id => {
    const g = geraetVon(id), t = spurVon(id), klang = t?.content?.instrument?.name;
    if (t?.musik) return 'clubfilter';
    return g ? geraetBild(geraetKatalogFront(g, katalog), g.art) : seqSpurBild(t?.name ?? '', klang, !!t?.sampleName || !OHNE_TON.has(klang));
  };

  // ── Lesen ──
  function lies(erzwingen = false) {
    // Verborgen liest sie nichts; gezeigt holt `sichtbar` den Stand.
    if (!erzwingen && !sichtbarkeit) return;
    holeKatalog();
    const p = quelle.projekt(), musterId = quelle.musterId(), spur = quelle.spur();
    const marke = [p, musterId, spur, katalog];
    if (!erzwingen && stand && marke.every((x, i) => x === stand[i])) return;
    if (geste) { wartet = true; return; }
    const folgt = !stand || stand[2] !== spur;
    stand = marke;
    bahnen = bahnenVon(p, musterId, katalog, dock ? null : spur);
    if (!dock) bahnen = bahnen.filter(b => b.spur === spur);
    const gemeint = bahnen.find(b => b.id === ziel) ?? null; ziel = null;
    if (folgt || gemeint) { wunsch = ''; fuer = null; if (letzte?.spur !== spur) letzte = null; }
    if (gemeint) { holen = gemeint.id; z.hoch = null; }
    oeffne(gemeint ?? offeneBahn(bahnen, {gewaehlt, letzte, spur, folgt, fuer: stehtHier}));
    if (gemeint) fahrtMerken(gemeint);
    zeigeAlles();
    plane();
  }
  /** Die Fahrt, die im gelesenen Muster für diese Spur steht: dieselbe wie im Raster in ihrer Zeile. */
  function stehtHier(spurId, ihre = bahnen.filter(b => b.spur === spurId)) { return stehtFuer(stand[0], stand[1], spurId, ihre, !!stand[3]); }
  // Behält er anderswo einen anderen Regler dieser Spur, geht hier dieselbe Fahrt auf, die dann im Raster in ihrer Zeile steht.
  const wahlAb = beiFahrtWahl(() => { if (sichtbarkeit && z.bahn && stehtHier(z.bahn.spur) !== z.bahn) lies(true); });
  /** Macht `b` zur offenen Bahn (nur Zustand). */
  function oeffne(b) {
    if ((b?.id ?? null) !== gewaehlt) { punktWahl = -1; z.ueber = z.ueberMitte = undefined; z.zug = null; hand.hidden = true; ziele.hidden = true; }
    gewaehlt = b?.id ?? null; z.bahn = b; z.punkte = null;
    if (b) letzte = {spur: b.spur, kennung: b.kennung};
  }

  // ── DOM ──
  /** Zeigt die Regler statt der Bahn? Ohne offene Bahn immer. */
  const zeigtWahl = () => !!wunsch || !z.bahn;
  const kopfSpur = () => (zeigtWahl() ? fuer ?? z.bahn?.spur ?? quelle.spur() : z.bahn.spur);
  /** Die Spur mit dem Klang, den sie in diesem Muster hat. Er sagt, was fahren kann: Eine Kick, die nur hier gezeichnet ist, hat hier ihre Punkte. */
  const imMuster = spur => (spur?.musik ? spur : spurIn(musterSicht(quelle.projekt(), quelle.musterId()), spur?.id) ?? spur);
  function zeigeAlles() {
    const b = z.bahn, wahl = zeigtWahl(), spurId = kopfSpur(), spur = imMuster(spurVon(spurId));
    host.dataset.leer = String(!bahnen.length); host.dataset.wahl = String(wahl);
    const farbe = wahl ? (spur ? neueBahn(spur, PEGEL, 0).farbe : 'transparent') : b.farbe;
    if (host.style.getPropertyValue('--fahrt-farbe') !== farbe) { host.style.setProperty('--fahrt-farbe', farbe); host.style.setProperty('--fahrt-schein', glasFarbe(farbe)); }
    wer.hidden = !spur; if (spur) { zeichen(werBild, spurZeichen(spurId)); wort(werName, spurWort(spurId)); wer.title = werName.textContent; }
    feld.hidden = wahl; wahlFeld.hidden = !wahl; taten.hidden = wahl; wasBild.hidden = wahl;
    if (wahl) {
      // `bahnen` sind im Dock alle Fahrten des Musters: Fährt links eine andere Spur, ist das Muster nicht leer.
      wort(wasName, !spur ? 'Zuerst eine Spur wählen' : dock && !bahnen.length ? 'Noch keine Fahrt in diesem Muster. Welcher Regler soll fahren?' : `Welcher Regler von ${spurWort(spurId)} soll fahren?`);
      zeigeWert('', farben?.leise ?? '', farbStand); zeigeStelle('', farben?.leise ?? '', farbStand); wahlFuellen(spur);
    } else {
      zeichen(wasBild, b.symbol); wort(wasName, b.param.name);
      lampeStellen(lampe, b); davor.hidden = !vermerke(quelle.projekt()).vorher[b.id];
      z.nurErster = nurErsterDurchgang(quelle.projekt(), quelle.musterId(), b.spur); zeigeDurchgang();
      z.gehtMit = faehrtTiefpass(quelle.projekt(), quelle.musterId(), b);
      flaeche.setAttribute('aria-label', `Fahrt ${b.param.name} von ${spurWort(b.spur)}, ${b.punkte.length} Punkte. Pfeile wählen und ändern Punkte, Eingabe setzt einen, K wechselt die Form, Entf löscht.`);
    }
    was.dataset.an = String(wahl || b.an);
    for (const k of [alle, dazu]) k.setAttribute('aria-expanded', String(wahl));
    zeigeSchnell(spur); if (dock) zeigeListe();
  }
  function zeigeDurchgang() { const weg = !z.bildDa || !z.nurErster; if (durchgang.hidden !== weg) durchgang.hidden = weg; }
  const lampeStellen = (k, b) => {
    k.setAttribute('aria-pressed', String(b.an));
    const satz = b.an ? `Fahrt ${b.param.name} ausschalten` : `Fahrt ${b.param.name} einschalten`;
    if (k.title !== satz) { k.title = satz; k.setAttribute('aria-label', satz); }
  };
  function zeigeListe() {
    const da = new Set();
    for (const [nr, b] of bahnen.entries()) {
      da.add(b.id);
      let r = zeilen.get(b.id);
      if (!r) zeilen.set(b.id, r = baueZeile());
      if (r.roh !== b.roh || r.param !== b.param) r.mini = '';
      r.bahn = b; r.roh = b.roh; r.param = b.param;
      const offen = b.id === gewaehlt && !zeigtWahl(), name = spurWort(b.spur);
      r.wurzel.dataset.offen = String(offen); r.wurzel.dataset.an = String(b.an);
      r.oeffner.setAttribute('aria-current', String(offen));
      r.wurzel.style.setProperty('--fahrt-farbe', b.farbe); r.wurzel.style.setProperty('--fahrt-schein', glasFarbe(b.farbe));
      zeichen(r.zeichen, b.symbol, 15); wort(r.name, b.param.name); wort(r.spur, name);
      r.oeffner.title = `${b.param.name} · ${name}`;
      lampeStellen(r.lampe, b);
      if (liste.children[nr] !== r.wurzel) liste.insertBefore(r.wurzel, liste.children[nr] ?? null);
    }
    for (const [id, r] of zeilen) if (!da.has(id)) { r.wurzel.remove(); zeilen.delete(id); }
    const spur = spurVon(quelle.spur());
    dazu.disabled = !spur; dazu.hidden = !bahnen.length;
    if (spur) { zeichen(dazuBild, spurZeichen(spur.id)); wort(dazuName, spurWort(spur.id)); dazu.title = `Einen Regler von ${dazuName.textContent} fahren`; }
    dazu.style.setProperty('--fahrt-farbe', spur ? neueBahn(spur, PEGEL, 0).farbe : 'transparent');
  }
  function baueZeile() {
    const wurzel = el('div', 'fahrt-zeile'), oeffner = el('button', 'fahrt-oeffner'); oeffner.type = 'button';
    const r = {wurzel, oeffner, bahn: null, roh: null, stueck: false, mini: '', zeichen: el('span', 'fahrten-zeichen'), name: el('b', 'fahrt-name'), spur: el('span', 'fahrt-spur'),
      bild: el('canvas', 'fahrt-mini'), kopf: el('span', 'fahrt-minikopf'), wert: el('span', 'zahlbild fahrt-wert')};
    r.zeigeWert = zahlBild(r.wert, {rechts: true});
    r.lampe = zeichenKnopf('', '', () => schalte(r.bahn)); r.lampe.classList.add('fahrt-lampe');
    const namen = el('span', 'fahrt-namen'), bildfeld = el('span', 'fahrt-minifeld');
    for (const e of [r.zeichen, bildfeld]) e.setAttribute('aria-hidden', 'true');
    r.kopf.hidden = true; r.kopfLage = schieber(r.kopf); bildfeld.append(r.bild, r.kopf); namen.append(r.name, r.spur);
    oeffner.append(r.zeichen, namen, bildfeld, r.wert);
    oeffner.addEventListener('click', () => greife(r.bahn));
    wurzel.append(oeffner, r.lampe);
    return r;
  }
  liste.addEventListener('keydown', e => {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    const alleZeilen = [...liste.querySelectorAll('.fahrt-oeffner')], i = alleZeilen.indexOf(e.target);
    if (i < 0) return;
    e.preventDefault(); e.stopPropagation(); alleZeilen[klemme(i + (e.key === 'ArrowUp' ? -1 : 1), 0, alleZeilen.length - 1)].focus();
  }, an);

  // ── Zeichnen ──
  function plane() { if (!bild && sichtbarkeit) bild = requestAnimationFrame(() => { bild = 0; zeichneAlle(); }); }
  function leseFarben() {
    const s = getComputedStyle(host), f = name => s.getPropertyValue(name).trim();
    farben = {linie: f('--fa-linie'), leise: f('--fa-leise'), gitter: f('--fa-gitter'), schrift: s.fontFamily, wort: f('--schrift'), jetzt: f('--fa-jetzt'),
      schild: {font: `${s.fontSize} ${s.fontFamily}`, grund: f('--blase'), farbe: f('--schrift'), leise: f('--gedaempft'), stand: farbStand},
      glas: {klang: farbWerte(f('--fg-klang')) ?? [216, 210, 195], jetzt: f('--fg-jetzt'), leise: f('--fg-leise'), gitter: f('--fg-gitter'), fein: f('--fg-gitter-fein')}};
  }
  /** Die Farbe eines Elements als CSS-Text und als Zahlen; gelesen wird nur nach einem Wechsel von Thema oder Spur. */
  function farbeVon(merk, element, quelleFarbe) {
    if (merk.farbe?.stand === farbStand && merk.farbe.quelle === quelleFarbe) return merk.farbe;
    const css = getComputedStyle(element).color;
    return (merk.farbe = {stand: farbStand, quelle: quelleFarbe, css, rgb: farbWerte(css) ?? [160, 170, 180]});
  }
  function zeichneAlle() {
    const s = zeit.sicht();
    if (!s || !(s.breite > 0)) return;
    if (!farben) leseFarben();
    if (holen) { zeilen.get(holen)?.wurzel.scrollIntoView?.({block: 'nearest'}); holen = null; }
    frageKlang();
    if (!zeigtWahl()) { if (dock) zeichneLineal(s); zeichneBahn(s); }
    for (const r of zeilen.values()) zeichneMini(r);
    setzeLauf();
  }
  /** Bestellt das Klangbild der offenen Bahn. Gerechnet wird der gesicherte Stand, und erst, wenn keine Hand mehr zieht. */
  function frageKlang() {
    const b = sichtbarkeit && !zeigtWahl() ? z.bahn : null, stand = b && !spurVon(b.spur)?.musik ? quelle.stand?.() : null;
    voraus.frage(stand?.revision ? {projekt: stand.name, revision: stand.revision, muster: quelle.musterId(), spur: b.spur, ruht: !geste && !z.zug && !quelle.offen?.(),
      ecke: z.gehtMit ? {bahn: b.id, hoehe: t => stelleVon(b.param, hoertBei(b, t)), oktaven: Math.log2(b.param.max / b.param.min)} : null} : null);
  }
  const groesse = (leinwand, breite, hoch, dpr) => {
    const w = Math.max(1, Math.round(breite * dpr)), h = Math.max(1, Math.round(hoch * dpr));
    if (leinwand.width !== w || leinwand.height !== h) { leinwand.width = w; leinwand.height = h; leinwand.style.width = `${breite}px`; leinwand.style.height = `${hoch}px`; }
    const ctx = leinwand.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.clearRect(0, 0, breite, hoch);
    return ctx;
  };
  /** Takt- und Schlaglinien; `mal(x, istTakt, nummer)` je Linie im Ausschnitt. */
  function zeitlinien(s, mal) {
    const ppq = zeit.ppq(), g = feldTakte(s.taktPx), schlaege = s.taktPx >= 88, weite = schlaege ? ppq : g * 4 * ppq, px = pxJeTick(s, ppq), dpr = globalThis.devicePixelRatio || 1;
    for (let t = Math.ceil(s.tick / weite) * weite; t < zeit.laenge(); t += weite) {
      const x = (t - s.tick) * px;
      if (x > s.breite) break;
      mal(Math.round(x * dpr) / dpr, t % (g * 4 * ppq) === 0, t / (4 * ppq) + 1);
    }
  }
  const LINEAL_H = 18;
  /** Woran Lineal und Skala hängen, wie sie gemalt stehen: Ihre Zahlen zu setzen kostet mehr als die Kurve, und beim Ziehen bleiben sie. */
  let linealStand = '', skalaStand = null;
  function zeichneLineal(s) {
    const dpr = globalThis.devicePixelRatio || 1, marke = `${s.tick}|${s.taktPx}|${s.breite}|${zeit.laenge()}|${dpr}|${farbStand}`;
    if (marke === linealStand) return;
    linealStand = marke;
    const hoch = LINEAL_H, c = groesse(lineal, s.breite, hoch, dpr);
    c.font = `11px ${farben.schrift}`; c.textBaseline = 'alphabetic';
    zeitlinien(s, (x, takt, nr) => {
      c.fillStyle = takt ? farben.linie : farben.leise; c.globalAlpha = takt ? 0.8 : 0.45;
      c.fillRect(x, hoch - (takt ? 9 : 5), 1, takt ? 9 : 5);
      if (takt) { c.globalAlpha = 1; c.fillStyle = farben.leise; c.fillText(String(nr), x + 4, hoch - 5); }
    });
    c.globalAlpha = 1;
  }
  const hoeheZuY = (h, hoch) => hoch - RAND_UNTEN - h * (hoch - RAND_OBEN - RAND_UNTEN);
  const yZuHoehe = (y, hoch) => klemme((hoch - RAND_UNTEN - y) / (hoch - RAND_OBEN - RAND_UNTEN), 0, 1);
  /** Die Frequenz auf der Höhe `y` der großen Bahn, außerhalb der Skala `null`. */
  function hzBei(p, hoch) {
    const eigen = p.einheit === 'Hz' && p.max > 1000;
    return y => {
      const h = (hoch - RAND_UNTEN - y) / (hoch - RAND_OBEN - RAND_UNTEN);
      if (h < 0 || h > 1) return null;
      return eigen ? wertVon(p, h) : 20 * 1000 ** h;
    };
  }

  /** Das kleine Bild der Liste: dieselbe Kurve auf derselben Knopfstellung wie die große Bahn, über das ganze Muster. */
  function zeichneMini(r) {
    const b = r.bahn, an = b.an && !r.stueck, laenge = zeit.laenge(), farbe = farbeVon(r, r.bild, b.farbe), marke = `${farbStand}|${laenge}|${an}|${b.farbe}`;
    if (r.mini === marke) return;
    r.mini = marke;
    const c = groesse(r.bild, MINI_B, MINI_H, globalThis.devicePixelRatio || 1);
    if (!b.punkte.length) return;
    const y = x => MINI_H - 2 - stelleVon(b.param, hoertBei(b, x / MINI_B * laenge)) * (MINI_H - 4), linie = new Path2D();
    for (let x = 0; x <= MINI_B; x += 0.5) { if (x) linie.lineTo(x, y(x)); else linie.moveTo(0, y(0)); }
    const grund = new Path2D(); grund.addPath(linie); grund.lineTo(MINI_B, MINI_H); grund.lineTo(0, MINI_H); grund.closePath();
    c.globalAlpha = an ? 0.22 : 0.1; c.fillStyle = farbe.css; c.fill(grund);
    c.globalAlpha = an ? 1 : 0.45; c.strokeStyle = farbe.css; c.lineWidth = 1.25; c.lineJoin = 'round'; c.stroke(linie); c.globalAlpha = 1;
  }
  /** Die Skala neben der Bahn; dieselben Stellen ziehen als feine Linien durch die Bahn. */
  function zeichneSkala(p, hoch, dpr) {
    if (skalaStand?.p === p && skalaStand.hoch === hoch && skalaStand.dpr === dpr && skalaStand.farben === farbStand) return skalaStand.stellen;
    const breite = dock ? SKALA_DOCK : SKALA_ROLLE, c = groesse(skala, breite, hoch, dpr), stellen = [];
    skalaStand = {p, hoch, dpr, farben: farbStand, stellen};
    c.font = `11px ${farben.schrift}`; c.textBaseline = 'middle'; c.textAlign = 'right';
    let letzt = Infinity;
    for (const [w, name] of skalaVon(p)) {
      const y = Math.round(hoeheZuY(stelleVon(p, w), hoch) * dpr) / dpr;
      if (Math.abs(y - letzt) < 13) continue;
      letzt = y; stellen.push(y);
      c.fillStyle = farben.gitter; c.fillRect(breite - 4, y, 4, 1);
      c.fillStyle = farben.leise; c.fillText(name, breite - 8, klemme(y, 6, hoch - 6), breite - 12);
    }
    return stellen;
  }

  /** Sagt dem Raster, wie weit die Hand die Kurve gezogen hat. Abmelden darf sie nur, wer sie gemeldet hat: Unter der Rolle liegt dieselbe Bahn. */
  let handGemeldet = false;
  function meldeHand(b) {
    const zieht = !!b && !!geste?.bewegt;
    if (zieht || handGemeldet) fahrtUnterHand(zieht ? {id: b.id, punkte: z.punkte ?? b.punkte, strich: z.zug} : null);
    handGemeldet = zieht;
  }
  function zeichneBahn(s) {
    const b = z.bahn, breite = s.breite, hoch = z.hoch ||= flaeche.clientHeight;
    meldeHand(b);
    if (!b || !(hoch > 0)) return;
    const fuehrt = b.an && !z.stueck;
    const dpr = globalThis.devicePixelRatio || 1, ctx = groesse(leinwand, breite, hoch, dpr), farbe = farbeVon(z, flaeche, b.farbe), f = farben.glas;
    const ppq = zeit.ppq(), laenge = zeit.laenge(), px = pxJeTick(s, ppq), punkte = z.punkte ?? b.punkte, p = b.param;
    const ende = Math.min(breite, xAusTick(s, ppq, laenge));
    zeitlinien(s, (x, takt) => { ctx.fillStyle = takt ? f.gitter : f.fein; ctx.fillRect(x, 0, 1, hoch); });
    klang.stelle({name: `${quelle.musterId()}|${b.id}`, breite, hoch, dpr, tick: s.tick, px, hz: hzBei(p, hoch), rgb: f.klang,
      pegel: b.pegel ? db => hoeheZuY(stelleVon(PEGEL, klemme(db, -60, 0)), hoch) : null,
      ecke: b.kennung === ECKE ? hz => hoeheZuY(stelleVon(p, hz), hoch) : null});
    const eigen = p.einheit === 'Hz' && p.max > 1000;
    voraus.stelle({name: `${quelle.musterId()}|${b.id}`, breite, hoch, dpr, tick: s.tick, px, laenge, rgb: farbe.rgb,
      ton: eigen && p.kurve !== 'log' ? null : {oben: RAND_OBEN, unten: hoch - RAND_UNTEN, tief: eigen ? p.min : 20, hoch: eigen ? p.max : 20_000},
      pegel: b.pegel ? db => hoeheZuY(stelleVon(PEGEL, klemme(db, -60, 0)), hoch) : null});
    voraus.folge(!z.gehtMit || !punkte.length ? null : t => {
      const h = stelleVon(p, hoertBei(b, t, punkte)), h0 = z.zug ? zugHoehe(z.zug, t) : null;
      return h0 === null ? h : h + (h0 - h) * (1 - z.zug.misch);
    }, b.id);
    ctx.fillStyle = f.fein;
    for (const y of zeichneSkala(p, hoch, dpr)) ctx.fillRect(0, y, ende, 1);
    if (ende < breite) { ctx.fillStyle = f.fein; ctx.fillRect(ende, 0, breite - ende, hoch); }
    if (!punkte.length) return;
    const y = t => hoeheZuY(stelleVon(p, hoertBei(b, t, punkte)), hoch);
    // Die Kurve je Bildpunkt aus derselben Formel wie die Engine, mit den Punkten selbst als Stützen.
    const linie = [];
    const t1 = s.tick + ende / px;
    let k = punkte.findIndex(q => q.t > s.tick); if (k < 0) k = punkte.length;
    linie.push([0, y(s.tick)]);
    for (let x = 0; x <= ende; x += 2) {
      const t = s.tick + x / px;
      while (k < punkte.length && punkte[k].t <= Math.min(t, t1)) {
        const q = punkte[k], qx = xAusTick(s, ppq, q.t), qy = hoeheZuY(stelleVon(p, q.w), hoch);
        const vorher = k > 0 ? punkte[k - 1].kurve === 'gehalten' ? punkte[k - 1].w : null : b.davor ?? null;
        if (vorher !== null) linie.push([qx, hoeheZuY(stelleVon(p, vorher), hoch)]);
        linie.push([qx, qy]); k++;
      }
      linie.push([x, y(t)]);
    }
    // Der gezeichnete Zug liegt roh über der alten Kurve, solange die Hand malt, und gleitet danach in seine Form.
    if (z.zug) for (const q of linie) {
      const h0 = zugHoehe(z.zug, s.tick + q[0] / px);
      if (h0 !== null) q[1] = z.zug.misch < 1 ? q[1] + (hoeheZuY(h0, hoch) - q[1]) * (1 - z.zug.misch) : q[1];
    }
    const pfad = new Path2D(), grund = new Path2D();
    linie.forEach(([x, yy], i) => { if (i) pfad.lineTo(x, yy); else pfad.moveTo(x, yy); });
    grund.addPath(pfad); grund.lineTo(ende, hoch); grund.lineTo(0, hoch); grund.closePath();
    ctx.lineJoin = 'round';
    // Steht der Klang darunter, braucht die Kurve keine Fläche: Sie läge wie ein Schleier auf den Pausen.
    if (fuehrt && !z.bildDa) { ctx.globalAlpha = 0.12; ctx.fillStyle = farbe.css; ctx.fill(grund); }
    ctx.globalAlpha = 1; ctx.strokeStyle = 'rgba(16, 16, 14, 0.5)'; ctx.lineWidth = SAUM_PX; ctx.stroke(pfad);
    ctx.globalAlpha = fuehrt ? 1 : 0.55;
    ctx.strokeStyle = z.zug || geste ? f.jetzt : fuehrt ? farbe.css : f.leise;
    ctx.lineWidth = 1.5; ctx.stroke(pfad);
    ctx.globalAlpha = 1;
    if (b.fest || z.zug) return;
    for (const g of griffeHier(punkte, s, hoch)) {
      if (g.x < -8 || g.x > breite + 8) continue;
      const wahl = g.mit.includes(punktWahl), heiss = g.mit.includes(z.ueber);
      ctx.beginPath(); ctx.arc(g.x, g.y, wahl || heiss ? 4 : g.raum < 14 ? 2 : 3, 0, 2 * Math.PI);
      ctx.fillStyle = heiss ? f.jetzt : wahl ? `rgb(${f.klang.join()})` : fuehrt ? farbe.css : f.leise; ctx.fill();
    }
    zeichneWerte(ctx, b, punkte, s, hoch);
    // Der Knoten in der Mitte einer Strecke wechselt ihre Form; ein Wert, der nur springt, hat keine.
    if (b.haelt || stufenVon(p)) return;
    for (let i = 0; i + 1 < punkte.length; i++) {
      const tm = (punkte[i].t + punkte[i + 1].t) / 2, mx = xAusTick(s, ppq, tm);
      if ((punkte[i + 1].t - punkte[i].t) * px < 44 || mx < 0 || mx > breite) continue;
      const hier = z.ueberMitte === i;
      ctx.beginPath(); ctx.arc(mx, y(tm), hier ? 3.5 : 1.75, 0, 2 * Math.PI);
      ctx.globalAlpha = hier ? 1 : 0.6; ctx.fillStyle = hier ? f.jetzt : farbe.css; ctx.fill(); ctx.globalAlpha = 1;
    }
  }
  /** Der Wert an jedem Punkt, der Platz dafür hat: über ihm, am oberen Rand darunter, an den Seiten nach innen. */
  function zeichneWerte(ctx, b, punkte, s, hoch) {
    ctx.font = `11px ${farben.schrift}`; ctx.textAlign = 'left'; ctx.textBaseline = 'alphabetic'; ctx.lineJoin = 'round'; ctx.lineWidth = 3;
    ctx.strokeStyle = 'rgba(16, 16, 14, 0.7)'; ctx.fillStyle = `rgb(${farben.glas.klang.join()})`;
    let frei = -Infinity;
    for (const g of griffeHier(punkte, s, hoch)) {
      if (g.x < 0 || g.x > s.breite) continue;
      const satz = text(b.param, punkte[g.i].w), weit = ctx.measureText(satz).width, x = klemme(g.x - weit / 2, 3, s.breite - weit - 3);
      if (x < frei) continue;
      const y = g.y - 9 < 11 ? g.y + 18 : g.y - 9;
      ctx.strokeText(satz, x, y); ctx.fillText(satz, x, y);
      frei = x + weit + 14;
    }
  }
  /** Die Griffe der offenen Bahn im Ausschnitt `s`. */
  const griffeHier = (punkte, s, hoch) => griffe(punkte, t => xAusTick(s, zeit.ppq(), t), w => hoeheZuY(stelleVon(z.bahn.param, w), hoch), {wahl: punktWahl});

  // ── Lauf: der Abspielkopf mit einer Nadel auf dem gehörten Wert, am Kopf dieselbe Zahl ──
  let zahlZeit = 0;
  /** Fährt gerade das Stück diesen Regler, sein Wert; sonst `null`. */
  function stueckWert(b, tick) {
    const f = tick === null ? null : kettenfahrt(quelle.projekt(), b.spur, b.kennung, quelle.kette?.());
    return f && fahrtWertBei(f.bahn, null, f.tick);
  }
  function setzeLauf(jetzt = 0) {
    const o = quelle.ort?.aktuell?.();
    let s = zeit.sicht();
    const tick = o?.spielt && o.klingt === quelle.musterId() && Number.isFinite(o.klingtTick) ? o.klingtTick : null;
    // Vergrößert blättert die Zeitachse mit dem Kopf um; solange die Hand zeichnet, bleibt sie stehen.
    if (dock && s && tick !== null && !geste) {
      const lage = xAusTick(s, zeit.ppq(), tick), weite = s.breite / pxJeTick(s, zeit.ppq());
      if ((lage < 0 || lage > s.breite) && weite < zeit.laenge()) {
        zeit.setzeSicht(klemmeSicht({...s, tick: Math.floor(tick / weite) * weite}, rahmen()));
        s = zeit.sicht(); plane();
      }
    }
    const b = zeigtWahl() ? null : z.bahn;
    const x = tick === null || !s ? NaN : xAusTick(s, zeit.ppq(), tick), da = !!b && x >= 0 && x <= (s?.breite ?? 0);
    if (kopfLinie.hidden === da) kopfLinie.hidden = !da;
    const laeuft = String(tick !== null), gewendet = host.dataset.lauf !== laeuft;
    if (gewendet) { host.dataset.lauf = laeuft; if (tick === null) voraus.halt(); }
    if (da) kopfLauf.setze(x); else kopfLauf.halte();
    const zahlen = gewendet || jetzt - zahlZeit > 80 || jetzt === 0, wo = Number.isFinite(o?.tick) ? o.tick : 0;
    if (zahlen && !farben) leseFarben();
    const stueck = b ? stueckWert(b, tick) : null;
    if (z.stueck !== (stueck !== null)) { z.stueck = stueck !== null; stueckKnopf.hidden = !z.stueck; plane(); }
    if (b) {
      const zeigt = da && (b.an || z.stueck) && !z.zug, punkte = z.punkte ?? b.punkte;
      if (nadel.hidden === zeigt) nadel.hidden = !zeigt;
      if (zeigt) nadelLage(x, hoeheZuY(stelleVon(b.param, stueck ?? hoertBei(b, tick, punkte)), z.hoch ||= flaeche.clientHeight));
      if (zahlen) { const k = kopfWert(b, {klingt: tick, stelle: wo, punkt: punktWahl, punkte}); zeigeKopfwert(b, z.stueck ? {...k, w: stueck} : k); }
    }
    if (!zahlen) return !!o?.spielt;
    zahlZeit = jetzt;
    // Die Liste folgt im selben Takt wie die Zahl am Kopf: Ein kleines Bild ist 64 px breit, ein Muster viele Sekunden lang.
    const laenge = zeit.laenge(), weit = tick === null ? 0 : klemme(tick / laenge, 0, 1) * MINI_B;
    for (const r of zeilen.values()) {
      if (r.kopf.hidden !== (tick === null)) r.kopf.hidden = tick === null;
      if (tick !== null) r.kopfLage(weit);
      const vomStueck = stueckWert(r.bahn, tick), w = vomStueck ?? hoertBei(r.bahn, tick ?? wo);
      if (r.stueck !== (vomStueck !== null)) { r.stueck = vomStueck !== null; zeichneMini(r); }
      r.zeigeWert(w === null ? '' : text(r.bahn.param, w), r.bahn.an || r.stueck ? farben.wort : farben.leise, farbStand);
    }
    return !!o?.spielt;
  }
  function zeigeKopfwert(b, k) {
    zeigeWert(k.w === null ? '' : text(b.param, k.w), !b.an && !z.stueck ? farben.leise : host.dataset.lauf === 'true' ? farben.jetzt : farben.wort, farbStand);
    zeigeStelle(k.art === 'punkt' ? `Punkt ${punktWahl + 1} · ${stelleText(k.t)}` : stelleText(k.t), farben.leise, farbStand);
  }
  function laufe(jetzt) {
    lauf = 0;
    if (!sichtbarkeit || ab.signal.aborted) { klang.hoere(null); return; }
    const spielt = setzeLauf(jetzt), b = spielt && !zeigtWahl() ? z.bahn : null;
    klang.hoere(b ? abgriffVonSpur(quelle.projekt(), b.spur) : null);
    if (spielt) lauf = requestAnimationFrame(laufe);
  }
  const ortAb = quelle.ort?.abonniere?.(() => { if (!lauf && sichtbarkeit) lauf = requestAnimationFrame(laufe); lies(); });

  // ── Schreiben ──
  const schreibe = (rumpf, satz) => fahrtSchreiben(quelle, rumpf, satz, lies);
  /** Neue Punkte für eine Bahn. Eine Fahrtschleife ist danach eine gewöhnliche Fahrt (`fahrt-tat.js`): Am Regler verschwinden Kreis und Länge.
   * Woran er malt, das bleibt offen, auch wenn sich eben eine Schleife an einem anderen Regler dieser Spur gesichert hat. */
  function setzePunkte(b, punkte, satz) {
    fahrtMerken(b);
    return schreibe({muster: quelle.musterId(), setzen: [bahnDatensatz(b, punkte)], weg: []},
      vermerke(quelle.projekt()).laengen[b.id] ? `${satz} · aus der Schleife ist eine gewöhnliche Fahrt geworden` : satz);
  }
  function holeDavor(b) {
    const rumpf = schleifenBeenden(quelle.projekt(), quelle.musterId(), [b.id], fahrtKennung);
    if (rumpf) void schreibe(rumpf, `Fahrt ${b.param.name}: Die von vorher ist wieder da`);
  }
  const schalte = b => schreibe({muster: quelle.musterId(), setzen: [bahnDatensatz(b, b.punkte, {an: !b.an})], weg: []},
    `Fahrt ${b.param.name} ${b.an ? 'aus' : 'an'}`);
  const loesche = b => schreibe({muster: quelle.musterId(), setzen: [], weg: [b.id]}, `Fahrt ${b.param.name} gelöscht · Zurück holt sie wieder`);
  /** Öffnet eine Bahn, weil er sie meint: Ab jetzt steht sie auch im Raster für ihre Spur. */
  function waehle(id) {
    const b = bahnen.find(x => x.id === id);
    if (!b) return;
    if (gewaehlt !== id || wunsch) { wunsch = ''; fuer = null; oeffne(b); z.hoch = null; holen = id; zeigeAlles(); plane(); }
    fahrtMerken(b);
  }
  /** Eine Bahn öffnen heißt im Dock auch: Ihre Spur ist die gewählte. */
  function greife(b) {
    waehle(b.id);
    const nr = dock ? nrVon(b.spur) : null;
    if (nr !== null && b.spur !== quelle.spur()) waehleSpur?.(nr);
  }

  /** Die Nummern der Muster neben dem Knopf „Kopieren“; ein Klick kopiert dorthin. */
  function kopierWahl() {
    if (!ziele.hidden) { ziele.hidden = true; return; }
    const hier = quelle.musterId(), b = z.bahn;
    ziele.replaceChildren(...quelle.muster().map(m => {
      const k = el('button', 'fahrt-ziel', String(m.nr)); k.type = 'button'; k.disabled = m.id === hier;
      k.title = m.id === hier ? 'Dieses Muster' : `Auf Muster ${m.nr} kopieren`;
      k.addEventListener('click', e => { e.stopPropagation(); ziele.hidden = true;
        const rumpf = kopieFuer(quelle.projekt(), b, m.id, m.laenge);
        if (rumpf) void schreibe(rumpf, `Fahrt ${b.param.name} auf Muster ${m.nr} kopiert`);
        else quelle.melde?.(`Muster ${m.nr} ist zu kurz: Diese Fahrt beginnt erst dahinter`); });
      return k;
    }));
    ziele.hidden = false; ziele.querySelector('button:not(:disabled)')?.focus({preventScroll: true});
  }

  // ── Reglerwahl: am Kopf die wichtigsten der Spur, hinter „Neue Fahrt“ alle ──
  const plan = spur => planVon(spur.content?.instrument?.name, familieVon(spur) === 'stimme' ? 'choir' : geraetVon(spur.id)?.art);
  const eigene = spur => (spur.musik ? Object.values(CLUB_REGLER) : [PEGEL, ...mitWirkung(fahrbareRegler(katalog, spur), plan(spur))]);
  /** Die Regler, die an dieser Spur fahren können, in Gruppen: `{name, symbol, spur, regler: [{p, wort}]}`. Der Pegel steht vorn, ohne
   *  Überschrift; ohne Gerät mit Gruppen stehen die Regler des Klangs dabei. `breit` geht über die ganze Fläche. */
  function gruppenDer(spur) {
    const p = quelle.projekt(), [erster, ...rest] = eigene(spur).map(x => ({p: x, wort: x.name})), nach = spur.musik ? null : plan(spur);
    if (spur.musik || !nach) return [{name: '', spur, regler: [erster, ...rest], breit: true}, ...(spur.musik ? [] : weitere(spur, p))];
    const jeRegler = new Map(rest.map(r => [r.p.id, r]));
    // Unter „Filterhülle“ genügt „Anstieg“; „Filter · Anstieg“ heißt der Regler nur, wo die Überschrift fehlt.
    const eigen = nachGruppen(rest.map(r => r.p), nach).map(g => ({...g, spur, regler: g.regler.map(x => ({...jeRegler.get(x.id), wort: x.name.replace(/^.* · /, '')}))}));
    return [{name: '', spur, regler: [erster]}, ...eigen, ...weitere(spur, p)];
  }
  /** Was hinter dem Klang kommt: je Effekt eine Gruppe, im Dock der Clubfilter. */
  function weitere(spur, p) {
    const gruppen = [];
    const effekte = spur.channel?.effects ?? [], oft = art => effekte.filter(e => e.kind === art).length > 1;
    for (const [i, e] of effekte.entries()) {
      const regler = (effektParameter(e.kind) ?? []).map(d => ({p: fxParam(p, spur.id, {effektId: e.id, feld: d.feld}), wort: d.wort})).filter(x => x.p);
      if (regler.length) gruppen.push({name: oft(e.kind) ? `${effektName(e.kind)} (${i + 1}. Effekt)` : effektName(e.kind), symbol: FX_BILD[e.kind] ?? 'fx', spur, regler});
    }
    // Unter der Rolle stehen nur die Fahrten ihrer Spur: Der Clubfilter wäre dort angelegt und nicht zu sehen.
    const musik = dock ? spurVon(clubKennung(p, quelle.adresse?.())) : null;
    if (musik) gruppen.push({name: `${CLUB_NAME}, über alles außer der Kick`, symbol: 'clubfilter', spur: musik, regler: eigene(musik).map(x => ({p: x, wort: x.name})), breit: true});
    return gruppen;
  }
  const rang = p => { const i = RANG.indexOf(reglerSymbol(p)); return i < 0 ? 99 : i; };
  function zeigeSchnell(spur) {
    // Solange alle Regler zu sehen sind, bleibt nur der Weg zurück zur Bahn.
    const wahl = zeigtWahl(), name = spur ? spurWort(spur.id) : '', satz = wahl ? 'Zurück zur Fahrt' : `Alle Regler von ${name}`;
    schnell.hidden = !spur || (wahl && !z.bahn); schnellBild.hidden = schnellWort.hidden = wahl;
    if (alle.title !== satz) { alle.title = satz; alle.setAttribute('aria-label', satz); }
    if (schnell.hidden || wahl) { tastenfeld.replaceChildren(); return; }
    zeichen(schnellBild, spurZeichen(spur.id)); wort(schnellWort, name); schnell.setAttribute('aria-label', `Regler von ${name} fahren`);
    // Jedes Zeichen einmal: Zwei gleiche Tasten nebeneinander könnte niemand unterscheiden.
    const jeZeichen = new Map();
    for (const p of [...eigene(spur)].sort((a, b) => rang(a) - rang(b))) if (!jeZeichen.has(reglerSymbol(p))) jeZeichen.set(reglerSymbol(p), p);
    const da = new Map(bahnen.filter(b => b.spur === spur.id).map(b => [b.kennung, b]));
    tastenfeld.replaceChildren(...[...jeZeichen.values()].slice(0, SCHNELL).map(p => {
      const b = da.get(p.id), k = zeichenKnopf(reglerSymbol(p), `${p.name}\n${b ? 'Zur Fahrt von' : 'Neue Fahrt auf'} ${name}`, () => (b ? zeigeBahn(b.id) : fahre(spur, p)));
      k.setAttribute('aria-pressed', String(!!b)); k.dataset.offen = String(b?.id === gewaehlt);
      return k;
    }));
  }
  function zeigeBahn(id) { waehle(id); flaeche.focus({preventScroll: true}); }
  /** Legt eine Fahrt an: eine gerade Linie auf dem Wert, den der Regler in diesem Muster hat, nicht auf dem Grundklang der Spur. */
  function fahre(spur, p, jetzt = null) {
    const da = spurWert(musterSicht(quelle.projekt(), quelle.musterId()), spur.id, p.id), w = jetzt ?? (p.id === 'pegelDb' ? klemme(da ?? 0, -60, 0) : da ?? p.vorgabe ?? p.min);
    const b = neueBahn(spur, p, w);
    ziel = b.id; punktWahl = -1; wunsch = ''; fuer = null;
    void schreibe({muster: quelle.musterId(), setzen: [bahnDatensatz(b, b.punkte)], weg: []}, `Fahrt ${p.name}: in die Bahn malen`);
    zeigeBahn(b.id);
  }
  /** „Neue Fahrt“ zeigt die Regler einer Spur am Platz der Bahn; ein zweiter Klick bringt die Bahn zurück. */
  function wahlUmschalten(spurId, e) {
    if (wunsch && fuer === spurId && z.bahn) { wunsch = ''; fuer = null; } else { wunsch = 'hand'; fuer = spurId; }
    z.hoch = null; zeigeAlles(); plane();
    if (zeigtWahl() && e?.detail === 0) wahlFeld.querySelector('button')?.focus();
  }
  function wahlFuellen(spur) {
    if (!spur) { wahlFeld.replaceChildren(); return; }
    const da = new Map(bahnen.map(b => [`${b.spur}|${b.kennung}`, b])), klang = musterSicht(quelle.projekt(), quelle.musterId());
    const block = g => {
      const kasten = el('div', 'fahrt-block');
      if (g.breit) kasten.dataset.breit = '';
      if (g.name) {
        const kopf = el('span', 'fahrt-gruppe'); kopf.append(...(g.symbol ? [symbol(g.symbol, 14)] : []), el('span', '', g.name));
        kasten.setAttribute('role', 'group'); kasten.setAttribute('aria-label', g.name); kasten.append(kopf);
      }
      kasten.append(...g.regler.map(({p, wort: name}) => {
        const k = el('button', 'fahrt-regler'), b = da.get(`${g.spur.id}|${p.id}`); k.type = 'button';
        // Unter einer Überschrift mit Zeichen steht das Wort allein; ein Zeichen davor heißt dort: Dieser fährt schon.
        if (!g.symbol || b) k.append(symbol(g.symbol ? 'kurve' : reglerSymbol(p), 14));
        k.append(el('span', '', name));
        // Wo der Regler heute steht: seine Stellung als Strich, sein Wert als Zahl. Auf diesem Wert beginnt eine neue Fahrt.
        const w = spurWert(klang, g.spur.id, p.id) ?? p.vorgabe;
        if (Number.isFinite(w)) { k.style.setProperty('--stellung', String(stelleVon(p, w))); k.append(el('span', 'fahrt-heute', text(p, w))); }
        k.title = b ? `${p.name}: zur Fahrt` : `${p.name} fahren`; k.setAttribute('aria-pressed', String(!!b));
        k.addEventListener('click', () => { if (b) zeigeBahn(b.id); else fahre(g.spur, p); });
        return k;
      }));
      return kasten;
    };
    // Schmale Gruppen fließen in Spalten, breite stehen davor und dahinter über die ganze Fläche.
    const teile = [], spalten = el('div', 'fahrt-spalten');
    for (const g of gruppenDer(spur)) {
      if (g.breit) teile.push(block(g)); else { spalten.append(block(g)); if (!teile.includes(spalten)) teile.push(spalten); }
    }
    wahlFeld.replaceChildren(...teile);
  }
  wahlFeld.addEventListener('keydown', e => { if (e.key === 'Escape' && z.bahn) { e.preventDefault(); e.stopPropagation(); wahlUmschalten(fuer); flaeche.focus({preventScroll: true}); } }, an);
  host.addEventListener('pointerdown', e => { if (!ziele.hidden && !taten.contains(e.target)) ziele.hidden = true; }, {signal: ab.signal, capture: true});

  // ── Gesten ──
  function zugHoehe(zug, t) {
    if (t < zug.t0 || t > zug.t1 || !zug.h.length) return null;
    const i = (t - zug.t0) / Math.max(1e-9, zug.t1 - zug.t0) * (zug.h.length - 1), a = Math.floor(i), b = Math.min(zug.h.length - 1, a + 1);
    return zug.h[a] + (zug.h[b] - zug.h[a]) * (i - a);
  }
  const stelleText = t => { const v = t / zeit.ppq(); return `Takt ${Math.floor(v / 4) + 1}.${Math.floor(v % 4) + 1}`; };
  /** Wert und Stelle neben dem Zeiger, beim Zeigen wie beim Ziehen. */
  function zeigeHand(x, y, w, zusatz) {
    if (!farben) leseFarben();
    const links = x > zeit.sicht().breite - 150;
    schild(Math.round(x + (links ? -14 : 14)), Math.round(klemme(y - 30, 2, (z.hoch ?? 80) - 26)), w === null ? '' : text(z.bahn.param, w), zusatz, farben.schild, links);
    if (hand.hidden) hand.hidden = false;
  }
  /** Was unter dem Zeiger liegt: ein Griff (`punkt`, und wer mit ihm dort liegt: `mit`), der Knoten einer Strecke (`mitte`) oder nichts. */
  function treffer(x, y) {
    const s = zeit.sicht(), b = z.bahn, hoch = flaeche.clientHeight, lage = t => xAusTick(s, zeit.ppq(), t);
    if (!s || !b || b.fest) return {};
    let best = null, d = 11;
    for (const g of griffeHier(b.punkte, s, hoch)) { const a = Math.hypot(x - g.x, y - g.y); if (a < d) { d = a; best = g; } }
    if (best) return {punkt: best.i, mit: best.mit};
    if (b.haelt || stufenVon(b.param)) return {};
    for (let i = 0; i + 1 < b.punkte.length; i++) {
      if (lage(b.punkte[i + 1].t) - lage(b.punkte[i].t) < 44) continue;
      const tm = (b.punkte[i].t + b.punkte[i + 1].t) / 2;
      if (Math.hypot(x - lage(tm), y - hoeheZuY(stelleVon(b.param, hoertBei(b, tm)), hoch)) < 9) return {mitte: i};
    }
    return {};
  }
  /** Wer mit dem gewählten Punkt auf einem Griff liegt; für die Tasten. */
  const mitWahl = () => { const s = zeit.sicht(); return (s && griffeHier(z.bahn.punkte, s, z.hoch ||= flaeche.clientHeight).find(g => g.mit.includes(punktWahl))?.mit) ?? [punktWahl]; };
  const voll = () => quelle.melde?.(`Eine Fahrt trägt höchstens ${PUNKTE_MAX} Punkte`);
  {
    const f = flaeche;
    const ort = e => { const r = f.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
    const rasten = (t, frei) => { const r = frei ? 0 : zeit.raster(); return klemme(r ? Math.round(t / r) * r : Math.round(t), 0, zeit.laenge() - 1); };
    f.addEventListener('pointerdown', e => {
      if (e.button !== 0 || e.target.closest('button') || geste) return;
      e.preventDefault(); f.focus({preventScroll: true});
      if (!z.bahn || z.bahn.fest || !quelle.bereit()) return;
      const [x, y] = ort(e), b = z.bahn, tr = treffer(x, y), s = zeit.sicht(), ppq = zeit.ppq();
      if (tr.mitte !== undefined) {
        const kurve = naechsteKurve(b.punkte[tr.mitte].kurve);
        void setzePunkte(b, b.punkte.map((q, i) => (i === tr.mitte ? {...q, kurve} : q)), `Strecke ${KURVEN_NAMEN[kurve]}`);
        return;
      }
      if (e.detail === 2 && tr.punkt !== undefined && performance.now() - (z.neuSeit ?? -1e9) > 600) { loeschePunkte(tr.mit); return; }
      try { f.setPointerCapture(e.pointerId); } catch { /* Zeiger schon fort */ }
      const c = new AbortController(), hoch = z.hoch = f.clientHeight;
      geste = {art: tr.punkt !== undefined ? 'punkt' : 'malen', x, y, bewegt: false};
      if (tr.punkt !== undefined) { punktWahl = tr.punkt; plane(); }
      // Malen: eine Höhe je zwei Bildpunkte; dazwischen übersprungene Plätze füllt die Gerade der letzten Bewegung.
      const spalten = Math.ceil(s.breite / 2) + 1, roh = new Float64Array(spalten).fill(NaN);
      let letztes = null, von = Infinity, bis = -Infinity, ergebnis = null;
      const nimm = (mx, my) => {
        const i = klemme(Math.round(mx / 2), 0, spalten - 1), h = yZuHoehe(my, hoch);
        if (e.shiftKey || geste.gerade) roh.fill(NaN), letztes = {i: klemme(Math.round(x / 2), 0, spalten - 1), h: yZuHoehe(y, hoch)}, von = bis = letztes.i;
        const a = letztes ?? {i, h}, n = Math.abs(i - a.i);
        for (let k = 0; k <= n; k++) roh[a.i + Math.sign(i - a.i) * k] = n ? a.h + (h - a.h) * k / n : h;
        von = Math.min(von, i, a.i); bis = Math.max(bis, i, a.i); if (!geste.gerade) letztes = {i, h};
      };
      const bewege = m => {
        const [mx, my] = ort(m);
        if (!geste.bewegt && Math.hypot(mx - x, my - y) < 4) return;
        if (!geste.bewegt) { geste.bewegt = true; f.dataset.zieht = geste.art; }
        if (geste.art === 'punkt') {
          const fein = m.shiftKey ? FEIN : 1, q = b.punkte[punktWahl], h0 = stelleVon(b.param, q.w);
          const w = wertVon(b.param, h0 + (y - my) * fein / (hoch - RAND_OBEN - RAND_UNTEN)), t = Math.abs(mx - x) < 3 ? q.t : rasten(q.t + (mx - x) / pxJeTick(s, ppq), m.altKey);
          // Rein waagerecht gezogen bleibt jeder Wert, wie er ist, auch in seiner letzten Stelle.
          ergebnis = z.punkte = punktVerschieben(b.punkte, punktWahl, t, w, zeit.laenge(), Math.abs(my - y) < 3 ? [] : tr.mit);
          const p = ergebnis[punktWahl]; zeigeHand(mx, my, p.w, stelleText(p.t));
        } else {
          geste.gerade = m.shiftKey;
          for (const c1 of m.getCoalescedEvents?.() ?? [m]) nimm(...ort(c1));
          if (bis > von) z.zug = {t0: Math.max(0, tickAusX(s, ppq, von * 2)), t1: Math.min(zeit.laenge() - 1, tickAusX(s, ppq, bis * 2)), h: roh.slice(von, bis + 1), misch: 0};
          zeigeHand(mx, my, wertVon(b.param, yZuHoehe(my, hoch)), geste.gerade ? 'gerade' : stelleText(tickAusX(s, ppq, mx)));
        }
        plane();
      };
      if (geste.art === 'malen') nimm(x, y);
      const ende = abbruch => {
        c.abort(); delete f.dataset.zieht; hand.hidden = true;
        const g = geste, zug = z.zug; geste = null; z.punkte = null;
        if (abbruch) { z.zug = null; }
        else if (g.art === 'punkt') { if (ergebnis) { void setzePunkte(b, ergebnis, 'Punkt verschoben'); z.punkte = null; } }
        else if (g.bewegt && zug && zug.h.length > 1) {
          const punkte = zugEinsetzen(b.punkte, b.param, zug.h, zug.t0, zug.t1, zeit.laenge(), {haelt: b.haelt, davor: b.davor, gerade: g.gerade});
          punktWahl = -1;
          if (punkte) { gleite(zug); void setzePunkte(b, punkte, `Fahrt gezeichnet · ${punkte.length} Punkte`); }
          else { z.zug = null; voll(); }
        } else if (!g.bewegt) {
          if (b.punkte.length >= PUNKTE_MAX && !b.haelt) voll();
          else {
            const t = rasten(tickAusX(s, ppq, x), e.altKey), links = b.punkte.findLast(q => q.t <= t);
            const punkte = punktSetzen(b.punkte, t, wertVon(b.param, yZuHoehe(y, hoch)), links?.kurve ?? (b.haelt || stufenVon(b.param) ? 'gehalten' : 'linear'), zeit.laenge());
            punktWahl = punkte.findIndex(q => q.t === t); z.neuSeit = performance.now();
            void setzePunkte(b, punkte, 'Punkt gesetzt');
          }
        }
        if (wartet) { wartet = null; lies(true); }
        plane();
      };
      f.addEventListener('pointermove', bewege, {signal: c.signal});
      f.addEventListener('pointerup', () => ende(false), {signal: c.signal});
      f.addEventListener('pointercancel', () => ende(true), {signal: c.signal});
      window.addEventListener('keydown', k => { if (k.key === 'Escape') { k.preventDefault(); k.stopPropagation(); ende(true); } }, {signal: c.signal, capture: true});
    }, an);
    f.addEventListener('pointermove', e => {
      if (geste || e.buttons || !z.bahn) return;
      const [x, y] = ort(e), s = zeit.sicht(), tr = treffer(x, y);
      if (!s) return;
      f.dataset.zeiger = tr.punkt !== undefined ? 'punkt' : tr.mitte !== undefined ? 'mitte' : 'frei';
      if (z.ueber !== tr.punkt || z.ueberMitte !== tr.mitte) { z.ueber = tr.punkt; z.ueberMitte = tr.mitte; plane(); }
      const q = z.bahn.punkte[tr.punkt], t = q ? q.t : klemme(tickAusX(s, zeit.ppq(), x), 0, zeit.laenge());
      zeigeHand(x, y, q ? q.w : hoertBei(z.bahn, t),
        tr.mitte !== undefined ? `Strecke ${KURVEN_NAMEN[z.bahn.punkte[tr.mitte].kurve]}, Klick wechselt die Form` : stelleText(t));
    }, an);
    f.addEventListener('pointerleave', () => { if (!geste) hand.hidden = true; if (z.ueber !== undefined || z.ueberMitte !== undefined) { z.ueber = z.ueberMitte = undefined; plane(); } }, an);
    f.addEventListener('contextmenu', e => {
      const [x, y] = ort(e), tr = treffer(x, y);
      e.preventDefault(); e.stopPropagation();
      if (tr.punkt !== undefined) loeschePunkte(tr.mit);
    }, an);
    f.addEventListener('wheel', e => {
      const s = zeit.sicht(); if (!s) return;
      const waag = e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY), strg = e.ctrlKey || e.metaKey;
      if (!waag && !strg) return;
      e.preventDefault();
      const [x] = ort(e), mass = e.deltaMode === 1 ? 33 : 1;
      zeit.setzeSicht(strg ? zoomeSicht(s, 1.25 ** (-e.deltaY * mass / 100), x, rahmen())
        : klemmeSicht({...s, tick: s.tick + (e.deltaX || e.deltaY) * mass / pxJeTick(s, zeit.ppq())}, rahmen()));
      plane();
    }, {passive: false, signal: ab.signal});
    f.addEventListener('keydown', e => tasten(e), an);
  }
  /** Die geglättete Form: Der rohe Zug fließt in 160 ms in die geschriebene Kurve. */
  function gleite(zug) {
    if (ruhig()) { z.zug = null; return; }
    const beginn = performance.now();
    const schritt = jetzt => {
      if (z.zug !== zug) return;
      zug.misch = klemme((jetzt - beginn) / 160, 0, 1);
      if (zug.misch >= 1) z.zug = null; else requestAnimationFrame(schritt);
      plane();
    };
    requestAnimationFrame(schritt);
  }
  /** Löscht, was auf einem Griff liegt; ein Punkt bleibt immer. */
  function loeschePunkte(mit) {
    const b = z.bahn, punkte = b.punkte.filter((_, k) => !mit.includes(k));
    if (!punkte.length) return;
    punktWahl = Math.min(mit[0], punkte.length - 1);
    void setzePunkte(b, punkte, 'Punkt gelöscht');
  }
  function tasten(e) {
    const b = z.bahn, n = b?.punkte.length ?? 0;
    if (!b || e.target !== flaeche || e.ctrlKey || e.metaKey || geste) return;
    const q = b.punkte[punktWahl], mit = q ? mitWahl() : [punktWahl];
    let punkte = null, satz = 'Punkt geändert';
    if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && !e.altKey) punktWahl = klemme(e.key === 'ArrowLeft' ? mit[0] - 1 : mit.at(-1) + 1, 0, n - 1);
    else if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && q) punkte = punktVerschieben(b.punkte, punktWahl, q.t + (e.key === 'ArrowLeft' ? -1 : 1) * (zeit.raster() || 60), q.w, zeit.laenge(), []);
    else if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && q) {
      const d = (e.key === 'ArrowUp' ? 1 : -1) * (stufenVon(b.param) ? 1 / (stufenVon(b.param).length - 1) : e.shiftKey ? 0.002 : 0.02);
      punkte = punktVerschieben(b.punkte, punktWahl, q.t, wertVon(b.param, stelleVon(b.param, q.w) + d), zeit.laenge(), mit);
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') { const i = bahnen.indexOf(b) + (e.key === 'ArrowUp' ? -1 : 1); if (bahnen[i]) greife(bahnen[i]); }
    else if ((e.key === 'Delete' || e.key === 'Backspace') && q) { e.preventDefault(); e.stopPropagation(); loeschePunkte(mit); return; }
    else if (e.key.toLowerCase() === 'k' && q && !b.haelt) { const kurve = naechsteKurve(q.kurve); punkte = b.punkte.map((x, i) => (i === punktWahl ? {...x, kurve} : x)); satz = `Strecke ${KURVEN_NAMEN[kurve]}`; }
    else if (e.key === 'Enter' && (b.haelt || n < PUNKTE_MAX)) {
      const s = zeit.sicht(), o = quelle.ort?.aktuell?.(), r = zeit.raster() || 1;
      const t = Math.round((q && b.punkte[punktWahl + 1] ? (q.t + b.punkte[punktWahl + 1].t) / 2 : q ? q.t + 4 * r : o?.tick ?? s.tick) / r) * r;
      if (t >= zeit.laenge() || b.punkte.some(x => x.t === t)) return;
      punkte = punktSetzen(b.punkte, t, hoertBei(b, t), q?.kurve ?? (b.haelt ? 'gehalten' : 'linear'), zeit.laenge());
      punktWahl = punkte.findIndex(x => x.t === t); satz = 'Punkt gesetzt';
    } else return;
    e.preventDefault(); e.stopPropagation();
    if (punkte) void setzePunkte(b, punkte, satz);
    const jetzt = (punkte ?? b.punkte)[punktWahl];
    if (jetzt) flaeche.setAttribute('aria-description', `Punkt ${punktWahl + 1}: ${text(b.param, jetzt.w)}, ${stelleText(jetzt.t)}, ${KURVEN_NAMEN[jetzt.kurve]}`);
    plane();
  }

  const beobachter = new ResizeObserver(() => { z.hoch = null; plane(); });
  beobachter.observe(flaeche);
  // Offen sagt, wer die Bahnen zeigt (Dock oder Rolle); im Blick sind sie nur, solange ihr Reiter es ist. Gelesen, gezeichnet und
  // gehört wird, wenn beides stimmt.
  let offen = true, imBlick = true;
  function sieh() {
    const ja = offen && imBlick;
    if (ja === sichtbarkeit) return;
    sichtbarkeit = ja;
    if (ja) { lies(true); if (!lauf) lauf = requestAnimationFrame(laufe); } else { klang.hoere(null); voraus.frage(null); meldeHand(null); }
  }
  const blick = sichtVon(host, host, (ja) => { imBlick = ja; sieh(); });
  if (blick.schlaeft) imBlick = sichtbarkeit = false;
  const thema = new MutationObserver(() => { farbStand++; farben = null; plane(); });
  thema.observe(document.documentElement, {attributes: true, attributeFilter: ['data-thema']});
  // Die Quittung ändert am Bild nichts, aber ab ihr liegt der Stand in der Datei, und das Klangbild kann ihn rechnen.
  const abo = quelle.abonniere?.(() => { lies(); frageKlang(); });
  lies(true);
  return {
    sicht: plane, projekt: () => lies(), anzahl: () => bahnen.length,
    sichtbar(ja) { offen = ja; sieh(); if (sichtbarkeit && !lauf) lauf = requestAnimationFrame(laufe); },
    /** Liest die Bahnen und malt sie einmal, bevor sie jemand sieht. */
    vorbauen() { lies(true); zeichneAlle(); },
    weg() { ab.abort(); wahlAb(); meldeHand(null); beobachter.disconnect(); blick.weg(); thema.disconnect(); abo?.(); ortAb?.(); cancelAnimationFrame(bild); cancelAnimationFrame(lauf); klang.weg(); voraus.weg(); zeilen.clear(); host.replaceChildren(); },
    /** Vom Regler her (`fahrtRegler.oeffne`): seine Bahn, neu oder schon da, und ihre Spur ist die gewählte. */
    vonRegler(spurId, kennung, param, w) {
      lies(true);
      const suche = () => bahnen.find(b => b.spur === spurId && b.kennung === kennung), spur = spurVon(spurId);
      if (!suche() && spur) fahre(spur, param, w);
      const b = suche(); if (!b) return false;
      greife(b); flaeche.focus({preventScroll: true});
      return true;
    },
    gezeigt: () => (sichtbarkeit && !zeigtWahl() ? gewaehlt : null),
    /** Diese Fahrt soll offen sein, sobald er liest; auch solange ihn niemand sieht. */
    meine(id) { ziel = id; },
    zeige(id) {
      if (gewaehlt !== id || zeigtWahl()) { ziel = id; lies(true); }
      if (gewaehlt !== id) return false;
      ziel = null; greife(z.bahn);
      // Der Fokus kommt nach dem Bild.
      nachDemBild(() => flaeche.focus({preventScroll: true}));
      return true;
    },
    /** Für Proben. */
    bahnen: () => bahnen, waehle, offen: () => z.bahn,
  };
}

/** Der Dock-Reiter „Fahrten“: dieselben Bahnen mit eigener Zeitachse, das ganze Muster in der Breite. */
dockReiterAnmelden({id: 'fahrten', name: 'Fahrten', symbol: 'kurve', reihe: 30, bauen(ziel, studio) {
  const host = el('div', 'fahrten-dock'); ziel.append(host);
  let feld = null, sicht = null, laengeAlt = 0, platz = 0;
  const messer = new ResizeObserver(([e]) => { platz = Math.max(0, e.contentRect.width - LISTE_PX - SKALA_DOCK - RAND_RECHTS); });
  messer.observe(host);
  const baue = quelle => {
    feld?.weg(); feld = imDock = null;
    if (!quelle) return;
    const rahmen = () => ({ppq: quelle.ppq(), laengeTicks: Math.max(1, quelle.laenge())});
    feld = imDock = fahrtBereich(host, quelle, {ppq: quelle.ppq, laenge: () => Math.max(1, quelle.laenge()), raster: () => quelle.ppq() / 4,
      sicht() {
        const breite = platz, r = rahmen();
        if (!(breite > 0)) return null;
        if (!sicht || laengeAlt !== r.laengeTicks) { laengeAlt = r.laengeTicks; sicht = {tick: 0, taktPx: breite / (r.laengeTicks / (4 * r.ppq)), breite, hoehe: 100, zeilePx: 20, oben: 60}; }
        else if (sicht.breite !== breite) sicht = {...sicht, taktPx: sicht.taktPx * breite / sicht.breite, breite};
        return sicht;
      },
      setzeSicht(s) { sicht = s; }}, {dock: true, waehle: nr => studio?.waehleStimme?.(nr), name: nr => studio?.name?.(nr), ablauf: () => studio?.waehleReiter?.('ablauf')});
  };
  baue(quelleOffen); wartende.add(baue);
  return {sichtbar(ja) { feld?.sichtbar(ja); }, auswahl() { feld?.projekt(); }, * vorbauen() { yield; feld?.vorbauen(); }, weg() { wartende.delete(baue); messer.disconnect(); feld?.weg(); imDock = null; host.remove(); }};
}});
