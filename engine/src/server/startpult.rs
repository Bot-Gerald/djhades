//! Das Startpult: ein gesichertes Pult, das die Engine einmal je Lauf lädt, sobald ihre Ausgabe zum ersten Mal
//! läuft.
//!
//! Steuer-Pfad. Dateizugriff (Einstellungen, Pultdatei) und Befehle an den Ring — nichts davon im Callback. Geladen
//! wird über denselben Weg wie ein Klick auf „Laden“ ([`pulte::laden_in`]): Die Datei wird vor jeder Änderung
//! geprüft, alles oder nichts geht in den Ring, danach wird der Spiegel nachgezogen. Der Ring bekommt also genau die
//! Befehle, die er auch sonst bekommt.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tracing::{info, warn};

use super::protocol::{ErrorCode, Event};
use super::state::AppState;
use super::urheber::{self, Urheber};
use super::ws::pulte::{self, PultFehler};

/// Wie oft nachgesehen wird, ob die Ausgabe läuft — derselbe Takt wie beim Neuaufbau-Wächter.
const TAKT: Duration = Duration::from_millis(250);

/// Wie oft ein voller Befehlspuffer versucht wird, bevor das Startpult als gescheitert gemeldet wird. Ein voller Ring
/// löst sich meist binnen eines Takts von selbst; drei Takte ohne Platz sind ein Grund, kein Zufall mehr.
pub(crate) const VOLL_HOECHSTENS: u32 = 3;

/// Wie lang ein unbrauchbarer Name in Meldung und Liste höchstens steht — so lang wie ein gültiger Pultname.
const ANZEIGE_HOECHSTENS: usize = 48;

/// Das Ergebnis des Startpults in diesem Lauf: höchstens eines, für jede Verbindung genau einmal.
///
/// Stand und Ereignis liegen unter einem Schloss, damit niemand den Stand des einen neben dem Ereignis des anderen
/// liest. `stand` daneben ist nur die Abkürzung für den Takt jeder Verbindung: Ein unverändertes Ergebnis kostet dort
/// ein Lesen statt eines Schlossgriffs.
#[derive(Default)]
pub struct StartpultLage {
    /// Zählt jedes abgelegte Ergebnis; 0 heisst: noch keins.
    stand: AtomicU64,
    /// Das jüngste Ergebnis mit seinem Stand.
    letztes: Mutex<Option<(u64, Event)>>,
}

impl StartpultLage {
    /// Legt ein Ergebnis ab und zählt den Stand weiter. `Err(satz)` heisst: nicht geladen, mit ganzem Satz.
    pub(crate) fn melde(&self, name: String, ergebnis: Result<(), String>) {
        let ereignis = Event::PultStart {
            name,
            geladen: ergebnis.is_ok(),
            meldung: ergebnis.err(),
        };
        let mut letztes = self.letztes.lock().unwrap_or_else(|v| v.into_inner());
        // Unter dem Schloss weitergezählt: Zwei Ablagen nacheinander bekommen zwei Stände.
        let stand = self.stand.load(Ordering::Relaxed).saturating_add(1);
        *letztes = Some((stand, ereignis));
        // `Release` nach dem Ablegen, `Acquire` im Schnellvergleich von [`Self::seit`]: Wer den neuen Stand sieht,
        // findet unter dem Schloss auch das neue Ereignis. Die eigentliche Ordnung trägt das Schloss; der Zähler ist nur
        // die Abkürzung davor, und wer ihn einen Takt zu früh liest, bekommt das Ergebnis im nächsten.
        self.stand.store(stand, Ordering::Release);
    }

    /// Das jüngste Ergebnis, wenn sein Stand nicht `gesendet` ist — sonst `None`. Eine Verbindung, die erst später
    /// kommt, fragt mit 0 und bekommt das letzte.
    pub(crate) fn seit(&self, gesendet: u64) -> Option<(u64, Event)> {
        if self.stand.load(Ordering::Acquire) == gesendet {
            return None;
        }
        let letztes = self.letztes.lock().unwrap_or_else(|v| v.into_inner());
        letztes
            .as_ref()
            .filter(|(stand, _)| *stand != gesendet)
            .map(|(stand, ereignis)| (*stand, ereignis.clone()))
    }
}

/// Was ein Versuch ergab — der Wächter entscheidet danach, ob er weiter wartet.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Versuch {
    /// Keine Wahl (mehr): nichts laden, nichts melden.
    Keins,
    /// Geladen oder endgültig gescheitert; das Ergebnis ist gemeldet.
    Erledigt,
    /// Die Ausgabe läuft (noch) nicht. Das löst sich von selbst — auch Stunden später.
    WartetAufAusgabe,
    PufferVoll,
}

/// Ob die Ausgabe so weit läuft, dass ein Pult ankommt: ein Griff, dessen Wiederaufbaufolge der eigene Callback
/// bestätigt hat, und kein laufender Neuaufbau. Ein Lesegriff, kein `await` darüber.
pub(crate) fn ausgabe_bereit(state: &AppState) -> bool {
    let griff_bereit = state
        .audio()
        .as_ref()
        .is_some_and(|audio| audio.wiederaufbau_offen().is_none());
    // Das Schloss des Neuaufbaus erst, wenn der Lesegriff wieder frei ist: nie zwei Schlösser zugleich.
    griff_bereit && !state.neuaufbau_bericht().laeuft
}

/// Ein Name, wie er in Meldung und Liste steht: ohne Steuerzeichen und ohne Leerraum am Rand, höchstens so lang wie ein
/// gültiger Pultname. Leer ist das Ergebnis nur bei einem Eintrag ohne lesbares Zeichen — und der gilt beim Lesen schon
/// als keins ([`crate::einstellungen::lade_aus`]).
fn anzeigename(roh: &str) -> String {
    let ohne_steuerzeichen: String = roh.chars().filter(|c| !c.is_control()).collect();
    let kurz: String = ohne_steuerzeichen
        .trim()
        .chars()
        .take(ANZEIGE_HOECHSTENS)
        .collect();
    kurz.trim_end().to_string()
}

/// Ein Versuch, das Startpult zu laden.
///
/// Die Wahl wird jetzt gelesen, nicht beim Start: Wer zwischen Start und laufender Ausgabe abwählt oder ein
/// anderes Pult wählt, bekommt genau das. Geladen wird unter dem Urheber [`Urheber::Engine`].
pub(crate) fn versuche_in(
    state: &AppState,
    einstellungen_datei: &Path,
    pult_ordner: &Path,
    voll_bisher: u32,
) -> Versuch {
    let Some(roh) = crate::einstellungen::lade_aus(einstellungen_datei).startpult else {
        return Versuch::Keins;
    };
    let name = match pulte::name_pruefen(&roh) {
        // In der Schreibweise der Datei: So nennt ihn auch die Liste der Klappe.
        Ok(name) => aufloesen(&pulte::namen_in(pult_ordner).unwrap_or_default(), name),
        Err(grund) => {
            let anzeige = anzeigename(&roh);
            let satz =
                format!("Das Startpult in den Einstellungen hat keinen gültigen Namen: {grund}");
            warn!("Startpult „{anzeige}“ nicht geladen: {satz}");
            state.startpult.melde(anzeige, Err(satz));
            return Versuch::Erledigt;
        }
    };
    match urheber::als(Urheber::Engine, || {
        pulte::laden_in(state, pult_ordner, &name)
    }) {
        Ok(anzahl) => {
            info!("Startpult „{name}“ beim Start geladen ({anzahl} Befehle)");
            state.startpult.melde(name, Ok(()));
            Versuch::Erledigt
        }
        Err((ErrorCode::KeinAudio, _)) => Versuch::WartetAufAusgabe,
        Err((ErrorCode::Ueberlastet, _)) if voll_bisher.saturating_add(1) < VOLL_HOECHSTENS => {
            Versuch::PufferVoll
        }
        Err((code, satz)) => {
            // Der eigene Satz nennt dafür die Versuche.
            let satz = if matches!(code, ErrorCode::Ueberlastet) {
                format!(
                    "Befehlspuffer voll, auch beim {VOLL_HOECHSTENS}. Versuch — der bisherige Zustand bleibt erhalten"
                )
            } else {
                satz
            };
            warn!("Startpult „{name}“ nicht geladen: {satz}");
            state.startpult.melde(name, Err(satz));
            Versuch::Erledigt
        }
    }
}

/// Aus `main.rs`: Ist beim Start ein Startpult gewählt, wacht ein Task, bis es geladen oder endgültig gescheitert ist.
/// Ohne Wahl kehrt die Funktion sofort zurück.
pub fn starte_startpult_waechter(state: Arc<AppState>) {
    let datei = crate::einstellungen::datei();
    let Some(roh) = crate::einstellungen::lade_aus(&datei).startpult else {
        return;
    };
    info!(
        "Startpult „{}“ gewählt: Es lädt einmal, sobald die Ausgabe läuft",
        anzeigename(&roh)
    );
    starte_in(state, datei, pulte::ordner());
}

/// Der Wächter mit ausdrücklichen Pfaden (auch für die Tests).
///
/// Je Takt erst der billige Blick auf die Ausgabe ([`ausgabe_bereit`]); erst wenn sie läuft, ein Versuch in
/// `spawn_blocking` — er liest Dateien und nimmt das synchrone Schloss der Spiegelfolge, beides gehört nicht auf einen
/// Arbeitsfaden der Laufzeit. Der Task endet mit dem Versuch, der zählt.
pub(crate) fn starte_in(
    state: Arc<AppState>,
    einstellungen_datei: PathBuf,
    pult_ordner: PathBuf,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut takt = tokio::time::interval(TAKT);
        takt.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut voll = 0u32;
        loop {
            takt.tick().await;
            if !ausgabe_bereit(&state) {
                continue;
            }
            let zustand = Arc::clone(&state);
            let datei = einstellungen_datei.clone();
            let ordner = pult_ordner.clone();
            let versuch =
                tokio::task::spawn_blocking(move || versuche_in(&zustand, &datei, &ordner, voll))
                    .await;
            match versuch {
                Ok(Versuch::Keins | Versuch::Erledigt) => return,
                Ok(Versuch::WartetAufAusgabe) => {}
                Ok(Versuch::PufferVoll) => voll = voll.saturating_add(1),
                Err(e) => {
                    warn!("Startpult: Der Ladeversuch brach ab ({e}); beim nächsten Start wieder");
                    return;
                }
            }
        }
    })
}

/// Befehl `pultStartSetzen`: `None` nimmt die Wahl heraus. Ein Name muss die Prüfung der Pultnamen bestehen und eine
/// jetzt lesbare Pultdatei nennen — ein Tippfehler fällt beim Wählen auf, nicht beim nächsten Start. Geschrieben wird
/// lesen-ändern-schreiben, die Geräte bleiben stehen; ist die Wahl schon dieselbe, wird nichts geschrieben.
pub(crate) fn setze_in(
    einstellungen_datei: &Path,
    pult_ordner: &Path,
    name: Option<&str>,
) -> Result<(), PultFehler> {
    let startpult = match name {
        None => None,
        Some(roh) => {
            let sauber = pulte::name_pruefen(roh).map_err(|t| (ErrorCode::BadRequest, t))?;
            // Gespeichert wird die Schreibweise der Datei: „orion“ (über MCP möglich) trifft Orion.pult.json, und die
            // Klappe fände „orion“ nicht in ihrer Liste.
            let sauber = aufloesen(&pulte::namen_in(pult_ordner).unwrap_or_default(), sauber);
            pulte::lies_in(pult_ordner, &sauber)?;
            Some(sauber)
        }
    };
    // Unter der Sperre der Einstellungen: Ein Gerätewechsel, der gleichzeitig speichert, verliert nichts, und diese
    // Wahl auch nicht. Dieselbe Wahl schreibt nichts.
    crate::einstellungen::aendere_in(einstellungen_datei, |e| e.startpult = startpult)
        .map(|_| ())
        .map_err(|e| {
            (
                ErrorCode::BadRequest,
                format!("Die Wahl ließ sich nicht speichern: {e}"),
            )
        })
}

/// [`setze_in`] mit den Pfaden der Engine.
pub(crate) fn setze(name: Option<&str>) -> Result<(), PultFehler> {
    setze_in(&crate::einstellungen::datei(), &pulte::ordner(), name)
}

/// Für `pultListe`: die gespeicherte Wahl, aufgelöst gegen die `namen` derselben Antwort ([`aufloesen`]) — so steht
/// sie dort in der Schreibweise der Datei, und die Klappe, die beide vergleicht, sagt nicht „die Datei fehlt“, während
/// der Start sie lädt. Ein von Hand eingetragener unbrauchbarer Name steht ohne Steuerzeichen und Leerraum am Rand da,
/// höchstens 48 Zeichen lang und nie leer — die Klappe kann ihn so immer abwählen. `None`: keins, auch für einen
/// Eintrag ohne lesbares Zeichen.
pub(crate) fn gewaehlt(namen: &[String]) -> Option<String> {
    gewaehlt_in(&crate::einstellungen::datei(), namen)
}

/// [`gewaehlt`] mit ausdrücklichem Pfad (auch für die Tests).
pub(crate) fn gewaehlt_in(einstellungen_datei: &Path, namen: &[String]) -> Option<String> {
    let roh = crate::einstellungen::lade_aus(einstellungen_datei).startpult?;
    Some(match pulte::name_pruefen(&roh) {
        Ok(sauber) => aufloesen(namen, sauber),
        Err(_) => anzeigename(&roh),
    })
}

/// Die Schreibweise, unter der ein geprüfter Name als Pultdatei vorliegt: der Name selbst, wenn die Liste ihn so führt,
/// sonst der eine Eintrag, der sich nur in Groß- und Kleinschreibung unterscheidet — unter Windows öffnet
/// `orion.pult.json` die Datei `Orion.pult.json`. Mehrdeutig oder gar nicht in der Liste: der Name, wie er ist. Anzeige
/// ([`gewaehlt_in`]), Laden ([`versuche_in`]) und Setzen ([`setze_in`]) nehmen alle diese eine Auflösung; geladen wird
/// damit genau die Datei, die die Klappe zeigt.
fn aufloesen(namen: &[String], sauber: String) -> String {
    if namen.contains(&sauber) {
        return sauber;
    }
    let klein = sauber.to_lowercase();
    let mut treffer = namen.iter().filter(|n| n.to_lowercase() == klein);
    match (treffer.next(), treffer.next()) {
        (Some(eins), None) => eins.clone(),
        _ => sauber,
    }
}

#[cfg(test)]
mod tests {
    use super::super::ws::tests::{naechster_audiobefehl, zustand_mit_ring};
    use super::*;
    use crate::commands::AudioBefehl;
    use crate::einstellungen::{Einstellungen, lade_aus, speichere_in};
    use crate::testordner::Testordner;

    /// Sichert „Orion“ mit einem Summenregler von -6 dB — an einem eigenen Zustand, damit der geprüfte die Vorgabe
    /// (0 dB) behält und ein Laden am Spiegel sichtbar wird.
    fn stueck_sichern(pult_ordner: &Path) {
        let quelle = AppState::mit_audio("127.0.0.1:1", None, None, true).expect("stummer Zustand");
        quelle.spiegle(|m| m.master_gain_db = -6.0);
        pulte::sichern_in(&quelle, pult_ordner, "Orion").expect("Orion gesichert");
    }

    fn wahl_schreiben(datei: &Path, startpult: Option<&str>) {
        let einstellungen = Einstellungen {
            startpult: startpult.map(str::to_string),
            ..Einstellungen::default()
        };
        speichere_in(datei, &einstellungen).expect("Einstellungen geschrieben");
    }

    fn ring_lesen(ring: &mut rtrb::Consumer<AudioBefehl>) -> Vec<AudioBefehl> {
        let mut liste = Vec::new();
        while let Some(befehl) = naechster_audiobefehl(ring) {
            liste.push(befehl);
        }
        liste
    }

    /// Das jüngste Ergebnis als (Name, geladen, Meldung).
    fn ergebnis(state: &AppState) -> Option<(String, bool, Option<String>)> {
        match state.startpult.seit(0) {
            Some((
                _,
                Event::PultStart {
                    name,
                    geladen,
                    meldung,
                },
            )) => Some((name, geladen, meldung)),
            _ => None,
        }
    }

    #[test]
    fn ohne_wahl_laedt_der_start_nichts_und_meldet_nichts() {
        let ordner = Testordner::neu("startpult-ohne-wahl");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        // Ein gesichertes Pult liegt da — ohne Wahl lädt es trotzdem niemand.
        stueck_sichern(&pulte_ordner);
        let (state, mut ring) = zustand_mit_ring(4_096);
        let vorher = state.mischung();
        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, 0),
            Versuch::Keins,
            "ohne Einstellungsdatei"
        );
        speichere_in(
            &einstellungen,
            &Einstellungen {
                ausgabegeraet: Some("Interface".to_string()),
                ..Einstellungen::default()
            },
        )
        .expect("Einstellungen ohne Startpult");
        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, 0),
            Versuch::Keins,
            "mit Geräten, ohne Startpult"
        );
        assert!(
            ring_lesen(&mut ring).is_empty(),
            "ohne Wahl geht nichts in den Ring"
        );
        assert_eq!(state.mischung(), vorher, "der Spiegel bleibt");
        assert!(state.startpult.seit(0).is_none(), "ohne Wahl kein Ergebnis");
    }

    #[test]
    fn ein_startpult_wird_geladen_vom_urheber_engine_und_einmal_gemeldet() {
        let ordner = Testordner::neu("startpult-laden");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        wahl_schreiben(&einstellungen, Some("Orion"));
        let (state, mut ring) = zustand_mit_ring(4_096);
        assert_eq!(
            state.mischung().master_gain_db,
            0.0,
            "die Vorgabe vor dem Laden"
        );
        let stand_vorher = state.mischung_stand();

        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, 0),
            Versuch::Erledigt
        );
        let befehle = ring_lesen(&mut ring);
        assert!(!befehle.is_empty(), "das Pult ging in den Ring");
        assert!(
            befehle.iter().all(|b| pulte::ist_pultbefehl(b)
                || matches!(b, AudioBefehl::DeckKeylock(..) | AudioBefehl::Pfl(..))),
            "nur Pult- und Zustandsbefehle — keine Tracks, Positionen, Sequenzer"
        );
        assert_eq!(
            state.mischung().master_gain_db,
            -6.0,
            "der Spiegel trägt das Startpult"
        );
        let (_, _, wer) = state.mischung_mit_urhebern(stand_vorher);
        assert_eq!(
            wer,
            vec![Urheber::Engine],
            "geladen hat die Engine, keine Sitzung"
        );
        let Some((
            1,
            Event::PultStart {
                name,
                geladen: true,
                meldung: None,
            },
        )) = state.startpult.seit(0)
        else {
            panic!("genau ein Ergebnis „geladen“ ohne Meldung erwartet");
        };
        assert_eq!(name, "Orion");
        assert!(
            state.startpult.seit(1).is_none(),
            "dasselbe Ergebnis kommt je Verbindung einmal"
        );
    }

    #[test]
    fn ein_fehlendes_beschaedigtes_oder_neueres_startpult_ist_ein_satz_und_aendert_nichts() {
        let ordner = Testordner::neu("startpult-fehler");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        std::fs::create_dir_all(&pulte_ordner).expect("Pultordner");
        std::fs::write(pulte_ordner.join("Kaputt.pult.json"), "{kaputt").expect("kaputte Datei");
        std::fs::write(pulte_ordner.join("Morgen.pult.json"), r#"{"version":2}"#)
            .expect("Datei von morgen");
        for (name, erwartet) in [
            ("Weg", "gibt es nicht"),
            ("Kaputt", "beschädigt"),
            ("Morgen", "Version 2"),
        ] {
            wahl_schreiben(&einstellungen, Some(name));
            let (state, mut ring) = zustand_mit_ring(4_096);
            let vorher = state.mischung();
            assert_eq!(
                versuche_in(&state, &einstellungen, &pulte_ordner, 0),
                Versuch::Erledigt,
                "{name}"
            );
            assert!(ring_lesen(&mut ring).is_empty(), "{name}: nichts im Ring");
            assert_eq!(state.mischung(), vorher, "{name}: der Spiegel bleibt");
            let Some((gemeldet, false, Some(satz))) = ergebnis(&state) else {
                panic!("{name}: ein Ergebnis „nicht geladen“ mit Satz erwartet");
            };
            assert_eq!(gemeldet, name);
            assert!(satz.contains(erwartet), "{name}: {satz}");
            assert!(!satz.contains("nicht geladen"), "{name}: {satz}");
            assert!(!satz.contains(" at line "), "{name}: {satz}");
            assert!(
                state.audio_fehler.is_none(),
                "{name}: der Fehler geht nicht über audio_fehler"
            );
        }
    }

    #[test]
    fn ein_ungueltiger_name_in_den_einstellungen_ist_ein_satz() {
        let ordner = Testordner::neu("startpult-name");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        wahl_schreiben(&einstellungen, Some("../x"));
        let (state, mut ring) = zustand_mit_ring(4_096);
        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, 0),
            Versuch::Erledigt
        );
        let Some((name, false, Some(satz))) = ergebnis(&state) else {
            panic!("ein Ergebnis „nicht geladen“ mit Satz erwartet");
        };
        assert_eq!(name, "../x");
        assert!(satz.contains("keinen gültigen Namen"), "{satz}");
        assert!(ring_lesen(&mut ring).is_empty(), "nichts im Ring");

        // Von Hand eingetragen, mit Steuerzeichen und zu lang: Gemeldet wird ein lesbarer Name, nie das Steuerzeichen.
        let von_hand = format!("{}\x07", "x".repeat(60));
        wahl_schreiben(&einstellungen, Some(von_hand.as_str()));
        let (state, _ring) = zustand_mit_ring(4_096);
        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, 0),
            Versuch::Erledigt
        );
        let Some((name, false, Some(_))) = ergebnis(&state) else {
            panic!("ein Ergebnis „nicht geladen“ erwartet");
        };
        assert_eq!(name, "x".repeat(ANZEIGE_HOECHSTENS));
    }

    /// Ein ungültiger Name mit Zeichen bleibt eine Wahl, die Liste nennt ihn aber nie leer.
    #[test]
    fn ein_geleerter_eintrag_ist_keins_und_die_liste_nennt_nie_einen_leeren_namen() {
        let ordner = Testordner::neu("startpult-leer");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        let namen = pulte::namen_in(&pulte_ordner).expect("Liste");
        for leer in ["", "   ", "\x07", "\t\n"] {
            wahl_schreiben(&einstellungen, Some(leer));
            let (state, mut ring) = zustand_mit_ring(4_096);
            assert_eq!(
                versuche_in(&state, &einstellungen, &pulte_ordner, 0),
                Versuch::Keins,
                "{leer:?}"
            );
            assert!(state.startpult.seit(0).is_none(), "{leer:?}: keine Meldung");
            assert!(ring_lesen(&mut ring).is_empty(), "{leer:?}: nichts im Ring");
            assert_eq!(gewaehlt_in(&einstellungen, &namen), None, "{leer:?}: keins");
        }
        // Ein ungültiger Name hinter viel Leerraum: Bloßes Kürzen ergäbe hier 48 Leerzeichen.
        let hinter_leerraum = format!("{}../x", " ".repeat(60));
        wahl_schreiben(&einstellungen, Some(hinter_leerraum.as_str()));
        assert_eq!(gewaehlt_in(&einstellungen, &namen).as_deref(), Some("../x"));
        // Kontrolle: Mit Namen nennt die Liste die Wahl.
        wahl_schreiben(&einstellungen, Some("Orion"));
        assert_eq!(
            gewaehlt_in(&einstellungen, &namen).as_deref(),
            Some("Orion")
        );
    }

    #[test]
    fn die_wahl_steht_in_der_schreibweise_der_datei() {
        let ordner = Testordner::neu("startpult-schreibweise");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        let namen = pulte::namen_in(&pulte_ordner).expect("Liste");
        assert_eq!(namen, ["Orion"]);
        // Gesetzt in anderer Schreibweise (über MCP möglich): gespeichert wird die der Datei.
        setze_in(&einstellungen, &pulte_ordner, Some("orion")).expect("orion trifft Orion");
        assert_eq!(lade_aus(&einstellungen).startpult.as_deref(), Some("Orion"));
        // Von Hand anders eingetragen: Die Liste nennt die Schreibweise der Datei, der Start lädt und meldet sie.
        for roh in ["ORION", " Orion ", "orion"] {
            wahl_schreiben(&einstellungen, Some(roh));
            let gemeldet = gewaehlt_in(&einstellungen, &namen).expect("eine Wahl");
            assert_eq!(gemeldet, "Orion", "{roh:?}");
            assert!(
                namen.contains(&gemeldet),
                "{roh:?}: die Klappe findet die Wahl in ihrer Liste"
            );
            let (state, mut ring) = zustand_mit_ring(4_096);
            assert_eq!(
                versuche_in(&state, &einstellungen, &pulte_ordner, 0),
                Versuch::Erledigt,
                "{roh:?}"
            );
            assert!(!ring_lesen(&mut ring).is_empty(), "{roh:?}: geladen");
            assert_eq!(
                ergebnis(&state),
                Some(("Orion".to_string(), true, None)),
                "{roh:?}"
            );
        }
        // Kontrolle: Ein Name ohne Datei bleibt, wie er ist — die Klappe sagt dann zu Recht „die Datei fehlt“.
        wahl_schreiben(&einstellungen, Some("Weg"));
        assert_eq!(gewaehlt_in(&einstellungen, &namen).as_deref(), Some("Weg"));
        // Mehrdeutig (nur wo das Dateisystem Groß- und Kleinschreibung trennt): keine Wahl getroffen; der genaue
        // Treffer gilt immer.
        let zwei = ["ORION".to_string(), "Orion".to_string()];
        assert_eq!(aufloesen(&zwei, "orion".to_string()), "orion");
        assert_eq!(aufloesen(&zwei, "Orion".to_string()), "Orion");
    }

    #[test]
    fn ohne_ausgabe_wartet_das_startpult() {
        let ordner = Testordner::neu("startpult-ohne-ausgabe");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        wahl_schreiben(&einstellungen, Some("Orion"));
        let ohne =
            AppState::mit_audio("127.0.0.1:1", None, None, true).expect("Zustand ohne Ausgabe");
        assert!(
            !ausgabe_bereit(&ohne),
            "ohne Griff ist die Ausgabe nicht bereit"
        );
        assert_eq!(
            versuche_in(&ohne, &einstellungen, &pulte_ordner, 0),
            Versuch::WartetAufAusgabe
        );
        assert!(ohne.startpult.seit(0).is_none(), "Warten meldet nichts");
        // Kontrolle: Mit Griff ist die Ausgabe bereit — der Melder könnte also anschlagen.
        let (mit, _ring) = zustand_mit_ring(64);
        assert!(ausgabe_bereit(&mit), "mit Griff ist die Ausgabe bereit");
    }

    #[test]
    fn ein_voller_ring_wird_dreimal_versucht_und_dann_gemeldet() {
        let ordner = Testordner::neu("startpult-voll");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        wahl_schreiben(&einstellungen, Some("Orion"));
        // Acht Plätze: Das Pult passt nicht ganz hinein, also geht gar nichts hinein.
        let (state, mut ring) = zustand_mit_ring(8);
        let vorher = state.mischung();
        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, 0),
            Versuch::PufferVoll
        );
        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, 1),
            Versuch::PufferVoll
        );
        assert!(
            state.startpult.seit(0).is_none(),
            "ein voller Puffer ist noch kein Ergebnis"
        );
        assert_eq!(
            versuche_in(&state, &einstellungen, &pulte_ordner, VOLL_HOECHSTENS - 1),
            Versuch::Erledigt
        );
        let Some((_, false, Some(satz))) = ergebnis(&state) else {
            panic!("nach drei Versuchen ein Ergebnis „nicht geladen“ erwartet");
        };
        assert!(satz.contains("Befehlspuffer voll"), "{satz}");
        // Die Klappe setzt „Beim Start der Engine nicht geladen:“ davor — der Satz selbst sagt es nicht noch einmal.
        assert!(!satz.contains("nicht geladen"), "{satz}");
        assert!(ring_lesen(&mut ring).is_empty(), "nichts im Ring");
        assert_eq!(state.mischung(), vorher, "der Spiegel bleibt");
    }

    #[test]
    fn setzen_prueft_name_und_datei_und_laesst_die_geraete_stehen() {
        let ordner = Testordner::neu("startpult-setzen");
        let datei = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        std::fs::write(pulte_ordner.join("Kaputt.pult.json"), "{kaputt").expect("kaputte Datei");
        let geraete = Einstellungen {
            ausgabegeraet: Some("Interface".to_string()),
            cue_geraet: Some("Kopfhörer".to_string()),
            ..Einstellungen::default()
        };
        speichere_in(&datei, &geraete).expect("Geräte");

        setze_in(&datei, &pulte_ordner, Some("Orion")).expect("Orion ist lesbar");
        let gewaehlt = lade_aus(&datei);
        assert_eq!(gewaehlt.startpult.as_deref(), Some("Orion"));
        assert_eq!(
            Einstellungen {
                startpult: None,
                ..gewaehlt
            },
            geraete,
            "die Geräte bleiben stehen"
        );

        let vorher = std::fs::read(&datei).expect("Datei");
        for falsch in ["../x", "", "Weg", "Kaputt"] {
            let Err((code, satz)) = setze_in(&datei, &pulte_ordner, Some(falsch)) else {
                panic!("„{falsch}“ darf nicht gewählt werden");
            };
            assert!(matches!(code, ErrorCode::BadRequest), "{falsch}: {satz}");
            assert!(!satz.is_empty(), "{falsch}: ein ganzer Satz");
            assert_eq!(
                std::fs::read(&datei).expect("Datei"),
                vorher,
                "{falsch}: die Datei bleibt bytegleich"
            );
        }

        // Dieselbe Wahl noch einmal schreibt nichts: Die Datei steht von Hand kompakt da, ein Schreiben rückte sie ein.
        let kompakt =
            r#"{"ausgabegeraet":"Interface","cueGeraet":"Kopfhörer","startpult":"Orion"}"#;
        std::fs::write(&datei, kompakt).expect("kompakt");
        setze_in(&datei, &pulte_ordner, Some("Orion")).expect("dieselbe Wahl");
        assert_eq!(
            std::fs::read_to_string(&datei).expect("Datei"),
            kompakt,
            "keine zweite Schreibung"
        );

        setze_in(&datei, &pulte_ordner, None).expect("abwählen");
        let text = std::fs::read_to_string(&datei).expect("Datei");
        assert!(
            !text.contains("startpult"),
            "abgewählt steht kein Schlüssel da: {text}"
        );
        assert_eq!(lade_aus(&datei), geraete, "die Geräte bleiben stehen");
        // Und noch einmal abwählen schreibt auch nichts.
        let ohne = r#"{"ausgabegeraet":"Interface","cueGeraet":"Kopfhörer"}"#;
        std::fs::write(&datei, ohne).expect("kompakt");
        setze_in(&datei, &pulte_ordner, None).expect("nichts zu tun");
        assert_eq!(std::fs::read_to_string(&datei).expect("Datei"), ohne);
    }

    #[test]
    fn seit_liefert_jedes_ergebnis_einmal_und_spaeten_verbindungen_das_letzte() {
        let lage = StartpultLage::default();
        assert!(lage.seit(0).is_none(), "vor dem ersten Ergebnis nichts");
        lage.melde(
            "A".to_string(),
            Err("Ein Pult „A“ gibt es nicht".to_string()),
        );
        lage.melde("B".to_string(), Ok(()));
        let Some((
            2,
            Event::PultStart {
                name,
                geladen: true,
                meldung: None,
            },
        )) = lage.seit(0)
        else {
            panic!("eine späte Verbindung bekommt das letzte Ergebnis");
        };
        assert_eq!(name, "B");
        assert!(
            matches!(
                lage.seit(1),
                Some((2, Event::PultStart { geladen: true, .. }))
            ),
            "wer das erste hatte, bekommt das zweite"
        );
        assert!(
            lage.seit(2).is_none(),
            "wer das letzte hat, bekommt nichts mehr"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn der_waechter_laedt_einmal_sobald_die_ausgabe_laeuft() {
        let ordner = Testordner::neu("startpult-waechter");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        wahl_schreiben(&einstellungen, Some("Orion"));
        // Der Lesegriff bleibt am Leben, sonst hätte der Ring kein Gegenüber.
        let (state, _ring) = zustand_mit_ring(4_096);
        let waechter = starte_in(Arc::clone(&state), einstellungen, pulte_ordner);
        tokio::time::timeout(Duration::from_secs(5), waechter)
            .await
            .expect("der Wächter endet nach dem Laden")
            .expect("der Wächter endet ohne Panik");
        let Some((1, Event::PultStart { geladen: true, .. })) = state.startpult.seit(0) else {
            panic!("ein Ergebnis „geladen“ erwartet");
        };
        assert_eq!(state.mischung().master_gain_db, -6.0);
        // Einmal je Lauf: Sechs Takte später ist es noch immer das eine Ergebnis.
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(state.startpult.seit(0).map(|(stand, _)| stand), Some(1));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ohne_ausgabe_wartet_der_waechter_und_laedt_nicht() {
        let ordner = Testordner::neu("startpult-waechter-ohne");
        let einstellungen = ordner.join("einstellungen.json");
        let pulte_ordner = ordner.join("pulte");
        stueck_sichern(&pulte_ordner);
        wahl_schreiben(&einstellungen, Some("Orion"));
        let ohne =
            AppState::mit_audio("127.0.0.1:1", None, None, true).expect("Zustand ohne Ausgabe");
        let waechter = starte_in(Arc::clone(&ohne), einstellungen, pulte_ordner);
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!waechter.is_finished(), "ohne Ausgabe wartet der Wächter");
        assert!(ohne.startpult.seit(0).is_none(), "und meldet nichts");
        waechter.abort();
    }
}
