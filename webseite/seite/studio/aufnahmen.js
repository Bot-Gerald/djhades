// Die Aufnahmen für Kokytos: die Übungsstimme, eine eigene Datei oder was der Besucher einsingt. Alles bleibt im Speicher
// dieser Seite; nichts davon geht irgendwohin.
import { melde } from '../programm/js/websocket.js';
import { KLANG } from './baenke.js';
import { fluechtig } from './fluechtig.js';
import { TEXT } from './texte.js';

export const UEBUNG = Object.freeze({ id: 'uebung', pfad: 'uebungsstimme.wav', name: 'Übungsstimme', rate: 32000, frames: 88416, schnipsel: [0, 10304, 19072, 29376, 41440, 52064, 60448, 71072] });
/** Länger wird eine Aufnahme hier nicht (Sekunden). */
const HOECHSTENS_S = 30;
const antwort = (j) => new Response(JSON.stringify(j), { headers: { 'Content-Type': 'application/json' } });

export function erstelleAufnahmen({ wo, werkDa, beiSatz = () => {} }) {
  /** Pfad → `{ name, rate, toene }`, einkanalig, ±1. */
  const dateien = new Map();
  let uebung = null, nummer = 0, mikro = null, lauf = null, pegel = 0;

  const holeUebung = () => (uebung ??= fetch(new URL(KLANG + UEBUNG.pfad, wo)).then((a) => { if (!a.ok) throw new Error(`HTTP ${a.status}`); return a.arrayBuffer(); }).then((b) => {
    dateien.set(UEBUNG.pfad, { name: UEBUNG.name, rate: UEBUNG.rate, toene: Float32Array.from(new Int16Array(b, 44, UEBUNG.frames), (x) => x / 32768) });
  }).catch((fehler) => { uebung = null; throw fehler; }));
  async function datei(pfad) { if (pfad === UEBUNG.pfad) await holeUebung(); return dateien.get(pfad) ?? null; }

  // ── Was die Fenster fragen ──────────────────────────────────────────────────
  /** Die Hülle einer Datei im Format `HWP1`: je Spalte Tal und Spitze beider Kanäle und zweimal der Effektivwert. */
  function huelle({ rate, toene }, von, bis, spalten) {
    const a = Math.max(0, Math.floor(von * rate)), e = Math.min(toene.length, Math.ceil(bis * rate)), je = Math.max(1, Math.ceil((e - a) / spalten)), n = Math.max(1, Math.ceil((e - a) / je));
    const puffer = new ArrayBuffer(32 + 6 * n), v = new DataView(puffer), h = new Int8Array(puffer, 32);
    [0x48, 0x57, 0x50, 0x31].forEach((x, i) => v.setUint8(i, x));
    v.setUint32(8, rate, true); v.setUint32(12, je, true); v.setUint32(16, n, true); v.setBigUint64(20, BigInt(a), true);
    // Die Bytes sind Dezibel mit Vorzeichen: 127 ist 0 dBFS, 0 sind −48.
    const byte = (x) => { const b = Math.abs(x); return b < 0.004 ? 0 : Math.sign(x) * Math.min(127, Math.round(127 * (1 + 20 * Math.log10(b) / 48))); };
    for (let i = 0; i < n; i += 1) {
      let t = 0, s = 0, q = 0;
      const bisHier = Math.min(e, a + (i + 1) * je);
      for (let k = a + i * je; k < bisHier; k += 1) { const x = toene[k]; if (x < t) t = x; if (x > s) s = x; q += x * x; }
      const r = byte(Math.sqrt(q / Math.max(1, bisHier - a - i * je)));
      h[6 * i] = h[6 * i + 2] = byte(t); h[6 * i + 1] = h[6 * i + 3] = byte(s); h[6 * i + 4] = h[6 * i + 5] = r;
    }
    return puffer;
  }
  /** Wo etwas anschlägt: Sprünge der Lautstärke in Schritten von 5 ms, mindestens 90 ms auseinander. */
  function schlaege({ rate, toene }, von, bis) {
    const schritt = Math.round(rate * 0.005), a = Math.floor(von * rate), n = Math.floor((Math.min(toene.length, bis * rate) - a) / schritt), laut = new Float32Array(Math.max(0, n));
    for (let i = 0; i < n; i += 1) { let q = 0; for (let k = 0; k < schritt; k += 1) { const x = toene[a + i * schritt + k]; q += x * x; } laut[i] = 10 * Math.log10(q / schritt + 1e-9); }
    const ganz = Math.max(...laut), sprung = Float32Array.from(laut, (x, i) => { if (i < 4) return 0; const davor = Math.min(laut[i - 2], laut[i - 3], laut[i - 4]); return x > ganz - 34 ? Math.max(0, x - Math.max(davor, ganz - 46)) : 0; });
    const aus = [];
    for (let i = 4; i < n; i += 1) {
      if (sprung[i] < 5 || sprung[i] < sprung[i - 1] || (i + 1 < n && sprung[i] < sprung[i + 1])) continue;
      const s = (a + (i - 1) * schritt) / rate, letzter = aus.at(-1);
      if (letzter && s - letzter.s < 0.09) { if (sprung[i] > letzter.wert) { letzter.wert = sprung[i]; letzter.s = s; } } else aus.push({ s, wert: sprung[i] });
    }
    const stark = Math.max(1, ...aus.map((x) => x.wert));
    return { einsaetze: aus.map((x) => x.s), staerken: aus.map((x) => Math.max(1, Math.round(255 * x.wert / stark))) };
  }
  /** Die Wege unter `holen`, die von Aufnahmen handeln; sonst `null`. */
  async function antworte(u) {
    const weg = u.pathname.split('/').pop();
    if (!['wellen-ausschnitt', 'schnitt-slices', 'wellenform-datei'].includes(weg)) return null;
    const pfad = u.searchParams.get('pfad'), d = await datei(pfad).catch(() => null), zahl = (n) => Number(u.searchParams.get(n)) || 0;
    if (!d) return new Response('', { status: 404 });
    if (weg === 'wellenform-datei') return antwort({ abtastrate: d.rate, frames: d.toene.length });
    if (weg === 'wellen-ausschnitt') return new Response(huelle(d, zahl('von_s'), zahl('bis_s'), zahl('spalten') || 1024));
    return antwort(pfad === UEBUNG.pfad ? { einsaetze: UEBUNG.schnipsel.slice(1).map((f) => f / UEBUNG.rate), staerken: UEBUNG.schnipsel.slice(1).map(() => 255) } : schlaege(d, zahl('von_s'), zahl('bis_s')));
  }

  // ── Einsingen ───────────────────────────────────────────────────────────────
  const ok = (id, mehr = {}) => queueMicrotask(() => melde({ type: 'ok', id, ...mehr }));
  const nein = (id, message) => queueMicrotask(() => melde({ type: 'error', id, message }));
  /** Welche Frage nach dem Mikrofon noch gilt: Eine Erlaubnis, auf die niemand mehr wartet, darf keines offen lassen. */
  let anfrage = 0;
  async function oeffne(id, geraet, kennung) {
    schliesse();
    if (geraet === null) { ok(id); return; }
    if (!navigator.mediaDevices?.getUserMedia) { nein(id, TEXT.keinMikrofon); return; }
    if (navigator.audioSession) navigator.audioSession.type = 'play-and-record';
    const diese = anfrage;
    try {
      const strom = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, ...(kennung ? { deviceId: { exact: kennung } } : {}) } });
      if (diese !== anfrage) { for (const s of strom.getTracks()) s.stop(); return; }
      mikro = strom;
      if (!kennung) await merke(strom);
      ok(id);
    } catch (fehler) { nein(id, fehler?.name === 'NotAllowedError' ? TEXT.mikrofonNein : TEXT.keinMikrofon); }
  }
  function schliesse() { anfrage += 1; for (const s of mikro?.getTracks() ?? []) s.stop(); mikro = null; if (navigator.audioSession) navigator.audioSession.type = 'playback'; }
  /** Was der Besucher im Fenster seines Browsers gewählt hat, gilt beim nächsten Mal ohne eine zweite Frage. Der Merkzettel ist der des
   *  Geräts (`ui/js/mikrofon.js`): Kommt ein Mikrofon dazu, fragt es wieder. */
  async function merke(strom) {
    const ist = strom.getAudioTracks()[0].getSettings(), da = await mikrofone(), mein = da.find((g) => g.endpunktId && g.endpunktId === ist.deviceId) ?? da.find((g) => g.gruppe && g.gruppe === ist.groupId);
    if (mein) fluechtig.setItem('hades-kokytos-mikrofon', JSON.stringify({ name: mein.name, endpunktId: mein.endpunktId, kannte: da.map((g) => g.name) }));
  }
  /** Die Mikrofone dieses Rechners. Ihre Namen nennt der Browser erst nach der ersten Erlaubnis. */
  async function mikrofone() {
    const eines = [{ name: TEXT.mikrofon, nutzbar: true, standard: true, abtastrate: 48000 }];
    try {
      const alle = (await navigator.mediaDevices.enumerateDevices()).filter((g) => g.kind === 'audioinput'), vorgabe = alle.find((g) => g.deviceId === 'default')?.groupId;
      const echte = alle.filter((g) => g.label && !['default', 'communications'].includes(g.deviceId));
      return echte.length ? echte.map((g, i) => ({ name: g.label, endpunktId: g.deviceId, gruppe: g.groupId, nutzbar: true, standard: vorgabe ? g.groupId === vorgabe : i === 0, abtastrate: 48000 })) : eines;
    } catch { return eines; }
  }
  async function beginne(id) {
    if (!mikro) { nein(id, TEXT.keinMikrofon); return; }
    const werk = await werkDa(), { ctx } = werk;
    // Solange jemand singt, schläft der Ton-Faden nicht ein, auch wenn die Musik steht.
    const lass = werk.halteWach();
    await werk.wecke();
    const quelle = ctx.createMediaStreamSource(mikro), knoten = new AudioWorkletNode(ctx, 'mitschnitt', { numberOfOutputs: 1 }), stuecke = [];
    nummer += 1;
    lauf = { nr: nummer, pfad: `aufnahme-${nummer}.wav`, name: TEXT.aufnahme(nummer), quelle, knoten, stuecke, rate: ctx.sampleRate, frames: 0, lass };
    let hoch = 0, gemeldet = 0;
    pegel = 0;
    knoten.port.onmessage = ({ data }) => {
      if (!lauf) return;
      stuecke.push(data); lauf.frames += data.length;
      if (lauf.frames > HOECHSTENS_S * lauf.rate) { vollesMass(); return; }
      for (const x of data) hoch = Math.max(hoch, Math.abs(x));
      const jetzt = performance.now();
      if (jetzt - gemeldet < 50) return;
      gemeldet = jetzt;
      pegel = hoch; hoch = 0;
      melde({ type: 'status', ...bericht() });
    };
    quelle.connect(knoten); knoten.connect(ctx.destination);   // der Knoten gibt Stille weiter; ohne Ziel rechnet ihn niemand
    ok(id, { aufnahmeId: lauf.nr, pfade: [lauf.pfad] });
  }
  /** Bei dreißig Sekunden ist Schluss. Dem Fenster sieht das aus, als hätte jemand anderes die Aufnahme beendet: Es legt sie auf die Tasten. */
  function vollesMass() {
    const { nr } = lauf;
    schliesseAb();
    melde({ type: 'aufnahmeGeprueft', aufnahmeId: nr });
    melde({ type: 'status', audio: {}, mic: { aktiv: true, pegel: { spitze: 0, gehalten: 0 } } });
    beiSatz(TEXT.laengste(HOECHSTENS_S));
  }
  /** Macht aus dem Mitgeschnittenen eine Datei im Speicher und gibt ihren Pfad. */
  function schliesseAb() {
    const { quelle, knoten, stuecke, pfad, name, rate, frames, lass } = lauf, toene = new Float32Array(frames);
    quelle.disconnect(); knoten.disconnect(); knoten.port.onmessage = null;
    lauf = null; lass();
    let ab = 0;
    for (const s of stuecke) { toene.set(s.subarray(0, frames - ab), ab); ab += s.length; if (ab >= frames) break; }
    dateien.set(pfad, { name, rate, toene });
    return pfad;
  }
  function beende(id) {
    if (!lauf) { nein(id, TEXT.keinMikrofon); return; }
    ok(id, { aufnahmeId: lauf.nr, pfade: [schliesseAb()] });
  }
  /** Befehle, die von Mikrofon und Aufnahme handeln. `true`: erledigt. */
  function befehl(b) {
    if (b.type === 'getSettings') { void mikrofone().then((micGeraete) => melde({ type: 'einstellungen', id: b.id, micGeraete, micAktiv: null, micGewuenscht: null, aktiv: '' })); return true; }
    if (b.type === 'setMicDevice') { void oeffne(b.id, b.geraet ?? null, b.endpunktId ?? null); return true; }
    if (b.type === 'recStart') { void beginne(b.id).catch((f) => nein(b.id, String(f?.message ?? f))); return true; }
    if (b.type === 'recStop') { beende(b.id); return true; }
    return false;
  }
  /** Eine Datei des Besuchers. */
  async function nimmDatei(file) {
    const { ctx } = await werkDa(), p = await ctx.decodeAudioData(await file.arrayBuffer()), n = Math.min(p.length, HOECHSTENS_S * p.sampleRate), toene = new Float32Array(n);
    for (let c = 0; c < p.numberOfChannels; c += 1) { const x = p.getChannelData(c); for (let i = 0; i < n; i += 1) toene[i] += x[i] / p.numberOfChannels; }
    nummer += 1;
    const pfad = `datei-${nummer}`;
    dateien.set(pfad, { name: file.name, rate: p.sampleRate, toene });
    if (n < p.length) beiSatz(TEXT.laengste(HOECHSTENS_S));
    return { pfad, name: file.name };
  }

  // ── In den Kern ─────────────────────────────────────────────────────────────
  /** Was im Kern liegt: Datei samt Fenster, ihre Schnitte, und ob ihre Stimme zerlegt ist. */
  let gelegt = { quelle: '', schnitte: '', stimme: false };
  /** Was der Kern je Sekunde Aufnahme braucht (ms): sie ansehen, und ihre Stimme zerlegen. Ab `HOERBAR` Millisekunden risse der Ton. */
  const ANSEHEN = 6, ZERLEGEN = 45, HOERBAR = 10;
  /** Steht die Musik, wird die Stimme gleich mit zerlegt, bis zu dieser Länge (Sekunden): Dann kommt später keine Pause mehr. */
  const VORAB_S = 10;
  /** Legt die Aufnahme einer Spur in den Kern, wenn sie, ihr Fenster oder ihre Schnitte sich geändert haben. `still`: Es ist nichts zu hören, also
   *  stört keine Arbeit: Der Lauf steht, oder das Werk stellt gerade um. */
  async function gleicheAb(p, spurId, werk, { still = null } = {}) {
    const t = p.tracks.find((x) => x.id === spurId), i = t?.content.instrument, q = p.sources.find((x) => x.id === i?.sampleSourceId);
    if (!q) return;
    const f = i.parameters.sampleAusschnitt, ab = f?.anfang ?? 0, frames = f?.laenge ?? q.format.frames, grenzen = i.parameters.schnipsel ?? [0], lang = frames / q.format.sampleRate;
    const quelle = `${q.id}|${ab}|${frames}`, schnitte = grenzen.join(), spur = p.globalSequencer.trackIds.indexOf(spurId), schonDa = quelle === gelegt.quelle;
    const stimme = (schonDa && gelegt.stimme) || (i.parameters['slice.stretch'] ?? 0) >= 1.5 || ((still ?? !werk.uhr.laeuft) && lang <= VORAB_S && !schonDa);
    if (schonDa && stimme === gelegt.stimme) {
      if (schnitte !== gelegt.schnitte) { gelegt.schnitte = schnitte; werk.grenzen(spur, grenzen); }
      await gelegt.arbeit;   // vielleicht ist sie noch unterwegs
      return;
    }
    const dies = gelegt = { quelle, schnitte, stimme };
    await (dies.arbeit = lege());
    async function lege() { try {
      const d = await datei(q.location);
      if (!d || gelegt !== dies) return;
      const toene = Int16Array.from(d.toene.subarray(ab, ab + frames), (x) => Math.max(-32768, Math.min(32767, Math.round(x * 32767))));
      const tat = () => werk.aufnahme(spur, { toene, kanaele: 1, rate: d.rate, grenzen: Uint32Array.from(grenzen), stimme }), dauert = lang * ((schonDa ? 0 : ANSEHEN) + (stimme ? ZERLEGEN : 0));
      await (dauert > HOERBAR && !still ? werk.mitPause(tat) : tat());
      dies.da = true;
      // Währenddessen hat eine Hand an einer Grenze gezogen.
      if (gelegt === dies && dies.schnitte !== schnitte) werk.grenzen(spur, dies.schnitte.split(',').map(Number));
    } catch (fehler) { gelegt = { quelle: '', schnitte: '', stimme: false }; console.error('Aufnahme', fehler); } }
  }
  const vergiss = () => { gelegt = { quelle: '', schnitte: '', stimme: false }; };
  /** Beim Ziehen einer Grenze sofort zu hören, bevor sie im Dokument steht. */
  function live(spur, grenzen, werk) { gelegt.schnitte = grenzen.join(); werk.grenzen(spur, grenzen); }

  /** Was jeder Bericht über die laufende Aufnahme sagen muss: Fehlt ihre Nummer, gilt sie als beendet; fehlt der Pegel, als still. */
  const bericht = () => (lauf ? { audio: { aufnahmeId: lauf.nr }, mic: { aktiv: true, pegel: { spitze: pegel, gehalten: pegel } } } : { audio: {} });
  return { antworte, befehl, gleicheAb, vergiss, live, nimmDatei, bericht, holeUebung, liegt: () => gelegt.da === true, kennt: (pfad) => { const d = dateien.get(pfad); return d ? { rate: d.rate, frames: d.toene.length } : null; } };
}
