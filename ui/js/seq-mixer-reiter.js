// Der Reiter „Mixer“ im Studio-Dock, angemeldet über `seq-dock-register.js`. Die Seite selbst ist `seq-mixer.js`.

import { dockReiterAnmelden } from './seq-dock-register.js';
import { ruesteSeqMixer } from './seq-mixer.js';

/** Liest einen Eintrag des Studios, gleich ob er ein Wert oder eine Funktion ist. */
const lies = (studio, name) => (typeof studio?.[name] === 'function' ? studio[name]() : studio?.[name]) ?? null;

function bauen(ziel, studio) {
  const weg = () => lies(studio, 'schreibweg');
  const mixer = ruesteSeqMixer({
    host: ziel,
    schreibweg: {
      projekt: () => weg()?.projekt?.() ?? null,
      tat: (...a) => { const w = weg(); return w ? w.tat(...a) : Promise.reject(new Error('Kein Projekt offen')); },
      abonniere: h => weg()?.abonniere?.(h) ?? (() => {}),
      // Was vor einem Schritt zurück endet (`editor.vorZurueck`): ein Griff, der noch fährt.
      vorZurueck: w => studio.editor?.vorZurueck?.(w),
    },
    sende: b => studio.sende(b),
    adresse: () => lies(studio, 'adresse') ?? 'global',
    projektName: () => lies(studio, 'projektName'),
    katalog: () => lies(studio, 'katalog'),
    fenster: (g, knopf) => studio.fenster?.(g, knopf),
    waehle: nr => (studio.waehleStimme ?? studio.waehle)?.(nr),
    effekte: typeof studio.effekte === 'function' ? (nr, knopf) => studio.effekte(nr, knopf) : null,
    klangGeaendert: () => studio.klangGeaendert?.(),
    klangOffen: () => studio.klangOffen?.() ?? true,
  });
  const ort = lies(studio, 'ort');
  let bild = 0, an = false, hatKatalog = !!lies(studio, 'katalog');
  const male = lage => {
    // Der Katalog kommt nach: Erst mit ihm kennen die Züge Bild und Farbe ihres Geräts.
    if (!hatKatalog && lies(studio, 'katalog')) { hatKatalog = true; mixer.neu(); }
    mixer.zeichne(lage ?? ort?.aktuell?.() ?? {});
  };
  const eigen = typeof studio.beiBild !== 'function', ab = eigen ? null : studio.beiBild(b => { if (an) male(b); });
  // Im Stand läuft keine Zeichenschleife: Eine Änderung am Projekt zeichnet darum selbst nach.
  const abWeg = weg()?.abonniere?.(() => { if (an && !eigen) requestAnimationFrame(() => { if (an) male(); }); });
  const takt = () => { bild = 0; if (an) { male(); bild = requestAnimationFrame(takt); } };
  const sichtbar = (ja, stimme) => {
    // Erst die Spur, dann das Bild: Ihr Zug steht im ersten Bild und an seiner Stelle.
    if (ja && Number.isInteger(stimme)) mixer.auswahl(stimme);
    an = !!ja; mixer.zeigen(an);
    if (an && eigen && !bild) bild = requestAnimationFrame(takt);
    if (!an) { cancelAnimationFrame(bild); bild = 0; }
    return stimme;
  };
  return { sichtbar, auswahl: nr => mixer.auswahl(nr), vorbauen: () => { hatKatalog ||= !!lies(studio, 'katalog'); return mixer.vorbauen(); }, weg() { sichtbar(false); ab?.(); abWeg?.(); mixer.zerstoere(); } };
}

dockReiterAnmelden({ id: 'mixer', name: 'Mixer', symbol: 'mixer', reihe: 40, bauen });
