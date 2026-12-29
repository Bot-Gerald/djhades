// Das Notenbild des Reiters „Ideen“ und die Malspur: zwei Leinwände.
//
// Das Notenbild zeigt in Knochen, was auf der Spur steht, und in der Farbe der Spur, was vorgeschlagen wird: hinten als Bänder die Töne des
// Akkords, davor der Weg, den der Lauf durch sie nimmt.
const VIERTEL = 960, TAKT = 3840;
/** Platz für die Tonnamen links und die Taktzahlen oben, in Pixeln. */
const RAND = 30, KOPF = 14;
/** Auf Schlagspuren stehen links die Namen der Stimmen; höher als `ZEILE_HOCH` wird keine Zeile. */
const ZEILEN_RAND = 78, ZEILE_HOCH = 58;
const SCHRIFT = '11px Bahnschrift, "Segoe UI", sans-serif';
/**
 * Die Farben der Anzeige aus dem Stilblatt: Tinte für das, was steht, die Farbe der Spur für den Vorschlag, Bernstein für das, was klingt.
 */
const gelesen = new Map();
function tinten(e) {
  const zeichen = `${document.documentElement?.dataset.thema ?? ''}|${e.closest?.('.nt')?.style.getPropertyValue('--nt-farbe') ?? ''}`;
  if (gelesen.has(zeichen)) return gelesen.get(zeichen);
  const st = getComputedStyle(e), da = st.getPropertyValue('--nt-tinte').trim(), tinte = da || '216, 210, 195', familien = new Map();
  const t = { tinte: (a) => `rgba(${tinte}, ${a})`, farbe: st.getPropertyValue('--nt-farbe').trim() || `rgb(${tinte})`, jetzt: st.getPropertyValue('--nt-jetzt').trim() || '#e6a23c', grund: st.getPropertyValue('--nt-display').trim() || '#0e0e0d',
    familie: (f) => { if (!familien.has(f)) familien.set(f, (f && st.getPropertyValue(`--familie-${f}-display`).trim()) || `rgb(${tinte})`); return familien.get(f); } };
  if (da) gelesen.set(zeichen, t);
  return t;
}

function leinwand(e) {
  const c = e.getContext('2d', { alpha: true });
  let b = 0, h = 0, d = 1;
  return { c, get b() { return b; }, get h() { return h; }, get d() { return d; },
    passe(neuB, neuH) {
      const nd = Math.min(2, globalThis.devicePixelRatio || 1);
      if (neuB === b && neuH === h && nd === d) return false;
      b = neuB; h = neuH; d = nd; e.width = Math.max(1, Math.round(b * d)); e.height = Math.max(1, Math.round(h * d)); return true;
    } };
}
/** Die Buchstaben der Chorstimmen, von unten. */
const STIMMZEICHEN = 'BTAS';
/** Zwei Listen von oben nach unten, jeder Ton der kürzeren bekommt einen Partner: ohne Kreuzung, zusammen der kürzeste Weg. */
function ordne(kurz, lang) {
  const preis = kurz.map(() => new Array(lang.length).fill(Infinity)), paare = [];
  for (let i = 0; i < kurz.length; i++) for (let j = i; j < lang.length; j++) preis[i][j] = Math.min(j > i ? preis[i][j - 1] : Infinity, (i ? preis[i - 1][j - 1] : 0) + Math.abs(kurz[i].y - lang[j].y));
  for (let i = kurz.length - 1, j = lang.length - 1; i >= 0; i--, j--) { while (j > i && preis[i][j] === preis[i][j - 1]) j -= 1; paare.push([kurz[i], lang[j]]); }
  return paare;
}
/**
 * Wer singt weiter? Was anschlägt, kommt von dem her, was gerade endet, höchstens eine Viertel davor. Geht nur eine Stimme weiter, bleiben die
 * liegenden für sich.
 */
export function stimmwege(kisten) {
  const je = new Map(), wege = []; let offen = [];
  for (const k of [...kisten].sort((a, b) => a.start - b.start)) { const t = Math.round(k.start / 30); if (!je.has(t)) je.set(t, []); je.get(t).push(k); }
  for (const neu of je.values()) {
    const t = neu[0].start, frei = offen.filter((k) => k.ende <= t + 120 && t - k.ende <= VIERTEL), spaet = Math.max(...frei.map((k) => k.ende));
    const da = frei.filter((k) => spaet - k.ende <= 120).sort((a, b) => a.y - b.y); neu.sort((a, b) => a.y - b.y);
    wege.push(...(da.length <= neu.length ? ordne(da, neu) : ordne(neu, da).map(([x, y]) => [y, x])));
    offen = [...offen.filter((k) => k.ende > t + 120), ...neu];
  }
  return wege;
}
/** Eine geführte Stimme: jeder Ton geht in den nächsten; nach einer langen Pause setzt sie neu an. */
const stimmweg = (reihe) => reihe.flatMap((k, i) => (i && k.start - reihe[i - 1].ende <= VIERTEL ? [[reihe[i - 1], k]] : []));
/** Die Wege als Bögen: Wo eine Stimme weitergeht, schwingt sie von Ton zu Ton. */
function zug(c, wege, farbe, deckung, breite) {
  c.beginPath();
  for (const [v, k] of wege) {
    const y0 = v.y + v.h / 2, y1 = k.y + k.h / 2, d = Math.min(16, v.b / 2, k.b / 2), x0 = Math.min(v.x + v.b, k.x) - d, x1 = Math.max(v.x + v.b, k.x) + d, m = (x0 + x1) / 2;
    c.moveTo(x0, y0); c.bezierCurveTo(m, y0, m, y1, x1, y1);
  }
  c.strokeStyle = farbe; c.globalAlpha = deckung; c.lineWidth = breite; c.lineCap = 'round'; c.stroke(); c.globalAlpha = 1;
}
const runde = (c, x, y, b, h, r) => { c.beginPath(); c.roundRect(x, y, Math.max(0.5, b), h, Math.min(r, b / 2, h / 2)); };

/** @param {HTMLCanvasElement} e */
export function erstelleNotenbild(e) {
  const l = leinwand(e), ruhe = document.createElement('canvas'), rl = leinwand(ruhe), schild = document.createElement('canvas'), sl = leinwand(schild);
  let stand = null, zeichen = '', kasten = [], altKasten = [], marken = null, schmutzig = true, zuletzt = '', f = null, rand = RAND, zeilenhoehe = 0, frueher = false;
  /** Takt- und Viertelstriche mit den Taktzahlen oben; für beide Bilder dieselben. */
  function zeitlinien(c, jeTick, h) {
    const { laenge, abTakt } = stand, jeTakt = TAKT * jeTick, sprung = jeTakt >= 26 ? 1 : jeTakt >= 13 ? 2 : 4;
    c.textAlign = 'left';
    for (let t = 0; t <= laenge; t += VIERTEL) {
      const takt = t % TAKT === 0, x = rand + Math.round(t * jeTick);
      if (!takt && jeTick * VIERTEL < 14) continue;
      c.fillStyle = f.tinte(takt ? 0.17 : 0.06);
      c.fillRect(x, takt ? 0 : KOPF, 1, takt ? KOPF + h : h);
      if (takt && t < laenge && (t / TAKT) % sprung === 0) { c.fillStyle = f.tinte(0.62); c.fillText(String(abTakt + t / TAKT), x + 4, KOPF / 2 + 0.5); }
    }
    c.fillStyle = f.tinte(0.1); c.fillRect(rand, KOPF - 0.5, l.b - rand, 1);
  }
  /** Schlagspuren: je Stimme eine Zeile. Die gewählte trägt die Farbe, die anderen stehen in Knochen daneben. */
  function rechneZeilen() {
    f = tinten(e);
    const { alt, neu, laenge, zeilen, wahl } = stand, jeTick = (l.b - rand) / laenge;
    zeilenhoehe = Math.min(ZEILE_HOCH, (l.h - KOPF) / zeilen.length);
    const y = (z) => KOPF + z * zeilenhoehe, dick = Math.max(2, Math.min(9, jeTick * 150));
    rl.passe(l.b, l.h);
    const c = rl.c; c.setTransform(rl.d, 0, 0, rl.d, 0, 0); c.clearRect(0, 0, l.b, l.h);
    c.font = SCHRIFT; c.textBaseline = 'middle'; c.textAlign = 'left';
    zeilen.forEach((name, z) => {
      if (z === wahl) { c.fillStyle = f.farbe; c.globalAlpha = 0.14; c.fillRect(0, y(z), l.b, zeilenhoehe); c.globalAlpha = 1; c.fillRect(0, y(z), 3, zeilenhoehe); }
      else if (z % 2 === 0) { c.fillStyle = f.tinte(0.03); c.fillRect(0, y(z), l.b, zeilenhoehe); }
      if (zeilenhoehe >= 9) { c.fillStyle = f.tinte(z === wahl ? 1 : 0.62); c.fillText(name, 9, y(z) + zeilenhoehe / 2 + 0.5, rand - 12); }
    });
    zeitlinien(c, jeTick, zeilen.length * zeilenhoehe);
    const strich = (n) => { const h = (zeilenhoehe - 3) * (0.22 + 0.78 * n.staerke / 127); return { x: rand + n.start * jeTick + 1.5, y: y(n.ton) + zeilenhoehe - 1 - h, b: dick, h }; };
    for (const n of alt) { const k = strich(n); c.fillStyle = f.tinte(n.ton !== wahl ? 0.4 : stand.ersetzt ? 0.13 : 0.85); c.fillRect(k.x, k.y, k.b, k.h); }
    kasten = neu.map((n) => ({ ...strich(n), start: n.start, ende: n.start + n.dauer, s: n.staerke / 127 }));
    c.fillStyle = f.farbe;
    for (const k of kasten) { c.globalAlpha = 0.35 + 0.65 * k.s * k.s; c.fillRect(k.x, k.y, k.b, k.h); }
    c.globalAlpha = 1;
    schmutzig = false;
  }
  function rechne() {
    altKasten = []; marken = null;
    if (stand.zeilen) { rechneZeilen(); return; }
    f = tinten(e);
    const { alt, neu, laenge, tonart, inLeiter, tonNamen, teile = [], stimmen = null, still = [], bleibt = [] } = stand, w = l.b - RAND, h = l.h - KOPF;
    const alle = [...alt, ...neu, ...still, ...bleibt, ...(stimmen ?? [])].map((n) => n.ton), chor = neu.some((n) => n.stimme !== undefined);
    let tief = alle.length ? Math.min(...alle) - 1 : 48, hoch = alle.length ? Math.max(...alle) + 1 : 72;
    while (hoch - tief < 14) { hoch += 1; if (hoch - tief < 14) tief -= 1; }
    const zeile = h / (hoch - tief + 1), jeTick = w / laenge, y = (t) => KOPF + (hoch - t) * zeile;
    const nh = Math.max(3, Math.min(zeile - 1, 9));
    rl.passe(l.b, l.h);
    const c = rl.c; c.setTransform(rl.d, 0, 0, rl.d, 0, 0); c.clearRect(0, 0, l.b, l.h);
    c.font = SCHRIFT; c.textBaseline = 'middle'; c.textAlign = 'right';
    let frei = Infinity;
    for (let t = tief; t <= hoch; t++) {
      const grund = ((t % 12) + 12) % 12 === tonart.grundton, my = y(t) + zeile / 2;
      if (inLeiter(t)) { c.fillStyle = f.tinte(grund ? 0.075 : 0.028); c.fillRect(RAND, y(t) + 0.5, w, Math.max(1, zeile - 1)); }
      // Beschriftet wird der Grundton, bei Platz auch der Rest der Leiter.
      if ((grund || (inLeiter(t) && zeile >= 9)) && frei - my >= 11 && my > KOPF + 4) { c.fillStyle = f.tinte(grund ? 0.9 : 0.5); c.fillText(tonNamen(t), RAND - 5, my); frei = my; }
    }
    // Die Töne des Akkords als Bänder, so lang wie seine Stelle in der Folge: aus ihnen nimmt der Lauf seine Noten.
    c.fillStyle = f.farbe; c.globalAlpha = 0.13;
    for (const teil of teile) for (let t = tief; t <= hoch; t++) if (teil.klassen.has(((t % 12) + 12) % 12)) c.fillRect(RAND + teil.start * jeTick + 1, y(t) + 0.5, Math.max(1, teil.dauer * jeTick - 1), Math.max(1, zeile - 1));
    c.globalAlpha = 1;
    zeitlinien(c, jeTick, h);
    const kiste = (n) => ({ x: RAND + n.start * jeTick + 0.5, y: y(n.ton) + (zeile - nh) / 2, b: Math.max(2.5, n.dauer * jeTick - 1), h: nh });
    for (const n of bleibt) { const k = kiste(n); runde(c, k.x, k.y, k.b, k.h, 1.5); c.fillStyle = f.tinte(0.42); c.fill(); }
    if (chor) { chorbild(c, kiste); schmutzig = false; return; }
    for (const n of alt) { const k = kiste(n); runde(c, k.x, k.y, k.b, k.h, 1.5); c.fillStyle = f.tinte(frueher ? 0.8 : stimmen || stand.ersetzt ? 0.12 : 0.36); c.fill(); }
    if (stimmen) {
      // Die gewählte Spur steht vorn, die anderen dahinter; was sich unter der Kachel bewegt, leuchtet voll.
      const farben = new Map(), farbe = (x) => { if (!farben.has(x)) farben.set(x, f.familie(x)); return farben.get(x); };
      kasten = [...stimmen.map((n) => ({ n, deckung: n.vorn ? 0.95 : 0.5 })), ...neu.map((n) => ({ n, deckung: n.vorn ? 1 : 0.85 }))].sort((a, b) => a.deckung - b.deckung)
        .map(({ n, deckung }) => ({ ...kiste(n), start: n.start, ende: n.start + n.dauer, vorn: n.vorn, deckung, farbe: farbe(n.familie) }));
      for (const k of kasten) { runde(c, k.x, k.y, k.b, k.h, 1.5); c.globalAlpha = k.deckung; c.fillStyle = k.farbe; c.fill(); }
      // Was auf der gewählten Spur lange liegt, gehört zu Stimmen: Man sieht, wie sie von Akkord zu Akkord gehen.
      const lang = kasten.filter((k) => k.vorn && k.ende - k.start >= VIERTEL);
      if (lang.length) zug(c, stimmwege(lang), lang[0].farbe, 0.6, 1);
      c.globalAlpha = 1; schmutzig = false;
      return;
    }
    kasten = neu.map((n) => ({ ...kiste(n), start: n.start, ende: n.start + n.dauer, s: n.staerke / 127 }));
    altKasten = alt.map((n) => ({ ...kiste(n), start: n.start, ende: n.start + n.dauer }));
    // Der Weg des Laufs: von Note zu Note, solange immer nur eine klingt.
    if (kasten.length > 2 && kasten.every((k, i) => !i || k.start > kasten[i - 1].start)) {
      c.beginPath(); kasten.forEach((k, i) => { const my = k.y + k.h / 2; if (i) c.lineTo(k.x, my); else c.moveTo(k.x, my); c.lineTo(k.x + k.b, my); });
      c.strokeStyle = f.farbe; c.globalAlpha = frueher ? 0.12 : 0.34; c.lineWidth = 1; c.lineJoin = 'round'; c.stroke();
    }
    for (const k of kasten) { runde(c, k.x, k.y, k.b, k.h, 1.5); c.globalAlpha = (0.3 + 0.7 * k.s * k.s) * (frueher ? 0.25 : 1); c.fillStyle = f.farbe; c.fill(); }
    c.globalAlpha = 1;
    schmutzig = false;
  }
  /** Der Sopran leuchtet am hellsten. Hört man das Alte, steht es vorn. */
  function chorbild(c, kiste) {
    const mit = (n) => ({ ...kiste(n), start: n.start, ende: n.start + n.dauer, stimme: n.stimme }), reihen = (liste) => { const r = [[], [], [], []]; for (const k of liste) r[k.stimme].push(k); return r; };
    const stumm = (stand.still ?? []).map(mit), weg = frueher ? 0.8 : stand.ersetzt ? 0.2 : 0.42, kraft = frueher ? 0.28 : 1; altKasten = stand.alt.map(mit); kasten = stand.neu.map(mit);
    for (const k of altKasten) { runde(c, k.x, k.y, k.b, k.h, 1.5); c.fillStyle = f.tinte(weg); c.fill(); }
    zug(c, stimmwege(altKasten), f.tinte(1), weg + 0.08, frueher ? 1.6 : 1);
    for (const k of stumm) { runde(c, k.x + 0.5, k.y + 0.5, k.b - 1, k.h - 1, 1.5); c.strokeStyle = f.farbe; c.globalAlpha = 0.4 * kraft; c.lineWidth = 1; c.stroke(); }
    const singt = reihen(kasten), schweigt = reihen(stumm);
    zug(c, schweigt.flatMap(stimmweg), f.farbe, 0.4 * kraft, 1); zug(c, singt.flatMap(stimmweg), f.farbe, 0.8 * kraft, 1.6);
    for (const k of kasten) { runde(c, k.x, k.y, k.b, k.h, 1.5); c.globalAlpha = (k.stimme === 3 ? 1 : 0.72) * kraft; c.fillStyle = f.farbe; c.fill(); }
    c.globalAlpha = 1;
    if (frueher) return;
    // Der Buchstabe sitzt auf dem Anfang der Stimme; liegen zwei zu dicht, rückt der untere daneben.
    const l = []; let davor = null;
    for (let i = 3; i >= 0; i--) {
      const k = singt[i][0] ?? schweigt[i][0]; if (!k) continue;
      const y = k.y + k.h / 2, x = davor && Math.abs(y - davor.y) < 15 ? davor.x + 16 : k.x + 8; davor = { x, y, i, an: singt[i].length > 0 }; l.push(davor);
    }
    if (l.length) { maleMarken(l); legeMarken(c); }
  }
  /** Die Buchstaben auf einem eigenen Schild: Je Bild wird es nur kopiert, denn sie liegen auch über dem, was gerade klingt. */
  function maleMarken(liste) {
    const x0 = Math.floor(Math.min(...liste.map((m) => m.x)) - 9), y0 = Math.floor(Math.min(...liste.map((m) => m.y)) - 9), b = Math.ceil(Math.max(...liste.map((m) => m.x)) + 9) - x0, h = Math.ceil(Math.max(...liste.map((m) => m.y)) + 9) - y0, c = sl.c;
    sl.passe(b, h); c.setTransform(sl.d, 0, 0, sl.d, -x0 * sl.d, -y0 * sl.d); c.clearRect(x0, y0, b, h);
    c.font = `600 ${SCHRIFT}`; c.textAlign = 'center'; c.textBaseline = 'middle'; c.lineWidth = 1;
    for (const { x, y, i, an } of liste) {
      c.beginPath(); c.arc(x, y, 7.5, 0, 2 * Math.PI); c.fillStyle = an ? f.farbe : f.grund; c.fill(); c.strokeStyle = an ? f.grund : f.farbe; c.stroke();
      c.fillStyle = an ? f.grund : f.farbe; c.fillText(STIMMZEICHEN[i], x, y + 0.5);
    }
    marken = { x: x0, y: y0, b, h };
  }
  const legeMarken = (c) => c.drawImage(schild, marken.x, marken.y, marken.b, marken.h);
  return {
    /**
     * `{ alt, neu, laenge, tonart, inLeiter, tonNamen, abTakt, ersetzt, teile }`; Zeiten ab dem Beginn des Bereichs, `teile` sind die Akkorde der
     * Folge (`{ start, dauer, klassen }`). Trägt `neu` je Note ihre `stimme` (0 Bass bis 3 Sopran), stehen Linien da; `still` sind Stimmen, die
     * auf dieser Spur schweigen, `bleibt` ist, was der Vorschlag nie ersetzt. Mit `stimmen` die Tonspuren des Stücks: jede Note mit `familie` und
     * `vorn`; `alt` ist dann, was wegfiele, `neu`, was käme.
     */
    setze(s) {
      const z = JSON.stringify([s, s.teile?.map((x) => [...x.klassen])]), gleich = z === zeichen && f === tinten(e); stand = s;
      if (!gleich) { zeichen = z; rand = s.zeilen ? ZEILEN_RAND : RAND; schmutzig = true; zuletzt = ''; }
    },
    /** Welche Zeile liegt an dieser Höhe? −1 im Kopf, unter der letzten und in der Tonansicht. */
    zeileBei(y) { const z = stand?.zeilen && zeilenhoehe ? Math.floor((y - KOPF) / zeilenhoehe) : -1; return z >= 0 && z < stand.zeilen.length ? z : -1; },
    /** Welche Zeit liegt an dieser Breite? In Ticks ab dem Beginn des Bereichs; null über dem Rand mit den Namen. */
    tickBei(x) { return !stand || x < rand || l.b <= rand ? null : Math.min(stand.laenge - 1, (x - rand) / (l.b - rand) * stand.laenge); },
    groesse(b, h) { if (l.passe(b, h)) { schmutzig = true; zuletzt = ''; } },
    /** `ort`: gehörte Stelle im Bereich in Ticks, oder null. `klingt`: klingen die Vorschläge mit? `vorher`: Es klingt, was sie ersetzen würden. */
    zeichne(ort, klingt, vorher = false) {
      if (!stand || l.b <= rand || l.h <= KOPF) return;
      if (vorher !== frueher) { frueher = vorher; schmutzig = true; }
      const x = ort === null ? -1 : rand + Math.round(ort / stand.laenge * (l.b - rand) * 2) / 2, marke = `${x}:${klingt}:${vorher}`;
      if (!schmutzig && marke === zuletzt) return;
      zuletzt = marke;
      if (schmutzig) rechne();
      const c = l.c; c.setTransform(1, 0, 0, 1, 0, 0); c.clearRect(0, 0, e.width, e.height); c.drawImage(ruhe, 0, 0);
      if (ort === null) return;
      c.setTransform(l.d, 0, 0, l.d, 0, 0);
      // Der klingende Ton leuchtet auf und fällt in einem Achtel zurück.
      if (klingt) for (const k of vorher ? altKasten : kasten) {
        if (ort < k.start || ort > k.ende + 480) continue;
        runde(c, k.x, k.y, k.b, k.h, 1.5); c.globalAlpha = ort <= k.ende ? 1 : 1 - (ort - k.ende) / 480; c.fillStyle = f.jetzt; c.fill(); c.globalAlpha = 1;
      }
      if (klingt && marken) legeMarken(c);
      c.fillStyle = f.jetzt; c.fillRect(x - 0.5, 0, 1, l.h);
    },
  };
}

/**
 * Die Malspur. `aendert(reihe, fertig)` kommt bei jedem Strich; `fertig` am Ende.
 * @param {HTMLCanvasElement} e
 */
export function erstelleMalspur(e, { aendert }) {
  const l = leinwand(e);
  let reihe = [100], wahl = 0, jetzt = -1, fokus = false, strich = null;
  function zeichne() {
    if (!l.b || !l.h) return;
    const c = l.c, w = l.b / reihe.length, h = l.h;
    c.setTransform(l.d, 0, 0, l.d, 0, 0); c.clearRect(0, 0, l.b, h);
    const f = tinten(e);
    // Linien bei Akzent (120) und bei halbem Anschlag, dieselben Marken wie im Schrittfeld; ein Strich je Zählzeit.
    for (const v of [120, 64]) { c.fillStyle = f.tinte(v === 120 ? 0.16 : 0.07); c.fillRect(0, Math.round(h * (1 - v / 127)), l.b, 1); }
    reihe.forEach((v, i) => {
      const x = i * w, an = i === jetzt, akzent = v >= 120, b = Math.max(4, Math.min(24, w * 0.58)), bx = Math.round(x + (w - b) / 2);
      if (i && i % 4 === 0) { c.fillStyle = f.tinte(0.17); c.fillRect(Math.round(x), 0, 1, h); }
      if (an) { c.globalAlpha = 0.13; c.fillStyle = f.jetzt; c.fillRect(x, 0, w, h); c.globalAlpha = 1; }
      if (v) {
        const y = Math.round(h - (v / 127) * (h - 2));
        c.fillStyle = an ? f.jetzt : f.farbe; c.globalAlpha = an ? 0.6 : akzent ? 0.62 : 0.3; c.fillRect(bx, y, b, h - y);
        c.globalAlpha = an || akzent ? 1 : 0.85; c.fillRect(bx, y, b, 2); c.globalAlpha = 1;
      } else { c.fillStyle = f.tinte(0.3); c.fillRect(Math.round(x + w / 2) - 2, h - 3, 4, 1.5); }
      if (fokus && i === wahl) { c.strokeStyle = f.tinte(1); c.lineWidth = 1.5; c.strokeRect(x + 1.75, 0.75, w - 3.5, h - 1.5); }
    });
  }
  const sage = () => {
    const v = reihe[wahl];
    e.setAttribute('aria-valuenow', String(v)); e.setAttribute('aria-valuetext', `Schritt ${wahl + 1} von ${reihe.length}: ${v ? `Anschlag ${v}${v >= 120 ? ', Akzent' : ''}` : 'Pause'}`);
  };
  const setze = (i, v) => { if (reihe[i] === v) return false; reihe = reihe.with(i, v); return true; };
  const wertBei = (y) => { const a = 1 - (y - 1) / (l.h - 2); return a < 0.1 ? 0 : Math.max(12, Math.min(127, Math.round(a * 127))); };
  e.addEventListener('pointerdown', (ev) => {
    if (ev.button !== 0 && ev.button !== 2) return;
    ev.preventDefault(); e.focus({ preventScroll: true });
    const r = e.getBoundingClientRect(), i = Math.max(0, Math.min(reihe.length - 1, Math.floor((ev.clientX - r.left) / r.width * reihe.length)));
    strich = { zeiger: ev.pointerId, r, i, y0: ev.clientY, x0: ev.clientX, war: reihe[i], loesche: ev.button === 2, bewegt: false, vorher: i };
    e.setPointerCapture(ev.pointerId); wahl = i;
    if (strich.loesche ? setze(i, 0) : strich.war === 0 && setze(i, wertBei(ev.clientY - r.top) || 96)) aendert(reihe, false);
    sage(); zeichne();
  });
  e.addEventListener('pointermove', (ev) => {
    if (!strich || ev.pointerId !== strich.zeiger) return;
    if (!strich.bewegt && Math.hypot(ev.clientX - strich.x0, ev.clientY - strich.y0) < 3) return;
    strich.bewegt = true;
    const i = Math.max(0, Math.min(reihe.length - 1, Math.floor((ev.clientX - strich.r.left) / strich.r.width * reihe.length)));
    const v = strich.loesche ? 0 : wertBei(ev.clientY - strich.r.top);
    // Ein schneller Strich überspringt keine Schritte.
    let anders = false; const s = Math.sign(i - strich.vorher) || 1;
    for (let j = strich.vorher; ; j += s) { anders = setze(j, v) || anders; if (j === i) break; }
    strich.vorher = i; wahl = i;
    if (anders) { aendert(reihe, false); sage(); zeichne(); }
  });
  const ende = (ev) => {
    if (!strich || ev.pointerId !== strich.zeiger) return;
    const s = strich; strich = null;
    // Ein Klick ohne Zug nimmt einen Schlag wieder weg.
    if (!s.bewegt && !s.loesche && s.war !== 0) setze(s.i, 0);
    aendert(reihe, true); sage(); zeichne();
  };
  e.addEventListener('pointerup', ende); e.addEventListener('pointercancel', ende);
  e.addEventListener('contextmenu', (ev) => ev.preventDefault());
  e.addEventListener('focus', () => { fokus = e.matches(':focus-visible'); zeichne(); });
  e.addEventListener('blur', () => { fokus = false; zeichne(); });
  e.addEventListener('keydown', (ev) => {
    const n = reihe.length, v = reihe[wahl], schritt = ev.shiftKey ? 1 : 8;
    fokus = true;
    if (ev.key === 'ArrowRight') wahl = (wahl + 1) % n; else if (ev.key === 'ArrowLeft') wahl = (wahl + n - 1) % n;
    else if (ev.key === 'Home') wahl = 0; else if (ev.key === 'End') wahl = n - 1;
    else if (ev.key === 'ArrowUp') setze(wahl, Math.min(127, (v || 40) + schritt)); else if (ev.key === 'ArrowDown') setze(wahl, v - schritt < 12 ? 0 : v - schritt);
    else if (ev.key === ' ' || ev.key === 'Enter') setze(wahl, v ? 0 : 96); else if (ev.key === 'Delete' || ev.key === 'Backspace') setze(wahl, 0);
    else return;
    ev.preventDefault(); ev.stopPropagation(); if (reihe[wahl] !== v || ['ArrowUp', 'ArrowDown', ' ', 'Enter', 'Delete', 'Backspace'].includes(ev.key)) aendert(reihe, true);
    sage(); zeichne();
  });
  return {
    setze(r) { reihe = r; wahl = Math.min(wahl, r.length - 1); sage(); zeichne(); },
    groesse(b, h) { if (l.passe(b, h)) zeichne(); },
    schritt(i) { if (i !== jetzt) { jetzt = i; zeichne(); } },
  };
}
