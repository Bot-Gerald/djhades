//! Crossfader-Kurven und der Schutz vor dem Ausgang.
//!
//! Die Kurvenberechnung läuft nicht im Callback: `powf` pro Sample wäre teuer und
//! unnötig, weil sich die Kurve nur bei Faderbewegung ändert. Der Steuer-Pfad rechnet
//! die beiden Gains aus, der Callback rampt nur noch.
//!
//! Die Rechnung ist aus zwei Forderungen hergeleitet; sie stehen an [`kurvengains`].
//!
//! Diese Datei ist auch in `hades-mcp` eingebunden (dort `mod xfade`): Der Adapter
//! rechnet den Anteil eines Kanals an der Summe mit derselben Funktion.

/// Welche Kurve der Crossfader fährt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kurve {
    /// Additiv, Exponent 1. Der Standard.
    ///
    /// In der Mitte stehen beide Kanäle auf 1,0 — kein „Loch", wenn man einmischt.
    Mix,
    /// Constant Power, Exponent 2. Lautheitsrichtig für unkorrelierte Tracks,
    /// in der Mitte −3,01 dB je Kanal.
    ///
    /// Mitte: zwei korrelierte Decks +3,01 dB gegen eines, zwei unkorrelierte 0,00
    /// dB — die konstante Leistung, für die die Kurve gebaut ist.
    Club,
    /// Constant Power, sehr grosser Exponent: nahezu digitaler Schnitt.
    ///
    /// Mitte: wie `Club`, −3,01 dB je Kanal; schon knapp daneben steht eine Seite
    /// voll und die andere auf null.
    Cut,
}

impl Kurve {
    fn exponent(self) -> f64 {
        match self {
            Kurve::Mix => 1.0,
            Kurve::Club => 2.0,
            Kurve::Cut => 1000.0,
        }
    }

    fn konstante_leistung(self) -> bool {
        !matches!(self, Kurve::Mix)
    }
}

/// Das obere Ende der Kurvenstrecke — derselbe Exponent wie [`Kurve::Cut`].
///
/// Damit ist `wert = 1` genau die Raste „Cut", und die Strecke endet nicht irgendwo
/// neben ihr.
pub const KURVE_MAX_EXPONENT: f64 = 1000.0;

/// Ungerade, damit die Mitte getroffen wird statt zwischen zwei Punkten zu
/// liegen.
pub const BILD_PUNKTE: usize = 33;

/// Die grösste zulässige Totzone je Seite. Zwei halbe Reisen ergäben zusammen
/// eine Reise von null — dann wäre der Fader ein Schalter ohne Weg dazwischen.
pub const CUT_IN_MAX: f32 = 0.5;

/// Die Form des Crossfaders: Kurvenstrecke, Totzone je Seite, Hamster.
///
/// Eine Strecke und ein Schalter. `kurve` wählt die *Familie* — additiv (`Mix`)
/// oder konstante Leistung —, `wert` fährt innerhalb der Familie den Exponenten.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Form {
    /// Die Familie: additiv oder konstante Leistung.
    pub kurve: Kurve,
    /// Die Kurvenstrecke, 0…1. `None` heisst: der feste Exponent von `kurve`.
    ///
    /// `None` ist nicht dasselbe wie `Some(0.0)`, und genau darauf beruht
    /// die Verträglichkeit nach hinten: Ein Client, der das Feld weglässt,
    /// bekommt die feste Raste und keine andere Kurve.
    pub wert: Option<f32>,
    /// Totzone je Seite, 0…0,5 der Faderreise: `[links, rechts]`.
    ///
    /// Innerhalb der Totzone links steht A voll und B aus.
    pub cut_in: [f32; 2],
    /// Hamster: die Faderreise wird gespiegelt, `x' = 1 − x`.
    pub hamster: bool,
}

impl Form {
    /// Die Form, die eine der drei festen Rasten beschreibt — ohne Totzone, ohne
    /// Hamster, mit dem festen Exponenten der Kurve.
    pub fn fest(kurve: Kurve) -> Self {
        Self {
            kurve,
            wert: None,
            cut_in: [0.0, 0.0],
            hamster: false,
        }
    }

    /// Der Exponent, den diese Form fährt.
    fn exponent(self) -> f64 {
        match self.wert {
            // Logarithmisch von 1 bis 1000: Jede Reglerhälfte ändert dieselbe
            // Zahl von Verdopplungen, nicht dieselbe Zahl von Einheiten. Linear
            // läge der ganze hörbare Teil im ersten Prozent des Weges.
            Some(w) if w.is_finite() => KURVE_MAX_EXPONENT.powf(f64::from(w.clamp(0.0, 1.0))),
            // Fehlt der Wert — oder ist er NaN —, gilt die feste Raste.
            _ => self.kurve.exponent(),
        }
    }
}

/// Dieselben Gains, aber mit Kurvenstrecke, Totzone und Hamster.
///
/// Die drei wirken nacheinander und in dieser Reihenfolge: erst Hamster
/// (er spiegelt die ganze Reise, also auch die Totzonen), dann die Totzone
/// (sie verkürzt die Reise), dann die Kurve über der verkürzten Reise.
pub fn gains_form(position: f32, form: Form) -> (f32, f32) {
    let p = if position.is_finite() {
        position.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let links = totzone(form.cut_in[0]);
    let rechts = totzone(form.cut_in[1]);

    let pos = if links <= 0.0 && rechts <= 0.0 {
        // Ohne Totzone bleibt die Reise, wie sie ist. Der Umweg über 0…1 und
        // zurück wäre in f32 nicht die Identität — bei p = 1e-8 käme
        // glatt 0 heraus —, und ohne Totzone soll jede Stellung unverändert
        // in die Kurve gehen.
        if form.hamster { -p } else { p }
    } else {
        // In 0…1 gerechnet: In dieser Zählung sind Hamster und Totzone je eine Zeile.
        let mut x = (p + 1.0) * 0.5;
        if form.hamster {
            x = 1.0 - x;
        }
        let reise = 1.0 - links - rechts;
        let x = if x <= links {
            0.0
        } else if x >= 1.0 - rechts {
            1.0
        } else if reise > 0.0 {
            (x - links) / reise
        } else {
            // Zwei halbe Totzonen lassen keine Reise übrig. Statt durch null
            // zu teilen, steht der Fader dann in der Mitte.
            0.5
        };
        x * 2.0 - 1.0
    };

    kurvengains(pos, form.exponent(), form.kurve.konstante_leistung())
}

/// Die Kurve als Stützstellen für die Anzeige — `[gain_a, gain_b]` je Punkt,
/// gleichmässig über die ganze Faderreise.
///
/// Dieselbe Rechnung, die auch den Ton macht. Die Oberfläche baut die Form
/// nicht nach; eine zweite Wahrheit über die Kurve wäre eine zu viel.
pub fn bild(form: Form) -> [[f32; 2]; BILD_PUNKTE] {
    std::array::from_fn(|i| {
        let p = i as f32 / (BILD_PUNKTE - 1) as f32 * 2.0 - 1.0;
        let (a, b) = gains_form(p, form);
        [a, b]
    })
}

/// Hält eine Totzone im gültigen Bereich. NaN heisst „keine".
fn totzone(p: f32) -> f32 {
    if p.is_finite() {
        p.clamp(0.0, CUT_IN_MAX)
    } else {
        0.0
    }
}

/// Darunter ist der weichende Kanal aus und steht auf exakt null: −144 dB, so weit unten endet auch eine
/// 24-Bit-Datei. Ohne die Schwelle bliebe an einer steilen Flanke ein Rest wie 10⁻³⁰ stehen.
const AUS: f64 = 6.0e-8;

/// Die nackte Kurve: Stellung, Exponent, Familie — mehr nicht. Gibt `(Gain A, Gain B)`.
///
/// Zwei Forderungen: Additiv bleibt der führende Kanal auf 1, und der weichende fällt
/// von 1 in der Mitte auf 0 am Anschlag (`1 − abstand^t`). Bei konstanter Leistung gilt
/// überall `a² + b² = 1`.
fn kurvengains(stellung: f32, t: f64, konstant: bool) -> (f32, f32) {
    let abstand = f64::from(stellung).abs();
    let (fuehrt, weicht) = if konstant {
        let rest = 1.0 - abstand;
        let anteil = 0.5 * rest.powf(t);
        let winkel = anteil.atan2(1.0 - anteil);
        (winkel.cos(), winkel.sin())
    } else {
        (1.0, 1.0 - abstand.powf(t))
    };
    let weicht = if weicht < AUS { 0.0 } else { weicht };
    let (fuehrt, weicht) = (fuehrt as f32, weicht as f32);
    if stellung < 0.0 {
        (fuehrt, weicht)
    } else {
        (weicht, fuehrt)
    }
}

/// Kubischer Soft-Clip als erste Schutzstufe vor dem Ausgang.
///
/// Weicher als eine reine Klemmung und ohne Knick bei |x| = 1. Die Form
/// `x − x³/3` hat Linearverstärkung 1 und ein Maximum von 2/3; mit dem Faktor 1,5
/// davor bleibt die Verstärkung bei kleinen Pegeln 1,0 und das Maximum 1,0.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    const SKALA: f32 = 1.5;
    let y = x / SKALA;
    if y <= -1.0 {
        -1.0
    } else if y >= 1.0 {
        1.0
    } else {
        SKALA * (y - y * y * y / 3.0)
    }
}

/// Die allerletzte Zeile vor cpal: harte Klemmung als Sicherheitsnetz.
///
/// Verlässt man sich auf den Windows-Mixer, clippt der unkontrolliert — und die
/// eigene Clip-Anzeige merkt nichts davon.
#[inline]
pub fn klemme(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nahe(a: f32, b: f32, toleranz: f32) -> bool {
        (a - b).abs() < toleranz
    }

    #[test]
    fn additive_mitte_laesst_beide_voll() {
        // Der wichtigste Kontrollwert: additiv in der Mitte = kein Loch.
        let (a, b) = gains_form(0.0, Form::fest(Kurve::Mix));
        assert!(nahe(a, 1.0, 1e-6), "a war {a}");
        assert!(nahe(b, 1.0, 1e-6), "b war {b}");
    }

    #[test]
    fn additiv_ganz_aussen_schaltet_ab() {
        let (a, b) = gains_form(-1.0, Form::fest(Kurve::Mix));
        assert!(nahe(a, 1.0, 1e-6) && nahe(b, 0.0, 1e-6), "links: {a}, {b}");
        let (a, b) = gains_form(1.0, Form::fest(Kurve::Mix));
        assert!(nahe(a, 0.0, 1e-6) && nahe(b, 1.0, 1e-6), "rechts: {a}, {b}");
    }

    #[test]
    fn additiv_ist_linear() {
        // Bei t=1 muss die Mitte zwischen Rand und Mitte genau die Hälfte sein.
        let (a, b) = gains_form(0.5, Form::fest(Kurve::Mix));
        assert!(nahe(a, 0.5, 1e-6), "a war {a}");
        assert!(nahe(b, 1.0, 1e-6), "b war {b}");
    }

    #[test]
    fn constant_power_haelt_die_leistung() {
        // Definition: ga² + gb² = 1 an jeder Stelle.
        for i in -20..=20 {
            let p = i as f32 / 20.0;
            let (a, b) = gains_form(p, Form::fest(Kurve::Club));
            let leistung = a * a + b * b;
            assert!(
                nahe(leistung, 1.0, 1e-4),
                "bei p={p} war ga²+gb² = {leistung}"
            );
        }
    }

    #[test]
    fn constant_power_mitte_liegt_bei_minus_drei_db() {
        // 1/sqrt(2) = 0,7071 = -3,01 dB.
        let erwartet = std::f32::consts::FRAC_1_SQRT_2;
        let (a, b) = gains_form(0.0, Form::fest(Kurve::Club));
        assert!(nahe(a, erwartet, 1e-4), "a war {a}");
        assert!(nahe(b, erwartet, 1e-4), "b war {b}");
    }

    #[test]
    fn cut_schneidet_hart() {
        // Schon knapp neben der Mitte ist eine Seite zu - exakt, nicht „fast“.
        let (a, b) = gains_form(0.05, Form::fest(Kurve::Cut));
        assert_eq!((a, b), (0.0, 1.0), "Cut bei p=0,05");
    }

    /// Die Kurvenstrecke am unteren Ende: Exponent 1, konstante Leistung.
    #[test]
    fn kurvenwert_null_ist_konstante_leistung_mit_minus_drei_db() {
        let form = Form {
            wert: Some(0.0),
            ..Form::fest(Kurve::Club)
        };
        let (a, b) = gains_form(0.0, form);
        let erwartet = std::f32::consts::FRAC_1_SQRT_2;
        assert!(nahe(a, erwartet, 1e-4), "a war {a}");
        assert!(nahe(b, erwartet, 1e-4), "b war {b}");
        let db = 20.0 * a.log10();
        assert!(nahe(db, -3.01, 0.02), "das waren {db} dB, nicht -3,01");
    }

    /// An den drei Stellen der Probe, relativ zur Mitte: bei 0,25 +2,92 gegen +2,55 dB (0,37 dB Abstand, die Probe
    /// verlangt mehr als 0,15), in der Mitte beide −3,01 dB je Kanal, bei 0,75 −13,98 gegen −6,99 dB.
    #[test]
    fn raste_club_und_strecke_null_sind_bei_einem_viertel_verschieden() {
        let raste = Form::fest(Kurve::Club);
        let strecke = Form {
            wert: Some(0.0),
            ..raste
        };
        // Faderreise 0…1 wie in der Probe, Position −1…1 wie im Protokoll; A ist der Kanal der Probe.
        let hub = |form: Form, reise: f32| {
            let (a, _) = gains_form(reise * 2.0 - 1.0, form);
            let (mitte, _) = gains_form(0.0, form);
            20.0 * (a / mitte).log10()
        };
        for form in [raste, strecke] {
            let (a, b) = gains_form(0.0, form);
            assert!(
                nahe(a, std::f32::consts::FRAC_1_SQRT_2, 1e-5),
                "{form:?}: a = {a}"
            );
            assert!(
                nahe(b, std::f32::consts::FRAC_1_SQRT_2, 1e-5),
                "{form:?}: b = {b}"
            );
            assert!(nahe(hub(form, 0.5), 0.0, 1e-4), "{form:?}: Mitte");
        }
        let (raste_25, strecke_25) = (hub(raste, 0.25), hub(strecke, 0.25));
        assert!(
            nahe(raste_25, 2.9226, 0.005),
            "Raste club bei 0,25: {raste_25} dB"
        );
        assert!(
            nahe(strecke_25, 2.5527, 0.005),
            "Strecke 0 bei 0,25: {strecke_25} dB"
        );
        let abstand = raste_25 - strecke_25;
        assert!(nahe(abstand, 0.37, 0.005), "Abstand bei 0,25: {abstand} dB");
        assert!(abstand > 0.15, "die Schwelle der Probe hält: {abstand} dB");
        let (raste_75, strecke_75) = (hub(raste, 0.75), hub(strecke, 0.75));
        assert!(
            nahe(raste_75, -13.9794, 0.005),
            "Raste club bei 0,75: {raste_75} dB"
        );
        assert!(
            nahe(strecke_75, -6.9897, 0.005),
            "Strecke 0 bei 0,75: {strecke_75} dB"
        );
    }

    /// Und am oberen Ende: ein Schnitt. Knapp links ist A voll und B aus,
    /// knapp rechts umgekehrt — der Punkt liegt zwischen 0,49 und 0,51.
    #[test]
    fn kurvenwert_eins_schneidet_neben_der_mitte() {
        let form = Form {
            wert: Some(1.0),
            ..Form::fest(Kurve::Club)
        };
        let (a, b) = gains_form(-0.02, form);
        assert!(a > 0.999 && b < 0.001, "knapp links: {a}, {b}");
        let (a, b) = gains_form(0.02, form);
        assert!(a < 0.001 && b > 0.999, "knapp rechts: {a}, {b}");
    }

    /// Der Exponent läuft logarithmisch: `wert = 1` trifft genau die Raste `Cut`.
    #[test]
    fn das_obere_ende_der_strecke_ist_die_alte_raste_cut() {
        let form = Form {
            wert: Some(1.0),
            ..Form::fest(Kurve::Cut)
        };
        for i in -20..=20 {
            let p = i as f32 / 20.0;
            assert_eq!(
                gains_form(p, form),
                gains_form(p, Form::fest(Kurve::Cut)),
                "bei p={p}"
            );
        }
    }

    /// Die Totzone hält eine Seite voll — und die andere exakt auf null.
    /// Kein „fast", weil der Fader in der Totzone am Anschlag steht.
    #[test]
    fn die_totzone_haelt_eine_seite_voll_und_die_andere_zu() {
        let form = Form {
            cut_in: [0.1, 0.0],
            ..Form::fest(Kurve::Club)
        };
        // x = 0,05 in der Zählung 0…1 ist p = −0,9.
        let (a, b) = gains_form(-0.9, form);
        assert_eq!((a, b), (1.0, 0.0), "in der Totzone links: {a}, {b}");
        // Direkt hinter der Totzone geht es los, aber noch nicht weit.
        let (a, b) = gains_form(-0.75, form);
        assert!(a > 0.99 && b > 0.0, "hinter der Totzone: {a}, {b}");
        // Ohne Totzone ist an derselben Stelle schon etwas offen.
        let (_, b_ohne) = gains_form(-0.9, Form::fest(Kurve::Club));
        assert!(b_ohne > 0.0, "ohne Totzone waere B offen: {b_ohne}");
    }

    /// Beide Totzonen zugleich, und die Reise dazwischen bleibt stetig.
    #[test]
    fn zwei_totzonen_verkuerzen_die_reise_ohne_sprung() {
        let form = Form {
            cut_in: [0.25, 0.25],
            ..Form::fest(Kurve::Club)
        };
        assert_eq!(gains_form(-0.6, form), (1.0, 0.0), "links");
        assert_eq!(gains_form(0.6, form), (0.0, 1.0), "rechts");
        // In der Mitte steht die Kurve trotzdem auf ihrem Mittelwert.
        let (a, b) = gains_form(0.0, form);
        assert!(
            nahe(a, b, 1e-4) && nahe(a * a + b * b, 1.0, 1e-4),
            "{a}, {b}"
        );
    }

    /// Hamster spiegelt die ganze Reise: `f(x)` mit Hamster ist `f(−x)` ohne.
    #[test]
    fn hamster_spiegelt_die_reise() {
        let ohne = Form {
            cut_in: [0.2, 0.05],
            ..Form::fest(Kurve::Club)
        };
        let mit = Form {
            hamster: true,
            ..ohne
        };
        for i in -20..=20 {
            let p = i as f32 / 20.0;
            let (ha, hb) = gains_form(p, mit);
            let (oa, ob) = gains_form(-p, ohne);
            // Auf ein Bit genau geht es nicht: Mit Totzone läuft die Rechnung
            // über 0…1, und dort ist `1 − x` nicht spiegelsymmetrisch zum
            // Runden. 1e-6 ist zehntausendmal feiner als hörbar.
            assert!(nahe(ha, oa, 1e-6) && nahe(hb, ob, 1e-6), "bei p={p}");
        }
        // Ohne Totzone gilt die Spiegelung Bit für Bit — dort ist sie ein
        // Vorzeichenwechsel und keine Rechnung.
        let blank = Form::fest(Kurve::Club);
        let blank_mit = Form {
            hamster: true,
            ..blank
        };
        for i in -20..=20 {
            let p = i as f32 / 20.0;
            assert_eq!(gains_form(p, blank_mit), gains_form(-p, blank), "p={p}");
        }
        // Und das Hörbare daran: ganz links spielt B, nicht A.
        let (a, b) = gains_form(-1.0, mit);
        assert_eq!((a, b), (0.0, 1.0), "ganz links mit Hamster: {a}, {b}");
    }

    /// Die festgehaltenen Werte der drei Rasten, Bit für Bit.
    #[test]
    fn die_drei_rasten_stehen_auf_ihren_festgehaltenen_werten() {
        let referenz: [(Kurve, f32, f32, f32); 27] = [
            (Kurve::Mix, -1.0, 1.0, 0.0),
            (Kurve::Mix, -0.75, 1.0, 2.5e-1),
            (Kurve::Mix, -0.5, 1.0, 5e-1),
            (Kurve::Mix, -0.25, 1.0, 7.5e-1),
            (Kurve::Mix, 0.0, 1.0, 1.0),
            (Kurve::Mix, 0.25, 7.5e-1, 1.0),
            (Kurve::Mix, 0.5, 5e-1, 1.0),
            (Kurve::Mix, 0.75, 2.5e-1, 1.0),
            (Kurve::Mix, 1.0, 0.0, 1.0),
            (Kurve::Club, -1.0, 1.0, 0.0),
            (Kurve::Club, -0.75, 9.994801e-1, 3.2241292e-2),
            (Kurve::Club, -0.5, 9.8994946e-1, 1.4142136e-1),
            (Kurve::Club, -0.25, 9.3124276e-1, 3.6439934e-1),
            (Kurve::Club, 0.0, 7.0710677e-1, 7.0710677e-1),
            (Kurve::Club, 0.25, 3.6439934e-1, 9.3124276e-1),
            (Kurve::Club, 0.5, 1.4142136e-1, 9.8994946e-1),
            (Kurve::Club, 0.75, 3.2241292e-2, 9.994801e-1),
            (Kurve::Club, 1.0, 0.0, 1.0),
            (Kurve::Cut, -1.0, 1.0, 0.0),
            (Kurve::Cut, -0.75, 1.0, 0.0),
            (Kurve::Cut, -0.5, 1.0, 0.0),
            (Kurve::Cut, -0.25, 1.0, 0.0),
            (Kurve::Cut, 0.0, 7.0710677e-1, 7.0710677e-1),
            (Kurve::Cut, 0.25, 0.0, 1.0),
            (Kurve::Cut, 0.5, 0.0, 1.0),
            (Kurve::Cut, 0.75, 0.0, 1.0),
            (Kurve::Cut, 1.0, 0.0, 1.0),
        ];
        for (kurve, p, ea, eb) in referenz {
            let (a, b) = gains_form(p, Form::fest(kurve));
            assert_eq!(
                (a, b),
                (ea, eb),
                "{kurve:?} bei p={p} steht nicht auf seinem Wert"
            );
        }
    }

    /// Die Forderung, aus der die Kurve kommt, über die ganze Strecke und nicht nur an den Rasten: konstante
    /// Leistung heißt `a² + b² = 1` auf die Rundung einer `f32` genau, die laute Seite führt, und beide Hälften
    /// sind Bit für Bit gespiegelt — auch die steilste Flanke in der Mitte.
    #[test]
    fn konstante_leistung_liegt_auf_dem_viertelkreis_und_ist_gespiegelt() {
        for schritt in 0..=40 {
            let form = Form {
                wert: Some(schritt as f32 / 40.0),
                ..Form::fest(Kurve::Club)
            };
            // Grob über die Reise, fein um die Mitte: Dort liegt bei großem Exponenten die ganze Flanke.
            for i in -400..=400i32 {
                for p in [i as f32 / 400.0, i as f32 / 400_000.0] {
                    let (a, b) = gains_form(p, form);
                    let leistung = f64::from(a).powi(2) + f64::from(b).powi(2);
                    assert!(
                        (leistung - 1.0).abs() < 1.5e-7,
                        "{form:?} bei {p}: a² + b² = {leistung}"
                    );
                    assert!(if p < 0.0 { a >= b } else { b >= a }, "{form:?} bei {p}");
                    let (ga, gb) = gains_form(-p, form);
                    assert_eq!((a, b), (gb, ga), "{form:?} bei {p}: nicht gespiegelt");
                }
            }
        }
    }

    /// Dieselbe Forderung für die additive Familie: Die laute Seite steht exakt voll, die leise fällt vom
    /// vollen Pegel in der Mitte ohne Umkehr auf exakt null am Anschlag.
    #[test]
    fn additiv_haelt_die_laute_seite_voll_und_die_leise_faellt_ohne_umkehr() {
        for schritt in 0..=40 {
            let form = Form {
                wert: Some(schritt as f32 / 40.0),
                ..Form::fest(Kurve::Mix)
            };
            let mut vorher = f32::INFINITY;
            for i in 0..=400i32 {
                let p = i as f32 / 400.0;
                let (a, b) = gains_form(p, form);
                assert_eq!(b, 1.0, "{form:?} bei {p}: die laute Seite");
                assert!(a <= vorher, "{form:?} bei {p}: {a} nach {vorher}");
                assert_eq!(gains_form(-p, form), (b, a), "{form:?} bei {p}");
                vorher = a;
            }
            assert_eq!(gains_form(0.0, form), (1.0, 1.0), "{form:?}: Mitte");
            assert_eq!(vorher, 0.0, "{form:?}: Anschlag");
        }
    }

    /// Das Kurvenbild ist dieselbe Rechnung wie der Ton — Punkt für Punkt.
    #[test]
    fn das_bild_zeigt_genau_das_was_klingt() {
        let form = Form {
            wert: Some(0.35),
            cut_in: [0.15, 0.05],
            hamster: true,
            ..Form::fest(Kurve::Club)
        };
        let b = bild(form);
        assert_eq!(b.len(), 33, "33 Stützstellen, ungerade, Mitte getroffen");
        for (i, punkt) in b.iter().enumerate() {
            let p = i as f32 / 32.0 * 2.0 - 1.0;
            assert_eq!([punkt[0], punkt[1]], {
                let (a, bb) = gains_form(p, form);
                [a, bb]
            });
        }
        // Der mittlere Punkt liegt wirklich in der Mitte.
        let (a, bb) = gains_form(0.0, form);
        assert_eq!(b[16], [a, bb]);
    }

    /// Unsinnige Formangaben entgleisen nicht — sie werden geklemmt.
    #[test]
    fn unsinnige_formangaben_entgleisen_nicht() {
        for wert in [f32::NAN, -5.0, 12.0, f32::INFINITY] {
            for cut in [f32::NAN, -1.0, 9.0] {
                let form = Form {
                    wert: Some(wert),
                    cut_in: [cut, cut],
                    hamster: true,
                    ..Form::fest(Kurve::Club)
                };
                for i in -10..=10 {
                    let (a, b) = gains_form(i as f32 / 10.0, form);
                    assert!(a.is_finite() && b.is_finite(), "wert={wert} cut={cut}");
                    assert!((0.0..=1.001).contains(&a) && (0.0..=1.001).contains(&b));
                }
            }
        }
    }

    #[test]
    fn gains_werden_nie_negativ() {
        // Ein negativer Gain würde die Phase drehen — das hört man sofort.
        for kurve in [Kurve::Mix, Kurve::Club, Kurve::Cut] {
            for i in -100..=100 {
                let (a, b) = gains_form(i as f32 / 100.0, Form::fest(kurve));
                assert!(a >= 0.0 && b >= 0.0, "negativ bei {kurve:?}: {a}, {b}");
                assert!(a <= 1.001 && b <= 1.001, "über 1 bei {kurve:?}: {a}, {b}");
            }
        }
    }

    #[test]
    fn unsinnige_positionen_entgleisen_nicht() {
        for p in [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e30, -1e30] {
            for kurve in [Kurve::Mix, Kurve::Club, Kurve::Cut] {
                let (a, b) = gains_form(p, Form::fest(kurve));
                assert!(a.is_finite() && b.is_finite(), "bei {p} und {kurve:?}");
                assert!(a >= 0.0 && b >= 0.0);
            }
        }
    }

    #[test]
    fn soft_clip_ist_bei_kleinen_pegeln_durchsichtig() {
        for x in [-0.1f32, -0.01, 0.0, 0.01, 0.1] {
            assert!(
                nahe(soft_clip(x), x, 0.002),
                "bei {x} kam {} heraus",
                soft_clip(x)
            );
        }
    }

    #[test]
    fn soft_clip_bleibt_im_bereich_und_ist_monoton() {
        let mut vorher = f32::NEG_INFINITY;
        for i in -300..=300 {
            let x = i as f32 / 100.0;
            let y = soft_clip(x);
            assert!((-1.0..=1.0).contains(&y), "bei {x} kam {y}");
            assert!(y >= vorher - 1e-6, "nicht monoton bei {x}");
            vorher = y;
        }
    }

    #[test]
    fn klemme_faengt_auch_nan_ab() {
        assert_eq!(klemme(2.0), 1.0);
        assert_eq!(klemme(-2.0), -1.0);
        assert_eq!(klemme(0.5), 0.5);
        assert_eq!(klemme(f32::NAN), 0.0);
        assert_eq!(klemme(f32::INFINITY), 0.0);
    }
}
