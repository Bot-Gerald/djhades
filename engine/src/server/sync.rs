//! Tempo- und Phasenangleich zwischen zwei Decks — reine Mathematik.
//!
//! ## Warum hier keine Regelschleife steht
//!
//! DJ HADES hat einen Vorteil, den zwei einzelne Spieler nicht haben: Beide Decks laufen
//! im selben Prozess, im selben Callback, an derselben Geräte-Uhr. Es gibt
//! keine zwei Quarzoszillatoren, die auseinanderdriften. Die kontinuierliche
//! Phasenregelschleife, die DJ-Sync zwischen zwei Geräten braucht, ist hier
//! überflüssig.
//!
//! Ein einmal gesetzter Tempofaktor bleibt exakt.

/// Wo ein Deck auf seinem Beatgrid steht.
///
/// Alle Zeiten sind Datei-Sekunden — dieselbe Grösse, die das Beatgrid aus
/// der Analyse benutzt und die die Telemetrie als Position meldet. Der
/// Tempofaktor steht daneben, weil die Umrechnung in echte Sekunden ihn braucht:
/// Ein Deck mit `pitch = 1,08` legt eine Datei-Sekunde in 1/1,08 echten Sekunden
/// zurück.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beatlage {
    /// Abspielposition in Datei-Sekunden.
    pub position_s: f64,
    /// Zeitpunkt des Beats mit Index 0, in Datei-Sekunden.
    pub anker_s: f64,
    /// Abstand zweier Beats in Datei-Sekunden.
    pub intervall_s: f64,
    /// Tempofaktor des Decks. 1,0 ist Originalgeschwindigkeit.
    pub pitch: f64,
}

/// Es wird nie geraten: Ohne Beatgrid gibt es kein Tempo und keine Phase,
/// und eine geschätzte Zahl wäre schlimmer als eine abgelehnte Anfrage. Dasselbe
/// Verhalten wie bei `setBeatloop`, das ohne Grid ebenfalls ablehnt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncFehler {
    /// Das Deck, das folgen soll, hat kein brauchbares Beatgrid.
    KeinGridSlave,
    /// Das Deck, das führen soll, hat kein brauchbares Beatgrid.
    KeinGridMaster,
    /// Master und Slave sind dasselbe Deck.
    SelbstSync,
    /// Der gerechnete Faktor liegt ausserhalb dessen, was das Deck kann.
    /// Passiert bei Tracks, deren erkanntes Tempo eine Oktave danebenliegt.
    FaktorAusserhalb,
    /// In der benoetigten Richtung reicht der sichtbare Pitchweg nicht fuer
    /// eine vollstaendige Phasenkorrektur.
    KeinePitchReserve,
}

impl SyncFehler {
    /// Ein Satz für die Oberfläche. Sagt, was fehlt, nicht nur dass etwas fehlt.
    pub fn klartext(self) -> &'static str {
        match self {
            Self::KeinGridSlave => "Dieses Deck hat kein Beatgrid — Analyse fehlt oder misslang",
            Self::KeinGridMaster => "Das führende Deck hat kein Beatgrid",
            Self::SelbstSync => "Ein Deck kann sich nicht auf sich selbst angleichen",
            Self::FaktorAusserhalb => "Die Tempi liegen zu weit auseinander",
            Self::KeinePitchReserve => {
                "Fuer die Phase fehlt Pitchreserve in der benoetigten Richtung"
            }
        }
    }
}

/// Die Grenzen des sichtbaren Pitch-Vertrags (`setPitch`: -50...+50 %).
/// Der Player kann intern weiter klemmen, aber ein Sync ausserhalb des
/// bedienbaren Bereichs waere weder am Regler ablesbar noch von Hand
/// reproduzierbar und wird deshalb abgelehnt.
pub const PITCH_MIN: f64 = 0.5;
pub const PITCH_MAX: f64 = 1.5;

/// Ab welchem Versatz ein Phasenfehler überhaupt hörbar ist.
///
/// Richtwert für perkussives Material. Darunter wird nicht eingegriffen:
/// Jede Korrektur ist eine Tempoänderung, und eine unnötige Tempoänderung hört
/// man eher als den Fehler, den sie behebt.
pub const HOERBAR_S: f64 = 0.006;

/// Ob ein Intervall als Beatgrid taugt.
fn brauchbar(l: &Beatlage) -> bool {
    l.position_s.is_finite()
        && l.intervall_s.is_finite()
        && l.intervall_s > 0.0
        && l.anker_s.is_finite()
        && l.pitch.is_finite()
        && l.pitch > 0.0
}

/// Gemeinsamer musikalischer Bezug fuer Tempo und Phase.
///
/// Tempo-Erkenner liegen bei Techno und besonders Drum and Bass gelegentlich um
/// genau eine Oktave daneben (85 statt 170 BPM oder umgekehrt). Darum werden das
/// erkannte Intervall, sein halber und sein doppelter Wert betrachtet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SyncBezug {
    zielpitch: f64,
    slave_intervall_s: f64,
}

fn sync_bezug(master: &Beatlage, slave: &Beatlage) -> Result<SyncBezug, SyncFehler> {
    if !brauchbar(master) {
        return Err(SyncFehler::KeinGridMaster);
    }
    if !brauchbar(slave) {
        return Err(SyncFehler::KeinGridSlave);
    }

    // 1 zuerst ist die feste Vorrangregel. Eine Oktavdeutung greift erst, wenn der
    // unveraenderte Bezug den sichtbaren Pitchbereich verlaesst.
    let mut unterer_grenzfall = None;
    for (nummer, intervall_faktor) in [1.0, 0.5, 2.0].into_iter().enumerate() {
        let slave_intervall_s = slave.intervall_s * intervall_faktor;
        let zielpitch = master.pitch * slave_intervall_s / master.intervall_s;
        if !slave_intervall_s.is_finite()
            || !zielpitch.is_finite()
            || !(PITCH_MIN..=PITCH_MAX).contains(&zielpitch)
        {
            continue;
        }
        let bezug = SyncBezug {
            zielpitch,
            slave_intervall_s,
        };
        if nummer == 0 && (zielpitch - PITCH_MIN).abs() <= 1e-12 {
            unterer_grenzfall = Some(bezug);
            continue;
        }
        return Ok(bezug);
    }

    unterer_grenzfall.ok_or(SyncFehler::FaktorAusserhalb)
}

/// Der Tempofaktor, den der Slave braucht, um so schnell zu klingen wie der
/// Master.
///
/// Herleitung — beide Decks in klingenden BPM ausgedrückt:
///
/// ```text
/// bpm_klingend = 60 / intervall * pitch
/// gesucht:  60/i_s * f  =  60/i_m * p_m
///     =>    f = p_m * i_s / i_m
/// ```
///
/// Das ist exakt die Grösse, die `setze_pitch` entgegennimmt.
pub fn tempo_faktor(master: &Beatlage, slave: &Beatlage) -> Result<f64, SyncFehler> {
    Ok(sync_bezug(master, slave)?.zielpitch)
}

/// Der Bruchteil eines Beats, auf dem ein Deck gerade steht — 0,0 heisst
/// „genau auf dem Beat".
fn beat_bruchteil(l: &Beatlage, intervall_s: f64) -> f64 {
    let beat = (l.position_s - l.anker_s) / intervall_s;
    // `rem_euclid` statt `fract`: Vor dem Anker ist `beat` negativ, und
    // `fract` lieferte dort einen negativen Bruchteil. Der Ausdruck
    // „auf welchem Teil des Beats stehe ich" ist aber immer in [0, 1).
    beat.rem_euclid(1.0)
}

/// Der Phasenversatz zwischen zwei Decks, in echten Sekunden.
///
/// Positiv heisst: Der Slave ist hinterher und muss aufholen.
///
/// Der Bruchteil wird auf `[−0,5; +0,5)` gefaltet — ein Versatz von 0,9 Beats
/// ist in Wahrheit ein Rückstand von 0,1 Beats in die andere Richtung, und man
/// korrigiert immer über den kürzeren Weg.
pub fn phasenfehler_s(master: &Beatlage, slave: &Beatlage) -> Result<f64, SyncFehler> {
    let (_, versatz_datei_s) = phasenversatz_datei_s(master, slave)?;
    Ok(versatz_datei_s / slave.pitch)
}

/// Signierter Phasenweg in Datei-Sekunden des normalisierten Slave-Rasters.
/// Positiv bedeutet: Der Slave muss zusaetzliche Datei-Sekunden zuruecklegen.
fn phasenversatz_datei_s(
    master: &Beatlage,
    slave: &Beatlage,
) -> Result<(SyncBezug, f64), SyncFehler> {
    let bezug = sync_bezug(master, slave)?;
    let roh =
        beat_bruchteil(master, master.intervall_s) - beat_bruchteil(slave, bezug.slave_intervall_s);
    // Auf [-0,5; +0,5) falten: der kuerzere Weg zum selben Beat.
    let gefaltet = (roh + 0.5).rem_euclid(1.0) - 0.5;
    Ok((bezug, gefaltet * bezug.slave_intervall_s))
}

/// Wie stark der Pitch für die Dauer eines Korrekturfensters verstellt wird,
/// um einen Phasenfehler abzubauen.
///
/// Kein Sprung. Ein `seek` auf die richtige Stelle klickt, weil sich die
/// Wellenform an der Sprungstelle nicht deckt; und ein Sprung mitten im Beat
/// zerreisst eine laufende Schleife.
#[cfg(test)]
pub fn phasen_nudge(fehler_s: f64, fenster_s: f64, grenze: f64) -> f64 {
    if !fehler_s.is_finite() || fenster_s <= 0.0 {
        return 1.0;
    }
    // Der Slave muss in `fenster_s` zusätzlich `fehler_s` zurücklegen.
    let nudge = 1.0 + fehler_s / fenster_s;
    nudge.clamp(1.0 - grenze, 1.0 + grenze)
}

/// Grösster Tempoversatz beim stillen Nachführen (Dauer-Sync).
///
/// Drei Prozent liegen an der Grenze des Hörbaren. Hier darf nichts auffallen.
pub const NUDGE_MAX_DAUER: f64 = 0.03;

/// Grösster Tempoversatz bei einer angeforderten Phasenkorrektur.
///
/// Wer den Knopf drückt, will, dass es jetzt passt, und ein kurzer Bend ist die
/// vertraute Geste dabei.
pub const NUDGE_MAX_HAND: f64 = 0.08;

/// Mit acht Beats und acht Prozent ist jeder mögliche Versatz in einem Zug
/// abgebaut: Der grösste ist ein halber Beat, und der braucht bei 120 BPM
/// 0,25 s / 0,08 = 3,1 s, also gut sechs Beats.
pub const KORREKTUR_BEATS_MAX: f64 = 8.0;

/// Schutzgrenze fuer den gespeicherten Timer. Der kleinste im Protokoll
/// zulaessige manuelle Trackwert ist 20 BPM; acht Beats bei -50 % dauern
/// 48 Sekunden. Sechzig Sekunden decken diesen Vertrag ab, ohne beliebige
/// externe Werte in einen praktisch endlosen Nudge zu verwandeln.
pub const KORREKTUR_DAUER_MAX_S: f64 = 60.0;

/// Ein zusammenhaengender Plan fuer genau eine Phasenkorrektur.
///
/// `vollstaendig` ist beim von Hand angeforderten Sync Pflicht. Der stille
/// Waechter darf einen grossen Fehler dagegen in mehreren leisen Segmenten
/// abbauen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phasenkorrektur {
    pub pitch: f64,
    pub dauer_s: f64,
    pub vollstaendig: bool,
}

/// Plant absoluten Pitch und Dauer gemeinsam innerhalb von -50...+50 Prozent.
///
/// Fuer einen vollstaendigen Plan gilt exakt:
///
/// ```text
/// dauer_s * (pitch - grundpitch) = Phasenversatz in Datei-Sekunden
/// ```
///
/// Nur den Pitch nachtraeglich zu klemmen wuerde diese Identitaet brechen und
/// die Korrektur zu frueh beenden.
pub fn phasenkorrektur(
    master: &Beatlage,
    slave: &Beatlage,
    grundpitch: f64,
    grenze: f64,
) -> Result<Phasenkorrektur, SyncFehler> {
    let (bezug, versatz_datei_s) = phasenversatz_datei_s(master, slave)?;
    if !grundpitch.is_finite()
        || !(PITCH_MIN..=PITCH_MAX).contains(&grundpitch)
        || !grenze.is_finite()
        || grenze <= 0.0
    {
        return Err(SyncFehler::KeinePitchReserve);
    }

    let beat_s = bezug.slave_intervall_s / grundpitch;
    if versatz_datei_s.abs() <= f64::EPSILON {
        return Ok(Phasenkorrektur {
            pitch: grundpitch,
            dauer_s: beat_s,
            vollstaendig: true,
        });
    }

    let richtungsreserve = if versatz_datei_s > 0.0 {
        PITCH_MAX - grundpitch
    } else {
        grundpitch - PITCH_MIN
    };
    let delta_max = (grundpitch * grenze).min(richtungsreserve);
    if !delta_max.is_finite() || delta_max <= f64::EPSILON {
        return Err(SyncFehler::KeinePitchReserve);
    }

    let noetige_dauer_s = versatz_datei_s.abs() / delta_max;
    let laengste_dauer_s = beat_s * KORREKTUR_BEATS_MAX;
    let vollstaendig = noetige_dauer_s <= laengste_dauer_s;
    let dauer_s = noetige_dauer_s.clamp(beat_s, laengste_dauer_s);
    let delta = if vollstaendig {
        versatz_datei_s / dauer_s
    } else {
        versatz_datei_s.signum() * delta_max
    };
    let pitch = (grundpitch + delta).clamp(PITCH_MIN, PITCH_MAX);

    Ok(Phasenkorrektur {
        pitch,
        dauer_s,
        vollstaendig,
    })
}

/// Eine eigene Aufzaehlung statt eines direkten Eingriffs, damit die
/// Entscheidung ohne Uhr und ohne Audio testbar ist. Der Waechter selbst
/// tut danach nur noch, was hier steht.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wachschritt {
    /// Nichts tun.
    Ruhe,
    /// Eine laufende Korrektur ist abgelaufen: zurueck auf den Grundpitch.
    Beenden { grundpitch: f64 },
    /// Eine Korrektur beginnen.
    Beginnen {
        /// Der Pitch fuer die Dauer der Korrektur.
        pitch: f64,
        /// Wie lange sie laeuft, in echten Sekunden.
        dauer_s: f64,
        /// Worauf danach zurueckgestellt wird.
        grundpitch: f64,
    },
}

/// Entscheidet, was mit einem Deck zu geschehen hat.
///
/// * `laufende_korrektur` — `(grundpitch, restzeit_s)`, falls gerade eine laeuft.
/// * `dauer_sync_an` — ob dieses Deck dauerhaft gehalten werden soll.
/// * `lagen` — Master und Slave, falls beide ein Beatgrid haben.
///
/// Warum nur oberhalb der Hoerbarkeitsschwelle eingegriffen wird: Jede
/// Korrektur ist selbst eine Tempoaenderung. Ein Fehler von zwei Millisekunden
/// hoert niemand — das staendige Nachregeln dagegen schon.
pub fn wachschritt(
    laufende_korrektur: Option<(f64, f64)>,
    dauer_sync_an: bool,
    lagen: Option<(Beatlage, Beatlage)>,
) -> Wachschritt {
    // Eine laufende Korrektur hat Vorrang: Erst zu Ende bringen, dann neu
    // messen. Waehrend der Korrektur ist der Phasenfehler absichtlich in
    // Bewegung — ihn dabei erneut auszuwerten hiesse, gegen sich selbst zu
    // regeln.
    if let Some((grundpitch, restzeit_s)) = laufende_korrektur {
        return if restzeit_s <= 0.0 {
            Wachschritt::Beenden { grundpitch }
        } else {
            Wachschritt::Ruhe
        };
    }

    if !dauer_sync_an {
        return Wachschritt::Ruhe;
    }
    let Some((master, slave)) = lagen else {
        return Wachschritt::Ruhe;
    };
    let Ok(fehler_s) = phasenfehler_s(&master, &slave) else {
        return Wachschritt::Ruhe;
    };
    if fehler_s.abs() < HOERBAR_S {
        return Wachschritt::Ruhe;
    }

    // Dauer-Sync haelt nicht nur die Phase, sondern auch das Tempo. Der driftfreie
    // Grundpitch folgt aus beiden Beatgrids.
    let Ok(bezug) = sync_bezug(&master, &slave) else {
        return Wachschritt::Ruhe;
    };
    let Ok(plan) = phasenkorrektur(&master, &slave, bezug.zielpitch, NUDGE_MAX_DAUER) else {
        return Wachschritt::Ruhe;
    };
    Wachschritt::Beginnen {
        pitch: plan.pitch,
        dauer_s: plan.dauer_s,
        grundpitch: bezug.zielpitch,
    }
}

/// Was eine laufende Korrektur dem Deck noch antut: sein Tempofaktor danach und der Weg in Datei-Sekunden, den es bis zu
/// ihrem Ende zusätzlich zurücklegt (negativ, wenn es gebremst wird). `None`, wenn keine läuft.
///
/// `rest` ist `AppState::korrektur_rest`, `pitch` der Faktor, mit dem das Deck während der Korrektur läuft.
pub fn korrekturvorhalt(rest: Option<(f64, f64)>, pitch: f64) -> Option<(f64, f64)> {
    let (grundpitch, rest_s) = rest?;
    Some((grundpitch, (pitch - grundpitch) * rest_s.max(0.0)))
}

/// Wie oft der Waechter hoechstens wartet, bis er wieder nachsieht.
///
/// Hundert Millisekunden, derselbe Takt wie der Statusbericht. Schneller braucht es
/// nicht: Phasenversatz entsteht hier nur durch Nutzerhandlungen, nicht durch
/// Uhrendrift — es gibt nichts, was zwischen zwei Blicken davonlaufen koennte.
const WACHTAKT: std::time::Duration = std::time::Duration::from_millis(100);

/// `reste` sind die Restzeiten in Sekunden.
///
/// Ein eigener Wecker ist unnötig: Eine Korrektur dauert mindestens einen Schlag, der nächste gewöhnliche Blick sieht
/// sie also rechtzeitig.
///
/// Eine abgelaufene Korrektur (Rest null oder weniger) kürzt nichts.
fn wartezeit(reste: impl Iterator<Item = f64>) -> std::time::Duration {
    reste
        .filter(|rest_s| *rest_s > 0.0)
        .map(|rest_s| std::time::Duration::from_secs_f64(rest_s.min(WACHTAKT.as_secs_f64())))
        .fold(WACHTAKT, std::time::Duration::min)
}

/// Startet den Sync-Waechter als Hintergrundaufgabe.
///
/// Warum ein eigener Task und nicht der Statustakt der Verbindung: Der
/// Statustakt laeuft je WebSocket-Verbindung. Bei zwei offenen Fenstern liefe die
/// Korrektur doppelt, und ohne offenes Fenster gar nicht — obwohl der Ton
/// weiterlaeuft.
pub fn starte_waechter(state: std::sync::Arc<super::AppState>) {
    tokio::spawn(async move {
        // Schlafen statt eines festen Takts: Bleibt der Task einmal zurueck, wird nichts
        // nachgeholt.
        loop {
            tick(&state);
            let reste = crate::deck::DeckId::alle()
                .into_iter()
                .filter_map(|deck| state.korrektur_rest(deck))
                .map(|(_, rest_s)| rest_s);
            tokio::time::sleep(wartezeit(reste)).await;
        }
    });
}

/// Ein einzelner Durchgang des Waechters. Getrennt, damit er ohne Uhr
/// aufgerufen werden kann.
fn tick(state: &super::AppState) {
    // Was der Wächter stellt, stellt die Engine: Der Bericht nennt sie am Tempo des Decks.
    super::urheber::als(super::urheber::Urheber::Engine, || tick_als_engine(state));
}

fn tick_als_engine(state: &super::AppState) {
    use crate::deck::DeckId;

    for deck in DeckId::alle() {
        state.in_audio_spiegel_folge(|| {
            let master = state.sync_master();
            let rest = state.korrektur_rest(deck);

            // Nachgeregelt wird nur, wenn beide Decks spielen. Ein pausiertes Deck
            // hat keine Phase, die wandert; sein Pitch zu verstellen, waere eine
            // stille Aenderung, die erst beim naechsten Start hoerbar wuerde.
            let laeuft_beides = master
                .is_some_and(|m| m != deck && state.deck_laeuft(m) && state.deck_laeuft(deck));
            let dauer_an = state.sync_dauer(deck) && laeuft_beides;

            let lagen = master
                .filter(|m| *m != deck)
                .and_then(|m| Some((state.beatlage(m)?, state.beatlage(deck)?)));

            // Wer am Stück hängt, richtet sich nach ihm und nach keinem Deck.
            let schritt = if state.am_stueck.haengt(deck) {
                super::deckstueck::schritt(state, deck, rest)
            } else {
                wachschritt(rest, dauer_an, lagen)
            };
            let (neuer_pitch, weiter, beenden) = match schritt {
                Wachschritt::Ruhe => return,
                Wachschritt::Beenden { grundpitch } => (grundpitch, None, true),
                Wachschritt::Beginnen {
                    pitch,
                    dauer_s,
                    grundpitch,
                } => (pitch, Some((grundpitch, dauer_s)), false),
            };

            let griff = state.audio();
            let Some(audio) = griff.as_ref() else {
                return;
            };
            if audio.sende(crate::commands::AudioBefehl::DeckPitch(deck, neuer_pitch)) {
                state.setze_deck_pitch_ziel(deck, neuer_pitch);
                // Erst merken, wenn der Befehl wirklich im Ring liegt. Sonst
                // stuende hier eine Korrektur, die nie stattgefunden hat — und der
                // Waechter stellte spaeter auf einen Grundpitch zurueck, von dem
                // das Deck nie abgewichen ist.
                if let Some((grundpitch, dauer_s)) = weiter {
                    state.starte_korrektur(deck, grundpitch, dauer_s);
                } else if beenden {
                    state.beende_korrektur(deck);
                }
            }
        });
    }
}

/// Ein Waechtertakt ohne Uhr, ausschliesslich fuer Ring- und Zustandstests.
#[cfg(test)]
pub(super) fn tick_fuer_test(state: &super::AppState) {
    tick(state);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 128 BPM: ein Beat dauert 0,468750 s.
    fn lage(position_s: f64, bpm: f64, pitch: f64) -> Beatlage {
        Beatlage {
            position_s,
            anker_s: 0.0,
            intervall_s: 60.0 / bpm,
            pitch,
        }
    }

    #[test]
    fn gleiches_tempo_braucht_keinen_faktor() {
        let m = lage(0.0, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        assert!((tempo_faktor(&m, &s).unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn langsamerer_slave_muss_schneller_werden() {
        // Master 128, Slave 120 -> Slave braucht 128/120 = 1,0667.
        let m = lage(0.0, 128.0, 1.0);
        let s = lage(0.0, 120.0, 1.0);
        let f = tempo_faktor(&m, &s).unwrap();
        assert!((f - 128.0 / 120.0).abs() < 1e-12, "Faktor war {f}");
        // Kontrolle: Der Slave klingt danach wirklich wie der Master.
        assert!((120.0 * f - 128.0).abs() < 1e-9);
    }

    #[test]
    fn der_pitch_des_masters_geht_mit_ein() {
        // Master 128 mit +8 % klingt wie 138,24. Slave 120 muss auf 1,152.
        let m = lage(0.0, 128.0, 1.08);
        let s = lage(0.0, 120.0, 1.0);
        let f = tempo_faktor(&m, &s).unwrap();
        assert!((120.0 * f - 128.0 * 1.08).abs() < 1e-9, "Faktor war {f}");
    }

    #[test]
    fn ohne_grid_wird_abgelehnt_statt_geraten() {
        let gut = lage(0.0, 128.0, 1.0);
        let ohne = Beatlage {
            intervall_s: 0.0,
            ..gut
        };
        assert_eq!(tempo_faktor(&gut, &ohne), Err(SyncFehler::KeinGridSlave));
        assert_eq!(tempo_faktor(&ohne, &gut), Err(SyncFehler::KeinGridMaster));
        assert_eq!(phasenfehler_s(&gut, &ohne), Err(SyncFehler::KeinGridSlave));
    }

    #[test]
    fn drum_and_bass_halbtempo_wird_als_dieselbe_pulsfolge_erkannt() {
        // Master 174, Slave 85: Das langsame Grid wird als 170er Pulsfolge
        // gelesen. Statt unerreichbarer +104,7 % genuegen +2,35 %.
        let m = lage(0.0, 174.0, 1.0);
        let s = lage(0.0, 85.0, 1.0);
        let f = tempo_faktor(&m, &s).unwrap();
        assert!((f - 174.0 / 170.0).abs() < 1e-12, "Faktor war {f}");

        // Und umgekehrt: Das schnelle Grid wird auf jeden zweiten Beat
        // bezogen, ohne den Track auf halbe Geschwindigkeit zu zwingen.
        let rueck = tempo_faktor(&s, &m).unwrap();
        assert!((rueck - 170.0 / 174.0).abs() < 1e-12, "Faktor war {rueck}");
    }

    #[test]
    fn exaktes_doppeltempo_bleibt_neutral_statt_minus_fuenfzig_prozent() {
        let master = lage(0.0, 120.0, 1.0);
        let doppelt = lage(0.0, 240.0, 1.0);
        let halb = lage(0.0, 60.0, 1.0);
        assert!((tempo_faktor(&master, &doppelt).unwrap() - 1.0).abs() < 1e-12);
        assert!((tempo_faktor(&master, &halb).unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn normaler_tempoabstand_wird_nicht_unnoetig_oktaviert() {
        let m = lage(0.0, 130.0, 1.0);
        let s = lage(0.0, 174.0, 1.0);
        let f = tempo_faktor(&m, &s).unwrap();
        assert!((f - 130.0 / 174.0).abs() < 1e-12, "Faktor war {f}");

        // Auch nahe der Grenze bleibt ein erreichbarer Originalbezug vorn,
        // obwohl sein halber Wert naeher an neutral laege.
        let m = lage(0.0, 149.0, 1.0);
        let s = lage(0.0, 100.0, 1.0);
        let f = tempo_faktor(&m, &s).unwrap();
        assert!((f - 1.49).abs() < 1e-12, "Faktor war {f}");
    }

    #[test]
    fn auch_mit_halb_und_doppeltempo_bleibt_unerreichbares_unerreichbar() {
        let m = lage(0.0, 300.0, 1.5);
        let s = lage(0.0, 60.0, 1.0);
        assert_eq!(tempo_faktor(&m, &s), Err(SyncFehler::FaktorAusserhalb));
    }

    #[test]
    fn auf_dem_beat_ist_der_phasenfehler_null() {
        let m = lage(0.0, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        assert!(phasenfehler_s(&m, &s).unwrap().abs() < 1e-12);
        // Und auch ein paar ganze Beats weiter.
        let s4 = lage(4.0 * 60.0 / 128.0, 128.0, 1.0);
        assert!(phasenfehler_s(&m, &s4).unwrap().abs() < 1e-12);
    }

    #[test]
    fn ein_viertel_beat_rueckstand_wird_erkannt() {
        let beat = 60.0 / 128.0;
        let m = lage(0.25 * beat, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        // Master ist ein Viertel weiter -> Slave ist hinterher -> positiv.
        let fehler = phasenfehler_s(&m, &s).unwrap();
        assert!(
            (fehler - 0.25 * beat).abs() < 1e-12,
            "Fehler war {fehler}, erwartet {}",
            0.25 * beat
        );
    }

    #[test]
    fn der_kuerzere_weg_wird_genommen() {
        let beat = 60.0 / 128.0;
        // Master 0,9 Beats weiter heisst in Wahrheit: Slave ist 0,1 voraus.
        let m = lage(0.9 * beat, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        let fehler = phasenfehler_s(&m, &s).unwrap();
        assert!(
            (fehler + 0.1 * beat).abs() < 1e-9,
            "Fehler war {fehler}, erwartet {}",
            -0.1 * beat
        );
        assert!(
            fehler.abs() <= 0.5 * beat + 1e-9,
            "nie mehr als ein halber Beat"
        );
    }

    #[test]
    fn vor_dem_anker_bleibt_der_bruchteil_positiv() {
        // Ein Anker mitten im Track: Davor ist `beat` negativ. Mit `fract`
        // statt `rem_euclid` käme hier ein negativer Bruchteil heraus und der
        // Phasenfehler wäre um einen ganzen Beat daneben.
        let l = Beatlage {
            position_s: 1.0,
            anker_s: 10.0,
            intervall_s: 0.5,
            pitch: 1.0,
        };
        let b = beat_bruchteil(&l, l.intervall_s);
        assert!((0.0..1.0).contains(&b), "Bruchteil war {b}");
        assert!(
            (b - 0.0).abs() < 1e-12,
            "1,0 s liegt bei Anker 10,0 genau auf einem Beat"
        );
    }

    #[test]
    fn der_pitch_des_slaves_rechnet_in_echte_sekunden_um() {
        let beat = 60.0 / 128.0;
        // Ein Viertel Beat, nicht ein halber: Bei genau einem halben Beat sind
        // beide Richtungen gleich weit, und welche gewählt wird, ist reine
        // Konvention (siehe `ein_halber_beat_ist_der_grenzfall`). Ein Test auf
        // diesem Punkt prüft die Konvention, nicht die Umrechnung.
        let m = lage(0.25 * beat, 128.0, 1.0);
        // Slave läuft doppelt so schnell -> derselbe Datei-Versatz ist in
        // echter Zeit nur halb so lang.
        let s = lage(0.0, 128.0, 2.0);
        let fehler = phasenfehler_s(&m, &s).unwrap();
        assert!(
            (fehler - 0.25 * beat / 2.0).abs() < 1e-12,
            "Fehler war {fehler}, erwartet {}",
            0.25 * beat / 2.0
        );
    }

    #[test]
    fn halb_und_doppeltempo_teilen_sich_tempo_und_phasenbezug() {
        // 174 gegen 85: Nach dem Tempoabgleich entspricht ein Viertel des
        // schnellen Master-Beats exakt einem Viertel des halbierten
        // Slave-Intervalls, auch in echten Sekunden.
        let master_beat = 60.0 / 174.0;
        let mut m = lage(0.25 * master_beat, 174.0, 1.0);
        let mut s = lage(0.0, 85.0, 1.0);
        s.pitch = tempo_faktor(&m, &s).unwrap();
        let fehler = phasenfehler_s(&m, &s).unwrap();
        assert!(
            (fehler - 0.25 * master_beat).abs() < 1e-12,
            "Fehler war {fehler}"
        );

        // 85 gegen 174 ist derselbe Vertrag in Gegenrichtung. Das
        // verdoppelte Slave-Intervall wird durch den Zielpitch genau so lang
        // wie der Master-Beat.
        let langsamer_beat = 60.0 / 85.0;
        m = lage(0.25 * langsamer_beat, 85.0, 1.0);
        s = lage(0.0, 174.0, 1.0);
        s.pitch = tempo_faktor(&m, &s).unwrap();
        let fehler = phasenfehler_s(&m, &s).unwrap();
        assert!(
            (fehler - 0.25 * langsamer_beat).abs() < 1e-12,
            "Fehler war {fehler}"
        );
    }

    #[test]
    fn nichtendliche_beatlagen_werden_abgelehnt() {
        let gut = lage(0.0, 128.0, 1.0);
        for schlecht in [
            Beatlage {
                position_s: f64::NAN,
                ..gut
            },
            Beatlage {
                anker_s: f64::INFINITY,
                ..gut
            },
            Beatlage {
                intervall_s: f64::NEG_INFINITY,
                ..gut
            },
            Beatlage {
                pitch: f64::INFINITY,
                ..gut
            },
            Beatlage {
                pitch: f64::NAN,
                ..gut
            },
        ] {
            assert_eq!(
                tempo_faktor(&gut, &schlecht),
                Err(SyncFehler::KeinGridSlave)
            );
            assert_eq!(
                phasenfehler_s(&gut, &schlecht),
                Err(SyncFehler::KeinGridSlave)
            );
        }
    }

    #[test]
    fn ein_halber_beat_ist_der_grenzfall() {
        // Genau ein halber Beat Versatz: vor und zurück sind gleich weit. Das Intervall
        // ist halboffen `[-0,5; +0,5)`, also fällt die Entscheidung auf zurück.
        let beat = 60.0 / 128.0;
        let m = lage(0.5 * beat, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        let fehler = phasenfehler_s(&m, &s).unwrap();
        assert!(
            (fehler + 0.5 * beat).abs() < 1e-12,
            "der Grenzfall fällt auf die negative Seite, war {fehler}"
        );
    }

    #[test]
    fn ein_nudge_holt_den_fehler_im_fenster_auf() {
        let fenster = 0.46875; // eine Beat-Länge bei 128 BPM
        let fehler = 0.010; // 10 ms Rückstand
        let n = phasen_nudge(fehler, fenster, NUDGE_MAX_HAND);
        // In `fenster` echten Sekunden legt der Slave `fenster * n` zurück —
        // also genau `fehler` mehr als sonst.
        assert!(
            ((fenster * n) - (fenster + fehler)).abs() < 1e-12,
            "nudge {n}"
        );
        assert!(n > 1.0, "ein Rückstand muss beschleunigen");
    }

    #[test]
    fn ein_voreilender_slave_wird_gebremst() {
        let n = phasen_nudge(-0.010, 0.46875, NUDGE_MAX_HAND);
        assert!(n < 1.0, "Vorsprung muss bremsen, war {n}");
    }

    #[test]
    fn ein_grosser_fehler_wird_gedeckelt_statt_zu_rucken() {
        // 200 ms Fehler in 0,47 s wären +43 % — das hörte man als Sprung.
        let n = phasen_nudge(0.200, 0.46875, NUDGE_MAX_DAUER);
        assert!(
            (n - (1.0 + NUDGE_MAX_DAUER)).abs() < 1e-12,
            "muss auf {} gedeckelt sein, war {n}",
            1.0 + NUDGE_MAX_DAUER
        );
    }

    // ── Der Waechter ───────────────────────────────────────────

    #[test]
    fn ohne_dauer_sync_geschieht_nichts() {
        let beat = 60.0 / 128.0;
        let m = lage(0.4 * beat, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        assert_eq!(wachschritt(None, false, Some((m, s))), Wachschritt::Ruhe);
    }

    #[test]
    fn ein_kleiner_fehler_wird_in_ruhe_gelassen() {
        // 2 ms Versatz: unter der Hoerbarkeitsschwelle. Nachregeln waere
        // hoerbarer als der Fehler selbst.
        let beat = 60.0 / 128.0;
        let versatz = 0.002;
        let m = lage(versatz, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        assert!(phasenfehler_s(&m, &s).unwrap().abs() < HOERBAR_S);
        assert_eq!(wachschritt(None, true, Some((m, s))), Wachschritt::Ruhe);
        let _ = beat;
    }

    #[test]
    fn ein_hoerbarer_fehler_startet_eine_korrektur() {
        let m = lage(0.030, 128.0, 1.0); // 30 ms Vorsprung des Masters
        let s = lage(0.0, 128.0, 1.0);
        match wachschritt(None, true, Some((m, s))) {
            Wachschritt::Beginnen {
                pitch,
                dauer_s,
                grundpitch,
            } => {
                assert!(
                    pitch > 1.0,
                    "der Slave ist hinterher und muss schneller: {pitch}"
                );
                assert!((grundpitch - 1.0).abs() < 1e-12);
                // 30 ms bei 3 % brauchen 1,0 s - laenger als ein Beat
                // (0,469 s), also waechst das Fenster mit.
                assert!(
                    (dauer_s - 0.030 / NUDGE_MAX_DAUER).abs() < 1e-9,
                    "Fenster war {dauer_s}"
                );
                assert!(
                    pitch <= 1.0 + NUDGE_MAX_DAUER + 1e-12,
                    "nie ueber die Deckelung"
                );
            }
            anderes => panic!("erwartet Beginnen, war {anderes:?}"),
        }
    }

    #[test]
    fn dauer_sync_nimmt_auch_ohne_tempo_klick_den_driftfreien_grundpitch() {
        // Master 120, Ziel 128 BPM. Der Zielpitch ist 120/128 = 0,9375.
        let m = lage(0.030, 120.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        match wachschritt(None, true, Some((m, s))) {
            Wachschritt::Beginnen {
                pitch, grundpitch, ..
            } => {
                assert!(
                    (grundpitch - 0.9375).abs() < 1e-12,
                    "Grundpitch {grundpitch}"
                );
                assert!(
                    pitch > grundpitch,
                    "der Rueckstand braucht einen Nudge ueber dem Zieltempo: {pitch}"
                );
            }
            anderes => panic!("erwartet Beginnen, war {anderes:?}"),
        }
    }

    #[test]
    fn waehrend_der_korrektur_wird_nicht_neu_geregelt() {
        // Der Phasenfehler ist waehrend der Korrektur absichtlich in Bewegung.
        // Ihn dabei erneut auszuwerten hiesse, gegen sich selbst zu regeln.
        let m = lage(0.030, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        assert_eq!(
            wachschritt(Some((1.0, 0.2)), true, Some((m, s))),
            Wachschritt::Ruhe
        );
    }

    #[test]
    fn nach_ablauf_geht_es_auf_den_grundpitch_zurueck() {
        let m = lage(0.030, 128.0, 1.0);
        let s = lage(0.0, 128.0, 1.0);
        assert_eq!(
            wachschritt(Some((1.08, 0.0)), true, Some((m, s))),
            Wachschritt::Beenden { grundpitch: 1.08 }
        );
        assert_eq!(
            wachschritt(Some((1.08, -0.05)), false, None),
            Wachschritt::Beenden { grundpitch: 1.08 }
        );
    }

    #[test]
    fn ohne_beatgrid_regelt_der_waechter_nicht() {
        assert_eq!(wachschritt(None, true, None), Wachschritt::Ruhe);
    }

    #[test]
    fn das_fenster_haengt_am_tempo_des_slaves() {
        // Ein Deck mit +8 % hat kuerzere Beats in echter Zeit.
        let m = lage(0.001, 128.0, 1.08);
        let s = lage(0.0, 128.0, 1.08);
        // Kleiner Fehler -> das Fenster bleibt bei einer Beat-Laenge.
        let plan = phasenkorrektur(&m, &s, 1.08, NUDGE_MAX_DAUER).unwrap();
        assert!(
            (plan.dauer_s - (60.0 / 128.0) / 1.08).abs() < 1e-12,
            "Fenster war {}",
            plan.dauer_s
        );
    }

    #[test]
    fn ein_grosser_versatz_wird_in_einem_zug_abgebaut() {
        let s = lage(0.0, 120.0, 1.0);
        let fehler = 0.154;
        let m = lage(fehler, 120.0, 1.0);
        let plan = phasenkorrektur(&m, &s, 1.0, NUDGE_MAX_HAND).unwrap();
        // Was in diesem Fenster tatsaechlich aufgeholt wird.
        let geholt = plan.dauer_s * (plan.pitch - 1.0);
        assert!(
            (geholt - fehler).abs() < 1e-9,
            "in einem Zug muessen {fehler} s abgebaut sein, waren {geholt}"
        );
        assert!(
            plan.dauer_s <= 8.0 * 0.5 + 1e-9,
            "hoechstens acht Beats: {}",
            plan.dauer_s
        );
        assert!(
            plan.pitch <= 1.0 + NUDGE_MAX_HAND + 1e-12,
            "nie ueber die Grenze: {}",
            plan.pitch
        );
        assert!(plan.vollstaendig);
    }

    #[test]
    fn auch_der_groesste_moegliche_versatz_passt_in_ein_fenster() {
        // Mehr als ein halber Beat kann nicht sein - danach ist der kuerzere
        // Weg die andere Richtung.
        let s = lage(0.0, 120.0, 1.0);
        let groesster = 0.5 * (60.0 / 120.0);
        let m = lage(groesster, 120.0, 1.0);
        let plan = phasenkorrektur(&m, &s, 1.0, NUDGE_MAX_HAND).unwrap();
        let geholt = plan.dauer_s * (plan.pitch - 1.0);
        assert!(
            (geholt.abs() - groesster).abs() < 1e-9,
            "auch der groesste Versatz muss in einen Zug passen, waren {geholt}"
        );
        assert!(plan.vollstaendig);
    }

    #[test]
    fn das_stille_nachfuehren_bleibt_leise() {
        // Beim Dauer-Sync gilt die engere Grenze.
        let s = lage(0.0, 120.0, 1.0);
        let m = lage(0.154, 120.0, 1.0);
        let plan = phasenkorrektur(&m, &s, 1.0, NUDGE_MAX_DAUER).unwrap();
        assert!(
            plan.pitch <= 1.0 + NUDGE_MAX_DAUER + 1e-12,
            "leise bleiben: {}",
            plan.pitch
        );
        assert!(
            !plan.vollstaendig,
            "der Waechter darf mehrere leise Zuege brauchen"
        );
    }

    #[test]
    fn phasenplan_respektiert_die_absolute_pitchgrenze_und_seine_identitaet() {
        // Zehn Millisekunden echter Rueckstand bei Grundpitch 1,49 sind
        // 0,0149 Datei-Sekunden. Bis 1,5 bleibt nur 0,01 absolute Reserve;
        // daher muss der Zug exakt 1,49 Sekunden dauern.
        let m = lage(0.0149, 120.0, 1.49);
        let s = lage(0.0, 120.0, 1.49);
        let plan = phasenkorrektur(&m, &s, 1.49, NUDGE_MAX_HAND).unwrap();
        assert!((plan.pitch - 1.5).abs() < 1e-12, "Pitch war {}", plan.pitch);
        assert!(
            (plan.dauer_s - 1.49).abs() < 1e-12,
            "Dauer war {}",
            plan.dauer_s
        );
        assert!((plan.dauer_s * (plan.pitch - 1.49) - 0.0149).abs() < 1e-12);
        assert!(plan.vollstaendig);

        // Dreissig Millisekunden Vorsprung bei 0,51: 0,0153 Datei-Sekunden
        // muessen mit 0,01 Reserve abgebaut werden.
        let m = lage(0.0, 120.0, 0.51);
        let s = lage(0.0153, 120.0, 0.51);
        let plan = phasenkorrektur(&m, &s, 0.51, NUDGE_MAX_HAND).unwrap();
        assert!((plan.pitch - 0.5).abs() < 1e-12, "Pitch war {}", plan.pitch);
        assert!(
            (plan.dauer_s - 1.53).abs() < 1e-12,
            "Dauer war {}",
            plan.dauer_s
        );
        assert!((plan.dauer_s * (plan.pitch - 0.51) + 0.0153).abs() < 1e-12);
        assert!(plan.vollstaendig);
    }

    #[test]
    fn ohne_pitchreserve_wird_phase_abgelehnt_statt_still_geklemmt() {
        let oben = lage(0.010, 120.0, 1.5);
        let oben_slave = lage(0.0, 120.0, 1.5);
        assert_eq!(
            phasenkorrektur(&oben, &oben_slave, 1.5, NUDGE_MAX_HAND),
            Err(SyncFehler::KeinePitchReserve)
        );

        let unten = lage(0.0, 120.0, 0.5);
        let unten_slave = lage(0.010, 120.0, 0.5);
        assert_eq!(
            phasenkorrektur(&unten, &unten_slave, 0.5, NUDGE_MAX_HAND),
            Err(SyncFehler::KeinePitchReserve)
        );

        // In Gegenrichtung ist an beiden Anschlaegen Platz.
        assert!(
            phasenkorrektur(
                &lage(0.0, 120.0, 1.5),
                &lage(0.01, 120.0, 1.5),
                1.5,
                NUDGE_MAX_HAND
            )
            .is_ok()
        );
        assert!(
            phasenkorrektur(
                &lage(0.01, 120.0, 0.5),
                &lage(0.0, 120.0, 0.5),
                0.5,
                NUDGE_MAX_HAND
            )
            .is_ok()
        );
    }

    #[test]
    fn unsinnige_eingaben_lassen_das_tempo_in_ruhe() {
        assert_eq!(phasen_nudge(f64::NAN, 0.5, NUDGE_MAX_HAND), 1.0);
        assert_eq!(phasen_nudge(0.01, 0.0, NUDGE_MAX_HAND), 1.0);
        assert_eq!(phasen_nudge(0.01, -1.0, NUDGE_MAX_HAND), 1.0);
    }

    #[test]
    fn der_waechter_schlaeft_hoechstens_bis_zum_fruehesten_korrekturende() {
        let ms = std::time::Duration::from_millis;
        assert_eq!(wartezeit(std::iter::empty()), WACHTAKT);
        assert_eq!(wartezeit([2.0].into_iter()), WACHTAKT);
        assert_eq!(wartezeit([0.030].into_iter()), ms(30));
        assert_eq!(wartezeit([0.470, 0.030, 0.080].into_iter()), ms(30));
        assert_eq!(wartezeit([-0.004, 0.0].into_iter()), WACHTAKT);
        assert_eq!(wartezeit([-0.004, 0.030].into_iter()), ms(30));
    }

    /// Wie lange ein Deck nach dem Ende seiner Korrektur noch mit verstelltem Tempo läuft: Korrekturen von einem halben
    /// Schlag bis zu zwei Sekunden, in jeder Lage zwischen zwei Blicken. Kontrolle: Mit dem festen Takt sind es bis zu
    /// 99 ms, bei 8 Prozent also 8 ms Phasenfehler.
    #[test]
    fn nach_dem_ende_einer_korrektur_laeuft_nichts_ueber() {
        let ueberhang = |schlaf: &dyn Fn(f64) -> f64| -> f64 {
            let mut groesster = 0.0f64;
            for ende_ms in 200..2_000 {
                // Der erste Blick nach dem Beginn liegt noch im gewöhnlichen Takt.
                let (ende, mut jetzt) = (f64::from(ende_ms) / 1_000.0, 0.1);
                while ende - jetzt > 1e-9 {
                    jetzt += schlaf(ende - jetzt);
                }
                groesster = groesster.max(jetzt - ende);
            }
            groesster
        };
        let neu = ueberhang(&|rest| wartezeit([rest].into_iter()).as_secs_f64());
        assert!(neu < 0.000_1, "{neu} s");
        let alt = ueberhang(&|_| WACHTAKT.as_secs_f64());
        assert!(alt > 0.095, "Kontrolle: {alt} s");
    }

    /// Angleichen in einer Korrektur: Am Ende der Korrektur liegen Deck und Sequenzer übereinander, wenn der Sequenzer
    /// das Grundtempo nimmt und der Anker um den Vorhalt zurückrückt. Kontrolle: ohne Vorhalt nicht.
    #[test]
    fn der_vorhalt_bringt_sequenzer_und_deck_am_ende_der_korrektur_zusammen() {
        let (anker, deck_s) = (0.12f64, 17.3f64);
        for (pitch, grund, rest) in [(1.08, 1.0, 0.31), (0.93, 1.0, 0.5), (1.02, 1.04, 0.2)] {
            let (grundpitch, weg) =
                korrekturvorhalt(Some((grund, rest)), pitch).expect("eine Korrektur läuft");
            assert_eq!(grundpitch, grund);
            let deck_am_ende = deck_s + pitch * rest - anker;
            let sequenzer = |anker: f64| deck_s - anker + grundpitch * rest;
            assert!((deck_am_ende - sequenzer(anker - weg)).abs() < 1e-9);
            assert!((deck_am_ende - sequenzer(anker)).abs() > 0.003, "Kontrolle");
        }
        assert_eq!(korrekturvorhalt(None, 1.08), None);
        assert_eq!(
            korrekturvorhalt(Some((1.0, -0.02)), 1.08),
            Some((1.0, 0.0)),
            "abgelaufen: kein Weg mehr, aber noch das Grundtempo"
        );
    }

    /// „Halten“ lässt zwei gleiche Decks in Ruhe, auch wenn nur eines Key-Lock hat: zwanzig Sekunden,
    /// zweihundert Blicke.
    #[test]
    fn halten_laesst_ein_keylock_deck_in_ruhe_das_richtig_liegt() {
        use crate::decode::TrackPuffer;
        let frames = 48_000 * 21;
        let quelle = std::sync::Arc::new(TrackPuffer::fuer_test(
            vec![0.1; frames * 2].into_boxed_slice(),
            2,
            48_000,
            frames,
        ));
        let [mut ohne, mut mit] = [false, true].map(|keylock| {
            let mut d = crate::deck::Deck::neu(48_000.0);
            assert!(d.lade(std::sync::Arc::clone(&quelle)).is_none());
            d.setze_keylock(keylock);
            d.play();
            d
        });
        let ruht = |master: u64, slave: u64| {
            let lage_bei = |frame: u64| lage(frame as f64 / 48_000.0, 128.0, 1.0);
            wachschritt(None, true, Some((lage_bei(master), lage_bei(slave)))) == Wachschritt::Ruhe
        };
        let mut am_kopf_verstellt = 0;
        for blick in 0..200 {
            for _ in 0..4_800 {
                let _ = ohne.naechster_frame();
                let _ = mit.naechster_frame();
            }
            assert!(ruht(ohne.hoerframe(), mit.hoerframe()), "Blick {blick}");
            am_kopf_verstellt += usize::from(!ruht(ohne.position(), mit.position()));
        }
        assert!(am_kopf_verstellt > 100, "Kontrolle: {am_kopf_verstellt}");
    }
}
