import { setMonoVorschau } from './protocol.js';
import { signalPeak } from './signalweg-modell.js';
const pegel = v => typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : null;
/** Die Arten, die die Engine nennt. */
const KANALBILDER = new Set(['stille', 'dualMono', 'nurLinks', 'nurRechts', 'fastMono', 'gegenphasig', 'stereo']);
export function stereoBild(audio) {
  const s = audio?.stereo;
  const gueltig = !!s && Number.isSafeInteger(s.frames) && s.frames > 0;
  const wert = key => gueltig ? pegel(s[key]) : null;
  const korrelation = gueltig && typeof s.korrelation === 'number' && Number.isFinite(s.korrelation) && s.korrelation >= -1 && s.korrelation <= 1 ? s.korrelation : null;
  const seiteDb = gueltig && typeof s.seiteDb === 'number' && Number.isFinite(s.seiteDb) ? s.seiteDb : null;
  const kanalbild = gueltig && KANALBILDER.has(s.kanalbild) ? s.kanalbild : null;
  return { links: wert('spitzeLinks'), rechts: wert('spitzeRechts'), rmsLinks: wert('rmsLinks'), rmsRechts: wert('rmsRechts'), korrelation,
    seiteDb, kanalbild, mono: typeof audio?.monoVorschau === 'boolean' ? audio.monoVorschau : null, frames: gueltig ? s.frames : null };
}
/**
 * Wie viele Statusberichte hintereinander dieselbe Art nennen müssen, bevor
 * sie angezeigt wird (zehn je Sekunde: eine halbe Sekunde). Die Engine misst
 * je Callbackblock; ohne diese Ruhe spränge das Wort bei Musik mit wenig
 * Seitenanteil zwischen „Stereo“ und „praktisch mono“ hin und her.
 */
export const KANALBILD_RUHE = 5;
/** Ein Schritt der Anzeige: gleiche Art zählt hoch, andere fängt neu an. */
export function kanalbildFolge(vorher, art) {
  const zaehler = art !== null && art === vorher.art ? vorher.zaehler + 1 : (art === null ? 0 : 1);
  return { art, zaehler, stabil: art !== null && zaehler >= KANALBILD_RUHE ? art : vorher.stabil };
}
export const KANALBILD_LEER = Object.freeze({ art: null, zaehler: 0, stabil: null });
/** Die Seite zur Mitte als deutsche Zahl mit echtem Minuszeichen. */
export function seiteText(seiteDb) {
  if (typeof seiteDb !== 'number' || !Number.isFinite(seiteDb)) return '—';
  const betrag = Math.abs(seiteDb).toFixed(1).replace('.', ',');
  return `${seiteDb < 0 && betrag !== '0,0' ? '−' : ''}${betrag} dB`;
}
/** Ein Satz für die gehaltene Art; die Zahl ist die Seite relativ zur Mitte. */
export function kanalbildText(art, seiteDb) {
  const zahl = typeof seiteDb === 'number' && Number.isFinite(seiteDb);
  const seite = zahl ? `Seite ${Math.abs(seiteDb).toFixed(0)} dB ${seiteDb <= 0 ? 'unter' : 'über'} der Mitte` : '';
  switch (art) {
    case 'dualMono': return 'Dual-Mono: beide Kanäle gleich – keine seitliche Breite';
    case 'fastMono': return zahl ? `Praktisch mono: ${seite}` : 'Praktisch mono: Seite unter der Hörgrenze';
    case 'nurLinks': return 'Einseitig: nur links trägt Signal';
    case 'nurRechts': return 'Einseitig: nur rechts trägt Signal';
    case 'gegenphasig': return 'Gegenphasig: die Monosumme löscht aus';
    case 'stereo': return zahl ? `Stereo: ${seite}` : 'Stereo';
    case 'stille': return 'Stille: nichts zu beurteilen';
    default: return 'Kanalbild: noch keine ruhige Messung';
  }
}
export function monoPruefung({ sende, neueId, beiStand = () => {}, warte = setTimeout, loesche = clearTimeout, timeoutMs = 10000 }) {
  let bild = stereoBild(null), offen = null, meldung = '', fehler = false;
  let generation = 0, herzschlag = 0, standFehlt = false, folge = KANALBILD_LEER;
  const positiveNummer = v => Number.isSafeInteger(v) && v > 0;
  const melden = () => beiStand({ ...bild, kanalbildStabil: folge.stabil, offen: offen ? { id: offen.id, an: offen.an } : null, meldung, fehler });
  function fertig() { if (offen) loesche(offen.timer); offen = null; }
  function quittiere() {
    // Ein neuer Boolstand nach eigener Annahme belegt den beobachteten Callbackzustand.
    // Eine individuelle Mono-Queue-Ticketmarke liefert der Draht ausdrücklich nicht.
    if (offen?.ok && generation === offen.generation && herzschlag > offen.herzschlagNachOk && bild.mono === offen.an) {
      meldung = bild.mono ? 'Mono-Vorschau am Hauptausgang aktiv.' : 'Stereo-Vorschau am Hauptausgang aktiv.';
      fehler = false; fertig();
    }
  }
  return {
    umschalten() {
      if (offen || bild.mono === null || !positiveNummer(generation) || !positiveNummer(herzschlag)) return false;
      const id = neueId(), an = !bild.mono;
      offen = { id, an, generation, ok: false, herzschlagNachOk: null, timer: null };
      meldung = an ? 'Mono angefordert · wartet auf Rückmeldung …' : 'Stereo angefordert · wartet auf Rückmeldung …'; fehler = false;
      offen.timer = warte(() => { if (offen?.id !== id) return; offen = null; meldung = 'Keine vollständige Rückmeldung. Der tatsächliche Vorschauzustand ist nicht bestätigt.'; fehler = true; melden(); }, timeoutMs);
      melden();
      if (sende(setMonoVorschau(id, an)) === false) { fertig(); meldung = 'Nicht gesendet · keine Verbindung.'; fehler = true; melden(); return false; }
      return true;
    },
    empfange(e) {
      if (e.type === 'status') {
        const neuGeneration = e.audio?.streamGeneration, neuHerzschlag = e.audio?.herzschlag;
        if (!positiveNummer(neuGeneration) || !positiveNummer(neuHerzschlag)) {
          standFehlt = true; bild = { ...stereoBild(e.audio), mono: null }; folge = KANALBILD_LEER;
          if (!offen) { meldung = 'Audiostream oder Callbackstand unbekannt.'; fehler = true; }
          melden(); return;
        }
        if (neuGeneration < generation || (neuGeneration === generation && neuHerzschlag <= herzschlag)) return;
        if (standFehlt && !offen) { meldung = ''; fehler = false; }
        standFehlt = false;
        if (offen && neuGeneration !== offen.generation) {
          fertig(); meldung = 'Audiostream gewechselt · der vorherige Vorschauauftrag ist nicht bestätigt.'; fehler = true;
        }
        // Ein neuer Stream beginnt seine Ruhe von vorn: Das Kanalbild des alten gilt nicht weiter.
        if (neuGeneration !== generation) folge = KANALBILD_LEER;
        generation = neuGeneration; herzschlag = neuHerzschlag;
        bild = stereoBild(e.audio); folge = kanalbildFolge(folge, bild.kanalbild); quittiere(); melden();
      } else if (offen && Number.isSafeInteger(e.id) && e.id === offen.id) {
        if (e.type === 'ok' && !offen.ok) {
          offen.ok = true; offen.herzschlagNachOk = herzschlag; melden();
        } else if (e.type === 'error') { fertig(); meldung = e.message || 'Mono-Vorschau abgelehnt.'; fehler = true; melden(); }
      }
    },
    getrennt() { fertig(); generation = 0; herzschlag = 0; standFehlt = true; bild = stereoBild(null); folge = KANALBILD_LEER; meldung = 'Verbindung getrennt · Vorschau und Messwerte unbekannt.'; fehler = true; melden(); },
    bild: () => ({ ...bild, kanalbildStabil: folge.stabil, offen: offen ? { id: offen.id, an: offen.an } : null, meldung, fehler }),
  };
}
export function ruesteStereoPruefung(wurzel, haken) {
  if (!wurzel) return null;
  const knopf = wurzel.querySelector('[data-mono]'), stand = wurzel.querySelector('[data-stereo-stand]');
  const setze = (e,text) => { if (e && e.textContent !== text) e.textContent = text; };
  // Zugeklappt schreibt die Prüfung nichts: Sonst ersetzten ihre Pegelzahlen bei jedem Statusbericht ihre Textknoten
  // (rund 58 je Sekunde), auch unter dem Studio. Aufgeklappt zeigt sie sofort den letzten Stand.
  let letzter = null;
  wurzel.addEventListener?.('toggle', () => { if (wurzel.open !== false && letzter) zeige(letzter); });
  const regler = monoPruefung({ ...haken, beiStand(b) {
    letzter = b;
    if (wurzel.open === false) return;
    zeige(b);
  } });
  function zeige(b) {
    knopf.disabled = b.mono === null || !!b.offen;
    knopf.setAttribute('aria-pressed', String(b.mono === true));
    setze(knopf, b.mono === null ? 'Mono prüfen · Stand unbekannt' : b.mono ? 'Mono-Vorschau aus' : 'Mono prüfen');
    for (const k of ['links','rechts','rmsLinks','rmsRechts']) setze(wurzel.querySelector('[data-stereo="'+k+'"]'), signalPeak(b[k]));
    for (const k of ['links','rechts']) {
      const m = wurzel.querySelector('meter[data-kanal="'+k+'"]');m.hidden=b[k]===null;
      if (b[k]!==null) m.value=b[k]===0?-60:Math.max(-60,Math.min(0,20*Math.log10(b[k])));
    }
    const km=wurzel.querySelector('[data-korrelation]');km.hidden=b.korrelation===null;if(b.korrelation!==null)km.value=b.korrelation;
    setze(wurzel.querySelector('[data-stereo="korrelation"]'), b.korrelation===null?'—':b.korrelation.toFixed(2).replace('.',','));
    // Seite zur Mitte je Block, das Wort erst nach einer halben Sekunde Ruhe.
    setze(wurzel.querySelector('[data-stereo="seite"]'), b.kanalbild==='dualMono'?'keine':seiteText(b.seiteDb));
    const kb=wurzel.querySelector('[data-stereo="kanalbild"]');
    if (kb) { setze(kb, b.frames===null?'Kanalbild unbekannt':kanalbildText(b.kanalbildStabil, b.seiteDb)); kb.dataset.kanalbild=b.kanalbildStabil??''; }
    setze(stand,b.meldung);stand.dataset.fehler=String(b.fehler);
    setze(wurzel.querySelector('[data-stereo="status"]'), b.mono===null?'Vorschauzustand unbekannt':b.mono?'Hauptausgang 1/2 · Mono':'Hauptausgang 1/2 · Stereo');
  }
  knopf.addEventListener('click', () => regler.umschalten());
  return regler;
}
