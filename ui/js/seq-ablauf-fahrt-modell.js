// Die Filterfahrt über das ganze Stück, ohne DOM: aus den Fahrten der Kettenglieder eine Linie und zurück.
//
// Gespeichert ist sie je Glied (`sweeps`), gezählt ab seinem Anfang über alle Wiederholungen.
import { CLUB_REGLER } from './clubfilter-fahrt.js';
import { aufLaenge, punkteVon, stueck, wertBei } from './fahrt-abschnitt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { ausduennen } from './fahrt-rechnung.js';
import { streckenWert } from './geraet-fahrtwert.js';
import { punktVerschieben } from './seq-fahrt-modell.js';

export const FILTER = 'clubfilter.position';
export const FILTER_REGLER = CLUB_REGLER[FILTER];
/** So viele Stützen trägt ein Bogen höchstens: 16 Stücke und eine je Naht. */
const BOGEN_STUETZEN = 80;

const nah = (a, b) => Math.abs(a - b) < 1e-6;
const schreibePunkt = (q) => ({ at: { tick: Math.round(q.t), subTick: 0 }, value: q.w, curve: q.kurve });

/** Die Linie eines Glieds: Punkte `{ t, w, kurve }` ab seinem Anfang. Leer, wo keine liegt. */
export const linieVon = (glied) => punkteVon((glied?.fahrten ?? []).find((f) => f.parameter === FILTER)).map(({ t, w, kurve }) => ({ t, w, kurve }));

/** Das Glied mit dieser Linie. Ohne Punkte hat es keine, und dort gilt wieder, was sein Muster fährt. */
export function mitLinie(glied, punkte) {
  const alt = linieVon(glied);
  if (alt.length === punkte.length && alt.every((q, i) => q.t === punkte[i].t && q.w === punkte[i].w && q.kurve === punkte[i].kurve)) return glied;
  const andere = (glied.fahrten ?? []).filter((f) => f.parameter !== FILTER);
  return { ...glied, fahrten: punkte.length ? [{ parameter: FILTER, points: punkte.map(schreibePunkt) }, ...andere] : andere };
}

// ── Züge ───────────────────────────────────────────────────────────────────

/** Liegt alles zwischen `i` und `j` auf der einen Strecke dieser Form? */
function eineStrecke(punkte, i, j, form) {
  const a = punkte[i], b = punkte[j];
  for (let k = i + 1; k < j; k++) if (punkte[k].kurve !== 'linear' || !nah(punkte[k].w, streckenWert(form, a.w, b.w, (punkte[k].t - a.t) / (b.t - a.t)))) return false;
  return true;
}

/** Nimmt die Stützen heraus: Punkte an einer Naht, an denen die Linie gerade weiterläuft, und die Teilung eines Bogens. */
function ohneStuetzen(punkte, naehte) {
  const heraus = [];
  for (let i = 0; i < punkte.length;) {
    const a = punkte[i];
    let ziel = i + 1, kurve = a.kurve;
    const naht = (k) => k < punkte.length - 1 && naehte.has(punkte[k].t);
    if (a.kurve === 'gehalten') while (naht(ziel) && punkte[ziel].kurve === 'gehalten' && nah(punkte[ziel].w, a.w)) ziel++;
    else if (a.kurve === 'linear') {
      while (naht(ziel) && eineStrecke(punkte, i, ziel + 1, 'linear')) ziel++;
      if (ziel === i + 1) for (let j = Math.min(punkte.length - 1, i + BOGEN_STUETZEN); j > i + 1; j--) {
        if (nah(punkte[j].w, a.w) || !eineStrecke(punkte, i, j, 'exponentiell') || !punkte.slice(i + 1, j).some((q) => naehte.has(q.t))) continue;
        ziel = j; kurve = 'exponentiell';
        break;
      }
    }
    heraus.push(kurve === a.kurve ? a : { ...a, kurve });
    i = ziel;
  }
  return heraus;
}

/**
 * Die Linien des Stücks als Züge `{ von, bis, ab, ende, punkte }`. `raender[i]` ist der Anfang des Glieds `i`, der letzte
 * Eintrag das Ende des Stücks.
 */
export function zuegeLesen(glieder, raender) {
  const zuege = [], naehte = new Set(raender.slice(1, -1));
  glieder.forEach((g, i) => {
    const ab = raender[i], ende = raender[i + 1], hier = aufLaenge(linieVon(g), FILTER_REGLER, ende - ab).map((q) => ({ ...q, t: q.t + ab }));
    if (!hier.length) return;
    const z = zuege.at(-1), letzter = z?.bis === i - 1 ? z.punkte.at(-1) : null;
    if (!letzter || !nah(letzter.w, hier[0].w)) { zuege.push({ von: i, bis: i, ab, ende, punkte: hier }); return; }
    // Steht auf beiden Seiten ein Punkt genau auf der Naht, ist es einer; die Form der Strecke nach rechts kennt der rechte.
    if (letzter.t === ab && hier[0].t === ab) z.punkte.pop();
    z.punkte.push(...hier);
    z.bis = i; z.ende = ende;
  });
  for (const z of zuege) if (z.bis > z.von) z.punkte = ohneStuetzen(z.punkte, naehte);
  return zuege;
}

/** Ein Zug zurück in seine Glieder. An jeder Naht steht links und rechts derselbe Wert; was von selbst hält, braucht keinen Punkt. */
export function zugSchreiben(glieder, raender, zug) {
  return glieder.map((g, i) => {
    if (i < zug.von || i > zug.bis) return g;
    const ab = raender[i];
    const teil = zug.punkte.length ? stueck(zug.punkte, FILTER_REGLER, i === zug.von ? -Infinity : ab, i === zug.bis ? Infinity : raender[i + 1]) : [];
    const punkte = teil.map(({ t, w, kurve }) => ({ t: t - ab, w, kurve }));
    if (punkte.length > 1 && punkte.at(-1).t === raender[i + 1] - ab && nah(punkte.at(-1).w, punkte.at(-2).w)) punkte.pop();
    return mitLinie(g, punkte);
  });
}

/** Der Zug, der das Glied `nr` führt, sonst `null`. */
export const zugBei = (zuege, nr) => zuege.find((z) => nr >= z.von && nr <= z.bis) ?? null;
/** Der Wert eines Zugs an einer Stelle des Stücks. */
export const zugWert = (zug, t) => wertBei(zug.punkte, FILTER_REGLER, t);

// ── Griffe ─────────────────────────────────────────────────────────────────

/** Legt `neu` in die Linie `alt` eines Teils. */
function einsetzen(alt, neu, grund) {
  const von = neu[0].t, bis = neu.at(-1).t, letzter = neu.at(-1), am = (t) => wertBei(alt, FILTER_REGLER, t);
  if (!alt.length) return von > 0 ? [{ t: 0, w: grund, kurve: 'gehalten' }, ...neu] : neu;
  const schliesstAn = nah(am(von), neu[0].w), gehtWeiter = nah(am(bis), letzter.w);
  const links = von > 0 ? stueck(alt, FILTER_REGLER, -Infinity, schliesstAn ? von : von - 1) : [];
  const rechts = alt.at(-1).t > bis ? stueck(alt, FILTER_REGLER, gehtWeiter ? bis : bis + 1) : [];
  if (links.at(-1)?.t === von) links.pop();
  // Den Randpunkt trägt der neue Strich, die Form der Strecke nach rechts behält die alte Linie.
  const ende = rechts[0]?.t === bis ? { ...letzter, kurve: rechts.shift().kurve } : letzter;
  return [...links, ...neu.slice(0, -1), ende, ...rechts].map(({ t, w, kurve }) => ({ t, w, kurve }));
}

/** Was von der Linie eines Glieds zu hören ist: nichts hinter seinem Ende. */
const hoerbar = (g, laenge) => aufLaenge(linieVon(g), FILTER_REGLER, laenge);
/** Legt einen Zug gerader Strecken (Punkte `{ t, w }` in Ticks des Stücks) in alle Glieder, durch die er geht. `alt(glied, laenge)`
 * nennt, was dort bisher klingt, `auslauf(neu, alt, laenge)` hängt an das Stück eines Glieds, was hinter ihm kommt. */
const legen = (glieder, raender, zug, grund, alt = hoerbar, auslauf = (neu) => neu) => glieder.map((g, i) => {
  const ab = raender[i], laenge = raender[i + 1] - ab, von = Math.max(zug[0].t, ab), bis = Math.min(zug.at(-1).t, raender[i + 1]);
  if (!(bis > von)) return g;
  const neu = stueck(zug, FILTER_REGLER, von, bis).map(({ t, w }) => ({ t: t - ab, w, kurve: 'linear' })), da = alt(g, laenge);
  return mitLinie(g, einsetzen(da, auslauf(neu, da, laenge), grund));
});

/**
 * Eine gerade Strecke von `(t0, w0)` nach `(t1, w1)`, über jede Naht hinweg.
 */
export const strichSetzen = (glieder, raender, { t0, w0, t1, w1, grund = 0 }) =>
  legen(glieder, raender, [{ t: t0, w: w0 }, { t: t1, w: w1 }].sort((a, b) => a.t - b.t), grund);

// ── Von Hand gefahren

const SCHLAG = 960;
/** So weit geht die gehörte Stelle zurück, ohne dass es ein Sprung ist, und so weit in einem Bild voraus. */
const ZURUECK = SCHLAG / 4, VORAUS = 4 * SCHLAG;
/** So nah an einem Schlag endet und beginnt eine Runde auf ihm. */
const EIN_BILD = SCHLAG / 6;
/** Der Weg zurück auf die Linie darunter, wo die Hand loslässt: ein Zweiunddreißigstel. Ein Sprung knackte. */
const RUECKWEG = SCHLAG / 8;
/** So lange braucht eine Hand nach einer Pause oder einer Umkehr höchstens für einen Bildpunkt. */
const STAND_MS = 160, WEITER_MS = 1500, BILD_MS = 16;
/** Wird sie schneller, folgt ihr die Perle je Bildpunkt um so viel: Eine Hand haftet und rutscht, zwei Bildpunkte auf einmal sind noch kein Ruck. */
const RASCHER = 0.6;

/**
 * Eine Hand fährt in ganzen Bildpunkten, und in einer niedrigen Zeile ist jeder davon ein Drittel einer Oktave: Eine langsame Fahrt
 * klänge nach Treppe. Der Folger gleitet dazwischen und braucht je Bildpunkt so lange wie sie. So bleibt er rund einen Bildpunkt
 * zurück, gleich wie schnell sie fährt: Ein Ruck kommt im nächsten Bild an, eine Fahrt über sechzehn Takte ohne Stufen.
 */
export function erstelleFolger(wert) {
  let ziel = wert, tempo = 0, zuletzt = -Infinity, richtung = 0, je = 0;
  return {
    ziel: () => ziel,
    /** Die Hand steht jetzt auf `neu`, `punkte` Bildpunkte weiter als zuvor (hoch über null, hinunter darunter). */
    hand(neu, punkte, zeit) {
      ziel = neu;
      if (!punkte) return;
      const n = Math.abs(punkte), hin = Math.sign(punkte), pause = zeit - zuletzt, laengstens = hin === richtung && pause <= WEITER_MS ? WEITER_MS : STAND_MS;
      je = Math.max(Math.min(laengstens, pause) / n, Math.min(laengstens, je) * RASCHER ** n);
      tempo = Math.abs(ziel - wert) / Math.max(BILD_MS, je); zuletzt = zeit; richtung = hin;
    },
    /** `ms` später: der Wert, der jetzt gilt. */
    folge(ms) { const rest = ziel - wert, weg = tempo * ms; wert = Math.abs(rest) <= weg ? ziel : wert + Math.sign(rest) * weg; return wert; },
    /** Wo sie loslässt: Wer rasch fährt, meint den Ort der Hand, auch wenn die Perle noch dahin unterwegs ist. Wer langsam fährt, behält, was er
     *  hört; der letzte Schritt käme sonst auf einmal. Die Mitte gilt immer: Wer dort loslässt, will das Filter aus und nicht fast aus. */
    los: () => (!ziel || Math.abs(ziel - wert) <= tempo * STAND_MS ? ziel : wert),
  };
}

/**
 * Was die Hand an der Perle fährt: `nimm(t, w)` je Bild mit der Stelle im Stück. Beginnt das Stück von vorn oder schließt sich ein
 * Kreis, beginnt eine Runde. Jede liegt über der vorigen, denn es gilt, was die Hand an einer Stelle zuletzt tat.
 */
export function erstelleSpur() {
  const runden = [], amSchlag = (t) => { const s = Math.round(t / SCHLAG) * SCHLAG; return Math.abs(s - t) <= EIN_BILD ? s : t; };
  return {
    runden,
    nimm(stelle, w) {
      const t = Math.round(stelle), runde = runden.at(-1), letzter = runde?.at(-1);
      if (!letzter) runden.push([{ t, w }]);
      else if (t > letzter.t && t - letzter.t < VORAUS) runde.push({ t, w });
      else if (t <= letzter.t && letzter.t - t < ZURUECK) letzter.w = w;
      else {
        const schluss = amSchlag(letzter.t);
        if (schluss > letzter.t) runde.push({ t: schluss, w: letzter.w });
        const ganz = runden.findIndex((r) => r !== runde && r[0].t >= runde[0].t && r.at(-1).t <= runde.at(-1).t);
        if (ganz >= 0) runden.splice(ganz, 1);
        runden.push([{ t: amSchlag(t), w }]);
      }
    },
  };
}

/** Die Fahrt eines Musters (`fahrtBahn`) über alle Durchgänge seines Teils ausgeschrieben; leer, wo keine ist. */
export function musterlinie(bahn, laenge, mal) {
  const runde = bahn ? stueck(bahn.punkte.map((q) => ({ t: q.t, w: q.wert, kurve: q.kurve })), FILTER_REGLER, 0, laenge - 1) : [];
  return Array.from({ length: runde.length * mal > PUNKTE_MAX ? 0 : mal }, (_, d) => runde.map((q) => ({ ...q, t: q.t + d * laenge }))).flat();
}

/** Was in einem Teil ohne die Hand klänge: seine Linie, sonst die Fahrt seines Musters (`muster(glied)`). Leer: der Wert des Reglers. */
const ohneHand = (muster) => (g, laenge) => { const da = hoerbar(g, laenge); return da.length ? da : musterlinie(muster(g), laenge / g.mal, g.mal); };

/**
 * War es eine Fahrt? Wer die Perle nur drückt, hört nichts, und dann darf danach auch nichts anders sein.
 */
export function istFahrt(glieder, raender, runden, { grund = 0, muster = () => null, um = 0 } = {}) {
  const alt = ohneHand(muster);
  return glieder.some((g, i) => {
    const ab = raender[i], ende = raender[i + 1]; let da = null;
    return runden.some((r) => r.some(({ t, w }) => t >= ab && t < ende && Math.abs(w - (wertBei(da ??= alt(g, ende - ab), FILTER_REGLER, t - ab) ?? grund)) > um));
  });
}

/**
 * Eine Bewegung (`runden` einer Spur) ins Stück. In einem Teil ohne Linie ist das die Fahrt seines Musters (`muster(glied)`), sonst der
 * Wert des Reglers (`grund`). Fährt dort danach noch etwas, führt ein kurzer Weg zurück.
 */
export function bewegungSetzen(glieder, raender, runden, { grund = 0, muster = () => null, genau = 0.01 } = {}) {
  const alt = ohneHand(muster);
  const zurueck = (neu, da, laenge) => {
    const { t } = neu.at(-1), ziel = Math.min(t + RUECKWEG, laenge);
    return da.length && da.at(-1).t > t && ziel > t ? [...neu, { t: ziel, w: wertBei(da, FILTER_REGLER, ziel), kurve: 'linear' }] : neu;
  };
  let zuege = runden.filter((r) => r.length > 1).map((r) => r.map(({ t, w }) => ({ t, w, x: w })));
  for (let grenze = genau; ; grenze *= 2) {
    zuege = zuege.map((z) => ausduennen(z, grenze));
    const heraus = zuege.reduce((liste, z) => legen(liste, raender, z, grund, alt, zurueck), glieder);
    // Ab hier wäre von der Bewegung nichts mehr übrig.
    if (grenze > 2 || heraus.every((g) => linieVon(g).length <= PUNKTE_MAX)) return heraus;
  }
}

/** Ein Punkt mehr im Teil `nr`; einer auf derselben Stelle weicht. */
export function punktDazu(glieder, raender, nr, t, w, grund = 0) {
  const zug = zugBei(zuegeLesen(glieder, raender), nr);
  if (!zug) return glieder.with(nr, mitLinie(glieder[nr], einsetzen([], [{ t: t - raender[nr], w, kurve: 'linear' }], grund)));
  const kurve = zug.punkte.findLast((q) => q.t <= t)?.kurve ?? 'linear';
  return zugSchreiben(glieder, raender, { ...zug, punkte: [...zug.punkte.filter((q) => q.t < t), { t, w, kurve }, ...zug.punkte.filter((q) => q.t > t)] });
}

/** Der Punkt `i` eines Zugs an anderer Stelle, zwischen seinen Nachbarn und in seinem Zug (`punktVerschieben`: Eine Kante geht als
 * Ganzes mit, und wer mit auf dem Griff liegt, `mit`, bekommt denselben Wert). */
export function punktZiehen(zug, i, t, w, mit = [i]) {
  const um = (punkte, d) => punkte.map((q) => ({ ...q, t: q.t + d }));
  return { ...zug, punkte: um(punktVerschieben(um(zug.punkte, -zug.ab), i, t - zug.ab, w, zug.ende - zug.ab + 1, mit), zug.ab) };
}
export const punktWeg = (zug, i) => ({ ...zug, punkte: zug.punkte.toSpliced(i, 1) });
export const formWechseln = (zug, i, kurve) => ({ ...zug, punkte: zug.punkte.with(i, { ...zug.punkte[i], kurve }) });
