// Ein kurzer, leiser Ton auf der Höhe unter der Hand: sofort, während die Engine die Stimme dorthin noch singt.
//
// Er kommt aus dem Browser und geht auf den Standardausgang des Rechners; die Engine und ihr Ausgang wissen nichts davon.

const LAUT = 0.09, AN_S = 0.004, AUS_S = 0.05, RUHE_MS = 3000;
let ausgabe = null, voriger = null, uhr = 0;

const schliesse = () => { ausgabe?.close().catch(() => {}); ausgabe = voriger = null; };

/** Öffnet die Ausgabe schon beim Anfassen: Das dauert beim ersten Mal ein paar Millisekunden. */
export function leittonBereit() {
  const Art = globalThis.AudioContext;
  if (!Art) return false;
  try { ausgabe ??= new Art({ latencyHint: 'interactive' }); } catch { return false; }
  clearTimeout(uhr);
  uhr = setTimeout(schliesse, RUHE_MS);
  return true;
}

/** Klingt auf `ton` (MIDI, auch dazwischen) an und gleich wieder aus; der vorige weicht. */
export function leitton(ton) {
  if (!leittonBereit()) return;
  const jetzt = ausgabe.currentTime, quelle = ausgabe.createOscillator(), pegel = ausgabe.createGain();
  voriger?.gain.setTargetAtTime(0, jetzt, 0.006);
  quelle.type = 'triangle';
  quelle.frequency.value = 440 * 2 ** ((ton - 69) / 12);
  pegel.gain.setValueAtTime(0, jetzt);
  pegel.gain.linearRampToValueAtTime(LAUT, jetzt + AN_S);
  pegel.gain.setTargetAtTime(0, jetzt + AN_S, AUS_S);
  quelle.connect(pegel).connect(ausgabe.destination);
  quelle.start(jetzt);
  quelle.stop(jetzt + AN_S + 7 * AUS_S);
  voriger = pegel;
}
