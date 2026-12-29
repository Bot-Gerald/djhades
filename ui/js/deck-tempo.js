// Tempoquellen eines Decks. Handarbeit bleibt von Analysewerten unterscheidbar.
import { setDeckTempo } from './protocol.js';
// `symbole.js` fasst auf Modulebene kein DOM an (`document` steht nur als Vorgabewert in Funktionen).
import { symbol } from './symbole.js';
export function deckRaster(track) {
  if (!track) return null;
  const q = track.tempoQuelle;
  if (q && ['manuell', 'tap', 'projekt'].includes(q.art) && Number.isFinite(q.bpm) &&
      q.bpm >= 20 && q.bpm <= 400 && Number.isFinite(q.anchorS) && q.anchorS >= 0) {
    return {
      bpm: q.bpm, anchorS: q.anchorS, intervalS: 60 / q.bpm,
      beatsPerBar: 4, downbeatIndex: 0, quelle: q.art,
    };
  }
  const a = track.analyse;
  return a && Number.isFinite(a.staerke) && a.staerke >= 0.12 &&
    Number.isFinite(a.anchorS) && Number.isFinite(a.intervalS) && a.intervalS > 0
    ? a : null;
}

/** Eine Zahl wie die Oberfläche sie schreibt: Komma statt Punkt, `stellen` Nachkommastellen, kein „,0“ am Ende einer ganzen Zahl. */
function zahlText(x, stellen) {
  const gerundet = Number(x.toFixed(stellen));
  return String(gerundet).replace('.', ',');
}

/**
 * Der Satz zur Pitch-Grenze eines Decks — oder `null`, wenn es nichts zu sagen gibt.
 *
 * Eine reine Funktion des Statusberichts (`status.decks[]`), ohne DOM: Node kann sie durchspielen, und die Seite ruft sie jedes Mal,
 * wenn ein Bericht kommt. Zwei Begriffe, zwei Felder:
 *
 * @param {{pitchGrenze?: {maxProzent?: number, grund?: string, begrenzt?: boolean}, keylockDeckel?: number, trackRate?: number}|undefined} d
 * @returns {{art: 'grenze'|'fehler', satz: string}|null}
 */
export function pitchGrenzSatz(d) {
  const deckel = Number(d?.keylockDeckel);
  if (Number.isFinite(deckel) && deckel > 0) {
    const mal = deckel === 1 ? 'einmal' : `${Math.trunc(deckel)}-mal`;
    return { art: 'fehler', satz: `Key-Lock hat seine Grenze ${mal} erreicht — Frames blieben still (Fehler im Deck)` };
  }
  const g = d?.pitchGrenze;
  if (!g || g.begrenzt !== true || !Number.isFinite(g.maxProzent)) return null;
  const bis = `${g.maxProzent >= 0 ? '+' : '−'}${zahlText(Math.abs(g.maxProzent), 1)} %`;
  // „Warum“ steht in Klammern: die Rate der Quelle — nur, wenn die Engine sie genannt hat, sonst das Wort des Grundes.
  const rate = Number(d?.trackRate);
  const grund = g.grund === 'quellrate' && Number.isFinite(rate) && rate > 0
    ? `Quelle ${zahlText(rate / 1000, 1)} kHz`
    : (typeof g.grund === 'string' && g.grund ? g.grund : 'Quelle');
  return { art: 'grenze', satz: `Tempo bis ${bis} (${grund})` };
}

export function quelltempoAusTap(klingendesBpm, pitchProzent) {
  if (!Number.isFinite(klingendesBpm) || !Number.isFinite(pitchProzent)) return null;
  const faktor = 1 + pitchProzent / 100;
  const bpm = klingendesBpm / faktor;
  return faktor >= 0.5 && faktor <= 1.5 && bpm >= 20 && bpm <= 400 ? bpm : null;
}

export class TapTempo {
  constructor() { this.letzter = null; this.abstaende = []; }
  tap(zeitMs) {
    if (!Number.isFinite(zeitMs)) return null;
    const abstand = this.letzter === null ? null : zeitMs - this.letzter;
    // 20..400 Quell-BPM bei -50..+50 % Pitch ergeben 10..600 gehoerte BPM.
    if (abstand === null || abstand <= 0 || abstand > 6000) {
      this.letzter = zeitMs;
      this.abstaende = [];
      return null;
    }
    // Prellen veraendert weder den letzten musikalischen Tap noch das Fenster.
    if (abstand < 100) return null;
    this.letzter = zeitMs;
    this.abstaende.push(abstand);
    if (this.abstaende.length > 8) this.abstaende.shift();
    if (this.abstaende.length < 2) return null;
    const sortiert = [...this.abstaende].sort((a, b) => a - b);
    const mitte = sortiert[Math.floor(sortiert.length / 2)];
    const passend = this.abstaende.filter((x) => Math.abs(x - mitte) <= mitte * 0.3);
    return 60000 / (passend.reduce((a, b) => a + b, 0) / passend.length);
  }
}

/** Anzeige einer BPM-Zahl wie die Oberfläche sie schreibt: Komma, feste Stellen. */
function bpmText(x, stellen) {
  return x.toFixed(stellen).replace('.', ',');
}

/** Ein Knopf aus dem Baustein `.knopf`: Symbol plus Wort, nie im Browser-Grau. */
function bausteinKnopf(dokument, art, symbolName, wort) {
  const b = dokument.createElement('button');
  b.type = 'button';
  b.className = `knopf ${art}`;
  if (symbolName) b.append(symbol(symbolName, 16, dokument));
  const w = dokument.createElement('span');
  w.textContent = wort;
  b.append(w);
  return b;
}

// Ein Dialog pro Oeffnung; der normale Deckaufbau behaelt seine Geometrie. Aufbau: Kopf mit Titel und Symbolknopf x,
// die Tap-Schlagfläche als größte Fläche, darunter eine Meldezeile fester Höhe (nur Tap-Ergebnis oder Hinweis), zwei
// Felder mit Einheit, im Fuß „Analyse“ links und „Übernehmen“ als einziger Hauptknopf rechts.
export function bindeDeckTempo(wurzel, { deck, track, status, senden, neueId }) {
  const ausloeser = wurzel.querySelector('[data-rolle="bpm"]');
  if (!ausloeser) return;
  ausloeser.tabIndex = 0;
  ausloeser.setAttribute('role', 'button');
  ausloeser.setAttribute('aria-label', `Deck ${deck.toUpperCase()}: Tempo eingeben oder tappen`);
  const oeffne = () => {
    const t = track();
    if (ausloeser.getAttribute('aria-disabled') === 'true') return;
    if (!t || wurzel.ownerDocument.querySelector('dialog.deck-tempo-dialog[open]')) return;
    const dokument = wurzel.ownerDocument;
    const dialog = dokument.createElement('dialog');
    dialog.className = 'deck-tempo-dialog';
    const form = dokument.createElement('form');
    form.method = 'dialog';
    const titel = `Tempo · Deck ${deck.toUpperCase()}`;
    dialog.setAttribute('aria-label', titel);

    // ── Kopf: Titel links, Schließen als Symbolknopf rechts (bei Esc schließt der Dialog selbst).
    const kopf = dokument.createElement('div');
    kopf.className = 'dt-kopf';
    const h = dokument.createElement('h2');
    h.textContent = titel;
    const zu = dokument.createElement('button');
    zu.type = 'button';
    zu.className = 'dt-zu';
    zu.setAttribute('aria-label', 'Schließen');
    zu.title = 'Schließen';
    zu.append(symbol('x', 16, dokument));
    zu.addEventListener('click', () => dialog.close());
    kopf.append(h, zu);

    const quelle = deckRaster(t);
    const info = dokument.createElement('p');
    info.className = 'dt-titel';
    info.textContent = `${t.name} · ${t.tempoQuelle ? (t.tempoQuelle.art === 'projekt' ? 'aus dem Projekt' : t.tempoQuelle.art === 'tap' ? 'getappt' : 'von Hand') : quelle ? 'Analyse' : 'Tempo unbekannt'}`;
    info.title = info.textContent;

    // ── Die Schlagfläche: volle Breite, 64 px, die getappte BPM in fester Breite daneben (verschiebt nichts).
    const tapFlaeche = dokument.createElement('button');
    tapFlaeche.type = 'button';
    tapFlaeche.className = 'dt-tap';
    tapFlaeche.title = 'Tap (Taste T)';
    tapFlaeche.setAttribute('aria-label', 'Tap');
    tapFlaeche.setAttribute('aria-keyshortcuts', 'T');
    // Die Taste steht als Tastenkappe sichtbar neben dem Wort, nicht nur im Tooltip (nichts versteckt).
    const tapWort = dokument.createElement('span');
    tapWort.className = 'dt-tap-wort';
    const taste = dokument.createElement('kbd');
    taste.className = 'dt-taste';
    taste.textContent = 'T';
    tapWort.append('Tap', taste);
    const tapBpmAnzeige = dokument.createElement('output');
    tapBpmAnzeige.className = 'dt-tap-bpm';
    tapBpmAnzeige.dataset.leer = '';
    tapBpmAnzeige.textContent = '–';
    tapFlaeche.append(symbol('tap', 24, dokument), tapWort, tapBpmAnzeige);

    // Eine Zeile fester Höhe, nur für das Tap-Ergebnis oder den Hinweis; sonst leer.
    const meldung = dokument.createElement('p');
    meldung.className = 'dt-meldung';
    meldung.setAttribute('aria-live', 'polite');

    // ── Felder: kurzer Name mit Einheit, Zahl in Thema-Optik; „Eins hier“ steht an seinem Feld.
    const felder = dokument.createElement('div');
    felder.className = 'dt-felder';
    const feld = (id, text, wert, min, max, step) => {
      const label = dokument.createElement('label');
      label.htmlFor = id;
      label.textContent = text;
      const input = dokument.createElement('input');
      input.id = id;
      input.type = 'number'; input.min = String(min); input.max = String(max); input.step = String(step);
      input.value = wert === null ? '' : String(wert);
      input.required = true;
      felder.append(label, input);
      return input;
    };
    const bpm = feld('deck-tempo-bpm', 'BPM', quelle ? Number(quelle.bpm.toFixed(3)) : null, 20, 400, 0.001);
    const luecke = dokument.createElement('span');
    luecke.setAttribute('aria-hidden', 'true');
    felder.append(luecke);
    const periode = quelle ? Math.max(1, quelle.beatsPerBar ?? 4) * quelle.intervalS : 1;
    const rohAnker = quelle ? quelle.anchorS + (quelle.downbeatIndex ?? 0) * quelle.intervalS : 0;
    const anker = t.tempoQuelle ? rohAnker : rohAnker - Math.floor(rohAnker / periode) * periode;
    const anchor = feld('deck-tempo-anker', 'Erster Schlag · s', Number(anker.toFixed(4)), 0, t.dauerS, 0.0001);
    const einsHier = bausteinKnopf(dokument, 'knopf-still', 'marke', 'Eins hier');
    einsHier.title = 'Erster Schlag = aktuelle Position';
    einsHier.addEventListener('click', () => { anchor.value = String(status()?.positionS ?? 0); });
    felder.append(einsHier);

    let art = 'manuell';
    const tapper = new TapTempo();
    const tippe = () => {
      const tapBpm = tapper.tap(performance.now());
      const pitch = status()?.pitchProzent ?? 0;
      const wert = quelltempoAusTap(tapBpm, pitch);
      if (wert !== null) {
        bpm.value = wert.toFixed(3); art = 'tap';
        delete tapBpmAnzeige.dataset.leer;
        tapBpmAnzeige.textContent = bpmText(tapBpm, 2);
        meldung.dataset.art = 'ergebnis';
        meldung.textContent = pitch
          ? `Quelle ${bpmText(wert, 3)} BPM · Pitch ${pitch > 0 ? '+' : '−'}${bpmText(Math.abs(pitch), 2)} %`
          : `Quelle ${bpmText(wert, 3)} BPM`;
      } else {
        const schlaege = tapper.letzter === null ? 0 : Math.min(3, tapper.abstaende.length + 1);
        tapBpmAnzeige.dataset.leer = '';
        tapBpmAnzeige.textContent = schlaege > 0 ? '•'.repeat(schlaege) : '–';
        meldung.dataset.art = 'hinweis';
        meldung.textContent = 'mindestens drei Schläge';
      }
    };
    tapFlaeche.addEventListener('click', tippe);
    bpm.addEventListener('input', () => { art = 'manuell'; });
    const schicke = (wert, quellenart) => {
      if (wert !== null && !form.reportValidity()) return;
      const gesendet = senden(setDeckTempo(neueId(), deck, t.generation, wert, Number(anchor.value), quellenart),
      `Deck ${deck.toUpperCase()}: Tempoquelle angewendet`);
      if (gesendet) dialog.close();
    };

    // ── Fuß: „Analyse“ links (still), „Übernehmen“ allein rechts als einziger Hauptknopf.
    const fuss = dokument.createElement('div');
    fuss.className = 'dt-fuss';
    const analyse = bausteinKnopf(dokument, 'knopf-still', 'neu', 'Analyse');
    analyse.title = 'Tempo und ersten Schlag wieder aus der Analyse';
    analyse.addEventListener('click', () => schicke(null, 'manuell'));
    const uebernehmen = bausteinKnopf(dokument, 'knopf-vorrang', null, 'Übernehmen');
    uebernehmen.type = 'submit';
    fuss.append(analyse, uebernehmen);

    form.append(kopf, info, tapFlaeche, meldung, felder, fuss);

    // Taste T tappt, solange der Dialog offen ist; gehalten zählt sie nicht (`repeat`), und die Fläche zeigt den Druck.
    const istT = (e) => (e.key === 't' || e.key === 'T') && !e.ctrlKey && !e.altKey && !e.metaKey;
    dialog.addEventListener('keydown', (e) => {
      if (!istT(e)) return;
      e.preventDefault(); e.stopPropagation();
      if (e.repeat) return;
      tapFlaeche.classList.add('gedrueckt');
      tippe();
    });
    dialog.addEventListener('keyup', (e) => { if (istT(e)) tapFlaeche.classList.remove('gedrueckt'); });
    dialog.addEventListener('close', () => dialog.remove(), { once: true });
    form.addEventListener('submit', (e) => { e.preventDefault(); schicke(Number(bpm.value), art); });
    dialog.append(form); dokument.body.append(dialog); dialog.showModal(); bpm.focus();
  };
  ausloeser.addEventListener('click', oeffne);
  ausloeser.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); oeffne(); }
  });
}
