//! Die laufenden Exporte der Engine.
//!
//! Ein Export gehört der Engine, nicht dem Fenster. Die Verbindung, die ihn bestellt hat, kann zugehen,
//! neu laden oder abstürzen: Die Arbeit läuft weiter, die Datei entsteht und landet, wo sie hingehört
//! (`rendere_schnitt` und `rendere_muster` sind `tokio::spawn`-Aufgaben ohne Bezug zur Verbindung). Dieses
//! Verzeichnis macht den Export auffindbar und abbrechbar: Jeder Export bekommt beim Eintreffen des
//! Befehls eine Nummer der Engine (`exportId`).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::broadcast;

use crate::server::protocol::{Event, ExportArt, ExportStatus};

/// Wie viele Ereignisse ein Empfänger hinterherhinken darf, bevor ihm welche fehlen. Wer sie verpasst, liest den
/// Stand im Statusbericht: Fortschritt darf verlorengehen, das Ende steht dort als fehlender Eintrag.
const KAPAZITAET: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::server) enum Abbruchgrund {
    /// Jemand hat es verlangt (`exportAbbrechen`).
    Ausdruecklich,
    EngineEnde,
}

impl Abbruchgrund {
    /// Das Wort auf der Leitung (`grund` in `exportAbgebrochen`).
    pub(in crate::server) fn wort(self) -> &'static str {
        match self {
            Self::Ausdruecklich => "ausdruecklich",
            Self::EngineEnde => "engineEnde",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::server) enum AbbruchErgebnis {
    Angenommen,
    /// Nichts geändert.
    Beendet,
    /// Nichts geändert.
    Unbekannt,
}

impl AbbruchErgebnis {
    /// Das Wort auf der Leitung (`ergebnis` in `exportAbbruch`).
    pub(in crate::server) fn wort(self) -> &'static str {
        match self {
            Self::Angenommen => "angenommen",
            Self::Beendet => "beendet",
            Self::Unbekannt => "unbekannt",
        }
    }
}

#[derive(Debug)]
struct Eintrag {
    export_id: u64,
    art: ExportArt,
    sitzung: u32,
    auftrag: u32,
    anteil: f32,
    abbruch: Arc<AtomicBool>,
    grund: Option<Abbruchgrund>,
}

#[derive(Debug)]
struct Innen {
    /// Die nächste Nummer. Sie beginnt bei 1: Die 0 ist nie ein Export (ein Feld, das fehlt, liest sich als 0).
    naechste: AtomicU64,
    liste: Mutex<Vec<Eintrag>>,
    ereignisse: broadcast::Sender<Event>,
}

/// Das Verzeichnis der laufenden Exporte, eines je Engine (im `AppState`).
#[derive(Debug, Clone)]
pub(in crate::server) struct ExportRegister {
    innen: Arc<Innen>,
}

impl ExportRegister {
    pub(in crate::server) fn neu() -> Self {
        let (sender, _) = broadcast::channel(KAPAZITAET);
        Self {
            innen: Arc::new(Innen {
                naechste: AtomicU64::new(1),
                liste: Mutex::new(Vec::new()),
                ereignisse: sender,
            }),
        }
    }

    fn liste(&self) -> MutexGuard<'_, Vec<Eintrag>> {
        self.innen
            .liste
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    fn senden(&self, ereignis: Event) {
        // `Err` heißt nur: Gerade hört niemand zu. Ein Export hängt nicht daran.
        let _ = self.innen.ereignisse.send(ereignis);
    }

    pub(in crate::server) fn melde_an_alle(&self, ereignis: Event) {
        self.senden(ereignis);
    }

    /// Ein Empfänger für die Ereignisse aller Exporte — eine je Verbindung.
    pub(in crate::server) fn abonnieren(&self) -> broadcast::Receiver<Event> {
        self.innen.ereignisse.subscribe()
    }

    /// Meldet einen Export an: Nummer, Eintrag im Verzeichnis, `exportGestartet` an alle. Gerufen beim
    /// Eintreffen des Befehls, noch vor der Zulassung im Haushalt — ein Export, der auf seinen Platz wartet,
    /// ist schon einer.
    pub(in crate::server) fn starte(
        &self,
        art: ExportArt,
        sitzung: u32,
        auftrag: u32,
    ) -> ExportLauf {
        let export_id = self.innen.naechste.fetch_add(1, Ordering::Relaxed);
        let abbruch = Arc::new(AtomicBool::new(false));
        self.liste().push(Eintrag {
            export_id,
            art,
            sitzung,
            auftrag,
            anteil: 0.0,
            abbruch: Arc::clone(&abbruch),
            grund: None,
        });
        self.senden(Event::ExportGestartet {
            export_id,
            art,
            sitzung,
            auftrag,
        });
        ExportLauf(Arc::new(LaufInnen {
            register: self.clone(),
            export_id,
            art,
            sitzung,
            abbruch,
            bereinigung_gescheitert: Mutex::new(None),
        }))
    }

    /// Fordert den Abbruch eines Exports an: Die Fahne steht, `exportAbgebrochen` (die Quittung) geht sofort an
    /// alle — beim ersten Wunsch, ein zweiter ändert nichts. Die Arbeit läuft kooperativ aus; der Eintrag bleibt
    /// bis zu ihrem wirklichen Ende.
    pub(in crate::server) fn abbrechen(
        &self,
        export_id: u64,
        grund: Abbruchgrund,
    ) -> AbbruchErgebnis {
        let quittung = {
            let mut liste = self.liste();
            liste
                .iter_mut()
                .find(|e| e.export_id == export_id)
                .map(|e| {
                    e.abbruch.store(true, Ordering::Release);
                    let erstes_mal = e.grund.is_none();
                    let grund = *e.grund.get_or_insert(grund);
                    (
                        erstes_mal,
                        Event::ExportAbgebrochen {
                            export_id,
                            art: e.art,
                            sitzung: e.sitzung,
                            grund: grund.wort(),
                            beendet: false,
                        },
                    )
                })
        };
        match quittung {
            Some((erstes_mal, ereignis)) => {
                if erstes_mal {
                    self.senden(ereignis);
                }
                AbbruchErgebnis::Angenommen
            }
            None if export_id != 0 && export_id < self.innen.naechste.load(Ordering::Relaxed) => {
                AbbruchErgebnis::Beendet
            }
            None => AbbruchErgebnis::Unbekannt,
        }
    }

    /// Fordert den Abbruch aller laufenden Exporte an — das Ende der Engine.
    pub(in crate::server) fn alle_abbrechen(&self, grund: Abbruchgrund) -> usize {
        let nummern: Vec<u64> = self.liste().iter().map(|e| e.export_id).collect();
        nummern
            .into_iter()
            .filter(|n| self.abbrechen(*n, grund) == AbbruchErgebnis::Angenommen)
            .count()
    }

    /// Die laufenden Exporte, wie der Statusbericht sie nennt.
    pub(in crate::server) fn stand(&self) -> Vec<ExportStatus> {
        self.liste()
            .iter()
            .map(|e| ExportStatus {
                export_id: e.export_id,
                art: e.art,
                anteil: e.anteil,
                sitzung: e.sitzung,
                auftrag: e.auftrag,
                abbruch: e.grund.is_some(),
            })
            .collect()
    }

    #[cfg(test)]
    pub(in crate::server) fn laufende(&self) -> usize {
        self.liste().len()
    }
}

#[derive(Debug)]
struct LaufInnen {
    register: ExportRegister,
    export_id: u64,
    art: ExportArt,
    sitzung: u32,
    abbruch: Arc<AtomicBool>,
    bereinigung_gescheitert: Mutex<Option<String>>,
}

impl Drop for LaufInnen {
    /// Der letzte Griff fällt: Der Export ist zu Ende — die Arbeit ist zurückgekehrt (ihr Griff steckt in der
    /// Closure des Brokers und fällt mit ihr) und das letzte Ereignis ist gesendet (der Griff des Wartenden fällt
    /// danach). Auch ein verworfener Wartender oder ein Panic in der Arbeit lässt keinen Eintrag zurück.
    fn drop(&mut self) {
        let nummer = self.export_id;
        self.register.liste().retain(|e| e.export_id != nummer);
    }
}

/// Der Griff auf einen laufenden Export — klonbar: Eine Hälfte geht in die Arbeit (`soll_abbrechen`,
/// `fortschritt`), die andere bleibt beim Warten (das letzte Ereignis). Der Eintrag im Verzeichnis fällt mit dem
/// letzten Griff.
#[derive(Debug, Clone)]
pub(in crate::server) struct ExportLauf(Arc<LaufInnen>);

impl ExportLauf {
    /// Die Nummer der Engine — im Betrieb steht sie in den Ereignissen, die dieses Verzeichnis selbst sendet; die
    /// Proben lesen sie hier.
    pub(in crate::server) fn export_id(&self) -> u64 {
        self.0.export_id
    }

    /// Ob der Abbruch angefordert ist — die Arbeit fragt es an jedem Prüfpunkt, neben dem Schein des Haushalts.
    pub(in crate::server) fn soll_abbrechen(&self) -> bool {
        self.0.abbruch.load(Ordering::Acquire)
    }

    /// Tatsachliche Temp-/Ruecknahmefehler duerfen einen Cancel nicht quittieren.
    /// Private Marke vor der Typausloeschung des Brokers; auf der Leitung steht sie
    /// nicht.
    pub(in crate::server) fn melde_bereinigungsfehler(&self, grund: String) {
        *self
            .0
            .bereinigung_gescheitert
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(grund);
    }

    /// Meldet den Fortschritt: Der Anteil geht ins Verzeichnis (Statusbericht) und als `exportFortschritt` an alle.
    /// Gedrosselt wird vom Aufrufer (5 %).
    pub(in crate::server) fn fortschritt(&self, anteil: f32) {
        self.fortschritt_innen(anteil, None);
    }

    pub(in crate::server) fn fortschritt_frames(&self, anteil: f32, frames: u64, gesamt: u64) {
        self.fortschritt_innen(anteil, Some((frames, gesamt)));
    }

    fn fortschritt_innen(&self, anteil: f32, frames: Option<(u64, u64)>) {
        let nummer = self.0.export_id;
        if let Some(e) = self
            .0
            .register
            .liste()
            .iter_mut()
            .find(|e| e.export_id == nummer)
        {
            e.anteil = anteil;
        }
        self.0.register.senden(Event::ExportFortschritt {
            export_id: nummer,
            art: self.0.art,
            sitzung: self.0.sitzung,
            anteil,
            frames: frames.map(|f| f.0),
            frames_gesamt: frames.map(|f| f.1),
        });
    }

    fn grund(&self) -> &'static str {
        let nummer = self.0.export_id;
        self.0
            .register
            .liste()
            .iter()
            .find(|e| e.export_id == nummer)
            .and_then(|e| e.grund)
            .unwrap_or(Abbruchgrund::Ausdruecklich)
            .wort()
    }

    /// Meldet das Ergebnis der Arbeit an alle Verbindungen — aus derselben Antwort, die die bestellende
    /// Verbindung bekommt: eine fertige Datei als `exportFertig`; ein Fehler nach angefordertem Abbruch als
    /// `exportAbgebrochen` mit `beendet: true` (die Arbeit ist zu Ende, Teil-Dateien sind weg); jeder andere Fehler
    /// als `exportFehler`. Kam der Abbruch zu spät und die Datei liegt, ist es `exportFertig`: Nichts ist
    /// abgebrochen.
    pub(in crate::server) fn melde_ergebnis(&self, antwort: &Event) {
        let (export_id, art, sitzung) = (self.0.export_id, self.0.art, self.0.sitzung);
        let bereinigung = self
            .0
            .bereinigung_gescheitert
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let ereignis = match antwort {
            Event::SchnittFertig { pfad, dauer_s, .. }
            | Event::SeqGerendert { pfad, dauer_s, .. } => Event::ExportFertig {
                export_id,
                art,
                sitzung,
                pfad: pfad.clone(),
                dauer_s: *dauer_s,
            },
            Event::Error { code, message, .. } => {
                if self.soll_abbrechen() && bereinigung.is_none() {
                    Event::ExportAbgebrochen {
                        export_id,
                        art,
                        sitzung,
                        grund: self.grund(),
                        beendet: true,
                    }
                } else {
                    Event::ExportFehler {
                        export_id,
                        art,
                        sitzung,
                        code: *code,
                        message: match &bereinigung {
                            Some(grund) if !message.contains(grund) => {
                                format!("{message}; {grund}")
                            }
                            _ => message.clone(),
                        },
                    }
                }
            }
            _ => return,
        };
        self.0.register.senden(ereignis);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::protocol::ErrorCode;

    fn naechstes(h: &mut broadcast::Receiver<Event>) -> Event {
        h.try_recv().expect("ein Ereignis")
    }

    /// Die Quittung kommt binnen einer Sekunde, und das Budget wird erst mit dem wirklichen Workerende frei — am
    /// echten Haushalt: Die Arbeit läuft im Broker (`Laufzeitbroker::ausfuehren`, Klasse Export, Bedarf 1 MiB) und
    /// fragt die Fahne neben dem Schein. Nach dem Abbruch sieht sie sie, hält aber ihr Budget, bis der Test sie
    /// gehen lässt: Zu diesem Zeitpunkt ist die Quittung längst da, und der Haushalt hat noch ein laufendes
    /// Ding, 1 MiB und eine I/O-Einheit belegt; der Export steht mit `abbruch` im Bericht. Erst nach der Rückkehr
    /// der Arbeit ist alles frei, und der Eintrag fällt mit dem letzten Griff.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn die_quittung_kommt_sofort_und_das_budget_wird_erst_mit_dem_workerende_frei() {
        use crate::ressourcen::broker::Laufzeitbroker;
        use crate::ressourcen::{Bedarf, Jobklasse};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let broker = Laufzeitbroker::speicherschonend();
        let r = ExportRegister::neu();
        let mut hoerer = r.abonnieren();
        let lauf = r.starte(ExportArt::Schnitt, 7, 3);
        let nummer = lauf.export_id();
        let (laeuft_tx, laeuft_rx) = mpsc::channel::<()>();
        let (frei_tx, frei_rx) = mpsc::channel::<()>();
        let arbeits_lauf = lauf.clone();
        let broker_der_aufgabe = broker.clone();
        let aufgabe = tokio::spawn(async move {
            broker_der_aufgabe
                .ausfuehren(
                    Bedarf {
                        klasse: Jobklasse::Export,
                        cpu_einheiten: 1,
                        io_einheiten: 1,
                        bytes_spitze: 1 << 20,
                        bytes_ergebnis_max: 0,
                        ergebnis: None,
                        absicht: None,
                    },
                    move |schein| {
                        laeuft_tx.send(()).expect("Test lebt");
                        // Kooperativ, wie `exportiere_mit_abbruch`: die Fahne neben dem Schein.
                        while !(schein.soll_abbrechen() || arbeits_lauf.soll_abbrechen()) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        // Die Fahne ist gesehen — und die Arbeit hält ihr Budget, bis der Test sie gehen lässt.
                        let _ = frei_rx.recv_timeout(Duration::from_secs(10));
                        Err::<(), String>("Export abgebrochen".to_string())
                    },
                )
                .await
        });
        laeuft_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("die Arbeit läuft");
        let bilanz = broker.haushalt().bilanz();
        assert_eq!(bilanz.laufend, 1, "die Arbeit läuft im Haushalt");
        assert!(bilanz.bytes_belegt >= 1 << 20, "ihr Budget ist belegt");

        // Der Abbruch.
        let t0 = Instant::now();
        assert_eq!(
            r.abbrechen(nummer, Abbruchgrund::Ausdruecklich),
            AbbruchErgebnis::Angenommen
        );
        assert!(matches!(
            hoerer.recv().await,
            Ok(Event::ExportGestartet { .. })
        ));
        let quittung = tokio::time::timeout(Duration::from_secs(1), hoerer.recv())
            .await
            .expect("die Quittung kommt binnen einer Sekunde")
            .expect("ein Ereignis");
        assert!(matches!(
            quittung,
            Event::ExportAbgebrochen {
                sitzung: 7,
                grund: "ausdruecklich",
                beendet: false,
                ..
            }
        ));
        assert!(t0.elapsed() < Duration::from_secs(1));

        // Die Arbeit hat die Fahne gesehen und ist noch nicht zurückgekehrt: Budget und Eintrag stehen.
        tokio::time::sleep(Duration::from_millis(150)).await;
        let bilanz = broker.haushalt().bilanz();
        assert_eq!(bilanz.laufend, 1, "die Arbeit läuft noch: nichts ist frei");
        assert!(bilanz.bytes_belegt >= 1 << 20, "das Budget bleibt belegt");
        assert_eq!(bilanz.io_belegt, 1, "die I/O-Einheit bleibt belegt");
        assert!(!aufgabe.is_finished(), "die Arbeit ist nicht zurückgekehrt");
        assert!(
            r.stand()[0].abbruch,
            "der Export steht mit `abbruch` im Bericht"
        );

        // Jetzt endet die Arbeit.
        frei_tx.send(()).expect("die Arbeit wartet");
        let ergebnis = aufgabe.await.expect("Aufgabe");
        assert!(ergebnis.is_err(), "abgebrochen, keine Datei");
        let t1 = Instant::now();
        loop {
            let b = broker.haushalt().bilanz();
            if b.laufend == 0 && b.bytes_belegt == 0 && b.cpu_belegt == 0 && b.io_belegt == 0 {
                break;
            }
            assert!(
                t1.elapsed() < Duration::from_secs(2),
                "Das Budget ist nach dem Workerende nicht frei: laufend {}, Bytes {}",
                b.laufend,
                b.bytes_belegt
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Der Wartende hält noch seinen Griff (er sendet das letzte Ereignis); mit ihm fällt der Eintrag.
        assert_eq!(r.laufende(), 1);
        drop(lauf);
        assert_eq!(r.laufende(), 0);
    }

    /// Der Eintrag fällt nicht, wenn nur der Wartende fertig ist, solange die Arbeit noch einen Griff hält
    /// (die Freigabe geschieht mit dem Workerende).
    #[test]
    fn jeder_export_hat_seine_nummer_und_lebt_bis_zum_letzten_griff() {
        let r = ExportRegister::neu();
        let mut hoerer = r.abonnieren();
        let a = r.starte(ExportArt::Schnitt, 1, 5);
        let b = r.starte(ExportArt::Muster, 2, 5);
        assert_ne!(
            a.export_id(),
            b.export_id(),
            "dieselbe Befehlsnummer, zwei Exporte"
        );
        assert_eq!(r.laufende(), 2);
        assert!(
            matches!(naechstes(&mut hoerer), Event::ExportGestartet { export_id, sitzung: 1, auftrag: 5, .. } if export_id == a.export_id())
        );
        assert!(
            matches!(naechstes(&mut hoerer), Event::ExportGestartet { export_id, sitzung: 2, auftrag: 5, art: ExportArt::Muster } if export_id == b.export_id())
        );

        // Die Arbeit hält einen Griff, der Wartende gibt seinen ab: Der Eintrag bleibt.
        let arbeit = a.clone();
        drop(a);
        assert_eq!(r.laufende(), 2, "die Arbeit läuft noch");
        assert_eq!(
            r.stand().iter().map(|e| e.sitzung).collect::<Vec<_>>(),
            vec![1, 2]
        );
        // Mit der Arbeit endet der Eintrag.
        drop(arbeit);
        assert_eq!(r.laufende(), 1);
        drop(b);
        assert_eq!(r.laufende(), 0);
        assert!(r.stand().is_empty());
    }

    /// Der Abbruch setzt die Fahne, quittiert sofort an alle und ändert bei einer fremden Nummer nichts:
    /// `angenommen` für einen laufenden Export.
    #[test]
    fn der_abbruch_quittiert_an_alle_und_eine_fremde_nummer_aendert_nichts() {
        let r = ExportRegister::neu();
        let mut erster = r.abonnieren();
        let mut zweiter = r.abonnieren();
        let lauf = r.starte(ExportArt::Schnitt, 4, 9);
        let nr = lauf.export_id();
        let _ = naechstes(&mut erster);
        let _ = naechstes(&mut zweiter);
        assert!(!lauf.soll_abbrechen());

        assert_eq!(
            r.abbrechen(nr, Abbruchgrund::Ausdruecklich),
            AbbruchErgebnis::Angenommen
        );
        assert!(lauf.soll_abbrechen(), "die Fahne steht");
        for hoerer in [&mut erster, &mut zweiter] {
            match naechstes(hoerer) {
                Event::ExportAbgebrochen {
                    export_id,
                    sitzung: 4,
                    grund: "ausdruecklich",
                    beendet: false,
                    ..
                } => assert_eq!(export_id, nr),
                anderes => panic!("erwartet die Quittung, bekam {anderes:?}"),
            }
        }
        // Ein zweiter Wunsch ändert nichts und quittiert nicht noch einmal.
        assert_eq!(
            r.abbrechen(nr, Abbruchgrund::EngineEnde),
            AbbruchErgebnis::Angenommen
        );
        assert!(erster.try_recv().is_err(), "keine zweite Quittung");
        assert!(
            r.stand()[0].abbruch,
            "der Export steht bis zum Ende der Arbeit im Bericht, mit `abbruch`"
        );

        // Zu Ende: nichts mehr zu ändern.
        drop(lauf);
        assert_eq!(
            r.abbrechen(nr, Abbruchgrund::Ausdruecklich),
            AbbruchErgebnis::Beendet
        );
        assert_eq!(
            r.abbrechen(nr + 100, Abbruchgrund::Ausdruecklich),
            AbbruchErgebnis::Unbekannt
        );
        assert_eq!(
            r.abbrechen(0, Abbruchgrund::Ausdruecklich),
            AbbruchErgebnis::Unbekannt
        );
        assert!(
            erster.try_recv().is_err(),
            "eine fremde Nummer sagt nichts an alle"
        );
    }

    /// Das Ende der Engine bricht jeden Export ab, mit dem Grund `engineEnde`. Ein Export, der schon abgebrochen
    /// wird, zählt nicht doppelt.
    #[test]
    fn das_ende_der_engine_bricht_alle_exporte_ab() {
        let r = ExportRegister::neu();
        let mut hoerer = r.abonnieren();
        let a = r.starte(ExportArt::Schnitt, 1, 1);
        let b = r.starte(ExportArt::Muster, 1, 2);
        for _ in 0..2 {
            let _ = naechstes(&mut hoerer);
        }
        assert_eq!(r.alle_abbrechen(Abbruchgrund::EngineEnde), 2);
        assert!(a.soll_abbrechen() && b.soll_abbrechen());
        for _ in 0..2 {
            assert!(matches!(
                naechstes(&mut hoerer),
                Event::ExportAbgebrochen {
                    grund: "engineEnde",
                    beendet: false,
                    ..
                }
            ));
        }
        assert_eq!(
            r.alle_abbrechen(Abbruchgrund::EngineEnde),
            2,
            "sie laufen noch, der Wunsch gilt weiter"
        );
        drop((a, b));
        assert_eq!(
            r.alle_abbrechen(Abbruchgrund::EngineEnde),
            0,
            "nichts mehr da"
        );
    }

    /// Das Ergebnis geht an alle — aus derselben Antwort, die die bestellende Verbindung bekommt: eine Datei als
    /// `exportFertig`, ein Fehler als `exportFehler`, ein Fehler nach angefordertem Abbruch als
    /// `exportAbgebrochen` mit `beendet: true`. Kontrolle: Kam der Abbruch zu spät und die Datei liegt, ist es
    /// `exportFertig` und nichts ist abgebrochen.
    #[test]
    fn das_ergebnis_geht_an_alle_und_ein_zu_spaeter_abbruch_aendert_die_datei_nicht() {
        let fehler = |text: &str| Event::Error {
            id: Some(1),
            code: ErrorCode::LadeFehler,
            message: text.to_string(),
        };
        let fertig = Event::SchnittFertig {
            id: 1,
            pfad: "C:/daten/schnitt.wav".to_string(),
            dauer_s: 12.5,
            spitze: 0.5,
            dateien: Vec::new(),

            master_auftrag: None,
            ziel: None,
            bereich: None,
        };
        let r = ExportRegister::neu();
        let mut hoerer = r.abonnieren();

        // Fertig.
        let lauf = r.starte(ExportArt::Schnitt, 3, 1);
        let _ = naechstes(&mut hoerer);
        lauf.fortschritt(0.5);
        lauf.melde_ergebnis(&fertig);
        assert!(
            matches!(naechstes(&mut hoerer), Event::ExportFortschritt { anteil, .. } if anteil == 0.5)
        );
        match naechstes(&mut hoerer) {
            Event::ExportFertig {
                sitzung: 3,
                pfad,
                dauer_s,
                ..
            } => {
                assert_eq!(pfad, "C:/daten/schnitt.wav");
                assert_eq!(dauer_s, 12.5);
            }
            anderes => panic!("erwartet exportFertig, bekam {anderes:?}"),
        }
        assert_eq!(r.stand()[0].anteil, 0.5, "der Anteil steht im Bericht");
        drop(lauf);

        // Fehler ohne Abbruch.
        let lauf = r.starte(ExportArt::Muster, 3, 2);
        let _ = naechstes(&mut hoerer);
        lauf.melde_ergebnis(&fehler("Platte voll"));
        assert!(
            matches!(naechstes(&mut hoerer), Event::ExportFehler { message, .. } if message == "Platte voll")
        );
        drop(lauf);

        // Fehler nach angefordertem Abbruch: abgebrochen, beendet.
        let lauf = r.starte(ExportArt::Schnitt, 3, 3);
        let nr = lauf.export_id();
        let _ = naechstes(&mut hoerer);
        let _ = r.abbrechen(nr, Abbruchgrund::Ausdruecklich);
        let _ = naechstes(&mut hoerer); // die Quittung
        lauf.melde_ergebnis(&fehler("Arbeitsfehler: Export abgebrochen"));
        assert!(matches!(
            naechstes(&mut hoerer),
            Event::ExportAbgebrochen {
                grund: "ausdruecklich",
                beendet: true,
                ..
            }
        ));
        drop(lauf);

        // Kontrolle: zu spät abgebrochen, die Datei liegt.
        let lauf = r.starte(ExportArt::Schnitt, 3, 4);
        let nr = lauf.export_id();
        let _ = naechstes(&mut hoerer);
        let _ = r.abbrechen(nr, Abbruchgrund::Ausdruecklich);
        let _ = naechstes(&mut hoerer);
        lauf.melde_ergebnis(&fertig);
        assert!(
            matches!(naechstes(&mut hoerer), Event::ExportFertig { .. }),
            "die Datei liegt: Nichts ist abgebrochen"
        );
        assert!(hoerer.try_recv().is_err());
    }
    #[cfg(windows)]
    #[test]
    fn echter_temp_cleanupfehler_bleibt_auch_nach_cancel_ein_exportfehler() {
        use std::cell::{Cell, RefCell};
        use std::os::windows::fs::OpenOptionsExt;
        let ordner =
            std::env::temp_dir().join(format!("hades-wire-cleanup-{}", std::process::id()));
        std::fs::create_dir_all(&ordner).unwrap();
        let ziel = ordner.join("alt.wav");
        std::fs::write(&ziel, b"alt").unwrap();
        let register = ExportRegister::neu();
        let mut hoerer = register.abonnieren();
        let lauf = register.starte(ExportArt::Muster, 11, 9123);
        let nr = lauf.export_id();
        let _ = naechstes(&mut hoerer);
        assert_eq!(
            register.abbrechen(nr, Abbruchgrund::Ausdruecklich),
            AbbruchErgebnis::Angenommen
        );
        assert!(matches!(
            naechstes(&mut hoerer),
            Event::ExportAbgebrochen { beendet: false, .. }
        ));
        let halter = RefCell::new(None::<std::fs::File>);
        let temp = RefCell::new(None::<std::path::PathBuf>);
        let markiert = Cell::new(false);
        let e: Result<(), String> =
            crate::ressourcen::schreibweg::ersetzend_schreiben_mit_bereinigung(
                &ziel,
                |p| {
                    std::fs::write(p, b"halb").unwrap();
                    *halter.borrow_mut() = Some(
                        std::fs::OpenOptions::new()
                            .read(true)
                            .share_mode(1 | 2)
                            .open(p)
                            .unwrap(),
                    );
                    *temp.borrow_mut() = Some(p.to_path_buf());
                    Err("Musterexport abgebrochen".into())
                },
                |e| e.to_string(),
                |p, e| {
                    markiert.set(true);
                    lauf.melde_bereinigungsfehler(format!("{}: {e}", p.display()));
                },
            );
        let message = e.unwrap_err();
        assert!(markiert.get());
        assert!(message.contains("Tempbereinigung fehlgeschlagen"));
        assert_eq!(std::fs::read(&ziel).unwrap(), b"alt");
        assert!(temp.borrow().as_ref().unwrap().exists());
        lauf.melde_ergebnis(&Event::Error {
            id: Some(9123),
            code: ErrorCode::LadeFehler,
            message: message.clone(),
        });
        assert!(
            matches!(naechstes(&mut hoerer),Event::ExportFehler { export_id,sitzung:11,message:m,.. } if export_id==nr && m==message)
        );
        assert!(
            hoerer.try_recv().is_err(),
            "kein falscher sauberer terminaler Cancel"
        );
        halter.borrow_mut().take();
        std::fs::remove_file(temp.borrow().as_ref().unwrap()).unwrap();
        drop(lauf);
        // Positive Kontrolle: wirklicher Cancel mit erfolgreichem Tempcleanup bleibt beendet=true.
        let gut = register.starte(ExportArt::Muster, 11, 9124);
        let nr = gut.export_id();
        let _ = naechstes(&mut hoerer);
        let _ = register.abbrechen(nr, Abbruchgrund::Ausdruecklich);
        let _ = naechstes(&mut hoerer);
        let e: Result<(), String> =
            crate::ressourcen::schreibweg::ersetzend_schreiben_mit_bereinigung(
                &ziel,
                |p| {
                    std::fs::write(p, b"halb").unwrap();
                    Err("Musterexport abgebrochen".into())
                },
                |e| e.to_string(),
                |p, e| gut.melde_bereinigungsfehler(format!("{}: {e}", p.display())),
            );
        gut.melde_ergebnis(&Event::Error {
            id: Some(9124),
            code: ErrorCode::LadeFehler,
            message: e.unwrap_err(),
        });
        assert!(
            matches!(naechstes(&mut hoerer),Event::ExportAbgebrochen { export_id,beendet:true,.. } if export_id==nr)
        );
        assert_eq!(std::fs::read(&ziel).unwrap(), b"alt");
        drop(gut);
        std::fs::remove_dir_all(ordner).unwrap();
    }

    fn muster_commit_wav(pfad: &std::path::Path, pcm: &[f32]) -> Result<(), String> {
        let mut wav =
            crate::aufnahme::WavSchreiber::neu(pfad, 48_000, 2).map_err(|e| e.to_string())?;
        wav.schreibe(pcm).map_err(|e| e.to_string())?;
        wav.sichere().map_err(|e| e.to_string())
    }

    #[test]
    fn muster_cancel_waehrend_der_schreibfolge_erhaelt_altziel_und_quittiert_workerende() {
        use std::sync::mpsc;
        use std::time::Duration;

        let ordner = crate::testordner::Testordner::neu("muster-commit-cancel");
        let ziel = ordner.join("alt.wav");
        muster_commit_wav(&ziel, &[0.25, -0.5, 0.125, -0.25]).unwrap();
        let alt = std::fs::read(&ziel).unwrap();
        let register = ExportRegister::neu();
        let mut hoerer = register.abonnieren();
        let lauf = register.starte(ExportArt::Muster, 19, 9141);
        let nr = lauf.export_id();
        let _ = naechstes(&mut hoerer);

        // Wirklich dasselbe Schloss wie ein konkurrierender Export: Solange
        // dieser Griff lebt, darf der zweite Writer seine fertige Temp nicht ersetzen.
        let folge = crate::ressourcen::schreibweg::schreibfolge().unwrap();
        let (fertig_tx, fertig_rx) = mpsc::channel();
        let (ende_tx, ende_rx) = mpsc::channel();
        let arbeits_lauf = lauf.clone();
        let arbeits_ziel = ziel.clone();
        let worker = std::thread::spawn(move || {
            let result: Result<(), String> =
                crate::ressourcen::schreibweg::ersetzend_schreiben_mit_abbruch(
                    &arbeits_ziel,
                    &mut || arbeits_lauf.soll_abbrechen(),
                    |temp, abbrechen| {
                        if abbrechen() {
                            return Err("Musterexport abgebrochen".into());
                        }
                        muster_commit_wav(temp, &[0.75, -0.125, 0.5, -0.25])?;
                        fertig_tx.send(temp.to_path_buf()).unwrap();
                        Ok(())
                    },
                    |e| e.to_string(),
                    || "Musterexport abgebrochen".to_string(),
                    |p, e| arbeits_lauf.melde_bereinigungsfehler(format!("{}: {e}", p.display())),
                );
            ende_tx.send(result.clone()).unwrap();
            result
        });
        let temp = fertig_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            std::fs::metadata(&temp).unwrap().len() > 44,
            "echte fertig geschriebene WAV"
        );
        assert_eq!(std::fs::read(&ziel).unwrap(), alt);
        assert!(
            matches!(
                ende_rx.recv_timeout(Duration::from_millis(40)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "der echte Writer muss am gehaltenen gemeinsamen Schloss warten"
        );
        assert_eq!(
            register.abbrechen(nr, Abbruchgrund::Ausdruecklich),
            AbbruchErgebnis::Angenommen
        );
        assert!(
            matches!(naechstes(&mut hoerer), Event::ExportAbgebrochen { export_id, beendet: false, .. } if export_id == nr)
        );
        assert!(
            ende_rx.try_recv().is_err(),
            "Cancel-Ack ist noch kein Workerende"
        );
        drop(folge);

        let result = ende_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(result, Err("Musterexport abgebrochen".to_string()));
        assert_eq!(worker.join().unwrap(), result);
        assert_eq!(
            std::fs::read(&ziel).unwrap(),
            alt,
            "Cancel VOR Rename bewahrt die Altbytes"
        );
        assert!(!temp.exists(), "tatsaechlich eigene Temp entfernt");
        assert_eq!(std::fs::read_dir(&*ordner).unwrap().count(), 1);
        lauf.melde_ergebnis(&Event::Error {
            id: Some(9141),
            code: ErrorCode::LadeFehler,
            message: result.unwrap_err(),
        });
        assert!(
            matches!(naechstes(&mut hoerer), Event::ExportAbgebrochen { export_id, sitzung: 19, beendet: true, .. } if export_id == nr)
        );
        assert!(hoerer.try_recv().is_err(), "kein falsches ExportFertig");
        drop(lauf);
        drop(register);
    }

    #[test]
    fn muster_commit_und_zu_spaeter_cancel_bleiben_ein_fertiger_export() {
        let ordner = crate::testordner::Testordner::neu("muster-commit-positiv");
        let ziel = ordner.join("beat.wav");
        muster_commit_wav(&ziel, &[0.25, -0.5]).unwrap();
        let register = ExportRegister::neu();
        let mut hoerer = register.abonnieren();
        for spaeter_cancel in [false, true] {
            let lauf = register.starte(ExportArt::Muster, 20, 9142);
            let nr = lauf.export_id();
            let _ = naechstes(&mut hoerer);
            let vorher = std::fs::read(&ziel).unwrap();
            let pcm = if spaeter_cancel {
                [0.75, -0.125]
            } else {
                [0.125, -0.25]
            };
            crate::ressourcen::schreibweg::ersetzend_schreiben_mit_abbruch(
                &ziel,
                &mut || lauf.soll_abbrechen(),
                |temp, _| muster_commit_wav(temp, &pcm),
                |e| e.to_string(),
                || "Musterexport abgebrochen".to_string(),
                |p, e| lauf.melde_bereinigungsfehler(format!("{}: {e}", p.display())),
            )
            .unwrap();
            assert_ne!(
                std::fs::read(&ziel).unwrap(),
                vorher,
                "wirklicher erfolgreicher Commit"
            );
            assert_eq!(std::fs::read_dir(&*ordner).unwrap().count(), 1);
            if spaeter_cancel {
                assert_eq!(
                    register.abbrechen(nr, Abbruchgrund::Ausdruecklich),
                    AbbruchErgebnis::Angenommen
                );
                assert!(
                    matches!(naechstes(&mut hoerer), Event::ExportAbgebrochen { export_id, beendet: false, .. } if export_id == nr)
                );
            }
            lauf.melde_ergebnis(&Event::SeqGerendert {
                id: 9142,
                stems: None,
                pfad: ziel.to_string_lossy().into_owned(),
                name: "beat.wav".into(),
                dauer_s: 1.0 / 48_000.0,
                spitze: 0.75,
                bpm: 120.0,
                endpruefung: None,
                familie: None,
                umfang: None,
            });
            assert!(
                matches!(naechstes(&mut hoerer), Event::ExportFertig { export_id, .. } if export_id == nr)
            );
            assert!(
                hoerer.try_recv().is_err(),
                "kein nachtraeglicher terminaler Cancel"
            );
            drop(lauf);
        }
    }
}
