/**
 * Die Bilder der Spureffekte: je Art ein Maler `(Fläche, Farben, Werte, Ort)`. Gerechnet wird in
 * `spureffekt-rechnen.js` mit den Formeln der Engine. Optik wie überall im Dock: Glas, feines Raster, scharfe Linien;
 * Bernstein heißt „jetzt“.
 */
import { bilinear } from './effekt-bild.js';
import { KOERPER, TAT, anteilHz, balken, fuss, gangform, gluehe, hzAnteil, hzRaster, hzStreifen, koerper, linie, schlagform, strich, zwischen } from './effekt-zeichnen.js';
import { klemme, ring, senkrecht, waagerecht, wort } from './seq-mixer-bilder.js';
import { DICHTE_SCHLAG, dichteFuehler, dichteLinie, dichteRueckkehr, saiten, saitenHuelle, saitenStufen } from './spureffekt-rechnen.js';
import { tonhoeheName } from './tonart.js';
import { bandCent, bandGrenze, bandPegel, bandSchlaege, bandStauchung, bandUmlauf, bandWiederholungen, clubfilterBiss, clubfilterGang, gestaucht, halbMischung, koerner, kornFenster, mund, schieber, schieberKamm, schieberToene, sprechGang, verstaerkerGang, verstaerkerKennlinie, verstaerkerUnterLast } from './spureffekt-rechnen.js';

/** Clubfilter: der Frequenzgang aus beiden Filtern; bei Abstand stehen sie einzeln fein daneben, je mit ihrem Ring. Am Fuß,
 * was der Biss davor aus einem lauten Ton macht (gestrichelt, wie er hereinkommt). */
const clubHoehe = h => fuss(h, 26).oben - 14, clubY = ho => db => klemme((22 - gestaucht(db)) / 58 * ho, 1, ho);
function clubfilter({ctx, b, h}, t, w, _ort, leise) {
  const streifen = fuss(h, 26);
  hzRaster(ctx, t, b, streifen.oben);
  if (streifen.hoch) {
    const my = streifen.ab + streifen.hoch / 2, biss = clubfilterBiss(w), ton = a => 0.8 * Math.sin(Math.PI * 8 * a), zug = v => my - v * streifen.hoch * 0.52;
    waagerecht(ctx, streifen.oben + 1, 0, b, t.gitter); waagerecht(ctx, my, 0, b, t.fein);
    const vor = a => zug(ton(a)), nach = a => zug(w.mix * biss(ton(a)) + (1 - w.mix) * ton(a)), x = a => a * b, n = Math.round(b);
    zwischen(ctx, n, x, nach, () => my, t.linie, KOERPER); zwischen(ctx, n, x, vor, nach, t.linie);
    linie(ctx, n, x, vor); strich(ctx, t.mess, 1, 0.7, [3, 3]); linie(ctx, n, x, nach); strich(ctx, t.linie);
  }
  const ho = clubHoehe(h), y = clubY(ho), gang = clubfilterGang(w), n = Math.round(b / 1.5);
  const werte = Array.from({length: n + 1}, (_, i) => gang.bei(anteilHz(i / n))), zug = (feld, x) => y(werte[Math.round(x * n)][feld]);
  if (gang.abstand > 0.02) for (const feld of ['unten', 'oben']) { linie(ctx, n, a => a * b, a => zug(feld, a)); strich(ctx, t.linie, 1, 0.5, [2, 2]); }
  gangform(ctx, t, b, n, a => zug('summe', a), y(0), ho, leise);
  filterWege(ctx, t, w, b, ho);
  if (gang.art === 'aus') { ring(ctx, t, b / 2, y(0)); return; }
  for (const hz of gang.abstand > 0.02 ? gang.spitzen : [gang.hz]) { const a = klemme(hzAnteil(hz), 0.015, 0.985); ring(ctx, t, a * b, klemme(y(gang.bei(anteilHz(a)).summe), 5, ho - 5)); }
}

/** Dezibel nach dem Mischen: der trockene Ton liegt gerade daneben (ohne die Phase der Filter). */
const gemischt = (mix, d) => (mix >= 1 ? d : 20 * Math.log10(Math.max(1e-6, 1 - mix + mix * 10 ** (d / 20))));

/**
 * Bandecho: die Wiederholungen auf der Zeitachse, links nach oben, rechts nach unten, so hoch wie sie im Mix ankommen. Sie stehen auf
 * dem Band, und das Band wellt sich so weit, wie der Ton leiert und flattert (volle Höhe wären 90 Cent). Eine Eimerkette ist
 * gestrichelt.
 */
function bandecho({ctx, b, h}, t, w, ort) {
  const streifen = fuss(h, 34), [trocken, echo] = halbMischung(w.mix), nass = echo * bandPegel(w), links = 7, br = b - 14, ho = streifen.oben - 14, my = ho / 2, abstand = bandSchlaege(w, ort.bpm), weite = abstand > 1.5 ? 8 : abstand < 0.2 ? 1 : 4, x = s => links + br * s / weite;
  ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center';
  const teile = weite === 1 ? 4 : weite;
  for (let i = 0; i <= teile; i++) { const s = i * weite / teile; senkrecht(ctx, x(s), 0, ho, i % 4 ? t.fein : t.gitter); if (i < teile && (weite !== 8 || i % 2 === 0)) { ctx.fillStyle = t.zahl; wort(ctx, weite === 1 ? `1.${i + 1}` : String(i + 1), x(s) + (i ? 0 : 4), ho + 10); } }
  const band = s => my + bandCent(w, s * 60 / ort.bpm) / 90 * ho, haelt = w.hold >= 0.5;
  linie(ctx, Math.round(br), a => links + a * br, a => band(a * weite)); strich(ctx, t.linie, 1, 0.65, w.medium === 'bucket' ? [3, 3] : []);
  const vorn = ho * 0.44 * Math.sqrt(trocken), breit = klemme(abstand * br / weite * 0.82, 3, 46); schlagform(ctx, links, my, vorn, vorn, breit, t.mess);
  // Mit jedem Umlauf fehlen Höhen: Der Strich wird blasser, je tiefer der Tiefpass steht.
  const matt = klemme(1 - Math.log2(bandGrenze(w, ort.bpm) / 800) / 4.33) * 0.16 + 0.02, beat = ort.laeuft ? ((ort.beat % weite) + weite) % weite : null;
  let erster = null;
  bandWiederholungen(w, ort.bpm, weite, bandStauchung(w)).forEach(([s, l, r], i) => {
    const px = Math.round(x(s)), mitte = band(s), auf = Math.sqrt(l * nass) * ho * 0.42, ab = Math.sqrt(r * nass) * ho * 0.42;
    schlagform(ctx, px, mitte, auf, ab, breit, t.linie, haelt ? 1 : klemme(1 - matt * i, 0.35));
    const nah = beat === null ? 0 : klemme(1 - ((beat - s + weite) % weite) * 4);
    if (nah > 0) gluehe(ctx, t, px, mitte, auf, ab, breit, nah);
    erster ??= [px + 1, mitte - auf];
  });
  if (erster) kopfschlaege(ctx, t, w, ort.bpm, {x, band, hoch: band(abstand) - erster[1], weite, beat});
  if (erster) ring(ctx, t, erster[0], Math.max(5, erster[1]));
  if (beat !== null) senkrecht(ctx, x(beat), 0, ho, t.jetzt);
  const umlauf = bandUmlauf(w, ort.bpm);
  hzStreifen(ctx, t, b, streifen, [[umlauf, t.linie, 0.7, KOERPER / 2], [hz => umlauf(hz) ** 4, t.linie, 1, KOERPER]]);
}

/** Verstärker: links die Kennlinie aller Stufen, fein darunter dieselbe unter Last (so weit geben Kathode, Gitter und
 * Versorgung nach); rechts der Gang aus Klangregelung, Box und Mikrofon, gestrichelt die reine Tiefe. Der Mix legt den
 * trockenen Ton dazu: Ohne ihn ist die Kennlinie gerade und der Gang eben. */
function verstaerker({ctx, b, h}, t, w) {
  const ho = h - 14, bl = Math.round(Math.min(b * 0.36, ho * 1.3)), mx = bl / 2, my = ho / 2, voll = verstaerkerKennlinie(w), bei = v => v + w.mix * (voll(v) - v), last = verstaerkerUnterLast(w).map(([e, a]) => [e, e + w.mix * (a - e)]);
  const hoch = Math.max(Math.abs(bei(0.5)), Math.abs(bei(-0.5)), ...last.map(p => Math.abs(p[1]))), x = v => mx + v * (bl - 8), y = v => my - v / hoch * (ho / 2 - 5);
  senkrecht(ctx, mx, 0, ho, t.gitter); waagerecht(ctx, my, 0, bl, t.gitter);
  for (const v of [-0.25, 0.25]) senkrecht(ctx, x(v), 0, ho, t.fein);
  // Die Gerade in Knochen: So käme der Ton heraus, wenn er nur so laut würde.
  const quer = a => x(a - 0.5), gerade = a => y(2 * hoch * (a - 0.5)), kurve = a => y(bei(a - 0.5));
  zwischen(ctx, bl, quer, gerade, kurve, t.linie, KOERPER + 0.1); linie(ctx, 1, quer, gerade); strich(ctx, t.mess, 1, 0.55, [3, 3]);
  ctx.beginPath(); last.forEach(([e, a], i) => ctx[i ? 'lineTo' : 'moveTo'](x(e), y(a))); ctx.closePath(); strich(ctx, t.linie, 1, 0.6);
  linie(ctx, bl, quer, kurve); strich(ctx, t.linie); ring(ctx, t, x(0.14), y(bei(0.14)));
  ctx.fillStyle = t.zahl; ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center'; wort(ctx, 'ein', x(0.34), h - 4); wort(ctx, 'aus', 13, 9);
  const br = b - bl - 8, n = Math.round(br / 1.5), gang = verstaerkerGang(w), dy = d => klemme((14 - gemischt(w.mix, d)) / 50 * ho, 1, ho);
  ctx.save(); ctx.translate(bl + 8, 0); hzRaster(ctx, t, br, h);
  gangform(ctx, t, br, n, a => dy(gang.bei(anteilHz(a))), dy(0), ho);
  if (gang.rein) { linie(ctx, n, a => a * br, a => dy(gang.rein(anteilHz(a)))); strich(ctx, t.linie, 1, 0.75, [3, 2]); }
  ctx.restore();
}

/**
 * Frequenzschieber. Fein: acht Zähne des Kamms, links kräftig, rechts fein; sie wandern, solange ihre Lage bekannt ist. Weit: die Teiltöne
 * eines Tons (blass) und wohin sie wandern, je Umlauf blasser, links nach oben, rechts nach unten, je so hoch wie ihr Anteil.
 */
function frequenzschieber({ctx, b, h}, t, w, ort) {
  const streifen = w.range === 'wide' ? fuss(h, 26) : {oben: h, hoch: 0}, ho = streifen.oben - 14;
  if (w.range === 'wide') {
    const my = Math.round(ho / 2), hoch = d => klemme(1 + d / 44) * (ho / 2 - 3), stab = (hz, d, seite, breite) => { const x = hzAnteil(Math.max(20, hz)) * b; if (x < b) balken(ctx, x, seite ? my + 1 : my - hoch(d), breite, hoch(d)); };
    const teil = x => 20 * Math.log10(Math.max(1e-6, x)), rest = teil(1 - w.mix), neu = teil(w.mix);
    hzRaster(ctx, t, b, streifen.oben); waagerecht(ctx, my, 0, b, t.gitter);
    for (const seite of [0, 1]) {
      ctx.fillStyle = t.mess; ctx.globalAlpha = 0.6; for (let k = 1; k <= 16; k++) stab(220 * k, rest - 20 * Math.log10(k), seite, 2);
      ctx.fillStyle = t.linie; for (const [hz, d, n] of schieberToene(w, seite, 220)) { ctx.globalAlpha = klemme(1.15 - 0.22 * n, 0.25); stab(hz, d + neu, seite, n === 1 ? 3 : 2); }
      ctx.globalAlpha = 1;
    }
    if (streifen.hoch) {
      const {ab, hoch} = streifen, weit = w.loopMs > 120 ? 2000 : w.loopMs > 25 ? 500 : 100, x = ms => 4 + ms / weit * (b - 8);
      waagerecht(ctx, streifen.oben + 1, 0, b, t.gitter); for (let i = 1; i < 4; i++) senkrecht(ctx, x(i * weit / 4), ab, h, t.fein);
      const breit = klemme(w.loopMs / weit * (b - 8) * 0.82, 2, 30), trocken = (hoch - 2) * Math.sqrt(1 - w.mix); schlagform(ctx, x(0), h, trocken, 0, breit, t.mess);
      for (let i = 1, laut = w.mix; i * w.loopMs <= weit && laut > 0.002; i++, laut *= w.feedback) schlagform(ctx, Math.round(x(i * w.loopMs)), h, (hoch - 2) * Math.sqrt(laut), 0, breit, t.linie);
      ctx.fillStyle = t.zahl; ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'right'; wort(ctx, weit < 1000 ? `${weit} ms` : `${weit / 1000} s`, b - 3, ab + 10);
    }
    return;
  }
  const bis = 8000 / w.loopMs, s = ort.laeuft && ort.erst === true ? ort.beat * 60 / ort.bpm : 0.12, y = d => klemme((14 - gestaucht(d)) / 44 * ho, 1, ho), n = Math.round(b), {hz} = schieber(w);
  ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'left';
  for (let i = 0; i <= 8; i++) { senkrecht(ctx, i / 8 * b, 0, ho, i % 4 ? t.fein : t.gitter); if (i && i < 8 && i % 2 === 0) { const f = i * bis / 8; ctx.fillStyle = t.zahl; wort(ctx, f >= 1000 ? `${(f / 1000).toFixed(1).replace('.', ',')}k` : String(Math.round(f)), i / 8 * b + 3, h - 4); } }
  linie(ctx, 1, a => a * b, () => y(0)); strich(ctx, t.mess, 1, 0.5, [3, 3]);
  // Rechts fein, links kräftig mit dem, was er durchlässt.
  const zug = (seite, wann, dick, alpha) => { const gang = schieberKamm(w, seite, wann), quer = a => a * b, hoehe = a => y(gang(Math.max(1, a * bis))); if (dick > 1) { linie(ctx, n, quer, hoehe); koerper(ctx, 0, b, ho, t.linie); } linie(ctx, n, quer, hoehe); strich(ctx, t.linie, dick, alpha); };
  for (const k of [2, 1]) if (hz[0]) zug(0, s - 0.07 * k / Math.abs(hz[0]), 1, 0.14 * (3 - k));
  if (hz[0] !== hz[1]) zug(1, s, 1, 0.5);
  zug(0, s, 1.5, 1);
}

/**
 * Körnerwolke: ein Takt voller Körner. Oben ist „jetzt“, nach unten geht es in die Vergangenheit. Ein Korn in Tonhöhe liegt
 * waagerecht, ein höheres steigt, ein tieferes oder rückwärts laufendes sinkt; seine Dicke ist das Fenster, nach oben der
 * Anteil links, nach unten rechts.
 */
function koernerwolke({ctx, b, h}, t, w, ort) {
  const ho = h - 14, takt = 240 / ort.bpm, y = d => 3 + Math.sqrt(klemme(d / 2.6)) * (ho - 7), [trocken, nass] = halbMischung(w.mix);
  ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'left';
  for (let i = 0; i <= 4; i++) { senkrecht(ctx, i / 4 * b, 0, ho, i % 4 ? t.fein : t.gitter); if (i < 4) { ctx.fillStyle = t.zahl; wort(ctx, String(i + 1), i / 4 * b + 3, h - 4); } }
  // Im Takt stehen die Körner auf ihrem Raster: vorwärts beginnen sie dort, rückwärts schwellen sie darauf zu.
  if (w.gridBeats > 0) for (let i = 1; i * w.gridBeats < 4 - 1e-6; i++) senkrecht(ctx, i * w.gridBeats / 4 * b, 0, ho, t.fein);
  for (const [d, name] of [[0.1, ''], [0.5, '0,5 s'], [1, ''], [2, '2 s']]) { waagerecht(ctx, y(d), 0, b, t.fein); if (name) { ctx.fillStyle = t.zahl; ctx.textAlign = 'right'; wort(ctx, name, b - 3, y(d) - 2); } }
  const liste = koerner(w, takt), weiter = Math.ceil(liste.length / 600), px = w.grainMs / 1000 / takt * b, m = Math.max(1, Math.min(14, Math.round(px / 3)));
  const s = ort.laeuft ? (((ort.beat % 4) + 4) % 4) * takt / 4 : null, bekannt = s !== null && ort.erst === true && ort.beat < 4, dick = Math.min(6, ho * 0.09);
  const zeichne = (k, ab) => {
    const x = ab / takt * b, mitte = u => y(Math.max(0, k.tief + k.sinkt * k.lang * u));
    if (px < 3) { ctx.fillRect(x, mitte(0.5) - dick * k.seiten[0], Math.max(1, px * 0.6), dick * (k.seiten[0] + k.seiten[1])); return; }
    // Im Takt ist ein Korn an einem Ende stumpf: Dort sitzt sein Anschlag.
    const satt = i => kornFenster(klemme(i / m, k.spitze < 0.4 ? k.spitze : 0, k.spitze > 0.6 ? k.spitze : 1), k.spitze);
    ctx.beginPath(); ctx.moveTo(x, mitte(0));
    for (let i = 0; i <= m; i++) ctx.lineTo(x + i / m * px, mitte(i / m) - 0.4 - dick * k.seiten[0] * satt(i));
    for (let i = m; i >= 0; i--) ctx.lineTo(x + i / m * px, mitte(i / m) + 0.4 + dick * k.seiten[1] * satt(i));
    ctx.fill();
  };
  for (let i = 0; i < liste.length; i += weiter) for (const um of liste[i].ab + liste[i].lang > takt ? [0, takt] : [0]) {
    const k = liste[i], ab = k.ab - um, u = bekannt ? (s - ab) / k.lang : -1;
    ctx.globalAlpha = 0.35 + 0.5 * nass; ctx.fillStyle = t.linie; zeichne(k, ab);
    // Erst Glas darunter: Bernstein über Blau wäre Grau.
    if (u >= 0 && u < 1) { ctx.globalAlpha = 1; ctx.fillStyle = t.glas; zeichne(k, ab); ctx.globalAlpha = Math.max(0.6, kornFenster(u, k.spitze)); ctx.fillStyle = t.jetzt; zeichne(k, ab); }
  }
  // Oben in Knochen der Klang selbst, so kräftig wie sein trockener Anteil.
  ctx.globalAlpha = 0.25 + 0.75 * trocken; ctx.fillStyle = t.mess; ctx.fillRect(0, y(0) - 2, b, w.hold >= 0.5 ? 3 : 2); ctx.globalAlpha = 1;
  if (s !== null) senkrecht(ctx, s / takt * b, 0, ho, t.jetzt);
}

/**
 * Sprechen: der Gang des ganzen Effekts. Unter 200 Hz bleibt er auf null, darüber stehen die Formanten; Ringe auf den ersten
 * beiden, an ihnen erkennt man den Vokal. Gestrichelt, woher der Mund in diesem Schritt kommt, dazwischen sein Weg in acht
 * gleichen Zeiten: Liegen die Punkte am Ring, schnappt er, liegen sie verteilt, singt er.
 */
const sprechY = ho => d => klemme((14 - d) / 42 * ho, 1, ho);
function sprechen({ctx, b, h}, t, w, ort, leise) {
  hzRaster(ctx, t, b, h);
  const ho = h - 14, y = sprechY(ho), n = Math.round(b), stelle = w.zeigt ?? (ort.laeuft ? ort.beat / w.stepBeats : 0);
  const zug = gang => linie(ctx, n, a => a * b, a => y(gang.bei(anteilHz(a))));
  const ab = Math.floor(stelle), gang = s => sprechGang(w, mund(w, s, ort.bpm)), ist = gang(ort.laeuft ? stelle : ab + 1), davor = gang(ab);
  const orte = g => g.hz.slice(0, 2).map(hz => [hzAnteil(hz) * b, klemme(y(g.bei(hz)), 5, ho - 5)]);
  gangform(ctx, t, b, n, a => y(ist.bei(anteilHz(a))), y(0), ho, leise);
  zug(davor); strich(ctx, t.linie, 1, 0.5, [2, 2]);
  ctx.fillStyle = t.linie; ctx.globalAlpha = 0.75; for (let k = 0; k <= 8; k++) for (const [x, hoch] of orte(gang(ab + k / 8))) ctx.fillRect(Math.round(x) - 1, Math.round(hoch) - 1, 2, 2); ctx.globalAlpha = 1;
  for (const [x, hoch] of orte(ist)) ring(ctx, t, x, hoch);
}

/**
 * Klangkörper: waagerecht der Ton, senkrecht die Zeit. Die sechs Saiten stehen auf ihren Tönen, so hoch, wie ein voller
 * Schlag in ihnen klingt, links und rechts der Mitte ihr Pegel auf den beiden Seiten; wo gleiche Töne schweben, wellt sich
 * der Umriss. Fein dahinter die Obertöne.
 */
const saitenY = (s, h) => h - 14 - Math.sqrt(klemme(s / 4.4)) * (h - 20);
const saitenName = s => tonhoeheName(s.ton).replace(/-?\d+$/, '');
function klangkoerper({ctx, b, h}, t, w) {
  const ho = h - 14, alle = saiten(w), x = hz => hzAnteil(hz) * b, y = s => saitenY(s, h), hoch = new Map();
  // Die Obertöne stehen alle drei Gerätepixel, zwei breit: ein scharfer Kamm, auch bei 125 %.
  const d = ctx.getTransform?.()?.a || 1, raste = px => 3 * Math.round(px * d / 3) / d;
  hzRaster(ctx, t, b, h); ctx.textAlign = 'right';
  for (const [s, name] of [[0.1, ''], [0.5, '0,5 s'], [1, '1 s'], [2, '2 s'], [4, '4 s']]) { waagerecht(ctx, y(s), 0, b, t.fein); if (name) { ctx.fillStyle = t.zahl; wort(ctx, name, b - 3, y(s) - 3); } }
  for (const s of alle) for (let k = 2; k * s.hz < 18_000; k++) { const px = raste(x(k * s.hz)), {bis} = s.teil(k); if (bis > (hoch.get(px) ?? 0)) hoch.set(px, bis); }
  ctx.globalAlpha = KOERPER + 0.1; ctx.fillStyle = t.linie; for (const [px, bis] of hoch) ctx.fillRect(px, y(bis), 2 / d, ho - y(bis));
  const trocken = 4 * halbMischung(w.mix)[0]; ctx.globalAlpha = 1; waagerecht(ctx, ho, 0, b, t.gitter); ctx.globalAlpha = 0.8; ctx.fillStyle = t.mess; ctx.fillRect(0, ho - trocken, b, trocken); ctx.globalAlpha = 1;
  alle.forEach((s, i) => {
    const mitte = x(s.hz), oben = y(s.teil(1).bis), bei = saitenHuelle(alle, i), n = Math.max(2, Math.round((ho - oben) / 1.5)), umriss = [];
    for (let k = 0; k <= n; k++) { const py = ho - (ho - oben) * k / n, [l, r] = bei(4.4 * ((ho - py) / (h - 20)) ** 2); umriss.unshift([mitte - 5 * l, py]); umriss.push([mitte + 5 * r, py]); }
    ctx.beginPath(); umriss.forEach(([px, py], k) => ctx[k ? 'lineTo' : 'moveTo'](px, py)); ctx.closePath();
    ctx.globalAlpha = TAT; ctx.fillStyle = t.linie; ctx.fill(); strich(ctx, t.linie, 1);
  });
  // Eine Zeile über den Spitzen; wo zwei Namen sich berührten, bleibt der tiefere.
  const zeile = Math.max(9, Math.min(...alle.map(s => y(s.teil(1).bis))) - 9); let frei = 0;
  ctx.textAlign = 'center'; ctx.fillStyle = t.zahl;
  for (const s of alle.toSorted((p, q) => p.hz - q.hz)) { const name = saitenName(s), halb = ctx.measureText(name).width / 2, mitte = x(s.hz); if (mitte - halb < frei) continue; frei = mitte + halb + 1; wort(ctx, name, mitte, zeile); }
  ring(ctx, t, x(alle[0].hz), y(alle[0].teil(1).bis));
}
const saitenMarke = {
  lage({b, h}, w, _ort, m, dt, z) {
    const stufen = m ? saitenStufen(m.jetzt) : [];
    if (!stufen.some(Boolean)) { z.stufen = null; return null; }
    // Hinauf sofort, hinab weich: Eine Stufe der Messung ist vier Dezibel hoch.
    const weich = 1 - Math.exp(-dt / 0.06), vor = z.stufen ?? stufen;
    z.stufen = stufen.map((s, i) => Math.max(s, vor[i] + (s - vor[i]) * weich));
    return saiten(w).flatMap((s, i) => [hzAnteil(s.hz) * b, saitenY(s.noch(z.stufen[i]), h)]);
  },
  male({ctx, h}, t, _w, p) { ctx.fillStyle = t.mess; for (let i = 0; i < p.length; i += 2) ctx.fillRect(p[i] - 1, p[i + 1], 2, h - 14 - p[i + 1]); },
};

/** Dichte: je Band ein Feld, waagerecht der Pegel, der ankommt, senkrecht der, der herauskommt. Die Fläche über der Geraden
 * ist, was das Band dazubekommt. Am Fuß ein Schlag: So schnell kommt das Leise danach wieder hoch. */
const dichteFeld = ({b, h}) => { const streifen = fuss(h, 31), ho = streifen.oben - 14, breit = (b - 8) / 3, links = i => i * (breit + 4); return {streifen, ho, breit, links, x: (i, db) => links(i) + (db + 72) / 72 * breit, y: db => klemme(-db / 72 * ho, 1, ho)}; };
function dichte(f, t, w) {
  const {ctx, b, h} = f, {streifen, ho, breit, links, x, y} = dichteFeld(f);
  ctx.textBaseline = 'alphabetic'; ctx.textAlign = 'center';
  ['Tiefen', 'Mitten', 'Höhen'].forEach((name, i) => {
    const l = links(i), aus = dichteLinie(w, i), quer = a => l + a * breit, gerade = a => (1 - a) * ho, kurve = a => y(aus(a * 72 - 72));
    for (const db of [-60, -48, -36, -24, -12]) { senkrecht(ctx, x(i, db), 0, ho, t.fein); waagerecht(ctx, y(db), l, l + breit, t.fein); }
    if (i) senkrecht(ctx, l - 2, 0, ho + 14, t.gitter);
    linie(ctx, 1, quer, gerade); koerper(ctx, l, l + breit, ho, t.linie, KOERPER / 2); zwischen(ctx, 96, quer, kurve, gerade, t.linie);
    linie(ctx, 1, quer, gerade); strich(ctx, t.mess, 1, 0.6, [3, 3]);
    linie(ctx, 96, quer, kurve); strich(ctx, t.linie); ctx.fillStyle = t.zahl; wort(ctx, name, l + breit / 2, ho + 10);
  });
  ring(ctx, t, x(1, -51), y(dichteLinie(w, 1)(-51)));
  if (!streifen.hoch) return;
  const ab = streifen.ab + 2, weit = b - 32, ort = ms => (ms + 40) / 540 * weit, hub = i => { const bei = dichteRueckkehr(w, i); return () => linie(ctx, Math.round(weit), a => a * weit, a => h - 3 - bei(a * 540 - 40) / 18 * (h - 4 - ab)); };
  waagerecht(ctx, streifen.oben + 1, 0, b, t.gitter); for (let i = 1; i < 6; i++) senkrecht(ctx, ort(i * 100), streifen.oben + 1, h, t.fein);
  ctx.globalAlpha = 0.7; ctx.fillStyle = t.mess; ctx.fillRect(Math.round(ort(0)), h - 2, Math.round(ort(DICHTE_SCHLAG) - ort(0)), 2); ctx.globalAlpha = 1;
  hub(1)(); koerper(ctx, 0, weit, h - 3, t.linie, TAT - 0.1); for (const i of [0, 2]) { hub(i)(); strich(ctx, t.linie, 1, 0.6); }
  hub(1)(); strich(ctx, t.linie); ctx.fillStyle = t.zahl; ctx.textAlign = 'right'; wort(ctx, '0,5 s', b - 3, h - 3);
}
const dichteMarke = {
  lage(f, w, _ort, m) {
    const {x, y} = dichteFeld(f), da = m ? dichteFuehler(m.jetzt) : [];
    return da.some(db => db > -72) ? da.flatMap((db, i) => db > -72 ? [x(i, db), y(db), y(dichteLinie(w, i)(db))] : [NaN, NaN, NaN]) : null;
  },
  male({ctx}, t, _w, p) {
    for (let i = 0; i < p.length; i += 3) {
      const [x, ein, aus] = p.slice(i, i + 3); if (Number.isNaN(x)) continue;
      if (ein - aus >= 1) senkrecht(ctx, x - 0.5, aus, ein, t.mess); ctx.fillStyle = t.mess; ctx.beginPath(); ctx.arc(x, aus, 2.6, 0, 2 * Math.PI); ctx.fill();
    }
  },
};

// Die beiden Einbauten oben (Weg des Clubfilters, Köpfe des Bandechos) und die Marke, die im Lauf darüber liegt.
import { SPURMARKEN as WEGMARKEN, filterWege, kopfschlaege } from './spureffekt-bewegung.js';
/** Was ein Spureffekt gerade misst, über seinem Bild (`MARKEN` in `seq-effektkette-bilder.js`). */
export const SPURMARKEN = Object.freeze({...WEGMARKEN, resonator: saitenMarke, density: dichteMarke});
/** Was im Bild auch ohne neuen Wert anders heißen kann: die Töne, wie das Stück sie schreibt. */
export const SPURNAMEN = Object.freeze({resonator: w => saiten(w).map(saitenName)});

/** Wo ein Bild den gemessenen Klang selbst zeigen kann (`KLANG` in `seq-effektkette-bilder.js`): sein Gang an der gemessenen Stelle
 * `jetzt` (`null`: wie eingestellt) und die Höhe seiner Dezibel. */
export const SPURKLANG = Object.freeze({
  clubFilter: {gang: (w, jetzt) => { const g = clubfilterGang(jetzt === null ? w : {...w, sweep: jetzt}); return hz => g.bei(bilinear(hz, g.hz, 96_000)).summe; }, y: ({h}) => { const ho = clubHoehe(h); return {y: clubY(ho), boden: ho}; }},
  vowel: {gang: (w, jetzt, bpm) => sprechGang(w, mund(w, jetzt ?? w.zeigt ?? 0, bpm)).bei, y: ({h}) => ({y: sprechY(h - 14), boden: h - 14})},
});
export const SPURMALER = Object.freeze({clubFilter: clubfilter, tapeEcho: bandecho, amplifier: verstaerker, frequencyShifter: frequenzschieber, grainCloud: koernerwolke,
  vowel: sprechen, resonator: klangkoerper, density: dichte});
