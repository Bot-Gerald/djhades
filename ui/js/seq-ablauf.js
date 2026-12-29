// Der Reiter „Ablauf“: das ganze Stück auf einen Blick, von links nach rechts, und man malt hinein, wer wann schweigt.
//
// Oben die Muster in ihrer Reihenfolge (die Kette), jedes so breit, wie es dauert.
import { dockReiterAnmelden } from './seq-dock-register.js';
import { symbol } from './symbole.js';
import { trommelBild } from './trommel-symbole.js';
import { laeufer, schieber } from './leichte-anzeige.js';
import { imLeerlauf } from './leerlauf.js';
import { masse, stift } from './geraet-zeilen.js';
import { legeWort } from './leinwand-wort.js';
import { displayFarbe } from './geraet-fenster.js';
import { geraetBild, geraetKatalogFront, notenFarbe } from './seq-geraete-rack.js';
import { seqBesitzer } from './seq-projekt.js';
import { spurBild } from './seq-schrittraster.js';
import { GLIEDER_MAX, MAL_MAX, TAKT, ablaufGlieder, ablaufZeilen, dauerText, gliedAusMuster, gliedVersetzen, ketteTat, laeufe,
  musterNoten, notenStuecke, pauseSetzen, pausiert, stueckTakte, takteDerZeile, zeilenImStueck, zugleich } from './seq-ablauf-modell.js';
import { ruesteStueckfahrt } from './seq-ablauf-fahrt.js';
import { begleiteMitschnitt, gliederAusMitschnitt, mitschnittZiel, raffen } from './seq-mitschnitt.js';
import { bpmDerTeile } from './muster-tempo.js';
import { mixLokal, spurRumpf } from './seq-mixer-modell.js';
import { baueStueck } from './stueck-bau.js';

const PINSEL = Object.freeze([1, 4, 8, 16]);
/** So hoch ist eine Bahn mindestens und höchstens (px). */
const BAHN_MIN = 15, BAHN_MAX = 96;
/** Ab so viel Platz je Takt stehen Trommelschläge einzeln da, darunter als ruhige Fläche. */
const EINZELN_AB = 34;
const SCHRIFT = '500 11px Bahnschrift, "Segoe UI", sans-serif';
const ZUG_AB = 5;

const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });
const knopf = (klasse, satz, zeichen = null, wort = '') => {
  const k = baue('button', klasse);
  k.type = 'button'; k.title = satz; k.setAttribute('aria-label', satz);
  if (zeichen) k.append(symbol(zeichen, 15));
  if (wort) k.append(baue('span', '', wort));
  return k;
};
const setzeText = (el, text) => { if (el.textContent !== text) el.textContent = text; };
const klemme = (v, von, bis) => Math.min(bis, Math.max(von, v));
/** Der Hinweis an „Anders“ verspricht nur, was dieses Muster hergibt. */
const andersSatz = ({ form, antwort }) => (form || antwort ? `Anders: noch ein Wurf${form ? ' in anderer Folge und Länge' : ''}${antwort ? `${form ? ',' : ''} mit einem anderen zweiten Höhepunkt` : ''}`
  : 'Anders: Aus diesen Stimmen wird immer dasselbe Stück, nur die kurzen Lücken wandern');

export function ruesteAblauf(ziel, studio) {
  const weg = () => studio.schreibweg ?? null, adresse = () => studio.adresse?.() ?? 'global';
  const wurzel = baue('div', 'ablauf');

  // ── Werkzeugzeile ──
  const leiste = baue('div', 'ablauf-leiste');
  const an = knopf('ablauf-taste ablauf-an', 'Das Stück spielen: „Start“ beginnt vorn und geht durch alle Teile', 'ablauf', 'Stück spielen');
  const bauen = knopf('ablauf-taste ablauf-bauen', '', 'geruest', 'Stück bauen'), bauwort = bauen.querySelector('span'), bauzeichen = { false: bauen.children[0], true: symbol('chance', 15) };
  const mit = knopf('ablauf-taste ablauf-mit', 'Als Stück: alles, was seit dem ersten Ton gebaut und gespielt wurde, als fertiger Ablauf', 'verlauf', 'Als Stück'), mitwort = mit.querySelector('span');
  const pinselreihe = baue('div', 'ablauf-pinsel');
  pinselreihe.setAttribute('role', 'radiogroup'); pinselreihe.setAttribute('aria-label', 'So viele Takte nimmt ein Druck');
  pinselreihe.append(symbol('stift', 15));
  let pinsel = 4;
  const pinselknoepfe = PINSEL.map((n) => {
    const k = knopf('ablauf-taste', n === 1 ? 'Ein Druck nimmt einen Takt' : `Ein Druck nimmt ${n} Takte`, null, String(n));
    k.setAttribute('role', 'radio');
    k.addEventListener('click', () => { pinsel = n; pinselZeigen(); });
    pinselreihe.append(k);
    return [n, k];
  });
  const teil = baue('div', 'ablauf-teil');
  const weniger = knopf('ablauf-taste', 'Teil einmal weniger wiederholen', 'minus'), malwort = baue('output', 'ablauf-mal');
  const mehr = knopf('ablauf-taste', 'Teil einmal öfter wiederholen', 'plus'), doppelt = knopf('ablauf-taste', 'Teil verdoppeln, samt seinen Pausen', 'kopie');
  const raus = knopf('ablauf-taste', 'Teil aus dem Stück nehmen (Entf). Das Muster bleibt', 'weg');
  const dazu = knopf('ablauf-taste ablauf-dazu', 'Das gezeigte Muster ans Ende des Stücks hängen', 'plus'), dazuwort = baue('span', '');
  dazu.append(dazuwort);
  teil.append(weniger, malwort, mehr, doppelt, raus);
  const vorschlag = baue('div', 'ablauf-vorschlag'), nehmen = knopf('ablauf-taste ablauf-ja', 'Diesen Ablauf übernehmen, der alte kommt mit Strg+Z zurück', 'haken', 'Übernehmen');
  const lassen = knopf('ablauf-taste', 'Beim alten Ablauf bleiben (Esc)', 'x', 'Verwerfen');
  const hoeren = knopf('ablauf-taste ablauf-hoeren', 'Hören: das Stück von vorn spielen, ohne es zu schreiben; ein Klick ins Lineal spielt ab dort', 'kopfhoerer', 'Hören');
  // Ein Mitschnitt liegt gerafft da oder wie gespielt.
  const art = baue('div', 'ablauf-art');
  art.setAttribute('role', 'radiogroup'); art.setAttribute('aria-label', 'Länge des Mitschnitts');
  const arten = [[true, 'Gerafft', 'Gerafft: Was sich nicht ändert, steht höchstens zweimal da, Einsätze liegen auf der vollen Acht'], [false, 'Wie gespielt', 'Wie gespielt: jeder Takt']].map(([gerafft, wort, satz]) => {
    const k = knopf('ablauf-taste', satz, null, wort);
    k.setAttribute('role', 'radio'); k.addEventListener('click', () => { if (schnitt) schnittLegen(schnitt.stand, gerafft); });
    return [gerafft, k];
  });
  const vonVorn = knopf('ablauf-taste', 'Neu anfangen: Was bis hierher lief, zählt nicht mehr', 'radierer', 'Neu anfangen');
  art.append(...arten.map(([, k]) => k), vonVorn);
  vorschlag.append(hoeren, nehmen, lassen, art); vorschlag.hidden = true;
  const ortwort = baue('output', 'ablauf-ort');
  leiste.append(an, bauen, mit, vorschlag, pinselreihe, teil, dazu, ortwort);

  // ── Muster und Länge ──
  const laenge = baue('div', 'ablauf-laenge'), dauer = baue('strong', ''), takteWort = baue('span', '');
  laenge.append(dauer, takteWort);
  const folge = baue('div', 'ablauf-folge'), einfuegen = baue('i', 'ablauf-einfuegen');
  einfuegen.hidden = true;
  folge.append(einfuegen);

  // ── Glas ──
  const eck = baue('div', 'ablauf-eck', 'Stimmen zugleich'), eckZahl = baue('output', 'ablauf-eckzahl'), lineal = baue('div', 'ablauf-lineal'), linealBild = document.createElement('canvas');
  eck.append(eckZahl); lineal.append(linealBild); lineal.title = 'Ab diesem Takt spielen (Klick)';
  // Der Klick nimmt den Fokus hierher. Sonst fiele er auf die Tafel um das Studio herum.
  lineal.tabIndex = -1; lineal.dataset.maus = 'ja';
  const rolle = baue('div', 'ablauf-rolle'), namen = baue('div', 'ablauf-namen'), buehne = baue('div', 'ablauf-buehne'), bild = document.createElement('canvas');
  const rahmen = baue('i', 'ablauf-rahmen');
  rahmen.hidden = true;
  buehne.append(bild, rahmen); buehne.tabIndex = 0;
  buehne.setAttribute('role', 'application');
  buehne.setAttribute('aria-label', 'Bahnen des Stücks: Pfeile bewegen das Feld, Eingabe setzt oder löst eine Pause');
  rolle.append(namen, buehne);
  const jetzt = baue('i', 'ablauf-jetzt'), jetztLauf = laeufer(jetzt);
  jetzt.hidden = true;
  const fahrt = ruesteStueckfahrt({ studio, strich: jetzt, schreibe: fahrtSchreiben, sage: (satz) => setzeText(ortwort, satz), lies: () => { if (wartet) lies(); } });
  const glas = baue('div', 'ablauf-glas');
  glas.append(eck, lineal, fahrt.kopf, fahrt.feld, rolle, jetzt);
  const leer = baue('p', 'ablauf-leer', 'Noch keine Noten in diesem Stück');
  leer.hidden = true;
  wurzel.append(leiste, laenge, folge, glas, leer);
  ziel.append(wurzel);
  const rahmenLage = schieber(rahmen, { hoch: true });

  // ── Stand ──
  let projekt = null, alle = [], zeilen = [], noten = new Map(), glieder = [], echt = false, spieltKette = false, takte = 0;
  let zeilenMarke = [], vorschau = null, gewaehlt = -1, feld = null, malt = null, zug = null, sicht = false, spur = studio.stimme?.() ?? 0;
  /**
   * Solange ein gebautes Stück als Vorschlag daliegt: das Ergebnis von `baueStueck`, dazu sein Muster (`platz`), der Wurf (`saat`) und der
   * Stand, für den es gerechnet ist (`von`). `projekt` ist dann der Entwurf.
   */
  let bau = null;
  const merk = new Map(), bloecke = [];
  /** Das Tempo, bei dem diese Glieder so lange dauern, wie sie dauern: Jedes spielt in dem seines Musters. */
  const tempoDer = (folge) => bpmDerTeile(projekt, adresse(), folge.map((g) => ({ muster: g.muster, takte: g.takte * g.mal })));
  /** Lage je Glied in Bruchteilen der Breite: [Beginn, Breite]. */
  let lage = [];
  let zeilenHoehe = 20, farben = new Map(), notenAlt = true;
  /** Je Takt, wie viele Bahnen zugleich klingen; steht über dem Lineal und während des Spielens als Zahl daneben. */
  let stimmen = [];
  let wartet = false;

  /** Liest das Projekt und zeichnet, was sich geändert hat. */
  function lies() {
    const stand = weg()?.projekt?.() ?? null;
    if (bau && bau.von !== stand) bauFolgen(stand);
    projekt = (stand && bau?.projekt) ?? stand;
    wartet = !projekt || !!malt || !!zug || fahrt.greift();
    if (wartet) return;
    let besitzer;
    try { besitzer = seqBesitzer(projekt, adresse()); } catch { projekt = null; alle = zeilen = []; glieder = []; zeige(); return; }
    // Die Zeilen hängen an Noten, Spuren und Geräten; sonst bleiben sie dieselben, und mit ihnen das Notenbild jedes Musters.
    const marke = [projekt.patterns, projekt.tracks, projekt.extensions?.beatgeraete, studio.katalog?.(), adresse()];
    if (marke.some((m, i) => m !== zeilenMarke[i])) {
      zeilenMarke = marke;
      const katalog = studio.katalog?.() ?? null;
      const neu = ablaufZeilen(projekt, adresse(), { katalog, spurSymbolVon: spurBild, symbolVon: (g) => geraetBild(geraetKatalogFront(g, katalog), g.art) });
      const wort = (l) => JSON.stringify(l);
      if (wort(neu) !== wort(alle)) { alle = neu; zeilen = []; }
      notenAlt = true;
    }
    const kette = ablaufGlieder(stand, adresse());
    echt = kette.length > 0; spieltKette = echt && !!seqBesitzer(stand, adresse()).zustand.chainEnabled;
    if (!vorschau) glieder = echt ? kette : [gliedAusMuster(projekt, adresse(), gezeigt(besitzer))].filter(Boolean);
    else if (schnitt && schnitt.projekt !== projekt) { schnitt.projekt = projekt; vorschau = glieder = ausMitschnitt(schnitt.stand, schnitt.gerafft); }
    zeige();
  }
  /** Platz des Musters, das im Raster steht. */
  function gezeigt(besitzer = seqBesitzer(projekt, adresse())) {
    const id = studio.ort?.aktuell?.()?.musterId ?? besitzer.zustand.selectedPatternId;
    return Math.max(0, besitzer.muster.findIndex((m) => m.id === id));
  }

  /** Es stehen nur die Bahnen da, die dieses Stück braucht. */
  function bahnenWaehlen() {
    const neu = projekt ? zeilenImStueck(projekt, glieder, alle) : alle;
    if (neu.length !== zeilen.length || neu.some((z, i) => z !== zeilen[i])) { zeilen = neu; feld = null; notenAlt = true; namenBauen(); }
    if (notenAlt && projekt) { notenAlt = false; noten = musterNoten(projekt, adresse(), zeilen, merk); }
  }

  function zeige() {
    bahnenWaehlen();
    takte = stueckTakte(glieder);
    let ab = 0;
    lage = glieder.map((g) => { const b = g.takte * g.mal / takte, a = ab; ab += b; return [a, b]; });
    if (gewaehlt >= glieder.length) gewaehlt = -1;
    leer.hidden = !projekt || zeilen.length > 0;
    glas.hidden = !zeilen.length;
    wurzel.dataset.entwurf = String(!echt || !!vorschau);
    an.setAttribute('aria-pressed', String(spieltKette));
    setzeText(dauer, takte ? dauerText(takte, tempoDer(glieder)) : '');
    setzeText(takteWort, takte ? `${Math.round(takte * 100) / 100} ${takte === 1 ? 'Takt' : 'Takte'}`.replace('.', ',') : '');
    const offen = !!vorschau;
    vorschlag.hidden = !offen; art.hidden = !schnitt; hoeren.hidden = !bau || !probe() || adresse() !== 'global'; hoerenZeigen(); teil.hidden = pinselreihe.hidden = dazu.hidden = offen; an.disabled = !!bau; bauen.disabled = !zeilen.length;
    if (bauen.dataset.vorschlag !== String(!!bau)) { bauen.dataset.vorschlag = String(!!bau); setzeText(bauwort, bau ? 'Anders' : 'Stück bauen'); bauen.replaceChildren(bauzeichen[!!bau], bauwort); }
    const bautitel = bau ? andersSatz(bau.wechselt) : `Stück bauen: aus Muster ${projekt ? gezeigt() + 1 : 1} ein ganzes Stück mit Pause, Anlauf und zweitem Höhepunkt`;
    if (bauen.title !== bautitel) { bauen.title = bautitel; bauen.setAttribute('aria-label', bautitel); }
    for (const [gerafft, k] of arten) k.setAttribute('aria-checked', String(schnitt?.gerafft === gerafft));
    mit.setAttribute('aria-pressed', String(!!schnitt)); mitZeigen();
    if (projekt) setzeText(dazuwort, `Muster ${gezeigt() + 1}`);
    dazu.disabled = glieder.length >= GLIEDER_MAX || !projekt;
    teilZeigen(); bloeckeZeigen(); hoehe(); male();
  }
  function teilZeigen() {
    const g = echt && !vorschau ? glieder[gewaehlt] : null;
    for (const k of [weniger, mehr, doppelt, raus]) k.disabled = !g;
    if (g) { weniger.disabled = g.mal <= 1; mehr.disabled = g.mal >= MAL_MAX; doppelt.disabled = glieder.length >= GLIEDER_MAX; }
    setzeText(malwort, g ? `×${g.mal}` : '×');
    malwort.dataset.leer = String(!g);
  }
  function pinselZeigen() { for (const [n, k] of pinselknoepfe) k.setAttribute('aria-checked', String(n === pinsel)); feldZeigen(); }

  // ── Schreiben ──
  /** Schreibt die Glieder als eine Tat. Der Schreibweg zeigt sie sofort und meldet sich danach über `lies`. `dazu(projekt)`
   *  ändert im selben Schritt noch mehr. */
  async function schreibe(neu, spielt = true, dazu = null) {
    vorschau = schnitt = bau = null; glieder = neu;
    let steht = true;
    const [rumpf, kette] = ketteTat(adresse(), neu, spielt), lokal = dazu ? (p) => dazu(kette(p)) : kette;
    try { await (studio.editor?.ketteTat?.(rumpf, lokal, !!dazu) ?? weg().tat(rumpf, lokal)); } catch { steht = false; /* Der Satz der Absage steht im Meldeband. */ }
    lies();
    return steht;
  }
  /**
   * Wer im Stand eine Filterfahrt zieht, hört sie mit „Start“: Derselbe Zug schaltet das Stück ein. Läuft gerade ein Muster allein,
   * bleibt es dabei.
   */
  function fahrtSchreiben(neu, gezogen = false) { return schreibe(neu, spieltKette || (!allein && (gezogen || !echt))); }
  const aendere = (nr, tun) => glieder.map((g, i) => (i === nr ? tun(g) : g));

  an.addEventListener('click', () => { if (glieder.length) void schreibe(glieder, !spieltKette); });
  /** Der zuletzt gerechnete Wurf samt allem, wovon er abhängt. */
  let gerechnet = null;
  function wurf(stand, mehr) {
    const wahl = { ...mehr, adresse: adresse(), katalog: studio.katalog?.() ?? null }, marke = [stand, wahl.adresse, wahl.katalog, mehr.platz, mehr.saat, mehr.spurId, mehr.sonst, mehr.merk];
    if (!gerechnet || marke.some((m, i) => m !== gerechnet.marke[i])) gerechnet = { marke, r: baueStueck(stand, wahl) };
    return gerechnet.r;
  }
  /** Der nächste Wurf: Es führt die gewählte Spur, und ist sie keine Melodie, die bisherige. */
  const naechster = (stand) => ({ saat: (bau?.saat ?? 0) + 1, platz: bau?.platz ?? gezeigt(), spurId: seqBesitzer(stand, adresse()).spuren[spur]?.id ?? null, sonst: bau?.merk.fuehrt });
  /** Liegt die Maus auf der Taste, rechnet der Leerlauf ihn schon: Der Druck legt ihn nur noch hin. */
  function wurfVorab() { imLeerlauf('stück bauen', () => { const stand = weg()?.projekt?.(); if (stand && sicht && !bauen.disabled) wurf(stand, naechster(stand)); }, 5); }
  bauen.addEventListener('pointerenter', wurfVorab);
  /** Rechnet den Vorschlag für diesen Stand; `false`, wenn hier nichts zu bauen ist. Dann sagt ein Satz, warum. */
  function rechneBau(stand, mehr) {
    const r = wurf(stand, mehr);
    if (!r?.glieder.length) { bau = vorschau = null; absage = r?.satz ?? ''; return false; }
    bau = { ...r, saat: mehr.saat, platz: mehr.platz, von: stand, adresse: adresse() }; schnitt = null; vorschau = glieder = r.glieder;
    return true;
  }
  /**
   * Ändert sich das Stück unter dem Vorschlag, rechnet derselbe Wurf neu, und wer ihn hört, hört ihn mit der Änderung. Ein anderes Stück nimmt
   * ihn weg, auch ein leeres Muster: Was davon noch klingt, löst der nächste Plan der Datei ab.
   */
  function bauFolgen(stand) {
    if (stand?.id === bau.von.id && bau.adresse === adresse() && rechneBau(stand, { saat: bau.saat, platz: bau.platz, merk: bau.merk })) { if (will || probe()?.haelt()) void spieleBau(); return; }
    bau = vorschau = will = null; hoerAb?.(); hoerAb = null; probe()?.loslassen();
  }
  let absage = '';
  bauen.addEventListener('click', () => {
    const stand = weg()?.projekt?.(), hoerte = !!will || hoertBau(), laeuft = !bau && !!studio.editor?.spielt?.(); if (!stand) return;
    gewaehlt = -1; absage = '';
    const da = rechneBau(stand, naechster(stand));
    if (da) gelegt();
    lies();
    // Wer sein Muster gerade hört, hört daraus gleich das Stück, von vorn; „Anders“ tauscht, was klingt.
    if (da && !hoeren.hidden && (hoerte || laeuft)) void spieleBau(hoerte ? null : 0);
    wurfVorab();
  });
  // Erst hören, dann nehmen. `will`: der Druck, auf den die Engine noch nicht geantwortet hat.
  const probe = () => studio.editor?.stueckHoeren ?? null, hoertBau = () => !!bau && !!probe()?.hoert();
  let will = null, hoerAb = null;
  function hoerenZeigen() { const w = String(!!will || (!!bau && !!probe()?.haelt())); if (hoeren.getAttribute('aria-pressed') !== w) hoeren.setAttribute('aria-pressed', w); }
  async function spieleBau(takt = null) {
    // Auch wer im Mixer steht, während der Vorschlag spielt, hört dort seine Griffe.
    hoerAb ??= weg()?.abonniere?.(() => { const stand = weg()?.projekt?.(); if (!sicht && bau && bau.von !== stand && probe()?.haelt()) bauFolgen(stand); }) ?? null;
    const mein = will = {}; hoerenZeigen();
    try { await probe()?.hoere(bau.von, bau.projekt, takt); } finally { if (will === mein) will = null; hoerenZeigen(); }
  }
  /**
   * Was der Editor von einem Vorschlag wissen muss, gerufen, wenn einer hingelegt wird. Angemeldet erst hier: Der Reiter kann vor dem Editor
   * stehen.
   */
  let abmelden = null, abSchritt = 0;
  function gelegt() {
    const e = studio.editor, zahl = () => studio.editor?.schrittZahl?.() ?? 0, juengster = () => sicht && !!vorschau && zahl() <= abSchritt;
    abSchritt = zahl();
    if (abmelden || !e) return;
    const ab = [e.vorStart?.({ da: () => sicht && bau?.adresse === adresse() && !hoeren.hidden && gezeigt() === bau.platz, tat: () => { void spieleBau(0); } }),
      e.vorZurueck?.({ get marke() { return bau ? 'Stück bauen' : 'Als Stück'; }, da: juengster, tat: () => (juengster() && verwerfen()) || null })];
    abmelden = () => { for (const f of ab) f?.(); };
  }
  const hoerenEnde = () => { will = null; hoerAb?.(); hoerAb = null; const ende = probe()?.ende(); hoerenZeigen(); return ende; };
  hoeren.addEventListener('click', () => { if (will || hoertBau()) void hoerenEnde(); else void spieleBau(0); });
  async function nimmBau() {
    const { lokal, glieder: neu } = bau, laeuft = !!studio.editor?.spielt?.() && !hoertBau();
    hoerAb?.(); hoerAb = null; vorschau = bau = will = null; glieder = neu;
    let steht = true;
    try { await (studio.editor?.stueckSchreiben?.(lokal) ?? weg().dokument(lokal)); } catch { steht = false; /* Der Satz der Absage steht im Meldeband. */ }
    lies();
    // Lief nur das Muster, beginnt das neue Stück vorn. Wer es schon hörte, hört es ohne Halt weiter.
    if (steht && laeuft) void studio.editor.stueckAb?.(0, true);
  }
  nehmen.addEventListener('click', () => {
    if (!vorschau) return;
    if (bau) { void nimmBau(); return; }
    if (!schnitt) { void schreibe(vorschau); return; }
    const loest = stummtasten(schnitt.stand.nie), p = weg().projekt();
    void schreibe(vorschau, true, loest(p) === p ? null : loest).then((steht) => {
      if (!steht) return;
      mitschnitt.uebernommen();
      if (studio.editor?.spielt?.()) void studio.editor.stueckAb?.(0, true);
    });
  });
  const verwerfen = () => { if (!vorschau) return false; if (bau) void hoerenEnde(); vorschau = schnitt = bau = null; lies(); return true; };
  lassen.addEventListener('click', verwerfen);
  const wiederhole = (nr, mal) => { const m = klemme(mal, 1, MAL_MAX); if (glieder[nr] && glieder[nr].mal !== m) void schreibe(aendere(nr, (g) => ({ ...g, mal: m })), spieltKette); };
  weniger.addEventListener('click', () => wiederhole(gewaehlt, glieder[gewaehlt].mal - 1));
  mehr.addEventListener('click', () => wiederhole(gewaehlt, glieder[gewaehlt].mal + 1));
  doppelt.addEventListener('click', () => {
    const g = glieder[gewaehlt]; if (!g) return;
    gewaehlt++; void schreibe(glieder.toSpliced(gewaehlt, 0, { ...g }), spieltKette);
  });
  const nimmHeraus = (nr) => { if (echt && glieder[nr]) { gewaehlt = Math.min(nr, glieder.length - 2); void schreibe(glieder.toSpliced(nr, 1), spieltKette); } };
  raus.addEventListener('click', () => nimmHeraus(gewaehlt));
  dazu.addEventListener('click', () => {
    const g = gliedAusMuster(projekt, adresse(), gezeigt()); if (!g) return;
    gewaehlt = echt ? glieder.length : 1;
    void schreibe([...glieder, g], echt ? spieltKette : true);
  });

  // ── Als Stück
  // Der Mitschnitt läuft vom ersten Ton an und hängt am Studio, nicht am offenen Reiter. Ein Druck legt ihn als Vorschlag hin.
  const mitschnitt = begleiteMitschnitt(studio);
  /** Solange ein Mitschnitt als Vorschlag daliegt: `{ stand, gerafft, projekt }`; das Projekt ist das, für das er gerechnet ist. */
  let schnitt = null;
  const ausMitschnitt = (stand, gerafft) => (gerafft ? raffen : gliederAusMitschnitt)(stand,
    mitschnittZiel(projekt, adresse(), alle.filter((z) => z.rolle === 'kick').flatMap((z) => z.ids)));
  /** Wie lang das Stück würde; gerechnet höchstens einmal je Takt. Ohne einen halben Abschnitt Musik gibt es noch keins. */
  let lang = 0, langBpm = 120, langMarke = [];
  function mitZeigen() {
    const marke = [mitschnitt.fassung(), projekt, alle, zeilen.length > 0, schnitt?.gerafft ?? true];
    if (marke.some((m, i) => m !== langMarke[i])) {
      const stand = projekt && zeilen.length ? mitschnitt.stand() : null;
      const folge = stand ? ausMitschnitt(stand, schnitt?.gerafft ?? true) : [];
      langMarke = marke; lang = stueckTakte(folge); if (lang) langBpm = tempoDer(folge);
    }
    mit.disabled = !lang || !!bau;
    setzeText(mitwort, lang ? `Als Stück · ${dauerText(lang, langBpm)}` : 'Als Stück');
  }
  function schnittLegen(stand, gerafft) {
    schnitt = { stand, gerafft, projekt }; vorschau = glieder = ausMitschnitt(stand, gerafft); gewaehlt = -1;
    gelegt(); zeige();
  }
  mit.addEventListener('click', () => { const stand = mitschnitt.stand(); if (stand) schnittLegen(stand, schnitt?.gerafft ?? true); });
  vonVorn.addEventListener('click', () => { mitschnitt.vonVorn(); verwerfen(); });
  /** Was eine Pause trägt, bleibt nicht zugleich stumm geschaltet. */
  const stummtasten = (nie) => (p) => {
    const spuren = {};
    for (const t of seqBesitzer(p, adresse()).spuren) { const stumm = nie.has(t.id); if (t.channel?.solo === true || stumm !== (t.channel?.mute === true)) spuren[t.id] = { stumm, solo: false }; }
    return Object.keys(spuren).length ? mixLokal({ ...spurRumpf(adresse(), 'alle', 'stumm', new Map()), spuren })(p) : p;
  };

  // ── Die Muster in ihrer Reihenfolge ──
  function bloeckeZeigen() {
    while (bloecke.length > glieder.length) bloecke.pop().el.remove();
    while (bloecke.length < glieder.length) bloecke.push(block(bloecke.length));
    glieder.forEach((g, i) => {
      const b = bloecke[i], name = g.name || `Muster ${g.platz + 1}`, [x, w] = lage[i];
      b.el.style.left = `${x * 100}%`; b.el.style.width = `${w * 100}%`;
      setzeText(b.name, name); setzeText(b.nr, String(g.platz + 1)); setzeText(b.mal, g.mal > 1 ? `×${g.mal}` : '');
      b.el.dataset.gewaehlt = String(i === gewaehlt && echt); b.el.dataset.namenlos = String(!g.name);
      b.el.setAttribute('aria-label', `Teil ${i + 1}: ${name}, Muster ${g.platz + 1}, ${g.mal} mal, ${g.takte * g.mal} Takte`);
    });
  }
  function block(i) {
    const el = baue('div', 'ablauf-block'), name = baue('span', 'ablauf-block-name'), nr = baue('b', 'ablauf-block-nr'), mal = baue('span', 'ablauf-block-mal');
    const kante = baue('i', 'ablauf-kante');
    el.tabIndex = 0; el.setAttribute('role', 'button'); el.dataset.glied = String(i);
    el.title = 'Teil des Stücks: Klick zeigt sein Muster, Ziehen stellt um, die rechte Kante wiederholt, Doppelklick benennt';
    el.append(name, nr, mal, kante);
    folge.append(el);
    return { el, name, nr, mal };
  }
  const gliedVon = (e) => { const b = e.target.closest?.('.ablauf-block'); return b ? Number(b.dataset.glied) : -1; };
  function waehle(i) {
    gewaehlt = i; teilZeigen();
    bloecke.forEach((b, k) => { b.el.dataset.gewaehlt = String(k === i && echt); });
    if (glieder[i]) studio.editor?.zeigeMuster?.(glieder[i].platz);
  }
  folge.addEventListener('pointerdown', (e) => {
    const i = gliedVon(e); if (i < 0 || e.button !== 0 || vorschau || e.target.tagName === 'INPUT') return;
    const kante = e.target.classList.contains('ablauf-kante');
    folge.setPointerCapture(e.pointerId);
    zug = { art: kante ? 'kante' : 'block', i, x: e.clientX, aktiv: kante, mal: glieder[i].mal, breite: folge.clientWidth, links: folge.getBoundingClientRect().left, nach: i };
    if (kante) wurzel.dataset.zug = 'kante';
  });
  folge.addEventListener('pointermove', (e) => {
    if (!zug) return;
    const dx = e.clientX - zug.x, [x, w] = lage[zug.i], b = bloecke[zug.i];
    if (zug.art === 'kante') {
      const einer = w * zug.breite / glieder[zug.i].mal, mal = klemme(Math.round(glieder[zug.i].mal + dx / einer), 1, MAL_MAX);
      if (mal === zug.mal) return;
      zug.mal = mal; b.el.style.width = `${w * 100 * mal / glieder[zug.i].mal}%`; b.el.dataset.zieht = 'true';
      setzeText(b.mal, `×${mal}`); setzeText(ortwort, `${glieder[zug.i].name || `Muster ${glieder[zug.i].platz + 1}`} ×${mal}: ${mal * glieder[zug.i].takte} Takte`);
      return;
    }
    if (!zug.aktiv) {
      if (Math.abs(dx) < ZUG_AB || glieder.length < 2) return;
      zug.aktiv = true; wurzel.dataset.zug = 'block'; b.el.dataset.zieht = 'true';
    }
    const stelle = (e.clientX - zug.links) / zug.breite;
    zug.nach = lage.reduce((n, [a, c]) => n + (stelle > a + c / 2 ? 1 : 0), 0);
    einfuegen.hidden = zug.nach === zug.i || zug.nach === zug.i + 1;
    einfuegen.style.left = `${(lage[zug.nach]?.[0] ?? 1) * 100}%`;
  });
  const zugEnde = (gilt) => {
    if (!zug) return;
    const z = zug; zug = null;
    delete wurzel.dataset.zug; delete bloecke[z.i].el.dataset.zieht; einfuegen.hidden = true; setzeText(ortwort, '');
    if (gilt && !z.aktiv) { waehle(z.i); return; }
    if (gilt && z.art === 'kante' && z.mal !== glieder[z.i].mal) { gewaehlt = z.i; void schreibe(aendere(z.i, (g) => ({ ...g, mal: z.mal })), echt ? spieltKette : true); return; }
    if (gilt && z.art === 'block' && z.nach !== z.i && z.nach !== z.i + 1) {
      gewaehlt = z.nach > z.i ? z.nach - 1 : z.nach;
      void schreibe(gliedVersetzen(glieder, z.i, z.nach), spieltKette); return;
    }
    lies();
  };
  folge.addEventListener('pointerup', () => zugEnde(true));
  folge.addEventListener('pointercancel', () => zugEnde(false));
  folge.addEventListener('dblclick', (e) => { const i = gliedVon(e); if (i >= 0 && !vorschau) benenne(i); });
  folge.addEventListener('keydown', (e) => {
    const i = gliedVon(e); if (i < 0 || e.target.tagName === 'INPUT' || e.ctrlKey || e.metaKey || e.altKey) return;
    if (vorschau && e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); nehmen.click(); return; }
    const tun = { ArrowLeft: () => bloecke[i - 1]?.el.focus(), ArrowRight: () => bloecke[i + 1]?.el.focus(), Enter: () => waehle(i), F2: () => benenne(i),
      Delete: () => nimmHeraus(i), Backspace: () => nimmHeraus(i), '+': () => wiederhole(i, glieder[i].mal + 1), '-': () => wiederhole(i, glieder[i].mal - 1) }[e.key];
    if (!tun || vorschau) return;
    e.preventDefault(); e.stopPropagation(); tun();
  });
  function benenne(i) {
    const b = bloecke[i], feldchen = baue('input', 'ablauf-namensfeld');
    feldchen.value = glieder[i].name; feldchen.maxLength = 60; feldchen.placeholder = `Muster ${glieder[i].platz + 1}`;
    feldchen.setAttribute('aria-label', `Name von Teil ${i + 1}`);
    let fertig = false;
    const ende = (gilt) => {
      if (fertig) return; fertig = true;
      const name = feldchen.value.trim(); feldchen.remove(); b.el.focus();
      if (gilt && name !== glieder[i].name) void schreibe(aendere(i, (g) => ({ ...g, name })), echt ? spieltKette : true);
    };
    feldchen.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Enter') ende(true); else if (e.key === 'Escape') ende(false); });
    feldchen.addEventListener('blur', () => ende(true));
    b.el.append(feldchen); feldchen.focus(); feldchen.select();
  }

  // ── Namen der Bahnen ──
  let namenszeilen = [];
  function namenBauen() {
    namenszeilen = zeilen.map((z) => {
      const k = baue('button', 'ablauf-name');
      k.type = 'button'; k.style.setProperty('--spur', `var(--${notenFarbe(z.farbe)})`);
      k.append(z.symbol?.trommel ?? ['kick', 'clap'].includes(z.symbol) ? trommelBild(z.symbol.trommel ?? z.symbol, 15) : symbol(z.symbol.symbol ?? z.symbol, 15));
      k.append(baue('span', '', z.name));
      k.addEventListener('click', () => studio.waehleStimme?.(z.nr));
      return k;
    });
    namen.replaceChildren(...namenszeilen);
    spurZeigen(); farben.clear();
  }
  function spurZeigen() {
    const id = projekt ? seqBesitzer(projekt, adresse()).spuren[spur]?.id : null;
    zeilen.forEach((z, i) => { const w = String(!!id && z.ids.includes(id)); if (namenszeilen[i].dataset.gewaehlt !== w) namenszeilen[i].dataset.gewaehlt = w; });
  }

  // ── Zeichnen ──
  const rollMass = masse(rolle, () => { hoehe(); }), bildMass = masse(bild, () => { wurzel.style.setProperty('--bahnbreite', `${bildMass.b}px`); if (sicht) male(); }), linealMass = masse(linealBild, () => { if (sicht) maleLineal(); });
  function hoehe() {
    const frei = rollMass.h, n = Math.max(1, zeilen.length);
    const h = frei ? klemme(Math.floor(frei / n), BAHN_MIN, BAHN_MAX) : 20;
    if (h !== zeilenHoehe) zeilenHoehe = h;
    const ganz = `${n * zeilenHoehe}px`;
    if (buehne.style.height !== ganz) { buehne.style.height = ganz; namen.style.setProperty('--zeile', `${zeilenHoehe}px`); }
    else namen.style.setProperty('--zeile', `${zeilenHoehe}px`);
  }
  function farbeVon(token) {
    let f = farben.get(token);
    if (!f) farben.set(token, f = getComputedStyle(document.documentElement).getPropertyValue(`--${displayFarbe(token)}`).trim() || '#d8d2c3');
    return f;
  }
  function male() {
    maleLineal(); maleBahnen(); feldZeigen();
    fahrt.zeige({ projekt, adresse: adresse(), glieder, lage, takte, spielt: spieltKette || !echt || !!vorschau, fest: !!vorschau });
  }

  /** Lineal: Taktzahlen, Fugen der Teile und der Bogen, wie viele Bahnen je Takt zugleich klingen. */
  function maleLineal() {
    if (!sicht || !takte) return;
    const s = stift(linealBild); if (!s) return;
    const { g, b, h } = s, je = b / takte, hoch = stimmen = zugleich(glieder, noten), oben = 13, spitze = Math.max(6, ...hoch);
    g.fillStyle = 'rgba(222, 216, 200, 0.30)';
    // Leicht überhöht: Der Unterschied zwischen sechs und acht Stimmen soll zu sehen sein.
    hoch.forEach((n, i) => { const d = Math.round((h - oben) * (n / spitze) ** 1.6); g.fillRect(i * je, h - d, Math.max(1, je - (je > 5 ? 0.5 : 0)), d); });
    const schritt = [1, 2, 4, 8, 16, 32, 64, 128].find((n) => n * je >= 46) ?? 256;
    for (let t = 0; t < takte; t += schritt) legeWort(g, SCHRIFT, String(t + 1), t * je + 4, 9.5, '#a29d91', 'left', 'alphabetic');
    g.fillStyle = 'rgba(222, 216, 200, 0.34)';
    for (const [x] of lage) if (x) g.fillRect(Math.round(x * b), 0, 1, h);
  }

  /** Eine Bahn: der Grund in der Farbe des Geräts, wo sie klingt; darin Schläge oder Töne. Pausen sind eine dünne Linie. */
  function maleBahnen(nurGlied = -1) {
    if (!sicht || !takte) return;
    let s;
    if (nurGlied >= 0 && bild.width > 1) { const g = bild.getContext('2d'); s = { g, b: bildMass.b, h: bildMass.h }; } else { nurGlied = -1; s = stift(bild); }
    if (!s?.b) return;
    const { g, b, h } = s, je = b / takte;
    glieder.forEach((gl, i) => {
      if (nurGlied >= 0 && i !== nurGlied) return;
      const x0 = lage[i][0] * b, w = lage[i][1] * b, satz = noten.get(gl.muster) ?? [];
      g.save(); g.beginPath(); g.rect(x0, 0, w, h); g.clip();
      g.clearRect(x0, 0, w, h);
      raster(g, x0, w, je, gl, h);
      zeilen.forEach((z, r) => { if (satz[r]?.noten.length) bahn(g, x0, je, gl, z, satz[r], r * zeilenHoehe); });
      if (i) { g.fillStyle = 'rgba(222, 216, 200, 0.34)'; g.fillRect(Math.round(x0), 0, 1, h); }
      g.restore();
    });
  }
  function raster(g, x0, w, je, gl, h) {
    g.fillStyle = 'rgba(222, 216, 200, 0.055)';
    for (let r = 1; r < zeilen.length; r++) g.fillRect(x0, r * zeilenHoehe, w, 1);
    const alle = gl.takte * gl.mal, schritt = 8 * je >= 26 ? (je >= 26 ? 1 : 8) : 16;
    for (let t = schritt; t < alle; t += schritt) g.fillRect(Math.round(x0 + t * je), 0, 1, h);
    g.fillStyle = 'rgba(222, 216, 200, 0.10)';
    for (let d = 1; d < gl.mal; d++) g.fillRect(Math.round(x0 + d * gl.takte * je), 0, 1, h);
  }
  function bahn(g, x0, je, gl, z, satz, y0) {
    const farbe = farbeVon(z.farbe), klingt = takteDerZeile(gl, satz.noten), innen = zeilenHoehe - 4, y = y0 + 2;
    g.fillStyle = farbe;
    g.globalAlpha = 0.17;
    for (const [a, e] of laeufe(klingt)) g.fillRect(x0 + a * je + 0.5, y, (e - a) * je - 1, innen);
    g.globalAlpha = 0.42;
    for (const [a, e] of laeufe(klingt, 2)) g.fillRect(x0 + a * je + 1, Math.round(y0 + zeilenHoehe / 2), (e - a) * je - 2, 1);
    const lang = gl.takte * TAKT, px = je / TAKT;
    if (z.trommel && je < EINZELN_AB) {
      // Schläge je Takt als Höhe: Wo mehr los ist, steht die Fläche höher. Einzelne Striche wären hier nur ein Muster ohne Sinn.
      const zahl = new Float32Array(klingt.length);
      for (let d = 0; d < gl.mal; d++) for (const [von, , , id] of satz.noten) {
        const t = von + d * lang; if (!pausiert(gl.pausen, id, t)) zahl[Math.floor(t / TAKT)]++;
      }
      const hoch = Array.from(zahl, (n) => (n ? Math.max(3, Math.round(innen * Math.min(1, 0.26 + 0.045 * n))) : 0));
      // Gleich hohe Takte sind ein Stück, sonst stünde an jeder Taktgrenze eine Naht.
      for (let a = 0, e; a < hoch.length; a = e) {
        for (e = a + 1; e < hoch.length && hoch[e] === hoch[a]; e++);
        if (!hoch[a]) continue;
        const x = x0 + a * je + (a ? 0 : 1), w = x0 + e * je - x, oben = y + innen - hoch[a];
        g.globalAlpha = 0.36; g.fillRect(x, oben, w, hoch[a]);
        g.globalAlpha = 0.95; g.fillRect(x, oben, w, 1.5);
      }
    } else {
      const spanne = Math.max(z.trommel ? 1 : 7, satz.hoch - satz.tief + 1), dick = z.trommel ? Math.max(3, innen / spanne * 0.7) : Math.max(1.5, Math.min(Math.max(4, innen / 9), innen / spanne));
      const mitte = z.trommel ? 0 : (spanne - (satz.hoch - satz.tief + 1)) / 2;
      g.globalAlpha = 0.95;
      let altX = -1, altY = -1;
      for (let d = 0; d < gl.mal; d++) for (const [von, bis, t, id] of satz.noten) for (const s of notenStuecke(von + d * lang, bis + d * lang, gl.pausen.get(id))) {
        if (!s.klingt) continue;
        const x = x0 + s.von * px, yy = y + (innen - dick) * (satz.hoch - t + mitte) / Math.max(1, spanne - 1), w = Math.max(1.25, (z.trommel ? Math.min(s.bis - s.von, 200) : s.bis - s.von) * px - 0.75);
        // Was auf demselben Bildpunkt liegt, ist schon da.
        if (Math.abs(x - altX) < 0.5 && Math.abs(yy - altY) < 0.5 && w <= 1.25) continue;
        altX = x; altY = yy;
        g.fillRect(x, yy, w, dick);
      }
    }
    g.globalAlpha = 1;
  }

  // ── Malen: Pausen setzen und lösen ──
  /** Das Feld unter einem Punkt der Bühne: Bahn, Glied und Takte `[von, bis)` darin. */
  function feldBei(x, y) {
    const zeile = Math.floor(y / zeilenHoehe), glied = lage.findIndex(([a, w]) => x / bildMass.b >= a && x / bildMass.b < a + w);
    if (glied < 0 || !zeilen[zeile]) return null;
    const g = glieder[glied], takt = (x / bildMass.b - lage[glied][0]) / lage[glied][1] * g.takte * g.mal;
    return feldAb(zeile, glied, takt);
  }
  function feldAb(zeile, glied, takt) {
    const g = glieder[glied], ganz = g.takte * g.mal, von = Math.floor(klemme(takt, 0, ganz - 0.01) / pinsel) * pinsel;
    return { zeile, glied, von, bis: Math.min(ganz, von + pinsel) };
  }
  const notenIn = (f) => noten.get(glieder[f.glied].muster)?.[f.zeile]?.noten ?? [];
  const schweigt = (f) => { const g = glieder[f.glied], ids = new Set(notenIn(f).map((n) => n[3])); return [...ids].every((id) => pausiert(g.pausen, id, f.von * TAKT)); };
  const ausMustern = () => { const n = new Set(glieder.map((g) => g.platz)).size; return n === 1 ? 'einem Muster' : `${n} Mustern`; };
  function feldZeigen() {
    if (!feld || !glieder[feld.glied] || !zeilen[feld.zeile] || vorschau) { rahmen.hidden = true; if (!zug) setzeText(ortwort, bau ? bau.satz : vorschau ? `Mitschnitt aus ${ausMustern()}${schnitt?.stand.drops.length ? ' · Drops noch ohne Wirbel und Einschlag' : ''}` : absage); return; }
    absage = '';
    const g = glieder[feld.glied], je = bildMass.b / takte, x = lage[feld.glied][0] * bildMass.b + feld.von * je, da = notenIn(feld).length > 0, ab = lage[feld.glied][0] * takte;
    rahmen.hidden = !da;
    const w = `${Math.max(3, (feld.bis - feld.von) * je)}px`, h = `${zeilenHoehe - 1}px`;
    if (rahmen.style.width !== w) rahmen.style.width = w;
    if (rahmen.style.height !== h) rahmen.style.height = h;
    rahmenLage(Math.round(x), feld.zeile * zeilenHoehe + 1);
    const a = Math.round(ab + feld.von) + 1, e = Math.round(ab + feld.bis);
    setzeText(ortwort, `${g.name || `Muster ${g.platz + 1}`} · Takt ${a}${e > a ? ` bis ${e}` : ''} · ${zeilen[feld.zeile].name}${da ? schweigt(feld) ? ' schweigt' : '' : ' hat hier keine Noten'}`);
  }
  function setze(f, an) {
    if (!notenIn(f).length || schweigt(f) === an) return;
    glieder = aendere(f.glied, (g) => ({ ...g, pausen: pauseSetzen(g.pausen, zeilen[f.zeile].ids, f.von * TAKT, f.bis * TAKT, an) }));
    malt.neu = true;
    maleBahnen(f.glied); maleLineal();
  }
  const punkt = (e) => { const r = buehne.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  buehne.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || vorschau) return;
    const f = feldBei(...punkt(e)); if (!f) return;
    feld = f;
    if (!notenIn(f).length) { feldZeigen(); return; }
    buehne.setPointerCapture(e.pointerId);
    malt = { an: !schweigt(f), vorher: glieder, neu: false, x: punkt(e)[0], y: punkt(e)[1] };
    setze(f, malt.an); feldZeigen();
  });
  buehne.addEventListener('pointermove', (e) => {
    const [x, y] = punkt(e), f = feldBei(clampX(x), malt ? klemme(y, 0, zeilen.length * zeilenHoehe - 1) : y);
    if (malt && f) {
      // Auch ein schneller Zug lässt kein Feld aus.
      const n = Math.max(1, Math.ceil(Math.max(Math.abs(x - malt.x) / Math.max(2, bildMass.b / takte), Math.abs(y - malt.y) / zeilenHoehe)));
      for (let i = 1; i <= n; i++) { const z = feldBei(clampX(malt.x + (x - malt.x) * i / n), klemme(malt.y + (y - malt.y) * i / n, 0, zeilen.length * zeilenHoehe - 1)); if (z) setze(z, malt.an); }
      malt.x = x; malt.y = y;
    }
    if (f?.zeile === feld?.zeile && f?.glied === feld?.glied && f?.von === feld?.von && !malt) return;
    feld = f; feldZeigen();
  });
  const clampX = (x) => klemme(x, 0, bildMass.b - 0.01);
  const malEnde = (gilt) => {
    if (!malt) return;
    const m = malt; malt = null;
    if (!m.neu) { feldZeigen(); return; }
    if (gilt) void schreibe(glieder, echt ? spieltKette : true); else { glieder = m.vorher; male(); }
  };
  buehne.addEventListener('pointerup', () => malEnde(true));
  buehne.addEventListener('pointercancel', () => malEnde(false));
  buehne.addEventListener('pointerleave', () => { if (!malt && document.activeElement !== buehne) { feld = null; feldZeigen(); } });
  buehne.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { if (malt) { malEnde(false); e.stopPropagation(); } return; }
    if (e.ctrlKey || e.metaKey || e.altKey || vorschau || !glieder.length) return;
    const f = feld ?? feldAb(0, 0, 0), ganz = (i) => glieder[i].takte * glieder[i].mal;
    const seite = (v) => { const t = f.von + v * pinsel; if (t < 0) return f.glied ? feldAb(f.zeile, f.glied - 1, ganz(f.glied - 1) - 0.01) : f; return t >= ganz(f.glied) ? (glieder[f.glied + 1] ? feldAb(f.zeile, f.glied + 1, 0) : f) : feldAb(f.zeile, f.glied, t); };
    const neu = { ArrowLeft: () => seite(-1), ArrowRight: () => seite(1), ArrowUp: () => ({ ...f, zeile: Math.max(0, f.zeile - 1) }), ArrowDown: () => ({ ...f, zeile: Math.min(zeilen.length - 1, f.zeile + 1) }) }[e.key]?.();
    if (neu) feld = neu;
    else if (e.key === 'Enter' || e.key === ' ') { feld = f; if (notenIn(f).length) { malt = { an: !schweigt(f), vorher: glieder, neu: false }; setze(f, malt.an); malEnde(true); } } else return;
    e.preventDefault(); e.stopPropagation(); feldZeigen();
  });
  wurzel.addEventListener('keydown', (e) => { if (e.key === 'Escape' && verwerfen()) { e.preventDefault(); e.stopPropagation(); } });

  // ── Ab hier spielen, und wo es gerade ist ──
  lineal.addEventListener('click', (e) => {
    if (!takte || (vorschau && (!bau || hoeren.hidden))) return;
    const r = lineal.getBoundingClientRect(), takt = Math.floor(klemme((e.clientX - r.left) / r.width, 0, 0.9999) * takte);
    if (bau) { void spieleBau(takt); return; }
    void (async () => { if (!spieltKette) await schreibe(glieder, true); await studio.editor?.stueckAb?.(takt); })();
  });
  let klingend = -1, allein = false;
  function kopf(b) {
    const hoert = hoertBau(), k = b.kette ?? null, da = !!b.spielt && (!vorschau || hoert) && takte > 0;
    let stelle = null, i = -1;
    if (bau) hoerenZeigen();
    if (da && (spieltKette || hoert) && Number.isInteger(k?.glied) && lage[k.glied]) { i = k.glied; stelle = lage[i][0] + k.anteil * lage[i][1]; }
    // Ohne Kette ist das Muster das ganze Stück. Hat ein Griff sie eben erst angelegt, spielt die Engine es noch eine Viertelsekunde allein weiter.
    else if (da && !hoert && (!echt || (spieltKette && glieder.length === 1)) && b.klingt === glieder[0]?.muster && k) { i = 0; stelle = k.streifen / glieder[0].mal; }
    allein = !!b.spielt && stelle === null;
    if (i !== klingend) { if (bloecke[klingend]) delete bloecke[klingend].el.dataset.klingt; if (bloecke[i]) bloecke[i].el.dataset.klingt = 'true'; klingend = i; }
    fahrt.laufe(stelle, i, b);
    if (stelle === null) { if (!jetzt.hidden) { jetzt.hidden = true; jetztLauf.halte(); setzeText(eckZahl, ''); } return; }
    if (jetzt.hidden) jetzt.hidden = false;
    jetztLauf.setze(stelle * bildMass.b);
    setzeText(eckZahl, String(stimmen[Math.min(stimmen.length - 1, Math.floor(stelle * takte))] ?? ''));
  }

  // ── Leben ──
  const ab = [];
  const themaWacht = new MutationObserver(() => { farben.clear(); fahrt.thema(); if (sicht) male(); });
  pinselZeigen();
  return {
    sichtbar(ja) {
      if (ja === sicht) return;
      sicht = ja; fahrt.sichtbar(ja);
      if (!ja) { while (ab.length) ab.pop()(); themaWacht.disconnect(); jetztLauf.halte(); return; }
      if (weg()?.abonniere) ab.push(weg().abonniere(lies));
      if (studio.ort?.abonniere) ab.push(studio.ort.abonniere(lies));
      if (studio.beiBild) ab.push(studio.beiBild(kopf));
      ab.push(mitschnitt.hoere(mitZeigen));
      themaWacht.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
      lies();
    },
    /** Legt Teile, Bahnen und Namen hin, bevor jemand den Reiter öffnet; gemalt wird, sobald der Browser sie gesetzt hat. */
    * vorbauen(nr) {
      if (sicht) return;
      spur = nr ?? 0; sicht = true; try { lies(); } finally { sicht = false; }
      yield; yield;
      if (sicht || !zeilen.length) return;
      sicht = true; try { male(); } finally { sicht = false; }
    },
    auswahl(nr) { spur = nr ?? 0; if (sicht && zeilen.length) spurZeigen(); },
    weg() { if (hoertBau()) void hoerenEnde(); hoerAb?.(); abmelden?.(); fahrt.weg(); while (ab.length) ab.pop()(); themaWacht.disconnect(); wurzel.remove(); },
  };
}

dockReiterAnmelden({ id: 'ablauf', name: 'Ablauf', symbol: 'ablauf', reihe: 5, begleite: begleiteMitschnitt, bauen: ruesteAblauf });
