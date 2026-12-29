import { ziehe } from './ziehen.js';
import { symbol } from './symbole.js';

// Derselbe Boden wie Command::SetLoop in server/ws.rs: zehn Millisekunden.
export const LOOP_MIN_SEKUNDEN = 0.01;

export function loopBereichFehler(von, bis, dauer) {
  if (![von, bis, dauer].every(Number.isFinite) || dauer <= 0) return 'Anfang und Ende in Sekunden eingeben.';
  if (von < 0 || bis > dauer) return 'Beide Grenzen müssen innerhalb des Tracks liegen.';
  if (bis - von < LOOP_MIN_SEKUNDEN) return 'Das Ende muss mindestens 10 ms nach dem Anfang liegen.';
  return null;
}

/** Die Werte bleiben Dateisekunden; Pitch ändert weder Feld noch Schrittweite. */
export function loopGrenzeVerschieben(bereich, kante, wert, dauer) {
  if (!bereich || !['von', 'bis'].includes(kante) || !Number.isFinite(wert)
      || loopBereichFehler(bereich.von, bereich.bis, dauer)) return null;
  return { ...bereich, [kante]: kante === 'von'
    ? Math.max(0, Math.min(bereich.bis - LOOP_MIN_SEKUNDEN - 1e-12, wert))
    : Math.min(dauer, Math.max(bereich.von + LOOP_MIN_SEKUNDEN + 1e-12, wert)) };
}

/** Entwurf, Auftrag und gemeldeter Zustand sind ausdrücklich drei Dinge. */
export class LoopBereichWahl {
  constructor() {
    this.generation = null;
    this.dauer = 0;
    this.bestaetigt = null;
    this.entwurf = { von: null, bis: null };
    this.geaendert = false;
    this.offen = null;
    this.fehler = '';
    this.rate = 0;
    this.revision = 0;
  }

  aktualisiere(deck, generation, haelt = false) {
    const neu = generation !== this.generation || !deck?.hatTrack;
    this.dauer = Number.isFinite(deck?.dauerS) ? deck.dauerS : 0;
    this.rate = Number.isFinite(deck?.trackRate) && deck.trackRate > 0 ? deck.trackRate : 0;
    this.bestaetigt = deck?.loopAn && !loopBereichFehler(deck.loopVonS, deck.loopBisS, this.dauer)
      ? { von: deck.loopVonS, bis: deck.loopBisS } : null;
    // Die ungerundeten Grenzen aus dem Callback: Quellframes, Ende exklusiv.
    this.bestaetigtFrames = this.bestaetigt && Number.isSafeInteger(deck.loopVonFrame) && Number.isSafeInteger(deck.loopBisFrame)
      ? { von: deck.loopVonFrame, bis: deck.loopBisFrame } : null;
    if (neu) {
      this.generation = generation;
      this.entwurf = this.bestaetigt ? { ...this.bestaetigt } : { von: null, bis: null };
      this.geaendert = false;
      this.offen = null;
      this.fehler = '';
      this.revision = 0;
    }
    if (this.offen) {
      const toleranz = this.rate > 0 ? 1 / this.rate + 1e-9 : 1e-6;
      const getroffen = this.offen.aus ? !deck?.loopAn
        : this.bestaetigt && ['von', 'bis'].every(k => Math.abs(this.bestaetigt[k] - this.offen[k]) <= toleranz);
      if (getroffen) {
        if (this.offen.revision === this.revision) this.geaendert = false;
        this.offen = null;
        this.fehler = '';
      }
    }
    if (!this.geaendert && !this.offen && !haelt && this.bestaetigt) this.entwurf = { ...this.bestaetigt };
    return neu;
  }

  setze(kante, wert) {
    if (!['von', 'bis'].includes(kante)) return;
    this.entwurf = { ...this.entwurf, [kante]: wert };
    this.geaendert = true;
    this.revision += 1;
    this.fehler = '';
  }

  anfordern(id, aus = false) {
    if (!Number.isSafeInteger(id) || id <= 0) return false;
    this.offen = { ...this.entwurf, id, aus, revision: this.revision };
    this.fehler = '';
    return true;
  }

  absage(id, grund) {
    if (this.offen?.id !== id) return false;
    this.offen = null;
    this.fehler = grund || 'Die Engine hat den Bereich abgewiesen.';
    return true;
  }
}

function text(el, wert) { if (el.textContent !== wert) el.textContent = wert; }
function attribut(el, name, wert) { if (el.getAttribute(name) !== wert) el.setAttribute(name, wert); }
function deaktiviere(el, wert) { if (el.disabled !== wert) el.disabled = wert; }
function sekunden(wert) { return Number.isFinite(wert) ? wert.toFixed(6) : ''; }
function zahl(feld) { return feld.value.trim() === '' ? null : feld.valueAsNumber; }
function sendeFehler(ergebnis) { return ergebnis?.grund || 'Nicht gesendet · keine Verbindung.'; }

/**
 * Prüft eine Framegrenze wie `setLoopFrames` in der Engine: ganze Frames, Ende
 * exklusiv und hinter dem Anfang, mindestens 10 ms.
 */
export function loopFrameFehler(von, bis, rate, frames) {
  if (![von, bis].every(Number.isSafeInteger) || von < 0) return 'Anfang und Ende als ganze Frames eingeben.';
  if (!(rate > 0)) return 'Die Rate der Quelle ist nicht gemeldet.';
  if (Number.isSafeInteger(frames) && bis > frames) return `Das Ende liegt hinter der Quelle (${frames} Frames).`;
  if (bis - von < Math.ceil(rate / 100)) return 'Das Ende muss mindestens 10 ms nach dem Anfang liegen.';
  return null;
}

/** Ein Knopf im Deck; erst das ausdrücklich geöffnete Dialogfeld zeigt genaue Werte. */
export class LoopBereichEditor {
  constructor({ deck, wurzel, hand, welle, setze, setzeFrames, aus, anhoeren, anhalten, glaetten }) {
    this.deck = deck;
    this.wurzel = wurzel;
    this.welle = welle;
    this.setze = setze;
    this.setzeFrames = setzeFrames;
    this.aus = aus;
    this.anhoeren = anhoeren;
    this.anhalten = anhalten;
    this.glaetten = glaetten;
    this.glaettungAn = null;
    this.glaettungOffen = null;
    this.glaettungFehler = '';
    this.hoerWunsch = null;
    this.wahl = new LoopBereichWahl();
    this.bedienbar = false;
    this.position = null;
    this.zieht = null;
    this.zugEpoche = 0;
    this.abmelden = [];
    const d = wurzel.ownerDocument;
    const knoten = (art, klasse, wort) => {
      const el = d.createElement(art);
      if (klasse) el.className = klasse;
      if (wort) el.textContent = wort;
      return el;
    };
    const knopf = (wort, aktion, label = wort) => {
      const el = knoten('button', 'knopf knopf-still', wort);
      el.type = 'button';
      el.setAttribute('aria-label', label);
      el.addEventListener('click', aktion);
      return el;
    };
    this.oeffner = knopf('Bearbeiten', () => this.oeffnen(), `Loop-Bereich für Deck ${deck.toUpperCase()} bearbeiten`);
    this.oeffner.className = 'loop-knopf loop-bereich-oeffner';
    this.oeffner.setAttribute('aria-haspopup', 'dialog');
    this.oeffner.disabled = true;
    hand?.append(this.oeffner);
    hand?.classList.add('loop-hand-mit-editor');

    this.dialog = knoten('dialog', 'loop-bereich-dialog');
    this.dialog.id = `loop-bereich-${deck}`;
    this.oeffner.setAttribute('aria-controls', this.dialog.id);
    const titel = knoten('h2', null, `Loop bearbeiten · Deck ${deck.toUpperCase()}`);
    titel.id = `${this.dialog.id}-titel`;
    this.dialog.setAttribute('aria-labelledby', titel.id);
    this.dialog.append(titel);
    this.bestaetigung = knoten('p', 'loop-bereich-bestaetigung');
    this.dialog.append(this.bestaetigung);
    this.felder = {};
    for (const [kante, wort] of [['von', 'Anfang'], ['bis', 'Ende']]) {
      const reihe = knoten('div', 'loop-bereich-grenze');
      const label = knoten('label', null, `${wort} in Sekunden`);
      const feld = knoten('input');
      feld.type = 'number';
      feld.min = '0';
      feld.step = '0.000001';
      feld.inputMode = 'decimal';
      feld.id = `${this.dialog.id}-${kante}`;
      label.htmlFor = feld.id;
      feld.addEventListener('input', () => { this.wahl.setze(kante, zahl(feld)); this.zeichne(); });
      const fein = knoten('div', 'loop-bereich-fein');
      fein.append(
        knopf('−', e => this.schritt(kante, e.shiftKey ? -0.0001 : -0.001), `${wort} um 1 ms früher; Umschalt um 0,1 ms`),
        feld,
        knopf('+', e => this.schritt(kante, e.shiftKey ? 0.0001 : 0.001), `${wort} um 1 ms später; Umschalt um 0,1 ms`),
        knopf('Hier setzen', () => {
          if (this.bedienbar && Number.isFinite(this.position)) { this.wahl.setze(kante, this.position); this.zeichne(); }
        }, `${wort} an der aktuellen Abspielposition setzen`),
      );
      reihe.append(label, fein);
      this.dialog.append(reihe);
      this.felder[kante] = feld;
    }
    this.dialog.append(knoten('p', 'loop-bereich-hilfe', '− / +: 1 ms · mit Umschalt: 0,1 ms. Erst „Anwenden“ ändert den Loop.'));
    // Genau in Frames: dieselben Grenzen ohne Rundung, Ende exklusiv. Nur im
    // ausdrücklich geöffneten Dialog — im Deck bleibt nichts zusätzlich stehen.
    if (setzeFrames) {
      const frames = knoten('fieldset', 'loop-bereich-frames');
      frames.append(knoten('legend', null, 'Genau in Frames'));
      this.framesGemeldet = knoten('p', 'loop-bereich-bestaetigung');
      frames.append(this.framesGemeldet);
      this.frameFelder = {};
      for (const [kante, wort] of [['von', 'Anfang (Frame)'], ['bis', 'Ende (Frame, exklusiv)']]) {
        const label = knoten('label', null, wort);
        const feld = knoten('input');
        feld.type = 'number';
        feld.min = '0';
        feld.step = '1';
        feld.inputMode = 'numeric';
        feld.id = `${this.dialog.id}-frame-${kante}`;
        label.htmlFor = feld.id;
        const reihe = knoten('div', 'loop-bereich-grenze');
        reihe.append(label, feld);
        frames.append(reihe);
        this.frameFelder[kante] = feld;
      }
      this.framesAnwenden = knopf('Frames anwenden', () => this.uebernehmeFrames(),
        `Loop von Deck ${deck.toUpperCase()} auf diese Frames setzen`);
      frames.append(this.framesAnwenden,
        knoten('p', 'loop-bereich-hilfe', 'Frames der Quelldatei, unabhängig von Pitch und Beatgrid. Die weiche Naht unten ist eine eigene Wahl.'));
      this.dialog.append(frames);
    }
    this.aktionen = knoten('div', 'loop-bereich-aktionen');
    this.anwenden = knopf('Anwenden', () => this.uebernehmen());
    this.hoeren = knopf('Loop anhören', () => {
      if (this.uebernehmen()) this.hoerWunsch = { ...this.wahl.offen, generation: this.wahl.generation };
    });
    this.pause = knopf('Pause', () => {
      this.hoerWunsch = null;
      this.anhalten?.(this.wahl.generation);
    }, `Wiedergabe von Deck ${deck.toUpperCase()} anhalten`);
    this.abschalten = knopf('Loop aus', () => {
      if (!this.bedienbar) return;
      this.hoerWunsch = null;
      const id = this.aus(this.wahl.generation);
      if (!this.wahl.anfordern(id, true)) this.wahl.fehler = sendeFehler(id);
      this.zeichne();
    });
    this.zurueck = knopf('Gemeldeten Bereich holen', () => {
      this.wahl.entwurf = this.wahl.bestaetigt ? { ...this.wahl.bestaetigt } : { von: null, bis: null };
      this.wahl.geaendert = false;
      this.wahl.fehler = '';
      this.zeichne();
    });
    this.aktionen.append(this.anwenden, this.hoeren, this.pause, this.abschalten, this.zurueck);
    this.dialog.append(this.aktionen);
    this.glaettung = knoten('div', 'loop-bereich-glaettung');
    if (glaetten) {
      this.glaettungKnopf = knopf('', () => {
        if (!this.bedienbar || this.glaettungAn === null || this.glaettungOffen) return;
        const sanft = !this.glaettungAn;
        const id = this.glaetten(sanft, this.wahl.generation);
        if (Number.isSafeInteger(id) && id > 0) {
          this.glaettungOffen = { id, sanft };
          this.glaettungFehler = '';
        } else this.glaettungFehler = sendeFehler(id);
        this.zeichne();
      }, 'Übergang glätten');
      this.glaettungKnopf.append(symbol('blitz', 16, d));
      this.glaettungWort = knoten('span', null, 'Übergang glätten');
      this.glaettungKnopf.append(this.glaettungWort);
      this.glaettung.append(this.glaettungKnopf,
        knoten('p', 'loop-bereich-hilfe', 'Weicher Übergang an der Loopnaht. Die Grenzen bleiben gleich; ein anderer Musikteil wird dadurch nicht derselbe Klang.'));
    }
    this.dialog.append(this.glaettung);
    this.stand = knoten('p', 'loop-bereich-stand');
    this.stand.setAttribute('role', 'status');
    const schliessen = knopf('Schließen', () => this.dialog.close());
    this.dialog.append(this.stand, schliessen);
    this.dialog.addEventListener('close', () => { if (this.oeffner.isConnected) this.oeffner.focus({ preventScroll: true }); });
    wurzel.append(this.dialog);

    if (welle) {
      this.band = knoten('div', 'loop-bereich-band');
      this.band.hidden = true;
      this.flaeche = knoten('div', 'loop-bereich-flaeche');
      this.band.append(this.flaeche);
      this.griffe = {};
      for (const [kante, wort] of [['von', 'Anfang'], ['bis', 'Ende']]) {
        const griff = knoten('div', `loop-bereich-griff loop-bereich-griff-${kante}`, kante === 'von' ? '[' : ']');
        griff.tabIndex = 0;
        griff.setAttribute('role', 'slider');
        griff.setAttribute('aria-orientation', 'horizontal');
        griff.setAttribute('aria-label', `Loop-${wort} · Deck ${deck.toUpperCase()}; Pfeile 1 ms, Umschalt 0,1 ms`);
        griff.draggable = false;
        griff.addEventListener('dragstart', e => e.preventDefault());
        griff.addEventListener('contextmenu', e => e.preventDefault());
        // Den vorhandenen Auswahlzug der Übersicht nicht zugleich starten.
        griff.addEventListener('pointerdown', e => {
          e.stopPropagation();
          if (e.button === 0) { d.defaultView?.getSelection()?.removeAllRanges(); griff.focus({ preventScroll: true }); }
        });
        this.band.append(griff);
        this.griffe[kante] = griff;
        this.abmelden.push(ziehe(griff, {
          aktiv: () => this.bedienbar && !!this.wahl.bestaetigt && !this.zieht,
          schwelle: 4,
          schritt: 1,
          fein: 0.1,
          lies: () => ({ ...this.wahl.bestaetigt, generation: this.wahl.generation, zugEpoche: this.zugEpoche,
            dauer: this.wahl.dauer, breite: welle.getBoundingClientRect().width,
            entwurf: { ...this.wahl.entwurf }, geaendert: this.wahl.geaendert }),
          bewege: (anfang, dx, dy, e) => {
            const versatz = e.type === 'keydown' ? (dx || -dy) * 0.001
              : dx / Math.max(1, anfang.breite) * anfang.dauer * (e.shiftKey ? 0.1 : 1);
            return { ...anfang, ...loopGrenzeVerschieben(anfang, kante, anfang[kante] + versatz, anfang.dauer) };
          },
          vorschau: (wert, laeuft, info) => {
            if (wert.generation !== this.wahl.generation || wert.zugEpoche !== this.zugEpoche) { this.zieht = null; return; }
            if (info.abgebrochen) {
              this.zieht = null;
              this.wahl.entwurf = wert.entwurf;
              this.wahl.geaendert = wert.geaendert;
            } else this.zieht = laeuft ? wert : null;
            this.zeichneBand(laeuft ? wert : this.wahl.bestaetigt);
          },
          ablegen: (wert, info) => {
            this.zieht = null;
            if (info.bewegt && wert.generation === this.wahl.generation && wert.zugEpoche === this.zugEpoche) {
              this.wahl.setze('von', wert.von);
              this.wahl.setze('bis', wert.bis);
              this.uebernehmen();
            }
            this.zeichne();
          },
        }));
      }
      welle.append(this.band);
    }
  }

  oeffnen() {
    if (!this.bedienbar || this.dialog.open) return;
    // showModal fokussiert selbst das erste Feld; die Anfangswerte stehen davor,
    // damit der anschließende Fokusschutz nicht ein noch leeres Feld festhält.
    for (const kante of ['von', 'bis']) this.felder[kante].value = sekunden(this.wahl.entwurf[kante]);
    if (this.frameFelder) {
      for (const kante of ['von', 'bis']) {
        this.frameFelder[kante].value = this.wahl.bestaetigtFrames ? String(this.wahl.bestaetigtFrames[kante]) : '';
      }
    }
    this.dialog.showModal();
    this.zeichne();
    this.felder.von.focus();
  }

  getrennt() {
    const meldung = 'Verbindung weg · Anfrage nicht bestätigt.';
    if (this.wahl.offen || this.hoerWunsch) {
      this.wahl.geaendert = true;
      this.wahl.fehler = meldung;
    }
    if (this.glaettungOffen) this.glaettungFehler = meldung;
    this.wahl.offen = null;
    this.hoerWunsch = null;
    this.glaettungOffen = null;
    this.zieht = null;
    // Ein noch erfasstes pointerup gehört weiterhin der alten Verbindung.
    this.zugEpoche += 1;
    this.bedienbar = false;
    this.zeichne();
  }

  aktualisiere(deck, generation, bedienbar) {
    const haelt = Object.values(this.felder).includes(this.wurzel.ownerDocument.activeElement) || !!this.zieht;
    const wechsel = this.wahl.aktualisiere(deck, generation, haelt);
    if (wechsel) {
      this.zieht = null;
      this.hoerWunsch = null;
      this.glaettungOffen = null;
      this.glaettungFehler = '';
      // Ein Zug auf den alten Track darf seine Grenzen nicht auf den neuen übertragen.
      if (this.dialog.open) this.dialog.close();
    }
    this.bedienbar = bedienbar && !!deck?.hatTrack && this.wahl.dauer >= LOOP_MIN_SEKUNDEN;
    this.position = Number.isFinite(deck?.positionS) ? deck.positionS : null;
    this.laeuft = deck?.laeuft === true;
    this.glaettungAn = typeof deck?.loopNahtSanft === 'boolean' ? deck.loopNahtSanft : null;
    if (this.glaettungOffen?.sanft === this.glaettungAn) this.glaettungOffen = null;
    if (this.hoerWunsch && !this.wahl.offen) {
      const wunsch = this.hoerWunsch;
      this.hoerWunsch = null;
      if (wunsch.generation === generation && this.wahl.bestaetigt && !this.wahl.fehler) this.anhoeren?.(this.wahl.bestaetigt.von, generation);
    }
    this.zeichne();
  }

  schritt(kante, delta) {
    if (!this.bedienbar) return;
    const wert = this.wahl.entwurf[kante];
    if (!Number.isFinite(wert)) { this.felder[kante].focus(); return; }
    this.wahl.setze(kante, Math.round((wert + delta) * 1e6) / 1e6);
    this.zeichne();
  }

  uebernehmen() {
    this.hoerWunsch = null;
    if (!this.bedienbar) return false;
    const { von, bis } = this.wahl.entwurf;
    const grund = loopBereichFehler(von, bis, this.wahl.dauer);
    if (grund) { this.wahl.fehler = grund; this.zeichne(); return false; }
    const id = this.setze(von, bis, this.wahl.generation);
    if (!this.wahl.anfordern(id)) { this.wahl.fehler = sendeFehler(id); this.zeichne(); return false; }
    this.zeichne();
    return true;
  }

  /**
   * Setzt den Loop auf ganze Quellframes. Die Bestätigung kommt wie beim Sekundenweg
   * aus dem gemeldeten Loopstand.
   */
  uebernehmeFrames() {
    this.hoerWunsch = null;
    if (!this.bedienbar || !this.frameFelder) return false;
    const von = this.frameFelder.von.value.trim() === '' ? NaN : Number(this.frameFelder.von.value);
    const bis = this.frameFelder.bis.value.trim() === '' ? NaN : Number(this.frameFelder.bis.value);
    const frames = this.wahl.rate > 0 ? Math.round(this.wahl.dauer * this.wahl.rate) : null;
    const grund = loopFrameFehler(von, bis, this.wahl.rate, frames);
    if (grund) { this.wahl.fehler = grund; this.zeichne(); return false; }
    // Der Sekundenentwurf folgt den Frames, damit die Bestätigung (eine
    // Toleranz von einem Frame) und die Sekundenfelder dasselbe zeigen.
    this.wahl.setze('von', von / this.wahl.rate);
    this.wahl.setze('bis', bis / this.wahl.rate);
    const id = this.setzeFrames(von, bis, this.wahl.generation);
    if (!this.wahl.anfordern(id)) { this.wahl.fehler = sendeFehler(id); this.zeichne(); return false; }
    this.zeichne();
    return true;
  }

  absage(id, grund) {
    if (this.glaettungOffen?.id === id) {
      this.glaettungOffen = null;
      this.glaettungFehler = grund || 'Die Engine hat die Glättung abgewiesen.';
    } else if (!this.wahl.absage(id, grund)) return;
    if (this.hoerWunsch?.id === id) this.hoerWunsch = null;
    this.zeichne();
  }

  zeichne() {
    deaktiviere(this.oeffner, !this.bedienbar);
    attribut(this.oeffner, 'data-loop-an', String(!!this.wahl.bestaetigt));
    this.zeichneBand(this.zieht || this.wahl.bestaetigt);
    // Das geschlossene Dialogfeld muss nicht bei jedem Statusbericht neu beschrieben werden.
    if (!this.dialog.open) return;
    const aktiv = this.wahl.bestaetigt;
    text(this.bestaetigung, aktiv
      ? `Gemeldet: ${sekunden(aktiv.von)} – ${sekunden(aktiv.bis)} s · ${sekunden(aktiv.bis - aktiv.von)} s lang`
      : 'Gemeldet: Loop aus. Anfang und Ende wählen, dann anwenden.');
    for (const kante of ['von', 'bis']) {
      const feld = this.felder[kante];
      const wert = sekunden(this.wahl.entwurf[kante]);
      if (this.wurzel.ownerDocument.activeElement !== feld && feld.value !== wert) feld.value = wert;
      feld.max = String(this.wahl.dauer);
      deaktiviere(feld, !this.bedienbar);
    }
    for (const el of this.dialog.querySelectorAll('.loop-bereich-fein button')) deaktiviere(el, !this.bedienbar);
    if (this.frameFelder) {
      const f = this.wahl.bestaetigtFrames;
      text(this.framesGemeldet, f
        ? `Gemeldet: Frames ${f.von} – ${f.bis} (Ende exklusiv) · ${f.bis - f.von} Frames bei ${this.wahl.rate} Hz`
        : 'Gemeldet: kein Loop. Frames eintragen, dann „Frames anwenden“.');
      for (const feld of Object.values(this.frameFelder)) deaktiviere(feld, !this.bedienbar);
      deaktiviere(this.framesAnwenden, !this.bedienbar || !(this.wahl.rate > 0));
    }
    const grund = loopBereichFehler(this.wahl.entwurf.von, this.wahl.entwurf.bis, this.wahl.dauer);
    const ungueltig = !!grund;
    deaktiviere(this.anwenden, !this.bedienbar || ungueltig);
    deaktiviere(this.hoeren, !this.bedienbar || ungueltig || !this.anhoeren);
    deaktiviere(this.pause, !this.bedienbar || !this.laeuft || !this.anhalten);
    deaktiviere(this.abschalten, !this.bedienbar || !aktiv);
    deaktiviere(this.zurueck, !this.bedienbar || !aktiv);
    if (this.glaettungKnopf) {
      deaktiviere(this.glaettungKnopf, !this.bedienbar || this.glaettungAn === null || !!this.glaettungOffen);
      attribut(this.glaettungKnopf, 'aria-pressed', String(this.glaettungAn === true));
      text(this.glaettungWort, `Übergang glätten · ${this.glaettungOffen ? 'angefragt' : this.glaettungAn === null ? 'nicht verfügbar' : this.glaettungAn ? 'an' : 'aus'}`);
    }
    text(this.stand, this.glaettungFehler || this.wahl.fehler || (this.wahl.offen
      ? 'Angefragt · wartet auf den gemeldeten Loopstand.'
      : this.wahl.geaendert ? `Entwurf · ${grund || 'noch nicht angewendet.'}` : aktiv ? 'Gemeldeter Loopstand.' : 'Noch kein Loopbereich gewählt.'));
  }

  zeichneBand(bereich) {
    if (!this.band) return;
    const schluessel = JSON.stringify([bereich?.von, bereich?.bis, this.wahl.dauer, !!this.zieht, this.bedienbar]);
    if (schluessel === this.bandSchluessel) return;
    this.bandSchluessel = schluessel;
    this.band.hidden = !bereich || !this.wahl.dauer;
    if (this.band.hidden) return;
    this.band.dataset.zieht = String(!!this.zieht);
    const links = Math.max(0, Math.min(100, bereich.von / this.wahl.dauer * 100));
    const rechts = Math.max(0, Math.min(100, bereich.bis / this.wahl.dauer * 100));
    this.flaeche.style.left = `${links}%`;
    this.flaeche.style.width = `${rechts - links}%`;
    for (const kante of ['von', 'bis']) {
      const griff = this.griffe[kante];
      // Kurze Loops belegen oft weniger als einen Pixel: beide 24px-Griffe bleiben
      // nebeneinander erreichbar. Die echten Kanten zeichnet die Fläche darunter.
      griff.style.left = kante === 'von'
        ? `clamp(12px, ${links}%, calc(100% - 36px))`
        : `clamp(36px, max(${rechts}%, calc(${links}% + 24px)), calc(100% - 12px))`;
      attribut(griff, 'aria-valuemin', String(kante === 'von' ? 0 : bereich.von + LOOP_MIN_SEKUNDEN));
      attribut(griff, 'aria-valuemax', String(kante === 'von' ? bereich.bis - LOOP_MIN_SEKUNDEN : this.wahl.dauer));
      attribut(griff, 'aria-valuenow', sekunden(bereich[kante]));
      attribut(griff, 'aria-valuetext', `${sekunden(bereich[kante])} Sekunden`);
      attribut(griff, 'aria-disabled', String(!this.bedienbar));
      griff.tabIndex = this.bedienbar ? 0 : -1;
    }
  }

  entfernen() {
    for (const abmelden of this.abmelden) abmelden();
    this.abmelden = [];
    if (this.dialog.open) this.dialog.close();
    this.dialog.remove();
    this.band?.remove();
  }
}
