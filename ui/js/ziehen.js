/**
 * Der eine Ziehgriff.
 *
 * ## Warum es ihn gibt
 *
 * Maus, Finger und Pfeiltasten gehen denselben Weg: Was sich ziehen lässt, lässt
 * sich auch mit der Tastatur bewegen.
 */

/** Wie weit eine Pfeiltaste trägt (px oder Rastereinheiten — der Aufrufer entscheidet). */
const SCHRITT = 16;

/** Dasselbe mit Umschalt: fein. Dieselbe Konvention wie im Sequenzer-Raster. */
const FEIN = 4;

/** Pfeiltasten und ihr Versatz. */
const RICHTUNGEN = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};

/**
 * Macht ein Element zum Ziehgriff — für Maus, Finger und Tastatur zugleich.
 *
 *   `laeuft` sagt, ob der Zug noch läuft. Beim letzten Aufruf eines abgebrochenen Zuges steht dort `false`.
 *
 * @param {HTMLElement} griff Das Element, an dem gezogen wird.
 * @param {object} auftrag
 * @param {() => (object | null)} auftrag.lies
 * Der Zustand, wie er jetzt ist. `null` heisst: hier gibt es nichts zu
 * ziehen, der Zug beginnt gar nicht erst. Wird genau einmal je Zug
 * gefragt (beim Druck bzw. beim Tastendruck).
 * @param {(zustand: object, dx: number, dy: number, ereignis: Event) => object}
 * auftrag.bewege
 * Wie ein Versatz wirkt. `dx`/`dy` sind Schritte, nicht Pixel — was
 * ein Schritt ist, sagt `einheit`. Bekommt den Zustand vom Zugbeginn,
 * nicht den letzten; deshalb summieren sich Rundungsfehler nicht auf. Das
 * Ereignis liegt bei, damit der Aufrufer `altKey` und Ähnliches selbst
 * auswerten kann; das Modul hat dazu keine Meinung.
 * Läuft oft — nichts Teures hier.
 * @param {(zustand: object, info: {bewegt: boolean, abgebrochen: boolean}) => void} auftrag.ablegen
 * Läuft einmal beim Loslassen. Hierhin gehört das Speichern: Während
 * des Ziehens wären das sechzig Schreibvorgänge je Sekunde.
 * `info.bewegt === false` heisst: Der Zeiger hat die Schwelle nie
 * überschritten, es war ein Klick. Wer nur etwas bewegt, kehrt dann sofort
 * zurück — ein bloßes Anfassen rastet nichts ein und speichert nichts.
 * @param {() => boolean} [auftrag.aktiv]
 * Ob gerade gezogen werden darf. Fehlt sie, ist immer erlaubt.
 * @param {string} [auftrag.nicht]
 * CSS-Selektor für Stellen, die ihren eigenen Zug haben (ein Griff im
 * Griff). Trifft er, passiert hier nichts.
 * @param {number | (() => number)} [auftrag.einheit]
 * Pixel je Schritt. Vorgabe 1 — dann sind Schritte Pixel. Eine Funktion,
 * wenn die Einheit vom Zustand abhängt (die Breite eines Kettenglieds
 * ändert sich, sobald es länger läuft).
 * @param {number} [auftrag.schritt] Weite einer Pfeiltaste, in Schritten. Vorgabe 16.
 * @param {number} [auftrag.fein] Weite mit Umschalt, in Schritten. Vorgabe 4.
 * @param {number} [auftrag.schwelle]
 * Wie viele Pixel der Zeiger sich bewegen muss, bevor es ein Zug ist
 * (euklidisch vom Druckpunkt). Vorgabe 0. Die Schnittfläche setzt 4 — die
 * Zahl, die dort schon den Auswahlrahmen vom Klick trennt.
 * @param {object} [auftrag.rollen]
 * Rollen am Rand, siehe Kopfkommentar. Fehlt es, rollt nichts.
 * @param {HTMLElement} auftrag.rollen.element Der Rollbereich (`scrollLeft`/`scrollTop`).
 * @param {(ereignis: PointerEvent) => {links: number, rechts: number, oben: number, unten: number}} auftrag.rollen.kanten
 * Die Kanten der sichtbaren Fläche in Fensterkoordinaten, je Bild gefragt
 * (ein klebender Kopf oder eine klebende Zeile gehören nicht dazu). Das
 * letzte Zeigerereignis liegt bei: Ein Zug, der ausserhalb der Fläche
 * beginnt (eine Zeile aus der Bibliothek), kann damit sagen „noch kein
 * Rand“, solange der Zeiger die Fläche nicht erreicht hat.
 * @param {(stelle: number, anfang: number, ende: number) => number} auftrag.rollen.tempo
 * Geschwindigkeit in px je Sekunde für eine Zeigerstelle zwischen zwei Kanten.
 * @param {boolean} [auftrag.rollen.waagerecht] Vorgabe wahr.
 * @param {boolean} [auftrag.rollen.senkrecht] Vorgabe wahr.
 * @returns {() => void} Meldet alle Hörer dieses Griffs ab und räumt einen
 * laufenden Zug weg — ohne `vorschau` und ohne `ablegen` zu rufen.
 */
export function ziehe(griff, auftrag) {
  const {
    lies, bewege, vorschau, ablegen,
    aktiv = () => true,
    nicht = '',
    einheit = 1,
    schritt = SCHRITT,
    fein = FEIN,
    schwelle = 0,
    rollen = null,
  } = auftrag;

  /** Pixel je Schritt, jetzt gefragt — sie kann sich zwischen zwei Zügen ändern. */
  const proSchritt = () => {
    const e = typeof einheit === 'function' ? einheit() : einheit;
    return Number.isFinite(e) && e > 0 ? e : 1;
  };

  /** Alles, was dieser Aufruf je am Griff anmeldet, hängt an diesem Signal. */
  const lebensdauer = new AbortController();

  /**
   * Der laufende Zug, oder `null` (idle).
   *
   * `zustand` ist `'armed'` bis der Weg die Schwelle erreicht, danach
   * `'dragging'`. `hoerer` ist der `AbortController` der Hörer, die nur für
   * diesen einen Zug am Dokument und am Fenster hängen.
   */
  let zug = null;

  /** Ob das Ereignis eine Stelle trifft, die sich selbst bedient. */
  const gesperrt = (e) =>
    nicht && e.target instanceof Element && e.target.closest(nicht);

  /**
   * Der gemeinsame Teil beider Ausgänge: Zug beenden, Hörer abmelden,
   * Zeiger freigeben. Gibt den Zug zurück, bevor irgendetwas Fremdes
   * läuft — `ablegen` und `vorschau` sehen dann schon `idle`.
   */
  const schliesse = () => {
    const z = zug;
    if (!z) return null;
    zug = null;
    z.hoerer.abort();
    if (z.rollBild) cancelAnimationFrame(z.rollBild);
    try {
      griff.releasePointerCapture?.(z.zeiger);
    } catch {
      // Das Capture ist schon weg (verloren, oder der Griff ist entfernt).
    }
    return z;
  };

  const rollweg = (z) => (z.roll
    ? { x: rollen.element.scrollLeft - z.roll.links, y: rollen.element.scrollTop - z.roll.oben }
    : { x: 0, y: 0 });

  /** Ruft `bewege` und `vorschau` mit dem Versatz, der jetzt gilt. */
  const wirke = (e) => {
    // Ganze Schritte, nicht Pixelbruchteile: Der Aufrufer soll nie runden
    // müssen, sonst rundet jeder anders. Bei `einheit = 1` ist das die
    // Identität und kostet nichts.
    const je = zug.proSchritt;
    const r = rollweg(zug);
    const dx = Math.round((e.clientX - zug.x + r.x) / je);
    const dy = Math.round((e.clientY - zug.y + r.y) / je);
    zug.letzter = bewege(zug.anfang, dx, dy, e);
    if (zug.roll) zug.roll.gewirkt = r;
    vorschau(zug.letzter, true, { bewegt: true, abgebrochen: false });
  };

  /**
   * Ein Bild des Rolltakts. Läuft nur, solange gezogen wird und `rollen` gesetzt
   * ist. Zwei Anlässe, neu zu rechnen: Der Zeiger steht in einer Randzone (dann
   * rollt der Bereich hier), oder der Bereich ist von woanders gerollt worden — mit
   * dem Rad, während die Maustaste gehalten wird.
   */
  const rollTakt = (zeit) => {
    if (!zug || !zug.roll) return;
    zug.rollBild = requestAnimationFrame(rollTakt);
    const e = zug.letztesEreignis;
    const vergangen = Math.min(0.05, Math.max(0, (zeit - zug.roll.zeit) / 1000));
    zug.roll.zeit = zeit;
    if (zug.zustand !== 'dragging' || !e || !griff.isConnected) return;
    const k = rollen.kanten(e);
    const vx = rollen.waagerecht === false ? 0 : rollen.tempo(e.clientX, k.links, k.rechts);
    const vy = rollen.senkrecht === false ? 0 : rollen.tempo(e.clientY, k.oben, k.unten);
    if (vx) rollen.element.scrollLeft += vx * vergangen;
    if (vy) rollen.element.scrollTop += vy * vergangen;
    // Am Anschlag rollt nichts mehr, und ohne fremdes Rollen steht der Weg —
    // dann gibt es auch nichts neu zu rechnen.
    const r = rollweg(zug);
    const alt = zug.roll.gewirkt;
    if (alt && r.x === alt.x && r.y === alt.y) return;
    wirke(e);
  };

  const abbrechen = () => {
    const z = schliesse();
    if (!z) return;
    // Auch die Rollstellung ist Teil des Ausgangszustands: Wer am Rand
    // gerollt hat und Escape drückt, steht wieder dort, wo er angefangen hat.
    if (z.roll) {
      rollen.element.scrollLeft = z.roll.links;
      rollen.element.scrollTop = z.roll.oben;
    }
    // Zurück auf den Anfang — und `ablegen` läuft nicht. Ein abgebrochener
    // Zug hinterlässt nichts, auch keinen halben Zustand im Speicher.
    vorschau(z.anfang, false, { bewegt: z.zustand === 'dragging', abgebrochen: true });
  };

  const beenden = () => {
    const z = schliesse();
    if (!z) return;
    ablegen(z.letzter, { bewegt: z.zustand === 'dragging', abgebrochen: false });
  };

  // ── Die Hörer eines Zuges — am Dokument, nicht am Griff ─────────────────

  /** Gilt das Ereignis diesem Zug? Fremde Zeiger gelten nie. */
  const meiner = (e) => zug !== null && e.pointerId === zug.zeiger;

  const beiBewegung = (e) => {
    if (!meiner(e)) return;
    if (!griff.isConnected) { abbrechen(); return; }
    const weg = Math.hypot(e.clientX - zug.x, e.clientY - zug.y);
    if (zug.zustand === 'armed') {
      // Unter der Schwelle ist es noch ein Klick: nichts bewegen, nichts zeigen.
      if (weg < schwelle) return;
      zug.zustand = 'dragging';
    }
    zug.letztesEreignis = e;
    wirke(e);
  };

  const beiLoslassen = (e) => {
    if (!meiner(e)) return;
    if (!griff.isConnected) { abbrechen(); return; }
    beenden();
  };

  const beiAbbruch = (e) => {
    if (meiner(e)) abbrechen();
  };

  // Verliert der Griff das Capture auf einem Weg, den wir nicht selbst gegangen sind
  // (ein anderes Element übernimmt, der Griff verlässt das Dokument, das
  // Betriebssystem greift ein), kommt weder `pointerup` noch `pointercancel`. Dieses
  // Ereignis ist dann das einzige Zeichen.
  const beiVerlust = (e) => {
    if (!meiner(e)) return;
    if (e.target !== griff && e.target !== document && griff.isConnected) return;
    abbrechen();
  };

  // Esc bricht ab — solange gezogen wird, und nur dann.
  //
  // Am Dokument, nicht am Griff: Während eines Zuges liegt der Tastaturfokus
  // irgendwo, nur meist nicht auf dem Griff unter der Maus.
  const beiEsc = (e) => {
    if (zug === null || e.key !== 'Escape') return;
    // Den Zug raeumen wir weg — das Escape selbst gehoert dann aber der Seite: Wer es
    // verschluckte, liess Esc nach dem ersten Clipzug nichts mehr tun.
    if (!griff.isConnected) { abbrechen(); return; }
    e.preventDefault();
    e.stopPropagation();
    abbrechen();
  };

  // Fenster und Seite: Wer den Fokus verliert oder die Seite verlässt, hat
  // keinen Zeiger mehr, der den Zug beenden könnte.
  const beiFenster = () => abbrechen();

  griff.addEventListener('pointerdown', (e) => {
    // Nur die primäre Taste beginnt etwas. Ein Rechtsklick öffnet das Menü, ein
    // Mittelklick rollt.
    if (e.button !== 0) return;
    // Ein zweiter Zeiger (zweiter Finger, Stift neben der Maus) übernimmt
    // nichts und beendet nichts: Der laufende Zug gehört seinem Zeiger.
    if (zug) return;
    if (!aktiv() || gesperrt(e)) return;
    const anfang = lies();
    if (!anfang) return;
    const hoerer = new AbortController();
    // Die Einheit wird einmal beim Zugbeginn gefragt und dann festgehalten.
    // Ein Kettenglied wird beim Ziehen breiter; würde die Einheit
    // mitwachsen, zöge man gegen die eigene Wirkung an — dieselbe
    // Rückkopplung wie beim ResizeObserver, nur eine Ebene tiefer.
    zug = {
      zustand: 'armed',
      x: e.clientX, y: e.clientY, zeiger: e.pointerId,
      anfang, letzter: anfang, proSchritt: proSchritt(), hoerer,
      letztesEreignis: null,
      // Die Rollstellung beim Zugbeginn: der Nullpunkt des Rollwegs und der
      // Ort, an den ein Abbruch zurückführt.
      roll: rollen
        ? {
          links: rollen.element.scrollLeft, oben: rollen.element.scrollTop, zeit: performance.now(),
          // Der Rollweg, mit dem `bewege` zuletzt gerechnet hat.
          gewirkt: { x: 0, y: 0 },
        }
        : null,
      rollBild: 0,
    };
    if (zug.roll) zug.rollBild = requestAnimationFrame(rollTakt);
    try {
      griff.setPointerCapture(e.pointerId);
    } catch {
      // Ohne aktiven Zeiger (nachgestellte Ereignisse) gibt es kein Capture;
      // der Zug läuft trotzdem, die Hörer hängen ohnehin am Dokument.
    }
    // Im Modul, nicht beim Aufrufer: Sonst markiert der Browser beim Ziehen
    // Text, und dreizehn Aufrufer müssten daran denken.
    e.preventDefault();
    const dokument = { signal: hoerer.signal, capture: true };
    document.addEventListener('pointermove', beiBewegung, dokument);
    document.addEventListener('pointerup', beiLoslassen, dokument);
    document.addEventListener('pointercancel', beiAbbruch, dokument);
    document.addEventListener('lostpointercapture', beiVerlust, dokument);
    document.addEventListener('keydown', beiEsc, dokument);
    window.addEventListener('blur', beiFenster, { signal: hoerer.signal });
    window.addEventListener('pagehide', beiFenster, { signal: hoerer.signal });
  }, { signal: lebensdauer.signal });

  // Derselbe Weg mit der Tastatur.
  //
  // `bewege` ist dasselbe wie oben — deshalb können Maus und Tastatur nicht
  // auseinanderlaufen.
  griff.addEventListener('keydown', (e) => {
    // Ein laufender Zeigerzug hat den Griff; ein Pfeil mischt sich nicht ein.
    if (zug) return;
    if (!aktiv() || gesperrt(e)) return;
    const richtung = RICHTUNGEN[e.key];
    if (!richtung) return;
    const jetzt = lies();
    if (!jetzt) return;

    // Der globale Crossfader liegt auch auf den Pfeiltasten. Ohne das wanderte er bei
    // jedem Schritt mit — gemessen.
    e.preventDefault();
    e.stopPropagation();

    const weite = e.shiftKey ? fein : schritt;
    const neu = bewege(jetzt, richtung[0] * weite, richtung[1] * weite, e);
    // Ein Tastendruck ist ein vollständiger Zug: Er beginnt und endet in
    // derselben Zeile. Deshalb `false` — es bleibt nichts offen.
    vorschau(neu, false, { bewegt: true, abgebrochen: false });
    ablegen(neu, { bewegt: true, abgebrochen: false });
  }, { signal: lebensdauer.signal });

  return () => {
    // Abmelden heisst aufräumen — nicht ablegen und nicht zurückstellen.
    schliesse();
    lebensdauer.abort();
  };
}
