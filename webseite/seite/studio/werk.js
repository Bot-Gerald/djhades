// Das Werk: verbindet die Seite mit dem Rechenkern. Der Ton entsteht im AudioWorklet (`klangwerk.js`), die Messbilder in
// einem Worker (`messwerk.js`); hier liegen die Uhr, die Befehle und der Vergleich zwischen Dokument und Kern.
import { bandStueck } from './band.js';
import { stelleDraht } from './messdraht.js';
import { packe } from './packen.js';
import { fahrten, PEGEL, stelleStueck } from './stueckton.js';

const SPUR_NAMEN = { kick: 0, snare: 1, hihat: 2, bass: 3 };
/** Der Platz einer Stimme in den Befehlen der Gerätefenster: Die ersten vier haben Namen. */
const spurNr = (stimme) => SPUR_NAMEN[stimme] ?? Number(stimme);
const SUMME = 254;

const text = new TextDecoder();

/**
 * Baut Ton und Messung auf. Manche Browser starten den Ton-Faden von `ctx` erst, wenn jemand gedrückt hat; so lange wird hier nichts fertig.
 * @param {{ ctx: AudioContext, katalog: object, wo: URL, beiUhr?: Function, beiFehler?: (satz: string) => void }} o
 */
export async function starteWerk({ ctx, katalog, wo, beiUhr = () => {}, beiFehler = () => {} }) {
  // Auf dem iPhone schweigt eine Seite sonst, solange der Lautlosschalter an ist.
  if (navigator.audioSession) navigator.audioSession.type = 'playback';
  const [kern] = await Promise.all([
    fetch(new URL('kern.wasm', wo)).then((a) => { if (!a.ok) throw new Error(`kern.wasm: ${a.status}`); return a.arrayBuffer(); }),
    ctx.audioWorklet.addModule(new URL('klangwerk.js', wo)),
  ]);
  const knoten = new AudioWorkletNode(ctx, 'klangwerk', { numberOfInputs: 0, numberOfOutputs: 1, outputChannelCount: [2], processorOptions: { kern } });
  const post = (m, mit) => knoten.port.postMessage(m, mit ?? []);
  knoten.connect(ctx.destination);

  const wartend = new Map();                       // „bank/3“, „aufnahme/60“ → Zusage
  const uhr = { s: 0, tick: 0, laeuft: false, bpm: 120, seit: -1, last: 0 };
  let musterTicks = 3840, lautstaerke = 1, pausen = 0;
  const bereit = new Promise((gut, schlecht) => {
    knoten.port.onmessage = ({ data: m }) => {
      if (m.t === 'uhr') {
        Object.assign(uhr, { s: m.s, tick: m.tick, laeuft: m.laeuft, bpm: m.bpm, last: m.last });
        beiUhr(m);
      } else if (m.t === 'bereit') gut();
      else if (m.t === 'bank' || m.t === 'aufnahme') {
        const wer = `${m.t}/${m.bank ?? m.spur}`, w = wartend.get(wer);
        wartend.delete(wer);
        if (m.fehler) w?.schlecht(new Error(text.decode(m.fehler))); else w?.gut();
      } else if (m.t === 'fehler') { if (m.schwer) schlecht(new Error(m.satz)); else beiFehler(m.satz); }
    };
    knoten.onprocessorerror = () => { schlecht(new Error('Das Klangwerk steht.')); beiFehler('Das Klangwerk steht.'); };
  });

  // ── Messung ───────────────────────────────────────────────────────────────
  const arbeiter = new Worker(new URL('messwerk.js', wo)), kanal = new MessageChannel();
  post({ t: 'draht', draht: kanal.port1 }, [kanal.port1]);
  arbeiter.postMessage({ t: 'los', kern, rate: ctx.sampleRate, draht: kanal.port2 }, [kanal.port2]);
  const beiBild = stelleDraht((platz, quelle, bilder) => {
    const spur = !bilder ? 255 : quelle.quelle === 'spur' ? quelle.stimme : SUMME;
    post({ t: 'schau', platz, spur, kode: quelle.kode });
    arbeiter.postMessage({ t: 'schau', platz, kode: quelle.kode, bilder });
  });
  arbeiter.onmessage = ({ data: m }) => { if (m.t === 'bild') beiBild(m.platz, m.kode, m.bild); };

  // ── Uhr ───────────────────────────────────────────────────────────────────
  const latenz = () => (ctx.outputLatency || 0) + (ctx.baseLatency || 0);
  /** Was gerade zu HÖREN ist: die Stelle im Muster in Ticks. */
  function jetzt() {
    if (!uhr.laeuft) return { tick: 0, laeuft: false };
    const o = ctx.getOutputTimestamp?.();
    const gehoert = o && o.performanceTime > 0 ? o.contextTime + (performance.now() - o.performanceTime) / 1000 : ctx.currentTime - latenz();
    let tick = uhr.tick + (Math.min(gehoert, uhr.s + 0.1) - uhr.s) * uhr.bpm * 16;
    if (tick < 0) tick = performance.now() - uhr.seit < 1000 ? 0 : tick + musterTicks;
    return { tick: ((tick % musterTicks) + musterTicks) % musterTicks, laeuft: true };
  }

  /** Will jemand, dass es läuft? Während das Werk umstellt, sagt die Uhr davon nichts. */
  let soll = false;
  function starteLauf() { uhr.seit = performance.now(); uhr.laeuft = true; uhr.tick = 0; uhr.s = ctx.currentTime; post({ t: 'start' }); }

  // ── Dokument → Kern ───────────────────────────────────────────────────────
  // Jede Spur des Dokuments hat im Kern ihren festen Platz: ihre Stelle in `trackIds`. Wer nicht spielt, bekommt nur keine Noten; darum
  // übernimmt ein anderes Gerät mitten im Takt, ohne dass etwas neu gestellt wird.
  const tafeln = new Map(katalog.klangarten.map((k) => [k.name, { platz: new Map(k.parameter.map((p, i) => [p.id, i])), parameter: k.parameter }]));
  /** Was der Kern zuletzt bekam: je Spur `{ klang, werte, zug, wege }`, dazu Noten, die Kick und welche Fahrten er kennt und fährt. */
  let stand = { spuren: [], noten: null, ticks: 0, kick: null, bahnen: new Map() };
  const kennungen = (p) => new Map(p.globalSequencer.trackIds.map((id, i) => [id, i]));
  const wegeVon = (t) => ({ pegel: t.channel.gainDb, pan: t.channel.pan ?? 0, raum: t.channel.effectSend ?? 0, echo: t.echo, duck: t.duck, fader: t.zugDb });
  const zugText = (w) => Object.values(w).join('/');
  /** Der Reglerplatz einer Fahrt im Kern. */
  const fahrtPlatz = (t, ziel) => (ziel === 'linearGain' ? PEGEL : tafeln.get(t.content.instrument.name).platz.get(ziel));
  /** Das Dokument mit den Fahrten, die an sind: So bekommt sie der Kern. */
  const mitFahrten = (p) => { const an = new Set(p.automation.filter((b) => b.enabled).map((b) => b.id)); return { ...p, tracks: p.tracks.map((t) => ({ ...t, fahrten: t.fahrten.filter((f) => an.has(`${t.id}#${f.ziel}`)) })) }; };
  const bahnenVon = (p, nr = kennungen(p)) => new Map(p.automation.filter((b) => b.enabled).map((b) => { const spur = nr.get(b.targetId); return [b.id, { spur, platz: fahrtPlatz(p.tracks[spur], b.parameter), an: true }]; }));
  const musterVon = (p, noten) => ({ t: 'muster', ticks: p.patterns[0].length.tick, daten: packe(noten, kennungen(p)) });

  /**
   * Stellt den Kern ganz auf dieses Dokument. `was`: `{ noten, kick }`, die Noten, die gespielt werden, und die Spur, deren Schlag
   * alles andere wegdrückt.
   */
  function lege(p, { noten, kick }) {
    const st = bandStueck(mitFahrten(p), { kick }), { liste } = stelleStueck(st, katalog);
    post({ t: 'alle', liste: liste.map((m) => (m.t === 'muster' ? musterVon(p, noten) : m)) });
    stand = { noten, ticks: p.patterns[0].length.tick, kick, bahnen: bahnenVon(p),
      spuren: p.tracks.map((t) => { const i = t.content.instrument, w = wegeVon(t); return { werte: new Float32Array(tafeln.get(i.name).parameter.map((q) => i.parameters[q.id] ?? q.vorgabe)), klang: i.name, wege: w, zug: zugText(w) }; }) };
    musterTicks = stand.ticks;
  }
  /** Bringt den Kern auf den Stand des Dokuments; geschickt wird nur, was sich geändert hat. */
  function gleicheAb(p, { noten, kick }) {
    const liste = [];
    p.tracks.forEach((t, spur) => {
      const i = t.content.instrument, tafel = tafeln.get(i.name), s = stand.spuren[spur];
      for (const [kennung, platz] of tafel.platz) {
        const wert = Math.fround(i.parameters[kennung] ?? tafel.parameter[platz].vorgabe);
        if (s.werte[platz] !== wert) { s.werte[platz] = wert; liste.push({ t: 'wert', spur, platz, wert }); }
      }
      setzeZug(liste, spur, wegeVon(t));
    });
    gleicheFahrtenAb(p, liste);
    if (noten !== stand.noten || p.patterns[0].length.tick !== stand.ticks) {
      stand.noten = noten; stand.ticks = musterTicks = p.patterns[0].length.tick;
      liste.push(musterVon(p, noten));
    }
    if (kick !== stand.kick) { stand.kick = kick; liste.push({ t: 'schluessel', spur: kick === null ? 255 : kennungen(p).get(kick) }); }
    if (liste.length) post({ t: 'alle', liste });
  }
  /** Eine Fahrt, die jemand ausschaltet, hat ihren Regler schon an die Hand verloren. Geht sie wieder an, bekommt sie ihn zurück. */
  function gleicheFahrtenAb(p, liste) {
    const fehlt = new Set();
    for (const b of p.automation) {
      const k = stand.bahnen.get(b.id);
      if (k && !b.enabled) k.an = false;
      else if (k && b.enabled && !k.an) { k.an = true; liste.push({ t: 'zurueck', spur: k.spur, platz: k.platz }); }
      else if (!k && b.enabled) fehlt.add(b.targetId);
    }
    if (!fehlt.size) return;
    const nr = kennungen(p), st = bandStueck(mitFahrten(p), { spuren: fehlt });
    liste.push(fahrten(st, katalog, (i) => nr.get(st.spuren[i].id)));
    stand.bahnen = bahnenVon(p);
  }
  function setzeZug(liste, spur, wege) {
    const s = stand.spuren[spur], neu = zugText(wege);
    if (!s || s.zug === neu) return;
    Object.assign(s, { zug: neu, wege });
    liste.push({ t: 'zug', spur, ...wege });
  }

  /** Ein Live-Befehl der Gerätefenster, wie er im Programm zur Engine ginge. */
  function befehl(b) {
    const spuren = [b.stimme, ...(b.stimmen ?? [])].map(spurNr), liste = [];
    // Lässt eine Hand los, ohne ihren Wert zu behalten, bekommt die Fahrt ihren Regler zurück.
    const gibtZurueck = (spur, platz) => b.griff === false && !b.fahrtAus && [...stand.bahnen.values()].some((k) => k.an && k.spur === spur && k.platz === platz);
    switch (b.type) {
      case 'seqGeraetParam':
        for (const spur of spuren) {
          const s = stand.spuren[spur], platz = s && tafeln.get(s.klang).platz.get(b.param);
          if (platz === undefined || !Number.isFinite(b.wert)) continue;
          if (gibtZurueck(spur, platz)) { liste.push({ t: 'zurueck', spur, platz }); continue; }
          s.werte[platz] = b.wert;
          liste.push({ t: 'ziehe', spur, platz, wert: b.wert });
        }
        break;
      case 'seqStimmeGain':
        for (const spur of spuren) {
          if (!stand.spuren[spur]) continue;
          setzeZug(liste, spur, { ...stand.spuren[spur].wege, pegel: b.gainDb });
          if (gibtZurueck(spur, PEGEL)) liste.push({ t: 'zurueck', spur, platz: PEGEL });
        }
        break;
      case 'seqVoiceSend': for (const spur of spuren) if (stand.spuren[spur]) setzeZug(liste, spur, { ...stand.spuren[spur].wege, raum: b.send }); break;
      case 'seqNoteAn': wecke(); liste.push({ t: 'an', spur: spuren[0], note: b.note, staerke: b.velocity ?? 100 }); break;
      case 'seqNoteAus': lasse(spuren[0], b.note ?? null); break;
      default: break;
    }
    if (liste.length) post({ t: 'alle', liste });
    return true;
  }

  // ── Wecken und Schlafen ───────────────────────────────────────────────────
  let schlaf = 0;
  function wecke() {
    clearTimeout(schlaf); schlaf = 0;
    if (ctx.state !== 'running') return ctx.resume();
    return Promise.resolve();
  }
  let wach = 0;
  /** Hält den Ton-Faden wach (jemand singt ein), bis die zurückgegebene Funktion kommt. */
  function halteWach() {
    let gilt = true;
    wach += 1;
    clearTimeout(schlaf);
    return () => { if (!gilt) return; gilt = false; wach -= 1; if (!uhr.laeuft) schlafeBald(); };
  }
  /** Lässt einen Ton los (`note` null: alle der Spur). Weckt dieser Druck den Ton gerade erst, und am Handy geschieht das beim
   *  Loslassen, bleibt er noch kurz liegen; sonst wäre vom ersten Tippen nichts zu hören. */
  function lasse(spur, note) {
    const los = () => { post({ t: 'ab', spur, note }); if (!uhr.laeuft) schlafeBald(); };
    if (ctx.state === 'running') los(); else wecke().then(() => setTimeout(los, 220), los);
  }
  /** Ohne Lauf und ohne Hand darf der Ton-Faden nach dem Ausklang ruhen: Eine offene Seite soll keinen Akku leeren. */
  function schlafeBald(ms = 12_000) {
    clearTimeout(schlaf);
    schlaf = setTimeout(() => { if (!uhr.laeuft && !wach) ctx.suspend(); }, ms);
  }

  /**
   * Für Arbeit, die den Ton-Faden länger aufhält. Steht der Lauf, geht sie ohne Pause; mit `immer` nicht, denn nach dem Anhalten klingt der
   * Raum noch aus.
   */
  async function mitPause(tat, immer = false) {
    if (!immer && !uhr.laeuft) return tat();
    pausen += 1;
    post({ t: 'laut', wert: 0 });
    await new Promise((g) => setTimeout(g, 90));
    try { return await tat(); } finally { pausen -= 1; if (!pausen) post({ t: 'laut', wert: lautstaerke }); }
  }

  await bereit;
  if (ctx.state === 'running') schlafeBald();
  return {
    ctx, uhr, jetzt, latenz, lege, gleicheAb, befehl, wecke, halteWach, schlafeBald, post,
    tafeln: () => post({ t: 'tafeln' }),
    async starte() { soll = true; await wecke(); if (soll) starteLauf(); },
    halte() { soll = uhr.laeuft = false; post({ t: 'halt' }); schlafeBald(); },
    laut(wert) { lautstaerke = wert; if (!pausen) post({ t: 'laut', wert }); },
    mitPause,
    /** Stellt auf ein anderes Dokument um; `tat` ruft `lege`. */
    wechsle: (tat) => mitPause(async () => { await tat(); if (soll) starteLauf(); }, true),
    traeger() { post({ t: 'traeger' }); return new Promise((g) => setTimeout(g, 60)); },
    an(spur, note, staerke = 100) { wecke(); post({ t: 'an', spur, note, staerke }); },
    ab: lasse,
    bank(bank, kopf, toene) {
      return new Promise((gut, schlecht) => { wartend.set(`bank/${bank}`, { gut, schlecht }); post({ t: 'bank', bank, kopf, toene }, [toene.buffer]); });
    },
    /** Dieselbe Aufnahme, anders geschnitten: Das geht auch, während eine Hand daran zieht. */
    grenzen: (spur, grenzen) => post({ t: 'grenzen', spur, grenzen: Uint32Array.from(grenzen) }),
    aufnahme(spur, { toene, kanaele, rate, grenzen, stimme }) {
      return new Promise((gut, schlecht) => { wartend.set(`aufnahme/${spur}`, { gut, schlecht }); post({ t: 'aufnahme', spur, toene, kanaele, rate, grenzen, stimme }, [toene.buffer]); });
    },
  };
}
