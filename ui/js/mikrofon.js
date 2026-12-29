// Ein Mikrofon für eine Aufnahme: welches es ist, fragen, wenn es mehrere gibt, öffnen und danach wieder schließen. Kokytos und der Rekorder
// des Pults benutzen dasselbe: Das zuletzt gewählte gilt für beide, und wer öffnet, wartet, bis das vorige zu ist.
import { Ereignis, getSettings, neueId, setMicDevice } from './protocol.js';
import { zeigeMenue } from './seq-geraete-rack.js';
import { beobachteEreignisse } from './websocket.js';

/** So lange darf eine Antwort dauern (ms): Auf den Treiber eines Mikrofons wartet die Engine bis zu zehn Sekunden, und dann soll ihre Absage gelten. */
const ANTWORT_MS = 12000;

/**
 * Wartet auf die Antwort zu einem Befehl; eine Absage der Engine wird zum Fehler mit ihrem Satz. Mit `art` zählt statt `ok` dieses Ereignis,
 * und es gehört nur dem, der fragte. `behaelt(satz)`: Diese Absage geht sonst niemanden an.
 */
export function antwortAuf(id, { art = null, behaelt = () => false } = {}) {
  return new Promise((ja, nein) => {
    const fertig = (tat, wert) => { clearTimeout(uhr); ab(); tat(wert); }, ungewiss = (satz) => fertig(nein, Object.assign(Error(satz), { ungewiss: true }));
    const uhr = setTimeout(() => ungewiss('Die Engine antwortet nicht.'), ANTWORT_MS);
    const ab = beobachteEreignisse((e) => {
      if (e.type === Ereignis.HALLO) { ungewiss('Die Verbindung war kurz weg. Versuch es noch einmal.'); return undefined; }
      if (e.id !== id) return undefined;
      if (e.type === Ereignis.FEHLER) { fertig(nein, Error(e.message || 'Die Engine hat abgesagt.')); return behaelt(e.message); }
      if (art && e.type !== art) return undefined;
      fertig(ja, e);
      return art !== null;
    });
  });
}

/** Schickt einen Befehl über `sende` und wartet auf seine Antwort. */
export const fragt = (sende) => (befehl, art = null) => (sende(befehl) === false
  ? Promise.reject(Error('Keine Verbindung zur Engine.')) : antwortAuf(befehl.id, { art }));

/** `laeuft`: ob gerade wirklich eines läuft. Reißt es ab, nennen die Einstellungen es weiter (`ws.rs`, `micAktiv`); der Statusbericht weiß es besser.
 * `wechselt`: Das Ausgabegerät wechselt; `danach`: was darauf wartet. */
let laeuft = null, wechselt = false, danach = [];
beobachteEreignisse((e) => {
  if (e.type === Ereignis.HALLO) { laeuft = null; wechselt = false; }
  if (e.type === Ereignis.STATUS && typeof e.mic?.aktiv === 'boolean') laeuft = e.mic.aktiv;
  if (e.type === Ereignis.STATUS && e.audio) wechselt = e.audio.neuaufbau?.laeuft === true;
  if (!wechselt && danach.length) { const tun = danach; danach = []; for (const f of tun) f(); }
  return undefined;
});

const nutzbare = (einstellungen) => (einstellungen?.micGeraete ?? []).filter((g) => g.nutzbar !== false);

/** Welches Mikrofon aufnimmt: `null`, wenn schon eines läuft. `gemerkt`: `{ name, endpunktId, kannte }`. */
export function mikrofonWahl(einstellungen, gemerkt = null) {
  if (einstellungen?.micAktiv) return null;
  const da = nutzbare(einstellungen), gewuenscht = da.find((g) => g.name === einstellungen?.micGewuenscht)
    ?? (da.every((g) => gemerkt?.kannte?.includes(g.name)) ? da.find((g) => g.name === gemerkt.name && (g.endpunktId ?? null) === gemerkt.endpunktId) : undefined);
  if (gewuenscht) return gewuenscht;
  return da.length === 1 ? da[0] : [...da].sort((a, b) => Number(b.standard === true) - Number(a.standard === true));
}

/** Klingt die Musik dumpf, solange dieses Mikrofon offen ist? So bei einem Bluetooth-Kopfhörer, über den gerade alles läuft: Er
 * schaltet dann auf Telefonqualität. Windows nennt beide Seiten nach demselben Gerät, und sein Mikrofon hat höchstens 16 kHz. */
export function machtDumpf(mikrofon, ausgang) {
  const geraet = (name) => /\((.+)\)/.exec(name ?? '')?.[1].replace(/ Stereo$/, ''), a = geraet(ausgang);
  return Boolean(a) && mikrofon.abtastrate <= 16000 && Boolean(geraet(mikrofon.name)?.startsWith(a));
}

/** Das zuletzt gewählte Mikrofon steht im Browser, nicht im Projekt. Der Schlüssel heißt nach Kokytos und gilt für alle, die aufnehmen. */
const MIKROFON_SCHLUESSEL = 'hades-kokytos-mikrofon';
function gemerktesMikrofon() { try { return JSON.parse(globalThis.localStorage?.getItem(MIKROFON_SCHLUESSEL) ?? 'null'); } catch { return null; } }
function merkeMikrofon({ name, endpunktId = null }, da) {
  try { globalThis.localStorage?.setItem(MIKROFON_SCHLUESSEL, JSON.stringify({ name, endpunktId, kannte: da.map((g) => g.name) })); } catch { /* Ohne Speicher fragt das nächste Mal wieder. */ }
}

/** Während einer Aufnahme lehnt die Engine den Wechsel ab, und der nächste Griff wartet, bis es zu ist. Wechselt gerade das Ausgabegerät, geht es erst
 * danach zu: Mit dem neuen brächte die Engine es wieder mit (`geraetewechsel.rs::baue_neu`). Antwort: ob es jetzt zu ist. */
let zu = null;
export function schliesseMikrofon(frage) {
  const tu = () => frage(setMicDevice(neueId(), null)).then(() => true, () => false);
  zu = wechselt ? new Promise((ja) => { danach.push(() => ja(tu())); }) : tu();
  return zu;
}
export const oeffneMikrofon = (frage, { name, endpunktId = null }) => frage(setMicDevice(neueId(), name, endpunktId));

/**
 * Klärt, welches Mikrofon aufnimmt, und ruft damit `nimm(mikrofon, eigen)`: `null`, wenn schon eines läuft, sonst das, das noch aufgehen muss.
 * `eigen`: Es kommt nicht aus den Einstellungen und geht danach wieder zu. Gibt es mehrere und keines steht fest, fragt ein Menü am `knopf`;
 * ohne Knopf ist niemand da, der antwortet, und das Standardgerät gilt.
 */
export async function klaereMikrofon(frage, { knopf, neu = false, anderes = false, nur = null, tot = false, sage, nimm }) {
  await zu;
  const antwort = await frage(getSettings(neueId()), Ereignis.EINSTELLUNGEN), e = laeuft === false || tot ? { ...antwort, micAktiv: null } : antwort, alle = nutzbare(e);
  if (nur) {
    const g = alle.find((x) => x.name === nur);
    if (g) await nimm(g, nur !== e.micGewuenscht); else sage(`${nur} ist weg.`);
    return;
  }
  const wahl = anderes ? mikrofonWahl({ micGeraete: alle.filter((g) => g.name !== antwort.micAktiv) }) : mikrofonWahl(e, neu ? null : gemerktesMikrofon());
  if (Array.isArray(wahl) && wahl.length && !knopf) await nimm(wahl[0], true);
  else if (Array.isArray(wahl) && wahl.length) {
    zeigeMenue(knopf, wahl.map((g) => ({ text: `${g.name}${g.standard ? ' (Standard)' : ''}${machtDumpf(g, e.aktiv) ? ' · Musik klingt solange dumpf' : ''}`,
      tat: () => { merkeMikrofon(g, alle); void nimm(g, true); } })), { name: 'Welches Mikrofon?' });
  } else if (!alle.length && !e.micAktiv) sage('Kein Mikrofon gefunden. Schließ eines an und versuch es noch einmal.');
  else if (Array.isArray(wahl)) sage(`Es gibt nur ein Mikrofon: ${e.micAktiv}`);
  else if (neu) sage(e.micAktiv || e.micGewuenscht ? 'Das Mikrofon steht in den Einstellungen fest.' : `Es gibt nur ein Mikrofon: ${wahl.name}`);
  else {
    if (anderes) merkeMikrofon(wahl, alle);
    await nimm(wahl, wahl?.name !== e.micGewuenscht);
  }
}
