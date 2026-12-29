/**
 * Das Werkzeugband — die Verben des Schnitts als Knöpfe.
 */

/**
 * Wort und Taste zeigt das Stilblatt nur, wo die Breite reicht; was ein Knopf tut, steht beim Überfahren in der Fußzeile.
 * Das Band ist eine Zeile hoch. Der Abspielkopf (Anfang, Schleife) steht in der Kopfleiste und wird von hier aus dort
 * eingebaut (`ort: 'transport'`), Zoom in der Ecke der Zeitachse (`ort: 'zeitachse'`).
 */
import { symbol, fuelleSymbole } from './symbole.js';
import { bitteHauptfenster } from './schnitt-ort.js';

/**
 * Die Knöpfe, gruppenweise, in der Reihenfolge des Bandes.
 *
 * `zeichen` ist das Bild, `taste` der kleine hochgestellte Hinweis darin,
 * `hinweis` dieselbe Taste ausgeschrieben für `title` und Vorleser.
 * `^` heisst Strg, `⇧` heisst Umschalt — die Kürzelkarte sagt das in einer
 * eigenen Zeile, und der `title` jedes Knopfes schreibt es ohnehin aus.
 */
/**
 * Die drei Spurhöhen.
 *
 * Drei Werte und kein Regler. Ein Regler für „wie hoch" wäre eine Zahl, die man einstellt; hier will man eine Absicht
 * ausdrücken — „alles sehen" oder „genau hinsehen".
 */
export const SPUR_HOEHEN = [
  { schluessel: 'hoeheKompakt', px: 36, wort: 'kompakt', zeichen: '≡' },
  { schluessel: 'hoeheNormal', px: 110, wort: 'normal', zeichen: '☰' },
  { schluessel: 'hoeheGross', px: 170, wort: 'gross', zeichen: '▤' },
];

/**
 * Die Bilder der drei Spurhöhen, nach dem Schlüssel der Tabelle `SPUR_HOEHEN`.
 */
const SPUR_HOEHEN_BILD = { hoeheKompakt: 'kompakt', hoeheNormal: 'normal', hoeheGross: 'gross' };

/**
 * Die Gruppen in der Reihenfolge des Bandes. Je Knopf:
 *
 * - `symbol` ist das Bild (aus `symbole.js`), `zeichen` der Text, wo ein Wort das Bild ersetzt (Wirkbereich des Teilens),
 * - `wort` das eine Wort der Hauptbefehle (das Stilblatt zeigt es erst ab genug Breite),
 * - `taste` der Tastenschild im Knopf (`^` heisst Strg, `⇧` Umschalt; die Kürzelkarte sagt es in einer eigenen Zeile),
 * - `hinweis` dieselbe Taste ausgeschrieben für Vorleser und Fußzeile.
 *
 * Das Gewicht liegt auf der Reihenfolge: erst teilen, dann wegnehmen, dann ablegen, markieren, Tempo, Verlauf — und
 * ganz rechts, was die Ansicht betrifft (die Spurhöhen).
 */
const GRUPPEN = [
  {
    // Der Abspielkopf steht in der Kopfleiste: „Anfang“ vor dem Abspielen-Knopf, „Schleife“ hinter dem
    // Stopp-Knopf. Dieselben Befehle wie ihre Tasten (Pos1 und L).
    name: 'Abspielkopf',
    ort: 'transport',
    knoepfe: [
      {
        schluessel: 'anfang',
        platz: 'vor',
        symbol: 'anfang',
        groesse: 15,
        taste: 'Pos1',
        hinweis: 'Pos1',
        name: 'Zum Anfang springen',
        grund: () => null,
      },
      {
        schluessel: 'schleife',
        platz: 'nach',
        symbol: 'schleife',
        groesse: 15,
        taste: 'L',
        hinweis: 'L',
        name: 'Schleife über die Auswahl an und aus',
        grund: (z) => (z.kopfGeladen
          ? null
          : 'Keine Schleife ohne Fläche im Abspielkopf — erst die Leertaste'),
      },
    ],
  },
  {
    name: 'Teilen',
    knoepfe: [
      // Der Wirkbereich des Teilens steht vor den Knöpfen, die ihn benutzen: „Auswahl / Spur / Alle“. So sind die
      // Ziele eines Schnitts vor dem Auslösen zu sehen.
      {
        schluessel: 'teilWirkungAuswahl',
        zeichen: 'Auswahl',
        taste: '',
        hinweis: 'kein Kürzel',
        name: 'Teilen wirkt auf die gewählten Clips an der Stelle',
        an: (z) => z.teilWirkung === 'auswahl',
        grund: () => null,
      },
      {
        schluessel: 'teilWirkungSpur',
        zeichen: 'Spur',
        taste: '',
        hinweis: 'kein Kürzel',
        name: 'Teilen wirkt auf alle Clips der Spur der Marke an der Stelle',
        an: (z) => z.teilWirkung === 'spur',
        grund: () => null,
      },
      {
        schluessel: 'teilWirkungAlle',
        zeichen: 'Alle',
        taste: '',
        hinweis: 'kein Kürzel',
        name: 'Teilen wirkt auf alle Clips aller Spuren an der Stelle',
        an: (z) => z.teilWirkung === 'alle',
        grund: () => null,
      },
      {
        schluessel: 'teilenMarke',
        id: 'schnitt-teilen',
        sperrt: true,
        trenner: true,
        symbol: 'teilen',
        wort: 'Teilen',
        wortImmer: true,
        taste: 'T',
        hinweis: 'T',
        name: 'An der Einfügestelle teilen — ohne Auswahl nur auf der Zielspur',
        grund: (z) => (z.marke === null
          ? 'Keine Einfügestelle — erst in eine Spur oder ins Lineal klicken'
          : (z.markePlan?.klage ?? null)),
        // „2 Clips auf 2 Spuren, 1 gewählter liegt nicht an der Stelle“ — die Zahl der Ziele, bevor man drückt.
        vorschau: (z) => z.markePlan?.text ?? null,
      },
      {
        schluessel: 'teilenKopf',
        symbol: 'teilenkopf',
        taste: 'S',
        hinweis: 'S',
        name: 'An der Einfügestelle teilen — ohne Auswahl alle Spuren darunter',
        // Grund und Vorschau lesen denselben Plan wie der Schnitt — und der Kopf läuft: Die Anzeige ist der Stand
        // dieses Augenblicks, der Schnitt rechnet beim Auslösen frisch. Der Knopf ist offen, sobald jemand eine
        // Stelle gesetzt hat — auch ohne Fläche in der Engine.
        grund: (z) => (z.marke === null
          ? 'Keine Einfügestelle — erst in eine Spur oder ins Lineal klicken'
          : (z.kopfPlan?.klage ?? null)),
        vorschau: (z) => z.kopfPlan?.text ?? null,
      },
      {
        schluessel: 'schnittHoeren',
        symbol: 'kopfhoerer',
        taste: 'H',
        hinweis: 'H',
        name: 'Den letzten Schnitt hören — seine Naht, eine Viertelsekunde davor und danach',
        grund: (z) => (z.letzterSchnitt ? null : 'Kein Schnitt zum Anhören — erst mit S oder T teilen'),
      },
    ],
  },
  {
    name: 'Löschen',
    knoepfe: [
      {
        schluessel: 'loeschen',
        id: 'schnitt-loeschen',
        sperrt: true,
        symbol: 'weg',
        wort: 'Löschen',
        taste: 'Entf',
        hinweis: 'Entf',
        name: 'Die gewählten Clips wegnehmen',
        // Mit Zeitbereich meint der Knopf ihn — wie Entf: der Bereich wird geleert, die Zeit bleibt.
        nameMitZeitbereich: 'Den Zeitbereich leeren — die Zeit bleibt',
        grund: (z) => (z.auswahl || z.zeitbereich ? null : 'Nichts gewählt — erst einen Clip anklicken'),
      },
      {
        schluessel: 'loeschenNach',
        symbol: 'nachruecken',
        taste: '⇧Entf',
        hinweis: 'Umschalt+Entf',
        name: 'Wegnehmen, die Spur rückt nach',
        // Mit Zeitbereich: seine Zeit herausnehmen, alle Spuren rücken nach. Der NAME sagt die Tat, die Vorschau nur noch
        // wie viel und ab wo.
        nameMitZeitbereich: 'Die Zeit des Bereichs herausnehmen — alle Spuren rücken nach',
        grund: (z) => (z.auswahl || z.zeitbereich ? null : 'Nichts gewählt — erst einen Clip anklicken'),
        // Was es täte, vor dem Auslösen: ein Satz hier, die Zeit und die Folgeclips im Bild (`bild`).
        vorschau: (z) => z.rippleText?.(false) ?? null,
      },
      {
        schluessel: 'loeschenAlle',
        symbol: 'nachrueckenalle',
        taste: 'Alt⇧Entf',
        hinweis: 'Alt+Umschalt+Entf',
        name: 'Wegnehmen, ALLE Spuren rücken nach',
        nameMitZeitbereich: 'Die Zeit des Bereichs herausnehmen — alle Spuren rücken nach',
        grund: (z) => (z.auswahl || z.zeitbereich ? null : 'Nichts gewählt — erst einen Clip anklicken'),
        vorschau: (z) => z.rippleText?.(true) ?? null,
      },
    ],
  },
  {
    name: 'Ablage',
    knoepfe: [
      {
        schluessel: 'kopieren',
        symbol: 'kopie',
        wort: 'Kopieren',
        taste: '^C',
        hinweis: 'Strg+C',
        name: 'Die gewählten Clips kopieren',
        nameMitZeitbereich: 'Den Zeitbereich kopieren — sein Inhalt auf allen Spuren',
        // Mit Zeitbereich: sein Inhalt auf allen Spuren.
        grund: (z) => (z.auswahl || z.zeitbereich ? null : 'Nichts gewählt — erst einen Clip anklicken'),
      },
      {
        schluessel: 'einfuegen',
        symbol: 'einfuegen',
        wort: 'Einfügen',
        taste: '^V',
        hinweis: 'Strg+V',
        name: 'Einfügen: Spur unter dem Zeiger, Takt am Abspielkopf',
        grund: (z) => (z.ablage ? null : 'Nichts in der Ablage — erst kopieren'),
      },
      {
        schluessel: 'verdoppeln',
        symbol: 'doppeln',
        wort: 'Doppeln',
        taste: '^D',
        hinweis: 'Strg+D',
        name: 'Die Auswahl direkt hinter sich selbst verdoppeln',
        grund: (z) => (z.auswahl ? null : 'Nichts gewählt — erst einen Clip anklicken'),
      },
      {
        schluessel: 'verbinden',
        symbol: 'verbinden',
        taste: '^J',
        hinweis: 'Strg+J',
        name: 'Die gewählten Clips zu einem verbinden',
        grund: (z) => z.verbindenKlage,
      },
    ],
  },
  {
    name: 'Marken und Regionen',
    knoepfe: [
      {
        schluessel: 'markeSetzen',
        symbol: 'marke',
        taste: 'M',
        hinweis: 'M',
        name: 'Marke am Kopf setzen — noch einmal benennt sie',
        grund: (z) => (z.stelle
          ? null
          : 'Keine Stelle — erst abspielen oder in eine Spur klicken'),
      },
      {
        schluessel: 'markeWeg',
        symbol: 'markeweg',
        taste: '⇧M',
        hinweis: 'Umschalt+M',
        name: 'Die Marke am Kopf wegnehmen',
        grund: (z) => {
          if (!z.stelle) return 'Keine Stelle — erst abspielen oder in eine Spur klicken';
          return z.marken ? null : 'Auf der Fläche steht keine Marke';
        },
      },
      {
        schluessel: 'regionAuswahl',
        symbol: 'region',
        taste: 'R',
        hinweis: 'R',
        name: 'Region über die gewählten Clips',
        grund: (z) => (z.auswahl
          ? null
          : 'Erst Clips wählen — R legt die Region über die Auswahl'),
      },
      {
        schluessel: 'regionMarken',
        symbol: 'regionmarken',
        taste: '⇧R',
        hinweis: 'Umschalt+R',
        name: 'Region zwischen den Marken um die Einfügestelle',
        grund: (z) => (z.marken >= 2
          ? null
          : 'Dafür braucht es eine Marke vor und eine nach der Einfügestelle'),
      },
    ],
  },
  {
    name: 'Tempo',
    knoepfe: [
      {
        schluessel: 'warp',
        symbol: 'warp',
        taste: 'W',
        hinweis: 'W',
        name: 'Tempo des gewählten Clips auf das Projekt angleichen',
        grund: (z) => z.warpKlage,
      },
    ],
  },
  {
    name: 'Verlauf',
    knoepfe: [
      {
        schluessel: 'rueckgaengig',
        symbol: 'zurueck',
        taste: '^Z',
        hinweis: 'Strg+Z',
        name: 'Rückgängig',
        grund: (z) => (z.verlauf ? null : 'Nichts rückgängig zu machen'),
        // Der Name des Schrittes, den der Knopf zurücknähme, und sein Stand: „3 Clips verschoben · gesichert“. Er steht im
        // Namen für den Vorleser und beim Überfahren in der Fußzeile; der Stand („gesichert“/„ausstehend“) zusätzlich als Punkt am
        // Knopf (`data-stand`, siehe `zeigeBand`).
        vorschau: (z) => (z.verlaufName ? `${z.verlaufName} · ${z.verlaufStand}` : null),
      },
      {
        schluessel: 'wiederholen',
        symbol: 'vor',
        taste: '^Y',
        hinweis: 'Strg+Y',
        name: 'Wiederholen',
        grund: (z) => (z.zukunft ? null : 'Nichts zu wiederholen'),
        vorschau: (z) => (z.zukunftName || null),
      },
    ],
  },
  {
    // Die Spurhöhen stehen am Ende der Werkzeuge: Sie betreffen die Ansicht, nicht das Schneiden.
    name: 'Spurhöhe',
    knoepfe: SPUR_HOEHEN.map((h) => ({
      schluessel: h.schluessel,
      symbol: SPUR_HOEHEN_BILD[h.schluessel],
      taste: '',
      hinweis: 'kein Kürzel',
      name: `Alle Spuren ${h.wort} (${h.px} px), noch einmal: Fläche füllen`,
      // Kein Grund, ihn zu sperren: Spuren gibt es immer.
      grund: () => null,
    })),
  },
  {
    name: 'Ansicht',
    // Zoom steht an der Zeitachse, nicht im Band: in der Ecke links über dem Lineal, dort, wo man die Zeit liest. Dieselben vier Knöpfe aus
    // derselben Tabelle — nur der Ort ist ein anderer; `zeigeBand` und die Hinweise in der Fußzeile kennen ihn nicht.
    ort: 'zeitachse',
    knoepfe: [
      {
        schluessel: 'zoomRaus',
        symbol: 'minus',
        groesse: 14,
        taste: '',
        hinweis: 'Strg+Rad',
        name: 'Herauszoomen',
        grund: (z) => (z.zoomRaus ? null : 'Weiter heraus geht es nicht'),
      },
      {
        schluessel: 'zoomRein',
        symbol: 'plus',
        groesse: 14,
        taste: '',
        hinweis: 'Strg+Rad',
        name: 'Hineinzoomen',
        grund: (z) => (z.zoomRein ? null : 'Weiter hinein geht es nicht'),
      },
      {
        schluessel: 'zoomAuswahl',
        symbol: 'zoomauswahl',
        groesse: 14,
        taste: '⇧Z',
        hinweis: 'Umschalt+Z',
        name: 'Zoom auf die Auswahl — ohne Auswahl auf alles',
        grund: (z) => (z.clips || z.auswahl ? null : 'Die Fläche ist leer'),
        // Der Weg für kurze Clips steht am Knopf: Ist ein gewählter Clip zu schmal zum Anfassen, sagt der Knopf es — im Namen für den Vorleser,
        // beim Überfahren in der Fußzeile und als Rand (`data-empfohlen`).
        vorschau: (z) => (z.kurzBreitePx
          ? `der gewählte Clip ist nur ${z.kurzBreitePx} px breit — so wird er groß, und seine Griffe sind anfassbar`
          : null),
        empfohlen: (z) => z.kurzBreitePx > 0,
      },
      {
        schluessel: 'zoomMarke',
        symbol: 'zoommarke',
        groesse: 14,
        taste: 'Z',
        hinweis: 'Z',
        name: 'Nahansicht auf die Einfügestelle — ein Schlag füllt das Fenster',
        grund: (z) => (z.marke === null ? 'Keine Einfügestelle — erst in eine Spur oder ins Lineal klicken' : null),
      },
    ],
  },
];

/** Die Haken aus `schnitt.js` — `zustand`, `rufe` und `melde`. */
let haken = null;

/**
 * Hält das Feld einer offenen Klappe im Bild.
 *
 * Das Feld liegt rechtsbündig am Griff (`.schnitt-band-klappe-feld`, `right: 0`). Ragt das Feld heraus, wird es an den rechten
 * Bildrand gesetzt.
 */
function klappeInsBild(klappe) {
  const feld = klappe.querySelector(':scope > .schnitt-band-klappe-feld');
  if (!feld) return;
  const scrollTop = feld.scrollTop;
  const scrollLeft = feld.scrollLeft;
  feld.style.left = '';
  feld.style.right = '';
  feld.style.top = '';
  feld.style.bottom = '';
  feld.style.position = '';
  feld.style.width = '';
  feld.style.maxHeight = '';
  feld.style.overflow = '';
  if (!klappe.open) return;
  const rand = 8;
  const kopf = document.querySelector('.schnitt-spur-kopf');
  const grenze = Math.max(rand, kopf ? Math.ceil(kopf.getBoundingClientRect().right) + rand : 0);
  const natuerlich = feld.getBoundingClientRect();
  if (natuerlich.left < grenze) {
    // Der Spurkopf gewinnt gegen den rechten Bildrand. Ein Knopf unter dem Spurkopf ist weg, ein Feld, das ein Stück über den Rand ragt, hat
    // seine Knöpfe noch.
    const ziel = Math.max(grenze, document.documentElement.clientWidth - natuerlich.width - rand);
    feld.style.right = 'auto';
    feld.style.left = `${ziel - klappe.getBoundingClientRect().left}px`;
    schmalerWennEsPasst(feld, document.documentElement.clientWidth - ziel - rand);
  }
  weichtDemClipAus(feld);
  // Der normale Anker braucht dieselbe Hoehengrenze wie der seitliche Ausweichplatz.
  // Der Inhalt rollt im Werkzeug, statt Knopfe hinter die untere Fensterkante zu legen.
  const lage = feld.getBoundingClientRect();
  const hoehe = document.documentElement.clientHeight;
  if (lage.top >= rand && lage.bottom <= hoehe - rand) {
    feld.scrollTop = scrollTop;
    feld.scrollLeft = scrollLeft;
    return;
  }
  let platz;
  if (feld.style.position === 'fixed' && feld.style.bottom && feld.style.bottom !== 'auto') {
    platz = hoehe - Number.parseFloat(feld.style.bottom) - rand;
  } else {
    const oben = Math.max(rand, Math.min(Math.ceil(lage.top), Math.max(rand, hoehe - rand - 96)));
    if (Math.abs(oben - lage.top) > 0.5) {
      feld.style.position = 'fixed';
      feld.style.left = lage.left + 'px';
      feld.style.right = 'auto';
      feld.style.top = oben + 'px';
      feld.style.bottom = 'auto';
    }
    platz = hoehe - oben - rand;
  }
  feld.style.maxHeight = Math.max(0, Math.floor(platz)) + 'px';
  feld.style.overflow = 'auto';
  feld.scrollTop = scrollTop;
  feld.scrollLeft = scrollLeft;
}

/**
 * Ragt das Feld über den rechten Bildrand, wird ein schmaleres versucht — und nur behalten, wenn es dabei weder höher wird noch seinen
 * Inhalt seitlich sprengt.
 */
function schmalerWennEsPasst(feld, platz) {
  const jetzt = feld.getBoundingClientRect();
  if (platz < 160 || jetzt.width <= platz + 0.5) return;
  feld.style.width = `${Math.floor(platz)}px`;
  const danach = feld.getBoundingClientRect();
  if (danach.height > jetzt.height + 0.5 || feld.scrollWidth > feld.clientWidth + 1) feld.style.width = '';
}

/**
 * Das Feld hält sichtbare Clips für die nächste Auswahl frei.
 *
 * Die Klappe „Slices“ wirkt auf den gewählten Clip — „Naht“ und „Crossfade“ auf die Naht an seinem Anfang. Deckt auch dieser Platz einen
 * sichtbaren Clip, versucht die Klappe den freien Bereich links neben allen sichtbaren Clips.
 */
function weichtDemClipAus(feld) {
  const clips = [...document.querySelectorAll('.schnitt-clip')]
    .map((k) => k.getBoundingClientRect())
    .filter((r) => r.width > 0 && r.height > 0 && r.bottom > 0
      && r.top < window.innerHeight && r.right > 0
      && r.left < document.documentElement.clientWidth);
  // Ohne den Haken „In der Nahansicht“ gibt es das Bild nicht, und es ändert sich kein Pixel.
  const bild = feld.closest('#schnitt-spektrum') ? document.getElementById('schnitt-spektrum-bild') : null;
  if (bild && !bild.hidden) {
    const r = bild.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) clips.push(r);
  }
  if (!clips.length) return;
  const deckt = (f) => clips.some((g) => g.left < f.right && g.right > f.left && g.top < f.bottom && g.bottom > f.top);
  const hier = feld.getBoundingClientRect();
  if (!deckt(hier)) return;
  const vorher = { left: feld.style.left, right: feld.style.right, width: feld.style.width };
  const master = document.querySelector('.schnitt-master');
  const unten = master ? master.getBoundingClientRect().top : window.innerHeight;
  feld.style.position = 'fixed';
  feld.style.right = 'auto';
  feld.style.left = `${hier.left}px`;
  feld.style.top = 'auto';
  feld.style.bottom = `${Math.max(8, window.innerHeight - unten + 6)}px`;
  if (deckt(feld.getBoundingClientRect())) {
    // Sind beide vertikalen Plätze belegt, gehört der freie Bereich links
    // neben der Auswahl den Werkzeugen. Die Klappe bleibt über den Köpfen
    // bedienbar; ein zu hoher Inhalt rollt im eigenen, begrenzten Feld.
    const koerper = document.querySelector('.schnitt-koerper');
    const oben = Math.max(8, koerper ? koerper.getBoundingClientRect().top + 4 : 8);
    const platz = Math.min(hier.width, ...clips.map((g) => g.left - 16), document.documentElement.clientWidth - 16);
    const hoehe = unten - oben - 8;
    if (platz >= 160 && hoehe >= 96) {
      feld.style.left = '8px';
      feld.style.top = `${Math.ceil(oben)}px`;
      feld.style.bottom = 'auto';
      feld.style.width = `${Math.floor(platz)}px`;
      feld.style.maxHeight = `${Math.floor(hoehe)}px`;
      feld.style.overflow = 'auto';
      const seitlich = feld.getBoundingClientRect();
      if (!deckt(seitlich) && feld.scrollWidth <= feld.clientWidth + 1
          && seitlich.bottom <= unten - 4) return;
    }
    // Kein freier Platz: den bisherigen Anker vollständig wiederherstellen.
    feld.style.position = '';
    feld.style.top = '';
    feld.style.bottom = '';
    feld.style.left = vorher.left;
    feld.style.right = vorher.right;
    feld.style.width = vorher.width;
    feld.style.maxHeight = '';
    feld.style.overflow = '';
  }
}

/**
 * Holt jede offene Klappe wieder ins Bild — auch wenn sich das Band umgelegt hat, ohne dass jemand die Klappe anfasste — und aus
 * dem Weg des gewählten Clips.
 */
export function klappenInsBild() {
  const band = document.getElementById('schnitt-band');
  if (!band) return;
  for (const k of band.querySelectorAll('.schnitt-band-klappe[open]')) klappeInsBild(k);
}

const gebaut = [];

/**
 * Baut das Band und hängt es zwischen Transport und Rastenleiste ein.
 *
 * @param {{
 *   zustand: () => object,
 *   rufe: Record<string, () => void>,
 *   melde: (text: string) => void,
 *   tastenhinweis: (text: string|null) => void
 * }} h
 */
export function ruesteBand(h) {
  haken = h;
  const band = document.getElementById('schnitt-band');
  // Die Gruppen des Bandes stehen vor der ersten Klappe (Abschnitte).
  const vor = document.getElementById('schnitt-abschnitte');
  if (!band || !vor) return;
  gebaut.length = 0;

  // Ein umgelegtes Band kann einen anderen Knopf unter den ruhenden Zeiger schieben. Das ist
  // kein neuer Bedienweg.
  let zeiger = null;
  const merkeZeiger = (e) => {
    if (Number.isFinite(e.clientX) && Number.isFinite(e.clientY)) {
      zeiger = { x: e.clientX, y: e.clientY };
    }
  };
  // Auch Bewegung ausserhalb der Knoepfe zaehlt. Die Fangphase beim Druck
  // merkt den Klickpunkt vor Fokus und Aktion, auch ohne vorheriges move.
  window.addEventListener('pointermove', merkeZeiger);
  window.addEventListener('pointerdown', merkeZeiger, true);

  for (const gruppe of GRUPPEN) {
    // Die Gruppen des Abspielkopfes bauen keinen Rahmen: Ihre Knöpfe stehen einzeln in der Transportgruppe der Kopfleiste.
    const imTransport = gruppe.ort === 'transport';
    const kasten = imTransport ? null : document.createElement('div');
    if (kasten) {
      kasten.className = 'ansicht schnitt-band-gruppe';
      kasten.setAttribute('role', 'group');
      kasten.setAttribute('aria-label', gruppe.name);
    }
    for (const eintrag of gruppe.knoepfe) {
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'ansicht-knopf schnitt-band-knopf';
      if (eintrag.id) knopf.id = eintrag.id;
      knopf.dataset.band = eintrag.schluessel;
      // Ein Trenner vor dem Knopf (CSS): Teilen und Wirkbereich sind zwei Dinge in einer Gruppe.
      if (eintrag.trenner) knopf.dataset.trenner = 'vor';

      // Das Bild, und wo keins ist, das Wort. Der Name des Knopfes steht im `aria-label` (`zeigeBand`).
      const zeichen = document.createElement('span');
      zeichen.className = 'schnitt-band-zeichen';
      // `aria-hidden`: Das Bild sagt einem Vorleser nichts, was nicht schon
      // im `aria-label` des Knopfes steht — und „Nordost-Südwest-Pfeil"
      // wäre schlimmer als nichts.
      zeichen.setAttribute('aria-hidden', 'true');
      if (eintrag.symbol) zeichen.append(symbol(eintrag.symbol, eintrag.groesse ?? 16));
      else zeichen.textContent = eintrag.zeichen;
      knopf.append(zeichen);

      // Ein Wort für die Hauptbefehle. Das Stilblatt zeigt es nur, wo die Zeile breit genug ist; sonst trägt das Bild allein.
      if (eintrag.wort) {
        const wort = document.createElement('span');
        wort.className = eintrag.wortImmer ? 'schnitt-band-wort schnitt-band-wort-immer' : 'schnitt-band-wort';
        wort.setAttribute('aria-hidden', 'true');
        wort.textContent = eintrag.wort;
        knopf.append(wort);
      }

      // Die Taste als Schild (`<kbd>`), nicht hochgestellt in 9 px.
      if (eintrag.taste) {
        const taste = document.createElement('kbd');
        taste.className = 'schnitt-band-taste';
        taste.setAttribute('aria-hidden', 'true');
        taste.textContent = eintrag.taste;
        knopf.append(taste);
      }

      // Der Klick ruft, was die Taste ruft — immer. Steht ein Grund im Weg, wird er
      // zuerst in die Standzeile geschrieben; die gerufene Funktion überschreibt ihn
      // danach oft mit ihrer eigenen, genaueren Absage, und schweigt sie, bleibt er
      // stehen.
      knopf.addEventListener('click', () => {
        const z = haken.zustand();
        const grund = eintrag.grund ? eintrag.grund(z) : null;
        if (grund) haken.melde(grund);
        const ruf = haken.rufe[eintrag.schluessel];
        if (ruf) ruf();
      });

      // Der Tastenhinweis in der Standzeile — beim Ueberfahren und beim Tabben, weil
      // sonst nur die Maus ihn faende.
      const sagen = () => {
        const z = haken.zustand();
        const grund = eintrag.grund ? eintrag.grund(z) : null;
        // Was der Knopf jetzt täte, bevor man ihn drückt: Die Vorschau kommt aus
        // derselben Zielfunktion wie der Schnitt, „2 Clips auf 2 Spuren".
        const vorschau = !grund && eintrag.vorschau ? eintrag.vorschau(z) : null;
        haken.tastenhinweis?.(grund
          || `${nameJetzt(eintrag, z)} (${eintrag.hinweis})${vorschau ? ` — ${vorschau}` : ''}`);
        // Ohne Grund (es ist etwas gewählt) und nur, wo `schnitt.js` ein Bild kennt.
        if (!grund) haken.bild?.(eintrag.schluessel, true);
      };
      const schweigen = () => {
        haken.tastenhinweis?.(null);
        haken.bild?.(eintrag.schluessel, false);
      };
      const sagenBeiBewegung = (e) => {
        if (!Number.isFinite(e.clientX) || !Number.isFinite(e.clientY)) return;
        if (zeiger && zeiger.x === e.clientX && zeiger.y === e.clientY) return;
        merkeZeiger(e);
        sagen();
      };
      // Grenzereignisse allein belegen keine Bewegung, auch bei neuen DPR-Koordinaten.
      knopf.addEventListener('pointermove', sagenBeiBewegung);
      knopf.addEventListener('focus', sagen);
      knopf.addEventListener('pointerleave', schweigen);
      knopf.addEventListener('blur', schweigen);

      if (kasten) kasten.append(knopf);
      else {
        // Der Abspielkopf: „Anfang“ vor dem Abspielen-Knopf, „Schleife“ hinter dem Stopp-Knopf.
        const play = document.getElementById('schnitt-play');
        const stopp = document.getElementById('schnitt-stopp');
        if (eintrag.platz === 'vor' && play) play.before(knopf);
        else if (stopp) stopp.after(knopf);
        else band.insertBefore(knopf, vor);
      }
      gebaut.push({ eintrag, knopf });
    }
    if (!kasten) continue;
    // Eine Gruppe mit `ort: 'zeitachse'` steht in der Ecke der Zeitachse; fehlt das Fach, bleibt sie im Band.
    const ecke = gruppe.ort === 'zeitachse' ? document.getElementById('schnitt-zeitachse-zoom') : null;
    if (ecke) ecke.append(kasten);
    else band.insertBefore(kasten, vor);
  }
  // `toggle` steigt nicht auf, wird aber in der Fangphase am Band gesehen — ein
  // Hörer für alle Klappen (Abschnitte, Slices, Pegel, …) statt je einer.
  band.addEventListener('toggle', (e) => {
    if (e.target instanceof HTMLDetailsElement) {
      const klappe = e.target.closest('.schnitt-band-klappe');
      if (klappe) klappeInsBild(klappe);
    }
  }, true);
  window.addEventListener('resize', () => {
    for (const k of band.querySelectorAll('.schnitt-band-klappe[open]')) klappeInsBild(k);
  });
  // Der Transport ändert seine Breite, sobald die Zeit darin steht (erstes Abspielen) — und mit ihm, wo die Klappen stehen.
  const transport = document.querySelector('.schnitt-transport');
  if (transport && typeof ResizeObserver === 'function') new ResizeObserver(() => klappenInsBild()).observe(transport);
  // Die Bilder im statischen Markup (`data-sym`): der Abspielkopf, der Weg ins Pult, die Knöpfe der Abschnitte-Klappe.
  fuelleSymbole(document);
  griffeBebildern();
  ruesteFlaechen();
  ruesteZurueck();
  // Reicht die Zeile nicht, gehen die letzten Gruppen hinter „Mehr“ (nach den Symbolen: Die Breite der Knöpfe steht erst jetzt fest).
  ruesteUeberlauf(band, vor);
  zeigeBand();
}

/**
 * Die Griffe rechts im Band tragen das Bild ihres Inspektor-Abschnitts: Abschnitte, Slices, Pegel, Spektrum, Stems und das
 * Deckband.
 *
 * Das Wort wird zum Baustein der Hauptbefehle (`.schnitt-band-wort`): sichtbar ab 1480 px und nicht im Kompaktmodus, darunter
 * trägt das Bild allein — der Name steht dann in `aria-label` (unverändert) und `title`. Bei 1366 px kosteten die sechs Wörter
 * rund 320 px, die Löschen und Ablage im Band brauchen.
 */
const GRIFF_BILDER = [
  ['schnitt-abschnitte-griff', 'abschnitt'],
  ['schnitt-slices-griff', 'slices'],
  ['schnitt-pegel-griff', 'fader'],
  ['schnitt-spektrum-griff', 'spektrum'],
  ['schnitt-stems-griff', 'stems'],
  ['schnitt-umkehr-griff', 'umkehren'],
  ['schnitt-stimme-griff', 'stimme'],
  ['schnitt-vergleich-knopf', 'vergleich'],
  ['schnitt-rolle-knopf', 'klaviatur'],
  ['schnitt-decks-knopf', 'decks'],
];

function griffeBebildern() {
  for (const [id, name] of GRIFF_BILDER) {
    const griff = document.getElementById(id);
    if (!griff || griff.querySelector(':scope > svg.sym')) continue;
    const text = griff.textContent.trim();
    if (text) {
      const wort = document.createElement('span');
      wort.className = 'schnitt-band-wort';
      wort.setAttribute('aria-hidden', 'true');
      wort.textContent = text;
      griff.replaceChildren(wort);
      griff.title = text;
    }
    griff.dataset.sym = name;
    griff.classList.add('schnitt-band-griff-bild');
    griff.prepend(symbol(name, 16));
  }
}

/**
 * Vergleich und Piano-Roll haben ihren Schalter im Band. Den Zustand sagt `aria-expanded`, und er folgt der Klappe selbst —
 * wer sie über ihre Kopfzeile, die Einstellungsseite oder den Speicher öffnet, sieht es am Knopf.
 */
function ruesteFlaechen() {
  for (const [knopfId, klappeId] of [['schnitt-vergleich-knopf', 'schnitt-vergleich'], ['schnitt-rolle-knopf', 'piano-roll']]) {
    const knopf = document.getElementById(knopfId);
    const klappe = document.getElementById(klappeId);
    if (!knopf || !klappe) continue;
    const zeige = () => knopf.setAttribute('aria-expanded', String(klappe.open));
    knopf.addEventListener('click', () => { klappe.open = !klappe.open; });
    klappe.addEventListener('toggle', zeige);
    zeige();
  }
}

/**
 * Aus dem eigenen Fenster ins Pult und ins Studio. Gibt es das Hauptfenster, kommt es nach vorn und zeigt den gewählten Ort; diese
 * Seite bleibt stehen. Sonst — ein Tab, ein Lesezeichen — gilt der Link und lädt die Seite hier.
 */
function ruesteZurueck() {
  for (const [id, ort] of [['schnitt-zurueck', 'pult'], ['schnitt-studio', 'studio']]) {
    document.getElementById(id)?.addEventListener('click', (e) => { if (bitteHauptfenster({ ort })) e.preventDefault(); });
  }
}

/**
 * Das Band ist eine Zeile hoch, und vorn kann jederzeit eine Gruppe dazukommen, die ein anderes Modul einbaut (`prepend` an
 * `#schnitt-band`: die fünf Werkzeuge, rund 420 px). Statt dass die Zeile umbricht und die Fläche darunter wegrutscht, gibt
 * sie her, was am Ende der Reihe steht: Die Gruppen wandern von hinten, eine nach der anderen, in ein Fach hinter dem Knopf
 * „Mehr“, bis die Zeile wieder in eine Reihe passt. Vorn bleibt, was man am häufigsten braucht (die fremde Gruppe, das Teilen,
 * das Löschen); die Klappen rechts bleiben, wo sie sind.
 */
/**
 * In welcher Reihenfolge die Gruppen das Band verlassen, wenn der Platz nicht reicht — die erste bleibt am längsten.
 *
 * Rückgängig ist der Knopf, den man sucht, wenn gerade etwas schiefgegangen ist — er geht als letzter. Zuerst geht, was man
 * einmal je Sitzung stellt (Spurhöhe, Tempo-Angleich), dann die Marken und Regionen, dann die Ablage (Kopieren, Einfügen,
 * Doppeln) und zuletzt vor Teilen und Verlauf das Löschen.
 */
const UEBERLAUF_RANG = ['Verlauf', 'Teilen', 'Löschen', 'Ablage', 'Marken und Regionen', 'Tempo', 'Spurhöhe'];

function ruesteUeberlauf(band, vor) {
  const beweglich = [...band.querySelectorAll(':scope > .schnitt-band-gruppe')];
  const rang = (g) => {
    const i = UEBERLAUF_RANG.indexOf(g.getAttribute('aria-label') ?? '');
    return i < 0 ? UEBERLAUF_RANG.length : i;
  };
  // Wer zuerst geht, steht hinten: nach Rang, bei gleichem Rang die hintere Gruppe des Bandes zuerst.
  const abgang = beweglich.map((g, i) => ({ g, i })).sort((a, b) => rang(a.g) - rang(b.g) || a.i - b.i).map((x) => x.g);
  // Ohne Popover-Schnittstelle (ein sehr alter Browser) gibt es kein Fach.
  if (!beweglich.length || !vor || typeof HTMLElement.prototype.showPopover !== 'function') return;

  const huelle = document.createElement('div');
  huelle.className = 'schnitt-band-mehr';
  huelle.hidden = true;
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.id = 'schnitt-band-mehr-knopf';
  knopf.className = 'ansicht-knopf schnitt-band-knopf schnitt-band-mehr-knopf';
  knopf.setAttribute('aria-label', 'Weitere Werkzeuge');
  knopf.setAttribute('aria-haspopup', 'true');
  knopf.setAttribute('aria-expanded', 'false');
  knopf.setAttribute('aria-controls', 'schnitt-band-mehr-feld');
  const bild = document.createElement('span');
  bild.className = 'schnitt-band-zeichen';
  bild.setAttribute('aria-hidden', 'true');
  bild.append(symbol('mehr', 16));
  knopf.append(bild);
  const feld = document.createElement('div');
  feld.className = 'schnitt-band-mehr-feld';
  feld.id = 'schnitt-band-mehr-feld';
  feld.setAttribute('role', 'group');
  feld.setAttribute('aria-label', 'Weitere Werkzeuge');
  // Ein Popover im Top-Layer, kein absolut gesetzter Kasten. Das Band hat `z-index: 5`, die klebende Übersicht der Fläche
  // darunter `9`.
  feld.setAttribute('popover', 'manual');
  huelle.append(knopf, feld);
  band.insertBefore(huelle, vor);

  const istOffen = () => feld.matches(':popover-open');
  const schliesse = (zumKnopf = false) => {
    if (!istOffen()) return;
    feld.hidePopover();
    knopf.setAttribute('aria-expanded', 'false');
    if (zumKnopf) knopf.focus();
  };
  // Das Fach steht unter dem Band, an der linken Kante des Knopfes — und nie über dem rechten Bildrand (Koordinaten des Fensters:
  // ein Popover liegt im Top-Layer und ist `position: fixed`).
  const oeffne = () => {
    feld.showPopover();
    knopf.setAttribute('aria-expanded', 'true');
    const rand = 8;
    const b = band.getBoundingClientRect();
    const k = knopf.getBoundingClientRect();
    feld.style.top = `${Math.round(b.bottom + 4)}px`;
    feld.style.left = '0px';
    const breit = feld.getBoundingClientRect().width;
    feld.style.left = `${Math.round(Math.max(rand, Math.min(k.left, document.documentElement.clientWidth - breit - rand)))}px`;
  };
  knopf.addEventListener('click', () => (istOffen() ? schliesse() : oeffne()));
  // Zu geht es mit Escape, mit einem Klick daneben und wenn der Fokus das Fach verlässt; ein Klick auf einen Knopf darin lässt es
  // offen (Rückgängig, Rückgängig, Rückgängig).
  document.addEventListener('pointerdown', (e) => {
    if (istOffen() && !huelle.contains(e.target)) schliesse();
  }, true);
  huelle.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !istOffen()) return;
    e.stopPropagation();
    schliesse(true);
  });
  huelle.addEventListener('focusout', (e) => {
    if (istOffen() && e.relatedTarget && !huelle.contains(e.relatedTarget)) schliesse();
  });

  // Bricht die Zeile um? Das Kind, dessen Oberkante tiefer liegt als die des ersten, ist der Beleg.
  const umgebrochen = () => {
    const sichtbar = [...band.children].filter((k) => k.getClientRects().length > 0);
    if (sichtbar.length < 2) return false;
    const oben = sichtbar[0].getBoundingClientRect().top;
    return sichtbar.some((k) => k.getBoundingClientRect().top > oben + 8);
  };

  // Zwei Beobachter, beide nicht über das ganze Band: einer für Kinder, die kommen oder gehen (die fremde Gruppe), einer für
  // `hidden` an den Kindern (die Reparatur-Klappe). Was in den Klappen und Gruppen geschieht, ändert die Zeile nicht.
  let kinder = null;
  let versteckt = null;
  const merkeKinder = () => {
    if (!versteckt) return;
    for (const k of band.children) if (k !== huelle) versteckt.observe(k, { attributes: true, attributeFilter: ['hidden'] });
  };
  const rechne = () => {
    // Ein Knopf, der den Fokus hat, verliert ihn beim Umhängen — er bekommt ihn danach zurück.
    const fokus = document.activeElement;
    const imFach = !!fokus && feld.contains(fokus);
    const hatFokus = !!fokus && fokus !== document.body && (imFach || band.contains(fokus));
    // Ein offenes Fach bleibt offen, wenn der Lauf am Ergebnis nichts ändert (ein Bildschirmfoto löst ein `resize` aus, die Schrift
    // meldet sich spät): Zu geht es nur, wenn sich wirklich etwas bewegt hat.
    const warOffen = istOffen();
    const vorher = huelle.dataset.anzahl;
    schliesse();
    griffeBebildern();
    // Alle Gruppen in der Reihenfolge des Bandes neu einhängen, nicht nur die aus dem Fach: Weil nach Rang geräumt wird,
    // kann eine mittlere Gruppe im Fach gelegen haben, und sie käme sonst hinter die letzte zurück.
    for (const g of beweglich) band.insertBefore(g, huelle);
    huelle.hidden = true;
    delete band.dataset.kompakt;
    delete band.dataset.enger;
    // Stufen vor dem Kompaktmodus: Erst gehen die Wörter der Griffe rechts (ihr Bild trägt, der Name steht im `title`), dann
    // die Tastenschilder, und erst danach die Wörter der Taten.
    if (umgebrochen()) band.dataset.enger = 'griffe';
    if (umgebrochen()) band.dataset.enger = 'tasten';
    // … dann die Wörter der Taten (das Bild trägt allein, der Name steht beim Überfahren in der Fußzeile) …
    if (umgebrochen()) band.dataset.kompakt = 'true';
    // … dann die Gruppen, nach Rang (`UEBERLAUF_RANG`): die entbehrlichste zuerst.
    let weg = 0;
    const imFachJetzt = new Set();
    while (weg < abgang.length && umgebrochen()) {
      weg += 1;
      huelle.hidden = false;
      const g = abgang[abgang.length - weg];
      imFachJetzt.add(g);
      feld.append(g);
    }
    // Die Reihenfolge im Fach ist die des Bandes.
    for (const g of beweglich) if (imFachJetzt.has(g)) feld.append(g);
    huelle.dataset.anzahl = String(weg);
    kinder?.takeRecords();
    versteckt?.takeRecords();
    merkeKinder();
    if (warOffen && !huelle.hidden && String(weg) === vorher) oeffne();
    if (hatFokus && fokus.isConnected) {
      if (fokus.getClientRects().length > 0) fokus.focus({ preventScroll: true });
      else if (imFach) knopf.focus({ preventScroll: true });
    }
  };
  let geplant = 0;
  const plane = () => {
    if (geplant) return;
    geplant = requestAnimationFrame(() => {
      geplant = 0;
      rechne();
    });
  };

  if (typeof MutationObserver === 'function') {
    kinder = new MutationObserver(plane);
    kinder.observe(band, { childList: true });
    versteckt = new MutationObserver(plane);
  }
  if (typeof ResizeObserver === 'function') new ResizeObserver(plane).observe(band);
  window.addEventListener('resize', plane);
  window.addEventListener('load', plane);
  document.fonts?.ready?.then(plane);
  rechne();
}

/**
 * Wie ein Knopf jetzt heisst: Steht ein Zeitbereich, meinen Löschen, Nachrücken und Kopieren ihn — und wer das so
 * nennt, sagt die Wahrheit. Ohne Bereich (und für jeden anderen Knopf) der Name von immer.
 */
function nameJetzt(eintrag, z) {
  return z?.zeitbereich && eintrag.nameMitZeitbereich ? eintrag.nameMitZeitbereich : eintrag.name;
}

/**
 * Setzt jeden Knopf auf den Stand der Fläche.
 *
 * Wird aus `zeichne()` und `zeigeAuswahl()` gerufen — beide laufen nach
 * jeder Änderung, und beide sind billig genug, dass ein zweiter Auslöser
 * nur eine weitere Stelle wäre, die vergessen werden kann.
 */
export function zeigeBand() {
  if (!haken || !gebaut.length) return;
  const z = haken.zustand();
  for (const { eintrag, knopf } of gebaut) {
    const grund = eintrag.grund ? eintrag.grund(z) : null;
    // Kein `title`: Der Text steht beim Ueberfahren in der Standzeile 40 px darunter,
    // wo er nichts verdeckt, und der Grund haengt am `aria-label`, damit ein Vorleser
    // ihn mitbekommt statt nur „nicht verfuegbar".
    const vorschau = !grund && eintrag.vorschau ? eintrag.vorschau(z) : null;
    const name = nameJetzt(eintrag, z);
    knopf.setAttribute('aria-label', grund
      ? `${name}, Taste ${eintrag.hinweis} — ${grund}`
      : (vorschau
        ? `${name}, Taste ${eintrag.hinweis} — ${vorschau}`
        : `${name}, Taste ${eintrag.hinweis}`));
    // Ein Wahlknopf (Wirkbereich des Teilens) zeigt, ob er gilt — `aria-pressed`
    // ist zugleich die Ansage an einen Screenreader und der Haken fürs CSS.
    if (eintrag.an) knopf.setAttribute('aria-pressed', String(!!eintrag.an(z)));
    // Ein empfohlener Knopf trägt es als Rand (`data-empfohlen`): der Weg, den die Fläche gerade nennt (zoomAuswahl bei einem kurzen Clip).
    if (eintrag.empfohlen) {
      if (eintrag.empfohlen(z)) knopf.dataset.empfohlen = 'true';
      else delete knopf.dataset.empfohlen;
    }
    // Die Sichtbarkeit hängt an `data-aus`, nicht an `[hidden]` oder
    // einer Farbe allein — das CSS macht daraus Deckkraft und Zeiger.
    if (grund) knopf.dataset.aus = 'true';
    else delete knopf.dataset.aus;
    knopf.setAttribute('aria-disabled', String(!!grund));
    if (eintrag.sperrt) knopf.disabled = !!grund;
  }
  const schleife = gebaut.find((g) => g.eintrag.schluessel === 'schleife');
  if (schleife) schleife.knopf.setAttribute('aria-pressed', String(z.schleifeAn === true));
  // Der Stand des letzten Schrittes steht am Knopf, ohne Platz zu kosten: ein Punkt an „Rückgängig“ — „ausstehend“ (die Fläche hat den
  // Schritt noch nicht bei der Engine abgelegt) oder „gesichert“. Der Name steht im Namen des Knopfes und beim Überfahren in der
  // Standzeile; ein Textfeld im Band hätte seine Höhe vom Zustand abhängig gemacht (siehe `.schnitt-band > *`).
  const zurueck = gebaut.find((g) => g.eintrag.schluessel === 'rueckgaengig');
  if (zurueck) {
    if (z.verlauf && z.verlaufStand) zurueck.knopf.dataset.stand = z.verlaufStand;
    else delete zurueck.knopf.dataset.stand;
  }
}
