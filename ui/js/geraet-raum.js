// „Raum“ am Gerät: der Send der Spur in das gemeinsame Effektpaar. Er ist kein Regler der Klangtafel; live geht er als
// `seqVoiceSend`, gesichert wird er über das Klangsichern des Studios (`ctx.klangGeaendert`).
import { ruesteDrehregler } from './drehregler.js';
import { adresseVonSpur, spurVon } from './geraet-regler.js';
import { istGehalten, liveZug } from './live-zug.js';
import { stimmwahl } from './protocol.js';
import { beobachteEreignisse } from './websocket.js';

let wort = 'Raum';
const benannt = new Set();
/** Hält einen Namen aktuell: `zeige('Raum' | 'Echo')` sofort und bei jedem Wechsel. Zurück kommt das Abmelden. */
export function sendWort(zeige) { zeige(wort); benannt.add(zeige); return () => benannt.delete(zeige); }
/** Was die Engine zuletzt als Effektpaar des globalen Sequenzers nannte; nur dort gibt es Geräte. */
export function sendWortAusBericht(e) {
  const typ = e?.type === 'status' ? e.sequenzer?.kanalzug?.seqFxTyp : null, neu = typ === 'echo' ? 'Echo' : typ === 'hall' ? 'Raum' : wort;
  if (neu !== wort) { wort = neu; for (const zeige of [...benannt]) zeige(wort); }
  return false;
}
beobachteEreignisse(sendWortAusBericht);

export const RAUM_PARAM = Object.freeze({ id: 'raum', get name() { return wort; }, einheit: '', min: 0, max: 1, vorgabe: 0.4, kurve: 'linear',
  mitte: null, stufen: null, fein: 0.01, wirkt: 'sofort', sichtbar: 'instrument' });

/**
 * @param {HTMLElement} eltern
 * @param {{ ctx: object, rolle: object, spurId: () => string|null, geraetJetzt: () => object, melde: (satz: string) => void,
 *   beiAnzeige?: () => void }} o  `beiAnzeige` nach jedem neuen Wert: Das Bild des Ausgangs zeigt ihn.
 */
export function baueRaumKnopf(eltern, { ctx, rolle, spurId, geraetJetzt, melde, beiAnzeige }) {
  const { artInfo, schreibweg, sende = () => {} } = ctx;
  const projekt = () => schreibweg?.projekt?.() ?? null;
  const gespeichert = () => { const w = spurVon(projekt(), spurId())?.channel?.effectSend; return Number.isFinite(w) ? w : 0; };
  // Der Wert der Hand gilt, bis das Projekt einen neuen trägt: Das Klangsichern folgt eine halbe Sekunde später.
  let hand = null;
  const wert = () => {
    if (hand && hand.projekt === gespeichert()) return hand.wert;
    hand = null;
    return gespeichert();
  };
  const merke = (w) => { hand = { wert: w, projekt: gespeichert() }; };
  const zug = liveZug({ sende, beiFehler: (satz) => melde(satz), ende: () => ctx.klangGeaendert?.(),
    live(w) {
      const a = adresseVonSpur(projekt(), spurId());
      return a ? { type: 'seqVoiceSend', stimme: stimmwahl(a.stimme), send: Math.min(1, Math.max(0, w)), seqDeck: a.seqDeck ?? null } : null;
    } });
  const spalte = document.createElement('div');
  spalte.className = 'gf-knopf';
  spalte.dataset.knopf = `${rolle.rolle}/raum`;
  const dreh = document.createElement('div');
  dreh.className = 'dreh';
  const regler = document.createElement('input');
  regler.type = 'range';
  const zeiger = document.createElement('span');
  zeiger.className = 'zeiger';
  dreh.append(regler, zeiger);
  const name = document.createElement('span');
  name.className = 'gf-knopf-name';
  name.setAttribute('aria-hidden', 'true');
  const abWort = sendWort((w) => { name.textContent = w; regler.setAttribute('aria-label', w); });
  spalte.append(dreh, name);
  eltern.append(spalte);
  const vorgabe = () => {
    const pr = geraetJetzt()?.preset;
    const w = pr?.quelle === 'werk' ? artInfo.presets?.find((x) => x.kennung === pr.kennung)?.raum : null;
    return Number.isFinite(w) ? w : RAUM_PARAM.vorgabe;
  };
  let v = vorgabe();
  const griff = ruesteDrehregler(regler, { parameter: RAUM_PARAM, wert: wert(), vorgabe: v, farbe: artInfo.farbe,
    beiZug(w) { merke(w); zug.wert(w); ruhe(); }, beiEnde(w) { merke(w); zug.ende(w); ruhe(); }, beiAbbruch: (w) => { zug.abbrechen(w); ruhe(); }, beiHinweis: melde });
  /** Ohne Raum tritt der Knopf zurück (`istNeutral`), wie jeder andere auf der Wand. */
  function ruhe() { spalte.toggleAttribute('data-neutral', wert() < 0.005); beiAnzeige?.(); }
  ruhe();
  return {
    element: spalte,
    wert,
    aktualisiere() {
      if (zug.laeuft || istGehalten(regler)) return;
      griff.setze(wert(), { vonAussen: true });
      ruhe();
      if (vorgabe() !== v) { v = vorgabe(); griff.setzeVorgabe?.(v); }
    },
    /** Ein anderes Gerät derselben Art: Der Handwert gehörte dem vorigen. */
    neuesGeraet() { hand = null; this.aktualisiere(); },
    zerstoere() { abWort(); zug.zerstoere(); griff.zerstoere?.(); spalte.remove(); },
  };
}
