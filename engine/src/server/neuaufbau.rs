//! Der Stream baut sich selbst neu auf.
//!
//! Steuer-Pfad, ausschliesslich. Hier wird nichts im Audio-Thread
//! entschieden und nichts in ihm gewartet: Der Echtzeitkontext setzt eine Zahl
//! (`Telemetrie::neuaufbau_grund`), und dieser Wächter liest sie alle 250 ms und
//! handelt. Der Aufbau selbst läuft über denselben Weg wie der Gerätewechsel von
//! Hand — auf einem frischen `std::thread` statt im `spawn_blocking`-Pool; die
//! Begründung steht bei [`super::geraetewechsel`].

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tracing::{info, warn};

use super::state::AppState;
use crate::audio::neuaufbaugrund;

/// Wie oft nachgesehen wird, ob ein Grund vorliegt.
///
/// Dieselben 250 ms wie der Wachhund im Audio-Thread. Schneller bringt nichts: Der
/// Grund entsteht dort und wird von dort nur weitergereicht.
const TAKT: Duration = Duration::from_millis(250);

/// Die erste Wartezeit vor dem ersten Versuch.
const ERSTE_WARTEZEIT: Duration = Duration::from_secs(1);

/// Wie lange ein Stream stehen muss, damit er als geheilt gilt.
///
/// Die Grenze muss auch gegen ein flatterndes Gerät schützen: Eines, das im
/// Sekundentakt kommt und geht, löste sonst im Sekundentakt einen vollständigen
/// Stream-Neuaufbau aus.
///
/// Eine Minute und nicht dreissig Sekunden: Dreissig ist die längste Wartezeit der
/// Folge selbst.
const STABIL: Duration = Duration::from_secs(60);

/// Die Obergrenze der Rückfallgrenze.
const MAX_WARTEZEIT: Duration = Duration::from_secs(30);

/// `stufe` ist, wie weit die Folge vorgerueckt ist: gescheiterte Aufbauten
/// und zu kurz gebliebene Erfolge. Vor dem ersten Versuch also null.
///
/// Die Folge ist 1, 2, 4, 8, 16, 30, 30, …
pub(crate) fn wartezeit(stufe: u32) -> Duration {
    let sekunden = 1u64
        .checked_shl(stufe)
        .unwrap_or(u64::MAX)
        .min(MAX_WARTEZEIT.as_secs());
    Duration::from_secs(sekunden.max(ERSTE_WARTEZEIT.as_secs()))
}

/// Wie viele Fehlversuche dem Wunschgerät zustehen, bevor der nächste Versuch dem
/// Standardgerät gilt.
///
/// Der Weg geht über die Endpunkt-ID, und eine fehlende ID ist dort ein Fehler
/// (`audio::waehle_geraet_mit_id`). Ohne Ausweg hörte darum, wer seinen Kopfhörer
/// abzieht, nichts, bis er ihn wieder ansteckt.
pub(crate) const GEDULD: u32 = 3;

/// Was vor dem Versuch auf dieser Stufe zu warten ist.
///
/// Wie [`wartezeit`], nur vor dem ersten Versuch mit dem Standardgerät kurz:
/// Das hat in diesem Ausfall noch niemand probiert, und acht Sekunden Stille mehr
/// bringen das Wunschgerät nicht zurück. Nach 1 + 2 + 4 + 1 Sekunden ist der Ton
/// damit wieder da.
pub(crate) fn wartezeit_vor(stufe: u32, hat_wunsch: bool) -> Duration {
    if hat_wunsch && stufe == GEDULD {
        ERSTE_WARTEZEIT
    } else {
        wartezeit(stufe)
    }
}

/// Woran ein Aufbauversuch gescheitert ist — so weit, wie es die Meldung
/// hergibt.
///
/// Aus dem Text und nicht aus einem Typ. Der Weg vom Treiber bis hierher führt
/// durch `cpal::BuildStreamError` → [`crate::audio::AudioFehler`] → `String` (so
/// verlangt es die Signatur von [`super::geraetewechsel::nach_ausfall`], die auch
/// der Oberfläche antwortet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fehlerart {
    /// `RPC_E_CHANGED_MODE` (0x80010106, `os error -2147417850`).
    Threadmodus,
    /// Das Gerät ist weg oder meldet sich als nicht verfügbar.
    GeraetWeg,
    /// Es gibt überhaupt kein Ausgabegerät mehr. Dann hilft der Ausweg auf
    /// das Standardgerät nicht — es gibt keins.
    KeinGeraet,
    /// Alles Übrige.
    Sonstiges,
}

impl Fehlerart {
    /// Ordnet eine Fehlermeldung ein.
    ///
    /// Die Zahl zuerst, der Satz danach. Windows liefert den Satz in der Sprache
    /// des Systems.
    pub(crate) fn aus_meldung(text: &str) -> Self {
        let klein = text.to_lowercase();
        if klein.contains("-2147417850")
            || klein.contains("0x80010106")
            || klein.contains("threadmodus")
            || klein.contains("change thread mode")
        {
            return Fehlerart::Threadmodus;
        }
        if klein.contains("kein standard-ausgabegerät")
            || klein.contains("kein standard-ausgabeger")
            || klein.contains("no default")
        {
            return Fehlerart::KeinGeraet;
        }
        if klein.contains("devicenotavailable")
            || klein.contains("device not available")
            || klein.contains("ausgabe-endpunkt ist nicht verfügbar")
            || klein.contains("gerät weg")
            || klein.contains("ger\u{e4}t weg")
        {
            return Fehlerart::GeraetWeg;
        }
        Fehlerart::Sonstiges
    }

    /// Das Wort fürs Protokoll.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Fehlerart::Threadmodus => "Threadmodus (RPC_E_CHANGED_MODE)",
            Fehlerart::GeraetWeg => "Gerät nicht verfügbar",
            Fehlerart::KeinGeraet => "gar kein Ausgabegerät",
            Fehlerart::Sonstiges => "sonstiger Fehler",
        }
    }
}

/// Welchem Gerät der nächste Versuch gilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ziel {
    /// Dem gespeicherten Wunschgerät.
    Wunsch,
    /// Dem Standardgerät des Systems.
    Standard,
}

/// Die ganze Entscheidung, als reine Funktion.
///
/// Drei Eingaben, kein Zustand, keine Uhr, kein Gerät — damit lässt sich die Folge
/// „das Gerät ist da und geht trotzdem nicht" durchspielen, ohne dass jemand am
/// Tisch sitzt und eine Karte abzieht.
///
/// - `versuche` ist die Stufe der Rückfallfolge, bevor dieser Versuch
///   gezählt wird (`Lage::stufe`, also die Zahl der bisherigen Fehlschläge).
pub(crate) fn naechstes_ziel(versuche: u32, wunsch: Option<&str>, art: Fehlerart) -> Ziel {
    // Ohne Wunsch gibt es nichts zu entscheiden: `audio::starte` nimmt dann
    // ohnehin das Standardgerät.
    let Some(_) = wunsch else {
        return Ziel::Standard;
    };
    // Gar kein Gerät heisst: auch kein Standardgerät. Auf etwas
    // auszuweichen, das es nicht gibt, wäre kein Ausweg, sondern derselbe
    // Fehler unter anderem Namen — und die Meldung im Protokoll würde ab da
    // das falsche Gerät nennen.
    if art == Fehlerart::KeinGeraet {
        return Ziel::Wunsch;
    }
    // Ob das Gerät abgezogen ist oder nur nicht aufgeht, ist hier gleich: Nach drei
    // Versuchen soll wieder etwas klingen. Der Wunsch bleibt gespeichert, und
    // [`Rueckkehr`] holt ihn zurück.
    if versuche >= GEDULD {
        return Ziel::Standard;
    }
    Ziel::Wunsch
}

/// In welchem COM-Apartment der aufrufende Thread steckt.
///
/// WASAPI hängt an der COM-Initialisierung des Threads, der es ruft. cpal 0.18.2
/// initialisiert je Thread als STA und schluckt dabei `RPC_E_CHANGED_MODE`.
///
/// Reiner Steuer-Pfad.
#[cfg(windows)]
pub(crate) fn com_apartment() -> &'static str {
    use windows::Win32::System::Com::{
        APTTYPE, APTTYPE_MAINSTA, APTTYPE_MTA, APTTYPE_NA, APTTYPE_STA, APTTYPEQUALIFIER,
        CoGetApartmentType,
    };

    let mut typ = APTTYPE::default();
    let mut qualifizierer = APTTYPEQUALIFIER::default();
    // SAFETY: Zwei Ausgabezeiger auf eigene Stack-Variablen, beide gültig für
    // die Dauer des Aufrufs. `ole32` schreibt nur dorthin und gibt nichts
    // zurück, was freigegeben werden müsste.
    let ergebnis = unsafe { CoGetApartmentType(&mut typ, &mut qualifizierer) };
    if ergebnis.is_err() {
        // `CO_E_NOTINITIALIZED` — der übliche Fall auf einem frischen Thread.
        return "nicht initialisiert";
    }
    if typ == APTTYPE_STA {
        "STA"
    } else if typ == APTTYPE_MTA {
        "MTA"
    } else if typ == APTTYPE_NA {
        "NA"
    } else if typ == APTTYPE_MAINSTA {
        "Haupt-STA"
    } else {
        "unbekannt"
    }
}

/// Ausserhalb von Windows gibt es kein COM — und keine Frage.
#[cfg(not(windows))]
pub(crate) fn com_apartment() -> &'static str {
    "kein COM (nicht Windows)"
}

/// Der Name des laufenden Threads, für das Protokoll.
pub(crate) fn threadname() -> String {
    std::thread::current()
        .name()
        .unwrap_or("namenlos")
        .to_string()
}

/// Steht dieser Gerätename gerade in der Ausgabeliste?
///
/// Eigener kurzlebiger Thread innerhalb von [`crate::audio::ausgabegeraete`],
/// deshalb hier über `spawn_blocking`: Der Aufruf joint, und das darf in einem
/// Tokio-Worker nicht unbemerkt geschehen.
///
/// Ist die Liste nicht lesbar, ist die Antwort `false` — dann bleibt der Ton, wo er
/// ist.
async fn ist_aufzaehlbar(name: &str, endpunkt: Option<&str>) -> bool {
    let gesucht = name.to_string();
    let endpunkt = endpunkt.map(str::to_string);
    tokio::task::spawn_blocking(move || match crate::audio::ausgabegeraete() {
        Ok(liste) => liste.iter().any(|g| match endpunkt.as_deref() {
            Some(id) => g.endpunkt_id.as_deref() == Some(id),
            None => g.name == gesucht,
        }),
        Err(e) => {
            warn!(fehler = %e, "Geräte nicht aufzählbar — der Ton bleibt vorerst auf dem Ersatzgerät");
            false
        }
    })
    .await
    .unwrap_or(false)
}

/// Was gerade los ist — der Zustandsautomat, ohne Uhr und ohne Gerät.
///
/// Getrennt vom Wächter, damit er prüfbar ist: Die Folge „weg → Neuaufbau →
/// zurück" und die Folge „weg → bleibt weg → wartet länger" lassen sich hier
/// durchspielen, ohne eine Soundkarte abzuziehen.
#[derive(Debug)]
pub(crate) struct Lage {
    /// Sie zählt nicht nur Fehlschläge. Ein Aufbau, der gelingt und eine
    /// Sekunde später wieder weg ist, hat den Ton genauso wenig
    /// wiederhergestellt wie einer, der gar nicht erst gelingt — er hat nur
    /// länger gebraucht, es zuzugeben. Beides rückt die Folge eine Stufe vor.
    stufe: u32,
    /// Ob gerade ein Ausfall behandelt wird.
    laeuft: bool,
    /// Der Grund des letzten Ausfalls — bleibt nach der Erholung stehen.
    letzter_grund: Option<&'static str>,
    /// Wann der Zustand zuletzt gewechselt hat.
    seit: Instant,
    /// `None`, solange dieser Lauf keines gewechselt hat.
    geraet: Option<String>,
    /// Das gewählte Gerät, solange es fehlt und ein anderes für es einspringt.
    wunsch_fehlt: Option<String>,
}

impl Default for Lage {
    fn default() -> Self {
        Self {
            stufe: 0,
            laeuft: false,
            letzter_grund: None,
            seit: Instant::now(),
            geraet: None,
            wunsch_fehlt: None,
        }
    }
}

impl Lage {
    /// Ein Gerät ist weg. Beginnt einen Ausfall, wenn keiner läuft.
    ///
    /// Läuft schon einer, wird nur der Grund fortgeschrieben: Zwei Ausfälle
    /// ineinander sind ein Ausfall, und der Zähler darf nicht zurückspringen —
    /// sonst versucht es der Wächter im Sekundentakt weiter, obwohl er längst
    /// bei dreissig sein müsste.
    pub(crate) fn verloren(&mut self, grund: &'static str) {
        self.verloren_nach(grund, self.seit.elapsed());
    }

    /// Wie [`Lage::verloren`], aber mit ausdrücklicher Standzeit — so lässt
    /// sich das Flattern prüfen, ohne eine Minute zu warten.
    fn verloren_nach(&mut self, grund: &'static str, stand: Duration) {
        // Wird vor dem Setzen gelesen: Der allererste Ausfall einer frisch gestarteten
        // Engine soll bei einer Sekunde beginnen, auch wenn sie erst zehn Sekunden läuft.
        let erster = self.letzter_grund.is_none();
        self.letzter_grund = Some(grund);
        if self.laeuft {
            return;
        }
        self.laeuft = true;
        // Ein zu kurzer Erfolg kostet eine Stufe.
        if erster || stand >= STABIL {
            self.stufe = 0;
        } else {
            self.stufe = self.stufe.saturating_add(1);
        }
        self.seit = Instant::now();
    }

    /// Ein Versuch ist gescheitert. Gibt die nächste Wartezeit zurück.
    pub(crate) fn gescheitert(&mut self) -> Duration {
        self.stufe = self.stufe.saturating_add(1);
        self.naechste_wartezeit()
    }

    /// Der Stream steht wieder.
    ///
    /// Die Stufe wird hier nicht genullt — erst der nächste Ausfall
    /// entscheidet darüber, und zwar danach, wie lange der Stream gestanden
    /// hat (siehe [`STABIL`]). Ein Erfolg, der eine Sekunde hält, ist kein
    /// Beweis für ein gesundes Gerät, sondern ein Symptom.
    pub(crate) fn gelungen(&mut self) {
        self.laeuft = false;
        self.seit = Instant::now();
    }

    /// Der Ton läuft jetzt auf `geraet`; `wunsch_fehlt` nennt das gewählte Gerät, für das es einspringt.
    pub(crate) fn steht_auf(&mut self, geraet: &str, wunsch_fehlt: Option<String>) {
        if self.laeuft {
            self.gelungen();
        } else {
            // Ein Wechsel ohne Ausfall ist kein Flattern. Wer den Kopfhörer eben wieder angesteckt hat und ihn gleich noch
            // einmal abzieht, soll nicht sechzehn Sekunden auf den Lautsprecher warten.
            self.stufe = 0;
        }
        self.geraet = Some(geraet.to_string());
        self.wunsch_fehlt = wunsch_fehlt;
    }

    pub(crate) fn naechste_wartezeit(&self) -> Duration {
        wartezeit(self.stufe)
    }

    /// Der Bericht für die Oberfläche.
    ///
    /// `versuche` ist die Stufe der Rückfallfolge: gescheiterte Aufbauten und zu
    /// kurz gebliebene Erfolge. Ob gerade gebaut wird, sagt `laeuft`; `letzterGrund`
    /// bleibt in jedem Fall lesbar.
    pub(crate) fn bericht(&self) -> super::protocol::NeuaufbauStatus {
        super::protocol::NeuaufbauStatus {
            versuche: self.stufe,
            laeuft: self.laeuft,
            letzter_grund: self.letzter_grund.map(str::to_string),
            seit_ms: self.seit.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
            geraet: self.geraet.clone(),
            wunsch_fehlt: self.wunsch_fehlt.clone(),
        }
    }
}

/// Jede wievielte Runde des Wächters nach dem fehlenden Wunschgerät sieht: alle zwei Sekunden.
const RUECKKEHR_TAKTE: u32 = 8;

/// So viele Blicke hintereinander müssen es zeigen, während nichts läuft, das ein Wechsel abrisse. Einer allein träfe die
/// Lücke zwischen Stopp und dem nächsten Start.
const RUECKKEHR_RUHE: u32 = 2;

/// So viele Blicke wird nach einem gescheiterten Wechsel ausgesetzt: eine halbe Minute. Der Ton läuft ja.
const RUECKKEHR_PAUSE: u32 = 15;

/// So viele Blicke liegen höchstens zwischen zwei Versuchen an einem Vorhörweg: zehn Minuten.
const BUSPAUSE_MAX: u32 = 20 * RUECKKEHR_PAUSE;

/// Der Weg vom Ersatzgerät zurück zum gewählten, ohne Uhr und ohne Gerät.
///
/// Jeder Neuaufbau schließt die Aufnahme und nimmt der Zeitlinie ihren Strom. Darum geht es nur zurück, wenn beides
/// ruht — sonst risse das Wiederanstecken ab, was gerade läuft.
#[derive(Debug, Default)]
pub(crate) struct Rueckkehr {
    ruhe: u32,
    pause: u32,
    neuer_standard: bool,
}

impl Rueckkehr {
    /// Ein Blick: `da` — das gewählte Gerät steht in der Liste; `belegt` — Aufnahme oder Zeitlinie läuft. Die Antwort
    /// heißt: jetzt zurück.
    pub(crate) fn blick(&mut self, da: bool, belegt: bool) -> bool {
        if self.pause > 0 {
            self.pause -= 1;
            return false;
        }
        if !da || belegt {
            self.ruhe = 0;
            return false;
        }
        self.ruhe += 1;
        self.ruhe >= RUECKKEHR_RUHE
    }

    /// Windows hat den Standard gewechselt, während das Ersatzgerät klingt.
    pub(crate) fn merke_neuen_standard(&mut self) {
        self.neuer_standard = true;
    }

    /// Das gewählte Gerät fehlt weiter, und es läuft nichts: Dann zieht der Ton auf den neuen Windows-Standard
    /// um, einmal je Wechsel. Ist das gewählte selbst der neue Standard, gilt [`Self::blick`].
    pub(crate) fn zieht_um(&mut self, da: bool, belegt: bool) -> bool {
        !da && !belegt && std::mem::take(&mut self.neuer_standard)
    }

    /// Der Wechsel zurück ist gescheitert.
    pub(crate) fn gescheitert(&mut self) {
        self.ruhe = 0;
        self.pause = RUECKKEHR_PAUSE;
    }
}

/// Die beiden Vorhörwege, während ihr Gerät fehlt.
#[derive(Debug, Default)]
struct Buswacht {
    vermisst: [bool; 2],
    in_der_liste: [bool; 2],
    pause: u32,
    rueckkehr: Rueckkehr,
}

impl Buswacht {
    /// Nimmt den Stand der laufenden Ausgabe auf, je Bus `(ausgefallen, steht, gewünscht)`. Ein Neuaufbau aus anderem
    /// Grund kann den Weg schon zurückgebracht haben; ein Bus, den niemand mehr will, fehlt nicht.
    fn lies(&mut self, busse: [(bool, bool, bool); 2]) -> bool {
        for (vermisst, (ausgefallen, steht, gewuenscht)) in self.vermisst.iter_mut().zip(busse) {
            *vermisst = gewuenscht && (ausgefallen || (*vermisst && !steht));
        }
        let fehlt = self.vermisst.contains(&true);
        if !fehlt {
            self.von_vorn();
            self.in_der_liste = [false; 2];
        }
        fehlt
    }

    /// Ein Blick in die Geräteliste; `da` je Bus. Die Antwort heißt: jetzt neu bauen.
    fn blick(&mut self, da: [bool; 2], belegt: bool) -> bool {
        if !belegt {
            if da
                .iter()
                .zip(self.in_der_liste)
                .any(|(da, war)| *da && !war)
            {
                self.von_vorn();
            }
            self.in_der_liste = da;
        }
        self.rueckkehr.blick(da.contains(&true), belegt)
    }

    /// Ein Versuch ist vorbei, gleich wie er ausging. Jeder baut die Anlage mit: Ein Wackelkontakt darf sie nicht im
    /// Sekundentakt umbauen, und ein Gerät, das ein anderes Programm festhält, nicht jede halbe Minute. Die Ruhe danach
    /// verdoppelt sich darum, bis der Weg steht oder das Gerät neu auftaucht.
    fn versucht(&mut self) {
        self.pause = (self.pause * 2).clamp(RUECKKEHR_PAUSE, BUSPAUSE_MAX);
        self.rueckkehr.gescheitert();
        self.rueckkehr.pause = self.pause;
    }

    /// Ab hier gilt wieder die kurze Pause.
    fn von_vorn(&mut self) {
        let laenger = self.pause.saturating_sub(RUECKKEHR_PAUSE);
        self.rueckkehr.pause = self.rueckkehr.pause.saturating_sub(laenger);
        self.pause = 0;
    }
}

/// Fehlt Kopfhörer oder Booth, läuft alles andere weiter. Erst wenn das Gerät wieder in der Liste steht und nichts läuft,
/// das ein Neuaufbau abrisse, geht es denselben Weg wie bei der Wahl von Hand.
async fn sieh_nach_den_bussen(state: &Arc<AppState>, wacht: &mut Buswacht) {
    let Some(staende) = state.audio().as_ref().map(|a| {
        [a.cue(), a.booth()].map(|b| {
            (
                b.stand.ausgefallen.load(Ordering::Acquire),
                b.geraet.is_some() && b.fehler.is_none(),
            )
        })
    }) else {
        return;
    };
    // Ohne Ausfall wird die Einstellungsdatei nicht alle zwei Sekunden gelesen.
    if !wacht.vermisst.contains(&true) && !staende.iter().any(|(weg, _)| *weg) {
        wacht.rueckkehr.blick(false, false);
        return;
    }
    let gespeichert = crate::einstellungen::lade();
    let wuensche = [
        (gespeichert.cue_geraet, gespeichert.cue_geraet_id),
        (gespeichert.booth_geraet, gespeichert.booth_geraet_id),
    ];
    let busse = std::array::from_fn(|i| (staende[i].0, staende[i].1, wuensche[i].0.is_some()));
    if !wacht.lies(busse) {
        wacht.rueckkehr.blick(false, false);
        return;
    }
    let belegt = belegt(state);
    let mut da = [false; 2];
    if !belegt {
        for (i, (name, endpunkt)) in wuensche.iter().enumerate() {
            if let Some(name) = name.as_deref().filter(|_| wacht.vermisst[i]) {
                da[i] = ist_aufzaehlbar(name, endpunkt.as_deref()).await;
            }
        }
    }
    if !wacht.blick(da, belegt) {
        return;
    }
    wacht.versucht();
    match super::geraetewechsel::wechsle(state, gespeichert.ausgabegeraet).await {
        Ok(g) => info!(
            cue = g.cue.name.as_deref().unwrap_or("aus"),
            booth = g.booth.name.as_deref().unwrap_or("aus"),
            "Vorhörweg wieder da — neu aufgebaut"
        ),
        Err(e) => {
            warn!(fehler = %e, "Das Gerät des Vorhörwegs ist wieder da, geht aber nicht auf — die Anlage läuft weiter")
        }
    }
}

/// Startet den Neuaufbau-Wächter als Hintergrundaufgabe.
///
/// Wie der Sync-Wächter hängt er an der Engine und nicht an einer Verbindung:
/// Ein Gerät, das um drei Uhr nachts verschwindet, während kein Fenster offen
/// ist, muss trotzdem zurückkommen.
pub fn starte_neuaufbau_waechter(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut takt = tokio::time::interval(TAKT);
        takt.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ersatz_seit_dem_start(&state);
        let mut rueckkehr = Rueckkehr::default();
        let mut busse = Buswacht::default();
        let mut runde = 0u32;
        loop {
            takt.tick().await;
            if let Some(grund) = hole_grund(&state) {
                let ersatz = state.neuaufbau_bericht().wunsch_fehlt.is_some();
                if !nur_neuer_standard(grund, ersatz) {
                    behandle(&state, grund).await;
                    rueckkehr = Rueckkehr::default();
                    continue;
                }
                rueckkehr.merke_neuen_standard();
                if let Some(a) = state.audio().as_ref() {
                    // Der Strom läuft weiter wie bestätigt. Bliebe die Marke gelöscht, hielte der Wachhund einen
                    // späteren Stillstand für schon gemeldet, und niemand baute neu.
                    a.telemetrie()
                        .format_bestaetigt
                        .store(true, Ordering::Release);
                }
                continue;
            }
            runde = runde.wrapping_add(1);
            if runde.is_multiple_of(RUECKKEHR_TAKTE) {
                sieh_nach_dem_wunsch(&state, &mut rueckkehr).await;
                sieh_nach_den_bussen(&state, &mut busse).await;
            }
        }
    });
}

/// Läuft etwas, das ein Neuaufbau abrisse? Die Schnittfläche zählt mit: Ihr Plan fällt mit dem alten Strom
/// (`AppState::tausche_audio`). Decks nicht, sie kommen samt Stelle und Lauf zurück.
fn belegt(state: &AppState) -> bool {
    state.zeitlinie_spielt()
        || state.aufnahme_am_ausgang()
        || state
            .audio()
            .as_ref()
            .is_some_and(|a| a.schnitt_stand.laeuft.load(Ordering::Relaxed))
}

/// Auf dem Ersatzgerät ist das kein Ausfall: Es klingt weiter. Über [`behandle`] hieße es sechzehn Sekunden lang
/// „Gerät weg“, und danach liefe der Kopfhörer als Ersatz für sich selbst. Zurück geht es darum allein über
/// [`sieh_nach_dem_wunsch`], sobald nichts läuft.
fn nur_neuer_standard(grund: u32, ersatz: bool) -> bool {
    grund == neuaufbaugrund::GERAET_GEWECHSELT && ersatz
}

/// Eine alte Einstellungsdatei nennt das Gerät nur beim Namen; dann ist schon der Start ausgewichen
/// (`audio::waehle_geraet`). Auch dieser Wunsch gehört gemeldet und zurückgeholt.
fn ersatz_seit_dem_start(state: &AppState) {
    let Some(geraet) = state
        .audio()
        .as_ref()
        .filter(|a| !a.wunsch_erfuellt())
        .map(|a| a.geraet().to_string())
    else {
        return;
    };
    if let Some(wunsch) = crate::einstellungen::lade().ausgabegeraet {
        state.neuaufbau_steht_auf(&geraet, Some(wunsch));
    }
}

/// Der Ton läuft auf einem Ersatzgerät: Ist das gewählte wieder da und läuft weder Aufnahme noch Zeitlinie, geht es über
/// denselben Weg zurück wie die Wahl von Hand. Der alte Strom klingt, bis der neue steht.
async fn sieh_nach_dem_wunsch(state: &Arc<AppState>, rueckkehr: &mut Rueckkehr) {
    if state.neuaufbau_bericht().wunsch_fehlt.is_none() {
        *rueckkehr = Rueckkehr::default();
        return;
    }
    let gespeichert = crate::einstellungen::lade();
    let Some(wunsch) = gespeichert.ausgabegeraet else {
        return;
    };
    let endpunkt = gespeichert.ausgabegeraet_id;
    let belegt = belegt(state);
    // Solange etwas läuft, wird gar nicht erst gezählt: Die Liste kostet einen Faden und einen WASAPI-Umlauf.
    let da = !belegt && ist_aufzaehlbar(&wunsch, endpunkt.as_deref()).await;
    if rueckkehr.zieht_um(da, belegt) {
        match super::geraetewechsel::auf_ersatz(state, wunsch).await {
            Ok(g) => {
                info!(geraet = %g.name, "Neuer Windows-Standard: Das Ersatzgerät ist jetzt {}", g.name)
            }
            Err(e) => {
                warn!(fehler = %e, "Der neue Windows-Standard geht nicht auf — der Ton bleibt, wo er ist")
            }
        }
        return;
    }
    if !rueckkehr.blick(da, belegt) {
        return;
    }
    match super::geraetewechsel::wechsle_mit_id(state, Some(wunsch), endpunkt).await {
        Ok(g) => {
            *rueckkehr = Rueckkehr::default();
            info!(geraet = %g.name, "Das gewählte Ausgabegerät ist wieder da: {}", g.name);
        }
        Err(e) => {
            rueckkehr.gescheitert();
            warn!(fehler = %e, "Das gewählte Ausgabegerät ist wieder da, geht aber nicht auf — der Ton bleibt, wo er ist");
        }
    }
}

/// Welcher Strom gerade läuft; `None` ohne Ausgabe.
fn stromkennung(state: &AppState) -> Option<u64> {
    state.audio().as_ref().map(|a| a.stream_generation())
}

/// Klingt es auf dem gewählten Gerät? Nach der Endpunkt-ID, ohne sie nach dem Namen.
fn auf_dem_gewaehlten(state: &AppState) -> bool {
    let gespeichert = crate::einstellungen::lade();
    state
        .audio()
        .as_ref()
        .is_some_and(|a| match gespeichert.ausgabegeraet_id.as_deref() {
            Some(id) => a.geraet_id() == Some(id),
            None => gespeichert.ausgabegeraet.as_deref() == Some(a.geraet()),
        })
}

pub(super) fn melde_ersatz(state: &AppState, geraet: &str, fehlt: Option<String>) {
    state.neuaufbau_steht_auf(geraet, fehlt.filter(|_| !auf_dem_gewaehlten(state)));
}

/// Ist der neue Strom tot, meldet ihn sein Wachhund.
fn schon_ersetzt(state: &AppState, ausgefallen: Option<u64>, fehlt: Option<String>) -> bool {
    let jetzt = state
        .audio()
        .as_ref()
        .map(|a| (a.stream_generation(), a.geraet().to_string()));
    if jetzt.as_ref().map(|(kennung, _)| *kennung) == ausgefallen {
        return false;
    }
    if let Some((_, geraet)) = jetzt
        && state.neuaufbau_bericht().laeuft
    {
        melde_ersatz(state, &geraet, fehlt);
    }
    true
}

/// Holt den Grund aus der Telemetrie des laufenden Griffs — und leert ihn.
///
/// Ohne Griff ist das der Grund.
///
/// Genau ein Leser (§ Modulkopf).
fn hole_grund(state: &AppState) -> Option<u32> {
    let griff = state.audio();
    let Some(handle) = griff.as_ref() else {
        return Some(neuaufbaugrund::KEINE_AUSGABE);
    };
    let grund = handle
        .telemetrie()
        .neuaufbau_grund
        .swap(neuaufbaugrund::KEINER, Ordering::Relaxed);
    (grund != neuaufbaugrund::KEINER).then_some(grund)
}

/// Behandelt einen Ausfall, bis der Stream wieder steht.
///
/// Kehrt erst zurück, wenn ein Aufbau gelungen ist. Solange läuft die Engine weiter
/// — HTTP, WebSocket, Bibliothek, Schnitt; nur eben ohne Ton.
async fn behandle(state: &Arc<AppState>, grund: u32) {
    let wort = neuaufbaugrund::klartext(grund);
    state.neuaufbau_verloren(wort);
    // Vor dem ersten gibt es keinen Fehler, und `Sonstiges` ist genau das: keine
    // Auskunft.
    let mut art = Fehlerart::Sonstiges;
    let ausgefallen = stromkennung(state);
    let mut fehlt = None;

    loop {
        let stufe = state.neuaufbau_bericht().versuche;
        let hat_wunsch = crate::einstellungen::lade().ausgabegeraet.is_some();
        let warten = wartezeit_vor(stufe, hat_wunsch);
        warn!(
            grund = wort,
            sekunden = warten.as_secs(),
            "Stream verloren ({wort}) — Neuaufbau in {} s",
            warten.as_secs()
        );
        tokio::time::sleep(warten).await;

        // Ihn noch einmal abzureißen hielte an, was er eben gestartet hat.
        if schon_ersetzt(state, ausgefallen, fehlt.take()) {
            info!("Neuaufbau nicht mehr nötig — es läuft schon ein anderer Strom");
            return;
        }

        // Der gewünschte Gerätename, bei jedem Versuch neu gelesen: Wer
        // während des Ausfalls in den Einstellungen etwas anderes wählt, soll
        // beim nächsten Versuch das bekommen.
        let wunsch = crate::einstellungen::lade().ausgabegeraet;
        let versuche = state.neuaufbau_bericht().versuche;
        let ziel = naechstes_ziel(versuche, wunsch.as_deref(), art);
        let auftrag = match ziel {
            Ziel::Wunsch => wunsch.clone(),
            Ziel::Standard => None,
        };
        if ziel == Ziel::Standard && wunsch.is_some() {
            warn!(
                wunsch = wunsch.as_deref().unwrap_or(""),
                versuche,
                fehlerart = art.name(),
                "Das gewählte Ausgabegerät fehlt oder geht nicht auf — dieser Versuch \
                 gilt dem Standardgerät, der Wunsch bleibt gespeichert"
            );
        }
        fehlt = wunsch.filter(|_| ziel == Ziel::Standard);
        match super::geraetewechsel::nach_ausfall(state, wort, auftrag).await {
            Ok(geraet) => {
                melde_ersatz(state, &geraet, fehlt);
                info!(geraet = %geraet, "Gerät zurück: {geraet}");
                return;
            }
            Err(e) => {
                art = Fehlerart::aus_meldung(&e);
                state.neuaufbau_gescheitert();
                // Wann der nächste Versuch kommt, sagt die Zeile am Kopf der Schleife.
                warn!(fehler = %e, fehlerart = art.name(), "Neuaufbau gescheitert");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Rückfallgrenze: 1, 2, 4, 8, 16, 30 — und dann 30.
    ///
    /// Mit Kontrolle in derselben Zusicherung: Stünde überall dieselbe Zahl
    /// (etwa eine vergessene Verdoppelung), fiele die Reihe auf. Und der
    /// Ausreisser am Ende deckt den Überlauf ab: `1u64 << 64` ist in Rust
    /// keine grosse Zahl, sondern ein Panic im Debug und ein Umlauf im
    /// Release — aus dreissig Sekunden würde eine.
    #[test]
    fn die_rueckfallgrenze_verdoppelt_bis_dreissig() {
        let folge: Vec<u64> = (0..8).map(|n| wartezeit(n).as_secs()).collect();
        assert_eq!(folge, vec![1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(wartezeit(63).as_secs(), 30, "kein Umlauf bei 1 << 63");
        assert_eq!(wartezeit(64).as_secs(), 30, "kein Umlauf bei 1 << 64");
        assert_eq!(wartezeit(u32::MAX).as_secs(), 30);
    }

    /// weg → Neuaufbau → zurück. Der Zähler steht danach wieder auf null.
    #[test]
    fn nach_der_erholung_beginnt_die_grenze_von_vorn() {
        let mut lage = Lage::default();
        assert!(!lage.bericht().laeuft, "ohne Ausfall läuft nichts");
        assert_eq!(lage.bericht().versuche, 0);

        lage.verloren("Ausgabegerät weg");
        assert!(lage.bericht().laeuft);
        assert_eq!(lage.naechste_wartezeit().as_secs(), 1, "der erste Versuch");

        // Zwei Fehlschläge, dann Erfolg.
        assert_eq!(lage.gescheitert().as_secs(), 2);
        assert_eq!(lage.gescheitert().as_secs(), 4);
        assert_eq!(lage.bericht().versuche, 2);

        lage.gelungen();
        assert!(!lage.bericht().laeuft);
        assert_eq!(
            lage.bericht().letzter_grund.as_deref(),
            Some("Ausgabegerät weg"),
            "der Grund bleibt lesbar, auch wenn der Ton wieder da ist"
        );

        // Der nächste Ausfall beginnt wieder bei einer Sekunde. Sonst wartete ein Gerät,
        // das einmal zickte, beim zweiten Mal eine halbe Minute.
        lage.verloren_nach("Audio-Thread antwortet nicht", STABIL);
        assert_eq!(lage.naechste_wartezeit().as_secs(), 1);
        assert_eq!(lage.bericht().versuche, 0, "der Zähler fällt zurück");
    }

    /// Ein flatterndes Gerät setzt die Grenze nicht zurück.
    ///
    /// Nullte jedes `Ok` den Zähler, risse ein Gerät, das im Sekundentakt kommt und
    /// geht, im Sekundentakt den ganzen Audio-Pfad ab — die Rückfallgrenze verhinderte
    /// genau den Sturm nicht, gegen den es sie gibt.
    #[test]
    fn ein_kurzer_erfolg_setzt_die_grenze_nicht_zurueck() {
        let mut lage = Lage::default();
        lage.verloren_nach("Ausgabegerät weg", STABIL);
        lage.gescheitert();
        lage.gescheitert();
        assert_eq!(lage.naechste_wartezeit().as_secs(), 4);

        // Erfolg — aber nur für eine Sekunde. Er setzt die Folge nicht nur nicht zurück,
        // er rückt sie vor.
        lage.gelungen();
        lage.verloren_nach("Ausgabegerät weg", Duration::from_secs(1));
        assert_eq!(
            lage.naechste_wartezeit().as_secs(),
            8,
            "ein Erfolg von einer Sekunde ist kein gesundes Gerät"
        );

        // Und weiter flattern lässt die Wartezeit weiter steigen: ein Fehlschlag und noch
        // ein kurzer Erfolg sind dreissig Sekunden.
        lage.gescheitert();
        lage.gelungen();
        lage.verloren_nach("Ausgabegerät weg", Duration::from_secs(2));
        assert_eq!(lage.naechste_wartezeit().as_secs(), 30);

        // Kontrolle: eine volle Standzeit heilt.
        lage.gelungen();
        lage.verloren_nach("Ausgabegerät weg", STABIL);
        assert_eq!(lage.naechste_wartezeit().as_secs(), 1);
    }

    /// weg bleibt weg → wartet, und der Zähler springt nicht zurück.
    ///
    /// Der Fall, der ohne Absicht kaputtgeht: Während der Ausfall läuft,
    /// meldet der Wachhund im Audio-Thread alle 250 ms erneut „Gerät weg".
    /// Würde jede Meldung den Ausfall neu beginnen, stünde die Wartezeit
    /// ewig auf einer Sekunde — der Neuaufbau-Sturm, den die Grenze
    /// verhindern soll.
    #[test]
    fn ein_zweiter_grund_im_selben_ausfall_setzt_nichts_zurueck() {
        let mut lage = Lage::default();
        lage.verloren("Ausgabegerät weg");
        lage.gescheitert();
        lage.gescheitert();
        lage.gescheitert();
        assert_eq!(lage.naechste_wartezeit().as_secs(), 8);

        lage.verloren("Audio-Thread antwortet nicht");
        assert_eq!(
            lage.naechste_wartezeit().as_secs(),
            8,
            "derselbe Ausfall, dieselbe Stelle in der Folge"
        );
        assert_eq!(lage.bericht().versuche, 3);
        assert_eq!(
            lage.bericht().letzter_grund.as_deref(),
            Some("Audio-Thread antwortet nicht"),
            "der neuere Grund ist der interessantere"
        );

        // Kontrolle: Nach einer ausgestandenen Erholung beginnt derselbe
        // Ruf sehr wohl neu.
        lage.gelungen();
        lage.verloren_nach("Ausgabegerät weg", STABIL);
        assert_eq!(lage.naechste_wartezeit().as_secs(), 1);
    }

    /// Flattern ohne einen einzigen Fehlschlag bremst trotzdem.
    ///
    /// Hier wird genau das durchgespielt: kein einziger Aufruf von `gescheitert()`.
    ///
    /// Die Kontrolle steht im selben Test: Eine ausgestandene Standzeit muss die
    /// Folge zurücksetzen.
    #[test]
    fn flattern_ohne_fehlschlag_bremst_trotzdem() {
        let mut lage = Lage::default();
        let kurz = Duration::from_secs(1);

        // Der erste Ausfall überhaupt: eine Sekunde, egal wie jung die
        // Engine ist.
        lage.verloren_nach("Ausgabegerät weg", kurz);
        assert_eq!(lage.naechste_wartezeit().as_secs(), 1, "der erste Ausfall");

        // Und jetzt flattern: Aufbau gelingt, eine Sekunde später wieder weg.
        // Kein `gescheitert()` in dieser Schleife.
        let erwartet = [2u64, 4, 8, 16, 30, 30];
        let mut gemessen = Vec::new();
        for _ in 0..erwartet.len() {
            lage.gelungen();
            lage.verloren_nach("Ausgabegerät weg", kurz);
            gemessen.push(lage.naechste_wartezeit().as_secs());
        }
        assert_eq!(
            gemessen,
            erwartet.to_vec(),
            "ein Erfolg, der eine Sekunde haelt, muss die Folge vorruecken"
        );

        // Kontrolle: eine volle Standzeit heilt, auch nach sechsmal Flattern.
        lage.gelungen();
        lage.verloren_nach("Ausgabegerät weg", STABIL);
        assert_eq!(lage.naechste_wartezeit().as_secs(), 1);
    }

    // ── Der Ausweg auf das Standardgerät

    /// Der Fall: Das Wunschgerät ist aufzählbar und lässt sich trotzdem nicht
    /// öffnen. Nach drei Fehlversuchen gilt der nächste dem Standardgerät.
    ///
    /// Die Kontrolle steht im selben Test: Die ersten drei Versuche müssen dem
    /// Wunschgerät gelten.
    #[test]
    fn nach_drei_fehlversuchen_auf_einem_vorhandenen_geraet_kommt_das_standardgeraet() {
        let art = Fehlerart::Threadmodus;
        let ziele: Vec<Ziel> = (0..6)
            .map(|n| naechstes_ziel(n, Some("SBNM"), art))
            .collect();
        assert_eq!(
            ziele,
            vec![
                Ziel::Wunsch,
                Ziel::Wunsch,
                Ziel::Wunsch,
                Ziel::Standard,
                Ziel::Standard,
                Ziel::Standard
            ],
            "1 + 2 + 4 Sekunden Geduld, dann der Ausweg — und er bleibt"
        );
        assert_eq!(GEDULD, 3, "die Grenze steht an genau einer Stelle");
    }

    /// Ein abgezogenes Wunschgerät weicht genauso. Die Meldung ist der Wortlaut von `waehle_geraet_mit_id`.
    #[test]
    fn ein_abgezogenes_wunschgeraet_weicht_nach_drei_versuchen_auf_das_standardgeraet() {
        let art = Fehlerart::aus_meldung(
            "Der gewählte Ausgabe-Endpunkt ist nicht verfügbar: wasapi:{0.0.0.00000000}",
        );
        assert_eq!(art, Fehlerart::GeraetWeg);
        for n in [0, 1, 2] {
            assert_eq!(
                naechstes_ziel(n, Some("SBNM"), art),
                Ziel::Wunsch,
                "Versuch {n}"
            );
        }
        for n in [3, 30, u32::MAX] {
            assert_eq!(
                naechstes_ziel(n, Some("SBNM"), art),
                Ziel::Standard,
                "Versuch {n}"
            );
        }
    }

    /// 1 + 2 + 4 Sekunden für das Wunschgerät, dann gleich das Standardgerät und nicht erst acht Sekunden später.
    #[test]
    fn vor_dem_ersten_versuch_mit_dem_standardgeraet_wird_nicht_lange_gewartet() {
        let folge = |hat_wunsch| -> Vec<u64> {
            (0..6)
                .map(|n| wartezeit_vor(n, hat_wunsch).as_secs())
                .collect()
        };
        assert_eq!(folge(true), vec![1, 2, 4, 1, 16, 30]);
        assert_eq!(folge(false), vec![1, 2, 4, 8, 16, 30]);
    }

    /// Zurück geht es erst, wenn das Gerät zweimal hintereinander da ist und nichts läuft. Ein laufendes Stück und eine
    /// Aufnahme halten den Wechsel auf, solange sie laufen, und die Zählung beginnt danach neu.
    #[test]
    fn zurueck_zum_wunsch_nur_wenn_er_da_ist_und_nichts_laeuft() {
        let mut r = Rueckkehr::default();
        assert!(!r.blick(false, false), "noch nicht da");
        assert!(
            !r.blick(true, false),
            "ein Blick ist die Lücke zwischen Stopp und Start"
        );
        assert!(!r.blick(true, true), "es läuft wieder etwas");
        assert!(!r.blick(true, false));
        assert!(r.blick(true, false), "da und in Ruhe");

        // Geht es nicht auf, bleibt der Ton eine halbe Minute in Frieden.
        r.gescheitert();
        for _ in 0..RUECKKEHR_PAUSE {
            assert!(!r.blick(true, false));
        }
        assert!(!r.blick(true, false));
        assert!(r.blick(true, false));
    }

    /// Der Wächter merkt ihn sich, bis der Weg wieder steht, und baut erst, wenn das Gerät da ist und nichts läuft.
    #[test]
    fn ein_fehlender_vorhoerweg_wartet_bis_nichts_mehr_laeuft() {
        let mut w = Buswacht::default();
        let steht = (false, true, true);
        let aus = (false, false, false);
        assert!(!w.lies([steht, aus]), "alles da");
        assert!(w.lies([(true, true, true), aus]), "gezogen");
        for _ in 0..50 {
            assert!(!w.rueckkehr.blick(false, true), "Aufnahme läuft");
        }
        assert!(!w.rueckkehr.blick(true, false), "ein Blick genügt nicht");
        assert!(w.rueckkehr.blick(true, false));
        w.versucht();
        assert!(w.lies([(false, false, true), aus]));
        for _ in 0..RUECKKEHR_PAUSE {
            assert!(!w.rueckkehr.blick(true, false), "eine halbe Minute Ruhe");
        }
        assert!(!w.lies([steht, aus]), "steht wieder");
        assert!(w.lies([(true, true, true), aus]));
        assert!(!w.lies([(true, true, false), aus]));
    }

    /// Der Kopfhörer steht in der Liste, geht aber nicht auf, weil ihn ein anderes Programm festhält: Die Versuche werden
    /// seltener, von einer halben Minute bis zu zehn. Neu angesteckt oder wieder aufgegangen gilt die kurze Pause.
    #[test]
    fn geht_der_kopfhoerer_nicht_auf_baut_die_anlage_immer_seltener_neu() {
        let aus = (false, false, false);
        let verloren = [(true, true, true), aus];
        let fehlt = [(false, false, true), aus];
        let steht = [(false, true, true), aus];
        let da = [true, false];
        let bis_zum_versuch = |w: &mut Buswacht| -> usize {
            let blicke = (1..=1_000)
                .find(|_| w.lies(fehlt) && w.blick(da, false))
                .expect("irgendwann ein Versuch");
            w.versucht();
            blicke
        };
        let mut w = Buswacht::default();
        assert!(w.lies(verloren));
        let folge: Vec<usize> = (0..8).map(|_| bis_zum_versuch(&mut w)).collect();
        assert_eq!(
            folge,
            [2, 17, 32, 62, 122, 242, 302, 302],
            "zwei Sekunden je Blick"
        );

        // Vierzig Sekunden nach dem Versuch abgezogen und wieder angesteckt: zwei Blicke, keine zehn Minuten.
        for _ in 0..20 {
            assert!(!w.blick(da, false));
        }
        assert!(!w.blick([false; 2], false), "abgezogen");
        assert!(!w.blick(da, false), "ein Blick genügt nicht");
        assert!(w.blick(da, false), "wieder da");

        // Auch wer gleich nach dem Versuch zieht und steckt, wartet die halbe Minute ab.
        w.versucht();
        assert_eq!(bis_zum_versuch(&mut w), 17);
        assert!(!w.blick([false; 2], false));
        assert_eq!(
            bis_zum_versuch(&mut w),
            16,
            "ein Blick ist schon verstrichen"
        );

        // Nach langem Warten doch noch aufgegangen: Der nächste Ausfall beginnt wieder kurz.
        for _ in 0..6 {
            bis_zum_versuch(&mut w);
        }
        assert!(!w.lies(steht));
        assert!(w.lies(verloren));
        assert_eq!(bis_zum_versuch(&mut w), 17);
    }

    #[test]
    fn ein_ausgefallener_bus_meldet_sich_ohne_neuaufbaugrund() {
        let (state, _ring) = crate::server::ws::tests::zustand_mit_ring(32);
        let griff = state.audio();
        let handle = griff.as_ref().unwrap();
        assert_eq!(handle.cue().stoerung(), None);
        handle
            .cue()
            .stand
            .ausgefallen
            .store(true, Ordering::Release);
        assert!(
            handle
                .cue()
                .stoerung()
                .is_some_and(|s| s.contains("ist weg"))
        );
        assert_eq!(handle.booth().stoerung(), None);
        drop(griff);
        assert_eq!(hole_grund(&state), None);
    }

    /// Der wieder angesteckte Kopfhörer wird zum Windows-Standard, während der Ton auf dem Lautsprecher läuft: Es klingt
    /// weiter. Jeder echte Ausfall und jeder Wechsel ohne Ersatz baut sofort neu.
    #[test]
    fn auf_dem_ersatzgeraet_reisst_ein_neuer_windows_standard_nichts_ab() {
        assert!(nur_neuer_standard(neuaufbaugrund::GERAET_GEWECHSELT, true));
        assert!(
            !nur_neuer_standard(neuaufbaugrund::GERAET_GEWECHSELT, false),
            "ohne Ersatz"
        );
        for echt in [
            neuaufbaugrund::STREAM_WEG,
            neuaufbaugrund::CUE_WEG,
            neuaufbaugrund::THREAD_TOT,
            neuaufbaugrund::KEINE_AUSGABE,
        ] {
            assert!(!nur_neuer_standard(echt, true), "{echt}");
        }
    }

    /// Ein dritter Ausgang wird zum Windows-Standard, und das gewählte Gerät fehlt weiter: Der Ton zieht in Ruhe einmal um.
    /// Ist das gewählte selbst der neue Standard, geht es stattdessen zu ihm zurück.
    #[test]
    fn ein_neuer_windows_standard_zieht_das_ersatzgeraet_in_ruhe_einmal_mit() {
        let mut r = Rueckkehr::default();
        assert!(!r.zieht_um(false, false), "ohne Meldung nie");
        r.merke_neuen_standard();
        assert!(!r.zieht_um(false, true), "es läuft etwas");
        assert!(!r.zieht_um(true, false), "das gewählte ist wieder da");
        assert!(r.zieht_um(false, false));
        assert!(!r.zieht_um(false, false), "einmal je Wechsel");
    }

    /// Kopfhörer ab, an, ab in einer Minute: Der zweite Ausfall beginnt wieder vorn und nicht bei sechzehn Sekunden. Ein
    /// Gerät, das nach jedem gelungenen Aufbau gleich wieder wegfällt, wartet weiter immer länger.
    #[test]
    fn nach_der_rueckkehr_beginnt_ein_neuer_ausfall_von_vorn() {
        let kurz = Duration::from_secs(5);
        let mut lage = Lage::default();
        lage.verloren_nach("weg", kurz);
        for _ in 0..3 {
            lage.gescheitert();
        }
        lage.steht_auf("Lautsprecher", Some("Kopfhörer".into()));
        let mut flattert = Lage::default();
        flattert.verloren_nach("weg", kurz);
        for _ in 0..3 {
            flattert.gescheitert();
        }
        flattert.steht_auf("Lautsprecher", Some("Kopfhörer".into()));
        flattert.verloren_nach("weg", kurz);
        assert_eq!(wartezeit_vor(flattert.stufe, true).as_secs(), 16);

        // Zurück auf den Kopfhörer, ohne Ausfall, und gleich noch einmal ab.
        lage.steht_auf("Kopfhörer", None);
        lage.verloren_nach("weg", kurz);
        assert_eq!(wartezeit_vor(lage.stufe, true).as_secs(), 2);
    }

    /// Bleibt nach dem Tausch nur die Bestätigung aus, steht der neue Strom trotzdem. Der Wächter hört auf und meldet ihn,
    /// statt „Gerät weg“ stehen zu lassen.
    #[test]
    fn ein_fremder_oder_unbestaetigter_strom_beendet_den_ausfall_im_bericht() {
        let (alt, _alt_rx) = crate::audio::AudioHandle::fuer_reglermessung_test(16, 100);
        let state = AppState::mit_audio("127.0.0.1:1", Some(alt), None, true).unwrap();
        state.neuaufbau_verloren("weg");
        assert!(!schon_ersetzt(&state, stromkennung(&state), None));
        assert!(
            state.neuaufbau_bericht().laeuft,
            "derselbe Strom: weiter bauen"
        );

        let ausgefallen = stromkennung(&state);
        let (neu, _neu_rx) = crate::audio::AudioHandle::fuer_reglermessung_test(16, 101);
        drop(state.tausche_audio(neu));
        assert!(schon_ersetzt(&state, ausgefallen, None));
        let bericht = state.neuaufbau_bericht();
        assert!(!bericht.laeuft);
        assert!(bericht.geraet.is_some(), "und er nennt, wo es klingt");
    }

    /// Der Bericht nennt das Gerät, auf dem der Ton jetzt läuft, und das gewählte, solange es fehlt.
    #[test]
    fn der_bericht_nennt_geraet_und_fehlenden_wunsch() {
        let mut lage = Lage::default();
        assert_eq!(lage.bericht().geraet, None, "ohne Wechsel kein Name");

        lage.verloren("Ausgabegerät weg");
        lage.steht_auf("Lautsprecher", Some("Kopfhörer".into()));
        let b = lage.bericht();
        assert!(!b.laeuft, "der Ausfall ist zu Ende");
        assert_eq!(b.geraet.as_deref(), Some("Lautsprecher"));
        assert_eq!(b.wunsch_fehlt.as_deref(), Some("Kopfhörer"));
        // Am Draht camelCase, und ohne Inhalt fehlen beide Felder.
        let draht = serde_json::to_value(&b).unwrap();
        assert_eq!(draht["wunschFehlt"], "Kopfhörer");
        let leer = serde_json::to_value(Lage::default().bericht()).unwrap();
        assert!(leer.get("geraet").is_none() && leer.get("wunschFehlt").is_none());

        lage.steht_auf("Kopfhörer", None);
        assert_eq!(lage.bericht().wunsch_fehlt, None);
    }

    /// Startete die Engine ohne Ausgabe, hat der Wächter trotzdem etwas zu tun.
    #[tokio::test]
    async fn ohne_griff_gibt_es_einen_grund() {
        let state = AppState::mit_audio("127.0.0.1:7777", None, Some("kein Gerät".into()), true)
            .expect("Zustand ohne Audio");
        assert_eq!(hole_grund(&state), Some(neuaufbaugrund::KEINE_AUSGABE));
        assert_eq!(stromkennung(&state), None);
    }

    /// Gibt es gar kein Gerät, hilft auch kein Standardgerät. Sonst
    /// stünde ab dem vierten Versuch „es läuft das Standardgerät" im
    /// Protokoll, während es keines gibt.
    #[test]
    fn ohne_jedes_geraet_bleibt_es_beim_wunsch() {
        assert_eq!(
            naechstes_ziel(9, Some("SBNM"), Fehlerart::KeinGeraet),
            Ziel::Wunsch
        );
        // Kontrolle: Dieselben neun Versuche mit einer anderen Fehlerart
        // biegen sehr wohl ab — die Fehlerart entscheidet, nicht der Zufall.
        assert_eq!(
            naechstes_ziel(9, Some("SBNM"), Fehlerart::Sonstiges),
            Ziel::Standard
        );
    }

    /// Ohne gespeicherten Wunsch ist das Standardgerät der einzige Ort, an
    /// den ein Versuch gehen kann — von Versuch null an.
    #[test]
    fn ohne_wunsch_gilt_immer_das_standardgeraet() {
        assert_eq!(
            naechstes_ziel(0, None, Fehlerart::Sonstiges),
            Ziel::Standard
        );
        assert_eq!(
            naechstes_ziel(0, None, Fehlerart::KeinGeraet),
            Ziel::Standard,
            "auch dann — es gibt nichts anderes zu versuchen"
        );
    }

    /// Die Meldung im Wortlaut eines deutschen Windows.
    ///
    /// Mit Kontrolle: Eine gewöhnliche Meldung darf nicht als Threadmodus durchgehen.
    #[test]
    fn die_fehlerart_erkennt_den_threadmodus_am_code_und_am_satz() {
        let echt = "Stream liess sich nicht bauen: Failed to get audio client: Der \
                    Threadmodus kann nicht nach dem Einstellen geändert werden \
                    (os error -2147417850)";
        assert_eq!(Fehlerart::aus_meldung(echt), Fehlerart::Threadmodus);
        // Dieselbe Lage auf einem englischen Windows — nur die Nummer bleibt.
        assert_eq!(
            Fehlerart::aus_meldung("Failed to get audio client: (os error -2147417850)"),
            Fehlerart::Threadmodus,
            "die Nummer entscheidet, nicht die Sprache"
        );
        assert_eq!(
            Fehlerart::aus_meldung("Cannot change thread mode after it is set"),
            Fehlerart::Threadmodus
        );
        assert_eq!(
            Fehlerart::aus_meldung("HRESULT 0x80010106"),
            Fehlerart::Threadmodus
        );

        assert_eq!(
            Fehlerart::aus_meldung("kein Standard-Ausgabegerät gefunden"),
            Fehlerart::KeinGeraet,
            "der Wortlaut von AudioFehler::KeinGeraet"
        );
        assert_eq!(
            Fehlerart::aus_meldung("Stream liess sich nicht bauen: DeviceNotAvailable"),
            Fehlerart::GeraetWeg
        );

        // Kontrollen: Weder ein Sampleformat noch ein leerer Text sind
        // einer der drei benannten Fälle.
        assert_eq!(
            Fehlerart::aus_meldung(
                "Sampleformat I16 wird nicht unterstützt — DJ HADES rechnet in f32"
            ),
            Fehlerart::Sonstiges
        );
        assert_eq!(Fehlerart::aus_meldung(""), Fehlerart::Sonstiges);

        // Und vier verschiedene Wörter fürs Protokoll — sonst stünde in der
        // Logzeile viermal dasselbe.
        let namen = [
            Fehlerart::Threadmodus.name(),
            Fehlerart::GeraetWeg.name(),
            Fehlerart::KeinGeraet.name(),
            Fehlerart::Sonstiges.name(),
        ];
        let mut sortiert = namen.to_vec();
        sortiert.sort_unstable();
        sortiert.dedup();
        assert_eq!(sortiert.len(), 4, "vier Fälle, vier Wörter");
    }

    /// Die Auskunft über das Apartment darf nie leer sein — sie steht in
    /// einer Logzeile, und eine leere Zeile ist keine Auskunft.
    ///
    /// Welches Apartment der Testthread hat, ist nicht zugesichert: Ein
    /// Tokio-Worker, ein Testrunner-Thread und der Bauthread der Engine
    /// haben verschiedene. Geprüft wird deshalb, dass die Funktion antwortet
    /// und dass sie eine Antwort aus dem bekannten Vorrat gibt.
    #[test]
    fn das_apartment_ist_immer_ein_wort() {
        let wort = com_apartment();
        assert!(!wort.is_empty());
        assert!(
            [
                "STA",
                "MTA",
                "NA",
                "Haupt-STA",
                "nicht initialisiert",
                "unbekannt",
                "kein COM (nicht Windows)"
            ]
            .contains(&wort),
            "unerwartete Auskunft: {wort}"
        );
        assert!(
            !threadname().is_empty(),
            "ein Thread heisst immer irgendwie"
        );
    }

    /// Der Bericht sagt, ob gerade gebaut wird — daran hängt das Wort in
    /// der Kopfleiste.
    #[test]
    fn der_bericht_unterscheidet_ausfall_und_erholung() {
        let mut lage = Lage::default();
        assert!(!lage.bericht().laeuft);
        assert!(lage.bericht().letzter_grund.is_none());

        lage.verloren("Kopfhörergerät weg");
        assert!(lage.bericht().laeuft);

        lage.gelungen();
        assert!(!lage.bericht().laeuft);
    }
}
