// Feste Zielzeilen, Freigabe und wieder lesbare Quittungen. Projektzeilen
// (gespeichertes Projekt mit Revision, in Geräterate gerechnet), Stems als
// einzelne Zeilen, Eingabe in Takten statt Frames, Vorbelegung nur aus dem Beleg
// der Engine, Abbruch eines laufenden Plans und automatisches Nachlesen der
// Quittungen.
import { token } from './websocket.js';
import { fokusParken } from './fokus-parken.js';
import { SEQ_TRANSFER_TROCKEN } from './seq-transfer.js';
import { symbol } from './symbole.js';

export function taktFrames(takt, bpm, rate) {
  return Math.round((takt - 1) * 4 * 60 * rate / bpm);
}

/** Die Frames einer Dateizeile aus Takten. Deckt der Bereich genau den
 * gerechneten Umfang ab, gilt die Framezahl des Belegs, nicht die Rechnung. */
export function dateiBereich({ vonTakt, bisTakt, bpm, rate, musikFrames, takte }) {
  if (![vonTakt, bisTakt, bpm, rate].every(Number.isFinite) || bisTakt <= vonTakt || bpm <= 0 || rate <= 0) return null;
  const ganz = vonTakt === 1 && Number.isSafeInteger(musikFrames) && Number.isFinite(takte) && Math.abs(bisTakt - 1 - takte) < 1e-9;
  const fromFrame = taktFrames(vonTakt, bpm, rate);
  const toFrame = ganz ? musikFrames : taktFrames(bisTakt, bpm, rate);
  const beats = Math.round((bisTakt - vonTakt) * 4);
  if (!Number.isSafeInteger(fromFrame) || !Number.isSafeInteger(toFrame) || toFrame <= fromFrame
    || Math.abs((bisTakt - vonTakt) * 4 - beats) > 1e-9) return null;
  return { fromFrame, toFrame, beats };
}

export function validateDeckRows(rows) {
  if (!Array.isArray(rows) || rows.length < 1 || rows.length > 16) throw new Error('1 bis 16 Zeilen mit Zieldeck wählen.');
  const keys = new Set(), decks = new Set();
  for (const row of rows) {
    if (!row.key || keys.has(row.key) || !/^[a-p]$/.test(row.deck) || decks.has(row.deck)) {
      throw new Error('Jede Zeilenkennung und jedes Zieldeck darf nur einmal vorkommen.');
    }
    keys.add(row.key); decks.add(row.deck);
    if (!!row.source === !!row.projekt) throw new Error('Jede Zeile nennt genau eine Quelle: Datei oder Projekt.');
    const s = row.source;
    if (s && (!s.id || !s.revision || !s.path || !s.origin || !Number.isFinite(s.bpm) || s.bpm < 20 || s.bpm > 400
      || !Number.isSafeInteger(s.rate) || s.rate < 1 || !Number.isSafeInteger(s.fromFrame) || s.fromFrame < 0
      || !Number.isSafeInteger(s.toFrame) || s.toFrame <= s.fromFrame || !Number.isSafeInteger(s.beats) || s.beats < 1)) {
      throw new Error('Quelle, Revision, Ursprung, Tempo und ganze Takte fehlen.');
    }
    const p = row.projekt;
    if (p && (!p.projekt || !p.revision || !p.origin || !Number.isSafeInteger(p.vonTick) || p.vonTick < 0
      || !Number.isSafeInteger(p.bisTick) || p.bisTick <= p.vonTick)) {
      throw new Error('Projekt, Revision, Ursprung und ganze Takte fehlen.');
    }
  }
}

/** Erst den Status, dann den Rumpf: Eine Absage ohne JSON wird ein Satz. */
async function lies(response) {
  const text = await response.text();
  let wert = null;
  try { wert = text ? JSON.parse(text) : null; } catch { wert = null; }
  if (!response.ok) throw new Error(wert?.message || wert?.grund || text.trim() || `HTTP ${response.status}`);
  if (wert === null) throw new Error('Keine lesbare Antwort der Engine.');
  return wert;
}

/** Schmale Grenze zum Deckplan der Engine. */
export function createDeckPlanClient({ fetcher = (...args) => fetch(...args), getToken = token } = {}) {
  async function call(path, body) {
    return lies(await fetcher(path, { method: 'POST', headers: {'Content-Type':'application/json'},
      body: JSON.stringify({token:getToken(), ...body}), cache:'no-store' }));
  }
  async function read(path, planId) {
    const query = new URLSearchParams({token:getToken()});
    if (planId !== undefined) query.set('planId', String(planId));
    return lies(await fetcher(`${path}?${query}`, {cache:'no-store'}));
  }
  return {
    plan(rows) { validateDeckRows(rows); return call('/deckplan', {rows}); },
    execute(plan, approvals) {
      const keys = new Set(approvals.map(a => a.key));
      if (keys.size !== approvals.length || approvals.some(a => !plan.rows.some(r => r.key === a.key))) {
        throw new Error('Genehmigung enthält doppelte oder fremde Zeilen.');
      }
      return call('/deckplan/ausfuehren', {planId:plan.planId, approvals});
    },
    read(planId) { return read('/deckplan', planId); },
    cancel(planId) { return call('/deckplan/abbrechen', {planId}); },
    discard(planId) { return call('/deckplan/verwerfen', {planId}); },
    start(planId, keys) { return call('/deckplan/start', {planId,keys}); },
    readStart() { return read('/deckplan/start'); },
  };
}

const zahl = n => Number(n).toLocaleString('de-DE');
const WEGE = { datei: 'unverändert', gewandelt: 'in Geräterate gewandelt', projekt: 'in Geräterate gerechnet' };
const PHASEN = { uebertragen: 'übertragen', konfliktOderFehler: 'nicht übertragen', ausgelassen: 'nicht freigegeben', abgebrochen: 'abgebrochen' };

/**
 * Matrix im Reiter Ausgeben. Alle Angaben bleiben auch nach einem Konflikt in ihrer Zeile. Eine
 * Schrittfolge Prüfen · Übertragen · Starten; „Projekt“ steht im Kartenkopf (`beiProjekt`), die
 * leere Karte sagt in einem Satz, woher Quellen kommen.
 */
export function mountDeckPlan(host, { decks, beiProjekt = null, client = createDeckPlanClient(), pause = ms => new Promise(r => setTimeout(r, ms)) }) {
  const make = (tag, text = '') => Object.assign(document.createElement(tag), {textContent:text});
  const bild = (name) => (typeof document.createElementNS === 'function' ? symbol(name, 16) : null);
  const card = make('section'); card.className = 'seq-fxkarte seq-deckplan';
  if (!document.querySelector('link[data-deckplan]')) {
    const style = make('link'); style.rel = 'stylesheet'; style.href = '/css/deckplan.css'; style.dataset.deckplan = 'true'; document.head.append(style);
  }
  const kopf = make('header'); kopf.className = 'seq-deckplan-kopf';
  const titel = make('h3'); { const b = bild('decks'); if (b) titel.append(b); titel.append(make('span', 'Deckplan')); }
  // Leer ist der Plan eine Zeile: wofür er da ist und der Knopf, der ihn füllt.
  const leer = make('p', 'Mehrere Beats zusammen auf den Decks starten'); leer.className = 'seq-deckplan-leer';
  kopf.append(titel, leer);
  if (beiProjekt) {
    const projekt = make('button'); projekt.type = 'button'; projekt.className = 'knopf knopf-schmal seq-symbolknopf seq-projekt-planen';
    { const b = bild('plus'); if (b) projekt.append(b); projekt.append(make('span', 'Projekt')); }
    projekt.setAttribute('aria-label', 'Bearbeitetes Projekt zum Deckplan');
    projekt.addEventListener('click', () => beiProjekt());
    kopf.append(projekt);
  }
  card.append(kopf);
  const list = make('div'); card.append(list);
  const knoepfe = make('div'); knoepfe.className = 'seq-deckplan-knoepfe';
  knoepfe.setAttribute('role', 'group'); knoepfe.setAttribute('aria-label', 'Deckplan in drei Schritten');
  const schritt = (klasse, ziffer, zeichen, wort, langname) => {
    const k = make('button'); k.type = 'button'; k.className = `knopf knopf-schmal seq-symbolknopf seq-deckplan-schritt ${klasse}`;
    if (ziffer) { const z = make('span', ziffer); z.className = 'seq-schritt-ziffer'; z.setAttribute('aria-hidden', 'true'); k.append(z); }
    const b = bild(zeichen); if (b) k.append(b);
    k.append(make('span', wort));
    if (langname) k.setAttribute('aria-label', langname);
    return k;
  };
  const prepare = schritt('seq-deckplan-pruefen', '1', 'haken', 'Prüfen', 'Schritt 1: Deckplan prüfen');
  const execute = schritt('seq-deckplan-uebertragen', '2', 'decks', 'Übertragen', 'Schritt 2: Freigegebene übertragen');
  const start = schritt('seq-deckplan-starten', '3', 'spiel', 'Starten', 'Schritt 3: Gewählte Loops gemeinsam starten');
  const cancel = schritt('seq-deckplan-abbrechen', '', 'x', 'Abbrechen', 'Übertragung abbrechen');
  const next = schritt('seq-deckplan-neu', '', 'neu', 'Neuer Plan', 'Neuer Deckplan');
  const status = make('p', ''); status.setAttribute('role', 'status');
  knoepfe.append(prepare, execute, start, cancel, next);
  card.append(knoepfe, status); host.append(card);
  const entries = [];
  let plan = null, busy = false, pendingStart = null, folge = 0;
  function controls() {
    const laeuft = plan?.phase === 'laeuft';
    prepare.disabled = busy || !!plan || entries.length === 0;
    execute.disabled = busy || !plan || plan.phase !== 'geplant';
    cancel.disabled = !laeuft;
    cancel.hidden = !laeuft;
    start.disabled = busy || !['beendet', 'abgebrochen'].includes(plan?.phase) || !!pendingStart;
    next.disabled = busy || laeuft;
    leer.hidden = entries.length > 0 || !!plan;
    knoepfe.hidden = !leer.hidden;
  }
  async function run(button, action) {
    if (busy) return;
    // Der gedrückte Knopf sperrt sich gleich; den Fokus hält solange die Karte statt
    // <body>, danach geht er zurück.
    const aktiv = document.activeElement;
    const zurueck = card.contains?.(aktiv) ? fokusParken(aktiv, card) : () => {};
    busy = true; controls();
    try { await action(); } catch (error) { status.textContent = `Nicht bestätigt: ${error.message}`; }
    finally {
      busy = false; controls(); zurueck();
      // Sperrt sich der Knopf durch die Arbeit selbst (etwa „Vorbereiten“ nach dem Plan), geht der
      // Fokus zum nächsten Schritt statt an die Karte.
      if (button.disabled && !next.disabled && document.activeElement === card) next.focus?.({preventScroll:true});
    }
  }
  function zeile(entry) {
    const f = entry.fields;
    const vonTakt = Number(f.vonTakt.value), bisTakt = Number(f.bisTakt.value);
    if (entry.art === 'projekt') {
      const ppq = entry.quelle.ppq;
      if (![vonTakt, bisTakt].every(Number.isInteger) || vonTakt < 1 || bisTakt <= vonTakt || !Number.isSafeInteger(ppq)) return null;
      return {key:entry.key, deck:entry.target.value, projekt:{projekt:entry.quelle.projekt, revision:entry.quelle.revision,
        ...(entry.quelle.projektId ? {projektId:entry.quelle.projektId} : {}),
        ...(entry.quelle.seqDeck ? {seqDeck:entry.quelle.seqDeck} : {}),
        vonTick:(vonTakt - 1) * ppq * 4, bisTick:(bisTakt - 1) * ppq * 4, origin:f.origin.value.trim(), modus:'momentaufnahme'}};
    }
    const bpm = Number(f.bpm.value);
    const b = dateiBereich({vonTakt, bisTakt, bpm, rate:entry.quelle.rate, musikFrames:entry.quelle.musikFrames, takte:entry.quelle.takte});
    if (!b) return null;
    return {key:entry.key, deck:entry.target.value, source:{id:entry.quelle.id, revision:entry.quelle.revision,
      path:entry.quelle.path, origin:f.origin.value.trim(), bpm, rate:entry.quelle.rate, ...b}};
  }
  function vorschau(entry) {
    const r = zeile({...entry, target:{value:'b'}});
    if (entry.art === 'projekt') {
      entry.rechnung.textContent = r ? `Gerechnet wird beim Übertragen: Takt ${entry.fields.vonTakt.value} bis ${entry.fields.bisTakt.value} in Geräterate.`
        : 'Takte als ganze Zahlen ab 1 eintragen; das Ende liegt hinter dem Anfang.';
      return;
    }
    entry.rechnung.textContent = r
      ? `= Frames ${zahl(r.source.fromFrame)}–${zahl(r.source.toFrame)} bei ${zahl(r.source.rate)} Hz · ${r.source.beats} Schläge`
      : (Number.isFinite(entry.quelle.rate) ? 'Tempo und ganze Takte (Ende hinter dem Anfang) eintragen.'
        : 'Die Engine hat zu dieser Datei keine Rate gemeldet — sie lässt sich nicht planen.');
  }
  function show(current) {
    plan = current;
    for (const entry of entries) {
      const row = plan.rows.find(r => r.key === entry.key);
      if (!row) { entry.result.textContent = 'Nicht im Plan: kein Zieldeck gewählt.'; continue; }
      const f = row.deckFassung;
      const fassung = f ? `${WEGE[f.weg] ?? f.weg} · ${zahl(f.rate)} Hz · Loop ${zahl(f.fromFrame)}–${zahl(f.toFrame)} · ${f.beats} Schläge · ${f.bpm} BPM · Ursprung ${f.origin}` : 'keine Deckfassung';
      const r = row.result;
      const version = r?.event?.track?.generation ?? r?.generation;
      const grund = r?.event?.message || r?.message || '';
      entry.result.textContent = `Deck ${row.deck.toUpperCase()} · ${fassung} · Plan: ${row.conflict || 'frei'} · ${PHASEN[r?.phase] ?? 'geplant'}`
        + `${version !== undefined && version !== null ? ` · Deckfassung ${version}` : ''}${grund ? ` · ${grund}` : ''}`;
      entry.result.dataset.phase = r?.phase ?? 'geplant';
    }
    const phase = {geplant:'geprüft, wartet auf Freigabe', laeuft:'überträgt …', beendet:'beendet', abgebrochen:'abgebrochen', gescheitert:'gescheitert'}[plan.phase] ?? plan.phase;
    status.textContent = `Deckplan ${plan.planId}: ${phase}.`;
    controls();
  }
  async function verfolge(planId) {
    const meine = ++folge;
    for (let i = 0; i < 3000 && meine === folge; i++) {
      const stand = await client.read(planId);
      if (meine !== folge) return;
      show(stand);
      if (stand.phase !== 'laeuft') return;
      await pause(400);
    }
  }
  prepare.addEventListener('click', () => run(prepare, async () => {
    const rows = [], ohneDeck = [];
    for (const e of entries) {
      if (!e.target.value) { ohneDeck.push(e.name); continue; }
      const r = zeile(e);
      if (!r) throw new Error(`${e.name}: ${e.rechnung.textContent}`);
      rows.push(r);
    }
    show(await client.plan(rows));
    for (const e of entries) for (const field of [e.target, ...Object.values(e.fields)]) field.disabled = true;
    if (ohneDeck.length) status.textContent += ` Ohne Zieldeck und darum nicht im Plan: ${ohneDeck.join(', ')}.`;
  }));
  execute.addEventListener('click', () => run(execute, async () => {
    const approvals = entries.filter(e => e.approve.checked && plan.rows.some(r => r.key === e.key))
      .map(e => ({key:e.key, replace:e.replace.checked}));
    await client.execute(plan, approvals);
    plan = {...plan, phase:'laeuft'}; controls();
    verfolge(plan.planId).catch(error => { status.textContent = `Quittungen nicht gelesen: ${error.message}`; });
  }));
  cancel.addEventListener('click', async () => {
    if (!plan || plan.phase !== 'laeuft') return;
    cancel.disabled = true;
    try { await client.cancel(plan.planId); status.textContent = `Deckplan ${plan.planId}: Abbruch angefordert. Was schon auf einem Deck liegt, bleibt dort.`; }
    catch (error) { status.textContent = `Abbruch nicht bestätigt: ${error.message}`; cancel.disabled = false; }
  });
  async function showStart() {
    if (!pendingStart) return;
    for (let i = 0; i < 10 && pendingStart; i++) {
      const receipt = await client.readStart();
      if (receipt.streamGeneration !== pendingStart.streamGeneration) { status.textContent = 'Geräte-Uhr gewechselt. Start nicht bestätigt.'; pendingStart = null; return; }
      const r = receipt.receipt;
      if (r?.request === pendingStart.request) {
        if (r.result === 1) {
          const positions = r.positions.filter((_, index) => (r.mask & (1 << index)) !== 0);
          const drift = Math.max(...positions) - Math.min(...positions);
          status.textContent = `Gemeinsamer Start ${pendingStart.request} bei Geräteframe ${zahl(r.deviceFrame)} · Loop ${zahl(pendingStart.loopVonFrame)}–${zahl(pendingStart.loopBisFrame)} bei ${zahl(pendingStart.abtastrate)} Hz · ${zahl(r.throughFrame - r.deviceFrame)} Geräteframes gespielt · Positionsabweichung ${drift} Frames · fehlende Streamframes ${r.underruns}.`;
        } else {
          status.textContent = `Start abgelehnt (${r.result}). Kein gemeinsamer Start bestätigt.`;
        }
        pendingStart = null; controls();
        return;
      }
      await pause(200);
    }
  }
  next.addEventListener('click', () => {
    // Ein nie freigegebener Plan wird freigegeben; ausgeführte Pläne bleiben
    // mit ihren Quittungen lesbar, bis die Engine Platz braucht.
    if (plan?.phase === 'geplant') client.discard(plan.planId).catch(() => {});
    folge++;
    plan = null; pendingStart = null; entries.length = 0; list.replaceChildren();
    status.textContent = ''; controls();
  });
  start.addEventListener('click', () => run(start, async () => {
    const keys = entries.filter(e => e.approve.checked && plan.rows.some(r => r.key === e.key && r.result?.phase === 'uebertragen')).map(e => e.key);
    const result = await client.start(plan.planId, keys);
    pendingStart = result;
    status.textContent = `Start ${result.request} eingereiht · Geräte-Uhr ${result.streamGeneration}. Anwendung noch nicht bestätigt.`;
    await showStart();
  }));
  controls();

  function neueZeile(art, quelle, name, vorgaben) {
    if (plan || entries.length >= 16) {
      status.textContent = 'Dieser Plan ist fest oder voll (16 Zeilen). Für weitere Quellen „Neuer Plan“ wählen.';
      return false;
    }
    const key = `quelle-${entries.length + 1}`, row = make('fieldset'), legend = make('legend', name);
    row.append(legend);
    row.append(make('p', art === 'projekt'
      ? `Projekt „${quelle.projekt}“ · Revision ${String(quelle.revision).slice(0, 12)} · wird beim Übertragen in Geräterate gerechnet, ${SEQ_TRANSFER_TROCKEN}`
      : `Datei ${quelle.path.split(/[\\/]/).at(-1)}${Number.isFinite(quelle.rate) ? ` · ${zahl(quelle.rate)} Hz` : ''}`));
    const target = make('select'), empty = make('option', 'Deck wählen'); empty.value = ''; target.append(empty);
    for (const d of decks()) { const option = make('option', d.kurz.toUpperCase()); option.value = d.kurz; target.append(option); }
    const label = make('label', 'Zieldeck '); label.append(target); row.append(label);
    const fields = {};
    const felder = [['origin', 'Gemeinsamer Ursprung', 'text', vorgaben.origin],
      ...(art === 'projekt' ? [] : [['bpm', 'Tempo (BPM)', 'number', vorgaben.bpm]]),
      ['vonTakt', 'Von Takt', 'number', vorgaben.vonTakt], ['bisTakt', 'Bis Takt (exklusiv)', 'number', vorgaben.bisTakt]];
    for (const [field, title, typ, value] of felder) {
      const l = make('label', `${title} `), input = make('input'); input.type = typ;
      if (typ === 'number') { input.step = field === 'bpm' ? 'any' : '1'; input.min = field === 'bpm' ? '20' : '1'; }
      input.value = String(value ?? ''); input.setAttribute('aria-label', `${name}: ${title}`);
      l.append(input); row.append(l); fields[field] = input;
    }
    const rechnung = make('p'); rechnung.className = 'seq-deckplan-rechnung';
    row.append(rechnung);
    const approve = make('input'), replace = make('input'); approve.type = 'checkbox'; replace.type = 'checkbox';
    for (const [input, text] of [[approve, 'Übertragung und späteren Gruppenstart freigeben'], [replace, 'Belegtes Deck ersetzen']]) {
      const l = make('label', text); l.prepend(input); row.append(l);
    }
    const result = make('p', 'Noch nicht geprüft.'); result.setAttribute('role', 'status'); row.append(result);
    list.append(row);
    const entry = {key, art, quelle:{...quelle}, name, target, fields, approve, replace, result, rechnung};
    for (const input of Object.values(fields)) input.addEventListener('input', () => vorschau(entry));
    entries.push(entry); vorschau(entry); controls();
    return true;
  }

  return {
    /** Eine gerechnete Datei. `beleg`: id, revision, path, rate, bpm, musikFrames, takte — was fehlt, bleibt leer. */
    addSource(beleg, name = beleg.id) {
      const takte = Number.isFinite(beleg.takte) ? beleg.takte : null;
      return neueZeile('datei', beleg, name, {origin: beleg.origin ?? 'Takt 1', bpm: Number.isFinite(beleg.bpm) && beleg.bpm > 0 ? beleg.bpm : '',
        vonTakt: 1, bisTakt: takte !== null && Number.isInteger(takte) ? takte + 1 : ''});
    },
    /** Ein Stemexport: jede Datei des Manifests eine eigene Zeile. */
    addStems(manifest, beat) {
      const dateien = Array.isArray(manifest?.dateien) ? manifest.dateien : [];
      let gelegt = 0;
      for (const datei of dateien) {
        if (!neueZeile('datei', {id:datei.pfad, revision:`${manifest.projektId ?? 'projekt'}@${manifest.revision ?? '?'}`, path:datei.pfad,
          rate:manifest.abtastrate, bpm:beat.bpm, musikFrames:datei.musikFrames ?? manifest.musikFrames, takte:beat.umfang?.takte},
          `${beat.name} · ${datei.name ?? datei.art}`, {origin:'Takt 1', bpm:Number.isFinite(beat.bpm) ? beat.bpm : '', vonTakt:1,
            bisTakt:Number.isInteger(beat.umfang?.takte) ? beat.umfang.takte + 1 : ''})) break;
        gelegt++;
      }
      status.textContent = `${gelegt} von ${dateien.length} Stemdateien als Zeilen im Deckplan.`;
      return gelegt;
    },
    /** Ein gespeichertes Projekt: Revision und Bereich, gerechnet wird in der Engine. */
    addProjekt(quelle, name = quelle.projekt) {
      return neueZeile('projekt', quelle, name, {origin:'Takt 1', vonTakt:1, bisTakt:Number.isInteger(quelle.takte) ? quelle.takte + 1 : ''});
    },
    setEnabled(enabled) { card.inert = !enabled; },
    /** Ein Satz in der Standzeile der Karte (etwa zum Knopf „Projekt“). */
    melde(text, art = '') { status.textContent = text; status.dataset.art = art; },
  };
}
