//! Reine Rechnung: keine Uhr, kein Windows, keine Allokation. Läuft im Tonfaden.
//!
//! Die Regel in einem Satz: doppelt so viel, wie der schlimmste Halt der letzten 30 Sekunden verbraucht hat, mindestens
//! zwei und höchstens zehn Perioden.
//!
//! In Ruhe klingt eine Taste darum ohne zusätzliche Verzögerung. Hält Windows den Faden an oder dauern Blöcke zu lange, sinkt
//! der Füllstand tiefer, und der Vorrat wächst sofort mit.

/// Unter dem kleinsten Vorrat liegt immer noch dieser Rest. Holt das Gerät auch ihn, hat es Stille gespielt: Ein leerer Puffer
/// ist damit der Beweis für ein hörbares Loch, nicht nur der Verdacht.
const SOCKEL_MS: u32 = 2;
/// Der Vorrat in Ruhe, so viel wie Windows von sich aus gibt.
const GRUND_MS: u32 = 20;
/// Der größte Vorrat.
const HOCH_MS: u32 = 100;

/// Das Gedächtnis: so viele Fächer zu je einer Sekunde, jedes mit dem größten Verbrauch seiner Zeit.
const FAECHER: usize = 30;
const FACH_MS: u32 = 1000;
/// Reißt der Ton noch einmal, bevor eine halbe Stunde Ruhe war, hält das Gedächtnis
/// sofort sechzehnmal so lange (acht Minuten). Schritt für Schritt gedehnt, ließe
/// es verstreute Halte fast alle durch.
const RUHE_SEKUNDEN: u32 = 1800;
/// Als Zweierpotenz.
const DEHNUNG: u32 = 4;
/// Schuftet der Rechner, rechnet der Vorrat vorsorglich mit einem Halt von so vielen Perioden. Doppelt genommen sind das 82 ms.
/// Jede gespielte Taste klingt um den Vorrat später.
pub(crate) const VORSORGE_PERIODEN: u32 = 4;
/// Abgebaut wird langsam, eine Periode alle zwei Sekunden.
const ABBAU_MS: u32 = 2000;

/// Knapp und leer melden sich einmal, nicht bei jedem Blick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lage {
    Ruhig,
    /// Weniger als eine Periode übrig: Gehört hat man nichts, viel hat nicht gefehlt.
    Knapp,
    Leer,
}

/// Der Vorrat zählt in ganzen Perioden, dazu der Sockel; Füllstände sind Frames.
#[derive(Debug, Clone)]
pub(crate) struct Vorrat {
    periode: u32,
    periode_ns: u64,
    sockel: u32,
    grund: u32,
    hoch: u32,
    soll: u32,
    stand: u32,
    /// Der höchste Stand, seit er zuletzt voll war. Der Abstand dazu ist der Verbrauch.
    gipfel: u32,
    faecher: [u8; FAECHER],
    fach: usize,
    fach_perioden: u32,
    im_fach: u32,
    dehnung: u32,
    /// Sekunden, seit ein Halt zuletzt mehr verbrauchte, als der kleinste Vorrat trägt.
    ruhe: u32,
    abbau_perioden: u32,
    seit_abbau: u32,
}

impl Vorrat {
    /// `None`, wenn die Zahlen des Geräts keinen Sinn ergeben oder sein Puffer nicht einmal den kleinsten Vorrat fasst.
    pub(crate) fn neu(periode: u32, abtastrate: u32, puffer: u32) -> Option<Self> {
        if periode == 0 || abtastrate == 0 {
            return None;
        }
        let frames = |ms: u32| u64::from(ms) * u64::from(abtastrate) / 1000;
        let perioden = |ms: u32| u32::try_from(frames(ms).div_ceil(u64::from(periode))).ok();
        let sockel = u32::try_from(frames(SOCKEL_MS)).ok()?;
        let grund = perioden(GRUND_MS)?.max(2);
        let platz = puffer.checked_sub(sockel)? / periode;
        if platz < grund {
            return None;
        }
        Some(Self {
            periode,
            periode_ns: u64::from(periode) * 1_000_000_000 / u64::from(abtastrate),
            sockel,
            grund,
            hoch: perioden(HOCH_MS)?.clamp(grund, platz),
            soll: grund,
            stand: 0,
            gipfel: 0,
            faecher: [1; FAECHER],
            fach: 0,
            fach_perioden: perioden(FACH_MS)?.max(1),
            im_fach: 0,
            dehnung: 0,
            ruhe: RUHE_SEKUNDEN,
            abbau_perioden: perioden(ABBAU_MS)?.max(1),
            seit_abbau: 0,
        })
    }

    pub(crate) fn sockel(&self) -> u32 {
        self.sockel
    }

    /// Der Vorrat, auf den gerade gefüllt wird, in Frames.
    pub(crate) fn soll_frames(&self) -> u32 {
        self.sockel + self.soll * self.periode
    }

    pub(crate) fn stand(&self) -> u32 {
        self.stand
    }

    /// Ob jetzt ein Block gerechnet wird: Es fehlt einer bis zum Soll, und die Quelle ist so weit. Ist sie es nicht,
    /// wartet er lieber auf ihre Noten, solange mehr als der kleinste Vorrat da ist.
    pub(crate) fn rechnet(&self, bereit: impl FnOnce() -> bool) -> bool {
        let danach = self.stand + self.periode;
        danach <= self.soll_frames()
            && (danach <= self.sockel + self.grund * self.periode || bereit())
    }

    /// Ein Blick ins Gerät: Dort liegen noch `fuellstand` Frames. `vorsorge` ist ein Verbrauch in Perioden, mit dem der
    /// Steuerpfad rechnet, bevor er eintritt (der Rechner ist voll ausgelastet), 0 ohne. `fest`: Ein zweiter Ausgang oder das
    /// Mithören hängt am selben Takt, der Vorrat bleibt klein.
    pub(crate) fn blick(&mut self, fuellstand: u32, vorsorge: u32, fest: bool) -> Lage {
        let lage = if fuellstand == 0 && self.stand > 0 {
            Lage::Leer
        } else if fuellstand < self.periode && self.stand >= self.periode {
            Lage::Knapp
        } else {
            Lage::Ruhig
        };
        let verbrauch = if lage == Lage::Leer {
            if self.ruhe < RUHE_SEKUNDEN {
                self.dehnung = DEHNUNG;
            }
            // Wie viel wirklich gefehlt hat, sagt ein leerer Puffer nicht.
            self.hoch
        } else {
            self.gipfel
                .saturating_sub(fuellstand)
                .div_ceil(self.periode)
        };
        if verbrauch > self.grund {
            self.ruhe = 0;
        }
        self.merke(verbrauch.max(vorsorge));
        self.stand = fuellstand;
        self.stelle(fest);
        lage
    }

    /// Ein Block liegt im Gerät, `dauer_ns` hat er gebraucht. War das fast seine ganze Periode, ist der nächste zu lange nah:
    /// Dann wächst der Vorrat, bevor etwas fehlt.
    pub(crate) fn geschrieben(&mut self, dauer_ns: u64) {
        self.stille_geschrieben(self.periode);
        if dauer_ns.saturating_mul(100) > self.periode_ns.saturating_mul(85) {
            let ganze = dauer_ns.div_ceil(self.periode_ns.max(1));
            self.merke(u32::try_from(ganze).unwrap_or(u32::MAX).saturating_add(1));
        }
        self.zeit_vergeht();
    }

    pub(crate) fn stille_geschrieben(&mut self, frames: u32) {
        self.stand = self.stand.saturating_add(frames);
        self.gipfel = self.gipfel.max(self.stand).min(self.soll_frames());
    }

    /// Der Füllstand im Anlauf, ohne daraus etwas zu lernen.
    pub(crate) fn steht_bei(&mut self, fuellstand: u32) {
        self.stand = fuellstand;
    }

    fn merke(&mut self, verbrauch: u32) {
        let wert = u8::try_from(verbrauch).unwrap_or(u8::MAX);
        if let Some(fach) = self.faecher.get_mut(self.fach) {
            *fach = (*fach).max(wert);
        }
    }

    /// Die Uhr sind die gerechneten Blöcke: Im Mittel ist jeder eine Periode lang.
    fn zeit_vergeht(&mut self) {
        self.seit_abbau = self.seit_abbau.saturating_add(1);
        self.im_fach += 1;
        if self.im_fach < self.fach_perioden << self.dehnung {
            return;
        }
        self.im_fach = 0;
        self.fach = (self.fach + 1) % FAECHER;
        if let Some(fach) = self.faecher.get_mut(self.fach) {
            *fach = 1;
        }
        self.ruhe = self.ruhe.saturating_add(1 << self.dehnung);
        if self.ruhe >= RUHE_SEKUNDEN {
            self.dehnung = 0;
        }
    }

    fn stelle(&mut self, fest: bool) {
        let schlimmster = self.faecher.iter().copied().max().unwrap_or(1);
        let bedarf = (u32::from(schlimmster) * 2).clamp(self.grund, self.hoch);
        if fest {
            self.soll = self.grund;
        } else if bedarf >= self.soll {
            self.soll = bedarf;
            self.seit_abbau = 0;
        } else if self.seit_abbau >= self.abbau_perioden {
            self.soll -= 1;
            self.seit_abbau = 0;
        }
        self.gipfel = self.gipfel.min(self.soll_frames());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const P: u32 = 480;

    fn vorrat() -> Vorrat {
        let mut v = Vorrat::neu(P, RATE, 9600).expect("200 ms fassen jeden Vorrat");
        v.stille_geschrieben(v.soll_frames());
        v
    }

    /// Ein Gerät, das alle 10 ms eine Periode holt, und der Faden davor, so wie `strom.rs` ihn fährt. Zeit in Mikrosekunden.
    /// `loecher` zählt das Gerät selbst; `gemeldet` ist, was der Vorrat davon bemerkt.
    struct Bahn {
        v: Vorrat,
        im_geraet: u32,
        jetzt: u64,
        naechste: u64,
        /// Kommt das Ereignis, während er rechnet, weckt es ihn gleich danach.
        ereignis: bool,
        vorsorge: u32,
        still: bool,
        loecher: u32,
        gemeldet: u32,
        knapp: u32,
        soll_max: u32,
        geschrieben: u64,
        plan_bis: u64,
        ohne_plan: u32,
    }

    impl Bahn {
        fn neu() -> Self {
            let v = vorrat();
            Self {
                im_geraet: v.stand(),
                v,
                jetzt: 0,
                naechste: 10_000,
                ereignis: false,
                vorsorge: 0,
                still: false,
                loecher: 0,
                gemeldet: 0,
                knapp: 0,
                soll_max: 0,
                geschrieben: 0,
                plan_bis: u64::MAX,
                ohne_plan: 0,
            }
        }

        fn vergeht(&mut self, us: u64) {
            let bis = self.jetzt + us;
            while self.naechste <= bis {
                let reicht = self.im_geraet >= P;
                self.loecher += u32::from(!reicht && !self.still);
                self.still = !reicht;
                self.im_geraet = self.im_geraet.saturating_sub(P);
                self.naechste += 10_000;
                self.ereignis = true;
            }
            self.jetzt = bis;
        }

        fn blick(&mut self) {
            match self.v.blick(self.im_geraet, self.vorsorge, false) {
                Lage::Leer => self.gemeldet += 1,
                Lage::Knapp => self.knapp += 1,
                Lage::Ruhig => {}
            }
            self.soll_max = self.soll_max.max(self.v.soll);
        }

        /// Ein Aufwachen beim nächsten Ereignis. `vorher` hält den Faden davor an, `darin` mitten im ersten Block; `block` ist
        /// die Rechenzeit je Block.
        fn runde(&mut self, vorher: u64, darin: u64, block: u64) {
            let warten = if self.ereignis {
                0
            } else {
                self.naechste.saturating_sub(self.jetzt)
            };
            self.vergeht(warten + 200 + vorher);
            self.ereignis = false;
            self.blick();
            for n in 0..2 {
                let bereit = self.jetzt < self.plan_bis;
                if !self.v.rechnet(|| bereit) {
                    break;
                }
                self.ohne_plan += u32::from(!bereit);
                let dauer = block + if n == 0 { darin } else { 0 };
                self.vergeht(dauer);
                self.blick();
                if self.v.stand() == 0 {
                    self.im_geraet += self.v.sockel();
                    self.v.stille_geschrieben(self.v.sockel());
                }
                self.im_geraet += P;
                self.geschrieben += 1;
                self.v.geschrieben(dauer * 1000);
            }
        }

        fn bis(&mut self, sekunden: u64, block: u64, mut halt: impl FnMut(u64) -> (u64, u64)) {
            let ende = self.jetzt + sekunden * 1_000_000;
            while self.jetzt < ende {
                let (vorher, darin) = halt(self.jetzt);
                self.runde(vorher, darin, block);
            }
        }
    }

    const RUHE: fn(u64) -> (u64, u64) = |_| (0, 0);

    /// Hält den Faden alle `abstand_ms` einmal für `dauer_ms` an, vor dem Aufwachen oder mitten im Block.
    fn alle(abstand_ms: u64, dauer_ms: u64, im_block: bool) -> impl FnMut(u64) -> (u64, u64) {
        let mut dran = abstand_ms * 1000;
        move |jetzt| {
            if jetzt < dran {
                return (0, 0);
            }
            dran = jetzt + abstand_ms * 1000;
            let dauer = dauer_ms * 1000;
            if im_block { (0, dauer) } else { (dauer, 0) }
        }
    }

    #[test]
    fn in_ruhe_bleibt_es_bei_zwei_perioden_wie_windows_sie_gibt() {
        let mut b = Bahn::neu();
        b.bis(60, 3_000, RUHE);
        assert_eq!((b.v.soll, b.soll_max), (2, 2));
        assert_eq!(b.v.soll_frames(), 1056, "22 ms bei 48 kHz");
        assert_eq!((b.loecher, b.gemeldet, b.knapp), (0, 0, 0));
        // Kein Block zu viel und keiner zu wenig: sechzig Sekunden Ton in sechzig Sekunden.
        assert!((5995..=6002).contains(&b.geschrieben), "{}", b.geschrieben);
    }

    #[test]
    fn lange_halte_reissen_hoechstens_einmal() {
        for im_block in [false, true] {
            for dauer in [65, 86] {
                let mut b = Bahn::neu();
                b.bis(60, 3_000, alle(2000, dauer, im_block));
                assert_eq!(b.loecher, 1, "{dauer} ms, im Block {im_block}");
                assert_eq!(b.gemeldet, 1, "{dauer} ms, im Block {im_block}");
                assert_eq!(b.soll_max, 10);
            }
            // Kontrolle: Ein Vorrat, der nicht wächst, reißt jedes Mal, und jedes Loch wird gemeldet.
            let mut b = Bahn::neu();
            b.v.hoch = b.v.grund;
            b.bis(60, 3_000, alle(2000, 65, im_block));
            assert!(b.loecher >= 25, "{}", b.loecher);
            assert_eq!(b.gemeldet, b.loecher);
        }
    }

    #[test]
    fn nach_dreissig_ruhigen_sekunden_geht_es_in_schritten_zurueck() {
        let mut b = Bahn::neu();
        b.runde(65_000, 0, 1_000);
        b.bis(28, 1_000, RUHE);
        assert_eq!(b.v.soll, 10, "noch im Gedächtnis");
        b.bis(6, 1_000, RUHE);
        assert!((7..=9).contains(&b.v.soll), "{}", b.v.soll);
        b.bis(16, 1_000, RUHE);
        assert_eq!(b.v.soll, 2);
        assert_eq!((b.loecher, b.gemeldet), (1, 1), "der Abbau reißt nichts");
    }

    /// Jede Fünftelsekunde sechs Blöcke, die länger brauchen als ihre Periode; im Mittel bleibt Luft.
    fn schuebe(b: &mut Bahn) -> u32 {
        let mut erster_schub = 0;
        for n in 0..3000 {
            b.runde(0, 0, if n % 20 < 6 { 13_500 } else { 3_000 });
            if n == 19 {
                erster_schub = b.loecher;
            }
        }
        b.loecher - erster_schub
    }

    #[test]
    fn dichte_schuebe_traegt_der_vorrat_ab_dem_zweiten() {
        let mut b = Bahn::neu();
        assert_eq!(schuebe(&mut b), 0);
        assert!(b.soll_max >= 6, "{}", b.soll_max);
        // Kontrolle: Mit dem kleinen Vorrat reißt es bei jedem Schub.
        let mut b = Bahn::neu();
        b.v.hoch = b.v.grund;
        let danach = schuebe(&mut b);
        assert!(danach >= 100, "{danach}");
    }

    /// Seltener als alle dreißig Sekunden: ohne Dehnung risse es jedes Mal. Der zweite Riss dehnt das Gedächtnis ganz.
    #[test]
    fn seltene_halte_reissen_hoechstens_zweimal() {
        for (abstand_s, zahl) in [(75, 48), (330, 10), (450, 8)] {
            let mut b = Bahn::neu();
            let halte = alle(abstand_s * 1000, 65, false);
            b.bis(abstand_s * zahl + 60, 1_000, halte);
            assert_eq!((b.loecher, b.gemeldet), (2, 2), "alle {abstand_s} s");
            // Nach einer halben Stunde Ruhe ist es wieder das alte.
            b.bis(2_400, 1_000, RUHE);
            assert_eq!((b.v.dehnung, b.v.soll), (0, 2));
        }
        // Eine Viertelstunde Pause macht es nicht vergessen: Von den nächsten beiden Halten reißt nur der erste.
        let mut b = Bahn::neu();
        for pause in [100, 50, 900, 200] {
            b.bis(pause, 1_000, RUHE);
            b.runde(65_000, 0, 1_000);
        }
        assert_eq!(b.loecher, 3);
    }

    /// Neben einem Bau trägt der vorsorgliche Vorrat schon den ersten langen Halt, auch bei dichten Mustern.
    #[test]
    fn die_vorsorge_traegt_den_ersten_halt() {
        let loecher = |vorsorge: u32, block: u64, im_block: bool| {
            let mut b = Bahn::neu();
            b.vorsorge = vorsorge;
            b.bis(1, block, RUHE);
            let (vorher, darin) = if im_block { (0, 66_000) } else { (66_000, 0) };
            b.runde(vorher, darin, block);
            b.bis(1, block, RUHE);
            b.loecher
        };
        for block in [1_000, 3_000, 7_000] {
            for im_block in [false, true] {
                // Kontrolle: Eine Periode weniger, und es risse.
                let risse = [0, 1].map(|w| loecher(VORSORGE_PERIODEN - w, block, im_block));
                assert_eq!(risse, [0, 1], "Blöcke von {block} µs, im Block {im_block}");
            }
        }
    }

    /// Steht die Planung der Noten 70 ms, wartet der volle Vorrat auf sie, statt Blöcke ohne Noten zu rechnen.
    #[test]
    fn der_vorrat_wartet_auf_die_planung() {
        let steht_70_ms = |b: &mut Bahn| {
            b.plan_bis = b.jetzt;
            let ende = b.jetzt + 70_000;
            while b.jetzt < ende {
                b.runde(0, 0, 1_000);
            }
            b.plan_bis = u64::MAX;
        };
        let mut b = Bahn::neu();
        b.runde(65_000, 0, 1_000);
        b.bis(1, 1_000, RUHE);
        let vorher = b.loecher;
        steht_70_ms(&mut b);
        assert_eq!((b.ohne_plan, b.loecher - vorher), (0, 0));
        b.bis(1, 1_000, RUHE);
        assert_eq!(b.v.stand(), b.v.soll_frames(), "danach wieder voll");
        // Kontrolle: Der kleine Vorrat kann nicht warten und rechnet ohne Noten.
        let mut b = Bahn::neu();
        steht_70_ms(&mut b);
        assert!(b.ohne_plan >= 5, "{}", b.ohne_plan);
    }

    #[test]
    fn vorsorge_hebt_ihn_vor_dem_ersten_halt() {
        let mut v = vorrat();
        assert_eq!(v.blick(576, 5, false), Lage::Ruhig);
        assert_eq!(v.soll, 10);
        // Neben einem zweiten Ausgang gilt die Vorsorge nicht, und ein großer Vorrat fällt
        // sofort.
        v.blick(576, 5, true);
        assert_eq!(v.soll, 2);
    }

    #[test]
    fn der_sockel_unterscheidet_knapp_von_leer() {
        let mut v = vorrat();
        assert_eq!(v.blick(96, 0, false), Lage::Knapp);
        assert_eq!(v.soll, 4, "zwei Perioden verbraucht, vier vorgehalten");
        assert_eq!(v.blick(96, 0, false), Lage::Ruhig, "schon gemeldet");
        assert_eq!(v.blick(0, 0, false), Lage::Leer);
        assert_eq!(v.soll, 10);
        assert_eq!(v.blick(0, 0, false), Lage::Ruhig, "dasselbe Loch");
        // Der Anlauf lehrt nichts.
        let mut v = vorrat();
        for _ in 0..50 {
            v.steht_bei(576);
            v.stille_geschrieben(480);
        }
        assert_eq!(v.blick(576, 0, false), Lage::Ruhig);
        assert_eq!(v.soll, 2);
    }

    #[test]
    fn andere_geraete_bekommen_dieselbe_zeit() {
        // 44,1 kHz: Windows holt dort 448 Frames alle 10,16 ms.
        let v = Vorrat::neu(448, 44_100, 8820).unwrap();
        assert_eq!((v.grund, v.hoch), (2, 10));
        // Ein Gerät mit 3 ms Periode hält trotzdem 20 ms.
        let v = Vorrat::neu(144, RATE, 9600).unwrap();
        assert_eq!((v.grund, v.hoch), (7, 34));
        // Ein kleiner Puffer deckelt, ein zu kleiner gilt nicht.
        assert_eq!(Vorrat::neu(P, RATE, 2880).unwrap().hoch, 5);
        assert!(Vorrat::neu(P, RATE, 960).is_none());
        assert!(Vorrat::neu(0, RATE, 9600).is_none());
        assert!(Vorrat::neu(P, 0, 9600).is_none());
    }
}
