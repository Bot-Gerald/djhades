//! Welcher Klang auf einer Spur liegt — und sein Zustand.
//!
//! Echtzeit-Zone.
//!
//! Der Klang einer Spur ist ein Wert, nicht ihr Index.
//!
//! Jede Spur trägt einen [`Klangart`]-Wert, und der Auslöser fragt den Klang der
//! Spur, nicht ihre Nummer.

use super::fm::EPiano;
use super::geraete::{GeraeteStimme, GeraeteZustand, Innen};
use super::instrumente::{Acid, Sub};
use super::pluck::{Leitung, Pluck};
use super::stapel::Stapel;
use super::stimmen::{HiHat, Kick, Percussion, Percussionart, Snare};
use super::synth::Bass;

#[cfg(test)]
thread_local! {
    /// Nur Tests: Solange hier ein Faktorpaar steht, gibt jeder gebaute Klang ausser `Stumm`
    /// sein Monosignal als `(w * links, w * rechts)` und meldet sich als Stereoquelle. So
    /// laesst sich der Stereo-Stimmenbus von der Quelle bis zur Summe pruefen. Im Release-Bau
    /// gibt es diese Zeilen nicht.
    pub(crate) static STEREO_TESTQUELLE: std::cell::Cell<Option<(f32, f32)>> =
        const { std::cell::Cell::new(None) };
}

/// Welcher Klang auf einer Spur liegt.
///
/// `Stumm` ist die Vorgabe für alles ab der fünften Spur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Klangart {
    Kick,
    Snare,
    HiHat,
    /// Die melodische Stimme: Sägezahn, Tiefpass, ADSR.
    Bass,
    /// Ein reiner Sinus mit Hüllkurve — der billigste Klang.
    Sub,
    /// Derselbe Sägezahn wie der Bass, mit einer Hüllkurve auf dem Filter und mehr
    /// Resonanz.
    Acid,
    /// Zwei Operatoren, Frequenzmodulation nach Chowning.
    EPiano,
    /// Ein Sägezahnstapel mit langsamem Anstieg.
    Pad,
    /// Derselbe Stapel, der sofort da ist.
    Lead,
    /// Die gezupfte Saite nach Karplus-Strong.
    ///
    /// Der einzige Klang mit einer Verzoegerungsleitung — sie liegt
    /// nicht in seinem Zustand, sondern im [`super::Sequenzer`], und wird
    /// beim Anschlag und bei jedem Sample hereingereicht.
    Pluck,
    /// Synthetische Percussion, ohne Sampledateien.
    Clap,
    Tom,
    Rim,
    Cowbell,
    MetalHat,
    Noise,
    /// Kein gebauter Klang. Die Spur ist ein reiner Sample-Platz.
    ///
    /// Bleibt der letzte Eintrag, und die neuen stehen davor: Auf dem
    /// Draht zählen Namen, nicht Zahlen, aber wer die Liste liest, soll das
    /// Fehlen eines Instruments am Ende finden.
    #[default]
    Stumm,
    /// Eine Stimme der Hades-Beatgeräte. Steht nicht in [`Klangart::ALLE`]: Die
    /// Gerätestimmen kennt der Gerätekatalog.
    Geraet(GeraeteStimme),
}

impl Klangart {
    /// Vollstaendige Palette, auch fuer Fehlermeldungen im Steuerpfad.
    pub const ALLE: [Self; 17] = [
        Self::Kick,
        Self::Snare,
        Self::HiHat,
        Self::Bass,
        Self::Sub,
        Self::Acid,
        Self::EPiano,
        Self::Pad,
        Self::Lead,
        Self::Pluck,
        Self::Clap,
        Self::Tom,
        Self::Rim,
        Self::Cowbell,
        Self::MetalHat,
        Self::Noise,
        Self::Stumm,
    ];

    /// Nur fuer Steuerpfad/Fehlermeldung; alloziert einen String.
    pub fn erlaubte_namen() -> String {
        Self::ALLE
            .iter()
            .map(|art| art.name())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Die Regler, die zu einem vollstaendigen Klangsatz gehoeren.
    ///
    /// Die Reihenfolge ist Teil des internen Befehlsvertrags: Auf der
    /// Leitung kommen Namen an, im kleinen Echtzeitbefehl hoechstens drei
    /// Werte. Damit traegt der Callback weder Strings noch einen Heap-Puffer.
    pub fn regler(self) -> &'static [KlangParam] {
        const DRUM: &[KlangParam] = &[KlangParam::Ton, KlangParam::Dauer, KlangParam::Druck];
        const BASS: &[KlangParam] = &[KlangParam::Dauer, KlangParam::Druck];
        const SUB: &[KlangParam] = &[KlangParam::Tiefe, KlangParam::Oktave];
        const ACID: &[KlangParam] = &[KlangParam::Hoehe, KlangParam::Abfall, KlangParam::Guete];
        const EPIANO: &[KlangParam] = &[
            KlangParam::Verhaeltnis,
            KlangParam::Anschlag,
            KlangParam::Abklingen,
        ];
        const STAPEL: &[KlangParam] = &[
            KlangParam::Stimmen,
            KlangParam::Spreizung,
            KlangParam::Ausklang,
        ];
        const PLUCK: &[KlangParam] = &[KlangParam::Daempfung, KlangParam::Haerte];

        match self {
            Self::Kick
            | Self::Snare
            | Self::HiHat
            | Self::Clap
            | Self::Tom
            | Self::Rim
            | Self::Cowbell
            | Self::MetalHat
            | Self::Noise => DRUM,
            Self::Bass => BASS,
            Self::Sub => SUB,
            Self::Acid => ACID,
            Self::EPiano => EPIANO,
            Self::Pad | Self::Lead => STAPEL,
            Self::Pluck => PLUCK,
            // Gerätestimmen haben eine eigene Parametertafel im Katalog.
            Self::Stumm | Self::Geraet(_) => &[],
        }
    }

    /// Der Name auf der Leitung. Kleingeschrieben, ohne Umlaut.
    ///
    /// Ein Name und keine Zahl, aus demselben Grund wie bei den Stimmen:
    /// Eine Zahl auf dem Draht ist eine Adresse, die beim nächsten Einschub
    /// in der Mitte verrutscht.
    pub fn name(self) -> &'static str {
        match self {
            Klangart::Kick => "kick",
            Klangart::Snare => "snare",
            Klangart::HiHat => "hihat",
            Klangart::Bass => "bass",
            Klangart::Sub => "sub",
            Klangart::Acid => "acid",
            Klangart::EPiano => "epiano",
            Klangart::Pad => "pad",
            Klangart::Lead => "lead",
            Klangart::Pluck => "pluck",
            Klangart::Clap => "clap",
            Klangart::Tom => "tom",
            Klangart::Rim => "rim",
            Klangart::Cowbell => "cowbell",
            Klangart::MetalHat => "metalhat",
            Klangart::Noise => "noise",
            Klangart::Stumm => "stumm",
            Klangart::Geraet(g) => g.name(),
        }
    }

    /// Die Klangart zu einem Namen — `None`, wenn er unbekannt ist.
    ///
    /// `None` und nicht `Stumm`: Ein Tippfehler auf der Leitung soll
    /// abgewiesen werden und nicht stillschweigend eine Spur verstummen
    /// lassen. Der Steuer-Pfad macht daraus eine Absage (Muster: `seqVoices`).
    pub fn von_name(s: &str) -> Option<Klangart> {
        match s {
            "kick" => Some(Klangart::Kick),
            "snare" => Some(Klangart::Snare),
            "hihat" => Some(Klangart::HiHat),
            "bass" => Some(Klangart::Bass),
            "sub" => Some(Klangart::Sub),
            "acid" => Some(Klangart::Acid),
            "epiano" => Some(Klangart::EPiano),
            "pad" => Some(Klangart::Pad),
            "lead" => Some(Klangart::Lead),
            "pluck" => Some(Klangart::Pluck),
            "clap" => Some(Klangart::Clap),
            "tom" => Some(Klangart::Tom),
            "rim" => Some(Klangart::Rim),
            "cowbell" => Some(Klangart::Cowbell),
            "metalhat" => Some(Klangart::MetalHat),
            "noise" => Some(Klangart::Noise),
            "stumm" => Some(Klangart::Stumm),
            _ => super::geraete::stimme_von_name(s).map(Klangart::Geraet),
        }
    }

    /// Die Vorgabe je Spur: die vier gebauten auf den ersten vier Plätzen.
    pub fn vorgabe(index: usize) -> Klangart {
        match index {
            0 => Klangart::Kick,
            1 => Klangart::Snare,
            2 => Klangart::HiHat,
            3 => Klangart::Bass,
            _ => Klangart::Stumm,
        }
    }
}

/// Welcher Regler eines Klangs gemeint ist.
///
/// Namen und keine Nummern, aus demselben Grund wie bei [`Klangart`]: Ein Index
/// ist eine Adresse, die beim nächsten Einschub verrutscht. Und nicht jeder Klang
/// hat jeden Regler — was er nicht kennt, lässt er liegen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KlangParam {
    /// Sub: die Nachklingzeit.
    Tiefe,
    /// Sub: der Anteil der Oktave darüber, 0…1.
    Oktave,
    /// Acid: wie weit die Hüllkurve den Filter aufreisst.
    Hoehe,
    /// Acid: wie schnell er wieder zufällt.
    Abfall,
    /// Acid: die Güte des Filters.
    Guete,
    /// E-Piano: das Verhältnis m: c, gerastet.
    Verhaeltnis,
    /// E-Piano: der Startindex I₀ — wie hell der Anschlag ist.
    Anschlag,
    /// E-Piano: wie schnell der Index fällt.
    Abklingen,
    /// Pad/Lead: wie viele Sägezähne laufen — 3, 5 oder 7.
    Stimmen,
    /// Pad/Lead: wie weit sie auseinanderliegen, 0…1.
    Spreizung,
    /// Pad/Lead: wie lange der Ton nach dem Loslassen steht (Sekunden).
    Ausklang,
    /// Pluck: wie lange die Saite steht.
    Daempfung,
    /// Pluck: wie hell der Anschlag ist, 0…1.
    Haerte,
    /// Percussion: Ton-/Filterlage, -12 bis +12 Halbtoene, Vorgabe 0.
    Ton,
    Dauer,
    /// Percussion/Bass: weiche Klangverdichtung, 0 bis 1, Vorgabe 0.
    Druck,
}

/// „Halte, bis losgelassen wird": keine feste Laenge.
///
/// Eine Taste haelt, bis der Finger geht.
pub const HALTEN: u32 = u32::MAX;

/// Ein Feld dieser Groesse je Spur - die Begruendung steht bei
/// [`KlangParam::index`].
pub const KLANG_PARAM_ZAHL: usize = 16;

impl KlangParam {
    /// Kanonischer Wert fuer Spiegel, Muster und Audiobefehl.
    ///
    /// Der Steuerpfad muss trotzdem den tatsaechlich klingenden Wert melden und
    /// speichern.
    pub fn kanonisch(self, wert: f32) -> f32 {
        match self {
            Self::Tiefe => wert.clamp(0.05, 2.0),
            Self::Oktave => wert.clamp(0.0, 1.0),
            Self::Hoehe => wert.clamp(0.0, 8.0),
            Self::Abfall => wert.clamp(0.02, 2.0),
            Self::Guete => wert.clamp(0.7, 8.0),
            Self::Verhaeltnis => super::fm::raste_verhaeltnis(wert),
            Self::Anschlag => wert.clamp(0.0, 12.0),
            Self::Abklingen => wert.clamp(0.01, 1.0),
            Self::Stimmen => super::stapel::raste_stimmen(wert),
            Self::Spreizung => wert.clamp(0.0, 1.0),
            Self::Ausklang => wert.clamp(0.05, 3.0),
            Self::Daempfung => wert.clamp(0.1, 4.0),
            Self::Haerte => wert.clamp(0.0, 1.0),
            Self::Ton => wert.clamp(-12.0, 12.0),
            Self::Dauer => wert.clamp(0.25, 4.0),
            Self::Druck => wert.clamp(0.0, 1.0),
        }
    }
    /// Die Vorgaben aller Regler, als Feld in der Reihenfolge der Plaetze.
    ///
    /// Der Spiegel im Server baut damit auf; er kennt keine Instrumente.
    pub fn vorgaben() -> [f32; KLANG_PARAM_ZAHL] {
        let mut w = [0.0; KLANG_PARAM_ZAHL];
        let mut i = 0;
        while i < KLANG_PARAM_ZAHL {
            w[i] = Self::ALLE[i].vorgabe();
            i += 1;
        }
        w
    }

    /// Alle Regler, in der Reihenfolge der Aufzählung.
    ///
    /// Damit die Absage des Steuer-Pfads keine zweite Liste ist.
    pub const ALLE: [KlangParam; KLANG_PARAM_ZAHL] = [
        KlangParam::Tiefe,
        KlangParam::Oktave,
        KlangParam::Hoehe,
        KlangParam::Abfall,
        KlangParam::Guete,
        KlangParam::Verhaeltnis,
        KlangParam::Anschlag,
        KlangParam::Abklingen,
        KlangParam::Stimmen,
        KlangParam::Spreizung,
        KlangParam::Ausklang,
        KlangParam::Daempfung,
        KlangParam::Haerte,
        KlangParam::Ton,
        KlangParam::Dauer,
        KlangParam::Druck,
    ];

    /// Der Platz dieses Reglers in einem Feld über alle.
    ///
    /// Ein Feld über alle Regler, nicht über die des gewählten Klangs. Ein Sub, der
    /// einmal auf „Acid" und zurück gestellt wird, findet seine Tiefe sonst nicht
    /// wieder — und ein Muster, das beide Klänge benutzt, müsste sich merken, welcher
    /// Platz gerade was bedeutet.
    pub fn index(self) -> usize {
        match self {
            KlangParam::Tiefe => 0,
            KlangParam::Oktave => 1,
            KlangParam::Hoehe => 2,
            KlangParam::Abfall => 3,
            KlangParam::Guete => 4,
            KlangParam::Verhaeltnis => 5,
            KlangParam::Anschlag => 6,
            KlangParam::Abklingen => 7,
            KlangParam::Stimmen => 8,
            KlangParam::Spreizung => 9,
            KlangParam::Ausklang => 10,
            KlangParam::Daempfung => 11,
            KlangParam::Haerte => 12,
            KlangParam::Ton => 13,
            KlangParam::Dauer => 14,
            KlangParam::Druck => 15,
        }
    }

    /// Was gilt, solange niemand etwas anderes gesagt hat.
    ///
    /// Dieselben Werte, mit denen [`Sub::neu`] und [`Acid::neu`] bauen —
    /// hier stehen sie ein zweites Mal, und das ist die eine Doppelung, die
    /// sich nicht vermeiden liess: Der Spiegel im Server kennt keine
    /// Instrumente. Der Test `die_vorgaben_stimmen_mit_den_instrumenten`
    /// hält beide Seiten zusammen.
    pub fn vorgabe(self) -> f32 {
        match self {
            KlangParam::Tiefe => 0.35,
            KlangParam::Oktave => 0.0,
            KlangParam::Hoehe => 4.0,
            KlangParam::Abfall => 0.20,
            KlangParam::Guete => 4.0,
            // Die drei des E-Pianos. 1,0 ist das Verhältnis 1: 1 — dieselbe Zahl, die
            // `EPiano::neu` einsetzt.
            KlangParam::Verhaeltnis => 1.0,
            KlangParam::Anschlag => 4.0,
            KlangParam::Abklingen => 0.12,
            // Die drei von Pad und Lead. Beide Klänge teilen sie sich, und deshalb dürfen
            // es keine zwei Sätze sein: Der Spiegel führt einen Platz je Regler über alle
            // Klangarten.
            KlangParam::Stimmen => 7.0,
            KlangParam::Spreizung => 0.4,
            KlangParam::Ausklang => 0.5,
            // Pluck: dieselben Zahlen wie `Pluck::neu`.
            // `die_vorgaben_stimmen_mit_den_instrumenten` haelt sie zusammen.
            KlangParam::Daempfung => 1.5,
            KlangParam::Haerte => 0.5,
            KlangParam::Ton => 0.0,
            KlangParam::Dauer => 1.0,
            KlangParam::Druck => 0.0,
        }
    }

    /// Die erlaubten Namen, mit Komma verbunden — für Meldungen.
    pub fn erlaubte_namen() -> String {
        Self::ALLE
            .iter()
            .map(|p| p.name())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Der Name auf der Leitung.
    pub fn name(self) -> &'static str {
        match self {
            KlangParam::Tiefe => "tiefe",
            KlangParam::Oktave => "oktave",
            KlangParam::Hoehe => "hoehe",
            KlangParam::Abfall => "abfall",
            KlangParam::Guete => "guete",
            KlangParam::Verhaeltnis => "verhaeltnis",
            KlangParam::Anschlag => "anschlag",
            KlangParam::Abklingen => "abklingen",
            KlangParam::Stimmen => "stimmen",
            KlangParam::Spreizung => "spreizung",
            KlangParam::Ausklang => "ausklang",
            KlangParam::Daempfung => "daempfung",
            KlangParam::Haerte => "haerte",
            KlangParam::Ton => "ton",
            KlangParam::Dauer => "dauer",
            KlangParam::Druck => "druck",
        }
    }

    /// Der Parameter zu einem Namen — `None`, wenn er unbekannt ist.
    pub fn von_name(s: &str) -> Option<KlangParam> {
        match s {
            "tiefe" => Some(KlangParam::Tiefe),
            "oktave" => Some(KlangParam::Oktave),
            "hoehe" => Some(KlangParam::Hoehe),
            "abfall" => Some(KlangParam::Abfall),
            "guete" => Some(KlangParam::Guete),
            "verhaeltnis" => Some(KlangParam::Verhaeltnis),
            "anschlag" => Some(KlangParam::Anschlag),
            "abklingen" => Some(KlangParam::Abklingen),
            "stimmen" => Some(KlangParam::Stimmen),
            "spreizung" => Some(KlangParam::Spreizung),
            "ausklang" => Some(KlangParam::Ausklang),
            "daempfung" => Some(KlangParam::Daempfung),
            "haerte" => Some(KlangParam::Haerte),
            "ton" => Some(KlangParam::Ton),
            "dauer" => Some(KlangParam::Dauer),
            "druck" => Some(KlangParam::Druck),
            _ => None,
        }
    }
}

/// Der laufende Zustand eines Klangs.
///
/// `Copy`, damit ein festes Feld davon ohne `from_fn` auskommt und beim
/// Umschalten nichts alloziert wird.
#[allow(
    clippy::large_enum_variant,
    reason = "liegt vorab angelegt in der Stimme; eingepackt müsste der Callback beim Umschalten allozieren"
)]
#[derive(Debug, Clone, Copy)]
pub enum Klangzustand {
    Kick(Kick),
    Snare(Snare),
    HiHat(HiHat),
    Bass(Bass),
    Sub(Sub),
    Acid(Acid),
    EPiano(EPiano),
    /// Pad und Lead sind derselbe Typ mit verschiedenem Anstieg — die Variante
    /// sagt, welcher es ist, und kein zweites Feld daneben (dieselbe Regel wie bei
    /// [`Klangzustand::art`]).
    Pad(Stapel),
    Lead(Stapel),
    /// Die gezupfte Saite. Klein und `Copy` — ihre 64 KiB Leitung liegen im Sequenzer,
    /// nicht hier.
    Pluck(Pluck),
    Clap(Percussion),
    Tom(Percussion),
    Rim(Percussion),
    Cowbell(Percussion),
    MetalHat(Percussion),
    Noise(Percussion),
    Stumm,
    /// Eine Gerätestimme.
    Geraet(GeraeteZustand),
}

impl Klangzustand {
    /// Baut den Zustand zu einer Klangart. Reine Mathematik, callback-fest.
    pub fn neu(art: Klangart, abtastrate: f32) -> Self {
        match art {
            Klangart::Kick => Klangzustand::Kick(Kick::neu(abtastrate)),
            Klangart::Snare => Klangzustand::Snare(Snare::neu(abtastrate)),
            // `false` ist die geschlossene HiHat.
            Klangart::HiHat => Klangzustand::HiHat(HiHat::neu(abtastrate, false)),
            Klangart::Bass => Klangzustand::Bass(Bass::neu(abtastrate)),
            Klangart::Sub => Klangzustand::Sub(Sub::neu(abtastrate)),
            Klangart::Acid => Klangzustand::Acid(Acid::neu(abtastrate)),
            Klangart::EPiano => Klangzustand::EPiano(EPiano::neu(abtastrate)),
            Klangart::Pad => Klangzustand::Pad(Stapel::pad(abtastrate)),
            Klangart::Lead => Klangzustand::Lead(Stapel::lead(abtastrate)),
            Klangart::Pluck => Klangzustand::Pluck(Pluck::neu(abtastrate)),
            Klangart::Clap => Klangzustand::Clap(Percussion::neu(Percussionart::Clap, abtastrate)),
            Klangart::Tom => Klangzustand::Tom(Percussion::neu(Percussionart::Tom, abtastrate)),
            Klangart::Rim => Klangzustand::Rim(Percussion::neu(Percussionart::Rim, abtastrate)),
            Klangart::Cowbell => {
                Klangzustand::Cowbell(Percussion::neu(Percussionart::Cowbell, abtastrate))
            }
            Klangart::MetalHat => {
                Klangzustand::MetalHat(Percussion::neu(Percussionart::MetalHat, abtastrate))
            }
            Klangart::Noise => {
                Klangzustand::Noise(Percussion::neu(Percussionart::Noise, abtastrate))
            }
            Klangart::Stumm => Klangzustand::Stumm,
            Klangart::Geraet(g) => Klangzustand::Geraet(GeraeteZustand::neu(g, abtastrate)),
        }
    }

    /// Welche Klangart hier liegt.
    pub fn art(&self) -> Klangart {
        match self {
            Klangzustand::Kick(_) => Klangart::Kick,
            Klangzustand::Snare(_) => Klangart::Snare,
            Klangzustand::HiHat(_) => Klangart::HiHat,
            Klangzustand::Bass(_) => Klangart::Bass,
            Klangzustand::Sub(_) => Klangart::Sub,
            Klangzustand::Acid(_) => Klangart::Acid,
            Klangzustand::EPiano(_) => Klangart::EPiano,
            Klangzustand::Pad(_) => Klangart::Pad,
            Klangzustand::Lead(_) => Klangart::Lead,
            Klangzustand::Pluck(_) => Klangart::Pluck,
            Klangzustand::Clap(_) => Klangart::Clap,
            Klangzustand::Tom(_) => Klangart::Tom,
            Klangzustand::Rim(_) => Klangart::Rim,
            Klangzustand::Cowbell(_) => Klangart::Cowbell,
            Klangzustand::MetalHat(_) => Klangart::MetalHat,
            Klangzustand::Noise(_) => Klangart::Noise,
            Klangzustand::Stumm => Klangart::Stumm,
            Klangzustand::Geraet(g) => Klangart::Geraet(g.stimme()),
        }
    }

    /// Ob dieser Klang eine Tonhöhe hat.
    ///
    /// Am Zustand und nicht an der Art, weil der Auslöser ihn ohnehin in der Hand
    /// hat: ein Variantenvergleich statt eines Umwegs über [`Klangzustand::art`]. Kick,
    /// Snare und HiHat sind Geräusche — ihre Note liest der Clip, nicht der gebaute
    /// Klang.
    #[inline]
    pub fn hat_tonhoehe(&self) -> bool {
        match self {
            Klangzustand::Geraet(g) => g.stimme().hat_tonhoehe(),
            _ => matches!(
                self,
                Klangzustand::Bass(_)
                    | Klangzustand::Sub(_)
                    | Klangzustand::Acid(_)
                    | Klangzustand::EPiano(_)
                    | Klangzustand::Pad(_)
                    | Klangzustand::Lead(_)
                    | Klangzustand::Pluck(_)
            ),
        }
    }

    /// Ob dieser Klang einen Ton hält, bis die Note endet: Tonhöhe und Gate. Bei den Geräten sagt es ihr Katalog
    /// ([`GeraeteStimme::haelt_ton`]): Styx hat auch eine Tonhöhe, hält aber keinen Ton.
    #[inline]
    pub(super) fn haelt_ton(&self) -> bool {
        match self {
            Klangzustand::Geraet(g) => g.stimme().haelt_ton(),
            _ => self.hat_tonhoehe(),
        }
    }

    /// Schlägt an.
    ///
    /// `note` und `laenge` gelten nur für Klänge mit Tonhöhe; die Geräusche sehen sie
    /// nicht an. `laenge == 0` heisst „die Vorgabe des Instruments" — genau wie bei
    /// [`Bass::anschlag_mit_staerke`].
    #[inline]
    pub fn anschlag(&mut self, note: u8, laenge: u32, staerke: f32, leitung: &mut Leitung) {
        match self {
            Klangzustand::Kick(k) => k.anschlag(staerke),
            Klangzustand::Snare(s) => s.anschlag(staerke),
            Klangzustand::HiHat(h) => h.anschlag(staerke),
            Klangzustand::Clap(p)
            | Klangzustand::Tom(p)
            | Klangzustand::Rim(p)
            | Klangzustand::Cowbell(p)
            | Klangzustand::MetalHat(p)
            | Klangzustand::Noise(p) => p.anschlag(staerke),
            Klangzustand::Bass(b) => {
                // Der Notenwechsel rechnet die Filterkoeffizienten neu — ein
                // paar Dutzend Flops, einmal je Sechzehntel. Nur wenn sich
                // die Note wirklich ändert; `tan()` ist die teuerste Zeile
                // im Callback.
                if note != b.note() {
                    b.setze_note(note);
                }
                b.anschlag_mit_staerke(laenge, staerke);
            }
            Klangzustand::Sub(s) => {
                if note != s.note() {
                    s.setze_note(note);
                }
                // Ohne `laenge`.
                s.anschlag_mit_staerke(staerke);
            }
            Klangzustand::Acid(a) => {
                if note != a.note() {
                    a.setze_note(note);
                }
                a.anschlag_mit_staerke(laenge, staerke);
            }
            Klangzustand::EPiano(e) => {
                if note != e.note() {
                    e.setze_note(note);
                }
                // Ohne `laenge`: Seine Laenge steht in seinem Ausklang.
                e.anschlag_mit_staerke(staerke);
            }
            Klangzustand::Pad(p) | Klangzustand::Lead(p) => {
                if note != p.note() {
                    p.setze_note(note);
                }
                // Mit `laenge`, wie Bass und Acid: Der Stapel haelt,
                // bis die Laenge abgelaufen ist oder losgelassen wird.
                p.anschlag_mit_staerke(laenge, staerke);
            }
            Klangzustand::Pluck(p) => {
                if note != p.note() {
                    p.setze_note(note);
                }
                // Ohne `laenge`, wie Sub und E-Piano: Eine gezupfte
                // Saite hat keinen Daempfer im Schritt — wie lange sie
                // steht, sagt ihr Regler.
                //
                // Und hier ist die Leitung noetig, nur hier und in
                // `naechstes`: Der Anschlag fuellt sie mit Rauschen.
                p.anschlag_mit_staerke(staerke, leitung);
            }
            // Der allgemeine Weg (altes Raster ohne Spurblock, Tests): die
            // Vorgaben der Tafel, der Anschlag zurück auf 1 bis 127. Der
            // Sequenzer reicht Werte und Saat seiner Spur selbst hinein.
            Klangzustand::Geraet(g) => {
                let velocity = (staerke.clamp(0.0, 1.0) * 127.0).round() as u8;
                let werte = super::geraete::vorgaben(g.stimme());
                let _ = laenge;
                g.anschlag(
                    note,
                    velocity,
                    &werte,
                    1,
                    super::geraete::Metallquelle::OHNE,
                );
            }
            Klangzustand::Stumm => {}
        }
    }

    /// Multipliziert die laufende Tonhoehe ohne transzendente Rechnung.
    ///
    /// Je Sample werden danach nur vorbereitete Phasen- oder Verzoegerungsschritte
    /// skaliert. Geraeuschklangarten ignorieren den Aufruf, weil sie keine gespielte
    /// MIDI-Tonhoehe besitzen.
    #[inline]
    pub fn skaliere_tonhoehe(&mut self, faktor: f32) {
        match self {
            Klangzustand::Bass(b) => b.skaliere_tonhoehe(faktor),
            Klangzustand::Sub(s) => s.skaliere_tonhoehe(faktor),
            Klangzustand::Acid(a) => a.skaliere_tonhoehe(faktor),
            Klangzustand::EPiano(e) => e.skaliere_tonhoehe(faktor),
            Klangzustand::Pad(s) | Klangzustand::Lead(s) => s.skaliere_tonhoehe(faktor),
            Klangzustand::Pluck(p) => p.skaliere_tonhoehe(faktor),
            Klangzustand::Kick(_)
            | Klangzustand::Snare(_)
            | Klangzustand::HiHat(_)
            | Klangzustand::Clap(_)
            | Klangzustand::Tom(_)
            | Klangzustand::Rim(_)
            | Klangzustand::Cowbell(_)
            | Klangzustand::MetalHat(_)
            | Klangzustand::Noise(_)
            | Klangzustand::Geraet(_)
            | Klangzustand::Stumm => {}
        }
    }

    /// Rastet den Glidezielton auf den exakt vorbereiteten Instrumentwert.
    #[inline]
    pub fn setze_note_exakt(&mut self, note: u8) {
        match self {
            Klangzustand::Bass(b) => b.setze_note(note),
            Klangzustand::Sub(s) => s.setze_note(note),
            Klangzustand::Acid(a) => a.setze_note(note),
            Klangzustand::EPiano(e) => e.setze_note(note),
            Klangzustand::Pad(s) | Klangzustand::Lead(s) => s.setze_note(note),
            Klangzustand::Pluck(p) => p.setze_note(note),
            Klangzustand::Kick(_)
            | Klangzustand::Snare(_)
            | Klangzustand::HiHat(_)
            | Klangzustand::Clap(_)
            | Klangzustand::Tom(_)
            | Klangzustand::Rim(_)
            | Klangzustand::Cowbell(_)
            | Klangzustand::MetalHat(_)
            | Klangzustand::Noise(_)
            | Klangzustand::Geraet(_)
            | Klangzustand::Stumm => {}
        }
    }

    /// Lässt eine gehaltene Note los.
    ///
    /// Nur Klänge mit einer ADSR.
    ///
    /// Ein Klang, der gar nicht klingt, bleibt unberührt: `Adsr::loslassen`
    /// steigt in der Ruhephase selbst aus.
    #[inline]
    pub fn loslassen(&mut self) {
        match self {
            Klangzustand::Bass(b) => b.loslassen(),
            Klangzustand::Acid(a) => a.loslassen(),
            // Pad und Lead tragen eine ADSR und halten wirklich - bei ihnen
            // ist Loslassen ein Loslassen und kein Abschneiden.
            Klangzustand::Pad(p) | Klangzustand::Lead(p) => p.loslassen(),
            Klangzustand::Kick(_)
            | Klangzustand::Snare(_)
            | Klangzustand::HiHat(_)
            | Klangzustand::Clap(_) | Klangzustand::Tom(_) | Klangzustand::Rim(_)
            | Klangzustand::Cowbell(_) | Klangzustand::MetalHat(_) | Klangzustand::Noise(_)
            | Klangzustand::Sub(_)
            // Das E-Piano hat keinen Daempfer: Es klingt nach seiner eigenen Zeit aus wie der
            // Sub, und ein Loslassen waere hier ein Abschneiden.
            | Klangzustand::EPiano(_)
            // Und der Pluck ebenso wenig: Eine Saite abzudaempfen waere ein dritter Regler und
            // eine dritte Bedeutung fuer die Notenlaenge.
            | Klangzustand::Pluck(_)
            | Klangzustand::Stumm => {}
            // Nur Geräte mit Gate lassen los; die Trommeln klingen nach ihrer Zeit aus.
            Klangzustand::Geraet(g) => g.loslassen(),
        }
    }

    /// Das nächste Sample dieses Klangs.
    #[inline]
    pub fn naechstes(&mut self, leitung: &mut Leitung) -> f32 {
        match self {
            Klangzustand::Kick(k) => k.naechstes(),
            Klangzustand::Snare(s) => s.naechstes(),
            Klangzustand::HiHat(h) => h.naechstes(),
            Klangzustand::Clap(p)
            | Klangzustand::Tom(p)
            | Klangzustand::Rim(p)
            | Klangzustand::Cowbell(p)
            | Klangzustand::MetalHat(p)
            | Klangzustand::Noise(p) => p.naechstes(),
            Klangzustand::Bass(b) => b.naechstes(),
            Klangzustand::Sub(s) => s.naechstes(),
            Klangzustand::Acid(a) => a.naechstes(),
            Klangzustand::EPiano(e) => e.naechstes(),
            Klangzustand::Pad(p) | Klangzustand::Lead(p) => p.naechstes(),
            Klangzustand::Pluck(p) => p.naechstes(leitung),
            // Charons Drive legt seine Verläufe in die Leitung des Platzes.
            Klangzustand::Geraet(g) => g.naechstes_mit(leitung),
            // Eine stumme Spur ist nur ihr Clip.
            Klangzustand::Stumm => 0.0,
        }
    }

    /// Ob dieser Klang zwei verschiedene Seiten liefert.
    ///
    /// Die einfachen Klangarten sind mono; stereo kann nur eine Gerätestimme sein
    /// ([`super::geraete::GeraeteStimme::ist_stereo`]). Ein Variantenvergleich je Frame und
    /// Spur.
    #[inline]
    pub fn ist_stereo(&self) -> bool {
        #[cfg(test)]
        if !matches!(self, Klangzustand::Stumm)
            && STEREO_TESTQUELLE.with(std::cell::Cell::get).is_some()
        {
            return true;
        }
        match self {
            Klangzustand::Geraet(g) => g.ist_stereo(),
            _ => false,
        }
    }

    /// Das nächste Frame als `(links, rechts)`.
    ///
    /// Echtzeit-Zone. Ein Monoklang gibt `(w, w)` aus demselben Aufruf wie
    /// [`Self::naechstes`]: dieselbe Zahl, zweimal.
    #[inline]
    pub fn naechstes_stereo(&mut self, leitung: &mut Leitung) -> (f32, f32) {
        #[cfg(test)]
        if let Some((gl, gr)) = STEREO_TESTQUELLE.with(std::cell::Cell::get) {
            let w = self.naechstes(leitung);
            return (w * gl, w * gr);
        }
        if let Klangzustand::Geraet(g) = self
            && g.ist_stereo()
        {
            return g.naechstes_stereo_mit(leitung);
        }
        let w = self.naechstes(leitung);
        (w, w)
    }

    /// Ob dieser Klang die Aufnahme der Spur als Material liest.
    #[inline]
    pub fn liest_material(&self) -> bool {
        matches!(self, Klangzustand::Geraet(g) if g.stimme().liest_material())
    }

    /// Wie [`Self::naechstes_stereo`], dazu der Clip der Spur: Nur Kokytos liest ihn; für jeden anderen Klang ist
    /// es ein Vergleich mehr und derselbe Aufruf.
    #[inline]
    pub(super) fn naechstes_stereo_aus(
        &mut self,
        leitung: &mut Leitung,
        clip: &super::clip::Clip,
    ) -> (f32, f32) {
        if let Klangzustand::Geraet(g) = self
            && g.stimme().liest_material()
        {
            return g.naechstes_stereo_aus(leitung, clip.gut());
        }
        self.naechstes_stereo(leitung)
    }

    /// Die Innenwerte des Geräts mit der Leitung seiner Stimme und dem Clip seiner Spur. Die einfachen Klänge nennen
    /// keine.
    pub(super) fn innen(&self, leitung: &[f32], clip: &super::clip::Clip) -> Innen {
        match self {
            Klangzustand::Geraet(g) => g.innen_aus(leitung, clip.gut()),
            _ => Innen::NICHTS,
        }
    }

    /// Ob nichts mehr klingt.
    #[inline]
    pub fn ruht(&self) -> bool {
        match self {
            Klangzustand::Kick(k) => k.ruht(),
            Klangzustand::Snare(s) => s.ruht(),
            Klangzustand::HiHat(h) => h.ruht(),
            Klangzustand::Clap(p)
            | Klangzustand::Tom(p)
            | Klangzustand::Rim(p)
            | Klangzustand::Cowbell(p)
            | Klangzustand::MetalHat(p)
            | Klangzustand::Noise(p) => p.ruht(),
            Klangzustand::Bass(b) => b.ruht(),
            Klangzustand::Sub(s) => s.ruht(),
            Klangzustand::Acid(a) => a.ruht(),
            Klangzustand::EPiano(e) => e.ruht(),
            Klangzustand::Pad(p) | Klangzustand::Lead(p) => p.ruht(),
            Klangzustand::Pluck(p) => p.ruht(),
            Klangzustand::Geraet(g) => g.ruht(),
            Klangzustand::Stumm => true,
        }
    }

    /// Einmal je Block gegen Denormals. Kick und Stumm haben keine Filter.
    pub fn saeubere(&mut self) {
        match self {
            Klangzustand::Snare(s) => s.saeubere(),
            Klangzustand::HiHat(h) => h.saeubere(),
            Klangzustand::Clap(p) | Klangzustand::Tom(p) | Klangzustand::Rim(p)
            | Klangzustand::Cowbell(p) | Klangzustand::MetalHat(p) | Klangzustand::Noise(p) => p.saeubere(),
            Klangzustand::Bass(b) => b.saeubere(),
            Klangzustand::Acid(a) => a.saeubere(),
            Klangzustand::Geraet(g) => g.saeubere(),
            // Der Sub hat keinen Filter — ein Sinus mal eine Huellkurve setzt keine subnormale
            // Zahl fest. Fuer das E-Piano gilt dasselbe: zwei Sinus und zwei Huellkurven, kein
            // Filter.
            Klangzustand::Kick(_)
            | Klangzustand::Sub(_)
            | Klangzustand::EPiano(_)
            | Klangzustand::Pad(_)
            | Klangzustand::Lead(_)
            // Der Pluck raeumt in seiner eigenen Schleife auf: Sein
            // Ruhepunkt liegt bei 1e-5, und was er in die Leitung
            // schreibt, prueft er selbst auf subnormale Zahlen.
            | Klangzustand::Pluck(_)
            | Klangzustand::Stumm => {}
        }
    }

    /// Stellt einen Regler dieses Klangs.
    ///
    /// Was der Klang nicht kennt, lässt er liegen. Ein `Sub` mit einer `Guete` ist
    /// keine Falschmeldung, sondern eine Frage, die für ihn keinen Sinn hat — und die
    /// Oberfläche stellt sie gar nicht erst.
    #[inline]
    pub fn setze_param(&mut self, param: KlangParam, wert: f32) {
        if !wert.is_finite() {
            return;
        }
        match (self, param) {
            (Klangzustand::Kick(k), KlangParam::Ton) => k.setze_ton(wert),
            (Klangzustand::Kick(k), KlangParam::Dauer) => k.setze_dauer(wert),
            (Klangzustand::Kick(k), KlangParam::Druck) => k.setze_druck(wert),
            (Klangzustand::Snare(s), KlangParam::Ton) => s.setze_ton(wert),
            (Klangzustand::Snare(s), KlangParam::Dauer) => s.setze_dauer(wert),
            (Klangzustand::Snare(s), KlangParam::Druck) => s.setze_druck(wert),
            (Klangzustand::HiHat(h), KlangParam::Ton) => h.setze_ton(wert),
            (Klangzustand::HiHat(h), KlangParam::Dauer) => h.setze_dauer(wert),
            (Klangzustand::HiHat(h), KlangParam::Druck) => h.setze_druck(wert),
            (Klangzustand::Bass(b), KlangParam::Dauer) => b.setze_dauer(wert),
            (Klangzustand::Bass(b), KlangParam::Druck) => b.setze_druck(wert),
            (
                Klangzustand::Clap(p)
                | Klangzustand::Tom(p)
                | Klangzustand::Rim(p)
                | Klangzustand::Cowbell(p)
                | Klangzustand::MetalHat(p)
                | Klangzustand::Noise(p),
                param,
            ) => match param {
                KlangParam::Ton => p.setze_ton(wert),
                KlangParam::Dauer => p.setze_dauer(wert),
                KlangParam::Druck => p.setze_druck(wert),
                _ => {}
            },
            (Klangzustand::Sub(s), KlangParam::Tiefe) => s.setze_tiefe(wert),
            (Klangzustand::Sub(s), KlangParam::Oktave) => s.setze_oktave(wert),
            (Klangzustand::Acid(a), KlangParam::Hoehe) => a.setze_hoehe(wert),
            (Klangzustand::Acid(a), KlangParam::Abfall) => a.setze_abfall(wert),
            (Klangzustand::Acid(a), KlangParam::Guete) => a.setze_guete(wert),
            (Klangzustand::EPiano(e), KlangParam::Verhaeltnis) => e.setze_verhaeltnis(wert),
            (Klangzustand::EPiano(e), KlangParam::Anschlag) => e.setze_anschlag(wert),
            (Klangzustand::EPiano(e), KlangParam::Abklingen) => e.setze_abklingen(wert),
            (Klangzustand::Pad(p) | Klangzustand::Lead(p), KlangParam::Stimmen) => {
                p.setze_stimmen(wert)
            }
            (Klangzustand::Pad(p) | Klangzustand::Lead(p), KlangParam::Spreizung) => {
                p.setze_spreizung(wert)
            }
            (Klangzustand::Pad(p) | Klangzustand::Lead(p), KlangParam::Ausklang) => {
                p.setze_ausklang(wert)
            }
            (Klangzustand::Pluck(p), KlangParam::Daempfung) => p.setze_daempfung(wert),
            (Klangzustand::Pluck(p), KlangParam::Haerte) => p.setze_haerte(wert),
            _ => {}
        }
    }

    /// Verschiebt die Filterlage — wirkt nur auf Klänge, die einen Filter am Griff
    /// haben.
    #[inline]
    pub fn setze_filter_faktor(&mut self, faktor: f32) {
        match self {
            Klangzustand::Bass(b) => b.setze_filter_faktor(faktor),
            // Beim Acid zieht die Rampe am RUHEwert, nicht am laufenden:
            // Sonst kaempften zwei Huellkurven um dieselbe Zahl. Die
            // Begruendung steht in `instrumente.rs`.
            Klangzustand::Acid(a) => a.setze_filter_faktor(faktor),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    /// Eine leere Verzoegerungsleitung.
    ///
    /// Jede Klangart nimmt sie entgegen; von den einfachen liest und schreibt nur der
    /// Pluck darin. Im Test bekommt jeder seine eigene, damit kein Ergebnis von der
    /// Nachbarschaft abhaengt.
    fn leitung() -> Box<Leitung> {
        match vec![0.0f32; super::super::pluck::PLUCK_LEITUNG]
            .into_boxed_slice()
            .try_into()
        {
            Ok(k) => k,
            Err(_) => unreachable!(),
        }
    }

    /// Die Vorgaben des Reglers und die des Instruments sind dieselben.
    ///
    /// `KlangParam::vorgabe` steht im Spiegel des Servers, der keine Instrumente kennt;
    /// `Sub::neu` und `Acid::neu` bauen mit ihren eigenen Konstanten.
    #[test]
    fn die_vorgaben_stimmen_mit_den_instrumenten() {
        const FS: f32 = 48_000.0;
        for (art, params) in [
            (Klangart::Sub, &[KlangParam::Tiefe, KlangParam::Oktave][..]),
            (
                Klangart::Acid,
                &[KlangParam::Hoehe, KlangParam::Abfall, KlangParam::Guete][..],
            ),
            (
                Klangart::EPiano,
                &[
                    KlangParam::Verhaeltnis,
                    KlangParam::Anschlag,
                    KlangParam::Abklingen,
                ][..],
            ),
            (
                Klangart::Pad,
                &[
                    KlangParam::Stimmen,
                    KlangParam::Spreizung,
                    KlangParam::Ausklang,
                ][..],
            ),
            (
                Klangart::Lead,
                &[
                    KlangParam::Stimmen,
                    KlangParam::Spreizung,
                    KlangParam::Ausklang,
                ][..],
            ),
            (
                Klangart::Pluck,
                &[KlangParam::Daempfung, KlangParam::Haerte][..],
            ),
        ] {
            let (mut la, mut lb) = (leitung(), leitung());
            let mut frisch = Klangzustand::neu(art, FS);
            let mut gesetzt = Klangzustand::neu(art, FS);
            for p in params {
                gesetzt.setze_param(*p, p.vorgabe());
            }
            frisch.anschlag(36, 4_800, 1.0, &mut la);
            gesetzt.anschlag(36, 4_800, 1.0, &mut lb);
            for i in 0..4_800 {
                assert_eq!(
                    frisch.naechstes(&mut la).to_bits(),
                    gesetzt.naechstes(&mut lb).to_bits(),
                    "{art:?}, Frame {i}: die Vorgabe des Reglers ist nicht die des Instruments"
                );
            }
        }
    }

    /// Welche Variante die groesste ist - gemessen, nicht geschaetzt.
    ///
    /// `Klangzustand` liegt als festes Feld `[Klangzustand; MAX_STIMMEN]` im Sequenzer,
    /// zweimal sogar (`klaenge` und `verklingend`).
    #[test]
    fn klangvarianten_bleiben_in_einem_festen_kleinen_feld() {
        use std::mem::size_of;
        let stapel = size_of::<Stapel>();
        let bass = size_of::<Bass>();
        let acid = size_of::<Acid>();
        let pluck = size_of::<Pluck>();
        let percussion = size_of::<Percussion>();
        let ganz = size_of::<Klangzustand>();
        assert!(
            stapel > bass,
            "der Bass ({bass} B) ist nicht mehr die groesste Variante,              der Stapel hat {stapel} B"
        );
        assert!(stapel >= acid, "Acid {acid} B, Stapel {stapel} B");
        assert!(stapel >= pluck, "Pluck {pluck} B, Stapel {stapel} B");
        assert!(
            ganz >= percussion,
            "Percussion {percussion} B, enum {ganz} B"
        );
        assert!(
            ganz >= stapel,
            "das enum ({ganz} B) ist kleiner als seine groesste Variante ({stapel} B)"
        );
        // Je Spur eine feste Schranke. Höchstens 384 B.
        let feld = ganz * crate::audio::MAX_STIMMEN;
        assert!(
            ganz <= 384,
            "ein Klangzustand kostet {ganz} B je Spur - das ist zu viel (Feld bei voller Decke {feld} B)"
        );
        println!(
            "Klangzustand {ganz} B; Percussion {percussion} B; Stapel {stapel} B; Feld {feld} B"
        );
    }

    /// Jeder Regler hat genau einen Platz, und alle sind verschieden.
    #[test]
    fn jeder_regler_hat_seinen_platz() {
        let mut gesehen = [false; KLANG_PARAM_ZAHL];
        for p in KlangParam::ALLE {
            let i = p.index();
            assert!(i < KLANG_PARAM_ZAHL, "{p:?} liegt ausserhalb");
            assert!(!gesehen[i], "{p:?} teilt sich Platz {i} mit einem anderen");
            gesehen[i] = true;
        }
        assert!(gesehen.iter().all(|g| *g), "ein Platz bleibt leer");
    }

    #[test]
    fn jeder_reglername_findet_zurueck() {
        for p in KlangParam::ALLE {
            assert_eq!(KlangParam::von_name(p.name()), Some(p), "{p:?}");
        }
        // Und die Liste ist vollstaendig: Was `von_name` kennt, steht drin.
        for s in [
            "tiefe",
            "oktave",
            "hoehe",
            "abfall",
            "guete",
            "verhaeltnis",
            "anschlag",
            "abklingen",
            "stimmen",
            "spreizung",
            "ausklang",
            "daempfung",
            "haerte",
            "ton",
            "dauer",
            "druck",
        ] {
            let p = KlangParam::von_name(s).expect(s);
            assert!(KlangParam::ALLE.contains(&p), "{s} fehlt in ALLE");
        }
        assert_eq!(
            KlangParam::erlaubte_namen(),
            "tiefe, oktave, hoehe, abfall, guete, verhaeltnis, anschlag, abklingen, \
             stimmen, spreizung, ausklang, daempfung, haerte, ton, dauer, druck"
        );
    }

    #[test]
    fn ein_unbekannter_reglername_wird_abgewiesen() {
        for s in ["Tiefe", "tiefe ", "", "resonanz"] {
            assert_eq!(KlangParam::von_name(s), None, "{s:?}");
        }
    }

    /// Was ein Klang nicht kennt, laesst er liegen — ohne Schaden.
    #[test]
    fn ein_fremder_regler_aendert_nichts() {
        const FS: f32 = 48_000.0;
        let mut z = Klangzustand::neu(Klangart::Sub, FS);
        let vorher = z;
        // Der Sub kennt weder Guete noch Hoehe.
        z.setze_param(KlangParam::Guete, 8.0);
        z.setze_param(KlangParam::Hoehe, 4.0);
        let (mut lz, mut lb) = (leitung(), leitung());
        z.anschlag(36, 0, 1.0, &mut lz);
        let mut b = vorher;
        b.anschlag(36, 0, 1.0, &mut lb);
        for i in 0..2_400 {
            assert_eq!(
                z.naechstes(&mut lz).to_bits(),
                b.naechstes(&mut lb).to_bits(),
                "Frame {i}: ein fremder Regler hat den Klang veraendert"
            );
        }
        // Die Kontrolle: Sein eigener Regler aendert sehr wohl etwas.
        let (mut lc, mut ld) = (leitung(), leitung());
        let mut c = Klangzustand::neu(Klangart::Sub, FS);
        c.setze_param(KlangParam::Oktave, 1.0);
        c.anschlag(36, 0, 1.0, &mut lc);
        let mut d = Klangzustand::neu(Klangart::Sub, FS);
        d.anschlag(36, 0, 1.0, &mut ld);
        let anders = (0..2_400).any(|_| c.naechstes(&mut lc) != d.naechstes(&mut ld));
        assert!(anders, "der eigene Regler wirkt nicht");
    }

    #[test]
    fn jeder_name_findet_zurueck() {
        for art in [
            Klangart::Kick,
            Klangart::Snare,
            Klangart::HiHat,
            Klangart::Bass,
            Klangart::Sub,
            Klangart::Acid,
            Klangart::EPiano,
            Klangart::Pad,
            Klangart::Lead,
            Klangart::Pluck,
            Klangart::Clap,
            Klangart::Tom,
            Klangart::Rim,
            Klangart::Cowbell,
            Klangart::MetalHat,
            Klangart::Noise,
            Klangart::Stumm,
        ] {
            assert_eq!(Klangart::von_name(art.name()), Some(art), "{art:?}");
            assert!(Klangart::ALLE.contains(&art));
        }
        assert_eq!(
            Klangart::erlaubte_namen(),
            "kick, snare, hihat, bass, sub, acid, epiano, pad, lead, pluck, clap, tom, rim, cowbell, metalhat, noise, stumm"
        );
    }

    #[test]
    fn ein_unbekannter_name_wird_abgewiesen() {
        // Und nicht still zu `Stumm`: Ein Tippfehler soll eine Absage
        // bekommen, keine verstummte Spur.
        for s in [
            "Kick",
            "kick ",
            "",
            "unbekannt!",
            "stumm2",
            "epiano2",
            "e-piano",
            "PAD",
            "leads",
            "Pluck",
            "plucks",
            "zupf",
        ] {
            assert_eq!(
                Klangart::von_name(s),
                None,
                "{s:?} haette nichts treffen duerfen"
            );
        }
    }

    #[test]
    fn die_vorgabe_ist_die_belegung_von_vorher() {
        assert_eq!(Klangart::vorgabe(0), Klangart::Kick);
        assert_eq!(Klangart::vorgabe(1), Klangart::Snare);
        assert_eq!(Klangart::vorgabe(2), Klangart::HiHat);
        assert_eq!(Klangart::vorgabe(3), Klangart::Bass);
        for i in 4..64 {
            assert_eq!(Klangart::vorgabe(i), Klangart::Stumm, "Spur {i}");
        }
    }

    #[test]
    fn stumm_gibt_exakt_null() {
        // Die Kontrolle zu allem anderen: Eine stumme Spur ist nicht leise,
        // sie ist still.
        let mut l = leitung();
        let mut z = Klangzustand::neu(Klangart::Stumm, FS);
        z.anschlag(36, 0, 1.0, &mut l);
        assert!(z.ruht());
        for _ in 0..1000 {
            assert_eq!(z.naechstes(&mut l), 0.0);
        }
    }

    #[test]
    fn jeder_gebaute_klang_klingt_nach_dem_anschlag() {
        // Und die Kontrolle steht daneben: Ohne Anschlag ist jeder still.
        for art in [
            Klangart::Kick,
            Klangart::Snare,
            Klangart::HiHat,
            Klangart::Bass,
            Klangart::Sub,
            Klangart::Acid,
            Klangart::EPiano,
            Klangart::Pad,
            Klangart::Lead,
            Klangart::Pluck,
            Klangart::Clap,
            Klangart::Tom,
            Klangart::Rim,
            Klangart::Cowbell,
            Klangart::MetalHat,
            Klangart::Noise,
        ] {
            let (mut ls, mut lz) = (leitung(), leitung());
            let mut still = Klangzustand::neu(art, FS);
            let ohne = (0..4_800).fold(0.0f32, |m, _| m.max(still.naechstes(&mut ls).abs()));
            assert_eq!(ohne, 0.0, "{art:?} klingt ohne Anschlag");

            let mut z = Klangzustand::neu(art, FS);
            z.anschlag(36, 0, 1.0, &mut lz);
            let spitze = (0..4_800).fold(0.0f32, |m, _| m.max(z.naechstes(&mut lz).abs()));
            assert!(spitze > 0.02, "{art:?} zu leise: {spitze}");
        }
    }

    #[test]
    fn die_art_ueberlebt_den_bau() {
        for art in [
            Klangart::Kick,
            Klangart::Snare,
            Klangart::HiHat,
            Klangart::Bass,
            Klangart::Sub,
            Klangart::Acid,
            Klangart::EPiano,
            Klangart::Pad,
            Klangart::Lead,
            Klangart::Pluck,
            Klangart::Clap,
            Klangart::Tom,
            Klangart::Rim,
            Klangart::Cowbell,
            Klangart::MetalHat,
            Klangart::Noise,
            Klangart::Stumm,
        ] {
            assert_eq!(Klangzustand::neu(art, FS).art(), art);
        }
    }

    #[test]
    fn nur_der_bass_hat_eine_tonhoehe() {
        for art in [
            Klangart::Bass,
            Klangart::Sub,
            Klangart::Acid,
            Klangart::EPiano,
            Klangart::Pad,
            Klangart::Lead,
            Klangart::Pluck,
        ] {
            assert!(Klangzustand::neu(art, FS).hat_tonhoehe(), "{art:?}");
        }
        for art in [
            Klangart::Kick,
            Klangart::Snare,
            Klangart::HiHat,
            Klangart::Clap,
            Klangart::Tom,
            Klangart::Rim,
            Klangart::Cowbell,
            Klangart::MetalHat,
            Klangart::Noise,
            Klangart::Stumm,
        ] {
            assert!(!Klangzustand::neu(art, FS).hat_tonhoehe(), "{art:?}");
        }
    }

    #[test]
    fn die_note_wirkt_nur_auf_den_bass() {
        // Ein Geraeusch klingt bei jeder Note gleich - sonst waere die Notenspalte eine
        // Falle.
        let hoch = |art, note| {
            let mut l = leitung();
            let mut z = Klangzustand::neu(art, FS);
            z.anschlag(note, 0, 1.0, &mut l);
            (0..4_800).map(|_| z.naechstes(&mut l)).collect::<Vec<_>>()
        };
        for art in [
            Klangart::Kick,
            Klangart::Snare,
            Klangart::HiHat,
            Klangart::Clap,
            Klangart::Tom,
            Klangart::Rim,
            Klangart::Cowbell,
            Klangart::MetalHat,
            Klangart::Noise,
        ] {
            assert_eq!(hoch(art, 36), hoch(art, 60), "{art:?} haengt an der Note");
        }
        assert_ne!(
            hoch(Klangart::Bass, 36),
            hoch(Klangart::Bass, 60),
            "der Bass haengt NICHT an der Note"
        );
    }

    const NEUE: [Klangart; 6] = [
        Klangart::Clap,
        Klangart::Tom,
        Klangart::Rim,
        Klangart::Cowbell,
        Klangart::MetalHat,
        Klangart::Noise,
    ];
    const GEFORMTE: [Klangart; 10] = [
        Klangart::Kick,
        Klangart::Snare,
        Klangart::HiHat,
        Klangart::Bass,
        Klangart::Clap,
        Klangart::Tom,
        Klangart::Rim,
        Klangart::Cowbell,
        Klangart::MetalHat,
        Klangart::Noise,
    ];

    #[test]
    fn klangpalette_namen_und_muster_roundtrip() {
        for art in NEUE {
            let text = serde_json::to_string(art.name()).expect("Klangname schreiben");
            let klang: String = serde_json::from_str(&text).expect("Klangname lesen");
            assert_eq!(Klangart::von_name(&klang), Some(art));
            let mut werte = KlangParam::vorgaben();
            for (param, wert) in [
                (KlangParam::Ton, -7.0),
                (KlangParam::Dauer, 2.5),
                (KlangParam::Druck, 0.75),
            ] {
                werte[param.index()] = wert;
                let text = serde_json::to_string(param.name()).expect("Parametername schreiben");
                let gelesen: String = serde_json::from_str(&text).expect("Parametername lesen");
                assert_eq!(KlangParam::von_name(&gelesen), Some(param));
            }
            let json = serde_json::json!({"name":"Palette", "bpm":128.0, "note":36, "muster":[[true]], "klaenge":[art.name()], "klangWerte":[werte]});
            let muster: crate::server::GespeichertesMuster =
                serde_json::from_value(json).expect("Muster");
            let text = serde_json::to_string(&muster).expect("speichern");
            let zurueck: crate::server::GespeichertesMuster =
                serde_json::from_str(&text).expect("wieder lesen");
            assert_eq!(zurueck.klaenge, [art.name()]);
            assert_eq!(zurueck.klang_werte, [werte]);
        }
    }

    #[test]
    fn klangpalette_ungueltige_reglerwerte_veraendern_keinen_laufenden_ton() {
        for art in GEFORMTE {
            let (mut la, mut lb) = (leitung(), leitung());
            let mut a = Klangzustand::neu(art, FS);
            a.anschlag(36, 0, 1.0, &mut la);
            for _ in 0..100 {
                a.naechstes(&mut la);
            }
            let mut b = a;
            for p in [KlangParam::Ton, KlangParam::Dauer, KlangParam::Druck] {
                for wert in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                    b.setze_param(p, wert);
                }
            }
            for _ in 0..4800 {
                assert_eq!(
                    a.naechstes(&mut la).to_bits(),
                    b.naechstes(&mut lb).to_bits(),
                    "{art:?}"
                );
            }
        }
    }

    #[test]
    fn klangpalette_tonwechsel_wartet_bis_zum_naechsten_anschlag() {
        for art in GEFORMTE.into_iter().filter(|art| *art != Klangart::Bass) {
            let (mut la, mut lb) = (leitung(), leitung());
            let mut a = Klangzustand::neu(art, FS);
            a.anschlag(36, 0, 1.0, &mut la);
            for _ in 0..100 {
                a.naechstes(&mut la);
            }
            let mut b = a;
            b.setze_param(KlangParam::Ton, 12.0);
            for _ in 0..1200 {
                assert_eq!(
                    a.naechstes(&mut la).to_bits(),
                    b.naechstes(&mut lb).to_bits(),
                    "{art:?}: laufender Ton geaendert"
                );
            }
            a.anschlag(36, 0, 1.0, &mut la);
            b.anschlag(36, 0, 1.0, &mut lb);
            let abweichung: f32 = (0..4800)
                .map(|_| (a.naechstes(&mut la) - b.naechstes(&mut lb)).abs())
                .sum();
            assert!(abweichung > 0.1, "{art:?}: neuer Ton nicht uebernommen");
        }
    }

    #[test]
    fn klangpalette_alte_reglerplaetze_und_vorgaben_bleiben() {
        let alt = [
            0.35, 0.0, 4.0, 0.20, 4.0, 1.0, 4.0, 0.12, 7.0, 0.4, 0.5, 1.5, 0.5,
        ];
        assert_eq!(&KlangParam::vorgaben()[..13], &alt);
        assert_eq!(KlangParam::Ton.index(), 13);
        assert_eq!(KlangParam::Dauer.index(), 14);
        assert_eq!(KlangParam::Druck.index(), 15);
        for art in GEFORMTE.into_iter().chain([Klangart::Stumm]) {
            let (mut la, mut lb) = (leitung(), leitung());
            let mut a = Klangzustand::neu(art, FS);
            let mut b = a;
            for p in KlangParam::ALLE {
                b.setze_param(p, p.vorgabe());
            }
            a.anschlag(36, 0, 1.0, &mut la);
            b.anschlag(36, 0, 1.0, &mut lb);
            for i in 0..48_000 {
                assert_eq!(
                    a.naechstes(&mut la).to_bits(),
                    b.naechstes(&mut lb).to_bits(),
                    "{art:?}/{i}"
                );
            }
        }
    }

    #[test]
    fn klangpalette_kanonische_grenzen_stimmen_mit_dem_dsp_ueberein() {
        for art in GEFORMTE {
            for (p, min, max) in [
                (KlangParam::Ton, -12.0, 12.0),
                (KlangParam::Dauer, 0.25, 4.0),
                (KlangParam::Druck, 0.0, 1.0),
            ] {
                assert_eq!(p.kanonisch(-999.0), min);
                assert_eq!(p.kanonisch(999.0), max);
                for wert in [-999.0, 999.0] {
                    assert_eq!(
                        palette_render(art, p, wert),
                        palette_render(art, p, p.kanonisch(wert)),
                        "{art:?}/{p:?}/{wert}"
                    );
                }
            }
        }
    }

    fn palette_render(art: Klangart, param: KlangParam, wert: f32) -> Vec<f32> {
        let mut l = leitung();
        let mut z = Klangzustand::neu(art, FS);
        z.setze_param(param, wert);
        z.anschlag(36, 0, 1.0, &mut l);
        (0..36_000)
            .map(|i| {
                if i % 480 == 0 {
                    z.saeubere();
                }
                z.naechstes(&mut l)
            })
            .collect()
    }

    #[test]
    fn klangpalette_jeder_angebotene_regler_aendert_das_signal() {
        for art in GEFORMTE {
            for (param, wert) in [
                (KlangParam::Ton, 7.0),
                (KlangParam::Dauer, 2.5),
                (KlangParam::Druck, 0.8),
            ] {
                if art == Klangart::Bass && param == KlangParam::Ton {
                    continue;
                }
                let normal = palette_render(art, param, param.vorgabe());
                let anders = palette_render(art, param, wert);
                let fehler: f32 = normal
                    .iter()
                    .zip(&anders)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum();
                let energie: f32 = normal.iter().map(|a| a * a).sum();
                assert!(energie > 0.01, "{art:?}: stumme Kontrolle");
                assert!(
                    fehler / energie > 0.005,
                    "{art:?}/{param:?}: kein wirksamer Regler ({fehler}/{energie})"
                );
            }
        }
    }

    #[test]
    fn klangpalette_sind_keine_umbenannten_klangkopien() {
        let signale: Vec<_> = NEUE
            .iter()
            .map(|&art| palette_render(art, KlangParam::Dauer, 1.0))
            .collect();
        for (i, a) in signale.iter().enumerate() {
            for (j, b) in signale.iter().enumerate().skip(i + 1) {
                let aa: f32 = a.iter().map(|x| x * x).sum();
                let bb: f32 = b.iter().map(|x| x * x).sum();
                let ab: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
                let korrelation = ab.abs() / (aa * bb).sqrt();
                assert!(
                    korrelation < 0.95,
                    "{:?}/{:?} unterscheiden sich nur im Pegel: {korrelation}",
                    NEUE[i],
                    NEUE[j]
                );
            }
        }
    }

    #[test]
    fn klangpalette_bleibt_endlich_und_klingt_auch_am_reglerende_aus() {
        for fs in [22_050.0, 44_100.0, 48_000.0, 96_000.0] {
            for art in GEFORMTE {
                for (ton, dauer, druck) in [(-12.0, 0.25, 0.0), (12.0, 4.0, 1.0)] {
                    let mut l = leitung();
                    let mut z = Klangzustand::neu(art, fs);
                    assert!(z.ruht());
                    z.setze_param(KlangParam::Ton, ton);
                    z.setze_param(KlangParam::Dauer, dauer);
                    z.setze_param(KlangParam::Druck, druck);
                    z.anschlag(36, 0, 1.0, &mut l);
                    let mut spitze = 0.0f32;
                    for i in 0..(fs * 6.0) as usize {
                        if i % 480 == 0 {
                            z.saeubere();
                        }
                        let x = z.naechstes(&mut l);
                        assert!(x.is_finite() && x.abs() <= 0.5, "{art:?}/{fs}/{i}: {x}");
                        spitze = spitze.max(x.abs());
                    }
                    assert!(spitze > 0.01, "{art:?}/{fs}: {spitze}");
                    assert!(z.ruht(), "{art:?}/{fs}: nach sechs Sekunden nicht still");
                    assert_eq!(z.naechstes(&mut l), 0.0);
                }
            }
        }
    }

    #[test]
    fn klangpalette_callback_benoetigt_keinen_haufen_auch_beim_umschalten() {
        let mut l = leitung();
        crate::haufenzaehler::nullen();
        let mut spitze = 0.0f32;
        for art in GEFORMTE {
            let mut z = Klangzustand::neu(art, FS);
            for (param, wert) in [
                (KlangParam::Ton, -3.0),
                (KlangParam::Dauer, 0.75),
                (KlangParam::Druck, 0.7),
            ] {
                z.setze_param(param, wert);
            }
            for i in 0..9_600 {
                if i % 120 == 0 {
                    z.anschlag(36, 0, 0.8, &mut l);
                }
                if i % 480 == 0 {
                    z.saeubere();
                }
                spitze = spitze.max(z.naechstes(&mut l).abs());
            }
            std::hint::black_box(z);
        }
        let kosten = (
            crate::haufenzaehler::gezaehlt(),
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(kosten, (0, 0, 0));
        assert!(spitze > 0.02, "es muss wirklich gerechnet worden sein");
    }

    #[test]
    fn klangpalette_blockgroesse_aendert_weder_timing_noch_signal() {
        for art in GEFORMTE {
            let referenz = palette_render(art, KlangParam::Druck, 0.7);
            for block in [128, 480, 1024] {
                let mut l = leitung();
                let mut z = Klangzustand::neu(art, FS);
                z.setze_param(KlangParam::Druck, 0.7);
                z.anschlag(36, 0, 1.0, &mut l);
                for (i, &erwartet) in referenz.iter().enumerate() {
                    if i % block == 0 {
                        z.saeubere();
                    }
                    assert_eq!(
                        z.naechstes(&mut l).to_bits(),
                        erwartet.to_bits(),
                        "{art:?}/{block}/{i}"
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "Performance: eigenes Messfenster, --ignored --nocapture --test-threads=1"]
    fn klangpalette_sechzehn_metallhats_unter_dauerlast() {
        use super::super::{MAX_STIMMEN, Sequenzer, Stimme};
        use std::time::Instant;

        let baue = |art| {
            let mut seq = Sequenzer::neu_mit_spuren(MAX_STIMMEN, FS);
            seq.setze_stimmen_zahl(MAX_STIMMEN as u8);
            for i in 0..MAX_STIMMEN {
                let s = Stimme::von_index(i);
                seq.setze_klang(s, art);
                seq.setze_klang_param(s, KlangParam::Ton, 12.0);
                seq.setze_klang_param(s, KlangParam::Dauer, 4.0);
                seq.setze_klang_param(s, KlangParam::Druck, 1.0);
            }
            seq.starte();
            seq
        };
        let rendere = |seq: &mut Sequenzer, frames: usize| {
            let mut spitze = 0.0f32;
            for frame in 0..frames {
                if frame % 1200 == 0 {
                    for i in 0..MAX_STIMMEN {
                        seq.spiele_note(Stimme::von_index(i), 36, 1.0);
                    }
                }
                if frame % 480 == 0 {
                    seq.saeubere();
                }
                spitze = spitze.max(std::hint::black_box(seq.naechstes()).abs());
            }
            spitze
        };
        let mut seq = baue(Klangart::MetalHat);
        // Ausserhalb der Zeitmessung nachweisen, dass vor dem Retrigger
        // keine Stimme in die Ruheabkuerzung gefallen ist.
        assert!(rendere(&mut seq, 1200) > 0.02);
        assert!(seq.spur.klaenge.iter().take(MAX_STIMMEN).all(|k| !k.ruht()));

        let miss = |seq: &mut Sequenzer| {
            rendere(seq, 4800);
            let mut zeiten = [0.0; 3];
            let mut spitze = 0.0f32;
            for zeit in &mut zeiten {
                let start = Instant::now();
                spitze = spitze.max(rendere(seq, 48_000));
                *zeit = start.elapsed().as_secs_f64();
            }
            (zeiten, spitze)
        };
        let (zeiten, spitze) = miss(&mut seq);
        let (leerzeiten, leer_spitze) = miss(&mut baue(Klangart::Stumm));
        let beste = zeiten.into_iter().fold(f64::INFINITY, f64::min);
        let leer = leerzeiten.into_iter().fold(f64::INFINITY, f64::min);
        println!(
            "16 MetalHat, 48000 Frames, Retrigger1200, Ton+12/Dauer4/Druck1: {zeiten:?} s; best {:.2} %, Spitze {spitze:.6}; stumm {leerzeiten:?} s, best {:.2} %, Spitze {leer_spitze}",
            beste * 100.0,
            leer * 100.0
        );
        assert!(spitze > 0.02 && leer_spitze == 0.0, "stumme Kontrolle");
        assert!(beste > leer, "der Klangweg wurde nicht gemessen");
        assert!(
            beste < 0.3,
            "16 MetalHats brauchen {beste}s fuer 1s Ton, Budget30% ueberschritten"
        );
    }
}
