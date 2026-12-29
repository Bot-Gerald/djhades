// Das Stück als Deck: Liegt es auf einem Kanal, zeigt dessen Karte statt Welle, Loop und Hotcue das Stück selbst.
//
// Oben Name, Tempo und Stelle.
import { dropAn, dropFlaeche } from './drop-flaeche.js';
import { laufband } from './laufband.js';
import { laeufer, wortstapel } from './leichte-anzeige.js';
import { kachelMaler, spurFarben } from './muster-bild.js';
import { seqProjektAnzeige } from './seq-projekt.js';
import { symbol } from './symbole.js';
import { beobachteEreignisse } from './websocket.js';

const PPQ = 960, TAKT = 4 * PPQ, MUSTER = 8;
/** So lange wartet der Wunsch zu spielen darauf, dass das Stück geladen ist. */
const LADEN_MS = 10000;
/** So lange zählt nach einem Druck die Hand und nicht der Bericht, der noch unterwegs ist. */
const NACHLAUF_MS = 500;
/** So lange bleibt eine Kachel nach ihrer Eins hell, bis die Engine meldet, dass sie klingt: zwei Berichte und etwas Luft. */
const LUECKE_MS = 250;
/** So lange wartet der Fader, bis das Stück sicher vom Kanal ist (die Blende in der Engine dauert ein paar Hundertstel). */
const FADER_MS = 150;
/** Lässt der Kanal weniger als diesen Teil dessen durch, was auf der Summe käme (12 dB), ist das Stück weggeblendet. */
const WEG = 0.25;
/** So lange bleibt ein weggeblendetes Stück nach dem Halt noch am Kanal: Dort verklingt sein Nachhall ungehört, auf der Summe stünde er frei. */
const NACHHALL_MS = 700;

/** „3.2“: Takt und Schlag im klingenden Muster, gezählt ab eins. */
export const stelleWort = (tick) => (Number.isFinite(tick) && tick >= 0 ? `${Math.floor(tick / TAKT) + 1}.${Math.floor(tick % TAKT / PPQ) + 1}` : '–');
/** Millisekunden bis zur nächsten Eins, für die Kachel unter dem Finger; der Bericht der Engine stellt sie danach. */
export const bisZurEins = (tick, bpm) => (Number.isFinite(tick) && bpm > 0 ? (TAKT - tick % TAKT) / PPQ * 60000 / bpm : 0);
/**
 * `wunsch` ist der letzte Druck, solange die Engine ihn noch nicht meldet.
 */
export function kachelStand(s, wunsch = null) {
  return Array.from({ length: MUSTER }, (_, nr) => {
    const m = s?.muster[nr];
    if (!m?.notes?.length) return { wie: 'leer' };
    if (s.zumDrop === nr) return { wie: 'drop' };
    if (s.spielt && wunsch?.nr === nr && s.klingt !== m.id) return { wie: 'wartet', ms: wunsch.ms };
    if (s.spielt && !wunsch && s.wartet?.muster === m.id) return { wie: 'wartet', ms: Math.max(0, (s.wartet.restTakte ?? 0) * 240000 / s.bpm) };
    if (s.spielt ? s.klingt === m.id : s.gewaehlt === m.id) return { wie: s.spielt ? 'klingt' : 'bereit' };
    return { wie: 'da' };
  });
}

/**
 * Worauf die Kacheln warten, über die Lücken zwischen zwei Berichten hinweg: vom Druck, bis die Engine ihn kennt, und auf der Eins, bis das
 * neue Muster klingt. Ohne das fiele die Kachel dort für einen Augenblick zurück.
 */
export function erstelleWarten({ jetzt = () => performance.now() } = {}) {
  let druck = null, eben = null;
  return {
    druck(nr, ms) { druck = { nr, ms, um: jetzt() }; eben = null; },
    vergiss() { druck = eben = null; },
    /** Der Wunsch zum Stand `s` für `kachelStand`; `null`: Es gilt, was die Engine meldet. */
    zu(s) {
      const t = jetzt(), nr = s.wartet ? s.muster.findIndex((m) => m.id === s.wartet.muster) : -1;
      if (druck && (druck.nr === nr || t - druck.um > NACHLAUF_MS)) druck = null;
      if (nr >= 0) eben = { nr, ms: 0, um: t }; else if (eben && t - eben.um > LUECKE_MS) eben = null;
      return druck ?? (nr >= 0 ? null : eben);
    },
  };
}

/**
 * Auflegen und Auswerfen, ohne Seite: Wohin der Fader geht und wann das Stück losspielt.
 *
 * Klingt es schon, klingt es so laut weiter wie eben. Steht es und läuft kein Titel, spielt es los, sobald es geladen ist.
 * @param {object} w der Weg zum Pult (`stueckAmDeck.verbinde`)
 */
export function erstelleAuflage(w, { jetzt = () => performance.now(), spaeter = setTimeout } = {}) {
  let faderZurueck = null, spielenBis = 0, deck = '', leiserBis = 0, gehoert = null;
  const wuensche = [];
  /** Fader, die gleich wieder hochgehen, je Deck. */
  const hoch = new Map();
  function heim(nach = null) {
    const wo = deck, tat = faderZurueck;
    faderZurueck = null;
    if (!tat) return;
    hoch.set(wo, tat);
    const los = () => spaeter(() => { if (hoch.get(wo) === tat) { hoch.delete(wo); tat(); } }, FADER_MS);
    if (nach) void nach.then(los); else los();
  }
  /**
   * Nie lauter, als man das Studio hört. Der Hörpegel kann noch mit dem Laden kommen: Kennt die Engine keinen, gilt einmal der des zuerst
   * geöffneten Stücks. Danach gehört der Fader der Hand.
   */
  function leiser() {
    const db = w.hoerpegelDb();
    if (db === gehoert || jetzt() >= leiserBis) return;
    gehoert = db;
    const erst = faderZurueck, dann = w.faderHoechstens(deck, db);
    if (dann) faderZurueck = erst ? () => { dann(); erst(); } : dann;
  }
  return {
    lege(k) {
      w.zumStueck();
      const allein = !w.titelLaeuft(), klingt = !!w.stueck()?.spielt();
      heim();
      deck = k; gehoert = null; faderZurueck = hoch.get(k) ?? null; hoch.delete(k);
      leiserBis = allein ? jetzt() + LADEN_MS : klingt ? jetzt() + NACHLAUF_MS : 0;
      leiser();
      w.setzeZiel(k);
      spielenBis = allein ? jetzt() + LADEN_MS : 0;
    },
    /**
     * Vom Deck `k` zurück auf die Summe, ohne Lücke und so laut, wie man das Studio hört. Dort gelten weder Fader noch Crossfader: Was am
     * Kanal gerade weggeblendet ist, platzte in den Mix.
     */
    loese(k) {
      const s = w.stueck(), weg = s?.spielt() && w.laut(k) < WEG * 10 ** (w.hoerpegelDb() / 20);
      const halt = weg ? Promise.resolve(s.halte()).catch(() => {}).then(() => new Promise((r) => { spaeter(r, NACHHALL_MS); })) : null;
      spielenBis = leiserBis = 0;
      w.setzeZiel('', halt);
      heim(halt);
    },
    /** Ob das Stück mit diesem Stand losspielen soll. Lädt das Studio noch, wartet es. */
    startet(s) {
      if (!s) return false;
      leiser();
      if (!spielenBis) return false;
      const vorbei = s.spielt || jetzt() >= spielenBis;
      if (!vorbei && !s.frei) return false;
      spielenBis = 0; leiserBis = jetzt() + NACHLAUF_MS;
      return !vorbei;
    },
    /**
     * Die Taste Abspielen; `false`: Es geht gerade nicht. Bearbeitet das Studio den Sequenzer eines Decks, kommt es erst zum Stück zurück,
     * und das spielt, sobald es da ist.
     */
    spiele() {
      const s = w.stueck();
      if (!s?.woanders()) return s?.spiele() ?? false;
      w.zumStueck();
      spielenBis = jetzt() + LADEN_MS;
      return true;
    },
    /** Holt das Studio zum Stück und tut es, sobald es geladen ist und sich bedienen lässt; nach zehn Sekunden gilt `sonst`. */
    sobaldDa(tat, sonst = () => {}) {
      w.zumStueck();
      wuensche.push({ tat, sonst, bis: jetzt() + LADEN_MS });
    },
    wuenscht: () => wuensche.length > 0,
    /** Mit jedem Bericht: `s` ist der Stand des Stücks. */
    erfuelle(s) {
      for (const x of wuensche.splice(0)) {
        if (s?.frei) x.tat(); else if (jetzt() < x.bis) wuensche.push(x); else x.sonst();
      }
    },
    wartet: () => spielenBis > 0,
    /** Die Hand hat selbst gestartet oder angehalten. */
    vergiss() { spielenBis = 0; },
  };
}

const el = (art, klasse, text = '') => Object.assign(document.createElement(art), { className: klasse, textContent: text });
function taste(klasse, zeichen, groesse, satz, tat) {
  const k = el('button', klasse);
  k.type = 'button'; k.title = satz; k.setAttribute('aria-label', satz);
  k.append(...[zeichen].flat().map((z) => symbol(z, groesse)));
  k.addEventListener('click', tat);
  return k;
}
const setze = (e, name, wert) => { if (e.dataset[name] !== wert) e.dataset[name] = wert; };
const schreibe = (e, text) => { if (e.textContent !== text) e.textContent = text; };

/** Jede Deckkarte, die es gibt: Kürzel → `{ wurzel, holen, flaeche }`. Ihre Fläche entsteht, wenn das Stück zum ersten Mal auf ihr liegt. */
const karten = new Map();
/** Der Weg zum Pult und zum Studio (`verbinde`), und auf welchem Deck das Stück liegt (leer: auf der Summe). */
let weg = null, auflage = null, ziel = '', bild = 0;

const stueck = () => weg?.stueck() ?? null;

/** Die Mitte der Karte. Alles Bewegte gehört ihr; steht das Stück woanders, ruht sie und malt nichts. */
function bauen(wurzel) {
  const kopf = el('div', 'ds-kennung'), name = el('p', 'ds-name'), bpm = el('span', 'ds-bpm'), stelle = el('span', 'ds-stelle wortstapel');
  kopf.append(name, bpm, stelle);
  stelle.title = 'Takt und Schlag im Muster';
  const stelleZeigen = wortstapel(stelle, '–');

  const schirm = el('div', 'ds-schirm'), bandPlatz = el('div', 'ds-band'), dropPlatz = el('div', 'ds-drop');
  const drop = dropFlaeche('studio');
  // Am Pult greift die 0 die ganze Summe; diese Fläche greift nur das Stück.
  drop.wurzel.title = 'Drop für das Stück: halten spannt, loslassen schlägt auf der Eins ein';
  dropPlatz.append(drop.wurzel);
  schirm.append(bandPlatz, dropPlatz);
  let bildHoerer = null;
  const band = laufband(bandPlatz, { adresse: () => 'global', beiBild: (fn) => { bildHoerer = fn; } }, () => dropAn('studio').lage() !== 'ruht');

  const spiel = el('div', 'deck-spiel ds-spiel'), transport = el('div', 'transport ds-transport'), pads = el('div', 'ds-pads');
  const warten = erstelleWarten();
  let stand = null, tatUm = -Infinity, laeuftSoll = false;
  const spielt = () => (performance.now() - tatUm < NACHLAUF_MS ? laeuftSoll : !!(stand ? stand.spielt : stueck()?.spielt()));
  function transportTat(soll, tat) { laeuftSoll = soll; tatUm = performance.now(); auflage?.vergiss(); tat(); zeichneAlle(); }
  /** Die Hand entscheidet nach dem Stand von jetzt; gezeichnet wird nur zehnmal je Sekunde und nie verborgen. */
  const frisch = () => { stand = stueck()?.stand() ?? null; };
  /** Bearbeitet das Studio den Sequenzer eines Decks, kommt es erst zum Stück zurück; der Druck gilt, sobald es da ist. Hat das Deck noch
   * keinen, ist das Stück zwar noch gebunden, das Studio aber gesperrt. */
  function amStueck(tat) { if (stueck()?.woanders()) auflage?.sobaldDa(tat); else tat(); }
  function schalte() {
    frisch();
    if (spielt()) transportTat(false, () => void stueck()?.halte());
    else transportTat(true, () => { if (!auflage?.spiele()) laeuftSoll = false; });
  }
  const play = taste('knopf knopf-haupt ds-play', ['spiel', 'pause'], 28, 'Stück abspielen', schalte);
  const stopp = taste('knopf knopf-still ds-stopp', 'halt', 14, 'Stopp, der nächste Start beginnt vorn', () => {
    const s = stueck();
    transportTat(false, () => void Promise.resolve(s?.halte()).then(() => s?.zumAnfang()).catch(() => {}));
  });
  const auswurf = taste('knopf knopf-still ds-auswurf', 'auswerfen', 14, 'Vom Deck nehmen: Was man hört, läuft auf der Summe weiter', () => {
    auflage?.loese(ziel);
    // Der Knopf unter der Hand ist fort; der Weg zurück liegt an derselben Karte.
    wurzel.querySelector('[data-rolle="studio-holen"]')?.focus({ preventScroll: true });
  });
  transport.append(play, stopp, auswurf);

  /** Dieses Muster ab der nächsten Eins; die Kachel antwortet sofort. Leere Plätze gibt es am Pult nicht zu wählen. */
  const waehle = (nr) => amStueck(() => waehleHier(nr));
  function waehleHier(nr) {
    frisch();
    if (!stand?.muster[nr]?.notes.length) return;
    if (stand.spielt && stand.klingt !== stand.muster[nr].id) warten.druck(nr, bisZurEins(stand.tick, stand.bpm)); else warten.vergiss();
    stueck()?.waehle(nr);
    zeichneAlle();
  }
  const reihe = el('div', 'ds-muster'), malt = kachelMaler();
  reihe.setAttribute('role', 'group'); reihe.setAttribute('aria-label', 'Muster, Wechsel auf der Eins');
  const kacheln = Array.from({ length: MUSTER }, (_, nr) => {
    const k = el('button', 'ds-kachel'), noten = el('canvas', 'ds-noten'), strich = el('i', 'ds-kopf');
    k.type = 'button'; k.dataset.nr = String(nr + 1); k.disabled = true;
    noten.setAttribute('aria-hidden', 'true');
    k.append(noten, strich);
    k.addEventListener('click', () => waehle(nr));
    return { k, noten, kopf: laeufer(strich), wie: '' };
  });
  reihe.append(...kacheln.map((x) => x.k));
  // Nur mit einem Ablauf: Er spielt, bis man ein Muster wählt; hier geht es zurück an seinen Anfang.
  const ablauf = taste('knopf knopf-still ds-ablauf', 'ablauf', 16, 'Den Ablauf des Stücks von vorn spielen, ab der nächsten Eins', () => amStueck(() => { stueck()?.ablauf(); bestelle(); }));
  ablauf.hidden = true;
  pads.append(reihe, ablauf);
  spiel.append(transport, pads);

  wurzel.querySelector('.deck-kopf')?.append(kopf);
  const kanalzug = wurzel.querySelector('.kanalzug');
  if (kanalzug) kanalzug.before(schirm, spiel); else wurzel.append(schirm, spiel);

  let mass = { breite: 0, hoehe: 0 }, gemalt = '', farbenVon = null, farben = new Map(), toene = new Map(), offen = false;
  // Eine ausgeblendete Karte holt kein Stück und malt nichts, auch nicht in einem Fenster, das nur den Mixer zeigt.
  let da = wurzel.offsetWidth > 0;
  const messer = new ResizeObserver((alle) => {
    for (const { target, contentRect: r } of alle) { if (target === wurzel) da = r.width > 0; else mass = { breite: Math.round(r.width), hoehe: Math.round(r.height) }; }
    bestelle();
  });
  messer.observe(wurzel); messer.observe(kacheln[0].noten);
  /** Auf dem dunklen Glas gilt je Familie der helle Ton (`--familie-…-display`). */
  const farbe = (token) => {
    if (!toene.has(token)) { const s = getComputedStyle(reihe); toene.set(token, s.getPropertyValue(`--${token.replace(/-bogen$/, '-display')}`).trim() || s.getPropertyValue(`--${token}`).trim() || s.color); }
    return toene.get(token);
  };
  function maleKacheln(s) {
    const thema = document.documentElement.dataset.thema ?? '';
    if (!mass.breite || (farbenVon === s.projekt && gemalt === `${mass.breite}|${mass.hoehe}|${thema}`)) return;
    if (farbenVon !== s.projekt) { farbenVon = s.projekt; farben = spurFarben(s.projekt, s.spuren, stueck()?.katalog?.() ?? null); }
    if (!gemalt.endsWith(`|${thema}`)) toene = new Map();
    gemalt = `${mass.breite}|${mass.hoehe}|${thema}`;
    malt(kacheln.map((x) => x.noten), s.muster, farben, s.projekt.ppq ?? PPQ, { ...mass, dichte: globalThis.devicePixelRatio || 1, farbe }, thema);
  }

  /**
   * Bringt die Karte auf den Stand `s` (`amDeck.stand()`). `null`: Das Stück wird noch geladen, oder das Studio bearbeitet gerade den
   * Sequenzer eines Decks. Dann steht das da, und die Tasten gelten trotzdem.
   */
  function zeichne(s) {
    stand = s;
    const wo = s ? null : stueck()?.woanders() ?? null, wer = s?.name ?? (wo ? stueck().name() ?? 'Dein Stück' : null);
    const an = spielt(), titel = wer === null ? 'Stück wird geladen …' : seqProjektAnzeige(wer) || wer;
    schreibe(name, titel);
    if (name.title !== titel) name.title = titel;
    schreibe(bpm, s ? `${s.bpm.toFixed(1).replace('.', ',')} BPM` : wo ? `Studio: Deck ${wo.toUpperCase()}` : '');
    stelleZeigen.zeige(stelleWort(s?.spielt ? s.tick : null));
    play.classList.toggle('knopf-aktiv', an);
    setze(play, 'an', String(an));
    const wort = an ? 'Stück anhalten' : 'Stück abspielen';
    if (play.title !== wort) { play.title = wort; play.setAttribute('aria-label', wort); }
    bildHoerer?.({ klingtTick: s?.spielt ? s.tick : null });
    if (!s) {
      for (const [nr, x] of kacheln.entries()) {
        // Welche leer sind, weiß noch, wer das Stück schon gezeigt hat.
        const zu = !wo || x.wie === 'leer';
        if (x.k.disabled !== zu) x.k.disabled = zu;
        if (zu || x.wie === 'da') continue;
        x.wie = 'da'; x.k.dataset.wie = 'da'; x.k.removeAttribute('aria-current'); x.k.title = `Muster ${nr + 1}`; x.k.setAttribute('aria-label', x.k.title);
        x.kopf.halte();
      }
      return;
    }
    maleKacheln(s);
    kachelStand(s, warten.zu(s)).forEach(({ wie, ms }, nr) => {
      const x = kacheln[nr], m = s.muster[nr];
      if (x.wie !== wie || x.k.disabled !== (wie === 'leer')) {
        // Der Strich füllt sich von selbst bis zur Eins; gestellt wird er nur, wenn das Warten beginnt.
        if (wie === 'wartet') x.k.style.setProperty('--ds-warten', `${Math.round(ms)}ms`);
        x.wie = wie; x.k.dataset.wie = wie;
        x.k.disabled = wie === 'leer';
        if (wie === 'klingt') x.k.setAttribute('aria-current', 'true'); else x.k.removeAttribute('aria-current');
        const satz = `Muster ${nr + 1}${{ leer: ', leer', klingt: ', spielt', wartet: ', setzt auf der Eins ein', drop: ', schlägt mit dem Drop ein' }[wie] ?? ''}`;
        x.k.setAttribute('aria-label', satz); x.k.title = satz;
      }
      const laenge = m?.length?.tick;
      if (wie === 'klingt' && mass.breite && Number.isFinite(s.tick) && laenge > 0) x.kopf.setze(s.tick % laenge / laenge * mass.breite); else x.kopf.halte();
    });
    if (ablauf.hidden !== (s.ablauf === null)) ablauf.hidden = s.ablauf === null;
    if (ablauf.getAttribute('aria-pressed') !== String(!!s.ablauf)) ablauf.setAttribute('aria-pressed', String(!!s.ablauf));
  }
  return {
    zeichne, schalte, waehle,
    /** Ob die Karte überhaupt steht. */
    da: () => da,
    /** Ob man sie sieht: Nur dann malt das Band. */
    sichtbar(ja) { if (ja !== offen) { offen = ja; band.sichtbar(ja); } },
    fokus() { play.focus({ preventScroll: true }); },
    weg() { messer.disconnect(); band.weg(); drop.weg(); },
  };
}

/** Im nächsten Bild auf den neuen Stand, höchstens einmal je Bild. */
function bestelle() { if ((ziel || auflage?.wuenscht()) && !bild) bild = requestAnimationFrame(() => { bild = 0; zeichneAlle(); }); }
function zeichneAlle() {
  const pult = document.body.dataset.arbeitsbereich !== 'sequenzer';
  if (auflage?.wuenscht()) { stueck()?.hole(); auflage.erfuelle(stueck()?.stand() ?? null); }
  for (const [k, karte] of karten) {
    if (!karte.wurzel.isConnected) { karte.flaeche?.weg(); karten.delete(k); continue; }
    const hier = k === ziel;
    if (hier) karte.flaeche ??= bauen(karte.wurzel);
    if (karte.wurzel.hasAttribute('data-stueck') !== hier) karte.wurzel.toggleAttribute('data-stueck', hier);
    const zuSehen = hier && pult && karte.flaeche.da();
    karte.flaeche?.sichtbar(zuSehen);
    if (!hier || !(zuSehen || auflage?.wartet())) continue;
    stueck()?.hole?.();
    const s = stueck()?.stand() ?? null;
    if (auflage?.startet(s)) stueck().spiele();
    if (zuSehen) karte.flaeche.zeichne(s);
  }
}

export const stueckAmDeck = {
  /** Meldet eine Deckkarte an: die Taste „Studio“ im leeren Deck. */
  karte(wurzel, kennung) {
    const holen = wurzel.querySelector('[data-rolle="studio-holen"]');
    holen?.setAttribute('aria-label', `Das Stück aus dem Studio auf Deck ${kennung.toUpperCase()} legen`);
    holen?.addEventListener('click', () => { auflage?.lege(kennung); bestelle(); karten.get(kennung)?.flaeche?.fokus(); });
    karten.get(kennung)?.flaeche?.weg();
    karten.set(kennung, { wurzel, flaeche: null });
    bestelle();
  },
  /**
   * Verbindet die Karten mit Pult und Studio, sobald beide stehen.
   * @param {{ stueck: () => object|null, setzeZiel: (deck: string, erst?: Promise<void>|null) => void, titelLaeuft: () => boolean,
   *   laut: (deck: string) => number, faderHoechstens: (deck: string, db: number) => (() => void)|null, hoerpegelDb: () => number,
   *   zumStueck: () => void }} w
   *   `setzeZiel`: Der Befehl geht erst nach `erst` hinaus, das Bild wechselt sofort. `laut`: was der Kanal durchlässt, Fader mal
   *   Crossfader. `faderHoechstens` stellt den Kanalfader nur nach unten und gibt den Weg zurück; `zumStueck` holt das Studio vom Sequenzer
   *   eines Decks zurück zum Stück
   */
  verbinde(w) { weg = w; auflage = erstelleAuflage(w); this.ziel(ziel); },
  /** Auf welchem Deck das Stück liegt; leer: auf der Summe. */
  ziel(k) {
    ziel = k ?? '';
    cancelAnimationFrame(bild); bild = 0;
    zeichneAlle();
  },
  /** Die Tasten des Pults: Abspielen und 1 bis 8 meinen hier das Stück und seine Muster, wie im Studio. */
  schalte() { karten.get(ziel)?.flaeche?.schalte(); },
  waehle(nr) { karten.get(ziel)?.flaeche?.waehle(nr); },
  /**
   * Tut es, sobald die Engine das Stück kennt. War das Studio seit ihrem Start nie offen, wird es dafür geholt; kommt es nicht, gilt nach
   * zehn Sekunden `sonst`.
   */
  sobaldGeladen(tat, sonst) {
    if (!auflage || !stueck() || stueck().name() !== null) { tat(); return; }
    auflage.sobaldDa(tat, sonst);
    bestelle();
  },
  /** Auf dieses Deck kommt ein Titel: Das Stück macht Platz. Was man hört, läuft auf der Summe weiter. */
  gibFrei(deck) { if (deck === ziel) auflage?.loese(deck); },
};

if (typeof document !== 'undefined') {
  beobachteEreignisse((e) => { if (e?.type === 'status') bestelle(); return false; });
  // Kommt das Pult nach vorn, steht die Karte im selben Bild auf dem neuen Stand; geht es, ruht das Band.
  if (typeof MutationObserver === 'function' && document.body) new MutationObserver(bestelle).observe(document.body, { attributes: true, attributeFilter: ['data-arbeitsbereich'] });
}
