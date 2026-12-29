// Die Ansicht „Schichten“ in der 3D-Seite eines Decks: Rechner, Zustand je Bild, Zeichner und Beschriftung hinter
// wenigen Aufrufen, damit der Einstieg (welle3d.js) nur andocken muss. Gerechnet wird in welle3d-schichten.js,
// gezeichnet in welle3d-schichten-gl.js; hier stehen nur die Verbindung, die 2D-Beschriftung und die Diagnose.
import { erzeugeSchichtenZeichner, gitterFuer } from './welle3d-schichten-gl.js';
import {
  EBENEN, BASS, BEAT, HOEHEN, FORM_PUNKTE, RINGE_MAX, PLATTE, HUB_ANTEIL, Ebenenrechner, neueSchichten, planeSchichten,
  schichtenKamera, plattenY, etikettenPlan, ebenenFarben, schriftFarbe, cssFarbe,
} from './welle3d-schichten.js';
import { istSoftware } from './welle3d-qualitaet.js';
import { hellFarbe } from './welle3d-thema.js';

export { BLICKE_SCHICHTEN } from './welle3d-schichten.js';

/** Das Licht von links oben vorn wie im Kasten, normiert. */
const LICHT = (() => {
  const v = [-0.35, 0.85, 0.45];
  const l = Math.hypot(v[0], v[1], v[2]);
  return v.map((x) => x / l);
})();
const RING_HUB = 0.05;
const KICK_LIFT = 0.03;
const SCHRIFT_NAME = '600 15px "Segoe UI", system-ui, sans-serif';
const SCHRIFT_KLEIN = '12px "Segoe UI", system-ui, sans-serif';
const MELDUNG_PX = 15;

/**
 * @param {HTMLCanvasElement} canvas der eigene Canvas der Ansicht
 * @param {{beiAenderung?: () => void}} [rueckrufe] `beiAenderung`: Der eigene Kontext ging verloren oder kam zurück —
 *   die Seite plant ein Bild (im Stand zeichnete sonst niemand neu, und über der leeren Bühne stünden alte Etiketten).
 */
export function erzeugeSchichten(canvas, { beiAenderung = () => {} } = {}) {
  let zeichner = null;
  /** Ob die Seite weniger Bewegung wünscht (aus `plane`): Dann atmet der Randschein nicht, und die Höhen funkeln leise. */
  let ruhigJetzt = false;
  /** 'ungebaut', 'baut', 'bereit', 'fehlt' (kein WebGL 2), 'fehler', 'verloren', 'ausgesetzt'. */
  let zustand = 'ungebaut';
  let fehlerText = '';
  let verluste = [];
  let software = false;
  let rechner = null;
  let z = neueSchichten();
  let kam = null;
  let kamSchluessel = '';
  let farbQuelle = null;
  let farben4 = null;
  let schrift4 = null;
  let pufferGr = null;
  let zeichnungen = 0;
  const platten = EBENEN.map((_, i) => ({
    i, ursprung: [PLATTE.rand, plattenY(i), 0], farbe: [0.5, 0.5, 0.5], form: new Float32Array(FORM_PUNKTE), pegel: 0,
    hub: PLATTE.hub * HUB_ANTEIL[i], lift: 0, aktiv: 0, fehlt: true, blitz: 0, glut: 0, glitzer: 0,
    ringe: new Float32Array(4 * RINGE_MAX), ringHub: 0, abstand: 0,
  }));
  const reihenfolge = platten.slice();
  const bild = {
    pufferPx: [1, 1], mvp: null, auge: null, licht: LICHT, nebel: [0, 1], grund: null, grau: null, schein: null,
    masse: { breite: PLATTE.breite, tiefe: PLATTE.tiefe, dicke: PLATTE.dicke, ecke: PLATTE.ecke }, gitter: null, zeit: 0,
    platten: reihenfolge,
  };

  function anlegen() {
    let ergebnis;
    try {
      ergebnis = erzeugeSchichtenZeichner(canvas, { beiVerlust, beiZurueck });
    } catch (fehler) {
      ergebnis = { ok: false, grund: 'fehler', text: String(fehler?.message ?? fehler) };
    }
    if (!ergebnis?.ok) {
      zustand = ergebnis?.grund === 'fehlt' ? 'fehlt' : 'fehler';
      fehlerText = ergebnis?.text ?? '';
      return;
    }
    zeichner = ergebnis.zeichner;
    zustand = 'baut';
    software = istSoftware(zeichner.info().renderer);
    pufferGr = null;
  }

  function beiVerlust() {
    const jetzt = performance.now();
    verluste = verluste.filter((t) => jetzt - t < 60000);
    verluste.push(jetzt);
    if (verluste.length >= 3) {
      zustand = 'ausgesetzt';
      try { zeichner?.verwerfen(); } catch { /* der Kontext ist ohnehin weg */ }
      zeichner = null;
      beiAenderung();
      return;
    }
    zustand = 'verloren';
    beiAenderung();
  }

  function beiZurueck(ergebnis) {
    if (zustand === 'ausgesetzt' || !zeichner) return;
    if (ergebnis && ergebnis.ok === false) {
      zustand = 'fehler';
      fehlerText = ergebnis.text ?? '';
      try { zeichner.verwerfen(); } catch { /* nichts mehr zu retten */ }
      zeichner = null;
      beiAenderung();
      return;
    }
    zustand = 'bereit';
    pufferGr = null;
    beiAenderung();
  }

  function vorbereiten() {
    if (zustand === 'ungebaut') anlegen();
    if (zustand === 'baut' && zeichner && zeichner.vorbereiten()) {
      const info = zeichner.info();
      if (info.bereit) zustand = 'bereit';
      else { zustand = 'fehler'; fehlerText = info.fehler; }
    }
    return zustand !== 'baut' && zustand !== 'ungebaut';
  }

  function farbenFuer(farbenGl) {
    if (farbenGl !== farbQuelle || !farben4) {
      farben4 = ebenenFarben(farbenGl?.band);
      // Die Namen stehen in der Farbe ihrer Platte, wie die Bühne sie zeigt: im hellen Erscheinungsbild gewandelt.
      schrift4 = farben4.map((f) => cssFarbe(farbenGl?.hell ? hellFarbe(schriftFarbe(f)) : schriftFarbe(f)));
      farbQuelle = farbenGl;
    }
    return farben4;
  }

  return {
    /** Legt den Zeichner an (einmal) und fragt seinen Bau ab; `true`, wenn nichts mehr baut. */
    vorbereiten,

    /** Ein neuer Datenstand (neuer Track, neue Fassung). */
    neueDaten(C, rate) {
      rechner = C > 0 && rate > 0 ? new Ebenenrechner(C, rate) : null;
      z = neueSchichten();
    },

    /** Ein Stück des Spektrums ist im Spaltenspeicher. */
    stueck(bytes, von, anzahl) {
      rechner?.stueck(bytes, von, anzahl);
    },

    /** Ein Bild weiter (welle3d-schichten.js, `planeSchichten`); `true`, wenn neu gezeichnet werden muss. */
    plane({ jetztMs, kopfS, laeuft, bytes, bodenDb, raster, ruhig, schleife = null }) {
      ruhigJetzt = Boolean(ruhig);
      return planeSchichten(z, { jetztMs, kopfS, laeuft, rechner, bytes, bodenDb, raster, ruhig, schleife });
    },

    /** Läuft noch etwas aus (Hüllkurven, Ringe, Glitzern)? Dann braucht die Seite weitere Bilder. */
    wach() { return !z.ruht; },

    /** Die Kamera des Regals für Winkel und Bühne (gemerkt, solange sich beides nicht ändert). */
    kamera(winkel, gr) {
      const schluessel = `${winkel.azimutGrad},${winkel.neigungGrad},${gr.b},${gr.h}`;
      if (schluessel !== kamSchluessel) {
        kam = schichtenKamera({ azimutGrad: winkel.azimutGrad, neigungGrad: winkel.neigungGrad, breitePx: gr.b, hoehePx: gr.h });
        kamSchluessel = schluessel;
      }
      return kam;
    },

    /**
     * Ein Bild der Platten. `voll` ist der Puffer in voller Größe, `stufe` der Ausschnitt der Qualitätsstufe, `q` die
     * Stufe selbst, `farbenGl` die Farben der Seite für die Grafikkarte.
     */
    zeichne(k, voll, stufe, q, farbenGl) {
      // Steht der Bau noch aus (jemand wechselt vor dem Ende), fragt ihn das erste Bild ab und wartet dieses eine Mal.
      if (zustand === 'ungebaut') vorbereiten();
      if ((zustand !== 'bereit' && zustand !== 'baut') || !zeichner || !k) return false;
      if (!pufferGr || pufferGr.b !== voll.b || pufferGr.h !== voll.h) {
        zeichner.groesse(voll.b, voll.h);
        pufferGr = { b: voll.b, h: voll.h };
      }
      const f = farbenFuer(farbenGl);
      for (const pl of platten) {
        const i = pl.i;
        const p = z.pegel[i];
        pl.pegel = Number.isFinite(p) ? p : 0;
        pl.aktiv = z.offen[i];
        pl.fehlt = z.fehlt;
        pl.farbe = f[i];
        for (let k2 = 0; k2 < FORM_PUNKTE; k2++) {
          const w = z.form[i * FORM_PUNKTE + k2];
          pl.form[k2] = Number.isFinite(w) ? w : 0;
        }
        pl.ringe.fill(0);
        pl.ringHub = 0;
        pl.lift = 0;
        pl.blitz = 0;
        pl.glitzer = 0;
        if (i === BASS) {
          for (let r = 0; r < z.ringZahl; r++) {
            pl.ringe[4 * r] = z.ringe[2 * r];
            pl.ringe[4 * r + 1] = z.ringe[2 * r + 1] * z.lauf;
          }
          pl.ringHub = z.ringZahl > 0 ? RING_HUB : 0;
          pl.lift = KICK_LIFT * z.kickBlitz;
          pl.blitz = z.kickBlitz;
        } else if (i === BEAT) {
          pl.blitz = z.schlagBlitz;
        } else if (i === HOEHEN) {
          // Bei weniger Bewegung funkeln die Höhen leise (ein Viertel).
          pl.glitzer = ruhigJetzt ? 0.25 * z.lauf : z.lauf;
        }
        // Was kommt: ein schwacher Schein am Rand, der im Takt atmet — bei weniger Bewegung steht er still.
        pl.glut = z.vorschauGlut[i] * (ruhigJetzt ? 0.8 : 0.6 + 0.4 * Math.cos(2 * Math.PI * z.beatPhase));
        const dx = PLATTE.rand + PLATTE.breite / 2 - k.auge[0];
        const dy = plattenY(i) - k.auge[1];
        const dz = PLATTE.tiefe / 2 - k.auge[2];
        pl.abstand = dx * dx + dy * dy + dz * dz;
      }
      reihenfolge.sort((a, b) => b.abstand - a.abstand);
      bild.pufferPx[0] = stufe.b;
      bild.pufferPx[1] = stufe.h;
      bild.mvp = k.mvp;
      bild.auge = k.auge;
      bild.nebel[0] = k.nebelNah;
      bild.nebel[1] = k.nebelFern;
      bild.grund = farbenGl?.grund;
      bild.grau = farbenGl?.kante;
      bild.schein = farbenGl?.rand;
      bild.hell = farbenGl?.hell === true;
      bild.gitter = gitterFuer(q?.nMax ?? 1024, software);
      bild.zeit = z.zeitS;
      const ok = zeichner.zeichne(bild);
      if (zustand === 'baut') {
        const info = zeichner.info();
        if (info.bereit) zustand = 'bereit';
        else if (info.fehler) { zustand = 'fehler'; fehlerText = info.fehler; }
      }
      if (ok) zeichnungen += 1;
      return ok;
    },

    /**
     * Die Beschriftung auf dem 2D-Canvas der Bühne: je Platte Name und Anteil rechtsbündig vor ihrer linken Kante, darunter,
     * was kommt; ohne Daten am Kopf „lädt …“. `flach` sind die Farben der Seite als Text, `zahl` die Schrift für Zahlen.
     */
    schrift(ctx, k, gr, dpr, flach, zahl, mitTrack) {
      if (!ctx) return;
      const s = dpr > 0 ? dpr : 1;
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.globalAlpha = 1;
      ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
      if (!mitTrack || zustand !== 'bereit' || !k || !gr) return;
      ctx.setTransform(s, 0, 0, s, 0, 0);
      ctx.lineJoin = 'round';
      ctx.textBaseline = 'middle';
      const plan = etikettenPlan(k.mvp, gr.b, gr.h);
      const zahlSchrift = `500 14px ${zahl || 'monospace'}`;
      ctx.font = zahlSchrift;
      const zahlBreite = ctx.measureText('100 %').width;
      for (const e of plan) {
        if (!e.sichtbar) continue;
        const i = e.i;
        const still = z.fehlt || z.prozent[i] < 0;
        const name = EBENEN[i].name;
        const anteil = still ? '—' : `${z.prozent[i]} %`;
        const nameFarbe = still ? flach.gedaempft : schrift4[i];
        const x = e.x;
        // Die Zeile für „setzt … ein“ ist immer reserviert: Name und Anteil springen nicht, wenn sie kommt und geht.
        const y = e.y - 7;
        ctx.lineWidth = 4;
        ctx.strokeStyle = flach.display;
        ctx.textAlign = 'right';
        ctx.font = zahlSchrift;
        ctx.strokeText(anteil, x, y);
        ctx.fillStyle = still ? flach.gedaempft : flach.schrift;
        ctx.fillText(anteil, x, y);
        ctx.font = SCHRIFT_NAME;
        ctx.strokeText(name, x - zahlBreite - 8, y);
        ctx.fillStyle = nameFarbe;
        ctx.fillText(name, x - zahlBreite - 8, y);
        if (z.vorschauText[i]) {
          ctx.font = SCHRIFT_KLEIN;
          ctx.strokeText(z.vorschauText[i], x, y + 16);
          ctx.fillStyle = z.vorschauArt[i] > 0 ? schrift4[i] : flach.gedaempft;
          ctx.globalAlpha = 0.9;
          ctx.fillText(z.vorschauText[i], x, y + 16);
          ctx.globalAlpha = 1;
        }
      }
      if (z.fehlt) {
        ctx.font = `${MELDUNG_PX}px ${zahl || 'monospace'}`;
        ctx.textAlign = 'center';
        ctx.lineWidth = 4;
        ctx.strokeStyle = flach.display;
        ctx.fillStyle = flach.schrift;
        ctx.strokeText('lädt …', gr.b / 2, gr.h / 2);
        ctx.fillText('lädt …', gr.b / 2, gr.h / 2);
      }
      ctx.setTransform(1, 0, 0, 1, 0, 0);
    },

    /** Der Satz über der Bühne, wenn die Grafik dieser Ansicht nicht steht; sonst ''. */
    meldung() {
      switch (zustand) {
        case 'fehlt': return 'Diese Ansicht braucht WebGL 2 — dieses Fenster bietet es nicht. Die Zeitachse funktioniert.';
        case 'fehler': return 'Der Stil „Schichten“ ließ sich auf dieser Grafikkarte nicht aufbauen. Fläche und Linien funktionieren.';
        case 'verloren': return 'Grafik wird neu aufgebaut …';
        case 'ausgesetzt': return '3D ausgesetzt (Grafiktreiber)';
        default: return '';
      }
    },

    /** Für `data-schichten`: je Ebene Pegel und Anteil, die Zahl der Ringe, ob am Kopf Daten fehlen, ob die Ansicht ruht. */
    diagnose() {
      const teile = EBENEN.map((e, i) => {
        const p = z.pegel[i];
        return `${e.schluessel}=${Number.isFinite(p) ? p.toFixed(2) : '-'}/${z.prozent[i]}`;
      });
      const vorschau = EBENEN.map((e, i) => (z.vorschauArt[i] ? `${e.schluessel}:${z.vorschauArt[i] > 0 ? 'ein' : 'aus'}@${z.vorschauInS[i].toFixed(1)}` : ''))
        .filter(Boolean).join('+');
      return `${teile.join(',')};ringe=${z.ringZahl};kick=${z.kickBlitz.toFixed(2)};schlag=${z.schlagBlitz.toFixed(2)};`
        + `fehlt=${z.fehlt ? 1 : 0};ruht=${z.ruht ? 1 : 0};vorschau=${vorschau}`;
    },

    /** Der Zustand des Zeichners und die Zahl seiner Bilder (`data-schichten-gl`). */
    zustand() {
      return `${zustand}${fehlerText ? ':' + fehlerText.slice(0, 120) : ''}|${zeichnungen}`;
    },

    /** Prüfweg wie im Kasten: den Kontext dieser Ansicht künstlich verlieren und zurückgeben. */
    verliere() { return zeichner ? zeichner.verliere() : false; },
    stelleHer() { return zeichner ? zeichner.stelleHer() : false; },
  };
}
