// Eine MIDI-Datei als Quelle im Reiter „Ideen“. Auf dem Glas liegt je Spur der Datei ein kleines Bild, die gewählte in der
// Farbe der Zielspur; darin steht der Ausschnitt, der in den Bereich des Musters passt, und lässt sich ziehen.
import { geraeteArt } from './geraet-katalog.js';
import { liesMidi } from './midi-datei.js';
import { TAKT } from './noten-rechnen.js';
import { symbol } from './symbole.js';

const BYTES_MAX = 2 * 1024 * 1024;
/** Fehlt einer Spur der Name, sagt ihre Klangnummer, was da spielt: sechzehn Familien zu je acht Nummern, so ordnet sie der MIDI-Standard. */
const FAMILIEN = Object.freeze(['Klavier', 'Glocken', 'Orgel', 'Gitarre', 'Bass', 'Streicher', 'Ensemble', 'Blech', 'Holz', 'Flöte', 'Lead', 'Fläche', 'Effekt', 'Folklore', 'Schlagwerk', 'Geräusch']);
/** Auf Kanal 10 (hier ab 0 gezählt) liegen nach altem Brauch die Trommeln: Ihre Töne sind Schläge, keine Tonhöhen. */
const TROMMELKANAL = 9;
const VORGEZOGEN = 48;
const REST_MIN = 480;
const LAGEN = Object.freeze([-3, -2, -1, 0, 1, 2, 3]), lagenWort = (l) => (l > 0 ? `+${l}` : String(l)).replace('-', '−');
const NS = 'http://www.w3.org/2000/svg';
const el = (tag, attr) => { const e = document.createElementNS(NS, tag); for (const [k, v] of Object.entries(attr)) e.setAttribute(k, v); return e; };

/** Der Tonumfang des Geräts auf einer Spur; ein einfacher Klang spielt jeden Ton. */
export function tonUmfang(katalog, geraet) {
  const r = geraet ? geraeteArt(katalog, geraet.art)?.rollen?.[0] : null;
  return [r?.tonVon ?? 0, r?.tonBis ?? 127];
}

/** Was zwischen `von` und `von + laenge` klingt, als Wunschnoten ab null; `noten` nach Beginn geordnet. */
export function ausschnitt(noten, von, laenge) {
  const bis = von + laenge, aus = [];
  for (const n of noten) {
    if (n.start >= bis - VORGEZOGEN) break;
    const trifft = n.start >= von - VORGEZOGEN, rest = n.start + n.dauer - von;
    if (!trifft && rest < REST_MIN) continue;
    const start = Math.max(0, n.start - von);
    aus.push({ start, dauer: Math.min(trifft ? n.dauer : rest, laenge - start), ton: n.ton, staerke: n.staerke });
  }
  return aus;
}

/** Der Takt (ab 0), in dem eine Note anschlägt. */
const taktVon = (n) => Math.floor((n.start + VORGEZOGEN) / TAKT);

/** Eine gelesene Datei, wie die Zeile sie braucht; wirft einen Satz, wenn keine Tonspur übrig bleibt. */
export function ordneDatei(name, { bpm, spuren }) {
  const toene = spuren.filter((s) => s.kanal !== TROMMELKANAL), trommeln = toene.length < spuren.length;
  if (!toene.length) throw Error(trommeln ? 'In dieser Datei stehen nur Trommeln (Kanal 10).' : 'In dieser Datei stehen keine Noten.');
  const takte = Math.max(...toene.map((s) => taktVon(s.noten.at(-1)))) + 1;
  return { name: name.replace(/\.midi?$/i, ''), bpm, trommeln, takte, spuren: toene.map((s) => ({ ...s, name: s.name || (Number.isInteger(s.klang) ? FAMILIEN[s.klang >> 3] : `Kanal ${s.kanal + 1}`) })) };
}

/** Eine Spur der Datei als Pfad in einem Kasten von 1000 × 100: jede Note ein Strich, mindestens `kurz` lang. Was auf dieselbe Stelle fällt, steht einmal da. */
function striche(noten, { laenge, tief, spanne, kurz }) {
  return [...new Set(noten.map((n) => `M${Math.round(n.start / laenge * 1000)} ${Math.round(94 - (n.ton - tief) / spanne * 88)}h${Math.max(kurz, Math.round(n.dauer / laenge * 1000) - 1)}`))].join('');
}

/**
 * Die Zeile unter dem Notenbild. `neu`, `taste` und `feld` sind die Bausteine des Reiters. Auf `flaeche` darf man eine
 * Datei fallen lassen, solange `nimmt()` es erlaubt.
 */
export function baueDateizeile({ neu, taste, feld, flaeche, nimmt, gewaehlt, schlecht }) {
  let datei = null, wahl = 0, ab = 0, takteLang = 1, kacheln = [], gezeigt = '';
  const abMax = () => Math.max(0, (datei?.takte ?? 1) - takteLang);
  const setzeAb = (v) => { const n = Math.max(0, Math.min(abMax(), v)); if (n !== ab) { ab = n; gewaehlt(); } };

  const eingabe = neu('input'); eingabe.type = 'file'; eingabe.accept = '.mid,.midi'; eingabe.hidden = true; eingabe.tabIndex = -1;
  eingabe.addEventListener('change', () => { const f = eingabe.files?.[0]; eingabe.value = ''; if (f) void lade(f); });
  const oeffne = () => eingabe.click();

  const glas = neu('div', 'nt-display nt-dateispuren'); glas.setAttribute('role', 'radiogroup'); glas.setAttribute('aria-label', 'Spur der Datei');
  const nameWort = neu('span', 'nt-dateiname'), andere = taste('nt-andere-datei', 'Andere MIDI-Datei wählen', [symbol('ordner', 15), nameWort], oeffne);
  const abFeld = feld('Datei ab', 1, 1, (v) => `${v} / ${datei?.takte ?? 1}`, 'Datei ab: der Takt der Datei, mit dem der Ausschnitt beginnt', () => ab + 1, (v) => setzeAb(v - 1), 1);
  const tempo = neu('span', 'nt-wort nt-dateitempo'); tempo.title = 'Tempo der Datei; das Stück behält sein eigenes';
  const zeile = neu('div', 'nt-zeile nt-dateizeile', glas, neu('div', 'nt-dateiwahl', andere, neu('div', 'nt-zeile', abFeld.h, tempo)), eingabe);
  zeile.hidden = true;

  /** Beim Wechsel bleibt der Ausschnitt, wo er ist, solange die Spur dort etwas spielt; sonst beginnt er mit ihrer ersten Note. */
  function waehle(i) {
    const { noten } = datei.spuren[i];
    if (i !== wahl && !ausschnitt(noten, ab * TAKT, takteLang * TAKT).length) ab = Math.min(abMax(), taktVon(noten[0]));
    wahl = i; gewaehlt();
  }
  function baueKacheln() {
    // Je mehr Spuren, desto schmaler ihr Bild: Auch die kürzeste Note bleibt rund zwei Pixel breit.
    const laenge = datei.takte * TAKT, kurz = 3 * datei.spuren.length;
    kacheln = datei.spuren.map((s, i) => {
      const toene = s.noten.map((n) => n.ton), unten = Math.min(...toene), hoch = Math.max(...toene), spanne = Math.max(12, hoch - unten), masse = { laenge, spanne, kurz, tief: (unten + hoch - spanne) / 2 };
      const b = taste('nt-dateispur', `${s.name}: ${s.noten.length} Noten, Kanal ${s.kanal + 1}`, neu('span', 'nt-dateispurname', s.name), () => waehle(i));
      const fenster = el('rect', { y: 0, height: 100, class: 'nt-dateifenster' }), drin = el('path', { class: 'nt-dateinoten nt-dateidrin' });
      const bild = el('svg', { viewBox: '0 0 1000 100', preserveAspectRatio: 'none', 'aria-hidden': 'true', focusable: 'false', class: 'nt-dateibild' });
      bild.append(fenster, el('path', { d: striche(s.noten, masse), class: 'nt-dateinoten' }), drin);
      b.append(bild); b.setAttribute('role', 'radio');
      // In der gewählten Spur fasst man den Ausschnitt an: Er springt mit der Mitte unter den Zeiger und folgt ihm in ganzen Takten.
      let kasten = null;
      const hier = (e) => setzeAb(Math.round((e.clientX - kasten.left) / kasten.width * datei.takte - takteLang / 2));
      b.addEventListener('pointerdown', (e) => { if (e.button !== 0 || i !== wahl || !abMax()) return; kasten = b.getBoundingClientRect(); b.setPointerCapture?.(e.pointerId); hier(e); });
      b.addEventListener('pointermove', (e) => { if (kasten) hier(e); });
      for (const art of ['pointerup', 'pointercancel']) b.addEventListener(art, () => { kasten = null; });
      return { b, fenster, drin, schmal: 2 * kurz, pfad: (noten) => striche(noten, masse) };
    });
    glas.replaceChildren(...kacheln.map((k) => k.b));
  }

  async function lade(f) {
    try {
      if (f.size > BYTES_MAX) throw Error('Die Datei ist größer als 2 MB.');
      datei = ordneDatei(f.name, liesMidi(await f.arrayBuffer()));
    } catch (e) { schlecht(e instanceof Error ? e.message : 'Die Datei lässt sich nicht lesen.'); return; }
    gezeigt = ''; ab = 0; wahl = -1; baueKacheln();
    waehle(datei.spuren.reduce((best, s, i, l) => (s.noten.length > l[best].noten.length ? i : best), 0));
  }

  // Aus dem Explorer hergezogen. Gebraucht werden nur die Bytes, nicht der Ort: Darum nimmt die Fläche den Zug selbst.
  const ziehtDatei = (e) => !!e.dataTransfer?.types?.includes('Files');
  flaeche.addEventListener('dragover', (e) => { if (!ziehtDatei(e)) return; e.preventDefault(); flaeche.dataset.faellt = 'true'; });
  flaeche.addEventListener('dragleave', (e) => { if (!flaeche.contains(e.relatedTarget)) flaeche.dataset.faellt = 'false'; });
  flaeche.addEventListener('drop', (e) => {
    if (!ziehtDatei(e)) return;
    e.preventDefault(); flaeche.dataset.faellt = 'false';
    if (!nimmt()) schlecht('Zuerst eine Spur mit Tönen wählen'); else if (e.dataTransfer.files[0]) void lade(e.dataTransfer.files[0]);
  });

  return {
    zeile, oeffne,
    /** Ist eine Datei da? */
    da: () => !!datei,
    schnitt(laenge, lage, [tief, hoch]) {
      if (!datei) return { noten: [], satz: '' };
      takteLang = Math.max(1, Math.ceil(laenge / TAKT - 1e-6)); ab = Math.min(ab, abMax());
      const roh = ausschnitt(datei.spuren[wahl].noten, ab * TAKT, laenge), draussen = (l) => roh.filter((n) => n.ton + 12 * l < tief || n.ton + 12 * l > hoch).length;
      // Liegt etwas außerhalb, hilft vielleicht eine andere Lage; genannt wird die nächste, die am meisten hereinholt.
      const weg = draussen(lage), nah = [...LAGEN].sort((a, b) => Math.abs(a - lage) - Math.abs(b - lage)), besser = weg ? nah.reduce((a, l) => (draussen(l) < draussen(a) ? l : a), lage) : lage;
      return {
        noten: roh.map((n) => ({ ...n, ton: n.ton + 12 * lage })).filter((n) => n.ton >= 0 && n.ton <= 127),
        satz: weg ? `${weg} außerhalb des Geräts${besser === lage ? '' : `, Lage ${lagenWort(besser)} passt besser`}` : datei.trommeln ? 'Trommeln (Kanal 10) übersprungen' : '',
      };
    },
    /** Sichtbar oder nicht; gezeichnet wird nur, was sich geändert hat. */
    zeige(offen) {
      zeile.hidden = !offen || !datei; if (zeile.hidden) return;
      const zeichen = `${wahl}|${ab}|${takteLang}`;
      if (zeichen !== gezeigt) {
        gezeigt = zeichen;
        kacheln.forEach(({ b, fenster, drin, schmal, pfad }, i) => {
          // In einer langen Datei wäre der Ausschnitt schmaler als ein Strich; zu sehen und zu greifen bleibt er trotzdem.
          const breit = Math.min(1000, Math.max(schmal, takteLang / datei.takte * 1000));
          b.setAttribute('aria-checked', String(i === wahl));
          fenster.setAttribute('x', Math.min(1000 - breit, ab / datei.takte * 1000)); fenster.setAttribute('width', i === wahl ? breit : 0);
          drin.setAttribute('d', i === wahl ? pfad(datei.spuren[i].noten.filter((n) => taktVon(n) >= ab && taktVon(n) < ab + takteLang)) : '');
        });
        nameWort.textContent = datei.name; andere.title = `${datei.name}: andere MIDI-Datei wählen`;
        tempo.textContent = datei.bpm ? `${String(Math.round(datei.bpm * 10) / 10).replace('.', ',')} BPM` : '';
        abFeld.i.max = String(abMax() + 1); abFeld.i.disabled = !abMax(); abFeld.h.dataset.zu = String(!abMax()); glas.dataset.laenger = String(!!abMax());
      }
      abFeld.zeige();
    },
  };
}
