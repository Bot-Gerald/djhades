// Der Drop: eine breite Fläche, die sich an jede Stelle hängen lässt, und die Taste 0.
//
// Halten spannt, loslassen schlägt auf der nächsten Eins ein.
import { FELDER, anfangBei, einschlagPfad, kommtSpaeter, kopfBei, lageBei, restBei, spannungPfad, staerkeBei } from './drop-modell.js';
import { erstelleHoerVersatz } from './hoer-uhr.js';
import { griffHalten, griffLoesen, neueId } from './protocol.js';
import { tipptHier } from './tastenrecht.js';
import { beobachteEreignisse, sendeBefehl } from './websocket.js';

/** So lange zählt nach dem eigenen Griff die Hand und nicht der Bericht, der noch unterwegs ist. */
const NACHLAUF_MS = 260;
/** So lange ohne Bericht: Die Verbindung ist weg, und die Engine hat längst losgelassen. */
const STILL_MS = 1500;
/** So weit darf ein Lauf neben dem Bericht liegen, bevor er nachgestellt wird. */
const SPIEL_MS = 40;
/** So weit neben der Fläche gilt der Finger noch. */
const RAND_PX = 18;
/** Die Adresse des Studios in den Positionen des Berichts. */
const STUDIO = 255;

const versatz = erstelleHoerVersatz();
let bericht = null, berichtUm = 0;

/** Wo der Takt des Studios gerade steht, aus dem letzten Bericht. Am Pult weiß es nur die Engine: Dort sagt es der nächste. */
function taktJetzt(ort) {
  const tick = ort === 'studio' ? bericht?.seqPositionen?.find((p) => p.adresse === STUDIO)?.position?.tick : null;
  const bpm = bericht?.sequenzer?.bpm;
  if (!Number.isFinite(tick) || !(bpm > 0)) return null;
  const schlagMs = 60000 / bpm;
  return { schlagMs, lage: lageBei(tick / 960 + (performance.now() - berichtUm) / schlagMs) };
}

/** Der Drop eines Orts, ohne Seite. `sende` schickt einen Befehl an die Engine. */
export function erstelleDrop(ort, sende = sendeBefehl) {
  const hoerer = new Set();
  /** `ruht`, `haelt` oder `landet`. `hand`: Diese Seite hält ihn gerade; `eigen`: Sie hat ihn angefangen. */
  let lage = 'ruht', hand = false, eigen = false, rastet = false, staerke = 1, muster = null;
  let uhr = null;
  let tatUm = -Infinity, griff = 0, bild = 0, ende = 0, wache = 0;

  const seit = () => performance.now() - uhr.um;
  const schlaege = () => uhr.schlaege + seit() / uhr.schlagMs;
  /** Der Stand, wie man ihn hört: Was die Engine rechnet, klingt erst um die Ausgabelatenz später. */
  const stand = () => ({
    lage, staerke, muster: muster?.name ?? null,
    schlagMs: uhr?.schlagMs ?? 0,
    schlaege: uhr ? schlaege() - versatz.ms() / uhr.schlagMs : null,
    restMs: uhr?.einsMs === undefined ? null : Math.max(0, uhr.einsMs - seit() + versatz.ms()),
  });
  /** Bleibt nur der Bericht aus (`stumm`), geht bloß das Bild: Was die Hand danach tut, muss hinaus, sonst hinge der Drop. */
  function wechsle(neu, stumm = false) {
    lage = neu;
    clearTimeout(ende); clearTimeout(wache);
    if (neu === 'ruht') {
      uhr = muster = null;
      if (!stumm || !hand) { hand = eigen = false; staerke = 1; }
    } else {
      if (neu === 'landet' && uhr) ende = setTimeout(() => wechsle('ruht'), stand().restMs);
      wache = setTimeout(() => wechsle('ruht', true), STILL_MS);
    }
    melde();
  }
  function melde() { const s = stand(); for (const h of hoerer) h(s); }
  function tat() { tatUm = performance.now(); griff += 1; }

  return {
    stand,
    lage: () => lage,
    haelt: () => hand,
    eigen: () => eigen,
    /** Eingerastet (das Schloss des Griffbretts): Der erste Druck hält, der zweite landet. */
    rastet: () => rastet,
    raste(ja) { rastet = ja; },
    /** `h(stand)` bei jeder Änderung und jedem Bericht. Gibt die Abmeldung zurück. */
    beiStand(h) { hoerer.add(h); return () => { hoerer.delete(h); }; },

    halten(wert = 1) {
      if (hand || sende(griffHalten(neueId(), ort, 'drop', wert)) === false) return;
      tat();
      staerke = wert;
      const takt = lage === 'ruht' ? taktJetzt(ort) : null;
      if (takt) uhr = { um: tatUm, schlaege: anfangBei(takt.lage), schlagMs: takt.schlagMs };
      else if (uhr) uhr = { ...uhr, einsMs: undefined };
      hand = eigen = true;
      wechsle('haelt');
    },
    /** Die Höhe des Fingers. Höchstens ein Befehl je Bild, immer der letzte Wert. */
    stelle(wert) {
      if (!hand || wert === staerke) return;
      staerke = wert;
      melde();
      bild ||= requestAnimationFrame(() => { bild = 0; if (hand) sende(griffHalten(neueId(), ort, 'drop', staerke)); });
    },
    async landen() {
      if (!hand) return;
      tat();
      hand = false;
      const meiner = griff;
      if (muster) {
        // Erst das Muster, dann das Landen: Beide fallen auf dieselbe Eins.
        let antwort;
        try { antwort = await muster.spiele(); } catch { antwort = {}; /* Es landet trotzdem, mit dem Muster, das klingt. */ }
        const rest = uhr ? restBei(lageBei(schlaege())) * uhr.schlagMs : 0;
        if (uhr && kommtSpaeter(antwort, rest, uhr.schlagMs)) await new Promise((r) => { setTimeout(r, rest + 20); });
        if (meiner !== griff) return;
        tatUm = performance.now();
      }
      sende(griffLoesen(neueId(), ort, 'drop', true));
      if (uhr) uhr = { um: performance.now(), schlaege: schlaege(), schlagMs: uhr.schlagMs, einsMs: restBei(lageBei(schlaege())) * uhr.schlagMs };
      wechsle('landet');
    },
    /** Sofort zurück zur Musik, ohne Stille und ohne Einschlag. */
    abbrechen() {
      if (lage === 'ruht' && !hand) return;
      tat();
      sende(griffLoesen(neueId(), ort, 'drop'));
      wechsle('ruht');
    },
    /** Dieses Muster schlägt mit ein: `{ name, spiele }`, `spiele` bestellt es auf die nächste Eins und gibt die Antwort der Engine. */
    merkeMuster(neu) { muster = neu; melde(); },

    /** Der Bericht der Engine, angekommen bei `um`: Auch ein Agent oder ein zweites Fenster kann ihn halten. */
    bericht(griffe, um) {
      const da = !!griffe?.[ort]?.includes('drop'), s = griffe?.[`${ort}Drop`], frisch = performance.now() - tatUm < NACHLAUF_MS;
      if (!da) {
        // Kurz vor der Eins ist er in der Engine schon gelandet; gezeigt wird es, wenn man es hört.
        if ((lage !== 'ruht' || hand) && !frisch && !(lage === 'landet' && stand().restMs < 600)) wechsle('ruht');
        return;
      }
      // Kurz nach einem eigenen Griff kommen noch Berichte von davor.
      if (!s || (frisch && (lage === 'ruht' || (hand ? s.einsS !== undefined : lage === 'landet' && s.einsS === undefined)))) return;
      uhr = { um, schlaege: s.schlaege, schlagMs: s.schlagS * 1000, einsMs: s.einsS === undefined ? undefined : s.einsS * 1000 };
      wechsle(s.einsS === undefined ? 'haelt' : 'landet');
    },
    vergiss() { if (lage !== 'ruht' || hand) wechsle('ruht'); },
  };
}

const drops = { studio: erstelleDrop('studio'), pult: erstelleDrop('pult') };
/** Alle gebauten Flächen: ihr Ort und ihre Wurzel. */
const flaechen = new Set();
/** Der eine Drop eines Orts. @param {'studio'|'pult'} ort */
export const dropAn = (ort) => drops[ort];

beobachteEreignisse((e) => {
  if (e?.type === 'hello') { bericht = null; for (const d of Object.values(drops)) d.vergiss(); return false; }
  if (e?.type !== 'status') return false;
  bericht = e; berichtUm = performance.now();
  versatz.melde(e.audio?.ausgabelatenzMs, e.audio?.vorratMs);
  for (const d of Object.values(drops)) d.bericht(e.griffe, berichtUm);
  return false;
});

// ── Die Taste 0 ─────────────────────────────────────────────────────────────────────────────────────────────────────
/** Sie greift, was man gerade vor sich hat: das Studio oder das Pult. */
const dropDerSeite = () => (document.body.dataset.arbeitsbereich === 'sequenzer' ? drops.studio : drops.pult);
let taste = null;
function tasteRunter(e) {
  if (e.code === 'Escape') {
    const an = Object.values(drops).filter((d) => d.eigen());
    // Im Griffbrett löst Escape alles auf einmal; das tut es selbst.
    if (!an.length || e.target?.closest?.('.griffbrett')) return;
    taste = null;
    for (const d of an) d.abbrechen();
  } else {
    if ((e.code !== 'Digit0' && e.code !== 'Numpad0') || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    if (tipptHier(e.target) || e.target?.closest?.('select,dialog')) return;
    const drop = dropDerSeite();
    if (!e.repeat && !taste) {
      if (!drop.haelt()) { taste = { code: e.code, drop }; drop.halten(); if (drop.haelt()) schwebe(drop); } else if (drop.rastet()) drop.landen();
    }
  }
  e.preventDefault(); e.stopImmediatePropagation();
}
function tasteHoch(e) {
  if (!taste || e.code !== taste.code) return;
  const { drop } = taste;
  taste = null;
  e.preventDefault();
  if (!drop.rastet()) drop.landen();
}
/** Wechselt das Fenster, während die Hand hält, ist das kein Loslassen. Was schon landet, landet. */
function fensterWeg() {
  taste = null;
  for (const d of Object.values(drops)) if (d.haelt() && !d.rastet()) d.abbrechen();
}
globalThis.addEventListener?.('keydown', tasteRunter, true);
globalThis.addEventListener?.('keyup', tasteHoch, true);
globalThis.addEventListener?.('blur', fensterWeg);

// ── Die Fläche ──────────────────────────────────────────────────────────────────────────────────────────────────────
const SVG = 'http://www.w3.org/2000/svg';
const FELD_B = 40, BILD_H = 60;
const el = (tag, klasse, text) => {
  const e = document.createElement(tag);
  e.className = klasse;
  if (text !== undefined) e.textContent = text;
  return e;
};
function bildVon(pfad, breite) {
  const svg = document.createElementNS(SVG, 'svg'), p = document.createElementNS(SVG, 'path');
  svg.setAttribute('viewBox', `0 0 ${breite} ${BILD_H}`);
  svg.setAttribute('preserveAspectRatio', 'none');
  svg.setAttribute('aria-hidden', 'true');
  p.setAttribute('d', pfad);
  svg.append(p);
  return svg;
}
const ruhig = () => globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;

/** Eine Bewegung, deren Zeit in Schlägen zählt. Nachgestellt wird sie nur, wenn man sieht, dass sie daneben liegt. */
function taktlauf(element, bilder, schlaege, endlos = false) {
  const a = element.animate(bilder, { duration: schlaege * 1000, iterations: endlos ? Infinity : 1, fill: 'both' });
  a.pause();
  return {
    stelle(schlag, schlagMs) {
      if (!endlos && schlag >= schlaege) { a.pause(); a.currentTime = schlaege * 1000; return; }
      const soll = schlag * 1000, tempo = 1000 / schlagMs, laeuft = a.playState === 'running';
      if (a.playbackRate !== tempo) a.playbackRate = tempo;
      let daneben = Math.abs((endlos ? a.currentTime % 1000 : a.currentTime) - soll);
      if (endlos) daneben = Math.min(daneben, 1000 - daneben);
      if (!laeuft || daneben > SPIEL_MS * tempo) a.currentTime = soll;
      if (!laeuft) a.play();
    },
    wo: () => a.currentTime / 1000,
    weg() { a.cancel(); },
  };
}

/**
 * Baut eine Fläche. Sie füllt ihren Platz: breit als Band, schmal in einer Leiste.
 * @param {'studio'|'pult'} ort
 * @returns {{ wurzel: HTMLElement, weg: () => void }}
 */
export function dropFlaeche(ort) {
  const drop = dropAn(ort);
  const wurzel = el('button', 'drop-flaeche'), name = el('span', 'drop-name', 'Drop'), glas = el('span', 'drop-glas'), licht = el('span', 'drop-licht');
  const voll = el('span', 'drop-voll'), gegen = el('span', 'drop-gegen'), kopf = el('span', 'drop-kopf'), zahlen = el('span', 'drop-zahlen');
  const eins = el('span', 'drop-eins'), wahl = el('span', 'drop-muster'), blitz = el('span', 'drop-blitz');
  wurzel.type = 'button';
  wurzel.dataset.ort = ort; wurzel.dataset.lage = 'ruht';
  wurzel.setAttribute('aria-pressed', 'false');
  wurzel.setAttribute('aria-label', 'Drop: halten spannt, loslassen schlägt auf der Eins ein');
  wurzel.title = 'Drop: halten spannt, loslassen schlägt auf der Eins ein (Taste 0)';
  const breite = FELDER * FELD_B, pfad = spannungPfad(breite, BILD_H), spannung = [bildVon(pfad, breite), bildVon(pfad, breite)];
  const schlag = [0, 1].map(() => bildVon(einschlagPfad(FELD_B, BILD_H), FELD_B));
  schlag[1].classList.add('drop-hell');
  const ziffern = [4, 3, 2, 1].map((n) => el('span', 'drop-ziffer', String(n)));
  name.append(el('kbd', 'drop-taste', '0'));
  zahlen.append(...ziffern);
  gegen.append(spannung[1]); voll.append(gegen); licht.append(spannung[0], voll);
  glas.append(licht, kopf, zahlen);
  eins.append(...schlag, wahl);
  wurzel.append(name, glas, eins, blitz);

  // ── Bild ──
  let laeufe = null, landung = null, hoch = 1;
  function halteAn() {
    for (const l of Object.values(laeufe ?? {})) l.weg();
    laeufe = null;
  }
  const starte = () => ({
    voll: taktlauf(voll, [{ transform: 'translateX(-100%)' }, { transform: 'none' }], FELDER),
    gegen: taktlauf(gegen, [{ transform: 'translateX(100%)' }, { transform: 'none' }], FELDER),
    kopf: taktlauf(kopf, [{ transform: 'none' }, { transform: 'translateX(100%)' }], FELDER),
    ...(ruhig() ? {} : { puls: taktlauf(licht, [{ opacity: 1 }, { opacity: 0.72 }], 1, true) }),
  });
  /** Losgelassen: Die letzten Felder zählen herunter, im stillen Schlag wird es dunkel, auf der Eins blitzt es. */
  function lande({ restMs, schlagMs }, vonWo) {
    const um = performance.now() + restMs;
    if (landung && Math.abs(landung.um - um) < SPIEL_MS) return;
    if (landung) landung.weg(); else if (!ruhig()) {
      // Er zieht an: Das Bild schnellt dorthin, wo die letzten Schläge stehen.
      const weg = (FELDER - restMs / schlagMs - vonWo) / FELDER * 100, wie = { duration: 170, easing: 'cubic-bezier(0.2, 0.8, 0.3, 1)', composite: 'add' };
      if (weg > 3) for (const [e, w] of [[voll, -weg], [gegen, weg], [kopf, -weg]]) e.animate([{ transform: `translateX(${w}%)` }, { transform: 'none' }], wie);
    }
    laeufe.puls?.weg();
    delete laeufe.puls;
    const laufend = [
      licht.animate([{ opacity: 1 }, { opacity: 0.1 }], { delay: Math.max(0, restMs - schlagMs), duration: 30, fill: 'forwards' }),
      ...ziffern.map((z, i) => z.animate([{ opacity: 1 }, { opacity: 1 }], { delay: restMs - (4 - i) * schlagMs, duration: schlagMs })),
      schlag[1].animate([{ opacity: 1 }, { opacity: 1, offset: 0.3 }, { opacity: 0 }], { delay: restMs, duration: 900 }),
    ];
    if (!ruhig()) laufend.push(blitz.animate([{ opacity: 0.9 }, { opacity: 0 }], { delay: restMs, duration: 420, easing: 'cubic-bezier(0.15, 0.6, 0.35, 1)' }));
    landung = { um, dunkel: laufend[0], weg() { for (const a of laufend) a.cancel(); } };
  }
  function zeige(s) {
    if (wurzel.dataset.lage !== s.lage) {
      wurzel.dataset.lage = s.lage;
      wurzel.setAttribute('aria-pressed', String(s.lage === 'haelt'));
    }
    if (wahl.textContent !== (s.muster ?? '')) wahl.textContent = s.muster ?? '';
    // Die Höhe des Keils ist die Stärke. Sie ändert sich selten: dafür keine eigene Ebene im Stand.
    if (s.staerke !== hoch) { hoch = s.staerke; for (const b of [...spannung, ...schlag]) b.style.transform = hoch === 1 ? '' : `scaleY(${hoch})`; }
    if (s.lage !== 'landet' && landung) {
      // Nach dem Einschlag klingt der Blitz von selbst aus; nach einem Abbruch verschwindet alles sofort.
      if (s.lage === 'ruht' && landung.um - performance.now() < SPIEL_MS) landung.dunkel.cancel(); else landung.weg();
      landung = null;
      halteAn();
    }
    if (s.lage === 'ruht') { halteAn(); return; }
    if (s.schlaege === null) return;
    laeufe ??= starte();
    const landet = s.lage === 'landet', stelle = landet ? FELDER - s.restMs / s.schlagMs : kopfBei(s.schlaege);
    const fuellt = landet ? stelle : Math.min(FELDER, s.schlaege), vonWo = laeufe.voll.wo();
    laeufe.voll.stelle(fuellt, s.schlagMs);
    laeufe.gegen.stelle(fuellt, s.schlagMs);
    laeufe.kopf.stelle(stelle, s.schlagMs);
    if (landet) lande(s, vonWo); else laeufe.puls?.stelle(lageBei(s.schlaege) % 1, s.schlagMs);
  }
  const abmelden = drop.beiStand(zeige), eintrag = { ort, wurzel };
  flaechen.add(eintrag);
  zeige(drop.stand());

  // ── Hand ──
  let zeiger = null, kasten = null, mitTaste = false;
  const wert = (e) => staerkeBei(e.clientY, kasten.top, kasten.height);
  wurzel.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || zeiger !== null) return;
    e.preventDefault();
    if (drop.haelt()) { if (drop.rastet()) drop.landen(); return; }
    try { wurzel.setPointerCapture(e.pointerId); } catch { /* Zeiger schon weg */ }
    zeiger = e.pointerId; kasten = wurzel.getBoundingClientRect();
    drop.halten(wert(e));
  });
  wurzel.addEventListener('pointermove', (e) => {
    if (e.pointerId !== zeiger) return;
    if (e.clientX < kasten.left - RAND_PX || e.clientX > kasten.right + RAND_PX || e.clientY < kasten.top - RAND_PX || e.clientY > kasten.bottom + RAND_PX) {
      zeiger = null;
      drop.abbrechen();
    } else drop.stelle(wert(e));
  });
  wurzel.addEventListener('pointerup', (e) => {
    if (e.pointerId !== zeiger) return;
    zeiger = null;
    if (!drop.rastet()) drop.landen();
  });
  for (const art of ['pointercancel', 'lostpointercapture']) {
    wurzel.addEventListener(art, (e) => {
      if (e.pointerId !== zeiger) return;
      zeiger = null;
      if (!drop.rastet()) drop.abbrechen();
    });
  }
  wurzel.addEventListener('contextmenu', (e) => e.preventDefault());
  // Mit Tab erreicht: Leertaste und Eingabe halten wie die 0.
  const druecktHier = (e) => e.code === 'Space' || e.code === 'Enter';
  wurzel.addEventListener('keydown', (e) => {
    if (!druecktHier(e)) return;
    e.preventDefault(); e.stopPropagation();
    if (e.repeat || mitTaste) return;
    if (!drop.haelt()) { mitTaste = true; drop.halten(); } else if (drop.rastet()) drop.landen();
  });
  wurzel.addEventListener('keyup', (e) => {
    if (!druecktHier(e)) return;
    e.preventDefault();
    if (mitTaste && !drop.rastet()) drop.landen();
    mitTaste = false;
  });
  // Ein Klick ohne Zeiger (Sprachausgabe): Der erste hält, der zweite landet.
  wurzel.addEventListener('click', (e) => { if (e.detail === 0 && !e.pointerType) { if (drop.haelt()) drop.landen(); else drop.halten(); } });

  return {
    wurzel,
    weg() {
      abmelden();
      flaechen.delete(eintrag);
      if (zeiger !== null) drop.abbrechen();
      halteAn(); landung?.weg();
      wurzel.remove();
    },
  };
}

// ── Die 0 ohne Fläche ───────────────────────────────────────────────────────────────────────────────────────────────
/** Je Ort ein Band unten in der Mitte, gebaut beim ersten Mal. */
const schwebend = new Map();
/** So lange bleibt es nach dem Einschlag stehen. */
const NACHBILD_MS = 520;
/** Ist keine Fläche dieses Drops zu sehen, erscheint eine für diesen Griff: Auch wer nur die Taste hält, sieht, wann die Eins kommt. */
function schwebe(drop) {
  const ort = drop === drops.studio ? 'studio' : 'pult';
  let band = schwebend.get(ort);
  const zuSehen = (f) => f.ort === ort && f.wurzel !== band?.flaeche && f.wurzel.checkVisibility?.({ visibilityProperty: true, opacityProperty: true });
  if ([...flaechen].some(zuSehen)) return;
  if (!band) {
    const huelle = el('div', 'drop-schwebt'), flaeche = dropFlaeche(ort).wurzel;
    flaeche.tabIndex = -1;
    huelle.append(flaeche);
    document.body.append(huelle);
    band = { huelle, flaeche, weg: 0 };
    schwebend.set(ort, band);
    drop.beiStand((s) => {
      clearTimeout(band.weg);
      if (s.lage === 'ruht') band.weg = setTimeout(() => { huelle.hidden = true; }, NACHBILD_MS);
    });
  }
  band.huelle.hidden = false;
}
