/**
 * Der Hörpegel des Studios: der Regler am Lautsprecher, „Satt“ daneben und das Bild, das beide zeigt.
 *
 * Er gehört dem Hörer, nicht dem Stück: Kein Öffnen stellt ihn, „Ausgeben“ trägt ihn nie. Das Bild sagt genau das.
 */
import { waagerecht, senkrecht, wort } from './seq-mixer-bilder.js';
import { beruehre } from './live-zug.js';
import { FEIN, erstelleRadweg, stelltMitRad } from './rad-regel.js';
import { symbol } from './symbole.js';

/** Dieselben zwei Regale wie in `engine/src/audio/dsp/leisehoeren.rs`: Ecke in Hertz und Dezibel je dB unter 0. */
const REGALE = [[60, 0.187], [200, 0.14]], TIEFE_MAX_DB = 40;
const regal = (hz, ecke, db) => { const g = 10 ** (db / 20), w = hz / ecke; return 10 * Math.log10((g * g + w * w) / (1 + w * w)); };
/** Was „Satt“ bei `hz` zurückgibt, wenn der Regler auf `db` steht. */
export function sattDb(hz, db) {
  const tiefe = Math.min(TIEFE_MAX_DB, Math.max(0, -db));
  return REGALE.reduce((summe, [ecke, je]) => summe + regal(hz, ecke, je * tiefe), 0);
}

/** Der Regler reicht von −60 bis 0 dB in halben Schritten. */
const UNTEN_DB = -60, halb = (db) => Math.max(UNTEN_DB, Math.min(0, Math.round(db * 2) / 2));

/** Das Glas ist fest so groß wie die Klappe breit: Es misst nichts und zeichnet in dem Zug, in dem die Hand sich bewegt. */
const BREIT = 268, HOCH = 88, OBEN = 17, RAND = 15;
const yVon = (db) => OBEN + db / UNTEN_DB * (HOCH - OBEN - RAND);
const ganz = (db) => { const g = Math.round(db); return `${g < 0 ? '−' : ''}${Math.abs(g)}`; };
/** So laut hört man, in Worten: „−28 dB, Satt“. Lautsprecher und Aufnahmeknopf sagen dasselbe. */
export const hoertext = (db, satt) => `${ganz(db)} dB${satt ? ', Satt' : ''}`;

/**
 * @param {{ regler: HTMLElement, knopf: HTMLElement, pegel: HTMLElement, quelle: { stand: () => { db: number, satt: boolean, frei: boolean },
 *   stelle: (db: number) => void, satt: (an: boolean) => void, abonniere: (fn: () => void) => unknown } }} o
 *   `regler`: die Zeile mit dem Schieber; `knopf`: der Lautsprecher; `pegel`: der Summenpegel daneben
 */
export function ruesteHoerpegel({ regler, knopf, pegel, quelle }) {
  const block = document.createElement('div'), bild = document.createElement('canvas'), taste = document.createElement('button'), zahl = document.createElement('span');
  block.className = 'seq-hoerpegel'; bild.className = 'seq-hoerbild'; zahl.className = 'seq-hoerzahl';
  bild.setAttribute('role', 'img');
  taste.type = 'button'; taste.className = 'knopf knopf-still seq-satt';
  taste.append(symbol('box', 14), Object.assign(document.createElement('span'), { textContent: 'Satt' }));
  taste.title = 'Leise gehört bleibt der Bass stark. Nur zum Hören: „Ausgeben“ trägt es nie, ein Mitschnitt schon';
  regler.before(block); block.append(bild, regler, taste); knopf.append(zahl); delete knopf.dataset.nurSymbol;

  const ctx = bild.getContext('2d');
  let farben = null, thema = null;
  function tinte() {
    const jetzt = document.documentElement.dataset.thema ?? '';
    if (farben && thema === jetzt) return farben;
    const stil = getComputedStyle(bild), lies = (name, sonst) => stil.getPropertyValue(name).trim() || sonst;
    thema = jetzt;
    return farben = { glas: lies('--display', '#0c0c0b'), datei: lies('--display-signal', '#d8d2c3'), hoeren: lies('--display-live', '#e6a23c'), zahl: '#8b887f', gitter: 'rgba(222,216,200,.08)' };
  }
  function male(db, satt) {
    const d = Math.min(2, globalThis.devicePixelRatio || 1), t = tinte();
    if (bild.width !== Math.round(BREIT * d)) { bild.width = Math.round(BREIT * d); bild.height = Math.round(HOCH * d); }
    ctx.setTransform(d, 0, 0, d, 0, 0); ctx.globalAlpha = 1; ctx.fillStyle = t.glas; ctx.fillRect(0, 0, BREIT, HOCH);
    ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center';
    for (const [hz, name] of [[100, '100'], [1000, '1k'], [10000, '10k']]) {
      const x = BREIT * Math.log(hz / 20) / Math.log(1000);
      senkrecht(ctx, x, OBEN, HOCH - RAND, t.gitter); ctx.fillStyle = t.zahl; wort(ctx, name, x, HOCH - 4);
    }
    const linie = new Path2D();
    for (let i = 0; i <= 134; i += 1) {
      const hz = 20 * 1000 ** (i / 134);
      linie[i ? 'lineTo' : 'moveTo'](BREIT * i / 134, yVon(Math.max(UNTEN_DB, db + (satt ? sattDb(hz, db) : 0))));
    }
    const flaeche = new Path2D(linie); flaeche.lineTo(BREIT, HOCH - RAND); flaeche.lineTo(0, HOCH - RAND); flaeche.closePath();
    ctx.globalAlpha = 0.16; ctx.fillStyle = t.hoeren; ctx.fill(flaeche); ctx.globalAlpha = 1;
    waagerecht(ctx, OBEN, 0, BREIT, t.datei);
    ctx.strokeStyle = t.hoeren; ctx.lineWidth = 1.6; ctx.stroke(linie);
    ctx.textAlign = 'right'; ctx.fillStyle = t.datei; wort(ctx, 'Datei', BREIT - 6, OBEN - 5);
    // Das Wort steht unter seiner Linie; ganz unten ist dort kein Platz mehr, dann darüber.
    const y = yVon(db); ctx.fillStyle = t.hoeren; wort(ctx, 'Hören', BREIT - 6, y + 13 > HOCH - RAND ? y - 5 : y + 13);
  }

  let gezeigt = '', fremd = '', ort = '';
  function zeige() {
    const { db, satt } = quelle.stand(), an = String(satt), marke = `${fremd}|${ort}|${db}|${an}`;
    // Verborgen zeichnet das Glas nichts; der Klick, der die Klappe öffnet, holt es nach. Gefragt wird die Klappe: Die Tafel um das
    // Studio herum trägt ihr `hidden` auch dann, wenn man es sieht.
    if (!fremd && knopf.getAttribute('aria-expanded') === 'true') male(db, satt);
    if (marke === gezeigt) return;
    gezeigt = marke;
    zahl.textContent = fremd ? ort : ganz(db);
    taste.setAttribute('aria-pressed', an); knopf.dataset.satt = String(satt && !fremd);
    if (fremd) { knopf.setAttribute('aria-label', `${fremd}. Ausgabe und Effektpaar`); knopf.title = fremd; return; }
    const satz = `Lautstärke ${hoertext(db, satt)}`;
    knopf.setAttribute('aria-label', `${satz}, Ausgabe und Effektpaar`); knopf.title = `${satz}. Strg + Rad stellt sie, „Ausgeben“ bleibt laut`;
    bild.setAttribute('aria-label', `Du hörst ${ganz(db)} dB, die Datei aus „Ausgeben“ steht auf 0 dB${satt ? '; im Bass bleibt mehr stehen' : ''}`);
  }
  /** Pegel, Lautsprecher und Glas sind keine Regler der Seite: Sie melden die Hand selbst, sonst stellte ein altes Echo sie zurück. */
  const stelle = (db) => { beruehre(bild); const neu = halb(db); if (neu !== quelle.stand().db) quelle.stelle(neu); };

  taste.addEventListener('click', () => { beruehre(bild); quelle.satt(!quelle.stand().satt); });
  knopf.addEventListener('click', zeige);
  let zug = null;
  const radweg = erstelleRadweg();
  /** Eine Raste ist 1 dB, mit Umschalt ein halbes, die kleinste Stufe des Reglers. Das bloße Rad rollt. */
  const rad = (e) => {
    // Der Schieber in der Klappe hat seine Raste schon genommen (`ruesteRad`), hier zählte sie ein zweites Mal.
    if (e.defaultPrevented || !stelltMitRad(e) || !quelle.stand().frei) return;
    e.preventDefault();
    const rasten = zug ? 0 : radweg(e);
    if (rasten) stelle(quelle.stand().db + rasten * (e.shiftKey ? 0.5 : 1));
  };
  for (const flaeche of [pegel, knopf, block]) flaeche.addEventListener('wheel', rad, { passive: false });
  bild.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !quelle.stand().frei) return;
    e.preventDefault(); bild.setPointerCapture(e.pointerId);
    zug = { y: e.clientY, db: quelle.stand().db };
  });
  bild.addEventListener('pointermove', (e) => {
    if (!zug) return;
    zug.db = Math.max(UNTEN_DB, Math.min(0, zug.db + (e.clientY - zug.y) / (HOCH - OBEN - RAND) * UNTEN_DB * (e.shiftKey ? FEIN : 1)));
    zug.y = e.clientY;
    stelle(zug.db);
  });
  for (const art of ['pointerup', 'pointercancel', 'lostpointercapture']) bild.addEventListener(art, () => { zug = null; });
  quelle.abonniere(zeige);
  zeige();

  return {
    /**
     * `kurz` steht dann an der Stelle der Zahl: Wer im Studio nichts hört, weil der Crossfader drüben steht, sieht, wohin es geht. Leer:
     * Er gilt wieder.
     */
    woanders(satz, kurz = '') {
      if (satz === fremd && kurz === ort) return;
      fremd = satz; ort = kurz; block.hidden = !!satz; zahl.hidden = !!satz && !kurz; zeige();
    },
  };
}
