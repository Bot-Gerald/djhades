// Das Pult misst sich nur, wenn man es sieht: nicht, solange sich die Seite aufbaut, und nicht unter dem offenen Studio oder
// dem Schnitt. Was in dieser Zeit gerufen wird, läuft danach genau einmal nach, noch vor dem nächsten Bild: Ein
// MutationObserver meldet vor dem Malen.

/** Länger wartet niemand auf das Ende des Aufbaus: Bricht er ab, misst sich das Pult trotzdem. */
const AUFBAU_HOECHSTENS_MS = 6000;
/** So lange wartet jede vorbereitende Messung auf eine freie Lücke. */
const FRIST_MS = 400;

const vorgemerkt = new Set();
let aufbauVorbei = false, vorbereitet = false, imLeerlauf = false;

const imAufbau = () => !aufbauVorbei && document.body.dataset.bereit !== 'ja';
const DARUEBER = ['data-studio-offen', 'data-schnitt-vorn'];
const verdeckt = () => !imLeerlauf && (imAufbau() || DARUEBER.some((merkmal) => document.documentElement.hasAttribute(merkmal)));

/** Eine Messung, die scheitert, nimmt die anderen nicht mit. */
function miss(messung) {
  vorgemerkt.delete(messung);
  try { messung(); } catch (e) { reportError(e); }
}

function nachholen() {
  if (!vorgemerkt.size || imAufbau()) return;
  if (!verdeckt()) { for (const messung of [...vorgemerkt]) miss(messung); return; }
  if (vorbereitet) return;
  vorbereitet = true;
  vorbereiten([...vorgemerkt]);
}

function vorbereiten(messungen) {
  const messung = messungen.shift();
  if (messung) requestIdleCallback(() => {
    if (vorgemerkt.has(messung)) { imLeerlauf = true; miss(messung); imLeerlauf = false; }
    vorbereiten(messungen);
  }, { timeout: FRIST_MS });
}

const wacht = new MutationObserver(nachholen);
wacht.observe(document.documentElement, { attributes: true, attributeFilter: DARUEBER });
wacht.observe(document.body, { attributes: true, attributeFilter: ['data-bereit'] });
setTimeout(() => { aufbauVorbei = true; nachholen(); }, AUFBAU_HOECHSTENS_MS);

/** Die erste Zeile einer Messung am Pult: `if (pultVerdeckt(messe)) return;`. Wahr heißt, sie ist vorgemerkt. */
export function pultVerdeckt(messung) {
  if (!verdeckt()) return false;
  vorgemerkt.add(messung);
  return true;
}
