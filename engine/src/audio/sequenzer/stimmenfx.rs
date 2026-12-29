//! Ein Send je Stimme in ein Effektpaar des Sequenzers.
//!
//! Echtzeit-Zone.
//!
//! Neben dem Kanalzug je Stimme (EQ und Filter, einzeln) ist das der Weg vom
//! einzelnen Anschlag in einen Effekt.
//!
//! ## Ein Send, kein Insert je Stimme
//!
//! Acht Instanzen kosteten rund das Vierfache an Speicher und Rechenzeit eines
//! Paars mit acht Sends.

use super::super::Effekttyp;
use super::super::dsp::{Echo, Glaetter, Hall};
use super::MAX_STIMMEN;

/// Wie schnell ein Send auf- und zufährt, in Millisekunden.
///
/// Dieselben zwölf wie der Fader einer Stimme (`TAU_STIMME_MS`) und die Bandregler
/// ihres Kanalzugs: satt einsetzen, aber nicht knacken.
const TAU_SEND_MS: f32 = 12.0;

/// Ab wann ein Send-Glätter als still gilt.
///
/// Dieselbe Schwelle wie beim Anteil des Kanal-Slots (`kanalfx.rs`).
const STILL: f32 = 1e-6;

/// Ein Effektpaar für alle acht Stimmen, mit einem Send je Stimme.
#[derive(Debug)]
pub struct StimmenFx {
    echo: Echo,
    hall: Hall,
    typ: Effekttyp,
    /// Wie viel jede Stimme in das Paar schickt, gerampt statt gesprungen.
    send: [Glaetter; MAX_STIMMEN],
    /// Wohin die acht Rampen laufen.
    ///
    /// Gemerkt, weil [`Glaetter`] sein Ziel nicht herausgibt und die
    /// Umgehung genau diese Frage stellt: *Steht alles auf null?* Dieselbe
    /// zweite Kopie wie `eq_ziel` in `kanalzug.rs`, aus demselben Grund.
    ziel: [f32; MAX_STIMMEN],
    /// Ob das Paar gerade übersprungen wird.
    ///
    /// Der eine Vergleich je Frame. Wird bei jedem Send über null sofort gelöscht —
    /// Einschalten wirkt im nächsten Sample — und erst wieder gesetzt, wenn alle Sends
    /// auf null stehen und beide Werke ausgeklungen sind.
    umgangen: bool,
}

impl StimmenFx {
    /// Ein Paar, das umgangen ist und schweigt.
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            echo: Echo::neu(abtastrate),
            hall: Hall::neu(abtastrate),
            typ: Effekttyp::default(),
            send: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_SEND_MS, 0.0)),
            ziel: [0.0; MAX_STIMMEN],
            umgangen: true,
        }
    }

    /// Stellt das Gerät: Typ, Zeit, Fahne, Höhen.
    ///
    /// Ein Befehl für alle Werte, nicht vier — dieselbe Aufteilung wie am
    /// Master-Slot und am Kanal-Insert: Sie werden in der Oberfläche
    /// zusammen gestellt, und vier Befehle wären vier Gelegenheiten, das
    /// Gerät mit halbem Zustand laufen zu lassen.
    ///
    /// Die Zeit kommt fertig in Sekunden, gerechnet aus Beats und dem Tempo des
    /// Sequenzers im Steuer-Pfad — dieselbe Regel wie überall.
    pub fn setze(&mut self, typ: Effekttyp, zeit_s: f32, laenge: f32, daempfung: f32) {
        self.typ = typ;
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

    /// Setzt den Send einer Stimme, 0…1.
    ///
    /// Über null gesetzt hebt er die Umgehung sofort auf: Wer den
    /// Regler aufzieht, will den Effekt im nächsten Sample hören, nicht
    /// erst an der nächsten Blockgrenze.
    pub fn setze_send(&mut self, stimme: usize, send: f32) {
        if stimme >= MAX_STIMMEN || !send.is_finite() {
            return;
        }
        let s = send.clamp(0.0, 1.0);
        self.ziel[stimme] = s;
        self.send[stimme].setze_ziel(s);
        if s > 0.0 {
            self.umgangen = false;
        }
    }

    /// Eine Stimme ist weggenommen worden: ihr Send ist sofort zu.
    ///
    /// Nicht `setze_send(i, 0.0)`: Ein gesetztes Ziel bewegt den Glätter nur, wenn ihn
    /// jemand zieht — und gezogen wird er in [`super::Sequenzer::naechstes`] nur bis
    /// zur Ausklanggrenze.
    pub fn stimme_weg(&mut self, stimme: usize) {
        if stimme >= MAX_STIMMEN {
            return;
        }
        self.ziel[stimme] = 0.0;
        self.send[stimme].setze_sofort(0.0);
    }

    /// Ob das Paar gerade übersprungen wird.
    #[inline]
    pub fn umgangen(&self) -> bool {
        self.umgangen
    }

    /// Ob das Paar umgangen werden darf — für [`Self::ordne`].
    ///
    /// Ein Paar, dessen Fahne noch klingt oder dessen Send-Rampe noch
    /// läuft, hat etwas zu rechnen. Und die Ziele zählen mit: Ein
    /// stehender Send über null heisst, dass die nächste Stimme sofort
    /// wieder etwas hineinschickt.
    pub fn ruht(&self) -> bool {
        self.echo.ruht()
            && self.hall.ruht()
            && self.ziel.iter().all(|z| *z <= 0.0)
            && self.send.iter().all(|g| g.wert() <= STILL)
    }

    /// Ob der Sequenzer seinetwegen weiterrechnen muss — für
    /// [`super::Sequenzer::ruht`]. Anders als bei [`Self::ruht`] zählt ein offener Send
    /// als ruhend: In der Stille schickt er nichts, und die nächste Stimme weckt den
    /// Sequenzer selbst. Nur seine Rampe muss am Ziel sein, bis zur Ausklanggrenze `n`;
    /// dahinter zieht sie niemand.
    pub fn ruht_bis(&self, n: usize) -> bool {
        self.echo.ruht() && self.hall.ruht() && self.send.iter().take(n).all(Glaetter::ruht)
    }

    /// Einmal je Block: Umgehung nachziehen.
    ///
    /// Gerufen aus [`super::Sequenzer::saeubere`], an derselben Stelle wie
    /// die Denormal-Pflege der Kanalzüge — nicht je Frame, weil die Frage
    /// „steht alles auf null und ist alles ausgeklungen" achtmal je Frame
    /// zu stellen teurer wäre als der Effekt selbst.
    pub fn ordne(&mut self) {
        if !self.umgangen && self.ruht() {
            self.umgangen = true;
        }
    }

    /// Ob die Sendsteuerung ihr Bit in der Mischmaske freigeben darf.
    #[inline]
    pub(super) fn send_ruht(&self, stimme: usize) -> bool {
        self.send[stimme].ruht()
    }

    /// Zieht die Send-Rampe einer Stimme und gibt ihren Faktor.
    ///
    /// Getrennt von [`Self::schritt`], weil der Aufrufer zwischen beiden
    /// die acht Stimmen summiert. Wird nur gerufen, solange das Paar nicht
    /// umgangen ist — dann stehen alle Rampen ohnehin auf null, und ein
    /// Glätter, der sein Ziel schon hat, braucht keinen Schritt.
    #[inline]
    pub fn send_naechstes(&mut self, stimme: usize) -> f32 {
        self.send[stimme].naechstes()
    }

    /// Rechnet das Paar und gibt seinen nassen Beitrag zur Summe, je Seite.
    ///
    /// Wird nur gerufen, solange das Paar nicht umgangen ist; der
    /// Aufrufer addiert das Ergebnis. Ist es umgangen, addiert er gar
    /// nichts — auch keine Null, sonst wäre die Bitgleichheit für
    /// `-0.0` dahin.
    #[inline]
    pub fn schritt_stereo(&mut self, ein_l: f32, ein_r: f32) -> (f32, f32) {
        match self.typ {
            Effekttyp::Echo => {
                let nass = self.echo.schritt(ein_l, ein_r);
                if self.hall.ruht() {
                    nass
                } else {
                    let (hl, hr) = self.hall.schritt(0.0, 0.0);
                    (nass.0 + hl, nass.1 + hr)
                }
            }
            Effekttyp::Hall => {
                let nass = self.hall.schritt(ein_l, ein_r);
                if self.echo.ruht() {
                    nass
                } else {
                    let (el, er) = self.echo.schritt(0.0, 0.0);
                    (nass.0 + el, nass.1 + er)
                }
            }
        }
    }

    /// Nur Tests: das Monoabbild von [`Self::schritt_stereo`] bei gleichem Eingang auf
    /// beiden Seiten.
    #[cfg(test)]
    pub fn schritt(&mut self, ein: f32) -> f32 {
        let (nass_l, nass_r) = self.schritt_stereo(ein, ein);
        (nass_l + nass_r) * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Die Vorgabe ist umgangen — und dann rechnet niemand etwas.
    ///
    /// Hier am Baustein geprüft, dass er sich als umgangen meldet; die Bitgleichheit
    /// der Summe prüft der Test in `mod.rs`, weil erst dort die Addition steht.
    #[test]
    fn die_vorgabe_ist_umgangen_und_ruht() {
        let fx = StimmenFx::neu(SR);
        assert!(fx.umgangen(), "die Vorgabe ist umgangen");
        assert!(fx.ruht(), "und sie ruht");
    }

    /// Ein Send über null hebt die Umgehung sofort auf.
    #[test]
    fn ein_send_hebt_die_umgehung_sofort_auf() {
        let mut fx = StimmenFx::neu(SR);
        fx.setze_send(1, 0.5);
        assert!(!fx.umgangen(), "der Regler wirkt im naechsten Sample");
        assert!(!fx.ruht(), "und das Paar hat etwas zu tun");
    }

    /// Die Kontrolle zur Ruhe: Ein Send auf null lässt das Paar erst
    /// nach dem Ausklingen wieder ruhen — nicht sofort.
    ///
    /// Ohne diesen Test bestünde `nach_dem_ausklingen_ruht_es_wieder` auch
    /// dann, wenn `ruht()` nur die Ziele prüfte und die Fahne abschnitte.
    #[test]
    fn nach_dem_ausklingen_ruht_es_wieder() {
        let mut fx = StimmenFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.02, 0.3, 0.5);
        fx.setze_send(0, 1.0);
        for _ in 0..2_000 {
            let _ = fx.send_naechstes(0);
            let _ = fx.schritt(1.0);
        }
        assert!(!fx.ruht(), "mit Signal darf es nicht ruhen");

        fx.setze_send(0, 0.0);
        // Kurz nach dem Zurueckdrehen klingt die Fahne noch.
        for _ in 0..64 {
            let _ = fx.send_naechstes(0);
            let _ = fx.schritt(0.0);
        }
        assert!(!fx.ruht(), "die Fahne darf nicht abgeschnitten werden");
        fx.ordne();
        assert!(!fx.umgangen(), "und die Umgehung greift noch nicht");

        for _ in 0..(SR as usize * 3) {
            let _ = fx.send_naechstes(0);
            let _ = fx.schritt(0.0);
        }
        assert!(fx.ruht(), "nach dem Ausklingen muss es ruhen");
        fx.ordne();
        assert!(fx.umgangen(), "und dann wird es wieder uebersprungen");
    }

    /// Stimme 0 laut, Stimme 1 still.
    ///
    /// Gemessen wird der Beitrag des Paares bei gleichem Signal an zwei
    /// verschiedenen Sends. Die Fahne nach der einen muss klingen, nach
    /// der anderen nicht.
    #[test]
    fn nur_die_gesendete_stimme_landet_im_effekt() {
        let mut fx = StimmenFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.01, 0.5, 0.2);
        fx.setze_send(0, 1.0);
        fx.setze_send(1, 0.0);

        // Zwei Stimmen mit demselben Signal, verschiedene Sends.
        let mut spitze = 0.0f32;
        for i in 0..4_000 {
            let signal = if i < 480 { 1.0 } else { 0.0 };
            // Die zwei Rampen erst ziehen, dann rechnen: `schritt` und
            // `send_naechstes` borgen beide veraenderlich.
            let s0 = fx.send_naechstes(0);
            let s1 = fx.send_naechstes(1);
            let nass = fx.schritt(signal * s0 + signal * s1);
            if i > 1_000 {
                spitze = spitze.max(nass.abs());
            }
        }
        assert!(
            spitze > 0.01,
            "die gesendete Stimme muss nachklingen: {spitze}"
        );

        // Kontrolle: Beide Sends auf null, dasselbe Signal — nach dem
        // Ausklingen darf nichts mehr kommen.
        let mut leer = StimmenFx::neu(SR);
        leer.setze(Effekttyp::Echo, 0.01, 0.5, 0.2);
        leer.setze_send(0, 0.0);
        leer.setze_send(1, 0.0);
        let mut spitze_leer = 0.0f32;
        for i in 0..4_000 {
            let signal = if i < 480 { 1.0 } else { 0.0 };
            let s0 = leer.send_naechstes(0);
            let s1 = leer.send_naechstes(1);
            let nass = leer.schritt(signal * s0 + signal * s1);
            if i > 1_000 {
                spitze_leer = spitze_leer.max(nass.abs());
            }
        }
        assert!(
            spitze_leer <= 1e-9,
            "ohne Send darf nichts nachklingen: {spitze_leer}"
        );
    }

    /// Zwei Zeitbefehle im selben Block springen am Stimmen-Send nicht. Das Paar teilt sich
    /// `Echo::setze_zeit` mit dem Master und dem Insert; derselbe Aufbau wie dort: 100 Hz, Amplitude
    /// 0,5, Echozeit 0,5 s, die Befehle 0,505 und 0,510 s kommen auf einem Scheitel des Ausgangs ohne
    /// Frame dazwischen. Der erste Nachbarschritt nach dem Befehl gehört dazu.
    #[test]
    fn zwei_zeitbefehle_in_einem_block_springen_am_stimmen_send_nicht() {
        let sinus = |n: usize| {
            (0.5 * (2.0 * std::f64::consts::PI * 100.0 * n as f64 / 48_000.0).sin()) as f32
        };
        let n0 = 29_881usize;
        let mut fx = StimmenFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.5, 0.0, 0.0);
        fx.setze_send(0, 1.0);
        let mut letzter = 0.0f32;
        for n in 0..n0 {
            let s = fx.send_naechstes(0);
            letzter = fx.schritt(sinus(n) * s);
        }
        assert!(letzter.abs() > 0.49, "Voraussetzung: Scheitel: {letzter}");
        fx.setze(Effekttyp::Echo, 0.505, 0.0, 0.0);
        fx.setze(Effekttyp::Echo, 0.510, 0.0, 0.0);
        let mut groesster = 0.0f32;
        let mut erster = None;
        for n in n0..n0 + 4_000 {
            let s = fx.send_naechstes(0);
            let w = fx.schritt(sinus(n) * s);
            erster.get_or_insert(w - letzter);
            groesster = groesster.max((w - letzter).abs());
            letzter = w;
        }
        let erster = erster.unwrap_or(0.0);
        assert!(erster.abs() < 2e-3, "erster Nachbarschritt: {erster}");
        assert!(groesster < 0.013, "größter Nachbarschritt: {groesster}");
    }

    /// Ein NaN kippt weder Send noch Gerät.
    ///
    /// Dieselbe Regel wie bei jedem Pegel im Mixer.
    #[test]
    fn ein_nan_kippt_nichts() {
        let mut fx = StimmenFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.05, 0.5, 0.2);
        fx.setze_send(0, 0.5);
        fx.setze_send(0, f32::NAN);
        fx.setze(Effekttyp::Echo, f32::NAN, f32::NAN, f32::NAN);
        // Lange genug, dass die Rampe ihr Ziel wirklich erreicht: Bei 12 ms Zeitkonstante
        // ist sie nach 1000 Frames erst bei 0,41.
        for _ in 0..10_000 {
            let s = fx.send_naechstes(0);
            let nass = fx.schritt(0.25 * s);
            assert!(s.is_finite() && nass.is_finite(), "NaN ist durchgeschlagen");
        }
        // Und der letzte gute Wert steht noch.
        assert!(
            (fx.send[0].wert() - 0.5).abs() < 0.01,
            "der Send haelt seinen letzten guten Wert, nicht {}",
            fx.send[0].wert()
        );
    }

    /// Ein Stück Sequenzer: je Frame die Send-Rampe von Stimme 0 ziehen und das Paar rechnen —
    /// nur solange es nicht umgangen ist, wie `Sequenzer::naechstes` —, einmal je Block
    /// `ordne` (wie `Sequenzer::saeubere`). Gibt den größten Betrag am Ausgang des Paares zurück.
    fn sequenzer_takt(fx: &mut StimmenFx, frames: usize, ein: f32) -> f32 {
        let mut spitze = 0.0f32;
        for i in 0..frames {
            if i % 480 == 0 {
                fx.ordne();
            }
            if !fx.umgangen() {
                let s = fx.send_naechstes(0);
                spitze = spitze.max(fx.schritt(ein * s).abs());
            }
        }
        spitze
    }

    /// Zeit verlängern im Ruhezustand: Das Paar hat den Ring des Echos mit einem langen Ton
    /// gefüllt, alle Sends stehen auf null, und es ist übersprungen. Wird dann die Zeit verlängert,
    /// bleibt es in Ruhe und übersprungen — ein Echo, dessen `ruht()` an der eingestellten
    /// Verzögerung hinge, kippte hier auf falsch, und weil niemand ein übersprungenes Paar rechnet,
    /// bliebe es für immer so.
    ///
    /// Und wer das Paar danach wieder aufdreht, hört kein Geisterecho aus dem Puffer.
    #[test]
    fn zeit_verlaengern_im_ruhezustand_haelt_das_paar_in_ruhe_und_weckt_kein_geisterecho() {
        for neue_zeit in [0.25f32, 0.5, 1.0, 1.9] {
            let mut fx = StimmenFx::neu(SR);
            fx.setze(Effekttyp::Echo, 0.125, 0.0, 0.0);
            fx.setze_send(0, 1.0);
            // 2,5 s Dauerton: Der Ring des Echos ist von hinten bis vorn gefüllt.
            let ton = sequenzer_takt(&mut fx, 120_000, 0.5);
            assert!(ton > 0.4, "{neue_zeit} s: der Ton kam im Paar an: {ton}");
            assert!(
                !fx.umgangen(),
                "{neue_zeit} s: mit Send ist es nicht umgangen"
            );

            // Send zu, Stille: Das Paar findet in die Umgehung.
            fx.setze_send(0, 0.0);
            let mut vergangen = 0;
            while !fx.umgangen() {
                let _ = sequenzer_takt(&mut fx, 480, 0.0);
                vergangen += 480;
                assert!(
                    vergangen <= 200_000,
                    "{neue_zeit} s: das Paar findet nicht in die Umgehung"
                );
            }

            // Zeit verlängern, während alles ruht: Es bleibt in Ruhe und übersprungen.
            fx.setze(Effekttyp::Echo, neue_zeit, 0.0, 0.0);
            assert!(
                fx.ruht(),
                "{neue_zeit} s: eine längere Zeit darf die Ruhe nicht aufheben"
            );
            fx.ordne();
            assert!(
                fx.umgangen(),
                "{neue_zeit} s: und das Paar bleibt übersprungen"
            );

            // Wieder aufdrehen, mit Stille am Eingang: Es darf nichts zurückkommen.
            fx.setze_send(0, 1.0);
            let geist = sequenzer_takt(&mut fx, 4_000, 0.0);
            assert!(
                geist < 1e-6,
                "{neue_zeit} s: Geisterecho aus dem Puffer, Spitze {geist}"
            );
        }
    }

    /// Eine Stimme jenseits der acht wird verworfen, nicht gepanikt.
    #[test]
    fn eine_stimme_jenseits_der_acht_tut_nichts() {
        let mut fx = StimmenFx::neu(SR);
        fx.setze_send(MAX_STIMMEN, 1.0);
        fx.setze_send(usize::MAX, 1.0);
        assert!(fx.umgangen(), "ein Unsinn-Index schaltet nichts ein");
    }

    /// Der Typwechsel reisst die Fahne nicht ab.
    ///
    /// Dasselbe Verhalten wie am Master-Slot: Das abgewaehlte Werk laeuft
    /// leer weiter, solange es klingt.
    #[test]
    fn ein_typwechsel_reisst_die_fahne_nicht_ab() {
        let mut fx = StimmenFx::neu(SR);
        fx.setze(Effekttyp::Echo, 0.01, 0.6, 0.2);
        fx.setze_send(0, 1.0);
        for i in 0..2_000 {
            let signal = if i < 480 { 1.0 } else { 0.0 };
            let s = fx.send_naechstes(0);
            let _ = fx.schritt(signal * s);
        }
        // Jetzt auf Hall umschalten - das Echo klingt weiter.
        fx.setze(Effekttyp::Hall, 0.01, 0.6, 0.2);
        let mut spitze = 0.0f32;
        for _ in 0..480 {
            let _ = fx.send_naechstes(0);
            spitze = spitze.max(fx.schritt(0.0).abs());
        }
        assert!(
            spitze > 1e-6,
            "die Echofahne muss den Typwechsel ueberleben: {spitze}"
        );
    }
}
