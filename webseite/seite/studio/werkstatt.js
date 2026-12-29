// Die Werkstatt hinter der Tür (`studio.js`): das echte Gerätefenster des Programms, die Klaviatur und eines der drei Stücke. Das Gerät im
// Bild übernimmt darin die Rolle, die es spielen kann, mit den Noten des Stücks (`band.js`); alle anderen spielen wie im Original.
import { abonniere } from '../programm/js/abgriff.js';
import { setzeAufnahmewahl } from '../programm/js/aufnahmewahl.js';
import { gibDatei } from '../programm/js/datei-einwurf.js';
import { erstelleFensterebene } from '../programm/js/geraet-fensterebene.js';
import { ladeKatalog } from '../programm/js/geraet-katalog.js';
import { ruesteHandWache } from '../programm/js/live-zug.js';
import { erstelleOrt, ortText } from '../programm/js/seq-ort.js';
import { ruesteSymbole } from '../programm/js/symbole.js';
import { erstelleTastenrecht } from '../programm/js/tastenrecht.js';
import { melde } from '../programm/js/websocket.js';
import { erstelleAufnahmen, UEBUNG } from './aufnahmen.js';
import { BAENKE, baenkeFuer, bankStand, ladeBank } from './baenke.js';
import { klingende } from './band.js';
import { erstelleStueck, MUSTER_ID } from './stueck.js';
import { erstelleTasten } from './tasten.js';
import { TEXT } from './texte.js';
import { starteWerk } from './werk.js';

const WO = new URL('./', import.meta.url), ERSTES = 'spacerace';
const el = (name, klasse) => { const e = document.createElement(name); if (klasse) e.className = klasse; return e; };
const holeStueck = async (kennung) => { const a = await fetch(new URL(`stueck-${kennung}.json`, WO)); if (!a.ok) throw new Error(`stueck-${kennung}.json: ${a.status}`); return a.json(); };

/**
 * Baut alles einmal auf. `kontext`: der Ton, den der Druck des Besuchers schon geweckt hat. `netz`: der Satz, wenn etwas nicht ankam.
 */
export async function baueWerkstatt(wurzel, { kontext, netz, beiLauf }) {
  if (!kontext) throw new Error('Dieser Browser kennt keinen Ton.');
  const [antwortKatalog, erstes] = await Promise.all([ladeKatalog({ holen: () => fetch(new URL('katalog.json', WO)) }), holeStueck(ERSTES)]);
  if (!antwortKatalog.ok) throw new Error(antwortKatalog.satz);
  ruesteSymbole();
  const teil = (name) => wurzel.querySelector(`[data-teil="${name}"]`);

  // ── Stand ───────────────────────────────────────────────────────────────────
  let laufend = ERSTES, gewuenscht = ERSTES, stelltUm = false, werk = null, werkKommt = null, spielt = false, solo = false, auf = false;
  /** Das Gerät im Bild, die Rolle, die es im laufenden Stück spielt, und ob es schon mitspielt: Fehlen noch Aufnahmen, spielt das Original weiter. */
  let bild = { art: '', rolle: '', geraet: '' }, dabei = false;
  /** Weckt den Ton im selben Augenblick wie der Druck. */
  let will = false;
  const wecke = () => {
    if (kontext.state === 'running') return;
    will = true;
    kontext.resume().then(() => { will = false; }, () => {});
  };
  // Ein Finger darf den Ton erst beim Loslassen wecken: So wollen es die Browser am Handy.
  for (const wann of ['pointerup', 'touchend', 'click']) wurzel.addEventListener(wann, () => { if (will) wecke(); }, { capture: true, passive: true });
  /** Tasten, die schon liegen, während der Kern noch lädt: Wer dann noch drückt, hört seinen Ton. */
  const liegt = new Map();
  function erst(wer, tat) { liegt.set(wer, tat); werkDa().then((w) => { for (const t of liegt.values()) t(w); liegt.clear(); }, () => liegt.clear()); }

  const aufnahmen = erstelleAufnahmen({ wo: WO, werkDa: () => werkDa(), beiSatz: (s) => sage(s, 6000) });
  const stueck = erstelleStueck(antwortKatalog.katalog, { beiAenderung: () => abgleich(), kennt: aufnahmen.kennt }), { arten } = stueck;
  stueck.nimm(ERSTES, erstes);
  const spurNr = (id) => stueck.projekt().globalSequencer.trackIds.indexOf(id);

  // ── Wer spielt ──────────────────────────────────────────────────────────────
  /** Die Rolle, die ein Gerät im laufenden Stück spielen kann; am liebsten eine, die es im Original spielt. */
  const rolleFuer = (art) => { const kann = stueck.band().rollen.filter((r) => r.besetzung.some((b) => b.art === art)); return kann.find((r) => stueck.start()[r.id].includes(art)) ?? kann[0]; };
  let merk = { notes: null, marke: '', noten: [], kick: null };
  /** Die Noten, die gespielt werden, und die Kick, deren Schlag alles andere wegdrückt. Dieselbe Liste, solange sich nichts ändert. */
  function klang() {
    const p = stueck.projekt(), { notes } = p.patterns[0], wahl = { ...stueck.start() }, r = stueck.band().rollen.find((x) => x.id === bild.rolle);
    if (dabei) wahl[r.id] = r.zugleich ? [...new Set([...wahl[r.id], bild.art])] : [bild.art];
    let { spuren, kick } = klingende(p, wahl);
    if (solo) { const nur = new Set(stueck.geraet(bild.geraet).rollen.map((x) => x.spur)); spuren = new Set([...spuren].filter((x) => nur.has(x))); if (!nur.has(kick)) kick = null; }
    const marke = `${laufend}|${[...spuren].join()}`;
    if (merk.notes !== notes || merk.marke !== marke) merk = { notes, marke, kick, noten: notes.filter((n) => spuren.has(n.trackId)) };
    return merk;
  }
  /** Nach jeder Änderung am Stück oder an der Besetzung: Klaviatur und Kern auf denselben Stand. */
  function abgleich() {
    const { rollen } = stueck.geraet(bild.geraet);
    tasten.muster(klang().noten, arten.get(bild.art).rollen.map((r) => rollen.find((x) => x.rolle === r.rolle)?.spur).filter(Boolean));
    if (!werk || stelltUm) return;
    werk.gleicheAb(stueck.projekt(), klang());
    // Ein anderer Klang kann andere Aufnahmen brauchen; Kokytos bekommt neue Schnitte und eine neue Stimme.
    if (dabei && !liegen() && !baenkeImBild().some((n) => BAENKE[n].zustand === 'fehlt')) void setzeEin(); else if (bild.art === 'slicer') void aufnahmen.gleicheAb(stueck.projekt(), kokytos(), werk);
  }

  // ── Aufnahmen ───────────────────────────────────────────────────────────────
  const kokytos = () => stueck.projekt().extensions.beatgeraete.liste.find((g) => g.art === 'slicer').rollen[0].spur;
  /** Welche Klangbänke diese Geräte mit ihrem jetzigen Klang brauchen. */
  function baenkeVon(geraete) {
    const art = new Map(geraete.flatMap((g) => g.rollen.map((r) => [r.spur, g.art]))), nr = new Set();
    for (const t of stueck.projekt().tracks) if (art.has(t.id)) for (const n of baenkeFuer(art.get(t.id), t.content.instrument.parameters)) nr.add(n);
    return [...nr];
  }
  const baenkeImBild = () => baenkeVon([stueck.geraet(bild.geraet)]);
  /** Was schon das Original braucht (den Frauenchor in SpaceDrive), kommt nebenher: Es setzt ein, sobald es da ist. */
  function holeOriginal() {
    const geraete = stueck.band().rollen.flatMap((r) => r.besetzung.filter((b) => stueck.start()[r.id].includes(b.art)).flatMap((b) => b.geraete.map(stueck.geraet)));
    for (const n of baenkeVon(geraete)) void ladeBank(n, werk, WO, () => {});
  }
  let chorDa = false;
  /** Liegt alles im Kern, was das Gerät im Bild zum Klingen braucht? */
  const liegen = () => { const nr = baenkeImBild(); return nr.every((n) => BAENKE[n].zustand === 'bereit') && (bild.art !== 'slicer' || (aufnahmen.liegt() && (chorDa || !nr.length))); };
  const linie = (anteil) => { if (anteil === null) delete wurzel.dataset.holt; else { wurzel.dataset.holt = 'true'; wurzel.style.setProperty('--geladen', anteil.toFixed(3)); } };
  /** Für wen gerade Aufnahmen unterwegs sind: Ein zweiter Ruf wartet nicht noch einmal. */
  let holtFuer = null;
  /** Gibt dem Gerät im Bild seine Rolle. Fehlen ihm noch Aufnahmen, spielt das bisherige weiter, bis sie da sind. */
  async function setzeEin() {
    const dies = bild;
    if (liegen()) { dabei = true; linie(null); abgleich(); return; }
    if (holtFuer === dies) return;
    holtFuer = dies;
    const nr = baenkeImBild(), ganz = nr.reduce((s, n) => s + BAENKE[n].mib, 0);
    const stand = () => { if (bild === dies) linie(nr.length ? Math.min(1, nr.reduce((s, n) => s + (BAENKE[n].zustand === 'bereit' ? BAENKE[n].mib : BAENKE[n].bytes / 1e6), 0) / ganz) : null); };
    try {
      const w = await werkDa();
      await Promise.all(nr.map((n) => ladeBank(n, w, WO, stand)));
      if (dies.art === 'slicer') {
        await aufnahmen.gleicheAb(stueck.projekt(), kokytos(), w);
        if (nr.length && BAENKE[0].zustand === 'bereit' && !chorDa) { chorDa = true; await w.mitPause(() => w.traeger()); }
      }
    } catch (fehler) { console.error(fehler); }
    if (bild !== dies) return;
    linie(null);
    dabei = liegen();
    if (dabei) abgleich();
    holtFuer = null;
    if (dabei) return;
    if (baenkeImBild().join() !== nr.join()) void setzeEin(); else sage(netz, 8000);
  }

  // ── Das Gerätefenster ───────────────────────────────────────────────────────
  const buehne = teil('fenster'), wirt = el('div', 'dock-geraet-front');
  buehne.replaceChildren(wirt);
  const ort = erstelleOrt(), sends = new Map();
  const antwort = (j) => new Response(JSON.stringify(j), { headers: { 'Content-Type': 'application/json' } });
  /** Die Wege, die im Programm zur Engine gehen. Eigene Klänge sichert hier niemand. */
  async function holen(adresse) {
    const u = new URL(adresse, location.href);
    if (u.pathname.endsWith('/beatgeraet-presets')) return antwort({ eigene: [] });
    if (u.pathname.endsWith('/klangbaenke')) return antwort({ baenke: bankStand() });
    return await aufnahmen.antworte(u) ?? new Response('', { status: 404 });
  }
  const SPUR_NAMEN = { kick: 0, snare: 1, hihat: 2, bass: 3 };
  const sende = (b) => {
    if (aufnahmen.befehl(b)) return true;
    if (b.type === 'seqVoiceSend') sends.set(SPUR_NAMEN[b.stimme] ?? Number(b.stimme), b.send);
    if (b.type === 'seqGeraetSchnipsel') { if (werk) aufnahmen.live(SPUR_NAMEN[b.stimme] ?? Number(b.stimme), b.schnipsel, werk); return true; }
    if (b.type === 'seqNoteAn') wecke();
    if (werk) return werk.befehl(b);
    const wer = `f${b.stimme}/`;
    if (b.type === 'seqNoteAn') erst(wer + b.note, (w) => w.befehl(b));
    else if (b.type === 'seqNoteAus') { for (const k of [...liegt.keys()]) if (b.note == null ? k.startsWith(wer) : k === wer + b.note) liegt.delete(k); }
    else werkDa().then((w) => w.befehl(b), () => {});
    return true;
  };
  const tasten = erstelleTasten(teil('tasten'), {
    // Ohne Umweg, wenn das Werk schon steht: Manche Browser wecken den Ton nur im selben Augenblick wie den Druck.
    an: (spur, ton, staerke) => { wecke(); if (werk) werk.an(spur, ton, staerke); else erst(`t${spur}/${ton}`, (w) => w.an(spur, ton, staerke)); },
    ab: (spur, ton) => { if (werk) werk.ab(spur, ton); else liegt.delete(`t${spur}/${ton}`); },
  });
  const ebene = erstelleFensterebene(wurzel, { katalog: stueck.katalog, schreibweg: stueck.schreibweg, sende, ort, ortText, holen, klaviatur: tasten, klangGeaendert: () => { stueck.setzeRaum(sends); sends.clear(); } });
  // Die Naht liegt weit über der Seite: So löst auch ein Druck auf eine Pfeiltaste das Gerät nie aus seinem Platz.
  ebene.dockAn({ wirt, naht: { getBoundingClientRect: () => ({ top: -1e6 }) }, zeigen: (g, rolle) => ebene.dockZeige(g.id, rolle), beiRolle() {}, beiFrei() {} });
  ruesteHandWache(document);
  // Nach der Maus gehören die Tasten wieder Klaviatur und Blättern: Ein Schritt, der den Fokus behielte, nähme Buchstaben als Töne ins Muster.
  buehne.addEventListener('click', (e) => { const k = document.activeElement; if (e.detail > 0 && buehne.contains(k) && k.matches('button, [role="button"], [role="gridcell"], .schritt, .tz-zelle')) k.blur(); });

  const gesehen = new Set();
  let baut = 0;
  /** Zeigt das Gerät im übernächsten Bild: Name und Ton sind dann schon da, und wer schnell weiterblättert, wartet nicht auf jedes Fenster. */
  function zeigeBald() { cancelAnimationFrame(baut); baut = requestAnimationFrame(() => { baut = requestAnimationFrame(zeigeGeraet); }); }
  function zeigeGeraet() {
    cancelAnimationFrame(baut);
    const g = stueck.geraet(bild.geraet), a = arten.get(bild.art), { notes } = stueck.projekt().patterns[0], wer = `${laufend}/${g.id}`;
    stueck.stelleKlaenge(g.id);
    ebene.dockZeige(g.id, gesehen.has(wer) ? null : g.rollen.find((r) => notes.some((n) => n.trackId === r.spur))?.rolle ?? null);
    gesehen.add(wer);
    // Hier wird kein Fenster verschoben: Sein Griff ist kein Ziel für Tab.
    for (const k of buehne.querySelectorAll('.geraet-griff[tabindex]')) k.removeAttribute('tabindex');
    const mit = a.rollen.map((r) => [r, g.rollen.find((x) => x.rolle === r.rolle)?.spur]).filter(([, spur]) => spur), ids = mit.map(([, spur]) => spur);
    tasten.zeige({ ...a, rollen: mit.map(([r]) => r) }, ids.map(spurNr), notes.filter((n) => ids.includes(n.trackId)).map((n) => n.pitch));
    abgleich();
  }
  /** Ein anderes Gerät ins Bild; das vorige gibt seine Rolle zurück. Spielen im Stück zwei Geräte dieser Art die Rolle, ist es das erste. */
  function waehle(art) {
    const r = rolleFuer(art);
    bild = { art, rolle: r.id, geraet: r.besetzung.find((b) => b.art === art).geraete[0] };
    dabei = false;
  }
  /** Dasselbe mit Ton und Fenster: Zu hören ist es sofort. */
  function stelle(art) {
    waehle(art);
    for (const n of baenkeImBild()) if (BAENKE[n].zustand === 'fehlt') BAENKE[n].zustand = 'ruht';   // beim Öffnen noch ein Versuch
    void setzeEin();
    if (!dabei) abgleich();
    zeigeBald();
  }

  // ── Eigene Dateien für Kokytos ──────────────────────────────────────────────
  async function mitDatei(file, tat) {
    try { tat(await aufnahmen.nimmDatei(file)); } catch (fehler) { console.error(fehler); sage(TEXT.keinTon(file.name), 6000); }
  }
  setzeAufnahmewahl(({ waehle }) => {
    const f = el('input'); f.type = 'file'; f.accept = 'audio/*';
    f.addEventListener('change', () => { if (f.files[0]) void mitDatei(f.files[0], waehle); });
    f.click();
  });
  wurzel.addEventListener('dragover', (e) => { if (bild.art === 'slicer' && e.dataTransfer?.types.includes('Files')) { e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; } });
  wurzel.addEventListener('drop', (e) => {
    const file = bild.art === 'slicer' ? e.dataTransfer?.files[0] : null;
    if (!file) return;
    e.preventDefault();
    const feld = wurzel.querySelector('.gf-kokytos .ks') ?? e.target;
    void mitDatei(file, (d) => gibDatei(feld, d));
  });

  // ── Kopfzeile ───────────────────────────────────────────────────────────────
  const start = teil('start'), laut = teil('laut'), soloTaste = teil('solo'), meldung = teil('hinweis'), titel = [...teil('titelwahl').children];
  let sageUhr = 0;
  /** Ein Satz unter der Kopfzeile, nur wenn etwas nicht geht; nach `ms` geht er wieder. */
  function sage(satz, ms) {
    clearTimeout(sageUhr);
    meldung.textContent = satz; meldung.hidden = false;
    sageUhr = setTimeout(() => { meldung.hidden = true; }, ms);
  }
  async function spiele(ja) {
    if (ja === spielt) return;
    spielt = ja;
    wurzel.dataset.spielt = String(ja);
    beiLauf(ja);
    regt();
    if (!ja) { werk?.halte(); return; }
    try { const w = await werkDa(); if (spielt) { await w.starte(); if (!spielt) w.halte(); } } catch (fehler) { console.error(fehler); if (spielt) void spiele(false); sage(netz, 8000); }
  }
  start.addEventListener('click', () => { if (!spielt) wecke(); void spiele(!spielt); start.blur(); });
  function setzeSolo(ja) { solo = ja; soloTaste.setAttribute('aria-pressed', String(ja)); abgleich(); }
  soloTaste.addEventListener('click', () => { setzeSolo(!solo); soloTaste.blur(); });
  const lautWert = () => (Number(laut.value) / 100) ** 2, zeigeLaut = () => laut.style.setProperty('--wert', `${laut.value}%`);
  laut.addEventListener('input', () => { werk?.laut(lautWert()); zeigeLaut(); });
  zeigeLaut();
  // Die Leertaste, nach der Regel des Programms: Nach der Maus gehört sie dem Anhören, wer mit Tab auf einem Knopf steht, drückt den Knopf.
  const recht = erstelleTastenrecht(wurzel);
  document.addEventListener('keydown', (e) => {
    if (!auf || !recht.leertaste(e)) return;
    recht.nimm(e);
    if (e.repeat) return;
    if (!spielt) wecke();
    void spiele(!spielt);
  });

  // ── Welches Stück ───────────────────────────────────────────────────────────
  const zeigeTitel = () => { wurzel.dataset.stueck = gewuenscht; for (const k of titel) k.setAttribute('aria-pressed', String(k.value === gewuenscht)); };
  zeigeTitel();
  for (const k of titel) k.addEventListener('click', () => { void nimmStueck(k.value); k.blur(); });
  let reihe = Promise.resolve();
  /** Wechselt das Stück, auch im Lauf: Das alte geht weich aus, das neue beginnt an seinem ersten Takt. Bis es da ist, spielt das alte. */
  function nimmStueck(kennung) {
    if (kennung === gewuenscht) return reihe;
    gewuenscht = kennung;
    zeigeTitel();
    const daten = stueck.kennt(kennung) ? null : holeStueck(kennung);
    daten?.catch(() => {});
    reihe = reihe.then(async () => {
      let neu;
      try { neu = await daten; } catch (fehler) { console.error(fehler); if (gewuenscht === kennung) { gewuenscht = laufend; zeigeTitel(); sage(netz, 8000); } return; }
      if (gewuenscht !== kennung || laufend === kennung) return;
      const wechsle = () => { laufend = kennung; stueck.nimm(kennung, neu); ebene.projektGewechselt(stueck.projekt().id); waehle(bild.art); };
      if (!werk) { wechsle(); stelle(bild.art); return; }
      stelltUm = true;
      try {
        await werk.wechsle(async () => {
          wechsle();
          dabei = bild.art !== 'slicer' && liegen();
          legeStueck();
          // In dieser Pause stört auch die lange Arbeit nicht: Kokytos bekommt seine Aufnahme gleich mit.
          const stimme = aufnahmen.kennt(UEBUNG.pfad) ? aufnahmen.gleicheAb(stueck.projekt(), kokytos(), werk, { still: true }) : null;
          zeigeGeraet();
          await stimme;
        });
      } finally { stelltUm = false; }
      holeOriginal();
      if (dabei) abgleich(); else void setzeEin();
    });
    return reihe;
  }
  function legeStueck() { aufnahmen.vergiss(); werk.lege(stueck.projekt(), klang()); }

  // ── Das Werk ────────────────────────────────────────────────────────────────
  /** Baut den Ton auf, einmal. Das Fenster wartet nicht darauf. */
  function werkDa() {
    werkKommt ??= Promise.all([starteWerk({ ctx: kontext, katalog: stueck.katalog, wo: WO, beiUhr, beiFehler: (s) => console.error('Klangwerk:', s) }), aufnahmen.holeUebung().catch(() => {})]).then(([w]) => {
      werk = w;
      // Nimmt das System den Ton weg (ein Anruf), steht auch die Taste wieder auf „Anhören“.
      kontext.addEventListener('statechange', () => { if (spielt && kontext.state === 'interrupted') void spiele(false); });
      w.laut(lautWert());
      w.tafeln();
      legeStueck();
      // Kokytos bekommt seine Übungsstimme vor dem ersten Ton: Dann reißt später nichts, wenn es übernimmt.
      void aufnahmen.gleicheAb(stueck.projekt(), kokytos(), w, { still: true });
      holeOriginal();
      return w;
    }).catch((fehler) => { werkKommt = null; throw fehler; });
    return werkKommt;
  }
  function beiUhr(m) {
    if (performance.now() - beiUhr.gemeldet < 250) return;
    beiUhr.gemeldet = performance.now();
    const { audio, ...mehr } = aufnahmen.bericht();
    melde({ type: 'status', audio: { ausgabelatenzMs: werk ? werk.latenz() * 1000 : 0, ...audio }, ...mehr });
    if (spielt) schone(m.last);
  }
  beiUhr.gemeldet = 0;
  let schwer = 0, geschont = false;
  /** Kommt der Rechner drei Sekunden lang nicht nach, spielt nur noch das Gerät im Bild. Einmal; wer Solo wieder ausschaltet, will es so. */
  function schone(last) {
    schwer = last > 0.85 ? schwer + 1 : 0;
    if (schwer === 12 && !geschont && !solo) { geschont = true; setzeSolo(true); }
  }

  // ── Bild ────────────────────────────────────────────────────────────────────
  let rege = 0, warten = 0, geplant = false;
  /** Gezeichnet wird nur, solange das Blatt offen ist: jedes Bild, wenn etwas läuft oder eine Hand daran ist, sonst viermal in der Sekunde. */
  const plane = () => { if (!geplant) { geplant = true; requestAnimationFrame(zeichne); } };
  const regt = () => { rege = performance.now(); clearTimeout(warten); if (auf) plane(); };
  for (const wann of ['pointermove', 'pointerdown', 'wheel', 'focusin']) wurzel.addEventListener(wann, regt, { capture: true, passive: true });
  document.addEventListener('keydown', regt, { capture: true, passive: true });
  function zeichne(jetzt) {
    geplant = false;
    if (!auf) return;
    if (spielt || jetzt - rege < 4000) plane(); else warten = setTimeout(plane, 250);
    folge();
  }
  /** Fenster und Klaviatur auf die Stelle, die man gerade hört. */
  function folge() {
    const s = werk?.jetzt() ?? { tick: 0, laeuft: false }, laeuft = s.laeuft && spielt && !stelltUm, tick = laeuft ? s.tick : 0, klingt = laeuft ? MUSTER_ID : null, klingtTick = laeuft ? tick : null;
    ort.setze({ musterNr: 1, musterId: MUSTER_ID, laengeTicks: stueck.ticks(), tick, laeuft, spielt: laeuft, klingt, klingtTick, versatzMs: werk ? werk.latenz() * 1000 : 0 });
    ebene.zeichne({ laeuft, spielt: laeuft, tick, musterId: MUSTER_ID, klingt, klingtTick });
    tasten.leuchte(tick, laeuft);
  }

  const farben = () => `${document.documentElement.dataset.thema ?? ''}|${document.documentElement.dataset.wunsch ?? ''}`;
  let gefaerbt = farben();
  ort.setze({ musterNr: 1, musterId: MUSTER_ID, laengeTicks: stueck.ticks() });
  ebene.projektGewechselt(stueck.projekt().id);
  werkDa().catch((fehler) => console.error(fehler));
  const s = {
    spielt: () => spielt,
    /** Zeigt ein Gerät. Kommt das Blatt gerade erst auf, spielt es sofort los. */
    oeffne(art) {
      const war = auf;
      auf = true;
      wecke();
      if (farben() !== gefaerbt) { gefaerbt = farben(); ebene.projektGewechselt(stueck.projekt().id); if (art === bild.art) zeigeBald(); }
      if (art !== bild.art) stelle(art);
      regt();
      if (!war) void spiele(true);
    },
    schliesse() { auf = false; tasten.los(); void spiele(false); folge(); },
  };
  globalThis.hadesStudio = { ...s, spiele, nimmStueck, setzeSolo, stueck, werkDa, abonniere, klang, laufend: () => laufend, bild: () => ({ ...bild, dabei, solo }) };
  return s;
}
