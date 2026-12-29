// Spielt die Tracks: je einer als ganze Datei, die der Browser stückweise holt. Dazu die gehörte Stelle, glatt genug für 60 Bilder in der
// Sekunde, und das gemessene Spektrum.
/** So viele Bänder hat das Spektrum. */
export const BAENDER = 40;

/** Auf dem iPhone wird nicht gemessen. */
export const MISST = !(/iPhone|iPad|iPod/.test(navigator.userAgent) || (/Mac/.test(navigator.userAgent) && navigator.maxTouchPoints > 1));

/** `adresse(kennung)`: wo die Tondatei liegt. `beiStand()`: Es läuft etwas anderes, nichts mehr, oder es lädt noch. `beiEnde(kennung)`: Der Track ist aus. */
export function erstelleSpieler({ adresse, beiStand, beiEnde }) {
  const ton = new Audio(), werte = new Float32Array(BAENDER);
  let dies = null, will = false, ctx = null, messer = null, regler = null, probe = null, grenzen = null, gezeigt = 0, zuletzt = 0, laut = 1, abgerissen = null;
  ton.preload = 'none';
  for (const w of ['playing', 'pause', 'waiting', 'canplay', 'seeking']) ton.addEventListener(w, () => beiStand());
  ton.addEventListener('ended', () => { will = false; const k = dies; beiStand(); beiEnde(k); });
  // Reißt das Netz ab, ist das Tonelement verbraucht: Der nächste Druck lädt den Track neu und macht an derselben Stelle weiter.
  ton.addEventListener('error', () => { if (ton.getAttribute('src')) { will = false; abgerissen = { k: dies, sek: gezeigt }; dies = null; beiStand(); } });

  function verbinde() {
    if (ctx || !MISST) return;
    ctx = new AudioContext({ latencyHint: 'playback' });
    messer = ctx.createAnalyser(); messer.fftSize = 4096; messer.smoothingTimeConstant = 0; probe = new Float32Array(messer.frequencyBinCount);
    const je = ctx.sampleRate / messer.fftSize; grenzen = Array.from({ length: BAENDER + 1 }, (_, i) => 38 * (15000 / 38) ** (i / BAENDER) / je);
    // Der Regler sitzt hinter der Messung: Leise gestellt bleibt das Spektrum, wie es ist.
    regler = ctx.createGain(); regler.gain.value = laut;
    ctx.createMediaElementSource(ton).connect(messer).connect(regler).connect(ctx.destination);
  }
  const s = {
    get dies() { return dies; },
    get laeuft() { return will && !ton.paused; },
    get will() { return will; },
    get laedt() { return will && ton.readyState < 3; },
    get riss() { return !!abgerissen; },
    /** Von 0 bis 1. */
    set laut(wie) { laut = wie; if (regler) regler.gain.setTargetAtTime(wie, ctx.currentTime, 0.02); },
    async spiele(k, ab) {
      if (k !== dies) { if (ab === undefined && abgerissen?.k === k) ab = abgerissen.sek; dies = k; ton.src = adresse(k); gezeigt = 0; }
      abgerissen = null;
      if (ab !== undefined) s.springe(ab);
      will = true; verbinde(); void ctx?.resume(); beiStand();
      try { await ton.play(); } catch (fehler) { if (fehler.name !== 'AbortError' && will) { will = false; beiStand(); } }
    },
    halte() { will = false; ton.pause(); beiStand(); },
    springe(sek) { gezeigt = sek; ton.currentTime = sek; },
    /** Die Zeit des Tonelements ruckelt um ein paar Millisekunden; hier läuft sie glatt. */
    zeit() {
      const jetzt = performance.now(), ist = ton.currentTime - (ctx?.outputLatency || 0);
      if (!s.laeuft || ton.seeking || ton.readyState < 3) { zuletzt = jetzt; return gezeigt = Math.max(0, ton.seeking ? gezeigt : ist); }
      gezeigt += (jetzt - zuletzt) / 1000; zuletzt = jetzt;
      const daneben = ist - gezeigt; gezeigt = Math.abs(daneben) > 0.12 ? ist : gezeigt + daneben * 0.06;
      return Math.max(0, gezeigt);
    },
    /** Die Bänder von 0 bis 1, vom Bass bis zu den Höhen; `null`, wo nicht gemessen wird. */
    spektrum() {
      if (!messer || !s.laeuft) return null;
      messer.getFloatFrequencyData(probe);
      for (let i = 0; i < BAENDER; i += 1) {
        let e = 0, n = 0;
        for (let j = Math.floor(grenzen[i]); j < Math.max(Math.floor(grenzen[i]) + 1, grenzen[i + 1]); j += 1) { e += 10 ** (probe[j] / 10); n += 1; }
        werte[i] = Math.min(1, Math.max(0.03, (10 * Math.log10(e / n + 1e-12) + 32 * i / BAENDER + 72) / 52));
      }
      return werte;
    },
  };
  return s;
}
