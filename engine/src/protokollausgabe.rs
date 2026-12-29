//! Das Laufprotokoll: eine Zeile je Meldung, in die Tagesdatei und auf die Konsole.
//!
//! `info!`, `warn!` und die anderen Aufrufe gehören `tracing`; hier steht der Abnehmer dahinter. Er nimmt auch an, was fremde
//! Kisten über `log` sagen (cpal, symphonia).
//!
//! `2026-12-25T01:23:45.678901Z  INFO hades_engine::audio: Audio-Ausgabe läuft abtastrate=48000 cue="keins"`
//!
//! Jede Zeile geht fertig in einem Zug hinaus, ohne Puffer und ohne eigenen Thread: Was gemeldet ist, steht auch nach einem
//! Absturz in der Datei.

use std::fmt::{self, Write as _};
use std::io::Write as _;
use std::sync::Arc;

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Level, Metadata, Subscriber, span};

use crate::logdatei::{self, Tageslog};

/// Nimmt ab jetzt jede Meldung an; gehört an den Anfang von `main`. Was durchkommt, sagt `HADES_LOG` ([`Filter::lies`]); ohne
/// lesbare Angabe ist es alles ab `info`.
///
/// `tracing` ist zuerst dran: Solange es keinen Abnehmer hat, gibt es seine Meldungen an `log` weiter, sie stünden doppelt da.
pub fn starte() -> Result<(), String> {
    let filter = std::env::var("HADES_LOG")
        .ok()
        .and_then(|angabe| Filter::lies(&angabe))
        .unwrap_or_else(Filter::vorgabe);
    let feinste = filter.feinste();
    let protokoll = Arc::new(Protokoll {
        filter,
        datei: Tageslog::neu(),
        // Eine geschlossene Konsole nimmt der Datei nichts: Der Fehler endet hier.
        konsole: |zeile| drop(std::io::stdout().write_all(zeile)),
    });
    tracing::subscriber::set_global_default(Arc::clone(&protokoll)).map_err(|e| e.to_string())?;
    log::set_boxed_logger(Box::new(protokoll)).map_err(|e| e.to_string())?;
    // Beide Kisten nennen ihre Stufen gleich.
    log::set_max_level(
        feinste
            .to_string()
            .parse()
            .unwrap_or(log::LevelFilter::Trace),
    );
    Ok(())
}

/// Was durchkommt: je Regel der Anfang eines Ziels und die feinste Stufe. Der längste passende Anfang entscheidet; passt keiner,
/// bleibt die Meldung weg.
struct Filter(Vec<(String, LevelFilter)>);

impl Filter {
    fn vorgabe() -> Self {
        Self(vec![(String::new(), LevelFilter::INFO)])
    }

    /// Liest eine Angabe wie `warn,hades_engine::audio=debug`: durch Komma getrennt eine Stufe für alles, ein Ziel mit Stufe
    /// oder ein Ziel allein (dann jede Stufe). Stufen sind `off`, `error`, `warn`, `info`, `debug` und `trace`. Ist ein Teil
    /// unlesbar, gilt die ganze Angabe nicht.
    fn lies(angabe: &str) -> Option<Self> {
        let mut regeln: Vec<(String, LevelFilter)> = Vec::new();
        for teil in angabe.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            let (ziel, stufe) = match teil.split_once('=') {
                Some((_, "")) => return None,
                Some((ziel, stufe)) => (ziel, stufe.parse().ok()?),
                None => teil
                    .parse()
                    .map_or((teil, LevelFilter::TRACE), |stufe| ("", stufe)),
            };
            if !ziel
                .chars()
                .all(|z| z.is_alphanumeric() || matches!(z, '_' | ':' | '-'))
            {
                return None;
            }
            regeln.retain(|(bisher, _)| bisher != ziel);
            regeln.push((ziel.to_owned(), stufe));
        }
        regeln.sort_by_key(|(ziel, _)| std::cmp::Reverse(ziel.len()));
        (!regeln.is_empty()).then_some(Self(regeln))
    }

    fn laesst_durch(&self, ziel: &str, stufe: Level) -> bool {
        self.0
            .iter()
            .find(|(anfang, _)| ziel.starts_with(anfang.as_str()))
            .is_some_and(|(_, feinste)| stufe <= *feinste)
    }

    fn feinste(&self) -> LevelFilter {
        self.0
            .iter()
            .map(|(_, stufe)| *stufe)
            .max()
            .unwrap_or(LevelFilter::OFF)
    }
}

struct Protokoll {
    filter: Filter,
    datei: Tageslog,
    konsole: fn(&[u8]),
}

impl Protokoll {
    fn schreibe(&self, mut zeile: Zeile) {
        zeile.0.push('\n');
        let _ = (&self.datei).write_all(zeile.0.as_bytes());
        (self.konsole)(zeile.0.as_bytes());
    }
}

/// Eine Zeile im Bau. Steuerzeichen stehen ausgeschrieben da: Titel und Dateinamen stammen von fremden Rechnern und sollen
/// kein Terminal steuern.
struct Zeile(String);

impl Zeile {
    fn neu(stufe: Level, ziel: &str) -> Self {
        let kopf = format!("{} {stufe:>5} {ziel}: ", logdatei::zeitpunkt_iso());
        Self(kopf)
    }
}

impl fmt::Write for Zeile {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for zeichen in text.chars() {
            if zeichen.is_control() && !matches!(zeichen, '\n' | '\t') {
                self.0.extend(zeichen.escape_default());
            } else {
                self.0.push(zeichen);
            }
        }
        Ok(())
    }
}

/// Hängt die Felder einer Meldung an: ihren Text, wie er ist, alles andere als `name=wert`.
struct Felder<'a> {
    zeile: &'a mut Zeile,
    weitere: bool,
}

impl Visit for Felder<'_> {
    fn record_debug(&mut self, feld: &Field, wert: &dyn fmt::Debug) {
        let abstand = if std::mem::replace(&mut self.weitere, true) {
            " "
        } else {
            ""
        };
        let _ = match feld.name() {
            "message" => write!(self.zeile, "{abstand}{wert:?}"),
            name => write!(self.zeile, "{abstand}{name}={wert:?}"),
        };
    }
}

impl Subscriber for Protokoll {
    fn enabled(&self, wovon: &Metadata<'_>) -> bool {
        wovon.is_event() && self.filter.laesst_durch(wovon.target(), *wovon.level())
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(self.filter.feinste())
    }

    fn event(&self, meldung: &Event<'_>) {
        let wovon = meldung.metadata();
        let mut zeile = Zeile::neu(*wovon.level(), wovon.target());
        meldung.record(&mut Felder {
            zeile: &mut zeile,
            weitere: false,
        });
        self.schreibe(zeile);
    }

    // Spannen lässt `enabled` nicht zu; die Schnittstelle verlangt diese fünf trotzdem.
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

impl log::Log for Protokoll {
    fn enabled(&self, wovon: &log::Metadata<'_>) -> bool {
        self.filter
            .laesst_durch(wovon.target(), stufe_aus_log(wovon.level()))
    }

    fn log(&self, meldung: &log::Record<'_>) {
        if log::Log::enabled(self, meldung.metadata()) {
            let mut zeile = Zeile::neu(stufe_aus_log(meldung.level()), meldung.target());
            let _ = write!(zeile, "{}", meldung.args());
            self.schreibe(zeile);
        }
    }

    fn flush(&self) {}
}

fn stufe_aus_log(stufe: log::Level) -> Level {
    match stufe {
        log::Level::Error => Level::ERROR,
        log::Level::Warn => Level::WARN,
        log::Level::Info => Level::INFO,
        log::Level::Debug => Level::DEBUG,
        log::Level::Trace => Level::TRACE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testordner::Testordner;
    use std::sync::Mutex;
    use tracing::{debug, error, info, warn};

    fn protokoll(ordner: &Testordner, filter: &str, konsole: fn(&[u8])) -> Arc<Protokoll> {
        Arc::new(Protokoll {
            filter: Filter::lies(filter).expect("lesbarer Filter"),
            datei: Tageslog::neu_in(ordner.join("logs")),
            konsole,
        })
    }

    /// Was in der Tagesdatei steht, je Zeile ohne die Zeit davor. Dass dort eine Zeit steht, prüft es mit.
    fn zeilen(ordner: &Testordner) -> Vec<String> {
        let name = format!("hades-{}.log", logdatei::heute());
        std::fs::read_to_string(ordner.join("logs").join(name))
            .expect("Tagesdatei")
            .lines()
            .map(|zeile| {
                let (zeit, rest) = zeile.split_at(27);
                assert!(zeit.ends_with('Z') && &zeit[10..11] == "T", "{zeile}");
                rest.to_owned()
            })
            .collect()
    }

    /// Proben und Startskripte suchen darin nach Text, Feldnamen und Stufe.
    #[test]
    fn die_zeile_hat_die_vereinbarte_form() {
        let ordner = Testordner::neu("protokoll-form");
        tracing::subscriber::with_default(protokoll(&ordner, "info", |_| ()), || {
            info!(target: "hades_engine", "stumm: Ausgabe wird genullt");
            info!(target: "hades_engine", protokoll_version = 5, "DJ HADES bereit");
            info!(
                target: "hades_engine::audio",
                geraet = %"2 - Monitor (USB Audio)",
                abtastrate = 48_000u32,
                cue = "keins",
                puffer = ?Some(480),
                stumm = true,
                "Audio-Ausgabe läuft"
            );
            warn!(target: "hades_engine", "Tempo {:.1}", 128.0);
            error!(target: "hades_engine", grund = %"Zugriff verweigert");
        });
        assert_eq!(
            zeilen(&ordner),
            [
                "  INFO hades_engine: stumm: Ausgabe wird genullt",
                "  INFO hades_engine: DJ HADES bereit protokoll_version=5",
                "  INFO hades_engine::audio: Audio-Ausgabe läuft geraet=2 - Monitor (USB Audio) \
                 abtastrate=48000 cue=\"keins\" puffer=Some(480) stumm=true",
                "  WARN hades_engine: Tempo 128.0",
                " ERROR hades_engine: grund=Zugriff verweigert",
            ]
        );
    }

    /// Ein Absturz direkt nach der Meldung verliert nichts: Sie steht in der Datei, bevor der Aufruf zurückkehrt.
    #[test]
    fn jede_meldung_steht_sofort_in_der_datei() {
        let ordner = Testordner::neu("protokoll-sofort");
        tracing::subscriber::with_default(protokoll(&ordner, "info", |_| ()), || {
            for n in 1..=3 {
                info!("Meldung {n}");
                let jetzt = zeilen(&ordner);
                assert_eq!(jetzt.len(), n);
                assert!(jetzt[n - 1].ends_with(&format!(": Meldung {n}")));
            }
            // Kontrolle: Was der Filter zurückhält, steht nicht da.
            debug!("zu fein");
            assert_eq!(zeilen(&ordner).len(), 3);
        });
    }

    #[test]
    fn datei_und_konsole_bekommen_dieselbe_zeile() {
        static KONSOLE: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        let ordner = Testordner::neu("protokoll-konsole");
        let mit = protokoll(&ordner, "info", |zeile| {
            KONSOLE.lock().unwrap().extend_from_slice(zeile);
        });
        tracing::subscriber::with_default(mit, || info!("an beide"));
        let konsole = String::from_utf8(KONSOLE.lock().unwrap().clone()).unwrap();
        assert!(konsole.ends_with(": an beide\n"), "{konsole}");
        assert_eq!(konsole[27..].trim_end(), zeilen(&ordner)[0]);
    }

    /// cpal und symphonia melden sich über `log`; eine Probe wartet auf die Zeile von symphonia.
    #[test]
    fn meldungen_ueber_log_stehen_in_derselben_form_da() {
        let ordner = Testordner::neu("protokoll-log");
        let mit = protokoll(&ordner, "info", |_| ());
        for (stufe, text) in [
            (log::Level::Info, "found the format marker"),
            (log::Level::Debug, "zu fein"),
        ] {
            log::Log::log(
                &*mit,
                &log::Record::builder()
                    .level(stufe)
                    .target("symphonia_core::formats::probe")
                    .args(format_args!("{text}"))
                    .build(),
            );
        }
        assert_eq!(
            zeilen(&ordner),
            ["  INFO symphonia_core::formats::probe: found the format marker"]
        );
    }

    #[test]
    fn ein_titel_steuert_kein_terminal() {
        let ordner = Testordner::neu("protokoll-steuer");
        tracing::subscriber::with_default(protokoll(&ordner, "info", |_| ()), || {
            info!(target: "t", "Titel \u{1b}[2J\u{7}\u{9b}31m Ende\tTab, titel={}", "ä🎵");
        });
        assert_eq!(
            zeilen(&ordner),
            ["  INFO t: Titel \\u{1b}[2J\\u{7}\\u{9b}31m Ende\tTab, titel=ä🎵"]
        );
    }

    #[test]
    fn der_filter_liest_stufen_und_ziele() {
        let durch = |angabe: &str, ziel: &str, stufe: Level| {
            Filter::lies(angabe)
                .expect("lesbar")
                .laesst_durch(ziel, stufe)
        };
        // Eine Stufe für alles.
        assert!(durch("info", "hades_engine::audio", Level::INFO));
        assert!(!durch("info", "hades_engine::audio", Level::DEBUG));
        assert!(!durch("WARN", "hades_engine", Level::INFO));
        assert!(!durch("off", "hades_engine", Level::ERROR));
        // Das längste passende Ziel entscheidet, gleich an welcher Stelle es steht.
        for angabe in [
            "warn,hades_engine::audio=debug",
            " hades_engine::audio=debug , warn ",
        ] {
            assert!(durch(angabe, "hades_engine::audio::geraet", Level::DEBUG));
            assert!(!durch(angabe, "hades_engine::server", Level::INFO));
        }
        assert!(!durch(
            "debug,symphonia_core=error",
            "symphonia_core::probe",
            Level::WARN
        ));
        // Ein Ziel allein lässt dort alles durch und sonst nichts.
        assert!(durch("hades_engine", "hades_engine::server", Level::TRACE));
        assert!(!durch("hades_engine", "symphonia_core", Level::ERROR));
        // Die spätere Angabe zum selben Ziel gilt.
        assert!(!durch("trace,error", "hades_engine", Level::WARN));
        // Unlesbares gilt nicht, `starte` nimmt dann `info`.
        for unlesbar in [
            "",
            " , ",
            "a=b=c",
            "hades_engine=laut",
            "x=",
            "C:\\daten\\engine.log",
        ] {
            assert!(Filter::lies(unlesbar).is_none(), "{unlesbar}");
        }
        assert!(Filter::vorgabe().laesst_durch("hades_engine", Level::INFO));
        assert!(!Filter::vorgabe().laesst_durch("hades_engine", Level::DEBUG));
    }

    #[test]
    fn die_feinste_stufe_oeffnet_auch_den_weg_ueber_log() {
        let feinste = Filter::lies("warn,symphonia_core=debug").unwrap().feinste();
        assert_eq!(feinste, LevelFilter::DEBUG);
        for stufe in ["off", "error", "warn", "info", "debug", "trace"] {
            let hier = stufe.parse::<LevelFilter>().unwrap().to_string();
            let dort: log::LevelFilter = hier.parse().expect("gleicher Name");
            assert_eq!(dort.to_string().to_lowercase(), stufe);
        }
    }
}
