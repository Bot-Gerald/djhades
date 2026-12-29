//! Die vier Lastjobs des Brokers für die Proben der Live-Reserve — nur im Test-Build, nur `std` und `tokio`.
//!
//! Die Reserve des Haushalts (`Grenzen::reserve_cpu_live`, eine von vier CPU-Einheiten) ist gemacht für den
//! Fall, dass die nicht hörbaren Klassen alles belegen, was sie bekommen. Um zu messen, was ein hörbarer
//! Abnehmer dann erlebt, braucht man diese Last: je ein Auftrag aus den vier Klassen, die der Haushalt nicht
//! hörbar nennt, jeder mit dem schlimmsten Einzelbedarf, den die Produktion für ihn anmeldet, jeder so lange
//! gehalten, bis der Test ihn freigibt. Die Probe am Vorhalt und die am echten Deck mit Key-Lock
//! (`server::ws::deck_transport_proben`) fahren dieselbe Last — darum steht sie hier und nicht zweimal dort.
#![allow(dead_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::broker::{Brokerfehler, Laufzeitbroker};
use super::{Bedarf, Jobklasse, MIB};

/// Die vier Lastklassen des Brokers mit dem schlimmsten Einzelbedarf (Bytes der Spitze), den die Produktion
/// für sie anmeldet.
pub(crate) const LASTEN: [(Jobklasse, u64); 4] = [
    // Wellenfenster: `WELLEN_ARBEIT_MAX_BYTES` (64 MiB) + `WELLEN_FASSUNGS_BYTES` (1 KiB), server/wellen.rs.
    (Jobklasse::SichtbareWelle, 64 * MIB + 1024),
    // Schnittexport: `schnitt::EXPORT_JOB_MAX_BYTES`.
    (Jobklasse::Export, 192 * MIB),
    // Analysefenster: `ANALYSE_ARBEIT_MAX_BYTES`, server/deck_stream.rs.
    (Jobklasse::Analyse, 96 * MIB),
    // Render: Spektrumdämpfung, `SPEKTRO_ARBEIT_MAX_BYTES`, ressourcen/spektrogramm.rs. Die Klasse `Modell` hat in
    // der Produktion keinen Aufrufer (Tonhöhe und Trennung laufen als `Analyse`); sie zählt hier als vierte Quelle
    // von Last, weil jede Klasse einen Lauf zugleich darf: mehr als vier Lastjobs gibt es nicht.
    (Jobklasse::Modell, 96 * MIB),
];

/// Der Haushalt, wie ihn der Steuerpfad sieht: wie viele laufen, wie viele warten, wie viele CPU-Einheiten sind belegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lastbild {
    pub(crate) laufend: usize,
    pub(crate) wartend: usize,
    pub(crate) cpu_belegt: u16,
}

/// So steht der Haushalt, wenn die Reserve hält: drei Lastjobs laufen (die drei Einheiten, die Nicht-Live
/// belegen darf), der vierte wartet.
pub(crate) const MIT_RESERVE: Lastbild = Lastbild {
    laufend: 3,
    wartend: 1,
    cpu_belegt: 3,
};

pub(crate) fn lastbild(broker: &Laufzeitbroker) -> Lastbild {
    let b = broker.haushalt().bilanz();
    Lastbild {
        laufend: b.laufend,
        wartend: b.wartend,
        cpu_belegt: b.cpu_belegt,
    }
}

/// Wartet (höchstens zehn Sekunden) auf einen Zustand; verfehlt ihn der Haushalt, ist das ein Fehler der Probe.
/// Die Frist ist nur der Schutz vor dem Hängen, kein Maß: Auf einem Rechner, der nebenher baut, braucht die
/// Analyse eines frisch geladenen Tracks (sie läuft im selben Broker) länger als zwei Sekunden.
pub(crate) async fn warte_bis(pruefung: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !pruefung() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("Zustand rechtzeitig erreicht");
}

/// Die vier Lastjobs: Sie halten ihre Einheiten, bis `frei` gesetzt ist.
pub(crate) struct Last {
    frei: Arc<AtomicBool>,
    begonnen: Arc<AtomicUsize>,
    aufgaben: Vec<tokio::task::JoinHandle<Result<(), Brokerfehler>>>,
}

impl Last {
    /// Meldet die vier Lastjobs am Broker an (jeder in seiner Klasse, eine CPU- und eine I/O-Einheit).
    pub(crate) fn anmelden(broker: &Laufzeitbroker) -> Self {
        let frei = Arc::new(AtomicBool::new(false));
        let begonnen = Arc::new(AtomicUsize::new(0));
        let aufgaben = LASTEN
            .iter()
            .map(|&(klasse, bytes_spitze)| {
                let (broker, frei, begonnen) =
                    (broker.clone(), Arc::clone(&frei), Arc::clone(&begonnen));
                tokio::spawn(async move {
                    let bedarf = Bedarf {
                        klasse,
                        cpu_einheiten: 1,
                        io_einheiten: 1,
                        bytes_spitze,
                        bytes_ergebnis_max: 0,
                        ergebnis: None,
                        absicht: None,
                    };
                    broker
                        .ausfuehren(bedarf, move |schein| {
                            begonnen.fetch_add(1, Ordering::AcqRel);
                            while !frei.load(Ordering::Acquire) && !schein.soll_abbrechen() {
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            Ok::<(), String>(())
                        })
                        .await
                })
            })
            .collect();
        Self {
            frei,
            begonnen,
            aufgaben,
        }
    }

    /// Wie viele der vier Lastjobs ihre Arbeit begonnen haben. Mit der Reserve sind es drei, solange die Last
    /// steht: Der vierte wartet, weil die vierte Einheit dem hörbaren Abnehmer gehört. Anders als das Haushaltsbild
    /// zählt das nur die Last — ein Deck, das nebenher eigene Blöcke holt, verändert es nicht.
    pub(crate) fn begonnen(&self) -> usize {
        self.begonnen.load(Ordering::Acquire)
    }

    /// Gibt die Lastjobs frei und wartet, bis alle Worker zurück sind.
    pub(crate) async fn beenden(mut self) {
        self.frei.store(true, Ordering::Release);
        for aufgabe in self.aufgaben.drain(..) {
            let _ = aufgabe.await;
        }
    }
}

impl Drop for Last {
    fn drop(&mut self) {
        self.frei.store(true, Ordering::Release);
    }
}

/// Wartet, bis der Haushalt steht: alle vier angemeldet, die erlaubten gestartet. Der Dispatcher startet in einer
/// Schleife, was starten darf, und braucht dafür Mikrosekunden.
pub(crate) async fn last_steht(
    broker: &Laufzeitbroker,
    last: &Last,
    erwartet_laufend: usize,
) -> Lastbild {
    warte_bis(|| {
        let b = broker.haushalt().bilanz();
        b.laufend + b.wartend == LASTEN.len()
    })
    .await;
    warte_bis(|| last.begonnen.load(Ordering::Acquire) >= erwartet_laufend).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    lastbild(broker)
}
