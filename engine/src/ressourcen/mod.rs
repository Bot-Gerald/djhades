//! Globaler Ressourcen- und Jobdienst fuer alle rechen- und speicherintensiven
//! Steuerpfade.
//!
//! [`Haushalt`] ist der executorfreie, deterministisch pruefbare Kern. Der
//! produktive [`broker::Laufzeitbroker`] besitzt genau einen Tokio-Dispatcher: Er
//! meldet Arbeit vor `spawn_blocking` an und startet ausschliesslich einen vom
//! Haushalt ausgegebenen [`Laufschein`]. Der Audiocallback beruehrt weder diese
//! Schloesser noch grosse Freigaben.

pub mod broker;
pub mod dateifassung;
/// Die ChangeTime und der Dateisystemname einer geoeffneten Datei — das einzige
/// Modul des Kerns mit Win32-Aufrufen.
pub mod dateisystem;
/// Ein Tor vor dem Lesen einer Datei — nur im Test-Build, nur `std`: Es haelt den Worker an, der
/// gerade Quellbytes liest, damit ein Test fragen kann, wer die Datei dann haelt.
#[cfg(test)]
pub(crate) mod haltepunkt;
/// Der Hash ueber alle Bytes fuer Datentraeger ohne verlaessliche ChangeTime.
pub mod inhaltshash;
/// Die sichere Echtzeitleihe eines gepinnten Cachewerts.
mod leihe;
/// Automatische Maschinenbudgets im Steuerpfad.
pub mod performance_profile;
pub mod renderherkunft;
pub use leihe::RessourcenLeihe;
/// Die vier Lastjobs der Live-Reserve-Proben — nur im Test-Build, nur `std` und `tokio`: eine Last, die der
/// Vorhalt (`pcm_stream`) und das echte Deck (`server::ws::deck_transport_proben`) gemeinsam fahren.
#[cfg(test)]
pub(crate) mod lastjobs;
// Das Lesefenster des Decks am echten Deck: Proben, die ein `Deck` brauchen und darum nur im
// Engine-Baum laufen.
#[cfg(test)]
mod lesefenster_proben;
#[cfg(test)]
pub(crate) mod mutanten;
pub mod pcm_stream;
/// Prüfschalter der Umgebung — wirken nur im stummen Prüfbetrieb — nur `std`.
pub mod pruefschalter;
/// Die Lease einer Quelle: Wer Quellbytes liest, haelt die Datei fuer die Dauer
/// seiner Arbeit — der Griff sperrt fremdes Schreiben und haelt die Bytes einer
/// Ladegeneration zusammen; das Deck liest ueber ihn, ein Job haelt ihn nur.
pub mod quellanker;
/// Ersetzendes Schreiben ueber eine Temp-Datei und rename — fuer Dateien, die ein
/// Deck geladen halten kann.
pub mod schreibweg;
/// Spektrogrammbild und abgeleitete Quelle — dieselbe Fensterrechnung und dasselbe
/// Budget wie die Pyramide daneben.
pub mod spektrogramm;
/// Die gerenderte Tonhöhe eines Clips — dieselbe Fensterrechnung und dasselbe
/// Budget wie die Dämpfung daneben.
pub mod tonhoehe;
/// Ein Trace der Blockarbeit - nur im Test-Build, nur `std`.
#[cfg(test)]
pub(crate) mod trace;
/// Quellentrennung als Auftrag — Anbieter, Modellordner und die beiden abgeleiteten
/// Stems. Dieselbe Fensterrechnung und dasselbe Budget wie der Spektrogrammadapter
/// daneben.
pub mod trennung;
pub mod wellenfenster;

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const MIB: u64 = 1024 * 1024;

/// Zeitgetreuer, begrenzter Stereoaufbau fuer beide fensternden Decoder.
///
/// Der Puffer kennt seine absolute halboffene Zielspanne. Ein spaeter PTS fuellt
/// die davor fehlende Zeit mit Stille; ein rueckwaerts oder ueberlappend
/// geliefertes Paket darf bereits gesetzte Frames nicht verdoppeln.
pub(crate) struct ZeitgerechterStereoPuffer {
    pcm: Vec<f32>,
    von_frame: u64,
    bis_frame: u64,
    samples_max: usize,
}

impl ZeitgerechterStereoPuffer {
    pub(crate) fn neu(pcm: Vec<f32>, von_frame: u64, bis_frame: u64, samples_max: usize) -> Self {
        debug_assert_eq!(pcm.len() % 2, 0);
        debug_assert!(pcm.len() <= samples_max);
        Self {
            pcm,
            von_frame,
            bis_frame,
            samples_max,
        }
    }

    /// Haengt einen dekodierten Stereo-Frame an seiner absoluten Position an.
    /// `true` bedeutet, dass Fensterende oder Kapazitaet erreicht sind.
    pub(crate) fn frame(&mut self, frame: u64, links: f32, rechts: f32) -> bool {
        if frame < self.von_frame {
            return self.ist_voll();
        }
        let erwartet = self.naechstes_frame();
        if frame < erwartet {
            return self.ist_voll();
        }
        if self.stille_bis(frame) {
            return true;
        }
        if frame == self.naechstes_frame() {
            self.pcm.push(if links.is_finite() { links } else { 0.0 });
            self.pcm.push(if rechts.is_finite() { rechts } else { 0.0 });
        }
        self.ist_voll()
    }

    /// Vermerkt ein nicht dekodierbares Paket. `paket_bis` ist aus
    /// `packet.pts + packet.dur` berechnet; bei unbekannter Dauer darf es dem
    /// Paketanfang entsprechen. Dadurch bleibt auch die letzte bekannte
    /// Paketspanne Stille, selbst wenn kein spaeterer PTS sie mehr sichtbar
    /// machen kann.
    pub(crate) fn decoderluecke(&mut self, paket_von: u64, paket_bis: u64) -> bool {
        self.stille_bis(paket_bis.max(paket_von))
    }

    pub(crate) fn ist_voll(&self) -> bool {
        self.pcm.len() >= self.samples_max || self.naechstes_frame() >= self.bis_frame
    }

    pub(crate) fn ist_leer(&self) -> bool {
        self.pcm.is_empty()
    }

    pub(crate) fn in_pcm(self) -> Vec<f32> {
        self.pcm
    }

    fn naechstes_frame(&self) -> u64 {
        self.von_frame.saturating_add((self.pcm.len() / 2) as u64)
    }

    fn stille_bis(&mut self, absolutes_ende: u64) -> bool {
        let erwartet = self.naechstes_frame();
        let luecke_bis = absolutes_ende.min(self.bis_frame);
        let fehlende_frames = luecke_bis.saturating_sub(erwartet);
        let freie_frames = self.samples_max.saturating_sub(self.pcm.len()) / 2;
        let stille_frames = usize::try_from(fehlende_frames)
            .unwrap_or(usize::MAX)
            .min(freie_frames);
        if stille_frames > 0 {
            self.pcm.resize(self.pcm.len() + stille_frames * 2, 0.0);
        }
        self.ist_voll()
    }
}

/// Inhaltsidentitaet. Ein Pfad allein ist kein Quellschluessel.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Quellschluessel {
    pub algorithmus: String,
    pub fingerprint: String,
    pub decoder_revision: u32,
}

impl Quellschluessel {
    fn gueltig(&self) -> bool {
        !self.algorithmus.trim().is_empty()
            && self.algorithmus.len() <= 32
            && !self.fingerprint.trim().is_empty()
            && self.fingerprint.len() <= 256
            && self.decoder_revision > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ressourcenart {
    Quelleninfo,
    PcmFenster,
    SequenzerClip,
    Arrangement,
    Wellenpyramide,
    Wellensamples,
    Analyse,
    Stretch,
}

/// Zahl der Ressourcenarten; die Workerzaehler des Brokers fuehren eine Stelle mehr fuer Einmalarbeit ohne
/// Ergebnisschluessel.
pub const RESSOURCENARTEN: usize = 8;

impl Ressourcenart {
    /// Alle Arten in der Reihenfolge ihres Index ([`Self::index`]).
    pub const ALLE: [Ressourcenart; RESSOURCENARTEN] = [
        Self::Quelleninfo,
        Self::PcmFenster,
        Self::SequenzerClip,
        Self::Arrangement,
        Self::Wellenpyramide,
        Self::Wellensamples,
        Self::Analyse,
        Self::Stretch,
    ];

    /// Die Stelle dieser Art in Zaehlerfeldern.
    pub fn index(self) -> usize {
        match self {
            Self::Quelleninfo => 0,
            Self::PcmFenster => 1,
            Self::SequenzerClip => 2,
            Self::Arrangement => 3,
            Self::Wellenpyramide => 4,
            Self::Wellensamples => 5,
            Self::Analyse => 6,
            Self::Stretch => 7,
        }
    }

    /// Der Name auf dem Draht.
    pub fn drahtname(self) -> &'static str {
        match self {
            Self::Quelleninfo => "quelleninfo",
            Self::PcmFenster => "pcmFenster",
            Self::SequenzerClip => "sequenzerClip",
            Self::Arrangement => "arrangement",
            Self::Wellenpyramide => "wellenpyramide",
            Self::Wellensamples => "wellensamples",
            Self::Analyse => "analyse",
            Self::Stretch => "stretch",
        }
    }
}

/// Vollstaendiger Schluessel eines gemeinsam produzierten Ergebnisses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ressourcenschluessel {
    pub quelle: Quellschluessel,
    pub art: Ressourcenart,
    pub verfahrens_revision: u32,
    pub parameter_digest: u64,
}

impl Ressourcenschluessel {
    fn gueltig(&self) -> bool {
        self.quelle.gueltig() && self.verfahrens_revision > 0
    }
}

/// Die Klasse setzt Prioritaet und getrennte Parallelgrenzen fest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Jobklasse {
    Modell,
    Analyse,
    Export,
    SichtbareWelle,
    ProjektIo,
    HoerbaresVorladen,
}

impl Jobklasse {
    fn rang(self) -> u8 {
        match self {
            Self::Modell => 0,
            Self::Analyse => 1,
            Self::Export => 2,
            Self::SichtbareWelle => 3,
            Self::ProjektIo => 4,
            Self::HoerbaresVorladen => 5,
        }
    }

    fn interaktiv(self) -> bool {
        matches!(self, Self::ProjektIo | Self::HoerbaresVorladen)
    }

    /// Die Stelle dieser Klasse in der getrennten Bilanz: ihr Rang.
    pub fn index(self) -> usize {
        usize::from(self.rang())
    }

    /// Der Name auf dem Draht.
    pub fn drahtname(self) -> &'static str {
        match self {
            Self::Modell => "modell",
            Self::Analyse => "analyse",
            Self::Export => "export",
            Self::SichtbareWelle => "sichtbareWelle",
            Self::ProjektIo => "projektIo",
            Self::HoerbaresVorladen => "hoerbaresVorladen",
        }
    }

    /// Alle Klassen in der Reihenfolge ihres Rangs: Stelle `i` gehoert zur Klasse mit `index() == i`.
    pub const NACH_RANG: [Jobklasse; JOBKLASSEN] = [
        Self::Modell,
        Self::Analyse,
        Self::Export,
        Self::SichtbareWelle,
        Self::ProjektIo,
        Self::HoerbaresVorladen,
    ];
}

/// Zahl der Jobklassen.
pub const JOBKLASSEN: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Klassenlimit {
    pub offen: usize,
    pub laufend: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Klassengrenzen {
    pub hoerbares_vorladen: Klassenlimit,
    pub projekt_io: Klassenlimit,
    pub sichtbare_welle: Klassenlimit,
    pub export: Klassenlimit,
    pub analyse: Klassenlimit,
    pub modell: Klassenlimit,
}

impl Klassengrenzen {
    /// Die einzige Aufzaehlung der sechs Klassen samt ihrer Grenze. Sie steht genau
    /// einmal, damit `fuer` und `pruefen` nicht auseinanderlaufen koennen.
    fn alle(self) -> [(Jobklasse, Klassenlimit); 6] {
        [
            (Jobklasse::HoerbaresVorladen, self.hoerbares_vorladen),
            (Jobklasse::ProjektIo, self.projekt_io),
            (Jobklasse::SichtbareWelle, self.sichtbare_welle),
            (Jobklasse::Export, self.export),
            (Jobklasse::Analyse, self.analyse),
            (Jobklasse::Modell, self.modell),
        ]
    }

    fn fuer(self, klasse: Jobklasse) -> Klassenlimit {
        self.alle()
            .into_iter()
            .find(|(kandidat, _)| *kandidat == klasse)
            .map(|(_, limit)| limit)
            .expect("jede Jobklasse steht in `alle`")
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Grenzen {
    pub cpu_einheiten: u16,
    pub io_einheiten: u16,
    pub offene_jobs: usize,
    pub offene_verbraucher: usize,
    pub gemerkte_absichten: usize,
    pub bytes_gesamt: u64,
    pub bytes_je_job: u64,
    pub cache_bytes: u64,
    pub cache_eintraege: usize,
    /// Diese Kapazitaet bleibt fuer interaktive Klassen frei.
    pub reserve_cpu_live: u16,
    pub reserve_io_live: u16,
    pub reserve_bytes_live: u64,
    pub klassen: Klassengrenzen,
    pub kalibriert_b: bool,
}

impl Grenzen {
    /// Der produktive AppState verwendet die daraus abgeleiteten Grenzen von
    /// `performance_profile::current()`.
    ///
    /// Die Speichergrenzen sind konservativ. Quellen, die nicht in eine 192-MiB-Spitze
    /// passen, muessen als Fenster streamen; der gemeinsame Haushalt bleibt bei 512
    /// MiB, der Cache bei 256.
    pub fn speicherschonend() -> Self {
        Self {
            cpu_einheiten: 4,
            io_einheiten: 4,
            offene_jobs: 40,
            offene_verbraucher: 128,
            gemerkte_absichten: 128,
            bytes_gesamt: 512 * MIB,
            bytes_je_job: 192 * MIB,
            cache_bytes: 256 * MIB,
            cache_eintraege: 128,
            reserve_cpu_live: 1,
            reserve_io_live: 1,
            reserve_bytes_live: 64 * MIB,
            klassen: Klassengrenzen {
                // Ein Wartefeld je Deck (16) und vier Blockjobs zugleich. Ein Block ist 256 KiB
                // Nutzdaten; teuer ist nicht der Block, sondern das Warten.
                hoerbares_vorladen: Klassenlimit {
                    offen: 16,
                    laufend: 4,
                },
                projekt_io: Klassenlimit {
                    offen: 4,
                    laufend: 1,
                },
                // `laufend` bleibt bei den teuren Klassen auf 1: Ihre Einzelspitze ist 48 bzw. 96
                // MiB, und der Haushalt soll klein bleiben. Verschiedene Klassen duerfen
                // nebeneinander laufen - dafuer sorgen die drei freien CPU- und I/O-Einheiten
                // oben.
                sichtbare_welle: Klassenlimit {
                    offen: 6,
                    laufend: 1,
                },
                export: Klassenlimit {
                    offen: 2,
                    laufend: 1,
                },
                analyse: Klassenlimit {
                    offen: 3,
                    laufend: 1,
                },
                modell: Klassenlimit {
                    offen: 1,
                    laufend: 1,
                },
            },
            // Bleibt absichtlich `false`.
            kalibriert_b: false,
        }
    }

    fn pruefen(self) -> Result<Self, Ablehnung> {
        if self.cpu_einheiten == 0
            || self.io_einheiten == 0
            || self.offene_jobs == 0
            || self.offene_verbraucher < self.offene_jobs
            || self.gemerkte_absichten == 0
            || self.bytes_gesamt == 0
            || self.bytes_je_job == 0
            || self.bytes_je_job > self.bytes_gesamt
            || self.cache_bytes == 0
            || self.cache_bytes > self.bytes_gesamt
            || self.cache_eintraege == 0
            || self.reserve_cpu_live >= self.cpu_einheiten
            || self.reserve_io_live >= self.io_einheiten
            || self.reserve_bytes_live >= self.bytes_gesamt
            || self.klassen.alle().iter().any(|(_, limit)| {
                limit.offen == 0 || limit.laufend == 0 || limit.laufend > limit.offen
            })
        {
            return Err(Ablehnung::UngueltigeGrenze);
        }
        Ok(self)
    }

    /// Wieviel Rechen-, Lese- und Byteeinheiten Aufträge dieser Klasse insgesamt belegen dürfen: Interaktive
    /// Klassen dürfen alles, die übrigen lassen die Live-Reserve frei. Die eine Rechnung, nach der
    /// [`Haushalt::naechster`] startet und [`Haushalt::wuerde_sofort_starten`] vorab fragt.
    fn einheiten_fuer(&self, klasse: Jobklasse) -> (u16, u16, u64) {
        #[cfg(test)]
        if mutanten::aktiv("live_reserve_aus") {
            return (self.cpu_einheiten, self.io_einheiten, self.bytes_gesamt);
        }
        if klasse.interaktiv() {
            (self.cpu_einheiten, self.io_einheiten, self.bytes_gesamt)
        } else {
            (
                self.cpu_einheiten - self.reserve_cpu_live,
                self.io_einheiten - self.reserve_io_live,
                self.bytes_gesamt - self.reserve_bytes_live,
            )
        }
    }
}

/// Generation einer ersetzbaren Nutzerabsicht, z. B. `deck:c:laden`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Absicht {
    pub bereich: String,
    pub generation: u64,
}

#[derive(Clone, Debug)]
pub struct Bedarf {
    pub klasse: Jobklasse,
    pub cpu_einheiten: u16,
    pub io_einheiten: u16,
    /// Arbeitsraum plus groesste gleichzeitig lebende Ergebnisallokation.
    pub bytes_spitze: u64,
    pub bytes_ergebnis_max: u64,
    pub ergebnis: Option<Ressourcenschluessel>,
    pub absicht: Option<Absicht>,
}

impl Bedarf {
    fn gueltig(&self) -> bool {
        (self.cpu_einheiten > 0 || self.io_einheiten > 0)
            && self.bytes_ergebnis_max <= self.bytes_spitze
            && (self.bytes_ergebnis_max == 0 || self.ergebnis.is_some())
            && self
                .ergebnis
                .as_ref()
                .is_none_or(Ressourcenschluessel::gueltig)
            && self.absicht.as_ref().is_none_or(|a| {
                !a.bereich.trim().is_empty() && a.bereich.len() <= 128 && a.generation > 0
            })
    }

    fn gleicher_produzent(&self, anderer: &Self) -> bool {
        self.cpu_einheiten == anderer.cpu_einheiten
            && self.io_einheiten == anderer.io_einheiten
            && self.bytes_spitze == anderer.bytes_spitze
            && self.bytes_ergebnis_max == anderer.bytes_ergebnis_max
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct JobId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VerbraucherId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anmeldung {
    pub job: JobId,
    pub verbraucher: VerbraucherId,
    pub geteilter_produzent: bool,
    /// Verbraucher einer aelteren, inhaltlich anderen Absicht. Ein
    /// Laufzeitbroker beendet dessen Ergebniswarteweg unmittelbar.
    pub ersetzter_verbraucher: Option<VerbraucherId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ablehnung {
    UngueltigeGrenze,
    UngueltigerBedarf,
    EinzelauftragZuGross,
    WarteschlangeVoll,
    KlassenwarteschlangeVoll,
    VerbraucherlisteVoll,
    AbsichtslisteVoll,
    KennungenErschoepft,
    UeberholteAbsicht,
    UnvereinbarerGeteilterBedarf,
    ErgebnisGroesserAlsReserviert,
    OhneRessourcenschluessel,
    Abgebrochen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abbruch {
    WartendEntfernt,
    ImWorkerAngefordert,
    GeteilterAuftragBleibt,
    NichtMehrOffen,
}

pub enum Startentscheidung {
    Gestartet(Laufschein),
    /// Es gibt Arbeit, aber Klassenlimit, CPU, I/O oder Speicher lassen sie
    /// noch nicht los. Der Dispatcher hoert damit auf zu scannen.
    Blockiert,
    Leer,
}

#[derive(Default)]
struct Steuerung {
    abbruch: AtomicBool,
}

struct Eintrag {
    bedarf: Bedarf,
    steuerung: Arc<Steuerung>,
    verbraucher: BTreeMap<VerbraucherId, Jobklasse>,
    laeuft: bool,
    /// Seit wann ein hörbarer Verbraucher auf diesen Auftrag wartet: gesetzt bei der Anmeldung oder beim
    /// ersten Beitritt der Klasse `HoerbaresVorladen`, solange der Auftrag noch nicht läuft.
    hoerbar_seit: Option<std::time::Instant>,
}

struct Stand {
    grenzen: Grenzen,
    naechster_job: u64,
    naechster_verbraucher: u64,
    jobs: BTreeMap<JobId, Eintrag>,
    produzenten: BTreeMap<Ressourcenschluessel, JobId>,
    verbraucher_jobs: BTreeMap<VerbraucherId, JobId>,
    verbraucher_absichten: BTreeMap<VerbraucherId, Absicht>,
    absichten: BTreeMap<String, (u64, VerbraucherId)>,
    cpu_belegt: u16,
    io_belegt: u16,
    bytes_belegt: u64,
    bytes_resident: u64,
    hoerbar: Hoerbarzaehler,
    /// Residente Ergebnisbytes je Klasse des Auftrags, der sie erzeugte (Stelle = Rang). Die Summe ist
    /// `bytes_resident`.
    ergebnis_je_klasse: [u64; JOBKLASSEN],
    spitzen: Bilanzbuch,
}

impl Eintrag {
    /// Ein geteilter Auftrag haelt fuer jede verbleibende Verbraucherklasse einen
    /// offenen Platz. Die Ausfuehrungsklasse eines bereits gestarteten Workers bleibt
    /// bis zu dessen Ende gebunden.
    fn beansprucht_klasse(&self, klasse: Jobklasse) -> bool {
        self.verbraucher.values().any(|k| *k == klasse)
            || (self.laeuft && self.bedarf.klasse == klasse)
    }

    fn aktualisiere_prioritaet(&mut self) {
        if !self.laeuft
            && let Some(klasse) = self.verbraucher.values().copied().max_by_key(|k| k.rang())
        {
            self.bedarf.klasse = klasse;
        }
    }

    /// Merkt den Beginn der Wartezeit des ersten hörbaren Verbrauchers.
    fn merke_hoerbar(&mut self, klasse: Jobklasse) {
        if klasse == Jobklasse::HoerbaresVorladen && !self.laeuft && self.hoerbar_seit.is_none() {
            self.hoerbar_seit = Some(std::time::Instant::now());
        }
    }
}

impl Stand {
    fn pruefe_klassenplatz(
        &self,
        geteilter_job: Option<JobId>,
        klasse: Jobklasse,
    ) -> Result<(), Ablehnung> {
        self.pruefe_klassenplatz_nach_ersatz(geteilter_job, klasse, None)
    }

    fn pruefe_klassenplatz_nach_ersatz(
        &self,
        geteilter_job: Option<JobId>,
        klasse: Jobklasse,
        ersetzter_verbraucher: Option<VerbraucherId>,
    ) -> Result<(), Ablehnung> {
        if geteilter_job
            .and_then(|job| self.jobs.get(&job))
            .is_some_and(|eintrag| eintrag.beansprucht_klasse(klasse))
        {
            return Ok(());
        }
        if self
            .jobs
            .values()
            .filter(|eintrag| {
                // Nur der ersetzte Verbraucher geht nach erfolgreicher Annahme.
                // Ein gestarteter Worker behaelt seine Ausfuehrungsklasse.
                eintrag
                    .verbraucher
                    .iter()
                    .any(|(id, k)| Some(*id) != ersetzter_verbraucher && *k == klasse)
                    || (eintrag.laeuft && eintrag.bedarf.klasse == klasse)
            })
            .count()
            >= self.grenzen.klassen.fuer(klasse).offen
        {
            return Err(Ablehnung::KlassenwarteschlangeVoll);
        }
        Ok(())
    }

    fn setze_verbraucherklasse(
        &mut self,
        job: JobId,
        verbraucher: VerbraucherId,
        klasse: Jobklasse,
    ) -> Result<(), Ablehnung> {
        // Ablehnung aendert weder die bisherige Absicht noch fremde Verbraucher.
        self.pruefe_klassenplatz(Some(job), klasse)?;
        let eintrag = self
            .jobs
            .get_mut(&job)
            .expect("gepruefter geteilter Auftrag");
        eintrag.verbraucher.insert(verbraucher, klasse);
        eintrag.merke_hoerbar(klasse);
        eintrag.aktualisiere_prioritaet();
        Ok(())
    }

    /// Die CPU-Einheiten, die laufende nicht interaktive Aufträge belegen: die Arbeit, die die Live-Reserve
    /// frei lassen muss. Die Klasse eines laufenden Auftrags ist bis zu seinem Ende gebunden.
    fn cpu_nicht_interaktiv(&self) -> u16 {
        self.jobs
            .values()
            .filter(|e| e.laeuft && !e.bedarf.klasse.interaktiv())
            .fold(0u16, |summe, e| {
                summe.saturating_add(e.bedarf.cpu_einheiten)
            })
    }

    /// Wie viele CPU-Einheiten nicht interaktive Arbeit zusammen höchstens belegen darf.
    fn quote_nicht_interaktiv(&self) -> u16 {
        self.grenzen.cpu_einheiten - self.grenzen.reserve_cpu_live
    }

    /// Die getrennte Bilanz von jetzt, nur die `jetzt`-Werte: Warteschlange, Arbeitsraum der laufenden Auftraege
    /// und Ergebnispuffer je Klasse, dazu die Summe. Die Klasse eines wartenden Auftrags ist seine aktuelle
    /// (eine Hochstufung zaehlt in der neuen Klasse), die eines laufenden bis zu seinem Ende gebunden — dieselbe
    /// Zuordnung wie im Klassenlimit.
    fn momente(&self) -> Bilanzbuch {
        let mut buch = Bilanzbuch::default();
        for eintrag in self.jobs.values() {
            let bytes = eintrag.bedarf.bytes_spitze;
            let klasse = &mut buch.je_klasse[eintrag.bedarf.klasse.index()];
            if eintrag.laeuft {
                klasse.laufend.jetzt += 1;
                klasse.arbeit_bytes.jetzt = klasse.arbeit_bytes.jetzt.saturating_add(bytes);
                klasse.auftrag_bytes.jetzt = klasse.auftrag_bytes.jetzt.max(bytes);
            } else {
                klasse.wartend.jetzt += 1;
                klasse.wartend_bytes.jetzt = klasse.wartend_bytes.jetzt.saturating_add(bytes);
            }
        }
        for (klasse, bytes) in buch.je_klasse.iter_mut().zip(self.ergebnis_je_klasse) {
            klasse.ergebnis_bytes.jetzt = bytes;
        }
        buch.gesamt = buch
            .je_klasse
            .iter()
            .fold(Klassenbuch::default(), |summe, klasse| summe.plus(klasse));
        buch
    }

    /// Nimmt den Stand von jetzt in die Spitzen auf. Gerufen am Ende jeder Aenderung unter derselben Sperre.
    fn buchen(&mut self) {
        // Pfad relativ wie bei `live_reserve_aus`.
        #[cfg(test)]
        if mutanten::aktiv("bilanz_ohne_buchung") {
            return;
        }
        self.spitzen = self.momente().mit_spitzen(&self.spitzen);
    }

    fn entferne_job(&mut self, id: JobId) -> Option<Eintrag> {
        let eintrag = self.jobs.remove(&id)?;
        if let Some(key) = &eintrag.bedarf.ergebnis
            && self.produzenten.get(key) == Some(&id)
        {
            self.produzenten.remove(key);
        }
        for verbraucher in eintrag.verbraucher.keys() {
            self.verbraucher_jobs.remove(verbraucher);
            if let Some(absicht) = self.verbraucher_absichten.remove(verbraucher)
                && self.absichten.get(&absicht.bereich).map(|v| v.1) == Some(*verbraucher)
            {
                self.absichten.remove(&absicht.bereich);
            }
        }
        Some(eintrag)
    }

    fn entferne_verbraucher(&mut self, id: VerbraucherId) -> Abbruch {
        let Some(job) = self.verbraucher_jobs.remove(&id) else {
            return Abbruch::NichtMehrOffen;
        };
        if let Some(absicht) = self.verbraucher_absichten.remove(&id)
            && self.absichten.get(&absicht.bereich).map(|v| v.1) == Some(id)
        {
            self.absichten.remove(&absicht.bereich);
        }
        let Some(eintrag) = self.jobs.get_mut(&job) else {
            return Abbruch::NichtMehrOffen;
        };
        eintrag.verbraucher.remove(&id);
        if !eintrag.verbraucher.is_empty() {
            eintrag.aktualisiere_prioritaet();
            return Abbruch::GeteilterAuftragBleibt;
        }
        let laeuft = eintrag.laeuft;
        let steuerung = Arc::clone(&eintrag.steuerung);
        let key = eintrag.bedarf.ergebnis.clone();
        if let Some(key) = key
            && self.produzenten.get(&key) == Some(&job)
        {
            self.produzenten.remove(&key);
        }
        #[cfg(test)]
        trace::ereignis(|| {
            format!(
                "verbraucher {} weg, job {} ohne Verbraucher: {}",
                id.0,
                job.0,
                if laeuft {
                    "er laeuft, Abbruch angefordert"
                } else {
                    "er wartete, entfernt"
                }
            )
        });
        if laeuft {
            steuerung.abbruch.store(true, Ordering::Release);
            Abbruch::ImWorkerAngefordert
        } else {
            self.entferne_job(job);
            Abbruch::WartendEntfernt
        }
    }
}

#[derive(Clone)]
pub struct Haushalt {
    stand: Arc<Mutex<Stand>>,
    cache: RessourcenCache,
}

impl Haushalt {
    pub fn neu(grenzen: Grenzen) -> Result<Self, Ablehnung> {
        let grenzen = grenzen.pruefen()?;
        let stand = Arc::new(Mutex::new(Stand {
            grenzen,
            naechster_job: 0,
            naechster_verbraucher: 0,
            jobs: BTreeMap::new(),
            produzenten: BTreeMap::new(),
            verbraucher_jobs: BTreeMap::new(),
            verbraucher_absichten: BTreeMap::new(),
            absichten: BTreeMap::new(),
            cpu_belegt: 0,
            io_belegt: 0,
            bytes_belegt: 0,
            bytes_resident: 0,
            hoerbar: Hoerbarzaehler::default(),
            ergebnis_je_klasse: [0; JOBKLASSEN],
            spitzen: Bilanzbuch::default(),
        }));
        let cache = RessourcenCache::neu(
            Arc::clone(&stand),
            grenzen.cache_bytes,
            grenzen.cache_eintraege,
        );
        Ok(Self { stand, cache })
    }

    pub fn cache(&self) -> RessourcenCache {
        self.cache.clone()
    }

    pub fn grenzen(&self) -> Grenzen {
        self.stand.lock().unwrap_or_else(|e| e.into_inner()).grenzen
    }

    /// Prueft Format und Einzelgrenzen, ohne Queue oder Nutzerabsicht zu
    /// veraendern. So legitimiert auch ein Cachetreffer keinen ungueltigen
    /// Auftrag.
    pub fn bedarf_pruefen(&self, bedarf: &Bedarf) -> Result<(), Ablehnung> {
        if !bedarf.gueltig() {
            return Err(Ablehnung::UngueltigerBedarf);
        }
        let grenzen = self.grenzen();
        if bedarf.cpu_einheiten > grenzen.cpu_einheiten
            || bedarf.io_einheiten > grenzen.io_einheiten
            || bedarf.bytes_spitze > grenzen.bytes_je_job
            || bedarf.bytes_spitze > grenzen.bytes_gesamt
        {
            return Err(Ablehnung::EinzelauftragZuGross);
        }
        Ok(())
    }

    pub fn anmelden(&self, bedarf: Bedarf) -> Result<Anmeldung, Ablehnung> {
        self.anmelden_mit_teilung(bedarf, true)
    }

    pub(crate) fn anmelden_einmal(&self, bedarf: Bedarf) -> Result<Anmeldung, Ablehnung> {
        if bedarf.ergebnis.is_some() || bedarf.bytes_ergebnis_max != 0 {
            return Err(Ablehnung::UngueltigerBedarf);
        }
        self.anmelden_mit_teilung(bedarf, false)
    }

    fn anmelden_mit_teilung(&self, bedarf: Bedarf, teilbar: bool) -> Result<Anmeldung, Ablehnung> {
        self.bedarf_pruefen(&bedarf)?;
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        let ergebnis = Self::anmelden_im_stand(&mut s, bedarf, teilbar);
        // Anmeldung, Beitritt und Ersatz aendern Warteschlange und Klassen.
        s.buchen();
        ergebnis
    }

    fn anmelden_im_stand(
        s: &mut Stand,
        bedarf: Bedarf,
        teilbar: bool,
    ) -> Result<Anmeldung, Ablehnung> {
        let mut ersetzter_verbraucher = None;
        if let Some(absicht) = &bedarf.absicht
            && let Some(&(generation, alt)) = s.absichten.get(&absicht.bereich)
        {
            if generation > absicht.generation {
                return Err(Ablehnung::UeberholteAbsicht);
            }
            if generation == absicht.generation {
                if !teilbar {
                    return Err(Ablehnung::UnvereinbarerGeteilterBedarf);
                }
                let job = s
                    .verbraucher_jobs
                    .get(&alt)
                    .copied()
                    .ok_or(Ablehnung::UeberholteAbsicht)?;
                let eintrag = s.jobs.get(&job).ok_or(Ablehnung::UeberholteAbsicht)?;
                if eintrag.bedarf.ergebnis != bedarf.ergebnis
                    || !eintrag.bedarf.gleicher_produzent(&bedarf)
                {
                    return Err(Ablehnung::UnvereinbarerGeteilterBedarf);
                }
                s.setze_verbraucherklasse(job, alt, bedarf.klasse)?;
                return Ok(Anmeldung {
                    job,
                    verbraucher: alt,
                    geteilter_produzent: true,
                    ersetzter_verbraucher: None,
                });
            }

            // Nur cachebare Arbeit hat eine Identitaet, die man teilen kann: Ein Auftrag ohne Ergebnisschluessel
            // (ein Einmalauftrag, `Laufzeitbroker::ausfuehren`) ist nie „dieselbe Arbeit“ wie sein Vorgaenger — auch
            // wenn Klasse, Einheiten und Spitze gleich sind.
            let gleicher_laufender_produzent = s
                .verbraucher_jobs
                .get(&alt)
                .and_then(|job| s.jobs.get(job).map(|eintrag| (*job, eintrag)))
                .filter(|(_, eintrag)| {
                    bedarf.ergebnis.is_some()
                        && eintrag.bedarf.ergebnis == bedarf.ergebnis
                        && eintrag.bedarf.gleicher_produzent(&bedarf)
                })
                .map(|(job, _)| job);
            if let Some(job) = gleicher_laufender_produzent {
                s.setze_verbraucherklasse(job, alt, bedarf.klasse)?;
                s.absichten
                    .insert(absicht.bereich.clone(), (absicht.generation, alt));
                s.verbraucher_absichten.insert(alt, absicht.clone());
                return Ok(Anmeldung {
                    job,
                    verbraucher: alt,
                    geteilter_produzent: true,
                    ersetzter_verbraucher: None,
                });
            }
            ersetzter_verbraucher = Some(alt);
        }

        // Zulassung und Ersatz sind eine Transaktion unter derselben Sperre.
        // Noch keine alte Absicht, Abbruchfahne oder Kennung veraendern.
        let verbraucher_nach_ersatz = s
            .verbraucher_jobs
            .len()
            .saturating_sub(usize::from(ersetzter_verbraucher.is_some()));
        if verbraucher_nach_ersatz >= s.grenzen.offene_verbraucher {
            return Err(Ablehnung::VerbraucherlisteVoll);
        }
        let verbraucher = VerbraucherId(
            s.naechster_verbraucher
                .checked_add(1)
                .ok_or(Ablehnung::KennungenErschoepft)?,
        );
        let geteilter_job = bedarf
            .ergebnis
            .as_ref()
            .and_then(|key| s.produzenten.get(key).copied());
        let job = if let Some(job) = geteilter_job {
            let eintrag = s.jobs.get(&job).expect("Produzentenindex ist konsistent");
            if !eintrag.bedarf.gleicher_produzent(&bedarf) {
                return Err(Ablehnung::UnvereinbarerGeteilterBedarf);
            }
            job
        } else {
            let wartender_altjob = ersetzter_verbraucher
                .and_then(|id| s.verbraucher_jobs.get(&id))
                .and_then(|job| s.jobs.get(job))
                .is_some_and(|e| !e.laeuft && e.verbraucher.len() == 1);
            if s.jobs.len().saturating_sub(usize::from(wartender_altjob)) >= s.grenzen.offene_jobs {
                return Err(Ablehnung::WarteschlangeVoll);
            }
            JobId(
                s.naechster_job
                    .checked_add(1)
                    .ok_or(Ablehnung::KennungenErschoepft)?,
            )
        };
        s.pruefe_klassenplatz_nach_ersatz(geteilter_job, bedarf.klasse, ersetzter_verbraucher)?;

        let absicht = bedarf.absicht.clone();
        // Ab hier kann unter dieser Sperre keine Zulassung mehr scheitern.
        if let Some(alt) = ersetzter_verbraucher {
            s.entferne_verbraucher(alt);
        }
        s.naechster_verbraucher = verbraucher.0;
        if geteilter_job.is_some() {
            let eintrag = s
                .jobs
                .get_mut(&job)
                .expect("angenommener geteilter Auftrag");
            eintrag.verbraucher.insert(verbraucher, bedarf.klasse);
            eintrag.merke_hoerbar(bedarf.klasse);
            eintrag.aktualisiere_prioritaet();
        } else {
            s.naechster_job = job.0;
            let mut verbraucher_klassen = BTreeMap::new();
            verbraucher_klassen.insert(verbraucher, bedarf.klasse);
            if let Some(key) = &bedarf.ergebnis {
                s.produzenten.insert(key.clone(), job);
            }
            let hoerbar_seit =
                (bedarf.klasse == Jobklasse::HoerbaresVorladen).then(std::time::Instant::now);
            s.jobs.insert(
                job,
                Eintrag {
                    bedarf,
                    steuerung: Arc::new(Steuerung::default()),
                    verbraucher: verbraucher_klassen,
                    laeuft: false,
                    hoerbar_seit,
                },
            );
        }
        s.verbraucher_jobs.insert(verbraucher, job);
        if let Some(absicht) = absicht {
            s.absichten
                .insert(absicht.bereich.clone(), (absicht.generation, verbraucher));
            s.verbraucher_absichten.insert(verbraucher, absicht);
        }
        Ok(Anmeldung {
            job,
            verbraucher,
            geteilter_produzent: geteilter_job.is_some(),
            ersetzter_verbraucher,
        })
    }

    /// Gibt den hoechst priorisierten FIFO-Kandidaten aus. Ein ausgeschöpftes
    /// Klassenlimit blockiert andere Klassen nicht. Fehlt dem ersten sonst
    /// startbaren Kandidaten eine globale Ressource, wird keine niedrigere
    /// Prioritaet vorgelassen.
    pub fn naechster(&self) -> Startentscheidung {
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        let mut kandidaten: Vec<_> = s
            .jobs
            .iter()
            .filter(|(_, e)| !e.laeuft && !e.verbraucher.is_empty())
            .map(|(id, e)| {
                (
                    *id,
                    e.bedarf.klasse,
                    e.bedarf.cpu_einheiten,
                    e.bedarf.io_einheiten,
                    e.bedarf.bytes_spitze,
                )
            })
            .collect();
        if kandidaten.is_empty() {
            return Startentscheidung::Leer;
        }
        kandidaten.sort_by(|a, b| b.1.rang().cmp(&a.1.rang()).then_with(|| a.0.cmp(&b.0)));

        let mut klassenlimit_erreicht = false;
        for (job, klasse, cpu, io, bytes) in kandidaten {
            let klassengrenze = s.grenzen.klassen.fuer(klasse).laufend;
            if s.jobs
                .values()
                .filter(|e| e.laeuft && e.bedarf.klasse == klasse)
                .count()
                >= klassengrenze
            {
                klassenlimit_erreicht = true;
                continue;
            }
            let (cpu_limit, io_limit, byte_limit) = s.grenzen.einheiten_fuer(klasse);
            if s.cpu_belegt.saturating_add(cpu) > cpu_limit
                || s.io_belegt.saturating_add(io) > io_limit
                || s.bytes_belegt.saturating_add(bytes) > byte_limit
            {
                return Startentscheidung::Blockiert;
            }
            // Hält die nicht interaktive Arbeit schon ihre ganze Quote, läuft dieser Start in der Live-Reserve -
            // vor dem Start gelesen, ohne den eigenen Auftrag.
            let in_reserve = klasse == Jobklasse::HoerbaresVorladen
                && s.cpu_nicht_interaktiv() >= s.quote_nicht_interaktiv();
            s.cpu_belegt += cpu;
            s.io_belegt += io;
            s.bytes_belegt += bytes;
            let eintrag = s.jobs.get_mut(&job).expect("aus derselben Jobtabelle");
            eintrag.laeuft = true;
            let hoerbar_seit = eintrag.hoerbar_seit;
            let schein = Laufschein {
                stand: Arc::clone(&self.stand),
                id: job,
                klasse,
                steuerung: Arc::clone(&eintrag.steuerung),
                offen: true,
            };
            if klasse == Jobklasse::HoerbaresVorladen {
                s.hoerbar
                    .zaehle_start(in_reserve, hoerbar_seit.map(|seit| seit.elapsed()));
            }
            // Der Start verschiebt Arbeit aus der Warteschlange in den Arbeitsraum.
            s.buchen();
            #[cfg(test)]
            trace::ereignis(|| {
                format!(
                    "job {} startet ({klasse:?}); es laufen jetzt {}",
                    job.0,
                    s.jobs.values().filter(|e| e.laeuft).count()
                )
            });
            return Startentscheidung::Gestartet(schein);
        }
        debug_assert!(
            klassenlimit_erreicht,
            "ohne Start und ohne Ressourcenmangel bleibt nur das Klassenlimit"
        );
        Startentscheidung::Blockiert
    }

    /// Ob ein Auftrag mit diesem Bedarf jetzt sofort einen Platz bekäme, wenn er sich in diesem Augenblick
    /// anmeldete: Das Klassenlimit `laufend` ist nicht erreicht, und Rechen-, Lese- und Byteeinheiten sind frei —
    /// dieselben Bedingungen wie in [`Self::naechster`], nur ohne zu starten und ohne etwas zu reservieren.
    ///
    /// Wartende zählen mit. Wer in dieser oder einer höheren Klasse wartet, kommt in `naechster` vor dem
    /// Neuen an die Reihe (Rang, dann FIFO) und verbraucht seinen Platz zuerst.
    pub fn wuerde_sofort_starten(&self, bedarf: &Bedarf) -> bool {
        let s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        let rang = bedarf.klasse.rang();
        #[cfg(test)]
        if mutanten::aktiv("wartende_sperren")
            && s.jobs
                .values()
                .any(|e| !e.laeuft && !e.verbraucher.is_empty() && e.bedarf.klasse.rang() >= rang)
        {
            return false;
        }
        // Die Wartenden, die vor dem Neuen dran sind, und was sie an Einheiten verbrauchen werden.
        let mut wartend_in_klasse = 0usize;
        let (mut cpu, mut io, mut bytes) = (s.cpu_belegt, s.io_belegt, s.bytes_belegt);
        for e in s.jobs.values() {
            if e.laeuft || e.verbraucher.is_empty() || e.bedarf.klasse.rang() < rang {
                continue;
            }
            if e.bedarf.klasse == bedarf.klasse {
                wartend_in_klasse += 1;
            }
            cpu = cpu.saturating_add(e.bedarf.cpu_einheiten);
            io = io.saturating_add(e.bedarf.io_einheiten);
            bytes = bytes.saturating_add(e.bedarf.bytes_spitze);
        }
        let laufend = s
            .jobs
            .values()
            .filter(|e| e.laeuft && e.bedarf.klasse == bedarf.klasse)
            .count();
        if laufend + wartend_in_klasse >= s.grenzen.klassen.fuer(bedarf.klasse).laufend {
            return false;
        }
        let (cpu_limit, io_limit, byte_limit) = s.grenzen.einheiten_fuer(bedarf.klasse);
        cpu.saturating_add(bedarf.cpu_einheiten) <= cpu_limit
            && io.saturating_add(bedarf.io_einheiten) <= io_limit
            && bytes.saturating_add(bedarf.bytes_spitze) <= byte_limit
    }

    pub fn verbraucher_abbrechen(&self, id: VerbraucherId) -> Abbruch {
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        let abbruch = s.entferne_verbraucher(id);
        // Ein Abgang kann einen geteilten Auftrag in eine andere Klasse zurueckstufen.
        s.buchen();
        abbruch
    }

    /// Bricht die Einmalarbeit ab, die gerade die Absicht `absicht.bereich` traegt, und nennt ihren
    /// Verbraucher — Pruefung und Abbruch unter einer Sperre.
    ///
    /// [`broker::Laufzeitbroker::ausfuehren`] merkt die Absicht eines Einmalauftrags nur in diesem
    /// Haushalt (`anmelden_einmal`), nicht in der Brokerkoordination.
    pub(crate) fn einmal_absicht_abbrechen(
        &self,
        absicht: &Absicht,
    ) -> Result<Option<VerbraucherId>, Ablehnung> {
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        let Some(&(generation, verbraucher)) = s.absichten.get(&absicht.bereich) else {
            return Ok(None);
        };
        let einmalig = s
            .verbraucher_jobs
            .get(&verbraucher)
            .and_then(|job| s.jobs.get(job))
            .is_some_and(|eintrag| eintrag.bedarf.ergebnis.is_none());
        if !einmalig {
            return Ok(None);
        }
        if generation > absicht.generation {
            return Err(Ablehnung::UeberholteAbsicht);
        }
        s.entferne_verbraucher(verbraucher);
        s.buchen();
        Ok(Some(verbraucher))
    }

    /// Momentane echte Job-, Verbraucher-, CPU-, I/O- und Bytebelegung. Diese acht
    /// Felder zaehlen den Haushalt; die getrennte Brokerbilanz zaehlt Anfragen und
    /// Publikationen, nicht die laufenden Worker. Nur für Proben, wie
    /// [`Self::reservebild`].
    #[cfg(test)]
    pub fn bilanz(&self) -> Bilanz {
        let s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        Self::bilanz_aus(&s)
    }

    fn bilanz_aus(s: &Stand) -> Bilanz {
        Bilanz {
            offen: s.jobs.len(),
            wartend: s.jobs.values().filter(|e| !e.laeuft).count(),
            laufend: s.jobs.values().filter(|e| e.laeuft).count(),
            verbraucher: s.verbraucher_jobs.len(),
            cpu_belegt: s.cpu_belegt,
            io_belegt: s.io_belegt,
            bytes_belegt: s.bytes_belegt,
            bytes_resident: s.bytes_resident,
            getrennt: s.momente().mit_spitzen(&s.spitzen),
        }
    }

    /// Wie die Live-Reserve steht: die CPU-Einheiten der laufenden nicht interaktiven Arbeit, ihre Quote und die
    /// Zähler der hörbaren Starts. Nur für Proben: Die Produktion liest sie mit der Bilanz zusammen
    /// ([`Self::bilanz_und_reserve`]); im Binary wäre die Methode sonst toter Code.
    #[cfg(test)]
    pub fn reservebild(&self) -> Reservebild {
        let s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        Self::reservebild_aus(&s)
    }

    fn reservebild_aus(s: &Stand) -> Reservebild {
        Reservebild {
            cpu_nicht_interaktiv: s.cpu_nicht_interaktiv(),
            quote_nicht_interaktiv: s.quote_nicht_interaktiv(),
            hoerbar: s.hoerbar,
        }
    }

    /// Bilanz und Reservebild unter einer Sperre: `cpu_nicht_interaktiv` ist darin nie größer als `cpu_belegt`.
    pub fn bilanz_und_reserve(&self) -> (Bilanz, Reservebild) {
        let s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        (Self::bilanz_aus(&s), Self::reservebild_aus(&s))
    }
}

/// Die oberen Grenzen der Wartezeitklassen hörbarer Aufträge in Mikrosekunden. Klasse `i` zählt Wartezeiten unter
/// `HOERBAR_WARTE_GRENZEN_US[i]`, die letzte Klasse alles ab 256 ms. Zweierschritte: Eine Probe liest die längste
/// Wartezeit einer Phase auf einen Faktor zwei genau ab, ohne dass der Bericht eine Rate trägt.
pub const HOERBAR_WARTE_GRENZEN_US: [u64; 11] = [
    250, 500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 128_000, 256_000,
];
/// Zahl der Wartezeitklassen: eine je Grenze und eine darüber.
pub const HOERBAR_WARTE_KLASSEN: usize = HOERBAR_WARTE_GRENZEN_US.len() + 1;

/// Was der Haushalt über die Starts hörbarer Aufträge zählt. Wer eine Phase beurteilt, bildet die
/// Differenz zweier Stände.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hoerbarzaehler {
    /// Gestartete Aufträge der Klasse `HoerbaresVorladen`.
    pub gestartet: u64,
    pub in_reserve: u64,
    pub warte_klassen: [u64; HOERBAR_WARTE_KLASSEN],
}

impl Hoerbarzaehler {
    fn zaehle_start(&mut self, in_reserve: bool, wartezeit: Option<std::time::Duration>) {
        self.gestartet = self.gestartet.saturating_add(1);
        if in_reserve {
            self.in_reserve = self.in_reserve.saturating_add(1);
        }
        // Ohne bekannten Beginn keine erfundene Null: Die Summe der Klassen bleibt dann unter `gestartet`.
        if let Some(dauer) = wartezeit {
            let us = u64::try_from(dauer.as_micros()).unwrap_or(u64::MAX);
            let klasse = HOERBAR_WARTE_GRENZEN_US
                .iter()
                .position(|&grenze| us < grenze)
                .unwrap_or(HOERBAR_WARTE_GRENZEN_US.len());
            self.warte_klassen[klasse] = self.warte_klassen[klasse].saturating_add(1);
        }
    }
}

/// Der Stand der Live-Reserve, aus einem Haushaltssnapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reservebild {
    /// CPU-Einheiten der laufenden nicht interaktiven Aufträge (Modell, Analyse, Export, SichtbareWelle).
    pub cpu_nicht_interaktiv: u16,
    /// Wie viele CPU-Einheiten diese Arbeit zusammen höchstens belegen darf: alle außer der Live-Reserve.
    pub quote_nicht_interaktiv: u16,
    pub hoerbar: Hoerbarzaehler,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Bilanz {
    pub offen: usize,
    pub wartend: usize,
    pub laufend: usize,
    pub verbraucher: usize,
    pub cpu_belegt: u16,
    pub io_belegt: u16,
    pub bytes_belegt: u64,
    pub bytes_resident: u64,
    /// Die getrennte Bilanz je Klasse mit Spitzen, aus demselben Snapshot wie die Felder oben.
    pub getrennt: Bilanzbuch,
}

/// Ein Posten der getrennten Bilanz. Die Spitze faellt nie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Posten {
    pub jetzt: u64,
    pub spitze: u64,
}

impl Posten {
    fn mit_spitze(self, alt: Self) -> Self {
        Self {
            jetzt: self.jetzt,
            spitze: alt.spitze.max(self.jetzt),
        }
    }
}

/// Die getrennte Bilanz einer Jobklasse oder des ganzen Haushalts. Gezaehlt wird, was der Haushalt reserviert
/// und haelt, nicht der Prozess-RAM: Ein Arbeitsraum ist die deklarierte Spitze eines laufenden Auftrags
/// (`Bedarf::bytes_spitze`), keine gemessene Allokation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Klassenbuch {
    /// Warteschlange: angemeldete Auftraege, die noch nicht laufen.
    pub wartend: Posten,
    /// Was die Wartenden beim Start als Arbeitsraum reservieren werden.
    pub wartend_bytes: Posten,
    /// Laufende Auftraege (Klassenlimit `laufend`).
    pub laufend: Posten,
    /// Arbeitsraum der laufenden Auftraege (Decoder-, Render-, Analysepuffer): die Summe ihrer Reservierung.
    pub arbeit_bytes: Posten,
    /// Ergebnispuffer: residente Ergebnisbytes beendeter Auftraege, im Cache oder noch beim Empfaenger.
    pub ergebnis_bytes: Posten,
    /// Der Arbeitsraum eines einzelnen Auftrags.
    pub auftrag_bytes: Posten,
}

impl Klassenbuch {
    fn plus(self, andere: &Self) -> Self {
        let summe = |a: Posten, b: Posten| Posten {
            jetzt: a.jetzt.saturating_add(b.jetzt),
            spitze: 0,
        };
        Self {
            wartend: summe(self.wartend, andere.wartend),
            wartend_bytes: summe(self.wartend_bytes, andere.wartend_bytes),
            laufend: summe(self.laufend, andere.laufend),
            arbeit_bytes: summe(self.arbeit_bytes, andere.arbeit_bytes),
            ergebnis_bytes: summe(self.ergebnis_bytes, andere.ergebnis_bytes),
            auftrag_bytes: Posten {
                jetzt: self.auftrag_bytes.jetzt.max(andere.auftrag_bytes.jetzt),
                spitze: 0,
            },
        }
    }

    fn mit_spitzen(self, alt: &Self) -> Self {
        Self {
            wartend: self.wartend.mit_spitze(alt.wartend),
            wartend_bytes: self.wartend_bytes.mit_spitze(alt.wartend_bytes),
            laufend: self.laufend.mit_spitze(alt.laufend),
            arbeit_bytes: self.arbeit_bytes.mit_spitze(alt.arbeit_bytes),
            ergebnis_bytes: self.ergebnis_bytes.mit_spitze(alt.ergebnis_bytes),
            auftrag_bytes: self.auftrag_bytes.mit_spitze(alt.auftrag_bytes),
        }
    }
}

/// Die getrennte Bilanz des Haushalts: je Jobklasse (Stelle = [`Jobklasse::index`]) und gesamt. Die Spitze von
/// `gesamt` ist die Spitze der Summe, nicht die Summe der Spitzen. Gepinnte Bloecke stehen im Cache
/// ([`Cachebilanz::gepinnt_bytes`]), weil nur er weiss, was gerade ausgeliehen ist.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bilanzbuch {
    pub je_klasse: [Klassenbuch; JOBKLASSEN],
    pub gesamt: Klassenbuch,
}

impl Bilanzbuch {
    fn mit_spitzen(self, alt: &Self) -> Self {
        Self {
            je_klasse: std::array::from_fn(|i| self.je_klasse[i].mit_spitzen(&alt.je_klasse[i])),
            gesamt: self.gesamt.mit_spitzen(&alt.gesamt),
        }
    }
}

/// Wird in den Worker bewegt. Drop ist die Fehler-/Panik-Rueckgabe.
pub struct Laufschein {
    stand: Arc<Mutex<Stand>>,
    id: JobId,
    /// Die Klasse beim Start.
    klasse: Jobklasse,
    steuerung: Arc<Steuerung>,
    offen: bool,
}

impl Laufschein {
    pub fn id(&self) -> JobId {
        self.id
    }

    pub fn klasse(&self) -> Jobklasse {
        self.klasse
    }

    pub fn soll_abbrechen(&self) -> bool {
        self.steuerung.abbruch.load(Ordering::Acquire)
    }

    /// Tauscht die Spitzenreservierung ohne freie Zwischenluecke gegen die
    /// tatsaechlich residenten Ergebnisbytes.
    pub fn abschliessen(mut self, bytes: u64) -> Result<Abschluss, Ablehnung> {
        if self.soll_abbrechen() {
            return Err(Ablehnung::Abgebrochen);
        }
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        let Some(eintrag) = s.jobs.get(&self.id) else {
            return Err(Ablehnung::Abgebrochen);
        };
        if bytes > eintrag.bedarf.bytes_ergebnis_max {
            return Err(Ablehnung::ErgebnisGroesserAlsReserviert);
        }
        if eintrag.steuerung.abbruch.load(Ordering::Acquire) {
            return Err(Ablehnung::Abgebrochen);
        }
        let eintrag = s.entferne_job(self.id).expect("eben geprueft");
        #[cfg(test)]
        trace::ereignis(|| format!("job {} fertig", self.id.0));
        s.cpu_belegt -= eintrag.bedarf.cpu_einheiten;
        s.io_belegt -= eintrag.bedarf.io_einheiten;
        s.bytes_belegt -= eintrag.bedarf.bytes_spitze - bytes;
        s.bytes_resident += bytes;
        let klasse = eintrag.bedarf.klasse;
        s.ergebnis_je_klasse[klasse.index()] += bytes;
        s.buchen();
        self.offen = false;
        Ok(Abschluss {
            schluessel: eintrag.bedarf.ergebnis,
            bytes,
            schein: Some(Speicherschein {
                stand: Arc::clone(&self.stand),
                bytes,
                klasse,
            }),
        })
    }
}

impl Drop for Laufschein {
    fn drop(&mut self) {
        if !self.offen {
            return;
        }
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(test)]
        trace::ereignis(|| format!("job {} endet ohne Ergebnis", self.id.0));
        if let Some(eintrag) = s.entferne_job(self.id)
            && eintrag.laeuft
        {
            s.cpu_belegt -= eintrag.bedarf.cpu_einheiten;
            s.io_belegt -= eintrag.bedarf.io_einheiten;
            s.bytes_belegt -= eintrag.bedarf.bytes_spitze;
        }
        s.buchen();
    }
}

pub struct Abschluss {
    schluessel: Option<Ressourcenschluessel>,
    bytes: u64,
    schein: Option<Speicherschein>,
}

impl Abschluss {
    /// Das Ergebnis ist noch nicht an Echtzeitverbraucher ausleihbar. Erst
    /// `RessourcenCache::einsetzen` verankert eine Kopie im Cache und gibt
    /// eine [`RessourcenLeihe`] aus. Dadurch kann deren letzter Drop keinen
    /// grossen Puffer im Audiocallback freigeben.
    pub fn mit_wert<T: Send + Sync + 'static>(
        mut self,
        wert: T,
    ) -> Result<ProduziertesErgebnis<T>, Ablehnung> {
        let schluessel = self
            .schluessel
            .take()
            .ok_or(Ablehnung::OhneRessourcenschluessel)?;
        let schein = self.schein.take().expect("Abschluss besitzt den Schein");
        let wert = Arc::new(wert);
        let beliebig: Arc<dyn Any + Send + Sync> = wert.clone();
        let resident = Arc::new(Resident {
            schluessel,
            wert: beliebig,
            bytes: self.bytes,
            schein,
        });
        Ok(ProduziertesErgebnis { resident, wert })
    }
}

struct Speicherschein {
    stand: Arc<Mutex<Stand>>,
    bytes: u64,
    /// Die Klasse des Auftrags, der das Ergebnis erzeugte — fuer Ergebnispuffer und Pins.
    klasse: Jobklasse,
}

impl Drop for Speicherschein {
    fn drop(&mut self) {
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        s.bytes_belegt -= self.bytes;
        s.bytes_resident -= self.bytes;
        s.ergebnis_je_klasse[self.klasse.index()] -= self.bytes;
        s.buchen();
    }
}

struct Resident {
    schluessel: Ressourcenschluessel,
    wert: Arc<dyn Any + Send + Sync>,
    bytes: u64,
    schein: Speicherschein,
}

/// Lebt ausschliesslich im Worker-/Steuerpfad und kann bei vollem Cache dort
/// gehalten oder verworfen werden. Es implementiert absichtlich kein `Deref`.
pub struct ProduziertesErgebnis<T: Send + Sync + 'static> {
    resident: Arc<Resident>,
    wert: Arc<T>,
}

impl<T: Send + Sync + 'static> ProduziertesErgebnis<T> {
    pub fn schluessel(&self) -> &Ressourcenschluessel {
        &self.resident.schluessel
    }

    pub fn bytes(&self) -> u64 {
        self.resident.bytes
    }
}

struct Cacheeintrag {
    resident: Arc<Resident>,
    zuletzt: u64,
}

struct Cachestand {
    eintraege: BTreeMap<Ressourcenschluessel, Cacheeintrag>,
    bytes: u64,
    bytes_max: u64,
    eintraege_max: usize,
    uhr: u64,
    pin_spitzen: Pinbuch,
}

impl Cachestand {
    /// Gepinnte Bytes jetzt: Eintraege mit mindestens einer Leihe ausser dem Cacheanker, je Klasse des Auftrags,
    /// der das Ergebnis erzeugte.
    fn pins(&self) -> Pinbuch {
        let mut buch = Pinbuch::default();
        for eintrag in self.eintraege.values() {
            if Arc::strong_count(&eintrag.resident) > 1 {
                let bytes = eintrag.resident.bytes;
                let klasse = &mut buch.je_klasse[eintrag.resident.schein.klasse.index()];
                klasse.jetzt = klasse.jetzt.saturating_add(bytes);
                buch.gesamt.jetzt = buch.gesamt.jetzt.saturating_add(bytes);
            }
        }
        buch
    }

    /// Gerufen, wo ein Pin entstehen kann (Leihe aus `holen` oder `einsetzen`), unter der Cachesperre. Eine
    /// Leihe faellt ohne diese Sperre; dort sinkt die Zahl nur, eine Spitze entsteht dort nie.
    fn pins_buchen(&mut self) {
        self.pin_spitzen = self.pins().mit_spitzen(&self.pin_spitzen);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pinbuch {
    pub je_klasse: [Posten; JOBKLASSEN],
    pub gesamt: Posten,
}

impl Pinbuch {
    fn mit_spitzen(self, alt: &Self) -> Self {
        Self {
            je_klasse: std::array::from_fn(|i| self.je_klasse[i].mit_spitze(alt.je_klasse[i])),
            gesamt: self.gesamt.mit_spitze(alt.gesamt),
        }
    }
}

#[derive(Clone)]
pub struct RessourcenCache {
    stand: Arc<Mutex<Stand>>,
    cache: Arc<Mutex<Cachestand>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheAblehnung {
    EintragZuGross,
    VollGepinnt,
    SchluesselSchonGepinnt,
    FremderHaushalt,
}

pub struct CacheFehler<T: Send + Sync + 'static> {
    pub grund: CacheAblehnung,
    pub ergebnis: ProduziertesErgebnis<T>,
}

impl<T: Send + Sync + 'static> fmt::Debug for CacheFehler<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CacheFehler")
            .field("grund", &self.grund)
            .field("schluessel", &self.ergebnis.schluessel())
            .field("bytes", &self.ergebnis.bytes())
            .finish()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cachebilanz {
    pub eintraege: usize,
    pub gepinnt: usize,
    pub bytes: u64,
    pub bytes_max: u64,
    /// Gepinnte Bytes je Klasse und gesamt, mit Spitze.
    pub gepinnt_bytes: Pinbuch,
}

impl RessourcenCache {
    fn neu(stand: Arc<Mutex<Stand>>, bytes_max: u64, eintraege_max: usize) -> Self {
        Self {
            stand,
            cache: Arc::new(Mutex::new(Cachestand {
                eintraege: BTreeMap::new(),
                bytes: 0,
                bytes_max,
                eintraege_max,
                uhr: 0,
                pin_spitzen: Pinbuch::default(),
            })),
        }
    }

    pub fn einsetzen<T: Send + Sync + 'static>(
        &self,
        ergebnis: ProduziertesErgebnis<T>,
    ) -> Result<RessourcenLeihe<T>, CacheFehler<T>> {
        if !Arc::ptr_eq(&self.stand, &ergebnis.resident.schein.stand) {
            return Err(CacheFehler {
                grund: CacheAblehnung::FremderHaushalt,
                ergebnis,
            });
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if ergebnis.resident.bytes > cache.bytes_max {
            return Err(CacheFehler {
                grund: CacheAblehnung::EintragZuGross,
                ergebnis,
            });
        }
        let key = ergebnis.resident.schluessel.clone();
        if let Some(vorhanden) = cache.eintraege.get(&key)
            && Arc::strong_count(&vorhanden.resident) > 1
        {
            return Err(CacheFehler {
                grund: CacheAblehnung::SchluesselSchonGepinnt,
                ergebnis,
            });
        }
        let vorhandene_bytes = cache
            .eintraege
            .get(&key)
            .map_or(0, |eintrag| eintrag.resident.bytes);
        let vorhandener_eintrag = usize::from(cache.eintraege.contains_key(&key));
        let mut geplante_bytes = cache.bytes - vorhandene_bytes;
        let mut geplante_eintraege = cache.eintraege.len() - vorhandener_eintrag;
        let mut zu_entfernen = BTreeSet::new();
        while geplante_bytes.saturating_add(ergebnis.resident.bytes) > cache.bytes_max
            || geplante_eintraege.saturating_add(1) > cache.eintraege_max
        {
            let kandidat = cache
                .eintraege
                .iter()
                .filter(|(kandidat, e)| {
                    *kandidat != &key
                        && !zu_entfernen.contains(*kandidat)
                        && Arc::strong_count(&e.resident) == 1
                })
                .min_by(|(key_a, a), (key_b, b)| {
                    a.zuletzt.cmp(&b.zuletzt).then_with(|| key_a.cmp(key_b))
                })
                .map(|(key, _)| key.clone());
            let Some(kandidat) = kandidat else {
                return Err(CacheFehler {
                    grund: CacheAblehnung::VollGepinnt,
                    ergebnis,
                });
            };
            let kandidat_bytes = cache
                .eintraege
                .get(&kandidat)
                .expect("eben gefunden")
                .resident
                .bytes;
            zu_entfernen.insert(kandidat);
            geplante_bytes -= kandidat_bytes;
            geplante_eintraege -= 1;
        }

        let mut entfernt = Vec::with_capacity(zu_entfernen.len() + vorhandener_eintrag);
        if let Some(alt) = cache.eintraege.remove(&key) {
            cache.bytes -= alt.resident.bytes;
            entfernt.push(alt.resident);
        }
        for kandidat in zu_entfernen {
            let alt = cache
                .eintraege
                .remove(&kandidat)
                .expect("vorab ausgewaehlt");
            cache.bytes -= alt.resident.bytes;
            entfernt.push(alt.resident);
        }
        cache.uhr = cache.uhr.wrapping_add(1).max(1);
        let zuletzt = cache.uhr;
        cache.bytes += ergebnis.resident.bytes;
        cache.eintraege.insert(
            key,
            Cacheeintrag {
                resident: Arc::clone(&ergebnis.resident),
                zuletzt,
            },
        );
        // Die Leihe, die gleich zurueckgeht, pinnt den neuen Eintrag schon jetzt.
        cache.pins_buchen();
        drop(cache);
        drop(entfernt);
        Ok(RessourcenLeihe::neu(ergebnis.wert, ergebnis.resident))
    }

    pub fn holen<T: Send + Sync + 'static>(
        &self,
        key: &Ressourcenschluessel,
    ) -> Option<RessourcenLeihe<T>> {
        let resident = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.uhr = cache.uhr.wrapping_add(1).max(1);
            let zuletzt = cache.uhr;
            let eintrag = cache.eintraege.get_mut(key)?;
            eintrag.zuletzt = zuletzt;
            let resident = Arc::clone(&eintrag.resident);
            // Der Klon ist der Anker der neuen Leihe; der Eintrag gilt ab hier als gepinnt.
            cache.pins_buchen();
            resident
        };
        let wert = Arc::clone(&resident.wert).downcast::<T>().ok()?;
        Some(RessourcenLeihe::neu(wert, resident))
    }

    pub fn enthaelt(&self, key: &Ressourcenschluessel) -> bool {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .eintraege
            .contains_key(key)
    }

    /// Nimmt einen Eintrag heraus, den sein letzter Nutzer nicht wieder braucht, statt auf die Verdraengung zu warten.
    /// Wahr, wenn danach keiner mehr da ist; eine lebende Leihe behaelt ihren.
    pub fn vergessen(&self, key: &Ressourcenschluessel) -> bool {
        let entfernt = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            match cache.eintraege.get(key) {
                None => return true,
                Some(e) if Arc::strong_count(&e.resident) > 1 => return false,
                Some(_) => {}
            }
            let entfernt = cache.eintraege.remove(key);
            cache.bytes -= entfernt.as_ref().map_or(0, |e| e.resident.bytes);
            entfernt
        };
        // Der Wert faellt erst nach der Cachesperre, wie in `einsetzen`.
        drop(entfernt);
        true
    }

    /// Entfernt nur Eintraege, die gerade kein Deck/Renderer ausleiht.
    ///
    /// Im Betrieb raeumt der Cache sich in [`Self::einsetzen`] selbst nach LRU auf;
    /// diese Kehrschaufel gibt es nur fuer die Proben, die den Haushaltsstand zwischen
    /// zwei Schritten auf null pruefen.
    #[cfg(test)]
    pub fn unbenutzte_entfernen(&self) -> usize {
        let entfernt = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<_> = cache
                .eintraege
                .iter()
                .filter(|(_, e)| Arc::strong_count(&e.resident) == 1)
                .map(|(key, _)| key.clone())
                .collect();
            let mut entfernt = Vec::with_capacity(keys.len());
            for key in keys {
                if let Some(eintrag) = cache.eintraege.remove(&key) {
                    cache.bytes -= eintrag.resident.bytes;
                    entfernt.push(eintrag.resident);
                }
            }
            entfernt
        };
        let anzahl = entfernt.len();
        drop(entfernt);
        anzahl
    }

    pub fn bilanz(&self) -> Cachebilanz {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        Cachebilanz {
            eintraege: cache.eintraege.len(),
            gepinnt: cache
                .eintraege
                .values()
                .filter(|e| Arc::strong_count(&e.resident) > 1)
                .count(),
            bytes: cache.bytes,
            bytes_max: cache.bytes_max,
            gepinnt_bytes: cache.pins().mit_spitzen(&cache.pin_spitzen),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicUsize;

    fn kleine_grenzen() -> Grenzen {
        Grenzen {
            cpu_einheiten: 2,
            io_einheiten: 2,
            offene_jobs: 8,
            offene_verbraucher: 32,
            gemerkte_absichten: 16,
            bytes_gesamt: 200,
            bytes_je_job: 100,
            cache_bytes: 80,
            cache_eintraege: 2,
            reserve_cpu_live: 1,
            reserve_io_live: 1,
            reserve_bytes_live: 40,
            klassen: Klassengrenzen {
                hoerbares_vorladen: Klassenlimit {
                    offen: 4,
                    laufend: 1,
                },
                projekt_io: Klassenlimit {
                    offen: 2,
                    laufend: 1,
                },
                sichtbare_welle: Klassenlimit {
                    offen: 2,
                    laufend: 1,
                },
                export: Klassenlimit {
                    offen: 1,
                    laufend: 1,
                },
                analyse: Klassenlimit {
                    offen: 2,
                    laufend: 1,
                },
                modell: Klassenlimit {
                    offen: 1,
                    laufend: 1,
                },
            },
            kalibriert_b: true,
        }
    }

    fn key(n: u64) -> Ressourcenschluessel {
        Ressourcenschluessel {
            quelle: Quellschluessel {
                algorithmus: "sha256".into(),
                fingerprint: format!("quelle-{n}"),
                decoder_revision: 1,
            },
            art: Ressourcenart::PcmFenster,
            verfahrens_revision: 1,
            parameter_digest: n,
        }
    }

    fn arbeit(klasse: Jobklasse) -> Bedarf {
        Bedarf {
            klasse,
            cpu_einheiten: 1,
            io_einheiten: 1,
            bytes_spitze: 40,
            bytes_ergebnis_max: 0,
            ergebnis: None,
            absicht: None,
        }
    }

    fn quelle(klasse: Jobklasse, key: Ressourcenschluessel) -> Bedarf {
        Bedarf {
            bytes_ergebnis_max: 30,
            ergebnis: Some(key),
            ..arbeit(klasse)
        }
    }

    fn gestartet(haushalt: &Haushalt) -> Laufschein {
        match haushalt.naechster() {
            Startentscheidung::Gestartet(schein) => schein,
            _ => panic!("Auftrag haette starten muessen"),
        }
    }

    fn produziere(
        haushalt: &Haushalt,
        schluessel: Ressourcenschluessel,
    ) -> ProduziertesErgebnis<Vec<u8>> {
        produziere_mit_groesse(haushalt, schluessel, 30)
    }

    fn produziere_mit_groesse(
        haushalt: &Haushalt,
        schluessel: Ressourcenschluessel,
        bytes: u64,
    ) -> ProduziertesErgebnis<Vec<u8>> {
        let mut bedarf = quelle(Jobklasse::HoerbaresVorladen, schluessel);
        bedarf.bytes_spitze = bytes.max(40);
        bedarf.bytes_ergebnis_max = bytes;
        haushalt.anmelden(bedarf).unwrap();
        gestartet(haushalt)
            .abschliessen(bytes)
            .unwrap()
            .mit_wert(vec![7; usize::try_from(bytes).unwrap()])
            .unwrap()
    }

    #[test]
    fn grenzen_weisen_unbegrenzte_und_unpassende_arbeit_vor_spawn_ab() {
        let mut ungueltig = kleine_grenzen();
        ungueltig.cache_bytes = 201;
        assert!(matches!(
            Haushalt::neu(ungueltig),
            Err(Ablehnung::UngueltigeGrenze)
        ));
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let mut zu_gross = arbeit(Jobklasse::Analyse);
        zu_gross.bytes_spitze = 101;
        assert_eq!(
            haushalt.anmelden(zu_gross).unwrap_err(),
            Ablehnung::EinzelauftragZuGross
        );
        let mut ohne_schluessel = arbeit(Jobklasse::Analyse);
        ohne_schluessel.bytes_ergebnis_max = 1;
        assert_eq!(
            haushalt.anmelden(ohne_schluessel).unwrap_err(),
            Ablehnung::UngueltigerBedarf
        );
    }

    #[test]
    fn live_reserve_und_prioritaet_halten_die_fifo_reihenfolge() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let analyse_a = haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
        let laufend = gestartet(&haushalt);
        assert_eq!(laufend.id(), analyse_a.job);
        let analyse_b = haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
        let live = haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        let live_lauf = gestartet(&haushalt);
        assert_eq!(
            live_lauf.id(),
            live.job,
            "Live nutzt die reservierte Einheit"
        );
        assert!(
            matches!(haushalt.naechster(), Startentscheidung::Blockiert),
            "Klassenlimit und Livereserve halten den zweiten Analyselauf zurueck"
        );
        drop(live_lauf);
        drop(laufend);
        assert_eq!(
            gestartet(&haushalt).id(),
            analyse_b.job,
            "FIFO bleibt erhalten"
        );
    }

    #[test]
    fn volles_klassenkontingent_blockiert_andere_interaktive_klasse_nicht() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let live_a = haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        let laufend = gestartet(&haushalt);
        assert_eq!(laufend.id(), live_a.job);
        let live_b = haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        let projekt = haushalt.anmelden(arbeit(Jobklasse::ProjektIo)).unwrap();

        let projekt_lauf = gestartet(&haushalt);
        assert_eq!(projekt_lauf.id(), projekt.job);
        assert_eq!(haushalt.bilanz().laufend, 2);

        drop(projekt_lauf);
        drop(laufend);
        assert_eq!(
            haushalt.verbraucher_abbrechen(live_b.verbraucher),
            Abbruch::WartendEntfernt
        );
    }

    /// Der Vorhalt eines Starts fragt so, bevor er einen Folgeblock anmeldet — und nimmt damit keinem fremden Kopf
    /// den Platz.
    #[test]
    fn wuerde_sofort_starten_folgt_den_bedingungen_von_naechster() {
        let mut grenzen = kleine_grenzen();
        grenzen.klassen.hoerbares_vorladen = Klassenlimit {
            offen: 4,
            laufend: 2,
        };
        let haushalt = Haushalt::neu(grenzen).unwrap();
        let live = arbeit(Jobklasse::HoerbaresVorladen);

        assert!(haushalt.wuerde_sofort_starten(&live), "leerer Haushalt");

        // Einer wartet (angemeldet, noch nicht gestartet): Er kommt zuerst dran, aber laufend 0 + wartend 1 + 1
        // bleibt innerhalb des Limits 2.
        haushalt.anmelden(live.clone()).unwrap();
        assert!(
            haushalt.wuerde_sofort_starten(&live),
            "ein Wartender nimmt dem Neuen den Platz nicht, solange für beide Platz ist"
        );

        // Zwei warten: Der Neue wäre der dritte der Klasse, und das Klassenlimit `laufend` ist 2.
        haushalt.anmelden(live.clone()).unwrap();
        assert!(
            !haushalt.wuerde_sofort_starten(&live),
            "zwei Wartende füllen die zwei Plätze der Klasse"
        );

        // Beide laufen: Das Klassenlimit `laufend` ist erreicht.
        let erster = gestartet(&haushalt);
        let zweiter = gestartet(&haushalt);
        assert!(
            !haushalt.wuerde_sofort_starten(&live),
            "das Klassenlimit laufend ist erreicht"
        );

        // Kontrollfall: Ein Ende gibt den Platz zurück (ohne ihn bewiese das Nein oben nichts).
        drop(erster);
        assert!(
            haushalt.wuerde_sofort_starten(&live),
            "nach dem Ende ist wieder ein Platz frei"
        );
        drop(zweiter);
    }

    /// Nur Wartende der eigenen oder einer höheren Klasse zählen mit: Ein wartender Analyseauftrag
    /// (niedrigerer Rang) kommt hinter dem Neuen dran und nimmt ihm nichts. Umgekehrt zählen die Einheiten
    /// eines wartenden hörbaren Auftrags für den Analyseauftrag mit.
    #[test]
    fn wuerde_sofort_starten_zaehlt_nur_wartende_der_eigenen_oder_einer_hoeheren_klasse() {
        let neuer_haushalt = || {
            let mut grenzen = kleine_grenzen();
            grenzen.klassen.hoerbares_vorladen = Klassenlimit {
                offen: 4,
                laufend: 2,
            };
            Haushalt::neu(grenzen).unwrap()
        };

        // Ein Analyseauftrag wartet. Der Neue ist hörbar (höherer Rang): Er kommt vor ihm dran.
        let haushalt = neuer_haushalt();
        haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
        assert!(
            haushalt.wuerde_sofort_starten(&arbeit(Jobklasse::HoerbaresVorladen)),
            "ein wartender Analyseauftrag steht hinter dem Neuen"
        );

        // Umgekehrt: Ohne Wartende darf ein Analyseauftrag die eine freie Einheit nehmen (Kontrollfall) — wartet
        // ein hörbarer Auftrag, kommt der zuerst dran und braucht sie.
        let haushalt = neuer_haushalt();
        assert!(
            haushalt.wuerde_sofort_starten(&arbeit(Jobklasse::Analyse)),
            "ohne Wartende darf ein Analyseauftrag die eine freie Einheit nehmen"
        );
        haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        assert!(
            !haushalt.wuerde_sofort_starten(&arbeit(Jobklasse::Analyse)),
            "der wartende hörbare Auftrag kommt zuerst dran und braucht die Einheit, die der Analyseauftrag nähme"
        );
    }

    /// Die Live-Reserve gilt auch für die Auskunft: Ein hörbarer Auftrag darf sie nutzen, ein Analyseauftrag
    /// nicht — und sind alle Einheiten belegt, hilft auch ein freies Klassenlimit nicht.
    #[test]
    fn wuerde_sofort_starten_laesst_die_live_reserve_fuer_hoerbare_auftraege_frei() {
        let mut grenzen = kleine_grenzen();
        grenzen.klassen.hoerbares_vorladen = Klassenlimit {
            offen: 4,
            laufend: 2,
        };
        let haushalt = Haushalt::neu(grenzen).unwrap();
        haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
        let analyse = gestartet(&haushalt); // eine von zwei Einheiten
        assert!(
            haushalt.wuerde_sofort_starten(&arbeit(Jobklasse::HoerbaresVorladen)),
            "Live darf die Reserve nutzen"
        );
        assert!(
            !haushalt.wuerde_sofort_starten(&arbeit(Jobklasse::Analyse)),
            "Analyse hat das Klassenlimit und die Live-Reserve gegen sich"
        );

        haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        let live = gestartet(&haushalt); // beide Einheiten belegt
        assert!(
            !haushalt.wuerde_sofort_starten(&arbeit(Jobklasse::HoerbaresVorladen)),
            "alle Rechen- und Leseeinheiten sind belegt, obwohl das Klassenlimit noch Platz hätte"
        );

        // Kontrollfall: Wird eine Einheit frei, ist die Antwort ein Ja.
        drop(analyse);
        assert!(
            haushalt.wuerde_sofort_starten(&arbeit(Jobklasse::HoerbaresVorladen)),
            "nach dem Ende des Analyseauftrags ist eine Einheit frei"
        );
        drop(live);
    }

    #[test]
    fn gleiche_quelle_hat_einen_produzenten_und_unabhaengige_verbraucher() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let schluessel = key(1);
        let a = haushalt
            .anmelden(quelle(Jobklasse::Analyse, schluessel.clone()))
            .unwrap();
        let b = haushalt
            .anmelden(quelle(Jobklasse::HoerbaresVorladen, schluessel))
            .unwrap();
        assert_eq!(a.job, b.job);
        assert!(!a.geteilter_produzent && b.geteilter_produzent);
        assert_eq!(haushalt.bilanz().offen, 1);
        assert_eq!(haushalt.bilanz().verbraucher, 2);
        assert_eq!(
            haushalt.verbraucher_abbrechen(a.verbraucher),
            Abbruch::GeteilterAuftragBleibt
        );
        assert_eq!(
            haushalt.bilanz().verbraucher,
            1,
            "nur der zweite Verbraucher wartet noch auf denselben Produzenten"
        );
        let abschluss = gestartet(&haushalt).abschliessen(30).unwrap();
        let cache = haushalt.cache();
        let leihe = cache
            .einsetzen(abschluss.mit_wert(vec![1; 30]).unwrap())
            .unwrap();
        assert_eq!(leihe.len(), 30);
        drop(leihe);
        assert_eq!(cache.unbenutzte_entfernen(), 1);
        assert_eq!(haushalt.bilanz().bytes_belegt, 0);
    }

    /// Tritt Live einem wartenden Analyseauftrag derselben Quelle bei, bindet der Haushalt die
    /// Arbeitsklasse nicht auf immer an den ersten Auftrag — er hebt den Auftrag in die Klasse des
    /// Beitretenden, und der darf dann die Live-Reserve nutzen, obwohl der Analyseplatz belegt bleibt.
    ///
    /// Der Ablauf: (1) einen Analyseplatz blockieren, (2) eine zweite Quelle in die
    /// Analysewarteschlange stellen (Kontrollfall: Sie startet nicht — ohne ihn bewiese ein Start
    /// nichts), (3) einen Live-Abnehmer derselben Quelle beitreten lassen. Verlangt ist begrenzter
    /// Live-Fortschritt: Der Auftrag startet im naechsten Scan.
    #[test]
    fn live_der_einem_wartenden_analyseauftrag_beitritt_hebt_ihn_in_die_live_reserve() {
        // (Generation des wartenden Analyseauftrags, Generation des Live-Beitritts); `None` = ohne Absicht.
        let wege: [(&str, Option<u64>, Option<u64>); 3] = [
            ("Produzentenindex", None, None),
            ("gleiche Absicht", Some(1), Some(1)),
            ("neuere Absicht", Some(1), Some(2)),
        ];
        for (weg, alt, neu) in wege {
            let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
            let mit_absicht = |klasse: Jobklasse, generation: Option<u64>| Bedarf {
                absicht: generation.map(|generation| Absicht {
                    bereich: "deck-a-analyse".into(),
                    generation,
                }),
                ..quelle(klasse, key(7))
            };

            // (1) Den einen Analyseplatz blockieren.
            let platz = haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
            let platz_lauf = gestartet(&haushalt);
            assert_eq!(platz_lauf.id(), platz.job, "{weg}");

            // (2) Eine zweite Quelle wartet in der Analyseklasse — und startet nicht.
            let wartend = haushalt
                .anmelden(mit_absicht(Jobklasse::Analyse, alt))
                .unwrap();
            assert!(
                matches!(haushalt.naechster(), Startentscheidung::Blockiert),
                "{weg}: Der Analyseplatz ist belegt, die wartende Quelle darf nicht starten"
            );

            // (3) Live tritt derselben Quelle bei.
            let live = haushalt
                .anmelden(mit_absicht(Jobklasse::HoerbaresVorladen, neu))
                .unwrap();
            assert!(
                live.geteilter_produzent,
                "{weg}: Live teilt den Produzenten"
            );
            assert_eq!(live.job, wartend.job, "{weg}: derselbe Auftrag");

            // Begrenzter Live-Fortschritt: Der Auftrag startet, der Analyseplatz bleibt belegt.
            let lauf = match haushalt.naechster() {
                Startentscheidung::Gestartet(schein) => schein,
                _ => panic!(
                    "{weg}: Live ist beigetreten, der Auftrag blieb in der Analyseklasse und \
                     bekam die Live-Reserve nicht"
                ),
            };
            assert_eq!(lauf.id(), wartend.job, "{weg}");
            assert_eq!(
                haushalt.bilanz().laufend,
                2,
                "{weg}: Platzhalter und beigetretener Auftrag laufen zugleich"
            );
        }
    }

    #[test]
    fn abgelehnte_ersatzabsicht_auf_anderen_produzenten_bleibt_unveraendert() {
        for alt_laeuft in [false, true] {
            let mut grenzen = kleine_grenzen();
            grenzen.cpu_einheiten = 4;
            grenzen.io_einheiten = 4;
            grenzen.klassen.analyse.laufend = 2;
            grenzen.klassen.hoerbares_vorladen.offen = 1;
            let haushalt = Haushalt::neu(grenzen).unwrap();
            let fremd = haushalt
                .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
                .unwrap();
            let fremd_lauf = gestartet(&haushalt);
            assert_eq!(fremd_lauf.id(), fremd.job);
            let ziel = haushalt
                .anmelden(quelle(Jobklasse::Analyse, key(802)))
                .unwrap();
            let ziel_lauf = gestartet(&haushalt);
            assert_eq!(ziel_lauf.id(), ziel.job);
            let alt = haushalt
                .anmelden(Bedarf {
                    absicht: Some(Absicht {
                        bereich: "atomarer-ersatz".into(),
                        generation: 1,
                    }),
                    ..quelle(Jobklasse::Analyse, key(801))
                })
                .unwrap();
            let alt_lauf = alt_laeuft.then(|| gestartet(&haushalt));
            if let Some(lauf) = &alt_lauf {
                assert_eq!(lauf.id(), alt.job);
            }
            let (steuerung, kennungen) = {
                let s = haushalt.stand.lock().unwrap();
                (
                    Arc::clone(&s.jobs.get(&alt.job).unwrap().steuerung),
                    (s.naechster_job, s.naechster_verbraucher),
                )
            };
            let vorher = haushalt.bilanz();
            let neuer_bedarf = Bedarf {
                absicht: Some(Absicht {
                    bereich: "atomarer-ersatz".into(),
                    generation: 2,
                }),
                ..quelle(Jobklasse::HoerbaresVorladen, key(802))
            };
            assert_eq!(
                haushalt.anmelden(neuer_bedarf.clone()).unwrap_err(),
                Ablehnung::KlassenwarteschlangeVoll
            );
            assert_eq!(haushalt.bilanz(), vorher, "Ablehnung ist keine Teilannahme");
            assert!(!steuerung.abbruch.load(Ordering::Acquire));
            assert!(!ziel_lauf.soll_abbrechen());
            {
                let s = haushalt.stand.lock().unwrap();
                assert_eq!(
                    s.absichten.get("atomarer-ersatz"),
                    Some(&(1, alt.verbraucher))
                );
                assert_eq!(s.verbraucher_jobs.get(&alt.verbraucher), Some(&alt.job));
                assert_eq!(
                    s.jobs
                        .get(&alt.job)
                        .unwrap()
                        .verbraucher
                        .get(&alt.verbraucher),
                    Some(&Jobklasse::Analyse)
                );
                assert_eq!((s.naechster_job, s.naechster_verbraucher), kennungen);
            }

            // Erst die echte Freigabe des fremden Klassenplatzes erlaubt den Ersatz.
            drop(fremd_lauf);
            let reserviert = haushalt.bilanz();
            let neu = haushalt.anmelden(neuer_bedarf).unwrap();
            assert_eq!(neu.job, ziel.job, "kein zweiter Produzent fuer das Ziel");
            assert_eq!(neu.ersetzter_verbraucher, Some(alt.verbraucher));
            let danach = haushalt.bilanz();
            assert_eq!(
                (danach.cpu_belegt, danach.io_belegt, danach.bytes_belegt),
                (
                    reserviert.cpu_belegt,
                    reserviert.io_belegt,
                    reserviert.bytes_belegt
                ),
                "Beitritt reserviert CPU/IO/Bytes nicht erneut"
            );
            {
                let s = haushalt.stand.lock().unwrap();
                assert_eq!(
                    s.absichten.get("atomarer-ersatz"),
                    Some(&(2, neu.verbraucher))
                );
                assert!(!s.verbraucher_jobs.contains_key(&alt.verbraucher));
                let e = s.jobs.get(&ziel.job).unwrap();
                assert_eq!(
                    e.bedarf.klasse,
                    Jobklasse::Analyse,
                    "laufende Startklasse bleibt"
                );
                assert_eq!(
                    e.verbraucher.get(&neu.verbraucher),
                    Some(&Jobklasse::HoerbaresVorladen)
                );
            }
            assert_eq!(steuerung.abbruch.load(Ordering::Acquire), alt_laeuft);
            drop(alt_lauf);
            drop(ziel_lauf);
            assert_eq!(haushalt.bilanz().offen, 0);
        }
    }

    #[test]
    fn angenommener_wartender_ersatz_nutzt_nur_tatsaechlich_freigegebene_plaetze() {
        let mut grenzen = kleine_grenzen();
        grenzen.offene_jobs = 1;
        grenzen.offene_verbraucher = 1;
        grenzen.klassen.analyse.offen = 1;
        let haushalt = Haushalt::neu(grenzen).unwrap();
        let mit_absicht = |generation, schluessel| Bedarf {
            absicht: Some(Absicht {
                bereich: "wartender-ersatz".into(),
                generation,
            }),
            ..quelle(Jobklasse::Analyse, schluessel)
        };
        let alt = haushalt.anmelden(mit_absicht(1, key(803))).unwrap();
        let neu = haushalt.anmelden(mit_absicht(2, key(804))).unwrap();
        assert_eq!(neu.ersetzter_verbraucher, Some(alt.verbraucher));
        assert_ne!(neu.job, alt.job);
        let bilanz = haushalt.bilanz();
        assert_eq!(
            (bilanz.offen, bilanz.verbraucher, bilanz.wartend),
            (1, 1, 1)
        );
        assert_eq!(
            (bilanz.cpu_belegt, bilanz.io_belegt, bilanz.bytes_belegt),
            (0, 0, 0)
        );
        let lauf = gestartet(&haushalt);
        assert_eq!(lauf.id(), neu.job);
        drop(lauf);
        assert_eq!(haushalt.bilanz().offen, 0);
    }

    #[test]
    fn geteilte_hochstufung_haelt_das_offene_zielklassenlimit_auf_allen_wegen() {
        for (weg, alt_generation, neu_generation) in [
            ("Produzentenindex", None, None),
            ("gleiche Absicht", Some(1), Some(1)),
            ("neuere Absicht", Some(1), Some(2)),
        ] {
            let mut grenzen = kleine_grenzen();
            grenzen.klassen.hoerbares_vorladen.offen = 1;
            let haushalt = Haushalt::neu(grenzen).unwrap();
            let fremd = haushalt
                .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
                .unwrap();
            let fremd_lauf = gestartet(&haushalt);
            let mit_absicht = |klasse: Jobklasse, generation: Option<u64>| Bedarf {
                absicht: generation.map(|generation| Absicht {
                    bereich: "zielklassenlimit".into(),
                    generation,
                }),
                ..quelle(klasse, key(701))
            };
            let analyse = haushalt
                .anmelden(mit_absicht(Jobklasse::Analyse, alt_generation))
                .unwrap();
            let vorher = haushalt.bilanz();

            assert_eq!(
                haushalt
                    .anmelden(mit_absicht(Jobklasse::HoerbaresVorladen, neu_generation))
                    .unwrap_err(),
                Ablehnung::KlassenwarteschlangeVoll,
                "{weg}: Der fremde Liveauftrag belegt den einzigen offenen Liveplatz"
            );
            assert_eq!(haushalt.bilanz(), vorher, "{weg}: keine Teilannahme");
            assert!(!fremd_lauf.soll_abbrechen(), "{weg}: fremde Arbeit bleibt");
            if let Some(generation) = alt_generation {
                let stand = haushalt.stand.lock().unwrap();
                assert_eq!(
                    stand.absichten.get("zielklassenlimit"),
                    Some(&(generation, analyse.verbraucher)),
                    "{weg}: Die abgelehnte Hochstufung ersetzt die alte Absicht nicht"
                );
            }

            // Echte positive Kontrolle: Erst der Workerabschluss macht Platz.
            assert_eq!(fremd_lauf.id(), fremd.job);
            drop(fremd_lauf);
            let live = haushalt
                .anmelden(mit_absicht(Jobklasse::HoerbaresVorladen, neu_generation))
                .unwrap();
            assert_eq!(live.job, analyse.job, "{weg}: weiterhin ein Produzent");
            let lauf = gestartet(&haushalt);
            assert_eq!(
                lauf.id(),
                analyse.job,
                "{weg}: die freie Reserve wird genutzt"
            );
            drop(lauf);
            assert_eq!(haushalt.bilanz().offen, 0, "{weg}: echtes Workerende");
        }
    }

    #[test]
    fn live_abgang_oder_ersetzte_absicht_laesst_die_analyse_ohne_liveprioritaet_weiter() {
        for ersetzen in [false, true] {
            let mut grenzen = kleine_grenzen();
            grenzen.klassen.hoerbares_vorladen.offen = 1;
            let haushalt = Haushalt::neu(grenzen).unwrap();
            let fremd = haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
            let fremd_lauf = gestartet(&haushalt);
            assert_eq!(fremd_lauf.id(), fremd.job);
            let analyse = haushalt
                .anmelden(quelle(Jobklasse::Analyse, key(702)))
                .unwrap();
            let live = haushalt
                .anmelden(Bedarf {
                    absicht: Some(Absicht {
                        bereich: "live-verbraucher".into(),
                        generation: 1,
                    }),
                    ..quelle(Jobklasse::HoerbaresVorladen, key(702))
                })
                .unwrap();
            assert_eq!(live.job, analyse.job);
            assert_ne!(live.verbraucher, analyse.verbraucher);
            assert_eq!(
                haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap_err(),
                Ablehnung::KlassenwarteschlangeVoll,
                "Die Liveprioritaet gibt den Platz des verbleibenden Analyseverbrauchers nicht frei"
            );

            let ersatz = if ersetzen {
                let neu = haushalt
                    .anmelden(Bedarf {
                        absicht: Some(Absicht {
                            bereich: "live-verbraucher".into(),
                            generation: 2,
                        }),
                        ..quelle(Jobklasse::Modell, key(703))
                    })
                    .unwrap();
                assert_eq!(neu.ersetzter_verbraucher, Some(live.verbraucher));
                Some(neu)
            } else {
                assert_eq!(
                    haushalt.verbraucher_abbrechen(live.verbraucher),
                    Abbruch::GeteilterAuftragBleibt
                );
                None
            };
            assert!(!fremd_lauf.soll_abbrechen());
            assert!(
                matches!(haushalt.naechster(), Startentscheidung::Blockiert),
                "Der verbliebene Analyseverbraucher bekommt nicht die Live-Reserve"
            );
            // Beide offenen Analyseplaetze bleiben an ihren Verbrauchern gebunden.
            assert_eq!(
                haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap_err(),
                Ablehnung::KlassenwarteschlangeVoll
            );
            let neuer_live = haushalt
                .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
                .unwrap();
            assert_eq!(
                haushalt.verbraucher_abbrechen(neuer_live.verbraucher),
                Abbruch::WartendEntfernt,
                "Der weggegangene Liveverbraucher blockiert keinen neuen Liveplatz"
            );
            drop(fremd_lauf);
            let lauf = gestartet(&haushalt);
            assert_eq!(
                lauf.id(),
                analyse.job,
                "Die fremde Analyse darf zu Ende laufen"
            );
            if let Some(neu) = ersatz {
                assert_eq!(
                    haushalt.verbraucher_abbrechen(neu.verbraucher),
                    Abbruch::WartendEntfernt
                );
            }

            // Bei laufender Arbeit bleiben ihre echten Reservierungen unveraendert.
            let vor_join = haushalt.bilanz();
            let live_laufend = haushalt
                .anmelden(quelle(Jobklasse::HoerbaresVorladen, key(702)))
                .unwrap();
            assert_eq!(
                haushalt.verbraucher_abbrechen(live_laufend.verbraucher),
                Abbruch::GeteilterAuftragBleibt
            );
            assert_eq!(haushalt.bilanz(), vor_join);
            assert!(
                !lauf.soll_abbrechen(),
                "Die Analyse hat noch ihren Verbraucher"
            );
            drop(lauf);
            let ende = haushalt.bilanz();
            assert_eq!(ende.offen, 0);
            assert_eq!(
                (ende.cpu_belegt, ende.io_belegt, ende.bytes_belegt),
                (0, 0, 0)
            );
        }
    }

    #[test]
    fn dieselbe_verbraucherabsicht_wechselt_klasse_ohne_alte_liveprioritaet() {
        for generation in [1, 2] {
            let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
            let mit_absicht = |klasse, generation| Bedarf {
                absicht: Some(Absicht {
                    bereich: "klassenwechsel".into(),
                    generation,
                }),
                ..quelle(klasse, key(704))
            };
            let analyse = haushalt
                .anmelden(mit_absicht(Jobklasse::Analyse, 1))
                .unwrap();
            let live = haushalt
                .anmelden(mit_absicht(Jobklasse::HoerbaresVorladen, 1))
                .unwrap();
            assert_eq!(live.verbraucher, analyse.verbraucher);
            let zurueck = haushalt
                .anmelden(mit_absicht(Jobklasse::Analyse, generation))
                .unwrap();
            assert_eq!(zurueck.job, analyse.job);
            assert_eq!(zurueck.verbraucher, analyse.verbraucher);
            assert_eq!(haushalt.bilanz().verbraucher, 1);
            if generation == 2 {
                assert_eq!(
                    haushalt
                        .anmelden(mit_absicht(Jobklasse::HoerbaresVorladen, 1))
                        .unwrap_err(),
                    Ablehnung::UeberholteAbsicht
                );
            }
            let projekt = haushalt.anmelden(arbeit(Jobklasse::ProjektIo)).unwrap();
            let projekt_lauf = gestartet(&haushalt);
            assert_eq!(
                projekt_lauf.id(),
                projekt.job,
                "Nach dem Klassenwechsel kommt Projekt-I/O vor der Analyse"
            );
            assert!(matches!(haushalt.naechster(), Startentscheidung::Blockiert));
            drop(projekt_lauf);
            let lauf = gestartet(&haushalt);
            assert_eq!(lauf.id(), analyse.job);
            let reserviert = haushalt.bilanz();
            let laufend_live = haushalt
                .anmelden(mit_absicht(Jobklasse::HoerbaresVorladen, 3))
                .unwrap();
            let laufend_analyse = haushalt
                .anmelden(mit_absicht(Jobklasse::Analyse, 3))
                .unwrap();
            assert_eq!(laufend_live.verbraucher, laufend_analyse.verbraucher);
            assert_eq!(haushalt.bilanz(), reserviert);
            assert!(
                !lauf.soll_abbrechen(),
                "Der gleiche laufende Produzent bleibt"
            );
            drop(lauf);
            assert_eq!(haushalt.bilanz().offen, 0);
        }
    }

    #[test]
    fn letzte_absicht_storniert_altarbeit_kooperativ_und_ist_idempotent() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let mit_generation = |generation, n| Bedarf {
            absicht: Some(Absicht {
                bereich: "deck-c-laden".into(),
                generation,
            }),
            ..quelle(Jobklasse::HoerbaresVorladen, key(n))
        };
        let alt = haushalt.anmelden(mit_generation(1, 1)).unwrap();
        let alt_lauf = gestartet(&haushalt);
        assert_eq!(alt_lauf.id(), alt.job);
        let neu = haushalt.anmelden(mit_generation(2, 2)).unwrap();
        assert!(
            alt_lauf.soll_abbrechen(),
            "die neue Absicht storniert die alte Arbeit kooperativ"
        );
        assert_eq!(
            haushalt.anmelden(mit_generation(1, 1)).unwrap_err(),
            Ablehnung::UeberholteAbsicht
        );
        let wiederholt = haushalt.anmelden(mit_generation(2, 2)).unwrap();
        assert_eq!(wiederholt.verbraucher, neu.verbraucher);
        assert!(
            matches!(haushalt.naechster(), Startentscheidung::Blockiert),
            "das Klassenlimit laesst die neue Arbeit erst nach dem alten Lauf zu"
        );
        drop(alt_lauf);
        assert_eq!(gestartet(&haushalt).id(), neu.job);
    }

    #[test]
    fn neuere_absicht_nutzt_identischen_laufenden_produzenten_weiter() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let mit_generation = |generation, n| Bedarf {
            absicht: Some(Absicht {
                bereich: "deck-d-laden".into(),
                generation,
            }),
            ..quelle(Jobklasse::HoerbaresVorladen, key(n))
        };
        let alt = haushalt.anmelden(mit_generation(1, 7)).unwrap();
        let lauf = gestartet(&haushalt);
        let neu = haushalt.anmelden(mit_generation(2, 7)).unwrap();
        assert_eq!(neu.job, alt.job);
        assert_eq!(neu.verbraucher, alt.verbraucher);
        assert!(!lauf.soll_abbrechen());
        assert_eq!(
            haushalt.anmelden(mit_generation(2, 8)).unwrap_err(),
            Ablehnung::UnvereinbarerGeteilterBedarf
        );
        drop(lauf);
    }

    #[test]
    fn abbruch_und_fehler_geben_reservierungen_erst_beim_workerende_frei() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let anmeldung = haushalt
            .anmelden(quelle(Jobklasse::HoerbaresVorladen, key(1)))
            .unwrap();
        let lauf = gestartet(&haushalt);
        assert_eq!(
            haushalt.verbraucher_abbrechen(anmeldung.verbraucher),
            Abbruch::ImWorkerAngefordert
        );
        assert_eq!(haushalt.bilanz().bytes_belegt, 40);
        assert!(lauf.soll_abbrechen());
        drop(lauf);
        assert_eq!(haushalt.bilanz().bytes_belegt, 0);

        haushalt
            .anmelden(quelle(Jobklasse::HoerbaresVorladen, key(2)))
            .unwrap();
        assert!(matches!(
            gestartet(&haushalt).abschliessen(31),
            Err(Ablehnung::ErgebnisGroesserAlsReserviert)
        ));
        assert_eq!(haushalt.bilanz().bytes_belegt, 0);
    }

    #[test]
    fn cache_verdraengt_lru_aber_keine_aktiven_leihen() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let cache = haushalt.cache();
        let a_key = key(1);
        let b_key = key(2);
        let c_key = key(3);
        let a = cache
            .einsetzen(produziere(&haushalt, a_key.clone()))
            .unwrap();
        drop(a);
        let b = cache
            .einsetzen(produziere(&haushalt, b_key.clone()))
            .unwrap();
        drop(b);
        drop(cache.holen::<Vec<u8>>(&a_key).unwrap());

        let c = cache
            .einsetzen(produziere(&haushalt, c_key.clone()))
            .unwrap();
        assert!(cache.holen::<Vec<u8>>(&b_key).is_none(), "B war LRU");
        let a_pin = cache.holen::<Vec<u8>>(&a_key).unwrap();
        assert_eq!(cache.bilanz().gepinnt, 2, "A und C sind ausgeliehen");

        let d = produziere(&haushalt, key(4));
        let fehler = cache.einsetzen(d).unwrap_err();
        assert_eq!(fehler.grund, CacheAblehnung::VollGepinnt);
        drop(fehler.ergebnis);
        drop(a_pin);
        drop(c);
        assert_eq!(cache.unbenutzte_entfernen(), 2);
        assert_eq!(haushalt.bilanz().bytes_belegt, 0);
    }

    #[test]
    fn vergessen_nimmt_nur_was_niemand_mehr_ausleiht() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let cache = haushalt.cache();
        let a = cache.einsetzen(produziere(&haushalt, key(1))).unwrap();
        drop(cache.einsetzen(produziere(&haushalt, key(2))).unwrap());
        assert!(!cache.vergessen(&key(1)), "ausgeliehen");
        assert_eq!(cache.bilanz().eintraege, 2);
        drop(a);
        assert!(cache.vergessen(&key(1)));
        assert!(cache.vergessen(&key(1)), "schon weg");
        assert!(cache.holen::<Vec<u8>>(&key(2)).is_some());
        assert!(cache.vergessen(&key(2)));
        assert_eq!(
            (cache.bilanz().bytes, haushalt.bilanz().bytes_belegt),
            (0, 0)
        );
    }

    #[test]
    fn fehlgeschlagene_cacheaufnahme_verdraengt_keine_bestehenden_daten() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let cache = haushalt.cache();
        let a_key = key(11);
        let b_key = key(12);
        let a_pin = cache
            .einsetzen(produziere(&haushalt, a_key.clone()))
            .unwrap();
        let b = cache
            .einsetzen(produziere(&haushalt, b_key.clone()))
            .unwrap();
        drop(b);

        let c = produziere_mit_groesse(&haushalt, key(13), 60);
        let fehler = cache.einsetzen(c).unwrap_err();
        assert_eq!(fehler.grund, CacheAblehnung::VollGepinnt);
        assert!(cache.holen::<Vec<u8>>(&b_key).is_some());

        drop(fehler.ergebnis);
        drop(a_pin);
        assert_eq!(cache.unbenutzte_entfernen(), 2);
        assert_eq!(haushalt.bilanz().bytes_belegt, 0);
    }

    #[test]
    fn sechzehn_parallele_anfragen_bauen_genau_einen_quellenjob() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let start = Arc::new(Barrier::new(16));
        let haende: Vec<_> = (0..16)
            .map(|_| {
                let haushalt = haushalt.clone();
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    start.wait();
                    haushalt
                        .anmelden(quelle(Jobklasse::HoerbaresVorladen, key(9)))
                        .unwrap()
                })
            })
            .collect();
        let anmeldungen: Vec<_> = haende.into_iter().map(|h| h.join().unwrap()).collect();
        assert!(anmeldungen.iter().all(|a| a.job == anmeldungen[0].job));
        assert_eq!(haushalt.bilanz().offen, 1);
        assert_eq!(haushalt.bilanz().verbraucher, 16);
        for anmeldung in &anmeldungen[..15] {
            assert_eq!(
                haushalt.verbraucher_abbrechen(anmeldung.verbraucher),
                Abbruch::GeteilterAuftragBleibt
            );
        }
        assert_eq!(
            haushalt.verbraucher_abbrechen(anmeldungen[15].verbraucher),
            Abbruch::WartendEntfernt
        );
        assert_eq!(haushalt.bilanz().offen, 0);
    }

    #[test]
    fn zwanzig_ladezyklen_und_sechzehn_leihen_hinterlassen_keine_bytes() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let cache = haushalt.cache();
        for n in 0..20 {
            let schluessel = key(n);
            let original = cache
                .einsetzen(produziere(&haushalt, schluessel.clone()))
                .unwrap();
            let leihen: Vec<_> = (0..15)
                .map(|_| cache.holen::<Vec<u8>>(&schluessel).unwrap())
                .collect();
            assert_eq!(haushalt.bilanz().bytes_resident, 30);
            assert_eq!(cache.unbenutzte_entfernen(), 0);
            drop(leihen);
            drop(original);
            assert_eq!(cache.unbenutzte_entfernen(), 1);
            assert_eq!(haushalt.bilanz().bytes_belegt, 0);
        }
    }

    #[test]
    fn echtzeitleihe_haelt_cacheanker_bis_der_typisierte_wert_frei_ist() {
        struct Dropzaehler(Arc<AtomicUsize>);

        impl Drop for Dropzaehler {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let cache = haushalt.cache();
        let schluessel = key(77);
        haushalt
            .anmelden(quelle(Jobklasse::HoerbaresVorladen, schluessel))
            .unwrap();
        let abschluss = gestartet(&haushalt).abschliessen(30).unwrap();
        let drops = Arc::new(AtomicUsize::new(0));
        let leihe = cache
            .einsetzen(abschluss.mit_wert(Dropzaehler(Arc::clone(&drops))).unwrap())
            .unwrap();

        // Gezaehlt wird mit einem schwachen Verweis, der selbst kein Halter ist: Vor der Freigabe halten
        // den Wert zwei - der Cacheeintrag (`Resident::wert`) und die Leihe (`wert`); nach `wert` nur
        // noch der Cacheeintrag. Stuende `wert` hinter `resident` (oder der zweite Haken vor `wert`),
        // saehe der zweite Haken noch zwei Halter statt einen.
        let beobachter = Arc::downgrade(&leihe.geteilter_wert());
        assert_eq!(
            beobachter.strong_count(),
            2,
            "Vorbedingung: Cacheeintrag und Leihe halten den Wert"
        );

        // Der Haken simuliert exakt eine Cachebereinigung zwischen den zwei
        // Referenzfreigaben des Audiothreads. Solange der Resident-Anker noch lebt, darf
        // der Cache den grossen Wert nicht herausnehmen koennen.
        let cache_im_haken = cache.clone();
        let drops_vor_wert = Arc::clone(&drops);
        let drops_im_haken = Arc::clone(&drops);
        let (beobachter_vor, beobachter_zwischen) = (beobachter.clone(), beobachter.clone());
        leihe.referenzen_freigeben(
            move || {
                assert_eq!(
                    beobachter_vor.strong_count(),
                    2,
                    "vor der Freigabe von `wert` halten Cacheeintrag und Leihe den Wert"
                );
                assert_eq!(drops_vor_wert.load(Ordering::SeqCst), 0);
            },
            move || {
                assert_eq!(
                    beobachter_zwischen.strong_count(),
                    1,
                    "`wert` muss VOR dem Haken gefallen sein: Nur der Cacheeintrag haelt den Wert noch"
                );
                assert_eq!(cache_im_haken.unbenutzte_entfernen(), 0);
                assert_eq!(drops_im_haken.load(Ordering::SeqCst), 0);
            },
        );
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert_eq!(
            beobachter.strong_count(),
            1,
            "nach der Freigabe der Leihe haelt nur der Cacheeintrag den Wert"
        );

        assert_eq!(cache.unbenutzte_entfernen(), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(
            beobachter.strong_count(),
            0,
            "der Wert ist mit dem Eintrag gefallen"
        );
        assert_eq!(haushalt.bilanz().bytes_belegt, 0);
    }

    /// Solange eine Kopie lebt, bleibt der Eintrag gepinnt; erst die letzte gibt ihn
    /// frei.
    #[test]
    fn eine_geklonte_leihe_laesst_jeden_anker_genau_einmal_los() {
        struct Dropzaehler(Arc<AtomicUsize>);

        impl Drop for Dropzaehler {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let cache = haushalt.cache();
        haushalt
            .anmelden(quelle(Jobklasse::HoerbaresVorladen, key(78)))
            .unwrap();
        let abschluss = gestartet(&haushalt).abschliessen(30).unwrap();
        let drops = Arc::new(AtomicUsize::new(0));
        let leihe = cache
            .einsetzen(abschluss.mit_wert(Dropzaehler(Arc::clone(&drops))).unwrap())
            .unwrap();
        let kopie = leihe.clone();
        assert_eq!(kopie.bytes(), leihe.bytes());
        assert_eq!(kopie.schluessel(), leihe.schluessel());

        drop(leihe);
        assert_eq!(
            cache.unbenutzte_entfernen(),
            0,
            "die Kopie haelt den Eintrag gepinnt"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(kopie);
        assert_eq!(cache.unbenutzte_entfernen(), 1);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "der Wert faellt genau einmal"
        );
        assert_eq!(haushalt.bilanz().bytes_belegt, 0);
    }

    #[test]
    fn speicherschonendes_profil_reserviert_livekapazitaet_und_erfordert_streaming() {
        let g = Grenzen::speicherschonend();
        assert!(g.pruefen().is_ok());
        assert_eq!(g.bytes_gesamt, 512 * MIB);
        assert_eq!(g.bytes_je_job, 192 * MIB);
        assert_eq!(g.cache_bytes, 256 * MIB);
        assert!(g.reserve_cpu_live > 0 && g.reserve_io_live > 0);
        assert!(!g.kalibriert_b);
    }

    #[test]
    fn fuehrende_mittlere_und_letzte_decoderluecke_bleiben_zeitgerecht() {
        let mut pcm = ZeitgerechterStereoPuffer::neu(Vec::with_capacity(20), 10, 20, 20);

        assert!(!pcm.decoderluecke(8, 12));
        assert!(!pcm.frame(12, 0.12, -0.12));
        assert!(!pcm.frame(13, 0.13, -0.13));
        assert!(!pcm.decoderluecke(14, 16));
        assert!(!pcm.frame(16, 0.16, -0.16));
        assert!(
            pcm.decoderluecke(17, 20),
            "die bekannte Dauer des letzten Fehlerpakets schliesst das Fenster"
        );

        assert_eq!(
            pcm.in_pcm(),
            vec![
                0.0, 0.0, 0.0, 0.0, // fuehrende Frames 10, 11
                0.12, -0.12, 0.13, -0.13, // dekodierte Frames 12, 13
                0.0, 0.0, 0.0, 0.0, // mittlere Frames 14, 15
                0.16, -0.16, // dekodierter Frame 16
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, // letzte Frames 17..19
            ]
        );
    }

    #[test]
    fn ueberlappung_wird_verworfen_und_halboffene_fenstergrenze_eingehalten() {
        let mut pcm = ZeitgerechterStereoPuffer::neu(Vec::with_capacity(10), 10, 15, 10);
        assert!(!pcm.frame(10, 1.0, -1.0));
        assert!(!pcm.frame(10, 9.0, 9.0));
        assert!(!pcm.decoderluecke(8, 10));
        assert!(!pcm.decoderluecke(9, 12));
        assert!(!pcm.frame(12, 0.25, -0.25));
        assert!(pcm.frame(15, 7.0, 7.0));

        assert_eq!(
            pcm.in_pcm(),
            vec![1.0, -1.0, 0.0, 0.0, 0.25, -0.25, 0.0, 0.0, 0.0, 0.0],
            "Frame 10 bleibt einmalig; Frame 15 liegt ausserhalb [10, 15)"
        );
    }

    fn summe_warteklassen(h: &Hoerbarzaehler) -> u64 {
        h.warte_klassen.iter().sum()
    }

    /// Die drei nicht interaktiven Klassen, die die Produktion hat (Export, Analyse, Welle), halten die ganze Quote;
    /// ein vierter nicht hörbarer Auftrag wartet, ein hörbarer startet - in der Reserve, und so steht es im Zähler.
    /// Rot mit `HADES_MUTANT=live_reserve_aus`: Dann nimmt der vierte die Reserve, und der hörbare wartet.
    #[test]
    fn hoerbarer_start_in_der_reserve_wird_gezaehlt() {
        let haushalt = Haushalt::neu(Grenzen::speicherschonend()).unwrap();
        let mut laeufe = Vec::new();
        for klasse in [
            Jobklasse::Export,
            Jobklasse::Analyse,
            Jobklasse::SichtbareWelle,
        ] {
            haushalt.anmelden(arbeit(klasse)).unwrap();
            laeufe.push(gestartet(&haushalt));
        }
        let bild = haushalt.reservebild();
        assert_eq!(
            (bild.cpu_nicht_interaktiv, bild.quote_nicht_interaktiv),
            (3, 3),
            "drei nicht hoerbare Auftraege halten die ganze Quote"
        );
        assert_eq!(bild.hoerbar, Hoerbarzaehler::default());

        haushalt.anmelden(arbeit(Jobklasse::Modell)).unwrap();
        assert!(
            matches!(haushalt.naechster(), Startentscheidung::Blockiert),
            "der vierte nicht hoerbare Auftrag darf die Reserve nicht nehmen"
        );
        let hoerbar = haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        let live = gestartet(&haushalt);
        assert_eq!(
            live.id(),
            hoerbar.job,
            "der hoerbare startet in der Reserve"
        );
        let (bilanz, bild) = haushalt.bilanz_und_reserve();
        assert_eq!(bilanz.cpu_belegt, 4);
        assert_eq!(bild.cpu_nicht_interaktiv, 3);
        assert_eq!(bild.hoerbar.gestartet, 1);
        assert_eq!(bild.hoerbar.in_reserve, 1, "Start in der Reserve gezaehlt");
        assert_eq!(
            summe_warteklassen(&bild.hoerbar),
            1,
            "eine Wartezeit je Start"
        );

        // Kontrolle: Haelt die nicht hoerbare Arbeit ihre Quote nicht, zaehlt ein hoerbarer Start nicht als Reserve.
        drop(live);
        drop(laeufe);
        let ruhig = Haushalt::neu(Grenzen::speicherschonend()).unwrap();
        ruhig.anmelden(arbeit(Jobklasse::Export)).unwrap();
        let export = gestartet(&ruhig);
        ruhig
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        let live = gestartet(&ruhig);
        let bild = ruhig.reservebild();
        assert_eq!(bild.cpu_nicht_interaktiv, 1);
        assert_eq!((bild.hoerbar.gestartet, bild.hoerbar.in_reserve), (1, 0));
        drop((export, live));
        assert_eq!(ruhig.reservebild().cpu_nicht_interaktiv, 0);
        assert_eq!(
            ruhig.reservebild().hoerbar.gestartet,
            1,
            "Zaehler sind monoton, das Ende eines Auftrags nimmt nichts zurueck"
        );
    }

    /// Die Wartezeit eines hörbaren Auftrags beginnt mit seiner Anmeldung und endet mit seinem Start; sie landet in
    /// der Klasse ihrer Dauer. Ein Auftrag, der wartet, weil das Klassenlimit voll ist, wartet mindestens so lange,
    /// wie der laufende ihn blockiert.
    #[test]
    fn wartezeit_hoerbarer_auftraege_landet_in_ihrer_klasse() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        let erster = gestartet(&haushalt);
        haushalt
            .anmelden(arbeit(Jobklasse::HoerbaresVorladen))
            .unwrap();
        assert!(
            matches!(haushalt.naechster(), Startentscheidung::Blockiert),
            "Klassenlimit hoerbar laufend 1"
        );
        std::thread::sleep(std::time::Duration::from_millis(9));
        drop(erster);
        let zweiter = gestartet(&haushalt);
        let h = haushalt.reservebild().hoerbar;
        assert_eq!(h.gestartet, 2);
        assert_eq!(summe_warteklassen(&h), 2);
        // 9 ms Schlaf: mindestens die Klasse "unter 16 ms" (Index 6, Grenze 8 ms ueberschritten). Nur nach unten
        // geprueft - ein belasteter Rechner darf den ersten Start verzoegern, den Schlaf verkuerzt er nie.
        let ab_8ms: u64 = h.warte_klassen[6..].iter().sum();
        assert!(ab_8ms >= 1, "der zweite wartete mindestens 8 ms: {h:?}");
        drop(zweiter);
    }

    /// Die Klassengrenzen ohne Uhr: Jede Dauer landet in der Klasse unter ihrer Grenze, ab 256 ms in der letzten, und
    /// ein Start ohne bekannten Beginn zaehlt als Start, aber in keiner Klasse.
    #[test]
    fn wartezeitklassen_folgen_ihren_grenzen() {
        let us = std::time::Duration::from_micros;
        let mut h = Hoerbarzaehler::default();
        for (dauer, klasse) in [
            (us(0), 0),
            (us(249), 0),
            (us(250), 1),
            (us(1_000), 3),
            (us(7_999), 5),
            (us(255_999), 10),
            (us(256_000), 11),
            (us(9_000_000), 11),
        ] {
            let vorher = h.warte_klassen[klasse];
            h.zaehle_start(false, Some(dauer));
            assert_eq!(
                h.warte_klassen[klasse],
                vorher + 1,
                "{dauer:?} gehoert in Klasse {klasse}"
            );
        }
        h.zaehle_start(true, None);
        assert_eq!((h.gestartet, h.in_reserve), (9, 1));
        assert_eq!(
            summe_warteklassen(&h),
            8,
            "ohne Beginn keine erfundene Wartezeit"
        );
    }

    /// Tritt ein hörbarer Verbraucher einem wartenden nicht hörbaren Auftrag bei, wird der Auftrag hörbar - und
    /// sein Start zählt als hörbarer Start mit einer Wartezeit ab dem Beitritt.
    #[test]
    fn beitritt_eines_hoerbaren_verbrauchers_zaehlt_den_start_als_hoerbar() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        // Die eine nicht interaktive Einheit (2 minus 1 Reserve) ist belegt; die wartende Analyse kommt nicht dran.
        haushalt.anmelden(arbeit(Jobklasse::Export)).unwrap();
        let export = gestartet(&haushalt);
        haushalt
            .anmelden(quelle(Jobklasse::Analyse, key(708)))
            .unwrap();
        assert!(matches!(haushalt.naechster(), Startentscheidung::Blockiert));
        let beitritt = haushalt
            .anmelden(quelle(Jobklasse::HoerbaresVorladen, key(708)))
            .unwrap();
        assert!(beitritt.geteilter_produzent);
        let lauf = gestartet(&haushalt);
        assert_eq!(
            lauf.id(),
            beitritt.job,
            "hochgestuft und in der Reserve gestartet"
        );
        let h = haushalt.reservebild().hoerbar;
        assert_eq!((h.gestartet, h.in_reserve), (1, 1));
        assert_eq!(
            summe_warteklassen(&h),
            1,
            "die Wartezeit des Beitritts ist bekannt"
        );
        drop((export, lauf));
    }

    /// Warteschlange, Arbeitsraum, Ergebnispuffer, gepinnte Bloecke und Einzelauftrag stehen getrennt je Klasse, jeder
    /// Posten mit Spitze; die Spitze von `gesamt` ist die der Summe. Die Summe des Arbeitsraums ist die Differenz
    /// `bytes_belegt - bytes_resident`, und keine Spitze liegt ueber ihrer deklarierten Grenze.
    #[test]
    fn getrennte_bilanz_je_klasse_mit_spitzen() {
        let grenzen = kleine_grenzen();
        let haushalt = Haushalt::neu(grenzen).unwrap();
        let cache = haushalt.cache();
        let hoerbar = Jobklasse::HoerbaresVorladen.index();
        let analyse = Jobklasse::Analyse.index();
        let summe_stimmt = |b: &Bilanz| {
            assert_eq!(
                b.getrennt.gesamt.arbeit_bytes.jetzt,
                b.bytes_belegt - b.bytes_resident,
                "Arbeitsraum = belegt - resident"
            );
            assert_eq!(b.getrennt.gesamt.ergebnis_bytes.jetzt, b.bytes_resident);
        };

        haushalt
            .anmelden(quelle(Jobklasse::HoerbaresVorladen, key(1)))
            .unwrap();
        let mut gross = arbeit(Jobklasse::Analyse);
        gross.bytes_spitze = 60;
        haushalt.anmelden(gross).unwrap();
        let b = haushalt.bilanz();
        assert_eq!(b.getrennt.je_klasse[hoerbar].wartend.jetzt, 1);
        assert_eq!(b.getrennt.je_klasse[hoerbar].wartend_bytes.jetzt, 40);
        assert_eq!(b.getrennt.je_klasse[analyse].wartend_bytes.jetzt, 60);
        assert_eq!(b.getrennt.gesamt.wartend.jetzt, 2);
        assert_eq!(b.getrennt.gesamt.wartend_bytes.jetzt, 100);
        summe_stimmt(&b);

        let live = gestartet(&haushalt);
        assert!(
            matches!(haushalt.naechster(), Startentscheidung::Blockiert),
            "die Analyse wartet, die eine nicht interaktive Einheit haelt der Hoerbare"
        );
        let b = haushalt.bilanz();
        let k = b.getrennt.je_klasse[hoerbar];
        assert_eq!((k.laufend.jetzt, k.arbeit_bytes.jetzt), (1, 40));
        assert_eq!(
            k.wartend,
            Posten {
                jetzt: 0,
                spitze: 1
            }
        );
        summe_stimmt(&b);

        let leihe = cache
            .einsetzen(
                live.abschliessen(30)
                    .unwrap()
                    .mit_wert(vec![1_u8; 30])
                    .unwrap(),
            )
            .unwrap();
        let b = haushalt.bilanz();
        let k = b.getrennt.je_klasse[hoerbar];
        assert_eq!(k.ergebnis_bytes.jetzt, 30);
        assert_eq!(
            k.arbeit_bytes,
            Posten {
                jetzt: 0,
                spitze: 40
            }
        );
        summe_stimmt(&b);
        assert_eq!(
            cache.bilanz().gepinnt_bytes.je_klasse[hoerbar],
            Posten {
                jetzt: 30,
                spitze: 30
            },
            "die Leihe pinnt das Ergebnis in der Klasse, die es erzeugte"
        );

        let lauf = gestartet(&haushalt);
        let b = haushalt.bilanz();
        assert_eq!(b.getrennt.je_klasse[analyse].auftrag_bytes.jetzt, 60);
        assert_eq!(b.getrennt.gesamt.arbeit_bytes.jetzt, 60);
        summe_stimmt(&b);
        drop(lauf);
        drop(leihe);
        assert_eq!(
            cache.bilanz().gepinnt_bytes.gesamt,
            Posten {
                jetzt: 0,
                spitze: 30
            }
        );
        assert_eq!(cache.unbenutzte_entfernen(), 1);

        let ende = haushalt.bilanz();
        assert_eq!(ende.bytes_belegt, 0);
        let g = ende.getrennt.gesamt;
        assert_eq!(
            (
                g.wartend.jetzt,
                g.laufend.jetzt,
                g.arbeit_bytes.jetzt,
                g.ergebnis_bytes.jetzt
            ),
            (0, 0, 0, 0),
            "alle Wege kehren zur Ausgangsbelegung zurueck"
        );
        assert_eq!(
            (
                g.wartend.spitze,
                g.laufend.spitze,
                g.arbeit_bytes.spitze,
                g.ergebnis_bytes.spitze,
                g.auftrag_bytes.spitze
            ),
            (2, 1, 60, 30, 60)
        );
        assert_eq!(
            ende.getrennt.je_klasse[hoerbar].laufend.spitze
                + ende.getrennt.je_klasse[analyse].laufend.spitze,
            2,
            "gesamt ist die Spitze der Summe (1), nicht die Summe der Spitzen (2)"
        );
        // Keine Spitze ueber ihrer deklarierten Grenze.
        assert!(g.arbeit_bytes.spitze + g.ergebnis_bytes.spitze <= grenzen.bytes_gesamt);
        for klasse in Jobklasse::NACH_RANG {
            let k = ende.getrennt.je_klasse[klasse.index()];
            let limit = grenzen.klassen.fuer(klasse);
            assert!(k.laufend.spitze <= limit.laufend as u64, "{klasse:?}");
            assert!(k.auftrag_bytes.spitze <= grenzen.bytes_je_job, "{klasse:?}");
        }
    }

    /// Rot mit `HADES_MUTANT=bilanz_ohne_buchung`.
    #[test]
    fn spitze_sieht_den_zustand_zwischen_zwei_berichten() {
        let haushalt = Haushalt::neu(kleine_grenzen()).unwrap();
        let a = haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
        let b = haushalt.anmelden(arbeit(Jobklasse::Analyse)).unwrap();
        assert_eq!(
            haushalt.verbraucher_abbrechen(a.verbraucher),
            Abbruch::WartendEntfernt
        );
        assert_eq!(
            haushalt.verbraucher_abbrechen(b.verbraucher),
            Abbruch::WartendEntfernt
        );
        let bilanz = haushalt.bilanz();
        let analyse = bilanz.getrennt.je_klasse[Jobklasse::Analyse.index()];
        assert_eq!(
            analyse.wartend,
            Posten {
                jetzt: 0,
                spitze: 2
            }
        );
        assert_eq!(
            analyse.wartend_bytes,
            Posten {
                jetzt: 0,
                spitze: 80
            }
        );
        assert!(analyse.wartend.spitze <= kleine_grenzen().klassen.analyse.offen as u64);
        assert_eq!(
            bilanz.getrennt.je_klasse[Jobklasse::Export.index()],
            Klassenbuch::default(),
            "eine Klasse ohne Auftrag bleibt leer"
        );
        // Stelle und Drahtname gehoeren zusammen: Die Reihenfolge von `NACH_RANG` ist die der Stellen.
        for (i, klasse) in Jobklasse::NACH_RANG.iter().enumerate() {
            assert_eq!(klasse.index(), i);
        }
        assert_eq!(
            Jobklasse::HoerbaresVorladen.drahtname(),
            "hoerbaresVorladen"
        );
        for (i, art) in Ressourcenart::ALLE.iter().enumerate() {
            assert_eq!(art.index(), i, "{}", art.drahtname());
        }
    }
}
