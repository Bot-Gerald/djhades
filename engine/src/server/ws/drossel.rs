//! Verbindungs- und Ratenbremse des WebSocket-Endpunkts.
//!
//! Zwei Grenzen, beide im Steuerpfad, keine im Callback. Origin, Host und Token bleiben die Schranke gegen Fremde;
//! diese hier ist die gegen Masse.
//!
//! Woran sich die Zahlen messen: Eine Hand, die einen Kanalfader oder den Crossfader so schnell zieht, wie Chrome
//! Mausereignisse liefert, erzeugt rund 60 Befehle je Sekunde und 7 je 100 ms — die Seite schickt je `input` genau
//! einen Befehl, und der Browser liefert Zeigerereignisse im Takt des Bildes. Der MCP-Adapter fährt einen Übergang
//! mit 15 Schritten je Sekunde und Regler (`uebergang::RATE_HZ`) und wartet sonst auf jede Antwort.

use std::time::Instant;

use serde::Deserialize;

/// Höchstzahl gleichzeitig offener, autorisierter WebSocket-Verbindungen.
pub(in crate::server) const MAX_VERBINDUNGEN: usize = 32;
/// Dauerrate je Verbindung in Befehlen je Sekunde.
pub(in crate::server) const BEFEHLE_JE_S: f64 = 1_200.0;
/// So viele Befehle darf eine Verbindung auf einmal schicken.
pub(in crate::server) const BEFEHLE_STOSS: f64 = 600.0;
/// Der eigene Eimer für Stop, Pause, Noten-aus und das Lesen des Stands.
pub(in crate::server) const VORFAHRT_JE_S: f64 = 200.0;
pub(in crate::server) const VORFAHRT_STOSS: f64 = 50.0;

/// Der Grund im Close-Frame (höchstens 123 Bytes).
pub(in crate::server) const GRUND_VOLL: &str = "Zu viele Verbindungen zur Engine";

/// Ein Eimer, der mit `rate` je Sekunde vollläuft, bis `stoss`.
#[derive(Debug, Clone, Copy)]
struct Eimer {
    inhalt: f64,
    stand: Instant,
    rate: f64,
    stoss: f64,
}

impl Eimer {
    fn neu(rate: f64, stoss: f64, jetzt: Instant) -> Self {
        Self {
            inhalt: stoss,
            stand: jetzt,
            rate,
            stoss,
        }
    }

    /// Nimmt einen Befehl heraus, wenn einer da ist.
    fn nimm(&mut self, jetzt: Instant) -> bool {
        let dt = jetzt.saturating_duration_since(self.stand).as_secs_f64();
        if jetzt > self.stand {
            self.stand = jetzt;
        }
        self.inhalt = (self.inhalt + dt * self.rate).min(self.stoss);
        if self.inhalt >= 1.0 {
            self.inhalt -= 1.0;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::server) enum Urteil {
    /// Im Budget.
    Frei,
    /// Über dem Budget, aber ein Vorfahrtbefehl mit eigenem Platz.
    Vorfahrt,
    /// Verworfen; `id`, soweit lesbar.
    Gebremst { id: Option<u32> },
}

/// Die Bremse einer Verbindung.
#[derive(Debug)]
pub(in crate::server) struct Drossel {
    normal: Eimer,
    vorfahrt: Eimer,
    pub(in crate::server) gebremst: u64,
    gemeldet: Option<Instant>,
}

impl Drossel {
    pub(in crate::server) fn neu(jetzt: Instant) -> Self {
        Self {
            normal: Eimer::neu(BEFEHLE_JE_S, BEFEHLE_STOSS, jetzt),
            vorfahrt: Eimer::neu(VORFAHRT_JE_S, VORFAHRT_STOSS, jetzt),
            gebremst: 0,
            gemeldet: None,
        }
    }

    /// Entscheidet über eine eingehende Textnachricht. Gelesen wird nur, wenn der Normaleimer leer ist — und dann nur
    /// der Kopf (`type`, `id`, `aktion`), nicht der ganze Befehl.
    pub(in crate::server) fn pruefe(&mut self, text: &str, jetzt: Instant) -> Urteil {
        if self.normal.nimm(jetzt) {
            return Urteil::Frei;
        }
        let kopf = serde_json::from_str::<Kopf>(text).ok();
        if kopf.as_ref().is_some_and(Kopf::hat_vorfahrt) && self.vorfahrt.nimm(jetzt) {
            return Urteil::Vorfahrt;
        }
        self.gebremst = self.gebremst.saturating_add(1);
        Urteil::Gebremst {
            id: kopf.and_then(|k| k.id),
        }
    }

    /// Ob ein Abweis ins Log gehört — höchstens einmal je Sekunde und Verbindung, sonst schriebe ein Sturm das Log voll.
    pub(in crate::server) fn melden(&mut self, jetzt: Instant) -> bool {
        let faellig = self
            .gemeldet
            .is_none_or(|t| jetzt.saturating_duration_since(t).as_secs_f64() >= 1.0);
        if faellig {
            self.gemeldet = Some(jetzt);
        }
        faellig
    }
}

/// Nur der Kopf einer Nachricht. Kein `deny_unknown_fields`: Alles andere wird überlesen.
#[derive(Deserialize)]
struct Kopf {
    #[serde(rename = "type")]
    typ: String,
    #[serde(default)]
    id: Option<u32>,
    #[serde(default)]
    aktion: Option<serde_json::Value>,
}

impl Kopf {
    /// Was unter Last erreichbar bleiben muss: anhalten, Noten lösen, Läufe abbrechen, den Stand lesen.
    fn hat_vorfahrt(&self) -> bool {
        match self.typ.as_str() {
            "ping" | "kontextLesen" | "getSettings" | "pause" | "stop" | "cue" | "seqStop"
            | "griffLoesen" | "seqNoteAus" | "seqZeitlinieStopp" | "recStop"
            | "dateivorschauStop" | "exportAbbrechen" | "libAnalyseStop" => true,
            "schnittTransport" => matches!(
                self.aktion.as_ref().and_then(serde_json::Value::as_str),
                Some("pause" | "stop" | "scrubAus")
            ),
            _ => false,
        }
    }
}

/// Der Satz an einen gebremsten Befehl.
pub(in crate::server) fn satz_gebremst() -> String {
    format!(
        "Zu viele Befehle auf dieser Verbindung: höchstens {} je Sekunde, kurz bis {} auf einmal. Dieser Befehl \
         wurde verworfen; Stop, Pause und Noten-aus kommen weiter durch.",
        BEFEHLE_JE_S as u32, BEFEHLE_STOSS as u32
    )
}

/// Der Satz an eine Verbindung über der Zahl.
pub(in crate::server) fn satz_voll() -> String {
    format!(
        "Zu viele Verbindungen: Die Engine bedient höchstens {MAX_VERBINDUNGEN} Fenster und Agenten zugleich. \
         Schliesse ein Fenster oder eine Agentensitzung; diese Seite versucht es gleich wieder."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn json(typ: &str, id: u32) -> String {
        format!("{{\"type\":\"{typ}\",\"id\":{id}}}")
    }

    /// Der Stoss geht durch, danach nur noch die Dauerrate — und eine Sekunde Pause füllt wieder auf.
    #[test]
    fn stoss_dann_dauerrate() {
        let t0 = Instant::now();
        let mut d = Drossel::neu(t0);
        let regler = json("setCrossfader", 7);
        let frei = (0..2_000)
            .filter(|_| d.pruefe(&regler, t0) == Urteil::Frei)
            .count();
        assert_eq!(
            frei, BEFEHLE_STOSS as usize,
            "im selben Augenblick genau der Stoss"
        );
        assert_eq!(d.pruefe(&regler, t0), Urteil::Gebremst { id: Some(7) });
        // 100 ms später: 120 neue Plätze.
        let t1 = t0 + Duration::from_millis(100);
        let frei = (0..1_000)
            .filter(|_| d.pruefe(&regler, t1) == Urteil::Frei)
            .count();
        assert_eq!(frei, (BEFEHLE_JE_S / 10.0) as usize);
        let t2 = t1 + Duration::from_secs(5);
        let frei = (0..2_000)
            .filter(|_| d.pruefe(&regler, t2) == Urteil::Frei)
            .count();
        assert_eq!(frei, BEFEHLE_STOSS as usize);
    }

    #[test]
    fn gemessene_handlast_bleibt_frei() {
        let t0 = Instant::now();
        let mut d = Drossel::neu(t0);
        let regler = json("reglerVerfolgt", 1);
        let je_s = 4 * 4 * 61;
        for i in 0..(10 * je_s) {
            let t = t0 + Duration::from_secs_f64(f64::from(i) / f64::from(je_s));
            assert_eq!(d.pruefe(&regler, t), Urteil::Frei, "Befehl {i}");
        }
        assert_eq!(d.gebremst, 0);
    }

    /// Unter einem Sturm kommen Stop, Noten-aus, Schnitt-Stop und das Lesen des Stands durch; ein Regler nicht
    /// (Kontrolle). Und auch der Vorfahrteimer ist begrenzt: „stop“ ist keine Hintertür.
    #[test]
    fn vorfahrt_unter_last_aber_begrenzt() {
        let t0 = Instant::now();
        let mut d = Drossel::neu(t0);
        let regler = json("setDeckGain", 3);
        while d.pruefe(&regler, t0) == Urteil::Frei {}
        assert_eq!(d.pruefe(&regler, t0), Urteil::Gebremst { id: Some(3) });
        for (text, id) in [
            (json("stop", 10), 10),
            (json("seqNoteAus", 11), 11),
            (json("kontextLesen", 12), 12),
            (
                "{\"type\":\"schnittTransport\",\"id\":13,\"aktion\":\"scrubAus\"}".to_string(),
                13,
            ),
        ] {
            assert_eq!(d.pruefe(&text, t0), Urteil::Vorfahrt, "id {id}");
        }
        let play = "{\"type\":\"schnittTransport\",\"id\":14,\"aktion\":\"play\"}";
        assert_eq!(d.pruefe(play, t0), Urteil::Gebremst { id: Some(14) });
        let stop = json("stop", 20);
        let durch = (0..1_000)
            .filter(|_| d.pruefe(&stop, t0) == Urteil::Vorfahrt)
            .count();
        assert_eq!(durch, VORFAHRT_STOSS as usize - 4);
        assert!(matches!(d.pruefe(&stop, t0), Urteil::Gebremst { .. }));
    }

    /// Kaputtes JSON zählt wie jeder Befehl und hat keine Vorfahrt; die Meldung ins Log kommt höchstens je Sekunde.
    #[test]
    fn kaputtes_und_log_drossel() {
        let t0 = Instant::now();
        let mut d = Drossel::neu(t0);
        while d.pruefe("{kaputt", t0) == Urteil::Frei {}
        assert_eq!(d.pruefe("{kaputt", t0), Urteil::Gebremst { id: None });
        assert!(d.melden(t0));
        assert!(!d.melden(t0 + Duration::from_millis(999)));
        assert!(d.melden(t0 + Duration::from_millis(1_000)));
    }

    #[test]
    fn saetze_und_grund_passen() {
        assert!(GRUND_VOLL.len() <= 123);
        assert!(satz_voll().contains("32"));
        assert!(satz_gebremst().contains("1200"));
    }
}
