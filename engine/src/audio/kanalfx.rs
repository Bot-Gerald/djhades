//! Ein Insert-Slot je Kanal.
//!
//! So geht auf Deck A ein Achtel-Echo und zugleich auf Deck B ein Hall.
//!
//! Dieser Slot sitzt im Kanalzug: hinter Isolator und Filter, vor dem
//! Pegelabgriff vor dem Fader — dort, wo die Klangglieder des Kanals stehen.
//!
//! Dieselben Bausteine wie am Master, kein zweiter Nachbau: [`Echo`] und
//! [`Hall`] sind genau die vom Master, nur eine Instanz je Kanal.
//!
//! Umgangen per Vorgabe.

use super::Effekttyp;
use super::dsp::{Echo, Glaetter, Hall};

/// Wie schnell der Anteil auf- und zufährt, in Millisekunden.
///
/// Dieselbe Zeitkonstante wie der Kanalfader: Ein Sprung von null auf voll ist ein
/// Knacks, und ein Effekt, der im Übergang dazugeschaltet wird, ist ein schlechter
/// Ort dafür. Dieselbe Zahl gilt für das Tor beim Umgehen und Zuschalten.
const TAU_ANTEIL_MS: f32 = 10.0;

/// Der Insert-Slot eines Kanals.
///
/// Additiv wie am Master, nicht überblendend: [`Echo::schritt`] und
/// [`Hall::schritt`] geben das nasse Signal allein zurück, und der Master addiert
/// es auf die Summe. Hier ist es dieselbe Zeile.
#[derive(Debug)]
pub struct KanalFx {
    echo: Echo,
    hall: Hall,
    typ: Effekttyp,
    /// 0 heisst: nichts.
    anteil: Glaetter,
    /// Das Tor der Einspeisung: 1 heisst offen, 0 heisst zu. Es folgt dem Schalter
    /// `umgangen` mit derselben Zeitkonstante wie der Anteil, damit weder das Umgehen
    /// noch das Zuschalten die Einspeisung von einem Frame auf den nächsten ändert.
    tor: Glaetter,
    /// Ob der Slot umgangen ist. Vorgabe `true`.
    ///
    /// Getrennt vom Anteil, und das ist Absicht: Der Anteil ist ein Regler und darf
    /// rampen, das Umgehen ist ein Schalter und muss exakt sein.
    umgangen: bool,
}

impl KanalFx {
    /// Ein Slot, der umgangen ist und schweigt.
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            echo: Echo::neu(abtastrate),
            hall: Hall::neu(abtastrate),
            typ: Effekttyp::default(),
            anteil: Glaetter::neu(abtastrate, TAU_ANTEIL_MS, 0.0),
            // Zu, wie der Schalter: Die Vorgabe lässt nichts hinein.
            tor: Glaetter::neu(abtastrate, TAU_ANTEIL_MS, 0.0),
            umgangen: true,
        }
    }

    /// Setzt den ganzen Slot in einem Zug.
    ///
    /// Ein Befehl für alle Werte, nicht fünf: Sie werden in der Oberfläche
    /// zusammen gestellt, und fünf Befehle wären fünf Gelegenheiten, den
    /// Slot mit halbem Zustand laufen zu lassen.
    ///
    /// Nicht endliche Werte werden verworfen, wie bei jedem Pegel im
    /// Mixer: Ein NaN kippt einen Glätter unwiderruflich, und dieser hier
    /// sitzt mitten im Kanalzug.
    pub fn setze(
        &mut self,
        typ: Effekttyp,
        anteil: f32,
        zeit_s: f32,
        laenge: f32,
        daempfung: f32,
        umgangen: bool,
    ) {
        self.typ = typ;
        self.umgangen = umgangen;
        // Das Tor folgt dem Schalter gleitend — nie ein Sprung der Einspeisung.
        self.tor.setze_ziel(if umgangen { 0.0 } else { 1.0 });
        if anteil.is_finite() {
            self.anteil.setze_ziel(anteil.clamp(0.0, 1.0));
        }
        match typ {
            Effekttyp::Echo => {
                if zeit_s.is_finite() {
                    self.echo.setze_zeit(f64::from(zeit_s));
                }
                if laenge.is_finite() {
                    self.echo.setze_rueckkopplung(laenge);
                }
                if daempfung.is_finite() {
                    self.echo.setze_daempfung(daempfung);
                }
            }
            Effekttyp::Hall => {
                if laenge.is_finite() {
                    self.hall.setze_groesse(laenge);
                }
                if daempfung.is_finite() {
                    self.hall.setze_daempfung(daempfung);
                }
            }
        }
    }

    /// Löscht die Fahne des Slots — Echo-Ring und Hall-Kämme —, aber nicht seine Einstellung
    /// (Typ, Anteil, Zeit, Umgehen, Tor).
    ///
    /// `ruht()` fragt weiter nur die aktiven Kanäle (`Mixer::alles_ruht`); dies löst eine andere
    /// Frage: nicht „wann darf der Mixer schlafen?“, sondern „was darf nach dem Aufwachen noch da
    /// sein?“.
    ///
    /// Kosten: nur für einen Baustein, der nicht ruht — ein ruhender hat einen ganzen Ring lang
    /// nur Stille gesehen, da ist nichts zu löschen.
    pub fn leeren(&mut self) {
        if !self.echo.ruht() {
            self.echo.leeren();
        }
        if !self.hall.ruht() {
            self.hall.leeren();
        }
    }

    /// Ob der Slot nichts mehr zu tun hat — für [`super::Mixer::alles_ruht`].
    ///
    /// Der Anteil zählt nur mit, solange der Slot nicht umgangen ist.
    ///
    /// Der Ablauf, der ihn auslöst, ist genau der, den eine Oberfläche mit getrenntem
    /// Schalter und Regler erzeugt: Slot einschalten (Anteil fährt auf 0,7), dann nur
    /// den Schalter auf „umgangen" legen.
    pub fn ruht(&self) -> bool {
        self.echo.ruht()
            && self.hall.ruht()
            && self.tor.ruht()
            && (self.tor.wert() <= 0.0 || self.anteil.wert() <= 1e-6)
    }

    /// Ob der Slot einen ganzen Block Wort für Wort durchlässt: umgangen und ausgeklungen. Dann gibt
    /// [`KanalFx::schritt`] den Eingang zurück, ohne einen Zustand zu berühren — die Antwort bleibt also für jeden
    /// weiteren Frame dieselbe, und der Blockweg des Mischers ruft den Slot gar nicht erst.
    #[inline]
    pub fn durchlass(&self) -> bool {
        self.umgangen && self.ruht()
    }

    /// Ein Frame durch den Slot.
    ///
    /// Der Ruhepfad gibt den Eingang Wort für Wort zurück — keine Multiplikation,
    /// keine Addition. Das ist nicht Sparsamkeit, sondern die Zusicherung.
    #[inline]
    pub fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.umgangen && self.ruht() {
            return (l, r);
        }
        // Beide Schritte werden immer gezogen, auch umgangen: Eine Rampe,
        // die keinen Schritt bekommt, hielte `ruht()` für immer auf `false`.
        let a = self.anteil.naechstes() * self.tor.naechstes();
        // Zu heisst: nichts hinein, und zwar hart null und nicht `l * 0.0` — ein NaN
        // im Eingang käme sonst über das Produkt in den Puffer. Der Ausklang läuft
        // trotzdem.
        let (ein_l, ein_r) = if a <= 0.0 { (0.0, 0.0) } else { (l * a, r * a) };
        let (nass_l, nass_r) = match self.typ {
            Effekttyp::Echo => {
                let nass = self.echo.schritt(ein_l, ein_r);
                // Das andere Werk läuft leer weiter, solange es klingt —
                // sonst risse ein Typwechsel die Fahne ab.
                if !self.hall.ruht() {
                    let (hl, hr) = self.hall.schritt(0.0, 0.0);
                    (nass.0 + hl, nass.1 + hr)
                } else {
                    nass
                }
            }
            Effekttyp::Hall => {
                let nass = self.hall.schritt(ein_l, ein_r);
                if !self.echo.ruht() {
                    let (el, er) = self.echo.schritt(0.0, 0.0);
                    (nass.0 + el, nass.1 + er)
                } else {
                    nass
                }
            }
        };
        (l + nass_l, r + nass_r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Die Vorgabe ändert kein Bit.
    ///
    /// Verglichen wird über `to_bits` und nicht mit `==`, weil `-0.0 == 0.0` wahr ist —
    /// und genau dieser Fall ist der, den eine Addition mit null kaputt macht.
    #[test]
    fn die_vorgabe_aendert_kein_bit() {
        let mut fx = KanalFx::neu(SR);
        let proben = [
            0.0f32, -0.0, 1.0, -1.0, 0.25, -0.333_333, 1e-30, -1e-30, 0.999_999,
        ];
        for &x in &proben {
            for &y in &proben {
                let (l, r) = fx.schritt(x, y);
                assert_eq!(l.to_bits(), x.to_bits(), "links bei {x}");
                assert_eq!(r.to_bits(), y.to_bits(), "rechts bei {y}");
            }
        }
    }

    /// Die Kontrolle: Ein winziger Anteil muss den Vergleich fallen
    /// lassen — sonst misst der Test darüber nichts.
    ///
    /// Ohne sie bestünde `die_vorgabe_aendert_kein_bit` auch dann, wenn
    /// `schritt` immer den Eingang zurückgäbe und der ganze Slot tot wäre.
    #[test]
    fn ein_winziger_anteil_bricht_die_bitgleichheit() {
        let mut fx = KanalFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.001, 0.05, 0.5, 0.2, false);
        let mut abweichung = false;
        // Ein paar tausend Frames: Der Anteil rampt, und die erste
        // Wiederholung des Echos braucht 50 ms.
        for i in 0..8_000 {
            let x = if i % 100 == 0 { 1.0 } else { 0.0 };
            let (l, _) = fx.schritt(x, x);
            if l.to_bits() != x.to_bits() {
                abweichung = true;
                break;
            }
        }
        assert!(
            abweichung,
            "bei Anteil 0,001 muss sich das Signal messbar ändern"
        );
    }

    /// Umgangen heisst: nichts geht hinein, auch wenn ein Anteil steht.
    #[test]
    fn umgangen_laesst_nichts_hinein() {
        let mut fx = KanalFx::neu(SR);
        // Anteil voll aufgezogen, aber umgangen.
        fx.setze(Effekttyp::Echo, 1.0, 0.05, 0.5, 0.2, true);
        for _ in 0..8_000 {
            let (l, r) = fx.schritt(1.0, -1.0);
            assert_eq!(l.to_bits(), 1.0f32.to_bits());
            assert_eq!(r.to_bits(), (-1.0f32).to_bits());
        }
    }

    /// Ein eingeschalteter Slot findet zurück in die Ruhe.
    ///
    /// Sonst hielte er die Mischschleife für immer wach.
    #[test]
    fn nach_dem_ausklingen_ruht_er_wieder() {
        let mut fx = KanalFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.8, 0.02, 0.3, 0.5, false);
        for _ in 0..64 {
            let _ = fx.schritt(1.0, 1.0);
        }
        assert!(!fx.ruht(), "mit Signal darf er nicht ruhen");

        // Umgehen und lange genug leer laufen lassen.
        fx.setze(Effekttyp::Echo, 0.0, 0.02, 0.3, 0.5, true);
        for _ in 0..(SR as usize * 3) {
            let _ = fx.schritt(0.0, 0.0);
        }
        assert!(fx.ruht(), "nach dem Ausklingen muss er wieder ruhen");
    }

    /// Der Schalter allein genuegt — auch wenn der Anteil stehen bleibt.
    ///
    /// Eine Oberflaeche mit getrenntem Schalter und Regler legt den Schalter um und
    /// laesst den Regler stehen, damit er beim Wiedereinschalten noch da ist.
    ///
    /// Hinge `ruht()` in diesem Zustand auf `false`, griffe der Fruehausstieg nie
    /// wieder, und nach dem Ausklingen addierte der Slot ein exaktes `+0.0` — was aus
    /// `-0.0` ein `+0.0` macht.
    #[test]
    fn der_schalter_allein_stellt_die_bitgleichheit_wieder_her() {
        let mut fx = KanalFx::neu(SR);
        // An, mit Anteil — und lange genug laufen lassen, dass der Glaetter
        // den Wert wirklich erreicht (nicht nur das Ziel).
        fx.setze(Effekttyp::Echo, 0.7, 0.02, 0.3, 0.5, false);
        for _ in 0..4_000 {
            let _ = fx.schritt(0.5, 0.5);
        }

        // Nur den Schalter umlegen. Der Anteil bleibt bei 0,7 — genau das,
        // was eine Oberflaeche mit zwei Griffen schickt.
        fx.setze(Effekttyp::Echo, 0.7, 0.02, 0.3, 0.5, true);

        // Ausklingen lassen. Danach muss er ruhen, obwohl der Anteil steht.
        for _ in 0..(SR as usize * 3) {
            let _ = fx.schritt(0.0, 0.0);
        }
        assert!(
            fx.ruht(),
            "umgangen und ausgeklungen muss ruhen, auch mit stehendem Anteil"
        );

        // Und ab hier gilt die Zusicherung wieder: kein Bit Unterschied,
        // auch fuer die negative Null.
        for &x in &[0.0f32, -0.0, 1.0, -1.0, -0.25] {
            let (l, r) = fx.schritt(x, x);
            assert_eq!(l.to_bits(), x.to_bits(), "links bei {x}");
            assert_eq!(r.to_bits(), x.to_bits(), "rechts bei {x}");
        }
    }

    /// Der größte Betrag der Differenz zweier aufeinanderfolgender Frames.
    fn groesster_schritt(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    /// Umgehen blendet die Einspeisung, es schneidet sie nicht ab.
    ///
    /// Ein Gleichanteil von 0,5 steht lange genug an, dass die Fahne auf ihm liegt.
    /// Dann wird umgangen, und der Ton läuft weiter.
    #[test]
    fn umgehen_blendet_die_einspeisung_statt_sie_abzuschneiden() {
        let mut fx = KanalFx::neu(SR);
        fx.setze(Effekttyp::Echo, 1.0, 0.01, 0.0, 0.0, false);
        for _ in 0..8_000 {
            let _ = fx.schritt(0.5, 0.5);
        }
        fx.setze(Effekttyp::Echo, 1.0, 0.01, 0.0, 0.0, true);
        let aus: Vec<f32> = (0..6_000).map(|_| fx.schritt(0.5, 0.5).0).collect();
        let schritt = groesster_schritt(&aus);
        assert!(
            schritt < 0.005,
            "die Fahne bricht mit einem Sprung ab: größter Schritt {schritt}"
        );
        // Die Fahne ist weg, der Slot ruht — und gibt den Eingang wieder Wort für Wort
        // zurück.
        for _ in 0..110_000 {
            let _ = fx.schritt(0.5, 0.5);
        }
        assert!(fx.ruht(), "nach dem Ausklingen muss er ruhen");
        let (l, r) = fx.schritt(0.5, -0.25);
        assert_eq!(l.to_bits(), 0.5f32.to_bits());
        assert_eq!(r.to_bits(), (-0.25f32).to_bits());
    }

    /// Die Kontrolle: Ein harter Schnitt der Einspeisung — ein nacktes
    /// Echo, dem der Eingang in einem Frame auf null gelegt wird — hat genau
    /// den Sprung, den das Maß der Probe darüber finden soll. Ohne sie
    /// bestünde der Test auch, wenn er gar nichts misst.
    #[test]
    fn gegenprobe_ein_harter_schnitt_der_einspeisung_hat_einen_sprung() {
        let mut echo = Echo::neu(SR);
        echo.setze_zeit(0.01);
        echo.setze_rueckkopplung(0.0);
        echo.setze_daempfung(0.0);
        for _ in 0..8_000 {
            let _ = echo.schritt(0.5, 0.5);
        }
        let aus: Vec<f32> = (0..2_000).map(|_| 0.5 + echo.schritt(0.0, 0.0).0).collect();
        let schritt = groesster_schritt(&aus);
        assert!(schritt > 0.4, "der Sprung fehlt: größter Schritt {schritt}");
    }

    /// Das Zuschalten blendet ebenso ein. Der Anteil steht schon (die
    /// Oberfläche mit zwei Griffen legt nur den Schalter um), und die erste
    /// Wiederholung kommt eine Echozeit später: Mit einem offenen Tor fiele
    /// sie als Stufe in den Ton.
    #[test]
    fn zuschalten_blendet_die_einspeisung_ein() {
        let mut fx = KanalFx::neu(SR);
        fx.setze(Effekttyp::Echo, 1.0, 0.01, 0.0, 0.0, true);
        for _ in 0..2_000 {
            let (l, _) = fx.schritt(0.5, 0.5);
            assert_eq!(l.to_bits(), 0.5f32.to_bits(), "umgangen ist bitgleich");
        }
        fx.setze(Effekttyp::Echo, 1.0, 0.01, 0.0, 0.0, false);
        let aus: Vec<f32> = (0..6_000).map(|_| fx.schritt(0.5, 0.5).0).collect();
        let schritt = groesster_schritt(&aus);
        assert!(
            schritt < 0.005,
            "die Fahne setzt mit einer Stufe ein: größter Schritt {schritt}"
        );
        assert!(
            (aus[5_999] - 1.0).abs() < 1e-3,
            "am Ende liegt die volle Fahne auf dem Ton: {}",
            aus[5_999]
        );
    }

    /// Das Tor hält den Slot wach, bis es zu ist. Unmittelbar nach dem
    /// Umlegen des Schalters ist die Fahne noch nicht zu hören (das Echo
    /// hat seine erste Wiederholung noch nicht erreicht), aber die
    /// Einspeisung läuft noch aus — `ruht()` darf nicht schon wahr sein, sonst
    /// kehrte der Schritt mit dem Eingang zurück und schnitte sie ab.
    #[test]
    fn das_tor_haelt_den_slot_wach_bis_es_zu_ist() {
        let mut fx = KanalFx::neu(SR);
        fx.setze(Effekttyp::Echo, 1.0, 0.25, 0.0, 0.0, false);
        for _ in 0..200 {
            let _ = fx.schritt(0.5, 0.5);
        }
        fx.setze(Effekttyp::Echo, 1.0, 0.25, 0.0, 0.0, true);
        assert!(!fx.ruht(), "das Tor ist noch offen");
    }

    /// Zwei Zeitbefehle im selben Block springen am Insert nicht. Der Slot reicht `setze` an dasselbe
    /// `Echo::setze_zeit` wie der Master und der Stimmen-Send; ein Sinus von 100 Hz, Amplitude 0,5, steht im
    /// Ausgang des Echos (0,5 s) auf einem Scheitel, als die Befehle 0,505 und 0,510 s ohne Frame dazwischen
    /// kommen.
    #[test]
    fn zwei_zeitbefehle_in_einem_block_springen_am_insert_nicht() {
        let sinus = |n: usize| {
            (0.5 * (2.0 * std::f64::consts::PI * 100.0 * n as f64 / 48_000.0).sin()) as f32
        };
        let n0 = 29_881usize;
        let mut fx = KanalFx::neu(SR);
        fx.setze(Effekttyp::Echo, 1.0, 0.5, 0.0, 0.0, false);
        let mut nass = 0.0f32;
        for n in 0..n0 {
            let x = sinus(n);
            nass = fx.schritt(x, x).0 - x;
        }
        assert!(
            nass.abs() > 0.49,
            "Voraussetzung: Scheitel am Echo-Ausgang: {nass}"
        );
        fx.setze(Effekttyp::Echo, 1.0, 0.505, 0.0, 0.0, false);
        fx.setze(Effekttyp::Echo, 1.0, 0.510, 0.0, 0.0, false);
        let mut groesster = 0.0f32;
        let mut erster = None;
        for n in n0..n0 + 4_000 {
            let x = sinus(n);
            let w = fx.schritt(x, x).0 - x;
            erster.get_or_insert(w - nass);
            groesster = groesster.max((w - nass).abs());
            nass = w;
        }
        let erster = erster.unwrap_or(0.0);
        assert!(
            erster.abs() < 2e-3,
            "erster Nachbarschritt am Insert: {erster}"
        );
        assert!(
            groesster < 0.013,
            "größter Nachbarschritt am Insert: {groesster}"
        );
    }

    /// Ein NaN kippt den Slot nicht.
    ///
    /// Dieselbe Regel wie bei jedem Pegel im Mixer.
    #[test]
    fn ein_nan_kippt_den_anteil_nicht() {
        let mut fx = KanalFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.5, 0.05, 0.5, 0.2, false);
        fx.setze(
            Effekttyp::Echo,
            f32::NAN,
            f32::NAN,
            f32::NAN,
            f32::NAN,
            false,
        );
        for _ in 0..1_000 {
            let (l, r) = fx.schritt(0.25, 0.25);
            assert!(l.is_finite() && r.is_finite(), "NaN ist durchgeschlagen");
        }
    }
}
