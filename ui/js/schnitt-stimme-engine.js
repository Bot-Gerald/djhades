// „Aglaope“: der Weg des Stimmfensters zur Engine. Rechnet ohne DOM.

import { zuegeAb } from './schnitt-stimme-toene.js';

const schlaf = (ms) => new Promise((ok) => setTimeout(ok, ms));
const adresse = (a, token) => `/stimme-formen?pfad=${encodeURIComponent(a.pfad)}&token=${encodeURIComponent(token)}&vonS=${a.vonS}&bisS=${a.bisS}&umfang=${a.umfang}${a.tonartFrei ? '&tonartFrei=true' : ''}`;
const auftraggeben = (a, token) => fetch(adresse(a, token), { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(a.wahl) });

/**
 * Ein Auftrag `{ umfang, pfad, vonS, bisS, wahl, tonartFrei }` und sein Ergebnis. Eine Hörprobe steht meist schon in der
 * Antwort, sonst wird nachgefragt.
 */
export async function stimmAuftrag(a, { token, gilt, fortschritt = () => {} }) {
  const r = await auftraggeben(a, token);
  if (!r.ok) throw Error((await r.text()).slice(0, 200) || `Die Engine antwortet mit ${r.status}`);
  let stand = await r.json();
  const nr = stand.auftrag, t = encodeURIComponent(token);
  for (let ms = 60; !stand.phase || stand.phase === 'rechnet'; ms = Math.min(250, ms + 30)) {
    await schlaf(ms);
    if (!gilt()) { fetch(`/stimme-abbrechen?auftrag=${nr}&token=${t}`, { method: 'POST' }).catch(() => {}); return null; }
    const s = await fetch(`/stimme-formen?auftrag=${nr}&token=${t}`, { cache: 'no-store' });
    if (!s.ok) throw Error('Der Stimmauftrag ist verschwunden');
    stand = await s.json();
    if (stand.phase === 'rechnet') fortschritt(stand.anteil);
  }
  if (stand.phase === 'abgebrochen') return null;
  if (stand.phase === 'gescheitert') throw Error(stand.grund || 'Die Stimme ließ sich nicht formen');
  return { ...stand.ergebnis, dauerMs: stand.dauerMs };
}

/** Lässt die Engine das Stück im Hintergrund untersuchen. Ohne Antwort klingt nur der erste Dreh später. */
export function stimmVorab(a, token) {
  auftraggeben({ ...a, umfang: 'vorab', wahl: {} }, token).catch(() => {});
}

// ── Der Takt beim Drehen ────────────────────────────────────────────────────────────────────────────

/** Im Zug beginnt frühestens nach so vielen Millisekunden die nächste Hörprobe. */
export const ZUG_MS = 60;
/** Griffe, die dichter folgen (gehaltene Taste), lösen einander nicht ab: Sonst käme nie eine zum Klingen. */
const FOLGE_MS = 250;

/**
 * Höchstens eine Hörprobe unterwegs, der letzte Wert gewinnt. `kennung()` sagt, was gerade eingestellt ist; `rechne(gilt)`
 * rechnet genau das und löst sich mit wahr auf, wenn die Probe steht. `gilt()` wird falsch, sobald eine neuere sie ablöst.
 */
export function probenTakt({ rechne, kennung, uhr = () => performance.now(), spaeter = (tat, ms) => setTimeout(tat, ms), weg = (id) => clearTimeout(id) }) {
  let lauf = 0, laeuft = null, fertig = null, noch = false, wecker = null, begonnen = -Infinity, gegriffen = -Infinity;
  const weckerAus = () => { weg(wecker); wecker = null; };
  async function starte() {
    const ich = ++lauf, was = laeuft = kennung();
    weckerAus(); noch = false; begonnen = uhr();
    const gut = await rechne(() => ich === lauf);
    if (ich !== lauf) return;
    laeuft = null; fertig = gut ? was : null;
    if (noch) zug();
  }
  /** Die Hand ist noch am Regler: Was singt, singt zu Ende, dann kommt der neueste Wert. */
  function zug() {
    if (laeuft !== null) noch = true;
    else if (wecker === null && kennung() !== fertig) wecker = spaeter(starte, Math.max(0, begonnen + ZUG_MS - uhr()));
  }
  /** Losgelassen oder geklickt: sofort, und was noch an einem alten Wert singt, ist überholt. */
  function jetzt() {
    const folge = uhr() - gegriffen < FOLGE_MS;
    gegriffen = uhr();
    if (kennung() === (laeuft ?? fertig)) { noch = false; weckerAus(); } else if (laeuft !== null && folge) noch = true; else starte();
  }
  return {
    zug, jetzt,
    verwirf() { ++lauf; laeuft = fertig = null; noch = false; weckerAus(); },
    get unterwegs() { return laeuft !== null || wecker !== null; },
  };
}

// ── Die Einstellung neben der Datei ─────────────────────────────────────────────────────────────────

/** So heißen die Dateien, die dieses Werkzeug auf einen Clip legt. */
export const istGeformteDatei = (pfad) => /-stimme-[0-9a-f]{16}\.wav$/i.test(String(pfad ?? ''));

/** Der Stand `{ wahl, original, vonS, dateiS }` neben `pfad` oder null. */
export async function holeStimmstand(pfad, token) {
  try {
    const r = await fetch(`/stimme-stand?pfad=${encodeURIComponent(pfad)}&token=${encodeURIComponent(token)}`, { cache: 'no-store' });
    const z = r.ok ? (await r.json()).stand : null;
    if (!z?.original || !z.wahl) return null;
    // Tempo und Taktlage gehören dem Clip; eine Tonart, die niemand gewählt hat, sucht das Fenster neu.
    const { bpm, takt, ...wahl } = z.wahl, vonS = Number(z.vonS) || 0;
    if (z.tonartFrei) wahl.grundton = wahl.skala = null;
    // Auf dem Zettel zählen gezogene Töne ab dem geformten Bereich, im Fenster ab dem Anfang der Aufnahme.
    if (wahl.zuege) wahl.zuege = zuegeAb(wahl.zuege, -vonS);
    return { wahl, original: z.original, vonS, dateiS: Number(z.dateiS ?? z.bisS) || null };
  } catch { return null; }
}

/**
 * Der Quellstand des Originals zu einem Clip, auf dem die geformte Datei liegt: Ihre Sekunde 0 ist dort `vonS`.
 */
export function originalStand(quellstand, stand) {
  const v = stand.vonS, dort = (punkte) => (punkte ?? []).map((p) => ({ ...p, quelleS: p.quelleS + v }));
  const s = { ...quellstand, analyseHerkunft: null, pfad: stand.original, quelleStartS: (Number(quellstand?.quelleStartS) || 0) + v };
  if (stand.dateiS) s.dauerS = stand.dateiS;
  if (s.ankerS !== undefined) s.ankerS = (Number(s.ankerS) || 0) + v;
  if (s.warpMarker) s.warpMarker = dort(s.warpMarker);
  if (s.warpKontext) s.warpKontext = { ...s.warpKontext, punkte: dort(s.warpKontext.punkte) };
  return s;
}
