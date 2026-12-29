import { ruesteStemWahl, seqStemErgebnis } from './seq-stems.js';
import { baueAusgabeBild } from './seq-ausgabe-bild.js';

/**
 * Reiter „Ausgeben“ des Sequenzer-Studios.
 *
 * Gerechnet wird das gesicherte Projekt (`seqRendern` mit `projekt`); diese Datei
 * kennt weder den Draht noch das Projekt — sie bekommt beides als Funktion und
 * hält nur, was auf ihrer Seite steht.
 *
 * Ein spielendes Deck wird nie ohne Rückfrage überschrieben — wie im
 * Pult: Der erste Klick fragt (an genau dieser Plakette, 5 s), der zweite
 * lädt. Kein `confirm`: Ein blockierender Dialog hielte die Zeichenschleife an.
 */

import { hoerKnopf } from './datei-hoeren.js';
import { mountDeckPlan } from './deckplan.js';
import { uebertrageKopie } from './export-kopie.js';
import { folgeBpm } from './muster-tempo.js';
import { spurNamen } from './seq-mixer-modell.js';
import { seqBesitzer, seqProjektAnzeige } from './seq-projekt.js';
import { symbol } from './symbole.js';
import { blaetterer, sperre } from './geraet-werkzeuge.js';

/**
 * Die Projektzeile des Deckplans aus dem bearbeiteten Projekt: Name, Revision und
 * Länge der gespielten Folge — gerechnet wird in der Engine. `null`, solange kein
 * Projekt bestätigt geladen ist.
 */
export function seqDeckplanProjekt(kontext) {
  const stand = kontext?.stand;
  if (!stand?.name || !stand.revision || !stand.projekt) return null;
  const owner = seqBesitzer(stand.projekt, stand.adresse);
  const z = owner.zustand, ppq = stand.projekt.ppq;
  const muster = id => owner.muster.find(m => m.id === id);
  const folge = z.chainEnabled && z.chain?.length
    ? z.chain.map(g => ({ m: muster(g.patternId), n: g.repeats ?? 1 }))
    : [{ m: muster(z.playingPatternId), n: 1 }];
  const ticks = folge.reduce((summe, { m, n }) => summe + (m?.length?.tick ?? 0) * n, 0);
  const takte = ticks / (ppq * 4);
  return { projekt: stand.name, revision: stand.revision, projektId: stand.projekt.id,
    seqDeck: !stand.adresse || stand.adresse === 'global' ? null : stand.adresse, ppq,
    takte: Number.isInteger(takte) && takte > 0 ? takte : null, bpm: folgeBpm(stand.projekt, stand.adresse) };
}

/**
 * `null`, wenn gerechnet werden kann oder das Projekt unbekannt ist (dann
 * entscheidet die Engine).
 */
export function seqLeerGrund(kontext) {
  const stand = kontext?.stand;
  if (!stand?.projekt) return null;
  let owner;
  try { owner = seqBesitzer(stand.projekt, stand.adresse); } catch { return null; }
  const z = owner?.zustand ?? {}, muster = owner?.muster ?? [];
  const glieder = z.chainEnabled && z.chain?.length
    ? z.chain.filter(g => (g.repeats ?? 1) > 0).map(g => g.patternId)
    : [z.playingPatternId];
  if (!glieder.length) return null;
  const nummern = [];
  for (const id of new Set(glieder)) {
    const i = muster.findIndex(m => m?.id === id);
    if (i < 0) return null;
    if (muster[i].notes?.length) return null;
    nummern.push(i + 1);
  }
  return nummern.length === 1 ? `Muster ${nummern[0]} ist leer` : `Muster ${nummern.join(', ')} sind leer`;
}

/**
 * Was ein Export rechnet: die Kette oder das gespielte Muster, die Takte eines Durchlaufs, das Tempo und was nicht
 * mitklingt. Gerechnet aus dem bearbeiteten Projekt, nicht bei der Engine erfragt: Deren Vorfrage liest und übersetzt
 * jedes Mal das ganze Projekt. Ein stehen gebliebenes Solo oder Stumm gilt im Export wie live und wird darum genannt,
 * nicht aufgehoben.
 */
export function seqAusgabeUmfang(kontext) {
  const stand = kontext?.stand;
  if (!stand?.projekt) return null;
  const owner = seqBesitzer(stand.projekt, stand.adresse), z = owner.zustand;
  const kette = !!z.chainEnabled && !!z.chain?.length;
  const platz = id => owner.muster.findIndex(m => m.id === id);
  const folge = (kette ? z.chain.map(g => [platz(g.patternId), g.repeats ?? 1]) : [[platz(z.playingPatternId), 1]])
    .filter(([i, n]) => i >= 0 && n > 0);
  const takte = folge.reduce((summe, [i, n]) => summe + (owner.muster[i].length?.tick ?? 0) * n, 0) / (stand.projekt.ppq * 4);
  if (!(takte > 0)) return null;
  const an = owner.spuren.filter(t => t.enabled !== false), nenne = t => spurNamen(stand.projekt, stand.adresse).get(t.id) || t.name || 'Spur';
  const solo = an.filter(t => t.channel?.solo === true);
  // Noten nur für stumme Spuren durchsehen: Diese Rechnung läuft bei jedem neuen Projektstand.
  const muster = [...new Set(folge.map(([i]) => i))].map(i => owner.muster[i].notes ?? []);
  const stumm = solo.length ? [] : an.filter(t => t.channel?.mute === true && muster.some(noten => noten.some(n => n.trackId === t.id)));
  const ohne = solo.length ? `Solo: ${solo.length > 3 ? `${solo.length} Spuren` : solo.map(nenne).join(', ')}`
    : stumm.length > 1 ? `${stumm.length} Spuren stumm` : stumm.length ? `${nenne(stumm[0])} stumm` : '';
  return { kette, was: kette ? 'Kette' : `Muster ${folge[0][0] + 1}`, takte, bpm: folgeBpm(stand.projekt, stand.adresse), ohne,
    schluessel: `${stand.name}\n${stand.adresse ?? 'global'}\n${kette}` };
}

/** Ein Name, unter dem man den Beat wiederfindet: Stück, Muster oder Kette, Tag und Uhrzeit dieses Rechners. Er trägt nur
 * Zeichen, die die Engine stehen lässt (`sicherer_name`): Die Datei heißt dann wie der Vorschlag. Steht er schon in
 * `vergeben`, zählt er hoch; die Engine zählt nur, wenn sie gar keinen Namen bekommt. */
export function seqBeatVorschlag(projekt, umfang, wann, vergeben = []) {
  const zwei = n => String(n).padStart(2, '0'), laute = { ä: 'ae', ö: 'oe', ü: 'ue', Ä: 'Ae', Ö: 'Oe', Ü: 'Ue', ß: 'ss' };
  // Tag und Uhrzeit im Projektnamen fallen: Es gilt die Zeit der Ausgabe.
  const stueck = seqProjektAnzeige(projekt ?? '').replace(/\d{1,2}\.\d{1,2}\.(\d{4}|\d{2})?|\d{1,2}:\d{2}/g, ' ')
    .replace(/[äöüÄÖÜß]/g, z => laute[z]).normalize('NFD').replace(/\p{M}+/gu, '')
    .replace(/[^A-Za-z0-9]+/g, '-').replace(/^-/, '').slice(0, 26).replace(/-$/, '') || 'Beat';
  const teil = !umfang ? '' : umfang.kette ? 'Kette' : umfang.was.replace(/^Muster /, 'M');
  const basis = [stueck, teil, `${zwei(wann.getDate())}-${zwei(wann.getMonth() + 1)}`, `${zwei(wann.getHours())}-${zwei(wann.getMinutes())}`]
    .filter(Boolean).join('_');
  let name = basis;
  for (let n = 2; vergeben.includes(name); n += 1) name = `${basis}-${n}`;
  return name;
}

/** Der Umfang als Zeile: „Kette · 208 Takte · 5:12“, „Muster 3 · 4 mal 8 Takte · 0:55 · Solo: Bass“. Ohne den Ausklang; eine
 * Datei, die in sich schließt, hat keinen und sagt „nahtlos“. */
export function seqUmfangText(umfang, laeufe = 1, nahtlos = false) {
  if (!umfang) return '';
  const n = Math.max(1, Number(laeufe) || 1), { takte, bpm } = umfang;
  const zahl = Number.isInteger(takte) ? String(takte) : takte.toFixed(2).replace('.', ',');
  const s = bpm > 0 ? Math.round(takte * n * 240 / bpm) : NaN, zwei = w => String(w).padStart(2, '0');
  const dauer = !Number.isFinite(s) ? '' : s < 3600 ? `${Math.floor(s / 60)}:${zwei(s % 60)}`
    : `${Math.floor(s / 3600)}:${zwei(Math.floor(s / 60) % 60)}:${zwei(s % 60)}`;
  return [umfang.was, `${n > 1 ? `${n} mal ` : ''}${zahl} ${takte === 1 ? 'Takt' : 'Takte'}`, dauer, nahtlos && 'nahtlos', umfang.ohne].filter(Boolean).join(' · ');
}

export function seqSatzOhnePfad(text) {
  return String(text ?? '')
    .replace(/^\s*Export\s+\d+\s*[:·]\s*/i, '')
    .replace(/(?:[A-Za-z]:)?[\\/][^\s„“"'),;]*[\\/][^\s„“"'),;]*/g, '')
    .replace(/\s+·\s*(?=·|$)/g, '').replace(/\s{2,}/g, ' ').trim();
}

/** Wie lange eine Rückfrage gilt, in Millisekunden (wie im Pult). */
const RUECKFRAGE_MS = 5000;
/** So lange muss ein Export zu sehen sein, bevor „Abbrechen“ scharf ist. */
const ABBRUCH_AB_MS = 600;
/** Nur das sichtbare Suchfenster erzeugt Zeilen, die Sitzung verliert keine Ergebnisse. */
const LISTE_SEITE = 40;
/** So viele Beats behält die Liste über einen Neustart hinweg. */
const GEMERKT = 24;
const SUCHE_AB = 6;
const suchtext = wert => String(wert ?? '').normalize('NFD').replace(/\p{M}/gu, '').toLocaleLowerCase('de');
export function filterSeqBeats(beats, suche = '', seite = 0) {
  const woerter = suchtext(suche).trim().split(/\s+/).filter(Boolean);
  const treffer = beats.filter(b => woerter.every(w => suchtext(`${b.name} ${b.pfad}`).includes(w)));
  const letzte = Math.max(0, Math.ceil(treffer.length / LISTE_SEITE) - 1);
  const nummer = Math.max(0, Math.min(letzte, Number.isSafeInteger(seite) ? seite : 0));
  return {gesamt:beats.length, treffer:treffer.length, seite:nummer, letzte,
    beats:treffer.slice(nummer * LISTE_SEITE, (nummer + 1) * LISTE_SEITE)};
}

/** Exportnummern kommen von der Engine. Kein Auftrag wird nachgesendet. */
export function seqExportKontext(ereignis, vorher = []) {
  if (ereignis.type === 'status') return (ereignis.exporte ?? []).filter(j => j.art === 'muster');
  if (ereignis.art !== 'muster' || !Number.isSafeInteger(ereignis.exportId)) return vorher;
  const andere = vorher.filter(j => j.exportId !== ereignis.exportId);
  if (['exportFertig','exportFehler'].includes(ereignis.type) || ereignis.type==='exportAbgebrochen'&&ereignis.beendet===true) return andere;
  if (ereignis.type==='exportAbgebrochen') return [...andere,{...vorher.find(j=>j.exportId===ereignis.exportId),...ereignis,abbruch:true}];
  if (['exportGestartet','exportFortschritt'].includes(ereignis.type)) {
    return [...andere, {...vorher.find(j => j.exportId === ereignis.exportId), ...ereignis}];
  }
  return vorher;
}

/**
 * Die Schätzung eines Stemlaufs als Satzteil: Abgriffe je Frame und Rechenzeit am langsamsten
 * Zielrechner, aus `seqRenderPlan`. Leer, wenn die Engine keine nennt (ältere Engine).
 */
export function stemSchaetzungText(plan) {
  const s = Number(plan?.schaetzungS), k = Number(plan?.abgriffe);
  if (!Number.isFinite(s) || s <= 0 || !Number.isSafeInteger(k) || k <= 0) return '';
  const zeit = s < 90 ? `${Math.ceil(s)} s` : `${Math.ceil(s / 60)} min`;
  return `${k} Abgriffe · geschätzt bis ${zeit} am langsamsten Zielrechner`;
}

/** `0,25` wird `−12,0 dBFS`; null und darunter ist Stille. */
export function spitzeAlsText(spitze) {
  if (!(spitze > 0.0001)) return 'still';
  const db = 20 * Math.log10(spitze);
  return `Spitze ${db < 0 ? '−' : '+'}${Math.abs(db).toFixed(1).replace('.', ',')} dBFS`;
}

const datei = pfad => String(pfad ?? '').split(/[\\/]/).at(-1);
const dateiname = pfad => datei(pfad).replace(/\.(wav|flac)$/i, '');
/** Ein Name zum Lesen: ohne Dateiendung (die Endung steht im `title`). */
const lesename = name => String(name ?? '').replace(/\.(wav|flac)$/i, '');

export function ruesteSeqAusgeben(seite, { rendern, planen = null, stemSpuren, decks, ladeInDeck, projektKontext = () => null, projektLesen = null, welle = null, hoerer = null, kopieAdresse = null, gedaechtnis = null, abbrechen = null, eigeneSitzung = () => null, jetzt = () => performance.now() }) {
  const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });
  const bild = (name) => (typeof document.createElementNS === 'function' ? symbol(name, 16) : null);
  const mitBild = (el, name, text) => { const b = bild(name); if (b) el.append(b); if (text) el.append(baue('span', '', text)); return el; };
  const knopf = (klasse, text) => { const k = baue('button', `knopf knopf-schmal ${klasse}`, text); k.type = 'button'; return k; };
  const benenne = (el, name) => {
    if (el.getAttribute('aria-label') !== name) el.setAttribute('aria-label', name);
    if (el.title !== name) el.title = name;
  };
  const karte = (titel, zeichen) => {
    const k = baue('section', 'seq-fxkarte'), kopf = baue('header', 'seq-fxkarte-kopf');
    kopf.append(mitBild(baue('h3', 'seq-ansicht-titel'), zeichen, titel));
    k.append(kopf);
    return k;
  };
  /** Eine Segmentgruppe (`.segmentleiste`): genau ein Knopf gedrückt, `value` wie ein Auswahlfeld (Proben setzen ihn).
   * `beiWahl(wert, selbst)`: `selbst` heißt, ein Griff hat gewählt und nicht die Seite ihre Vorgabe gestellt. */
  const segmente = (id, name, eintraege, vorgabe, beiWahl) => {
    const g = baue('div', 'segmentleiste seq-segmente'); g.id = id;
    g.setAttribute('role', 'group'); g.setAttribute('aria-label', name);
    const knoepfe = eintraege.map(([wert, text, langname]) => {
      const b = baue('button', '', text); b.type = 'button'; b.dataset.wert = wert;
      if (langname) b.setAttribute('aria-label', langname);
      b.addEventListener('click', () => { if (!b.disabled) setze(wert, true); });
      g.append(b); return b;
    });
    const setze = (wert, selbst = false) => {
      g.value = wert;
      for (const b of knoepfe) { const an = String(b.dataset.wert === wert); if (b.getAttribute('aria-pressed') !== an) b.setAttribute('aria-pressed', an); }
      beiWahl?.(wert, selbst);
    };
    // Eine Probe setzt `value` und schickt `change` (wie bei einem Auswahlfeld).
    g.addEventListener('change', () => { if (knoepfe.some(b => b.dataset.wert === String(g.value))) setze(String(g.value), true); });
    setze(vorgabe);
    return { element: g, knoepfe, setze };
  };

  // ── Rechnen: eine Zeile, Seltenes in „Format“ ──────────────────────
  const rechnen = karte('Beat als Datei', 'export');
  rechnen.classList.add('seq-ausgabe-rechnen');
  const zeile = baue('div', 'seq-ausgabe-zeile');
  const namefeld = baue('label', 'seq-ausgabe-name', 'Name');
  const name = baue('input', ''); name.type = 'text'; name.id = 'seq-ausgabe-name';
  name.maxLength = 48; name.spellcheck = false; name.autocomplete = 'off';
  namefeld.append(name);
  const laeufefeld = baue('div', 'seq-ausgabe-laeufefeld');
  const laeufeMarke = baue('span', 'seq-ausgabe-marke'); mitBild(laeufeMarke, 'schleife'); benenne(laeufeMarke, 'Durchläufe');
  // Was gerechnet wird und wie lang es wird, bevor es rechnet. Die Vorgabe der Durchläufe folgt der Folge: Ein Durchlauf
  // der Kette ist schon das ganze Stück.
  let umfang = null, laeufeSelbst = null, stueck = null;
  const umfangZeile = baue('p', 'seq-ausgabe-stand seq-ausgabe-umfang'); umfangZeile.id = 'seq-ausgabe-umfang';
  umfangZeile.title = 'Länge der Musik; der Ausklang am Ende kommt dazu.';
  const laeufe = segmente('seq-ausgabe-laeufe', 'Durchläufe', [1, 2, 4, 8, 16].map(n => [String(n), String(n), `${n} ${n === 1 ? 'Durchlauf' : 'Durchläufe'}`]), '4',
    (_wert, selbst) => { if (selbst) { laeufeSelbst = umfang?.schluessel ?? null; zeigeUmfang(); } });
  // „Nahtlos“: eine Datei, die als Schleife läuft. Stems haben ihr eigenes Ende; mit ihnen ruht der Kipper.
  const nahtfeld = baue('label', 'schalter seq-ausgabe-schalter');
  const nahtlos = baue('input', ''); nahtlos.type = 'checkbox'; nahtlos.id = 'seq-ausgabe-nahtlos'; nahtlos.checked = false;
  nahtfeld.title = 'Als Schleife: Der Hall vom Ende klingt schon am Anfang, hinten hängt kein Ausklang.';
  nahtlos.setAttribute('aria-description', nahtfeld.title);
  nahtfeld.append(nahtlos, baue('span', '', 'Nahtlos'));
  let mitStems = false;
  const schliesst = () => nahtlos.checked && !mitStems;
  nahtlos.addEventListener('change', () => zeigeUmfang());
  laeufefeld.append(laeufeMarke, laeufe.element, nahtfeld);
  const rechne = knopf('knopf-vorrang seq-ausgabe-rechne seq-symbolknopf', ''); rechne.id = 'seq-ausgabe-rechne';
  const rechneWort = baue('span', '', 'In die Bibliothek');
  { const b = bild('export'); if (b) rechne.append(b); rechne.append(rechneWort); }
  const stand = baue('p', 'seq-ausgabe-stand'); stand.id = 'seq-ausgabe-stand';
  stand.setAttribute('role', 'status');
  // Was gerechnet wird, wie lang es wird und wie weit es ist, steht im Kopf über seinem Bild: Eine Meldung verschiebt darum
  // nichts. Die Zeile darunter ist die Tat.
  rechnen.querySelector('header').append(stand, umfangZeile);
  zeile.append(namefeld, laeufefeld, rechne);
  const vorschau = baueAusgabeBild();
  rechnen.append(vorschau.element, zeile);
  // Offen statt Klappe: Spitze, Ersetzen und Stems entscheiden über die Datei und stehen darum im Bild.
  const format = baue('section', 'seq-ausgabe-format'); format.id = 'seq-ausgabe-format';
  const formatKopf = baue('h4', 'seq-ausgabe-formatkopf'); mitBild(formatKopf, 'zahnrad', 'Format');
  const formatFelder = baue('div', 'seq-ausgabe-formatfelder');
  const pegelfeld = baue('div', 'seq-ausgabe-pegelfeld');
  pegelfeld.append(baue('span', 'seq-ausgabe-feldname', 'Spitze dBFS'));
  const zielpegel = segmente('seq-ausgabe-spitze', 'Sample-Spitze', [['', 'Unverändert', 'So laut wie gebaut; nur was über 0 dBFS ginge, wird auf −1 gesenkt'], ['-1', '−1', '−1 dBFS'], ['-3', '−3', '−3 dBFS'], ['-6', '−6', '−6 dBFS']], '');
  pegelfeld.append(zielpegel.element);
  const ersatzfeld = baue('label', 'schalter seq-ausgabe-schalter');
  const ersatz = baue('input', ''); ersatz.type = 'checkbox'; ersatz.id = 'seq-ausgabe-ersetzen'; ersatz.checked = false;
  ersatz.setAttribute('aria-description', 'Eine vorhandene Datei gleichen Namens wird ersetzt.');
  ersatzfeld.append(ersatz, baue('span', '', 'Datei ersetzen'));
  const familienfeld = baue('label', 'schalter seq-ausgabe-schalter');
  const familie = baue('input', ''); familie.type = 'checkbox'; familie.id = 'seq-ausgabe-familie'; familie.checked = false;
  familienfeld.title = 'Merkt sich diese WAV, damit sich eine später erzeugte MP3 oder Upload-Kopie ihr zuordnen lässt';
  familie.setAttribute('aria-description', 'Master-WAV für die spätere ausdrückliche Zuordnung einer extern erzeugten Hör-MP3 oder Upload-Kopie merken.');
  familienfeld.append(familie, baue('span', '', 'Als Original merken'));
  formatFelder.append(pegelfeld, ersatzfeld, familienfeld);
  format.append(formatKopf, formatFelder);
  rechnen.append(format);
  const stemwahl = ruesteStemWahl(format, stemSpuren);

  // ── Gerechnete Beats, aufs Deck ────────────────────────────────────
  const fertig = karte('Gerechnete Beats', 'audio');
  fertig.classList.add('seq-ausgabe-fertig');
  const suchzeile = baue('div', 'seq-beatsuche');
  const suchlabel = baue('label', ''); mitBild(suchlabel, 'suche');
  const suche = baue('input', ''); suche.type = 'search'; suche.id = 'seq-ausgabe-suche';
  suche.placeholder = 'Name'; suche.setAttribute('aria-label', 'Beats suchen'); suchlabel.append(suche);
  suchzeile.append(suchlabel);
  let blatt = null;
  const liste = baue('ul', 'seq-beatliste'); liste.id = 'seq-ausgabe-liste';
  const leer = baue('p', 'seq-beatliste-leer');
  const leerWort = baue('span', '', 'Noch kein Beat');
  { const b = bild('export'); if (b) leer.append(b); leer.append(leerWort); }
  fertig.append(suchzeile, liste, leer);
  seite.append(rechnen, fertig);
  // Das bearbeitete Projekt als Zeile des Deckplans.
  const deckplan = mountDeckPlan(seite, {decks, beiProjekt: () => {
    let quelle = null;
    const kontext = projektKontext();
    if (kontext?.gesperrt) { deckplan.melde(kontext.grund || 'Zuerst alle Projektgriffe sichern.', 'schlecht'); return; }
    try { quelle = seqDeckplanProjekt(kontext); }
    catch (fehler) { deckplan.melde(`Kein Deckplan aus diesem Projekt: ${fehler.message}`, 'schlecht'); return; }
    if (!quelle) { deckplan.melde('Zuerst ein gesichertes Sequenzerprojekt öffnen.', 'schlecht'); return; }
    if (deckplan.addProjekt(quelle, `${quelle.projekt} · Projekt`)) deckplan.melde(`„${quelle.projekt}“ liegt im Deckplan.`, 'gut');
  }});

  /** @type {{pfad:string,name:string,dauerS:number,spitze:number,plaketten:HTMLButtonElement[]}[]} */
  const beats = [];
  let seiteNr = 0, sichtbare = [];
  let rechnet = false, bedienbar = false, bereit = false;
  let laufende = [], verbindungUnklar = false, hallos = 0, verbunden = false;
  let deckStand = '', rueckfrage = null, zuletzt = null, leerGrund = null;
  /** Die Schätzung des laufenden Stemlaufs, neben dem Fortschritt gezeigt. */
  let schaetzung = '';
  let zielNr = null, zielSeit = 0, abbruchWeg = -Infinity, abbruchVon = null, abgebrochen = false, fehlersatz = '', absage = '';

  /** Standzeile: Symbol und ein kurzer Text; der Pfad steht nur im `title`. */
  function zeigeStand(text, art = '', titel = '') {
    const zeichen = art === 'gut' ? bild('haken') : art === 'schlecht' ? bild('warnung') : null;
    stand.replaceChildren(...(zeichen ? [zeichen] : []), baue('span', '', text));
    stand.dataset.art = art;
    stand.title = titel;
  }

  const vorschlag = () => seqBeatVorschlag(stueck, umfang, new Date(), beats.map(b => lesename(b.name)));
  /** Der Vorschlag steht im leeren Feld und gilt, solange niemand selbst tippt. Er läuft mit der Uhr mit. */
  let vorschlagFuer = '';
  function zeigeVorschlag() {
    const schluessel = `${Math.floor(Date.now() / 60000)}|${stueck}|${umfang?.was}|${beats.length}|${zuletzt?.name}`;
    if (schluessel === vorschlagFuer) return;
    vorschlagFuer = schluessel;
    name.placeholder = vorschlag();
  }

  function zeigeUmfang() {
    const text = seqUmfangText(umfang, laeufe.element.value, schliesst());
    zeigeBild();
    if (umfangZeile.dataset.text === text) return;
    umfangZeile.dataset.text = text;
    umfangZeile.title = schliesst() ? 'Länge der Datei: Sie schließt in sich, hinten hängt kein Ausklang.' : 'Länge der Musik; der Ausklang am Ende kommt dazu.';
    const warn = umfang?.ohne ? bild('warnung') : null;
    umfangZeile.replaceChildren(...(warn ? [warn] : []), baue('span', '', text));
    umfangZeile.dataset.art = umfang?.ohne ? 'gut' : '';
  }

  /** Der Export, den „Abbrechen“ meint: der eigene dieser Verbindung, nach einem Neuladen der Seite der einzige laufende. */
  function abbruchZiel() {
    if (!abbrechen || !bedienbar || verbindungUnklar || abbruchVon !== null) return null;
    const eigener = laufende.find((j) => Number.isFinite(j.sitzung) && j.sitzung === eigeneSitzung());
    const ziel = eigener ?? (!rechnet && laufende.length === 1 ? laufende[0] : null);
    const nr = ziel && !ziel.abbruch ? ziel.exportId : null;
    if (nr !== zielNr) { zielNr = nr; zielSeit = jetzt(); }
    return nr !== null && jetzt() - zielSeit >= ABBRUCH_AB_MS ? nr : null;
  }

  function fuelleDecks() {
    const schluessel = decks().map((d) => d.kurz).join(',');
    if (schluessel === deckStand) return false;
    deckStand = schluessel;
    return true;
  }

  /** Das Bild des Stücks: nur solange die Seite zu sehen ist. */
  let gesehen = false;
  function zeigeBild() {
    if (!gesehen) return;
    let da = null;
    try { da = (projektLesen ?? projektKontext)(); } catch { da = null; }
    vorschau.zeige(da, laeufe.element.value);
    vorschau.nenne(`Das geht hinaus: ${seqUmfangText(umfang, laeufe.element.value, schliesst()) || 'noch nichts'}`);
  }

  if (typeof IntersectionObserver === 'function') {
    new IntersectionObserver((e) => { gesehen = e.at(-1).isIntersecting; zeigeBild(); }).observe(rechnen);
  }

  // Einmal je Projektstand: `projektLesen` liefert den bestätigten Stand ohne Kopie, und der wird nie verändert, nur
  // ersetzt.
  let leerMerk = { stand: undefined, grund: null };
  function sperrGrund() {
    let kontext = null;
    try { kontext = (projektLesen ?? projektKontext)(); } catch { kontext = null; }
    const stand = kontext?.stand ?? null;
    if (stand && stand === leerMerk.stand) { leerGrund = leerMerk.grund; return leerGrund; }
    try { leerGrund = seqLeerGrund(kontext); } catch { leerGrund = null; }
    leerMerk = { stand: projektLesen ? stand : undefined, grund: leerGrund };
    stueck = stand?.name ?? null;
    try { umfang = seqAusgabeUmfang(kontext); } catch { umfang = null; }
    if (umfang && laeufeSelbst !== umfang.schluessel) {
      laeufeSelbst = null;
      const vorgabe = umfang.kette ? '1' : '4';
      if (laeufe.element.value !== vorgabe) laeufe.setze(vorgabe);
    }
    zeigeUmfang();
    return leerGrund;
  }

  function zeichneKnoepfe() {
    const zu = !bedienbar || !bereit || rechnet || laufende.length > 0 || verbindungUnklar;
    vorschau.rechnet(rechnet || laufende.length ? laufende[0]?.anteil ?? 0 : null);
    const abbruch = abbruchZiel() !== null;
    for (const feld of [name, ersatz, familie, ...laeufe.knoepfe]) if (feld.disabled !== zu) feld.disabled = zu;
    if (rechne.disabled !== (zu && !abbruch)) rechne.disabled = zu && !abbruch;
    const stems = stemwahl.zeichne(zu);
    if (mitStems !== stems) { mitStems = stems; zeigeUmfang(); }
    for (const b of [...zielpegel.knoepfe, nahtlos]) { const aus = zu || stems; if (b.disabled !== aus) b.disabled = aus; }
    const grund = zu ? null : sperrGrund();
    zeigeVorschlag();
    sperre(rechne, grund, abbruch ? 'Export abbrechen' : 'In die Bibliothek');
    const text = abbruch ? 'Abbrechen' : rechnet ? 'rechnet …' : 'In die Bibliothek';
    if (rechneWort.textContent !== text) { if (rechneWort.textContent === 'Abbrechen') abbruchWeg = jetzt(); rechneWort.textContent = text; }
    const gilt = rueckfrage && jetzt() - rueckfrage.zeit < RUECKFRAGE_MS ? rueckfrage : null;
    if (rueckfrage && !gilt) rueckfrage = null;
    for (const b of sichtbare) {
      for (const p of b.plaketten) {
        const d = p.dataset.deck, frage = !!gilt && gilt.pfad === b.pfad && gilt.deck === d;
        if (p.disabled !== !bedienbar) p.disabled = !bedienbar;
        if (p.dataset.rueckfrage === String(frage)) continue;
        p.dataset.rueckfrage = String(frage);
        const warn = frage ? bild('warnung') : null;
        p.replaceChildren(warn ?? baue('span', '', frage ? '!' : d.toUpperCase()));
        benenne(p, frage ? `Deck ${d.toUpperCase()} spielt — noch einmal klicken lädt „${b.name}“` : `„${b.name}“ auf Deck ${d.toUpperCase()} laden`);
      }
    }
    leer.hidden = sichtbare.length > 0;
  }

  let hoerZeilen = [];
  const hoeren = hoerer?.({ studio: true, geaendert: () => {
    for (const zeige of hoerZeilen) zeige();
    if (hoeren.satz()) zeigeStand(hoeren.satz(), 'schlecht');
  } }) ?? null;
  if (hoeren && typeof IntersectionObserver === 'function') {
    new IntersectionObserver((e) => { if (!e.at(-1).isIntersecting) hoeren.halt(); }).observe(seite);
  }
  /** Ein Klick in die Welle hört ab dieser Stelle; klingt die Datei schon, springt sie dorthin. */
  function hoereAb(beat, welle_, e) {
    const r = welle_.getBoundingClientRect(), anteil = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
    if (hoeren.klingt(beat.pfad)) hoeren.halt();
    // Kurz vor dem Ende bliebe nur ein Klick zu hören: Die letzte Sekunde gehört dazu.
    hoeren.hoere(beat.pfad, { name: lesename(beat.name), dauerS: beat.dauerS, vonS: Math.max(0, Math.min(anteil * beat.dauerS, beat.dauerS - 1)) });
  }
  async function speichereKopie(beat, k) {
    k.disabled = true;
    try {
      const { weg } = await uebertrageKopie(datei(beat.pfad), kopieAdresse(beat.pfad));
      zeigeStand(weg === 'datei' ? 'Kopie gespeichert' : 'Kopie an den Browser übergeben', 'gut');
    } catch (fehler) {
      if (fehler?.name !== 'AbortError') zeigeStand(`Kopie nicht gespeichert: ${seqSatzOhnePfad(fehler?.message ?? fehler)}`, 'schlecht');
    } finally { k.disabled = false; }
  }

  function zeichneListe() {
    hoerZeilen = [];
    const bild_ = filterSeqBeats(beats, suchzeile.hidden ? '' : suche.value, seiteNr); seiteNr = bild_.seite;
    const alleDecks = decks();
    sichtbare = bild_.beats.map(beat => {
      const z = baue('li', '');
      const dauer = Number.isFinite(beat.dauerS) ? `${beat.dauerS.toFixed(1).replace('.', ',')} s` : '? s';
      const pegel = Number.isFinite(beat.spitze) ? spitzeAlsText(beat.spitze) : 'Spitze nicht gemeldet';
      const nameEl = baue('span', 'seq-beat-datei', lesename(beat.name)); nameEl.title = beat.pfad;
      const gruppe = baue('div', 'seq-beat-decks'); gruppe.setAttribute('role', 'group'); gruppe.setAttribute('aria-label', 'Aufs Deck');
      const plaketten = alleDecks.map(d => {
        const p = baue('button', 'deck-plakette seq-beat-aufs-deck', d.kurz.toUpperCase()); p.type = 'button';
        p.dataset.deck = d.kurz; p.dataset.pfad = beat.pfad; p.dataset.rueckfrage = 'false';
        benenne(p, `„${beat.name}“ auf Deck ${d.kurz.toUpperCase()} laden`);
        gruppe.append(p); return p;
      });
      // Vorbelegt wird nur, was der Beleg der Engine sagt (Tempo, Rate, musikalische
      // Frames und Takte); was fehlt, bleibt leer. Ein Stemexport wird je Datei eine
      // eigene Zeile.
      const planen = knopf('seq-beat-planen seq-symbolknopf', '');
      planen.dataset.nurSymbol = 'true';
      { const b = bild('plus'); if (b) planen.append(b); }
      benenne(planen, beat.stems ? 'Stems zum Deckplan' : 'Zum Deckplan');
      planen.addEventListener('click', () => {
        if (beat.stems) { deckplan.addStems(beat.stems, beat); return; }
        deckplan.addSource({id:beat.pfad, revision:String(beat.exportId ?? `Sitzung-${beat.pfad}`), path:beat.pfad,
          rate:beat.umfang?.abtastrate, bpm:beat.bpm, musikFrames:beat.umfang?.musikFrames, takte:beat.umfang?.takte}, beat.name);
      });
      // Seine Welle ist dieselbe wie in der Bibliothek: Man sieht dem Beat an, wo er dicht ist.
      const wellenbild = welle?.(beat.pfad, 32);
      if (wellenbild) {
        wellenbild.classList.add('seq-beat-welle'); z.append(wellenbild);
        if (hoeren && beat.dauerS > 0) { wellenbild.title = 'Ab hier reinhören'; wellenbild.addEventListener('click', (e) => hoereAb(beat, wellenbild, e)); }
      }
      const taten = baue('div', 'seq-beat-taten');
      if (hoeren) {
        const { knopf: k, zeige } = hoerKnopf(hoeren, { pfad: beat.pfad, name: lesename(beat.name), dauerS: beat.dauerS }, 'seq-beat-tat');
        hoerZeilen.push(zeige); taten.append(k);
      }
      if (kopieAdresse) {
        const k = baue('button', 'seq-beat-tat'); k.type = 'button';
        { const b = bild('ablage'); if (b) k.append(b); }
        benenne(k, 'Kopie speichern');
        k.addEventListener('click', () => { void speichereKopie(beat, k); });
        taten.append(k);
      }
      taten.append(planen);
      z.append(nameEl, baue('span', 'seq-beat-mass', `${dauer} · ${pegel}`), gruppe, taten);
      if(beat.stems?.master)z.append(baue('span','seq-beat-routing','Enthält Projektmaster · beim Auflegen wirkt der Pultmaster erneut.'));
      return {...beat, zeile:z, plaketten};
    });
    liste.replaceChildren(...sichtbare.map(b => b.zeile));
    suchzeile.hidden = beats.length < SUCHE_AB;
    if (bild_.letzte > 0 && !blatt) {
      blatt = blaetterer(suchzeile, { symbolName: 'audio', beschriftung: 'Seiten der Beatliste', zurueck: 'Vorige Seite',
        vor: 'Nächste Seite', beiRichtung: (r) => { seiteNr += r; zeichneListe(); }, klasse: 'seq-beatblaetterer' });
    }
    if (blatt) {
      blatt.element.hidden = bild_.letzte < 1;
      blatt.zeige(`${bild_.seite + 1}/${bild_.letzte + 1}`, { amAnfang: bild_.seite === 0, amEnde: bild_.seite === bild_.letzte,
        satz: `Seite ${bild_.seite + 1} von ${bild_.letzte + 1} · ${bild_.treffer} von ${bild_.gesamt} Beats` });
    }
    leerWort.textContent = beats.length ? 'Kein Treffer' : 'Noch kein Beat';
    // Solange es nichts zu listen gibt, gehört die Breite dem Bild des Stücks.
    fertig.dataset.leer = String(!beats.length);
    zeichneKnoepfe();
  }

  /** Ein Beat auf ein Deck: 'geladen', 'rueckfrage' (spielendes Deck, erster Klick) oder 'gesperrt'. */
  function aufsDeck(pfad, ziel) {
    const d = decks().find((x) => x.kurz === ziel);
    if (!bedienbar || !d || typeof pfad !== 'string' || !pfad) return 'gesperrt';
    const beat = beats.find((b) => b.pfad === pfad);
    const beatName = beat?.name || dateiname(pfad);
    const gefragt = rueckfrage && rueckfrage.deck === ziel && rueckfrage.pfad === pfad
      && jetzt() - rueckfrage.zeit < RUECKFRAGE_MS;
    if (d.laeuft === true && !gefragt) {
      rueckfrage = { deck: ziel, pfad, zeit: jetzt() };
      zeichneKnoepfe();
      // Nach fünf Sekunden steht wieder der Buchstabe da (auch ohne Bericht).
      if (typeof setTimeout === 'function') setTimeout(() => zeichneKnoepfe(), RUECKFRAGE_MS + 50);
      return 'rueckfrage';
    }
    rueckfrage = null;
    ladeInDeck(ziel, pfad, beatName);
    zeigeStand(`${lesename(beatName)} · Deck ${ziel.toUpperCase()}`, 'gut', pfad);
    zeichneKnoepfe();
    return 'geladen';
  }

  function merke(e) {
    const pfad = typeof e.pfad === 'string' ? e.pfad : '';
    if (!pfad) return;
    // Derselbe Name noch einmal gerechnet ersetzt die Datei — und die Zeile. Ein
    // `exportFertig` zum selben Pfad trägt weniger als `seqGerendert`: Was es nicht
    // nennt, bleibt aus dem Beleg stehen (Tempo, Umfang, Stems).
    const alt = beats.findIndex((b) => b.pfad === pfad);
    const vorher = alt >= 0 && e.type === 'exportFertig' ? beats[alt] : {};
    if (alt >= 0) beats.splice(alt, 1);
    beats.unshift({pfad, name:e.name ?? vorher.name ?? pfad, dauerS:e.dauerS ?? vorher.dauerS, spitze:e.spitze ?? vorher.spitze,
      exportId:e.exportId ?? vorher.exportId, stems:e.stems ?? vorher.stems, familie:e.familie ?? vorher.familie,
      bpm:e.bpm ?? vorher.bpm, umfang:e.umfang ?? vorher.umfang});
    zuletzt = beats[0];
    gedaechtnis?.schreibe(beats.slice(0, GEMERKT));
    zeichneListe();
  }

  /** Derselbe Weg wie „In die Bibliothek“ mit den Werten der Seite; `null`, wenn gesperrt oder abgelehnt. */
  async function rechneJetzt() {
    absage = '';
    if (rechnet || laufende.length || verbindungUnklar || !bedienbar || !bereit) return null;
    const grund = sperrGrund();
    if (grund) { zeigeStand(grund, 'schlecht'); zeichneKnoepfe(); return null; }
    const n = Number(laeufe.element.value);
    rechnet = true; abgebrochen = false; fehlersatz = '';
    zeigeStand('rechnet …');
    zeichneKnoepfe();
    try {
      const stems=stemwahl.wunsch();
      // Vorab die Schätzung: Ein Stemlauf dauert Frames × Abgriffe. Ohne Plan rechnet er trotzdem.
      schaetzung='';
      if (stems && planen) {
        try { schaetzung=stemSchaetzungText(await planen(n,stems)); if (schaetzung) zeigeStand(`rechnet … · ${schaetzung}`); }
        catch { schaetzung=''; }
      }
      const ziel = zielpegel.element.value;
      const e = await rendern(name.value.trim() || vorschlag(), n,stems||ziel===''?null:Number(ziel),ersatz.checked,stems,familie.checked,!stems&&nahtlos.checked);
      const stemtext=stems?seqStemErgebnis(e):null;
      merke(e);
      if(stems){zeigeStand(seqSatzOhnePfad(stemtext),'gut',e.pfad ?? '');}
      else {
        const dauer = Number.isFinite(e.dauerS) ? `${e.dauerS.toFixed(1).replace('.', ',')} s` : '? s';
        zeigeStand(`${lesename(e.name ?? dateiname(e.pfad))} · ${dauer} · ${spitzeAlsText(Number(e.spitze ?? 0))}`, 'gut', e.pfad ?? '');
      }
      return { pfad: e.pfad ?? null, name: e.name ?? dateiname(e.pfad), dauerS: e.dauerS ?? null, spitze: e.spitze ?? null };
    } catch (fehler) {
      // Der Satz aus `exportFehler` sagt mehr als die Absage des Befehls: nur er nennt eine liegen gebliebene Teildatei.
      absage = abgebrochen ? 'Abgebrochen' : fehlersatz || seqSatzOhnePfad(fehler?.message ?? fehler) || 'Nicht gerechnet';
      zeigeStand(absage, abgebrochen ? '' : 'schlecht');
      return null;
    } finally {
      rechnet = false;
      zeichneKnoepfe();
    }
  }

  rechne.addEventListener('click', () => {
    if (rechne.disabled) return;
    // Beim Rechnen ist es der Abbruch: mit der Nummer der Engine, nicht der des Befehls.
    const ziel = abbruchZiel();
    if (ziel !== null) {
      if (!abbrechen(ziel)) { zeigeStand('Abbruch nicht gesendet: keine Verbindung zur Engine', 'schlecht'); return; }
      abbruchVon = ziel; abgebrochen = true;
      zeigeStand('Abbruch angefordert …');
      zeichneKnoepfe();
      return;
    }
    if (rechneWort.textContent === 'Abbrechen' || jetzt() - abbruchWeg < ABBRUCH_AB_MS) { zeichneKnoepfe(); return; }
    // Gesperrt mit Grund (leeres Muster): Der Klick nennt ihn, statt still nichts zu tun.
    if (rechne.getAttribute('aria-disabled') === 'true') { zeigeStand(rechne.dataset.grund || 'Gesperrt', 'schlecht'); return; }
    void rechneJetzt();
  });
  // Wer einen Namen tippt, schließt mit der Eingabetaste ab.
  name.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !rechne.disabled) { e.preventDefault(); rechne.click(); } });
  suche.addEventListener('input', () => { seiteNr = 0; zeichneListe(); });
  liste.addEventListener('click', e => {
    const k = e.target.closest('[data-pfad]');
    if (!k || k.disabled || !k.dataset.deck) return;
    aufsDeck(k.dataset.pfad, k.dataset.deck);
  });

  try { for (const b of gedaechtnis?.lies() ?? []) if (typeof b?.pfad === 'string' && b.pfad) beats.push(b); } catch { /* ohne Gedächtnis beginnt die Liste leer */ }
  fuelleDecks(); zeichneListe();
  return {
    ergebnis:merke,
    // Vertrag mit dem Studiokopf: derselbe Weg wie im Reiter.
    rechneJetzt,
    zustand() {
      const zu = !bedienbar || !bereit || laufende.length > 0 || verbindungUnklar;
      const grund = zu ? null : sperrGrund();
      return { bereit: !zu && !rechnet && !grund, rechnet: rechnet || laufende.length > 0, grund,
        umfang: seqUmfangText(umfang, laeufe.element.value, schliesst()), absage,
        zuletzt: zuletzt ? { pfad: zuletzt.pfad, name: zuletzt.name, dauerS: zuletzt.dauerS ?? null, spitze: zuletzt.spitze ?? null } : null };
    },
    aufsDeck,
    decks: () => decks().map((d) => ({ kurz: d.kurz, laeuft: d.laeuft === true })),
    // Das Pult ruft dies bei jedem hello, auch beim ersten (index.js).
    verbindungReset() { if(!verbunden)return; verbindungUnklar=true;zeigeStand('Verbindung unterbrochen','schlecht');zeichneKnoepfe(); },
    ereignis(e) {
      laufende=seqExportKontext(e,laufende);
      if(abbruchVon!==null&&!laufende.some(j=>j.exportId===abbruchVon))abbruchVon=null;
      // Erst ein zweites hello ist eine Wiederverbindung.
      if(e.type==='hello'&&++hallos>1)verbindungUnklar=true;
      if(e.type==='status') {
        if(verbindungUnklar&&!laufende.length)zeigeStand('Wieder verbunden · kein Export läuft');
        verbindungUnklar=false;verbunden=true;
      }
      if(laufende.length&&abbruchVon===null)zeigeStand(`rechnet … ${laufende.map(j=>`${Math.round((j.anteil??0)*100)} %`).join(' · ')}${schaetzung?` · ${schaetzung}`:''}`);
      if(e.type==='exportFertig'&&e.art==='muster') {
        merke({...e,name:dateiname(e.pfad),spitze:null});
        zeigeStand(dateiname(e.pfad),'gut',e.pfad ?? '');
      }
      if(e.type==='exportFehler'&&e.art==='muster') {
        const satz=seqSatzOhnePfad(e.message)||'Nicht gerechnet';
        // Nach einem Abbruch heißt das: Er ging nicht sauber aus. Das ist kein
        // „Abgebrochen“.
        if(rechnet&&Number.isFinite(e.sitzung)&&e.sitzung===eigeneSitzung()){abgebrochen=false;fehlersatz=satz;}
        zeigeStand(satz,'schlecht');
      }
      if(e.type==='exportAbgebrochen'&&e.art==='muster')zeigeStand(e.beendet?'Abgebrochen':'Abbruch angefordert …');
      zeichneKnoepfe();
    },
    zeichne(an, projektBereit) {
      bedienbar = !!an; bereit = !!projektBereit;
      deckplan.setEnabled(bedienbar);
      if (fuelleDecks()) zeichneListe(); else zeichneKnoepfe();
    },
  };
}
