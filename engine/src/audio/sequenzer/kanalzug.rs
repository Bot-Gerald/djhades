//! Ein Kanalzug je Sequenzer-Stimme: drei Bandregler und ein Filter-Sweep.
//!
//! Echtzeit-Zone.
//!
//! Dieselben Bausteine wie am Deck, kein zweiter Nachbau: [`Isolator`] aus
//! `dsp/eq.rs` und [`Sweep`] aus `dsp/sweep.rs`. Was am Kanal eines Decks klingt,
//! klingt hier genauso.

use super::super::dsp::{
    Band, Filterart, Glaetter, Isolator, Modus, Q_NEUTRAL, Sweep, abbildung_fuer,
};

/// Zeitkonstante der Bandrampen, in Millisekunden.
///
/// Dieselben zwölf wie beim Fader einer Stimme (`TAU_STIMME_MS` in `mod.rs`) und
/// aus demselben Grund: satt einsetzen, aber nicht knacken.
const TAU_BAND_MS: f32 = 12.0;

/// Höchster Bandfaktor, den ein Befehl setzen darf.
///
/// Dieselbe Klemme wie beim Stimmenpegel. `knopf_zu_gain` gibt bei der
/// Vorgabegrenze von +6 dB höchstens 1,995 zurück; die Vier lässt Luft für
/// eine spätere Kennlinie und hält trotzdem ein verirrtes Vielfaches
/// draussen.
const MAX_FAKTOR: f32 = 4.0;

/// Wie lange die Weiche ein- und ausgeblendet wird, in Sekunden.
///
/// Gehört wird die S-Kurve `w²·(3 − 2·w)` über diese Zeit. Sie beginnt und endet
/// mit Steigung null: Ein Glätter wie am Deck setzt mit voller Steigung ein, und
/// dieser Knick ist unter einem Basston der lautere Teil des Knackses.
const BLENDE_S: f32 = 0.02;

/// Der Kanalzug einer Stimme.
#[derive(Debug, Clone)]
pub struct StimmenZug {
    eq: Isolator,
    /// Der Isolator der rechten Seite. Er rechnet nur, solange [`Self::zwei`] gilt;
    /// davor ist sein Zustand gleichgültig, weil er beim ersten Auseinanderlaufen den
    /// des linken übernimmt.
    eq_r: Isolator,
    /// Ob die Seiten auseinandergelaufen sind und die Weiche zweikanalig rechnet.
    ///
    /// Gesetzt im ersten Frame mit `links != rechts`, gelöscht erst, wenn die
    /// Weiche ausgeht. Dazwischen bleibt es stehen, auch wenn die Quelle wieder
    /// gleiche Seiten liefert: Die beiden Filterzustände tragen noch
    /// verschiedene Vergangenheit.
    zwei: bool,
    /// Ob ein Band von 1,0 abweicht oder dorthin unterwegs ist.
    eq_aktiv: bool,
    /// Ob die Weiche rechnet: gebraucht oder noch nicht ausgeblendet.
    weiche: bool,
    /// Wie weit die Weiche eingeblendet ist, 0 bis 1 — linear in der Zeit;
    /// gehört wird die S-Kurve davon ([`BLENDE_S`]).
    weg: f32,
    /// Um wie viel sich [`Self::weg`] je Frame bewegt.
    weg_schritt: f32,
    /// Die drei Bandfaktoren, gerampt statt gesprungen.
    ///
    /// Der Steuer-Pfad rechnet die Kennlinie (`dsp::knopf_zu_gain` in `ws.rs`), hier
    /// kommt ein fertiger Faktor an.
    eq_gain: [Glaetter; 3],
    /// Wohin die drei Rampen laufen. Gemerkt, weil `Glaetter` sein Ziel nicht
    /// herausgibt und die Umgehung genau diese Frage stellt: Steht alles auf 1,0?
    eq_ziel: [f32; 3],
    filter: Sweep,
    /// Die zuletzt gesetzte Reglerstellung, −1…+1.
    ///
    /// Zweite Kopie von etwas, das der `Sweep` selbst führt, aber nicht herausgibt.
    filter_u: f32,
    filter_art: Filterart,
    /// Ob der Filter überhaupt etwas tut. Bei [`Filterart::Sweep`] ist das
    /// „ausserhalb der Totzone", bei den drei festen Arten immer.
    filter_aktiv: bool,
    /// Ob der Zug gerade übersprungen wird.
    ///
    /// Der eine Vergleich je Frame. Gelöscht wird er, sobald ein Befehl
    /// etwas verstellt, und erst wieder gesetzt, wenn die Weiche ausgeblendet
    /// ist und der Filter den Eingang Wort für Wort durchreicht: Der Schritt
    /// in die Umgehung ändert dann kein Bit, auch mitten im Ton.
    umgangen: bool,
}

impl StimmenZug {
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            eq: Isolator::neu(abtastrate),
            eq_r: Isolator::neu(abtastrate),
            zwei: false,
            eq_aktiv: false,
            weiche: false,
            weg: 0.0,
            weg_schritt: 1.0 / (BLENDE_S * abtastrate.max(1.0)),
            // `Isolator` und `Glaetter` sind absichtlich nicht `Copy`: Ein
            // kopierter Zustand schleppte seine Rampe mit.
            eq_gain: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_BAND_MS, 1.0)),
            eq_ziel: [1.0; 3],
            filter: Sweep::neu(abtastrate),
            filter_u: 0.0,
            filter_art: Filterart::Sweep,
            filter_aktiv: false,
            umgangen: true,
        }
    }

    /// Setzt den fertigen Faktor eines Bandes.
    ///
    /// Die Kennlinie hat der Steuer-Pfad schon gerechnet. Ein nicht-endlicher Wert wird
    /// verworfen statt weitergereicht.
    #[inline]
    pub fn setze_band(&mut self, band: Band, faktor: f32) {
        if !faktor.is_finite() {
            return;
        }
        let f = faktor.clamp(0.0, MAX_FAKTOR);
        let i = band.index();
        self.eq_ziel[i] = f;
        self.eq_gain[i].setze_ziel(f);
        self.pruefe_aktiv();
    }

    /// Stellt Filterregler und Güte.
    ///
    /// Reicht beides an [`Sweep::stelle`] durch.
    #[inline]
    pub fn stelle_filter(&mut self, stellung: f32, guete: f32) {
        if !stellung.is_finite() {
            return;
        }
        let u = stellung.clamp(-1.0, 1.0);
        let q = if guete.is_finite() { guete } else { Q_NEUTRAL };
        self.filter_u = u;
        self.filter.stelle(u, q);
        self.filter_aktiv = abbildung_fuer(self.filter_art, u).0 != Modus::Aus;
        self.pruefe_aktiv();
    }

    /// Wählt die Filterart.
    #[inline]
    pub fn setze_filter_art(&mut self, art: Filterart) {
        self.filter_art = art;
        self.filter.setze_art(art);
        self.filter_aktiv = abbildung_fuer(art, self.filter_u).0 != Modus::Aus;
        self.pruefe_aktiv();
    }

    /// Zwei Seiten durch den Zug — oder daran vorbei.
    ///
    /// Echtzeit-Zone. Keine Allokation: Das eine `clone_from` kopiert die
    /// Felder eines [`Isolator`] (Filterzustände und ein Glätter, kein Haufen).
    #[inline]
    pub fn durch_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.umgangen {
            return (l, r);
        }
        let (mut yl, mut yr) = (l, r);
        if self.weiche
            && let Some(([tief, mitte, hoch], b)) = self.ziehe_weiche()
        {
            if !self.zwei && l.to_bits() != r.to_bits() {
                self.eq_r.clone_from(&self.eq);
                self.zwei = true;
            }
            let (wl, wr) = if self.zwei {
                Isolator::schritt_stereo(&mut self.eq, &mut self.eq_r, l, r, tief, mitte, hoch)
            } else {
                let w = self.eq.schritt(l, tief, mitte, hoch);
                (w, w)
            };
            (yl, yr) = (zwischen(l, wl, b), zwischen(r, wr, b));
        }
        let aus = self.filter.schritt(yl, yr);
        self.schliesse();
        aus
    }

    /// Nur Tests: ein Sample durch einen einkanaligen Zug.
    #[cfg(test)]
    pub fn durch(&mut self, x: f32) -> f32 {
        if self.umgangen {
            return x;
        }
        let mut y = x;
        if self.weiche
            && let Some(([tief, mitte, hoch], b)) = self.ziehe_weiche()
        {
            y = zwischen(x, self.eq.schritt(x, tief, mitte, hoch), b);
        }
        let y = self.filter.schritt(y, y).0;
        self.schliesse();
        y
    }

    /// Zieht die drei Bandrampen und die Blende um einen Frame weiter und
    /// gibt die Faktoren und den Anteil der Weiche. `None`: Sie ist
    /// ausgeblendet und damit aus.
    ///
    /// Hinaus geht es erst, wenn alle drei Bänder wirklich auf 1,0 stehen.
    #[inline]
    fn ziehe_weiche(&mut self) -> Option<([f32; 3], f32)> {
        let [tief, mitte, hoch] = &mut self.eq_gain;
        let g = [tief.naechstes(), mitte.naechstes(), hoch.naechstes()];
        if self.eq_aktiv || g != [1.0; 3] {
            self.weg = (self.weg + self.weg_schritt).min(1.0);
        } else {
            self.weg = (self.weg - self.weg_schritt).max(0.0);
            if self.weg == 0.0 {
                self.weiche = false;
                self.zwei = false;
                return None;
            }
        }
        Some((g, self.weg * self.weg * (3.0 - 2.0 * self.weg)))
    }

    /// Zurück in die Umgehung, sobald keine Hälfte mehr etwas ändert.
    #[inline]
    fn schliesse(&mut self) {
        if !self.weiche && !self.filter_aktiv && self.filter.herkunft_durchlass() {
            self.umgangen = true;
        }
    }

    /// Ob der Zug auf Stille Stille gibt und keine Rampe mehr läuft.
    ///
    /// Dieselbe Frage, die `Sweep::ruht` für den Filter stellt, und aus
    /// demselben Grund: Bei Ruhe steigt `Mixer::rendere` aus, bevor ein
    /// einziges `naechstes()` gelaufen ist — eine laufende Rampe stünde dann
    /// ein und gliete beim nächsten Ton hörbar los.
    pub fn ruht(&self) -> bool {
        self.umgangen || (self.filter.ruht() && (!self.weiche || self.weiche_ruht()))
    }

    /// Einmal je Block gegen Denormals. Ein umgangener Zug hat nichts zu
    /// räumen — sein Zustand ist schon leer.
    #[inline]
    pub fn saeubere(&mut self) {
        if self.umgangen {
            return;
        }
        if self.weiche {
            self.eq.saeubere();
            if self.zwei {
                self.eq_r.saeubere();
            }
        }
        self.filter.saeubere();
    }

    /// Ob die Weiche steht und still ist. Beim Ausblenden nie: Sie läuft zu
    /// Ende und geht dann aus, sonst bliebe die Blende auf halbem Weg stehen
    /// und liefe beim nächsten Ton weiter.
    fn weiche_ruht(&self) -> bool {
        self.eq_aktiv
            && self.weg == 1.0
            && self.eq_gain.iter().all(Glaetter::ruht)
            && self.eq.ruht()
            && (!self.zwei || self.eq_r.ruht())
    }

    /// Bestimmt nach jedem Befehl neu, was der Zug zu tun hat.
    ///
    /// Der Vergleich ist exakt, und das ist Absicht: `knopf_zu_gain`
    /// gibt in der Mittelstellung `10f32.powf(0.0)` zurück, also exakt 1,0.
    /// Eine Toleranz hier hiesse, dass ein leiser Schnitt stillschweigend
    /// verschluckt wird.
    fn pruefe_aktiv(&mut self) {
        self.eq_aktiv = self.eq_ziel.iter().any(|g| *g != 1.0);
        if self.eq_aktiv && !self.weiche {
            self.eq.leere();
            self.weiche = true;
        }
        if self.weiche || self.filter_aktiv {
            self.umgangen = false;
        }
    }

    /// Nur für Tests: ob der Zug gerade übersprungen wird.
    #[cfg(test)]
    pub fn umgangen(&self) -> bool {
        self.umgangen
    }
}

/// Zwischen dem Eingang und der Weiche. Ganz eingeblendet ist es ihre Zahl,
/// ohne den Umweg über eine Differenz.
#[inline]
fn zwischen(x: f32, weiche: f32, b: f32) -> f32 {
    if b >= 1.0 {
        weiche
    } else {
        x + (weiche - x) * b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    /// Ein reproduzierbares Rauschen — kein `rand`, kein Zufall über Läufe.
    fn rauschen(n: usize) -> Vec<f32> {
        let mut z: u32 = 0x1234_5678;
        (0..n)
            .map(|_| {
                z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((z >> 8) as f32 / 8_388_608.0) - 1.0
            })
            .collect()
    }

    #[test]
    fn ein_frischer_zug_wird_umgangen() {
        let mut z = StimmenZug::neu(FS);
        assert!(z.umgangen(), "der Vorgabezustand rechnet mit");
        assert!(z.ruht());
        for x in rauschen(2_000) {
            assert_eq!(z.durch(x).to_bits(), x.to_bits(), "die Umgehung faerbt ab");
        }
    }

    #[test]
    fn neutrale_befehle_lassen_den_zug_umgangen() {
        // Genau das, was `mischungsbefehle` nach einem Geraetewechsel
        // schickt: fuer jedes Band und den Filter den geltenden Wert - und
        // der ist meistens der neutrale.
        let mut z = StimmenZug::neu(FS);
        for band in [Band::Tief, Band::Mitte, Band::Hoch] {
            z.setze_band(band, 1.0);
        }
        z.stelle_filter(0.0, Q_NEUTRAL);
        z.setze_filter_art(Filterart::Sweep);
        assert!(z.umgangen(), "neutrale Befehle haben den Zug eingeschaltet");

        // Kontrolle: Ein einziger Schnitt schaltet ihn ein.
        z.setze_band(Band::Tief, 0.5);
        assert!(!z.umgangen(), "ein Schnitt hat den Zug NICHT eingeschaltet");
    }

    /// Auch die Totzone des Filters zaehlt als neutral - aber nur bei der Sweep-Art.
    /// Eine feste Art hat keine neutrale Stellung.
    #[test]
    fn die_totzone_zaehlt_als_neutral_eine_feste_art_nicht() {
        let mut z = StimmenZug::neu(FS);
        z.stelle_filter(0.01, Q_NEUTRAL);
        assert!(z.umgangen(), "0,01 liegt in der Totzone und tut nichts");
        z.stelle_filter(0.5, Q_NEUTRAL);
        assert!(!z.umgangen(), "0,5 ist ein halb zugezogener Hochpass");

        let mut z = StimmenZug::neu(FS);
        z.setze_filter_art(Filterart::Tief);
        assert!(
            !z.umgangen(),
            "ein reiner Tiefpass in Mittelstellung tut sehr wohl etwas"
        );
    }

    /// Eine neutrale Weiche ist flach, aber nicht Sample fuer Sample
    /// durchsichtig - und genau darum gibt es die Umgehung.
    ///
    /// Gemessen wird der Isolator mit drei Faktoren von 1,0 gegen den Eingang: Die
    /// Amplitude bleibt, die Phase dreht sich.
    #[test]
    fn eine_neutrale_weiche_ist_flach_aber_nicht_bitgleich() {
        let mut weiche = Isolator::neu(FS);
        let ein = rauschen(48_000);
        let aus: Vec<f32> = ein
            .iter()
            .map(|x| weiche.schritt(*x, 1.0, 1.0, 1.0))
            .collect();

        // Nach dem Einschwingen: gleiche Energie.
        let ab = 4_800;
        let energie =
            |v: &[f32]| -> f64 { v[ab..].iter().map(|x| f64::from(*x) * f64::from(*x)).sum() };
        let db = 10.0 * (energie(&aus) / energie(&ein)).log10();
        assert!(
            db.abs() < 0.3,
            "die neutrale Weiche daempft oder hebt an: {db:.3} dB"
        );

        // Kontrolle: Sample fuer Sample ist sie nicht durchsichtig.
        let groesste = ein[ab..]
            .iter()
            .zip(aus[ab..].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            groesste > 1e-3,
            "der Verbund ist doch bitgleich ({groesste:e}) - dann waere die \
             Begruendung der Umgehung falsch"
        );
    }

    /// Ein Kill nimmt den Bass, und der Weg zurueck fuehrt in die Umgehung,
    /// mitten im Ton: Danach ist der Ausgang wieder der Eingang, Bit fuer Bit.
    #[test]
    fn ein_kill_nimmt_den_bass_und_der_weg_zurueck_endet_in_der_umgehung() {
        let mut z = StimmenZug::neu(FS);
        let hz = 60.0f32;
        let schritt = std::f32::consts::TAU * hz / FS;

        let spitze = |z: &mut StimmenZug, phase: &mut f32| {
            let mut hoch = 0.0f32;
            for i in 0..24_000 {
                let y = z.durch(phase.sin());
                *phase += schritt;
                if i > 12_000 {
                    hoch = hoch.max(y.abs());
                }
            }
            hoch
        };

        let mut phase = 0.0f32;
        let offen = spitze(&mut z, &mut phase);
        z.setze_band(Band::Tief, 0.0);
        let zu = spitze(&mut z, &mut phase);
        let daempfung = 20.0 * (zu / offen).log10();
        println!("Stimmenzug: Tiefband-Kill bei {hz} Hz daempft {daempfung:.1} dB");
        assert!(
            daempfung < -30.0,
            "der Kill nimmt nur {daempfung:.1} dB - das ist kein Kill"
        );

        z.setze_band(Band::Tief, 1.0);
        assert!(!z.umgangen(), "die Umgehung darf den Rueckweg nicht kappen");
        let _ = spitze(&mut z, &mut phase);
        assert!(
            z.umgangen(),
            "der Zug findet unter Ton nicht in die Umgehung zurueck"
        );
        for x in rauschen(1_000) {
            assert_eq!(z.durch(x).to_bits(), x.to_bits());
        }
    }

    /// Wie laut ein Knacks ist: die hoechste Spitze ueber 1,5 kHz gegen die Spitze des Tons, in Dezibel. Der Ton selbst
    /// (50 Hz) liegt hinter dem Hochpass sechster Ordnung unter -100 dB.
    fn knacks_db(pcm: &[f32], ab: usize) -> f32 {
        use crate::audio::dsp::{Svf, SvfKoeffizienten};
        let k = SvfKoeffizienten::hochpass(FS, 1_500.0, Q_NEUTRAL);
        let mut stufen = [Svf::neu(); 3];
        let (mut ton, mut knacks) = (0.0f32, 0.0f32);
        for (n, x) in pcm.iter().enumerate() {
            let y = stufen.iter_mut().fold(*x, |y, s| s.schritt(y, &k));
            if n < ab {
                ton = ton.max(x.abs());
            } else {
                knacks = knacks.max(y.abs());
            }
        }
        20.0 * (knacks / ton).log10()
    }

    /// Der erste Dreh unter einem klingenden Ton knackst nicht, weder am EQ noch am Filter, und auch nicht zurueck in
    /// die Mitte: sechzehn Zeitpunkte ueber eine Periode von 50 Hz verteilt, gezaehlt wird der schlimmste. Was bei
    /// "Tief zu" uebrig bleibt (-57 dB), ist der Anfang der Bandrampe auf dem Rueckweg, also die Bewegung selbst.
    ///
    /// Kontrolle: dieselbe Messung an einer Weiche, die in einem Frame einsetzt.
    #[test]
    fn der_erste_dreh_unter_einem_ton_knackst_nicht() {
        const AB: usize = 9_600;
        let ton = |n: usize| 0.8 * (std::f32::consts::TAU * 50.0 / FS * n as f32).sin();
        let schlimmster = |lauf: &dyn Fn(usize) -> Vec<f32>| {
            (0..16)
                .map(|i| knacks_db(&lauf(AB + i * 60), AB))
                .fold(f32::NEG_INFINITY, f32::max)
        };
        let gedreht = |dreh: &dyn Fn(&mut StimmenZug), zurueck: &dyn Fn(&mut StimmenZug)| {
            schlimmster(&|wann| {
                let mut z = StimmenZug::neu(FS);
                (0..48_000)
                    .map(|n| {
                        if n == wann {
                            dreh(&mut z);
                        } else if n == wann + 16_000 {
                            zurueck(&mut z);
                        }
                        z.durch_stereo(ton(n), ton(n)).0
                    })
                    .collect()
            })
        };
        let faelle = [
            (
                "Tief halb",
                gedreht(&|z| z.setze_band(Band::Tief, 0.5), &|z| {
                    z.setze_band(Band::Tief, 1.0)
                }),
            ),
            (
                "Tief zu",
                gedreht(&|z| z.setze_band(Band::Tief, 0.0), &|z| {
                    z.setze_band(Band::Tief, 1.0)
                }),
            ),
            (
                "Hoch auf",
                gedreht(&|z| z.setze_band(Band::Hoch, 1.9), &|z| {
                    z.setze_band(Band::Hoch, 1.0)
                }),
            ),
            (
                "Filter",
                gedreht(&|z| z.stelle_filter(-0.05, Q_NEUTRAL), &|_| {}),
            ),
        ];
        let hart = schlimmster(&|wann| {
            let mut weiche = Isolator::neu(FS);
            (0..48_000)
                .map(|n| {
                    let x = ton(n);
                    if n < wann {
                        x
                    } else {
                        weiche.schritt(x, 1.0, 1.0, 1.0)
                    }
                })
                .collect()
        });
        println!("Knacks unter 50 Hz: {faelle:?}, hart eingeschaltet {hart:.1} dB");
        for (name, db) in faelle {
            assert!(db < -50.0, "{name}: {db:.1} dB");
        }
        assert!(hart > -20.0, "Kontrolle: {hart:.1} dB");
    }

    /// Live wie im Render: Eine Filterfahrt aus der Mitte heraus, durch die Mitte auf die andere Seite und zurueck
    /// klingt im Zug Bit fuer Bit wie im Kanal des Renders - also ohne die Phasendrehung der Weiche, und der Render ohne
    /// Sprung beim Schritt in die Mitte. Danach reichen beide den Eingang durch.
    ///
    /// Kontrolle: Mit einem Band daneben ist es ein anderer Lauf.
    #[test]
    fn eine_filterfahrt_klingt_live_wie_im_render() {
        use crate::audio::arrangementkanal::KanonischerKanal;
        let einstellung = crate::projekt::ChannelSettings::default();
        let guete = einstellung.filter.resonance as f32;
        let mut render = KanonischerKanal::neu(&einstellung, FS as u32, 120.0).unwrap();
        let mut zug = StimmenZug::neu(FS);
        let mut mit_band = StimmenZug::neu(FS);
        mit_band.setze_band(Band::Hoch, 0.9);
        let (links, rechts) = (rauschen(60_000), rauschen(60_007));
        let mut verschieden = false;
        for n in 0..60_000usize {
            let stellung = match n {
                5_000 => Some(-0.3),
                12_000 => Some(-0.7),
                20_000 => Some(0.0),
                26_000 => Some(0.4),
                33_000 => Some(-0.4),
                40_000 => Some(0.0),
                _ => None,
            };
            if let Some(u) = stellung {
                render.filterposition(u);
                zug.stelle_filter(u, guete);
                mit_band.stelle_filter(u, guete);
            }
            let (l, r) = (links[n], rechts[n + 7]);
            let live = zug.durch_stereo(l, r);
            let datei = render.schritt_vor_fader(l, r);
            assert_eq!(
                (live.0.to_bits(), live.1.to_bits()),
                (datei.0.to_bits(), datei.1.to_bits()),
                "Frame {n}: live {live:?}, Datei {datei:?}"
            );
            verschieden |= mit_band.durch_stereo(l, r) != live;
            if n > 45_000 {
                assert!(live == (l, r), "Frame {n}: in der Mitte wieder der Eingang");
            }
        }
        assert!(zug.umgangen() && verschieden, "Kontrolle");
    }
}
