// Das Klangwerk: der Rechenkern der Geräte im AudioWorklet, auf dem Ton-Faden des Browsers. Hier rechnet dieselbe
// Rust-Quelle wie im Programm; alles kommt und geht über Nachrichten.

/** So viele Quellen lassen sich zugleich ansehen, wie `PLAETZE` in `messdraht.js` und `FENSTER` im Kern. */
const FENSTER = 6;
/** So viele Blöcke gehen in einem Stück an das Messwerk (rund 8 ms) und liegen zwischen zwei Uhrmeldungen. */
const STUECK = 3, UHR = 8;
/** Ein Stück Mitschnitt: 64 Blöcke stereo, rund 170 ms. */
const SCHNITT = 2 * 128 * 64;
/** Kopf eines Stücks: Platz, Kennung, Rate, dann die vierzehn Werte des Messwerks. */
const KOPF = 17;

class Klangwerk extends AudioWorkletProcessor {
  constructor(o) {
    super();
    this.port.onmessage = (e) => { try { this.nimm(e.data); } catch (fehler) { this.port.postMessage({ t: 'fehler', satz: String(fehler?.message ?? fehler) }); } };
    this.block = 0;
    this.laeuft = false;
    this.bpm = 120;
    this.arbeit = 0; this.arbeitAb = 0;
    this.sicht = Array.from({ length: FENSTER }, () => ({ kode: 0, spur: -1, stueck: null, n: 0 }));
    this.vorrat = [];
    /** Der Mitschnitt der Summe: ein Stück Stereo, solange einer läuft. */
    this.schnitt = null; this.schnittN = 0;
    /** Die Lautstärke der Seite: hinter allem Messen und hinter dem Mitschnitt. */
    this.laut = 0; this.lautZiel = 1;
    try {
      this.w = new WebAssembly.Instance(new WebAssembly.Module(o.processorOptions.kern), {}).exports;
      this.w.hades_neu(sampleRate);
      this.port.postMessage({ t: 'bereit', rate: sampleRate });
    } catch (fehler) {
      this.port.postMessage({ t: 'fehler', schwer: true, satz: String(fehler?.message ?? fehler) });
    }
  }

  /** Legt Bytes auf den gemeinsamen Zettel des Kerns und gibt ihre Zahl. */
  ablage(bytes) {
    const ab = this.w.hades_ablage(bytes.byteLength);
    new Uint8Array(this.w.memory.buffer, ab, bytes.byteLength).set(new Uint8Array(bytes));
    return bytes.byteLength;
  }
  /** Der Satz auf dem Zettel. Im Worklet gibt es keinen TextDecoder, darum gehen die Bytes hinaus. */
  satz(laenge) { return new Uint8Array(this.w.memory.buffer, this.w.hades_ablage(0), laenge).slice(); }
  /** Erst Platz holen, dann hinsehen: Wächst der Speicher des Kerns, ist die alte Sicht darauf verloren. */
  toene(i16) { const ab = this.w.hades_toene(i16.length); new Int16Array(this.w.memory.buffer, ab, i16.length).set(i16); }

  nimm(m) {
    const w = this.w;
    if (!w) return;
    switch (m.t) {
      case 'alle': for (const x of m.liste) this.nimm(x); break;
      case 'art':
        w.hades_art(m.spur, m.art);
        for (let i = 0; i < m.werte.length; i += 1) w.hades_wert(m.spur, i, m.werte[i]);
        break;
      case 'wert': w.hades_wert(m.spur, m.platz, m.wert); break;
      case 'ziehe': w.hades_ziehe(m.spur, m.platz, m.wert); break;
      case 'zug': w.hades_zug(m.spur, m.pegel, m.pan, m.raum, m.echo, m.duck, m.fader ?? 0); break;
      case 'gruppe': w.hades_gruppe(m.spur, m.gruppe); break;
      case 'schluessel': w.hades_schluessel(m.spur); break;
      case 'effekt': w.hades_effekt(this.ablage(m.kennung), m.wert); break;
      case 'muster': {
        const zahl = m.daten.byteLength / 12, ab = w.hades_platz(zahl);
        new Uint8Array(w.memory.buffer, ab, m.daten.byteLength).set(new Uint8Array(m.daten));
        w.hades_muster(zahl, m.ticks);
        break;
      }
      case 'tempo': this.bpm = m.bpm; w.hades_tempo(m.bpm); break;
      case 'laut': this.lautZiel = m.wert; break;
      case 'start': w.hades_starte_bei(m.ab ?? 0); this.laeuft = true; this.uhr(); break;
      // Ein ganzes Stück (`stueckton.js`)
      case 'grund': w.hades_grundstellung(); this.laeuft = false; break;
      case 'schwinge': w.hades_schwinge_ein(); break;
      case 'saat': w.hades_saat(m.spur, m.saat); break;
      case 'eq': w.hades_eq(m.spur, ...m.faktoren); break;
      case 'kette': if (m.werte) this.ablage(Float32Array.from(m.werte).buffer); w.hades_kette(m.spur, m.werte ? 1 : 0); break;
      case 'kettenwert': w.hades_kettenwert(m.spur, m.platz, m.wert); break;
      case 'fahrten': w.hades_fahrten(this.ablage(m.daten) / 4); break;
      case 'zurueck': w.hades_zurueck(m.spur, m.platz ?? 0xffff); break;
      case 'tor': w.hades_tor(m.spur, m.offen ? 1 : 0); break;
      case 'kreis': w.hades_kreis(m.von ?? 0, m.bis ?? 0, m.einmal ? 1 : 0); break;
      case 'halt': w.hades_halte(); this.laeuft = false; this.uhr(); break;
      case 'aus': w.hades_alles_aus(); break;
      case 'an': w.hades_note_an(m.spur, m.note, m.staerke); break;
      case 'ab': if (m.note == null) w.hades_hand_weg(m.spur); else w.hades_note_aus(m.spur, m.note); break;
      case 'schnitt':
        if (m.an) { this.schnitt = new Float32Array(SCHNITT); this.schnittN = 0; break; }
        this.port.postMessage({ t: 'schnitt', ende: true, teil: this.schnitt?.slice(0, this.schnittN) ?? new Float32Array(0) });
        this.schnitt = null;
        break;
      case 'tafeln': w.hades_tafeln(); break;
      case 'traeger': w.hades_traeger(); break;
      case 'schau': {
        const s = this.sicht[m.platz];
        w.hades_schau(m.platz, m.spur);
        s.kode = m.kode; s.spur = m.spur; s.n = 0;
        break;
      }
      case 'bank': {
        this.toene(m.toene);
        const fehler = w.hades_bank(m.bank, this.ablage(m.kopf));
        this.port.postMessage({ t: 'bank', bank: m.bank, fehler: fehler ? this.satz(fehler) : null });
        break;
      }
      case 'aufnahme': {
        this.toene(m.toene);
        this.ablage(m.grenzen.buffer);
        const fehler = w.hades_aufnahme(m.spur, m.kanaele, m.rate, m.grenzen.length, m.stimme ? 1 : 0);
        this.port.postMessage({ t: 'aufnahme', spur: m.spur, fehler: fehler ? this.satz(fehler) : null });
        break;
      }
      case 'grenzen': this.ablage(m.grenzen.buffer); w.hades_grenzen(m.spur, m.grenzen.length); break;
      case 'draht': this.draht = m.draht; this.draht.onmessage = (e) => { if (this.vorrat.length < 16) this.vorrat.push(e.data); }; break;
      default: break;
    }
  }

  uhr() {
    const w = this.w, gipfel = new Float32Array(w.memory.buffer, w.hades_gipfel(), 66).slice();
    this.port.postMessage({ t: 'uhr', s: currentTime, tick: w.hades_lage(), laeuft: this.laeuft, bpm: this.bpm, gipfel, last: this.last ?? 0 }, [gipfel.buffer]);
  }

  /** Der Ton der angesehenen Spuren, mit den Rechenwerten des Geräts am Ende des Stücks. */
  zeige(n) {
    const w = this.w;
    for (let i = 0; i < FENSTER; i += 1) {
      const s = this.sicht[i];
      if (s.spur < 0 || s.spur > 254) continue;
      s.stueck ??= this.vorrat.pop() ?? new ArrayBuffer(KOPF * 8 + STUECK * 256 * 4);
      new Float32Array(s.stueck, KOPF * 8 + s.n * 256 * 4, 256).set(new Float32Array(w.memory.buffer, w.hades_gesehen(i), 256));
      s.n += 1;
      if (s.n < STUECK) continue;
      const k = new Float64Array(s.stueck, 0, KOPF);
      k[0] = i; k[1] = s.kode; k[2] = STUECK * n;
      k[3] = currentTime + n / sampleRate; k[4] = w.hades_lage(); k[5] = this.laeuft ? this.bpm * 16 : 0;
      if (s.spur < 254) k.set(new Float64Array(w.memory.buffer, w.hades_innen(s.spur), 10), 6); else k.fill(NaN, 6);
      this.draht.postMessage(s.stueck, [s.stueck]);
      s.stueck = null; s.n = 0;
    }
  }

  schneide(l, r) {
    for (let i = 0; i < l.length; i += 1) { this.schnitt[this.schnittN] = l[i]; this.schnitt[this.schnittN + 1] = r[i]; this.schnittN += 2; }
    if (this.schnittN < SCHNITT) return;
    this.port.postMessage({ t: 'schnitt', teil: this.schnitt }, [this.schnitt.buffer]);
    this.schnitt = new Float32Array(SCHNITT); this.schnittN = 0;
  }

  process(_, aus) {
    const w = this.w, [l, r] = aus[0];
    if (!w || !l) return true;
    const ab = Date.now();
    const links = w.hades_rechne(l.length);
    l.set(new Float32Array(w.memory.buffer, links, l.length));
    r?.set(new Float32Array(w.memory.buffer, w.hades_rechts(), l.length));
    if (this.draht) this.zeige(l.length);
    if (this.schnitt) this.schneide(l, r ?? l);
    let g = this.laut;
    for (let i = 0; i < l.length; i += 1) { g += (this.lautZiel - g) * 0.0012; l[i] *= g; if (r) r[i] *= g; }
    this.laut = g;
    // Ein Stück, das nur einmal laufen soll, hält am Ende von selbst an.
    if (this.laeuft && !w.hades_laeuft()) { this.laeuft = false; this.uhr(); }
    // Eine Uhr mit Millisekunden misst einen Block nicht, über eine Sekunde aber stimmt die Summe.
    this.arbeit += Date.now() - ab;
    this.block += 1;
    if (this.block % UHR === 0) this.uhr();
    if (currentTime - this.arbeitAb >= 1) { this.last = this.arbeit / 1000 / (currentTime - this.arbeitAb); this.arbeit = 0; this.arbeitAb = currentTime; }
    return true;
  }
}

/** Schreibt mit, was hereinkommt (das Mikrofon), und gibt nichts weiter. */
class Mitschnitt extends AudioWorkletProcessor {
  constructor() { super(); this.stueck = new Float32Array(1024); this.n = 0; }
  process([ein]) {
    if (!ein?.length) return true;
    for (let i = 0; i < ein[0].length; i += 1) {
      this.stueck[this.n] = ein.length > 1 ? (ein[0][i] + ein[1][i]) / 2 : ein[0][i];
      this.n += 1;
      if (this.n === this.stueck.length) { this.port.postMessage(this.stueck, [this.stueck.buffer]); this.stueck = new Float32Array(1024); this.n = 0; }
    }
    return true;
  }
}

registerProcessor('klangwerk', Klangwerk);
registerProcessor('mitschnitt', Mitschnitt);
