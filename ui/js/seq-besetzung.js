// Die Besetzung: acht Kacheln über der Naht des Docks, je Aufgabe im Beat eine.
//
// Leer heißt drücken: Der passende Klang kommt mit passenden Noten dazu; steht das Stück, spielt es damit los.
import { geraeteKlaenge } from './klang-liste.js';
import { FUNDAMENT, alsNeueSpur, bauteile, fundamentFahrt } from './klangprobe.js';
import { spurFarben } from './muster-bild.js';
import { TAKT, tickVon } from './seq-ablauf-modell.js';
import { fensterVon, kachelBild, klingenderSchritt, maleKachel } from './seq-besetzung-bild.js';
import { SEQ_MAX_STIMMEN } from './protocol.js';
import {
  BESETZUNG, VOLL_AB, VORSCHLAEGE, besetzungsStand, istTrommel, klangEinsetzen, klangFertig, klangLaenge, klangNoten, klangPegel, klangWechseln, kickFuehrt, ohneNoten, trommelGeraet, trommelLegen, vonWoanders, woanders,
} from './seq-besetzung-modell.js';
import { glasFarbe } from './seq-fahrt-modell.js';
import { geraeteListe, zeigeMenue } from './seq-geraete-rack.js';
import { seqBesitzer } from './seq-projekt.js';
import { symbol } from './symbole.js';
import { aufgabenTaste } from './tastenrecht.js';
import { trommelBild } from './trommel-symbole.js';

/** Ab hier ist ein Druck ein Halten. */
const HALTEN_MS = 250;
const MERKER = 'hades-seq-besetzung';

const baue = (art, klasse, text = '') => Object.assign(document.createElement(art), { className: klasse, textContent: text });
const zeichen = (name) => (name === 'kick' || name === 'clap' ? trommelBild(name, 14) : symbol(name, 14));

/**
 * @param {{ studio: object }} w wie bei den Dock-Reitern (`seq-dock.js`); Stumm und Solo gehen über denselben Weg wie im Raster
 *   (`editor.spurpegel`)
 * @returns {{ leiste: HTMLElement, schalter: HTMLButtonElement, dropPlatz: HTMLElement }}
 */
export function ruesteBesetzung({ studio }) {
  const { karte, editor } = studio, { schreibweg, ort, spurpegel } = editor;
  const leiste = baue('div', 'seq-besetzung'), reihe = baue('div', 'sb-reihe'), zahl = baue('output', 'sb-zahl'), dropPlatz = baue('div', 'sb-drop');
  leiste.setAttribute('role', 'group'); leiste.setAttribute('aria-label', 'Besetzung');
  leiste.append(reihe, zahl, dropPlatz);

  // ── Stand ──
  /** Aufgaben, deren Klang gerade entsteht, und zu jeder das Muster, in dem sie zuletzt spielte. */
  const kommt = new Map(), zuletzt = new Map();
  let stand = [], farben = new Map(), farbenVon = null, toene = new Map(), klaenge = null, klaengeVon = null, bild = 0;
  const muster = () => ort.aktuell()?.musterId ?? null;
  /** Klingt hier etwas? */
  const spielt = () => { const o = ort.aktuell(); return !!(editor.objektKontextLesen()?.spielend || o?.transport || o?.spielt || o?.laeuft); };
  const global = () => studio.adresse() === 'global';
  const rechne = (p = schreibweg.projekt(), m = muster()) => (p && m && global() ? besetzungsStand(p, 'global', m, { stumm: spurpegel.stumm, hoerbar: spurpegel.hoerbar }) : []);
  const eintrag = (kennung) => {
    const k = studio.katalog();
    if (klaengeVon !== k) { klaengeVon = k; klaenge = new Map(geraeteKlaenge(k).filter((e) => e.quelle === 'werk').map((e) => [e.kennung, e])); }
    return klaenge.get(kennung) ?? null;
  };

  const kacheln = BESETZUNG.map((r, i) => {
    const kachel = baue('div', 'sb-kachel'), taste = baue('button', 'sb-taste'), noten = baue('canvas', 'sb-noten'), weiter = baue('button', 'sb-weiter');
    kachel.dataset.aufgabe = r.id;
    taste.type = weiter.type = 'button';
    taste.setAttribute('aria-keyshortcuts', `Shift+${i + 1}`);
    noten.setAttribute('aria-hidden', 'true');
    taste.append(zeichen(r.symbol), baue('span', 'sb-name', r.name), noten);
    weiter.append(symbol('wechselauf', 16));
    kachel.append(taste, weiter);
    weiter.addEventListener('click', () => { const e = zustandVon(r.id)?.eigen; if (e) lege(r.id, (e.nr + 1) % e.von); });
    taste.addEventListener('contextmenu', (e) => { e.preventDefault(); e.stopPropagation(); menue(r.id, taste); });
    return { ...r, kachel, taste, noten, weiter, w: 0, h: 0, marke: '', vorlage: '', gemalt: '', bild: null };
  });
  reihe.append(...kacheln.map((k) => k.kachel));
  const kachelVon = (id) => kacheln.find((k) => k.id === id), zustandVon = (id) => stand.find((s) => s.id === id);

  /** Bringt die Kacheln auf den Stand des Projekts. Geschrieben und gemalt wird nur, was sich geändert hat. */
  function zeichne() {
    const p = schreibweg.projekt(), m = muster();
    stand = rechne(p, m);
    if (leiste.dataset.da !== String(stand.length > 0)) leiste.dataset.da = String(stand.length > 0);
    if (!stand.length) return;
    if (farbenVon !== p) { farbenVon = p; farben = spurFarben(p, seqBesitzer(p, 'global').spuren, studio.katalog()); }
    let klingen = 0;
    kacheln.forEach((k, i) => {
      // Holt der Pfeil einen anderen Klang, bleibt der alte im Bild, bis der neue da ist.
      const s = stand[i], laedt = kommt.has(k.id), zustand = laedt && s.zustand === 'leer' ? 'kommt' : s.zustand, naechster = s.eigen && !laedt ? VORSCHLAEGE[k.id][(s.eigen.nr + 1) % s.eigen.von].name : '';
      if (s.spuren.length) zuletzt.set(k.id, m);
      if (s.zustand === 'klingt') klingen++;
      const marke = `${zustand}|${laedt}|${naechster}`;
      if (marke === k.marke) return;
      k.marke = marke; k.kachel.dataset.zustand = zustand;
      if (laedt) k.kachel.dataset.kommt = ''; else delete k.kachel.dataset.kommt;
      k.taste.setAttribute('aria-pressed', String(zustand === 'klingt'));
      k.taste.setAttribute('aria-label', `${k.name}, ${zustand}`);
      k.taste.title = zustand === 'leer' ? `${k.name} dazu (Umschalt + ${i + 1})` : `${k.name}: antippen ${zustand === 'stumm' ? 'holt es zurück' : 'nimmt es heraus'}, halten nur solange (Umschalt + ${i + 1})`;
      k.weiter.hidden = !naechster;
      if (naechster) { k.weiter.title = `Anderer Vorschlag: ${naechster}`; k.weiter.setAttribute('aria-label', `${k.name}, anderer Vorschlag: ${naechster}`); }
    });
    const text = klingen >= VOLL_AB ? String(klingen) : '';
    if (zahl.textContent !== text) { zahl.textContent = text; zahl.title = text ? `${klingen} Elemente klingen zugleich` : ''; }
    male();
  }
  const ton = (name) => { if (!toene.has(name)) { const cs = getComputedStyle(leiste); toene.set(name, cs.getPropertyValue(`--${name}`).trim() || cs.color); } return toene.get(name); };
  /** Die kleinen Bilder: im Lauf die zwei Takte, die gerade klingen, sonst die, die auch das Raster zeigt. */
  function male() {
    const p = schreibweg.projekt(), m = muster(), inhalt = p?.patterns.find((x) => x.id === m), o = ort.aktuell(), punkt = Math.max(1, Math.round(globalThis.devicePixelRatio || 1));
    if (!inhalt || !stand.length) return;
    const tick = o?.klingt === m && Number.isFinite(o.klingtTick) ? o.klingtTick : null, fenster = fensterVon(tickVon(inhalt.length), tick ?? (o?.seite ?? 0) * TAKT / 16);
    kacheln.forEach((k, i) => {
      if (!k.w) return;
      const s = stand[i], glas = s.zustand === 'klingt', vorlage = `${fenster}|${k.w}|${k.h}|${punkt}|${s.spuren.map((id) => id + farben.get(id))}`;
      if (k.inhalt !== inhalt || k.vorlage !== vorlage) { k.inhalt = inhalt; k.vorlage = vorlage; k.gemalt = ''; k.bild = kachelBild(s.noten, s.spuren, { trommel: istTrommel(k.id), fenster, w: k.w, h: k.h, punkt }); }
      const jetzt = glas && tick !== null ? klingenderSchritt(k.bild.noten, tick) : null, gemalt = `${glas}|${jetzt}`;
      if (gemalt === k.gemalt) return;
      k.gemalt = gemalt;
      maleKachel(k.noten, k.bild, { glas, fenster, punkt, jetzt, linie: ton('display-signal'), grau: ton('gedaempft'), farbe: (spur) => ton(glasFarbe(`var(--${farben.get(spur)})`).slice(6, -1)) });
    });
  }
  /** Im nächsten Bild auf den neuen Stand. Ohne Muster ist die Leiste nicht da, darum fragt das hier nicht nach ihrer Breite. */
  const bestelle = () => { if (!bild && !leiste.hidden) bild = requestAnimationFrame(() => { bild = 0; zeichne(); }); };
  const zuSehen = () => leiste.isConnected && kacheln[0].w > 0;

  // ── Legen ──
  let reiheNr = Promise.resolve(), sollStarten = false;
  /** Reiht einen Druck ein. Die Kachel sagt sofort, dass etwas kommt; getan wird es auf dem Stand, den der vorige Druck hinterließ.
   * Stand das Stück, spielt es mit dem ersten los, einmal für alle, die schon warten: Die nächsten kommen dann im Lauf dazu. */
  function lege(aufgabe, gewuenscht = null) {
    const m = muster();
    if (!m || kommt.has(aufgabe) || !studio.katalog()) return;
    if (!spielt()) sollStarten = true;
    kommt.set(aufgabe, m); zeichne();
    reiheNr = reiheNr.then(() => tue(aufgabe, m, gewuenscht)).then(async (da) => {
      if (!da) return;
      kommt.delete(aufgabe); zeichne();
      waehle(rechne(schreibweg.projekt(), m).find((s) => s.id === aufgabe)?.spuren[0]);
      if (sollStarten) { sollStarten = false; await starte(); }
    }).catch((e) => editor.klage(`${kachelVon(aufgabe).name} kam nicht dazu: ${e?.message ?? e}`)).finally(() => { kommt.delete(aufgabe); zeichne(); });
  }
  /** Je Fassung dieselben Kennungen: Der Schreibweg rechnet eine Änderung mehrmals, bis sie gesichert ist. */
  const kennungen = () => { const lauf = crypto.randomUUID(); return () => { let i = 0; return () => `seq-note:${lauf}-${i++}`; }; };
  /** `wunsch` ist die Nummer eines Vorschlags; ohne ihn kommt, was nebenan spielt, sonst der erste. */
  async function tue(aufgabe, m, gewuenscht) {
    await schreibweg.fertig();
    const p = schreibweg.projekt(), s = rechne(p, m).find((x) => x.id === aufgabe), ids = kennungen(), voll = !!s?.spuren.length;
    if (!s || (voll && (!s.eigen || gewuenscht === null))) return false;
    if (gewuenscht === null) {
      const da = woanders(p, 'global', m, aufgabe, zuletzt.get(aufgabe));
      if (da) { await schreibweg.dokument((x) => vonWoanders(x, { muster: m, quelle: da, neueId: ids() })); return true; }
    }
    const nr = gewuenscht ?? 0, ohne = (x) => (voll ? ohneNoten(x, m, s.spuren) : x), fuehrt = (x) => kickFuehrt(x, m, FUNDAMENT.duck);
    if (istTrommel(aufgabe)) {
      const geraet = trommelGeraet(p, m), wunsch = (x, g, nummer) => trommelLegen(ohne(x), { muster: m, aufgabe, nr: nummer, geraet: g, neueId: ids() });
      // Fehlt dem Gerät die Trommel für diesen Vorschlag, gilt der nächste, für den es eine hat.
      const passt = geraet ? VORSCHLAEGE[aufgabe].map((_, i) => (nr + i) % VORSCHLAEGE[aufgabe].length).find((i) => wunsch(p, geraet, i)) : undefined;
      if (passt !== undefined) { await schreibweg.dokument((x) => { const w = wunsch(x, geraet, passt); return w && fuehrt(w.projekt); }); return true; }
      // Die erste Kick eines Stücks geht mit seinem Tempo mit, wie in „Kick und Bass“.
      const fahrtMs = fundamentFahrt(p.globalSequencer.state.tempoBpm), mitTempo = (x, kick) => (aufgabe !== 'kick' || x.extensions.fundament ? x : { ...x, extensions: { ...x.extensions, fundament: { kick, fahrtMs } } });
      return setzeEin(eintrag(FUNDAMENT.kick.kennung), p, m, { noten: [], taten: (g) => [{ tat: 'geraetWerte', geraet: g.id, werte: { kick: { 'vcokick.sweepMs': fahrtMs } } }],
        danach: (x, spuren) => fuehrt(wunsch(mitTempo(x, spuren.kick), geraeteListe(x).at(-1), nr).projekt) });
    }
    const v = VORSCHLAEGE[aufgabe][nr], e = eintrag(v.kennung);
    if (!e) throw new Error(`der Klang „${v.name}“ fehlt in dieser Fassung`);
    const { rolle, tonVon, tonBis } = studio.katalog().geraetearten.find((a) => a.art === v.art).rollen[0];
    const noten = (x) => klangNoten(ohne(x), { muster: m, vorschlag: v, rolle, umfang: [tonVon, tonBis] }), wie = { muster: m, aufgabe, nr, eintrag: e };
    // Spielt das alte Gerät nur hier, bekommt es den neuen Klang oder macht Platz; sonst gehen nur seine Noten aus diesem Muster.
    const alt = voll ? geraeteListe(p).find((g) => g.rollen?.some((r) => s.spuren.includes(r.spur))) : null, nurHier = alt && !p.patterns.some((x) => x.id !== m && x.notes.some((n) => s.spuren.includes(n.trackId)));
    if (nurHier && alt.art === v.art) {
      await schreibweg.dokument((x) => klangWechseln(x, { ...wie, geraet: alt, katalog: studio.katalog(), noten: noten(x), neueId: ids() }));
      return true;
    }
    // Das erste Gerät eines Stücks und den Tausch gegen eine andere Art überlässt die Kachel der Engine.
    if (!nurHier && p.extensions?.beatgeraete) {
      if (p.globalSequencer.trackIds.length >= SEQ_MAX_STIMMEN) throw new Error(`es sind schon ${SEQ_MAX_STIMMEN} Spuren`);
      holeTeile([v.kennung]);
      const teil = await teile.get(v.kennung), kennung = crypto.randomUUID().slice(0, 8);
      await editor.spurenEinsetzen((x) => fuehrt(klangEinsetzen(ohne(x), { ...wie, teil, kennung, noten: noten(x), neueId: ids() })));
      return true;
    }
    return setzeEin(e, p, m, { statt: nurHier ? alt.id : null, ticks: klangLaenge(p, m), noten: noten(p),
      taten: (g) => { const db = klangPegel(v, e, rolle); return db === (e.preset?.pegelDb?.[rolle] ?? 0) ? [] : [{ tat: 'geraetWerte', geraet: g.id, pegelDb: { [rolle]: db } }]; },
      danach: (x, spuren) => fuehrt(klangFertig(ohne(x), { muster: m, aufgabe, nr, spuren: Object.values(spuren) })) });
  }
  /** Klänge, die die Engine schon gebaut hat: Kennung → Versprechen auf Gerät und Spur. */
  const teile = new Map();
  function holeTeile(kennungen) {
    const neu = kennungen.filter((k) => !teile.has(k) && eintrag(k));
    if (!neu.length) return;
    const alle = bauteile({ holen: studio.holen }, neu.map(eintrag));
    // Ging es schief, sagt es der Druck, der darauf wartet; der nächste fragt neu.
    for (const k of neu) { const teil = alle.then((m) => m.get(k)); teil.catch(() => teile.delete(k)); teile.set(k, teil); }
  }
  // Kommt die Hand in die Nähe, baut die Engine die ersten Klänge schon einmal. Der Druck kostet dann nur noch das Schreiben.
  leiste.addEventListener('pointerenter', () => { if (studio.katalog()) holeTeile(BESETZUNG.filter((r) => !istTrommel(r.id)).map((r) => VORSCHLAEGE[r.id][0].kennung)); });
  /**
   * Ein Gerät dazu: Die Engine setzt es in einer Kopie ein, dann kommt alles in einem Schritt ins Stück. Ein Bausatz bleibt im Raster
   * eine Zeile.
   */
  async function setzeEin(e, p, m, o) {
    for (let versuch = 0; ; versuch++) {
      // In einem Stück, in dem noch nichts steht, gehen die einfachen Spuren dabei, wie in „Kick und Bass“: Leer stünden sie über der, die
      // klingt.
      const raeumen = !p.extensions?.beatgeraete && !p.patterns.some((x) => x.notes.length);
      const lokal = await alsNeueSpur({ holen: studio.holen }, e, studio.katalog(), p, { muster: m, tonart: null, raeumen, ...o });
      if (lokal(schreibweg.projekt())) { await editor.spurenEinsetzen(lokal); return true; }
      if (versuch) throw new Error('das Stück ändert sich gerade');
      await schreibweg.fertig(); p = schreibweg.projekt();
    }
  }
  const spurNummer = (id) => { try { return seqBesitzer(schreibweg.projekt(), 'global').spuren.findIndex((t) => t.id === id); } catch { return -1; } };
  /** Wählt die Spur, sobald die Engine sie kennt: Das Dock zeigt ihr Gerät, das Raster ihre Zeile. */
  function waehle(id, runde = 0) {
    const nr = spurNummer(id);
    if (nr >= 0 && nr < studio.stimmen() && editor.darfWechseln({ still: true })) studio.waehle(nr);
    else if (nr >= 0 && runde < 100) setTimeout(waehle, 30, id, runde + 1);
  }
  /** Spielt es los, und wartet, bis es läuft. Der Knopf heißt im Lauf „Stopp“, darum wird erst gefragt. */
  async function starte() {
    const frei = async () => { for (const ende = performance.now() + 5000; !editor.darfWechseln({ still: true }) && performance.now() < ende;) await new Promise((ok) => { setTimeout(ok, 16); }); };
    await frei();
    const knopf = karte.querySelector('#seq-start');
    if (spielt() || !knopf || knopf.disabled) return;
    knopf.click();
    await frei();
  }

  // ── Spielen ──
  /** Was gerade gedrückt ist: Aufgabe → Spuren, was geschaltet wird und seit wann. Zwei Kacheln zugleich sind zwei Griffe. */
  const griffe = new Map();
  function druecke(aufgabe) {
    const s = zustandVon(aufgabe);
    if (!s || kommt.has(aufgabe) || griffe.has(aufgabe)) return;
    if (s.zustand === 'leer') { lege(aufgabe); return; }
    // Schweigt sie nur neben einem Solo, kommt sie zu den Solos dazu.
    const g = { spuren: s.spuren, art: s.solo ? 'solo' : 'stumm', an: s.solo || s.zustand === 'klingt', seit: performance.now() };
    griffe.set(aufgabe, g);
    kachelVon(aufgabe).kachel.dataset.griff = '';
    spurpegel.wischen(g.art, g.spuren, g.an, '', false, aufgabe);
    zeichne();
  }
  function loslassen(aufgabe, gilt = true) {
    const g = griffe.get(aufgabe);
    if (!g) return;
    griffe.delete(aufgabe);
    delete kachelVon(aufgabe).kachel.dataset.griff;
    // Kurz: Es bleibt so, ein Schritt zurück.
    spurpegel.wischen(g.art, gilt && performance.now() - g.seit < HALTEN_MS ? g.spuren : [], g.an, kachelVon(aufgabe).name, true, aufgabe);
    zeichne();
  }
  const allesLos = () => { for (const aufgabe of [...griffe.keys()]) loslassen(aufgabe, false); };
  for (const k of kacheln) {
    k.taste.addEventListener('pointerdown', (e) => { if (e.button !== 0) return; try { k.taste.setPointerCapture(e.pointerId); } catch { /* der Zeiger ist schon weg */ } druecke(k.id); });
    k.taste.addEventListener('pointerup', () => loslassen(k.id));
    k.taste.addEventListener('pointercancel', () => loslassen(k.id, false));
    // Eingabe und Leertaste auf der Kachel: ein kurzer Druck. Der Klick nach einem Zeiger ist schon getan.
    k.taste.addEventListener('click', (e) => { if (e.detail === 0) { druecke(k.id); loslassen(k.id); } });
  }
  // Umschalt und 1 bis 8, überall im Studio. Wer über einem Regler mit Fahrtschleife steht, stellt damit ihre Länge.
  const tasten = new Map();
  karte.addEventListener('keydown', (e) => {
    const nr = aufgabenTaste(e);
    if (nr === null || !zuSehen() || !stand.length) return;
    e.preventDefault(); e.stopPropagation();
    if (e.repeat) return;
    tasten.set(e.code, BESETZUNG[nr - 1].id); druecke(BESETZUNG[nr - 1].id);
  });
  const fenster = karte.ownerDocument?.defaultView ?? globalThis;
  fenster.addEventListener('keyup', (e) => { const aufgabe = tasten.get(e.code); if (aufgabe) { tasten.delete(e.code); loslassen(aufgabe); } }, true);
  fenster.addEventListener('blur', () => { tasten.clear(); allesLos(); });

  // ── Menü ──
  function menue(aufgabe, knopf) {
    const s = zustandVon(aufgabe);
    if (!s || kommt.has(aufgabe)) return;
    const [spur] = s.spuren, zeige = (reiter) => { waehle(spur); studio.waehleReiter(reiter); };
    zeigeMenue(knopf, [
      ...(spur ? [{ text: 'Gerät öffnen', tat: () => zeige('geraet') }, { text: 'Noten öffnen', tat: () => zeige('noten') }] : []),
      ...(!spur || s.eigen ? VORSCHLAEGE[aufgabe].map((v, i) => ({ text: `${v.name}${s.eigen?.nr === i ? ' (liegt hier)' : ''}`, tat: () => { if (s.eigen?.nr !== i) lege(aufgabe, i); } })) : []),
      ...(spur ? [{ text: 'Aus dem Muster nehmen', gefahr: true, tat: () => nimm(aufgabe) }] : []),
    ], { name: s.name });
  }
  /** Nimmt die Aufgabe aus diesem Muster. Ein Gerät, das die Kachel selbst angelegt hat und das sonst nirgends spielt, geht ganz. */
  function nimm(aufgabe) {
    const m = muster();
    reiheNr = reiheNr.then(async () => {
      await schreibweg.fertig();
      const p = schreibweg.projekt(), s = rechne(p, m).find((x) => x.id === aufgabe);
      if (!s?.spuren.length) return;
      const g = geraeteListe(p).find((x) => x.rollen?.some((r) => s.spuren.includes(r.spur))), sonst = p.patterns.some((x) => x.id !== m && x.notes.some((n) => s.spuren.includes(n.trackId)));
      if (g && !istTrommel(aufgabe) && !sonst && s.spuren.every((id) => p.extensions?.besetzung?.spuren?.[id])) await editor.geraetTat({ tat: 'geraetEntfernen', geraet: g.id, spurenBehalten: false });
      else await schreibweg.dokument((x) => ohneNoten(x, m, s.spuren));
    }).catch((e) => editor.klage(`${kachelVon(aufgabe).name} blieb: ${e?.message ?? e}`)).finally(zeichne);
  }

  // ── Ein und aus ──
  const schalter = baue('button', 'seq-symbolknopf sb-schalter'); schalter.type = 'button';
  schalter.append(symbol('pads', 16));
  let an = true;
  try { an = globalThis.localStorage?.getItem(MERKER) !== 'aus'; } catch { /* Gesperrte Ablage: sie steht da. */ }
  function zeigeSchalter() {
    const satz = an ? 'Besetzung ausblenden' : 'Besetzung zeigen: acht Kacheln, die den Beat bauen und spielen';
    leiste.hidden = !an; schalter.setAttribute('aria-pressed', String(an)); schalter.setAttribute('aria-label', satz); schalter.title = satz;
  }
  schalter.addEventListener('click', () => { an = !an; zeigeSchalter(); bestelle(); try { globalThis.localStorage?.setItem(MERKER, an ? 'an' : 'aus'); } catch {  } });
  zeigeSchalter();

  schreibweg.abonniere(bestelle); spurpegel.abonniere(bestelle);
  let gezeigt = null;
  // Der Ort meldet jeden Schritt: Dann wird hell, was eben einsetzt.
  ort.abonniere((o) => { if (o?.musterId !== gezeigt) { gezeigt = o?.musterId; allesLos(); bestelle(); } else if (zuSehen()) male(); });
  const waechter = new ResizeObserver((liste) => {
    const dpr = globalThis.devicePixelRatio || 1;
    for (const e of liste) { const k = kacheln.find((x) => x.noten === e.target), g = e.devicePixelContentBoxSize?.[0], r = e.contentRect; k.w = g ? g.inlineSize : Math.round(r.width * dpr); k.h = g ? g.blockSize : Math.round(r.height * dpr); if (k.w) { k.noten.width = k.w; k.noten.height = k.h; k.gemalt = ''; } }
    bestelle();
  });
  for (const k of kacheln) { try { waechter.observe(k.noten, { box: 'device-pixel-content-box' }); } catch { waechter.observe(k.noten); } }
  new MutationObserver(() => { toene = new Map(); for (const k of kacheln) k.gemalt = ''; bestelle(); }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
  return { leiste, schalter, dropPlatz };
}
