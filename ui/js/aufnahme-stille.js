// Kommt in der laufenden Aufnahme etwas an?
//
// Rein: kein DOM, keine Leitung, keine Uhr; gezählt wird in aufgenommener Zeit und, wo sie steht, in Berichten.

/** Darunter ist nichts zu hören (−80 dBFS, wie in `rechneraufnahme.rs`). */
export const UNHOERBAR = 1e-4;
/** So lange darf am Anfang nichts kommen (s). */
export const STILL_S = 2;
/**
 * Was vor der Aufnahme klang, steht noch in den Pegeln: Neu ist darum nur, was steigt oder nach 3,5 s
 * noch da ist; dem Effektivwert ist nach 0,7 s zu trauen.
 */
const STEIGT = 1.25, SPITZE_S = 3.5, EFFEKTIV_S = 0.7;
/** Fehlen so lange Berichte, kann dazwischen etwas gekommen und schon wieder verklungen sein (s). */
const LUECKE_S = 2;
/** So oft kommt ein Bericht (s). */
const BERICHT_S = 0.1;
/** Liefert ein Mikrofon nichts mehr, bleibt sein letzter Pegel stehen. Ein offenes rauscht und trifft nie so oft hintereinander genau denselben. */
const STEHT = 5;

const STROEME = Object.freeze({ master: ['master'], mikrofon: ['mikrofon'], beides: ['master', 'mikrofon'] });

/**
 * Was von einem Strom ankam, seit aufgenommen wird. `mikrofon`: Sein Pegel steht nur still, wenn nichts mehr kommt; ein gerechneter Ton vom
 * Master darf das.
 */
function strom(gewesen, mikrofon) {
  let tief = Infinity, seit = null, zuletzt = null, gleich = 0;
  return {
    neu: gewesen, klang: gewesen, leise: true, still: false, weg: false,
    nimm(pegel, t, luecke) {
      gleich = mikrofon && zuletzt && pegel?.spitze === zuletzt.spitze && pegel?.rms === zuletzt.rms ? gleich + 1 : 0;
      zuletzt = pegel;
      const steht = gleich >= STEHT, spitze = steht ? 0 : Number(pegel?.spitze) || 0, rms = steht ? 0 : Number(pegel?.rms) || 0;
      this.leise = spitze < UNHOERBAR;
      if (!this.leise && (spitze > tief * STEIGT || t >= SPITZE_S)) this.neu = true;
      if (this.neu || luecke || (t >= EFFEKTIV_S && rms >= UNHOERBAR)) this.klang = true;
      // Steht er bei null, ist es eine Pause: Manches Mikrofon rechnet sein Rauschen weg.
      this.weg = this.neu && gleich * BERICHT_S >= STILL_S && pegel.spitze > 0;
      // Steht der Satz schon da, nimmt ihn nur Ton zurück, keine Lücke.
      if (!this.leise || (luecke && !this.still) || seit === null) seit = t;
      tief = Math.min(tief, spitze);
      this.still = this.leise && !this.neu && t - seit >= STILL_S;
    },
  };
}

/** Die Aufnahme, auf die jemand anders aufpasst. */
let anderswo = null;
export const passtSelbstAuf = (nr) => { anderswo = nr; };

export function erstelleStilleWache() {
  /** `{ nr, quelle, t, frames, mehr, steht, neu, s: { master?, mikrofon? } }`: die laufende Aufnahme und die davor. `frisch`: Die Leitung ist neu. */
  let lauf = null, letzte = null, frisch = false;
  const stand = (l) => { const s = l?.s.mikrofon ?? l?.s.master; return { nr: l?.nr ?? null, quelle: l?.quelle ?? null, dauer: l?.t ?? 0, neu: l?.neu === true, still: s?.still === true, weg: s?.weg === true, steht: (l?.steht ?? 0) >= STILL_S }; };
  return {
    /** Ein Statusbericht der Engine. Antwort: der letzte Stand der Aufnahme, die damit zu Ende ist, sonst `null`. */
    nimm(e) {
      const a = mitEinerUhr(e?.audio, e?.mic), da = a?.aufnahmeLaeuft === true ? STROEME[a.aufnahmeQuelle] ?? null : null, nr = a?.aufnahmeId ?? 0;
      const frames = (a?.aufnahmeFrames ?? 0) / Math.max(1, a?.abtastrate ?? 1), pegel = { master: e?.master, mikrofon: e?.mic?.pegel };
      // Läuft nach einem Abriss dieselbe weiter, geht auch das Urteil weiter.
      if (frisch) { frisch = false; if (!da || nr !== lauf?.nr || frames < lauf.frames) lauf = null; }
      // Eine beendete läuft nicht wieder an: Dann stammt der Bericht noch von davor (`statusbild.rs`: ein Bild je Takt für alle Fenster).
      if (da && (nr === anderswo || nr === letzte?.nr)) { lauf = null; return null; }
      const ende = lauf && (!da || nr !== lauf.nr) ? this.schliesse() : null;
      if (!da) return ende;
      // Kommt gar nichts, steht auch die aufgenommene Zeit. Dann zählt der Bericht; während das Ausgabegerät wechselt, ist das kein Fehler.
      const ruht = lauf !== null && frames <= lauf.frames, steht = ruht && !a.neuaufbau?.laeuft ? lauf.steht + BERICHT_S : 0;
      if (ruht) lauf.mehr += BERICHT_S;
      // Wer mitten hinein kommt (nach F5, im zweiten Fenster), kennt nur die höchste Spitze, die die Engine sich merkt.
      const neu = lauf === null;
      lauf ??= { nr, quelle: a.aufnahmeQuelle, t: frames, mehr: 0, s: Object.fromEntries(da.map((k) => [k, strom(frames > 1 && pegel[k]?.gehalten >= UNHOERBAR, k === 'mikrofon')])) };
      const t = frames + lauf.mehr;
      for (const k of da) lauf.s[k].nimm(pegel[k], t, t - lauf.t > LUECKE_S);
      Object.assign(lauf, { t, frames, neu, steht });
      return ende;
    },
    /** `nr`: die laufende Aufnahme oder `null`; `dauer`: wie lange schon (s); `neu`. Mit Mikrofon zählt die Stimme. */
    stand: () => stand(lauf),
    /** Wovon in der Aufnahme `nr` nichts ankam (`master`, `mikrofon`). Im Zweifel nichts. */
    leer(nr) {
      const l = [lauf, letzte].find((x) => x?.nr === nr);
      return l ? Object.keys(l.s).filter((k) => l.s[k].leise && !l.s[k].klang) : [];
    },
    /** Sie ist beendet, auch wenn noch kein Bericht das sagt. */
    schliesse() { const ende = stand(lauf); if (lauf) { letzte = lauf; lauf = null; } return ende; },
    /** Die Leitung ist neu, vielleicht auch die Engine. */
    neueLeitung() { frisch = true; letzte = null; anderswo = null; },
  };
}

/** Aus welchem Strom eine Datei stammt: Der Name sagt es. */
export const stromVon = (pfad) => (/-mikro\.wav$/i.test(pfad) ? 'mikrofon' : 'master');

/**
 * Dieselbe Uhr für jede Quelle: Eine reine Mikrofonaufnahme zählt ihre Frames in der Rate des Mikrofons, geteilt wird überall durch die des
 * Ausgangs. Ein Funkmikrofon mit 16 kHz liefe sonst dreimal zu langsam. Was vom Rechner kommt, rechnet die Engine schon selbst um.
 */
export function mitEinerUhr(audio, mic) {
  if (audio?.aufnahmeQuelle !== 'mikrofon' || !(mic?.rate > 0) || mic.rate === audio.abtastrate) return audio;
  return { ...audio, aufnahmeFrames: Math.round(audio.aufnahmeFrames * audio.abtastrate / mic.rate) };
}
