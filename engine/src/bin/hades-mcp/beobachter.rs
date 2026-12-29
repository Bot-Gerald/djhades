//! Lesender Beobachter und begrenzte, belegbare Drahtmeldungen.
use serde_json::{Value, json};
use std::collections::VecDeque;

pub const URI: &str = "hades-live://ereignisse";
const MAX: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Messkopf {
    stream: u64,
    quelle: u64,
    block: u64,
    ns: u64,
    rate: u32,
}

impl Messkopf {
    fn lesen(v: &Value) -> Option<Self> {
        let kopf = Self {
            stream: v.get("streamGeneration")?.as_u64()?,
            quelle: v.get("quellenEpoche")?.as_u64()?,
            block: v.get("blockFolge")?.as_u64()?,
            ns: v.get("gemessenNs")?.as_u64()?,
            rate: u32::try_from(v.get("ausgabeRate")?.as_u64()?).ok()?,
        };
        (kopf.stream > 0 && kopf.block > 0 && kopf.rate > 0).then_some(kopf)
    }

    fn zeit(self) -> (u64, u64) {
        (self.block, self.ns)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Messpunkt {
    kopf: Messkopf,
    rest: Option<u64>,
    grund: Option<&'static str>,
}

impl Messpunkt {
    fn lesen(v: &Value) -> Option<Self> {
        let kopf = Messkopf::lesen(v)?;
        let (rest, grund) = match (v.get("restAusgabeFrames")?, v.get("ungueltigGrund")?) {
            (Value::Number(n), Value::Null) if kopf.quelle > 0 => (Some(n.as_u64()?), None),
            (Value::Null, Value::String(s)) => {
                let grund = match s.as_str() {
                    "keineQuelle" => "keineQuelle",
                    "pause" => "pause",
                    "ende" => "ende",
                    "loop" => "loop",
                    "slip" => "slip",
                    "seek" => "seek",
                    "pcmWarten" => "pcmWarten",
                    "deckInhalt" => "deckInhalt",
                    "messwert" => "messwert",
                    _ => return None,
                };
                (None, Some(grund))
            }
            _ => return None,
        };
        Some(Self { kopf, rest, grund })
    }

    fn warnung(self, stand: Messkopf) -> bool {
        self.grund.is_none()
            && self
                .rest
                .is_some_and(|r| r <= 30 * u64::from(self.kopf.rate))
            && self.kopf.stream == stand.stream
            && self.kopf.rate == stand.rate
            && self.kopf.quelle <= stand.quelle
            && self.kopf.block <= stand.block
            && self.kopf.ns <= stand.ns
    }

    fn wert(self) -> Value {
        json!({ "streamGeneration": self.kopf.stream, "quellenEpoche": self.kopf.quelle,
            "blockFolge": self.kopf.block, "gemessenNs": self.kopf.ns,
            "ausgabeRate": self.kopf.rate, "restAusgabeFrames": self.rest,
            "ungueltigGrund": self.grund })
    }
}

#[derive(Clone, Copy, Default)]
struct Warnstand {
    verbindung: u64,
    stream: u64,
    messkopf: Option<Messkopf>,
    warn_folge: u64,
    warnpunkt: Option<Messpunkt>,
    stoerung: Option<(&'static str, u64, u64)>,
    luecke: bool,
}

#[derive(Default)]
pub struct Archiv {
    folge: u64,
    eintraege: VecDeque<Value>,
    endwarnungen: [Warnstand; crate::ws::MAX_KANAELE],
}

impl Archiv {
    /// Nur die gemessene, gelatchte Warnfolge ableiten, niemals einen Statusrahmen
    /// als Engineereignis ausgeben oder seine Dateizeit im Adapter fortschreiben.
    pub fn status(&mut self, status: &Value, zeit_ms: u64, verbindung: u64) {
        if verbindung == 0 || status.get("type").and_then(Value::as_str) != Some("status") {
            return;
        }
        let Some(decks) = status.get("decks").and_then(Value::as_array) else {
            return;
        };
        let mut gemeldet = [None; crate::ws::MAX_KANAELE];
        let mut doppelt = [false; crate::ws::MAX_KANAELE];
        for deck in decks {
            let Some(i) = deck
                .get("deck")
                .and_then(Value::as_str)
                .and_then(crate::ws::deck_index)
            else {
                continue;
            };
            doppelt[i] |= gemeldet[i].is_some();
            gemeldet[i] = Some(deck);
        }
        for (i, meldung) in gemeldet.into_iter().enumerate() {
            let mut stand = self.endwarnungen[i];
            if doppelt[i] {
                self.messluecke(i, &mut stand, "deckDoppelt", json!({}), zeit_ms, verbindung);
                self.endwarnungen[i] = stand;
                continue;
            }
            let messung = meldung
                .and_then(|d| d.get("restMessung"))
                .filter(|m| !m.is_null());
            if let Some(m) = messung {
                self.rest_messung(i, m, zeit_ms, verbindung);
            } else if stand.verbindung != 0 {
                self.messluecke(
                    i,
                    &mut stand,
                    "messungFehlt",
                    json!({}),
                    zeit_ms,
                    verbindung,
                );
                self.endwarnungen[i] = stand;
            }
        }
    }

    fn messluecke(
        &mut self,
        deck: usize,
        stand: &mut Warnstand,
        grund: &'static str,
        mut daten: Value,
        zeit_ms: u64,
        verbindung: u64,
    ) {
        let stream = daten
            .get("streamGeneration")
            .and_then(Value::as_u64)
            .unwrap_or(stand.stream);
        let folge = daten
            .get("warnFolge")
            .and_then(Value::as_u64)
            .unwrap_or(stand.warn_folge);
        let stoerung = (grund, stream, folge);
        stand.luecke = true;
        if stand.stoerung == Some(stoerung) {
            return;
        }
        stand.stoerung = Some(stoerung);
        daten["streamGeneration"] = json!(stream);
        daten["warnFolge"] = json!(folge);
        daten["letzteGueltigeVerbindung"] = json!(stand.verbindung);
        daten["letzteQuellenEpoche"] = json!(stand.messkopf.map(|p| p.quelle));
        daten["deck"] = json!(((b'a' + deck as u8) as char).to_string());
        daten["grund"] = json!(grund);
        daten["messungAbgeleitet"] = json!(true);
        self.merken(
            "adapter",
            "deckEndwarnungLuecke",
            daten,
            zeit_ms,
            verbindung,
        );
    }

    fn rest_messung(&mut self, deck: usize, m: &Value, zeit_ms: u64, verbindung: u64) {
        let mut stand = self.endwarnungen[deck];
        let Some(kopf) = Messkopf::lesen(m) else {
            self.messluecke(
                deck,
                &mut stand,
                "messsatzUngueltig",
                json!({}),
                zeit_ms,
                verbindung,
            );
            self.endwarnungen[deck] = stand;
            return;
        };
        let Some(warn_folge) = m.get("warnFolge").and_then(Value::as_u64) else {
            self.messluecke(
                deck,
                &mut stand,
                "warnfolgeUngueltig",
                json!({}),
                zeit_ms,
                verbindung,
            );
            self.endwarnungen[deck] = stand;
            return;
        };
        let bezug = json!({ "streamGeneration": kopf.stream, "quellenEpoche": kopf.quelle,
            "blockFolge": kopf.block, "gemessenNs": kopf.ns, "warnFolge": warn_folge });
        if verbindung < stand.verbindung
            || (verbindung == stand.verbindung && kopf.stream < stand.stream)
        {
            self.messluecke(
                deck,
                &mut stand,
                "identitaetAlt",
                bezug,
                zeit_ms,
                verbindung,
            );
            self.endwarnungen[deck] = stand;
            return;
        }
        let anschluss = if stand.verbindung == 0 {
            "erststand"
        } else if stand.verbindung != verbindung {
            "wiederverbindung"
        } else if stand.stream != kopf.stream {
            "streamWechsel"
        } else {
            "fortlaufend"
        };
        if stand.verbindung != verbindung || stand.stream != kopf.stream {
            // Streamnummern können nach Engine-Neustart erneut vorkommen. Erststände
            // sind ausdrücklich historisch/unklar, keine neue Echtzeitwarnung.
            stand = Warnstand {
                verbindung,
                stream: kopf.stream,
                ..Warnstand::default()
            };
        }
        let vorher = stand.messkopf;
        let neu = vorher
            .is_none_or(|p| kopf.block >= p.block && kopf.ns >= p.ns && kopf.zeit() != p.zeit());
        let punkt = Messpunkt::lesen(m);
        let alter = m
            .get("alterMs")
            .and_then(Value::as_f64)
            .filter(|a| a.is_finite() && *a >= 0.0);
        let alt = alter.is_none_or(|a| a > 2000.0);
        let mut gestoert = false;
        if punkt.is_none() {
            self.messluecke(
                deck,
                &mut stand,
                "messsatzUngueltig",
                bezug.clone(),
                zeit_ms,
                verbindung,
            );
            gestoert = true;
        } else if vorher.is_some_and(|p| {
            kopf.block < p.block || kopf.ns < p.ns || kopf.quelle < p.quelle || kopf.rate != p.rate
        }) {
            self.messluecke(
                deck,
                &mut stand,
                "messpunktRuecklauf",
                bezug.clone(),
                zeit_ms,
                verbindung,
            );
            gestoert = true;
        } else if alt {
            self.messluecke(
                deck,
                &mut stand,
                "messungAlt",
                bezug.clone(),
                zeit_ms,
                verbindung,
            );
            gestoert = true;
        }
        // Warnfolge immer unabhängig vom aktuellen Punkt prüfen: Pre/Post desselben
        // Renderblocks und ein heute ungültiger Rest dürfen den Latch nicht verlieren.
        if warn_folge < stand.warn_folge {
            self.messluecke(
                deck,
                &mut stand,
                "warnfolgeRuecklauf",
                bezug,
                zeit_ms,
                verbindung,
            );
            gestoert = true;
        } else if warn_folge > stand.warn_folge {
            let delta = warn_folge - stand.warn_folge;
            let warnung = m
                .get("letzteWarnung")
                .and_then(Messpunkt::lesen)
                .filter(|p| {
                    p.warnung(kopf)
                        && vorher.is_none_or(|alt| p.kopf.block >= alt.block && p.kopf.ns >= alt.ns)
                        && stand.warnpunkt.is_none_or(|alt| {
                            p.kopf.block >= alt.kopf.block
                                && p.kopf.ns >= alt.kopf.ns
                                && p.kopf.zeit() != alt.kopf.zeit()
                        })
                });
            if let Some(p) = warnung {
                // Beide Nanosekundenwerte stammen aus derselben Callbackuhr;
                // alterMs bleibt das Alter des aktuellen, nicht des Warnpunkts.
                let warn_alter = alter.map(|a| a + (kopf.ns - p.kopf.ns) as f64 / 1_000_000.0);
                self.merken("adapter", "deckEndwarnung", json!({
                    "deck": ((b'a' + deck as u8) as char).to_string(), "messungAbgeleitet": true,
                    "streamGeneration": p.kopf.stream, "quellenEpoche": p.kopf.quelle,
                    "statusQuellenEpoche": kopf.quelle, "warnFolge": warn_folge,
                    "warnFolgeDavor": stand.warn_folge, "fehlendeWarnungen": delta - 1,
                    "anschluss": anschluss, "historischOderUnklar": anschluss != "fortlaufend" || stand.luecke || alt || warn_alter.is_none_or(|a| a > 2000.0) || p.kopf.quelle != kopf.quelle || !neu || gestoert || punkt.is_none_or(|p| p.rest.is_none()),
                    "aktuelleMessungGueltig": punkt.is_some_and(|p| p.rest.is_some()) && !gestoert,
                    "alterMs": alter, "warnAlterMs": warn_alter, "messpunkt": p.wert(),
                    "zeitbezug": "Nominaler Deckprogrammrest am Callbackmesspunkt bei unveränderter Steuerung und verfügbarem PCM; keine Hostzustellfrist oder garantierte Modellreaktion."
                }), zeit_ms, verbindung);
                stand.warnpunkt = Some(p);
            } else {
                let mut luecke = bezug;
                luecke["fehlendeWarnungen"] = json!(delta);
                self.messluecke(
                    deck,
                    &mut stand,
                    "warnpunktFehltOderUngueltig",
                    luecke,
                    zeit_ms,
                    verbindung,
                );
                gestoert = true;
            }
            // Auch nicht rekonstruierbare Warnungen sind gezählt und als Lücke
            // belegt; der gleiche defekte Latch wird nicht später frisch erfunden.
            stand.warn_folge = warn_folge;
        }
        if neu && !gestoert {
            stand.messkopf = Some(kopf);
        }
        if !gestoert {
            stand.stoerung = None;
            stand.luecke = false;
        }
        self.endwarnungen[deck] = stand;
    }

    pub fn engine(&mut self, e: &Value, zeit_ms: u64, verbindung: u64) {
        let Some(art) = e["type"].as_str() else {
            return;
        };
        // Keine Statuspolls, kompletten Projekte oder Notenlisten archivieren.
        if !matches!(
            art,
            "hello"
                | "trackLoaded"
                | "mischungGeaendert"
                | "seqZeitlinie"
                | "projektGeschrieben"
                | "exportGestartet"
                | "exportFertig"
                | "exportFehler"
                | "exportAbgebrochen"
                | "error"
        ) {
            return;
        }
        let mut daten = serde_json::Map::new();
        for feld in [
            "id",
            "deck",
            "art",
            "sitzung",
            "auftrag",
            "exportId",
            "protocolVersion",
            "sessionId",
            "engineVersion",
            "adresse",
            "transportRevision",
            "revision",
            "name",
            "grund",
            "message",
            "code",
            "gestelltVon",
        ] {
            if let Some(v) = e.get(feld) {
                // Skalare reichen zur Zuordnung. Auch fremde Texte bleiben begrenzt.
                let kurz = match v {
                    Value::String(s) => Some(Value::String(s.chars().take(512).collect())),
                    Value::Number(_) | Value::Bool(_) | Value::Null => Some(v.clone()),
                    _ => None,
                };
                if let Some(v) = kurz {
                    daten.insert(feld.into(), v);
                }
            }
        }
        self.merken("engine", art, Value::Object(daten), zeit_ms, verbindung);
    }

    pub fn getrennt(&mut self, grund: &str, zeit_ms: u64, verbindung: u64) {
        self.merken(
            "adapter",
            "verbindungGetrennt",
            json!({ "grund": grund.chars().take(512).collect::<String>() }),
            zeit_ms,
            verbindung,
        );
    }

    fn merken(&mut self, quelle: &str, art: &str, daten: Value, zeit_ms: u64, verbindung: u64) {
        self.folge = self.folge.saturating_add(1);
        self.eintraege
            .push_back(json!({ "folge": self.folge, "quelle": quelle,
            "art": art, "empfangenNachMs": zeit_ms, "verbindung": verbindung, "daten": daten }));
        while self.eintraege.len() > MAX {
            self.eintraege.pop_front();
        }
    }

    pub fn marke(&self) -> u64 {
        self.folge
    }

    pub fn auszug(&self) -> Value {
        json!({ "verfuegbar": true, "bisFolge": self.folge,
            "abFolge": self.eintraege.front().map(|e| e["folge"].clone()),
            "verworfen": self.folge.saturating_sub(self.eintraege.len() as u64),
            "grenze": MAX, "ereignisse": self.eintraege,
            "umfang": "Ausgewählte empfangene Engine-Ereignisse, ausdrücklich aus Callbackmessungen abgeleitete Endwarnungen/Lücken und gekennzeichnete Verbindungsabbrüche. Keine vollständige Änderungshistorie, keine Statusberichte.",
            "zeitbasis": "Monotone Millisekunden seit Start dieses Adapterdrahts; keine Engine-Uhr." })
    }
}

#[derive(Default)]
pub struct Abonnement {
    pub handshake: bool,
    pub initialisiert: bool,
    pub aktiv: bool,
    pub gemeldet: u64,
}

impl Abonnement {
    pub fn meldung(&mut self, folge: u64) -> Option<String> {
        if !self.initialisiert || !self.aktiv || folge <= self.gemeldet {
            return None;
        }
        self.gemeldet = folge;
        Some(json!({ "jsonrpc":"2.0", "method":"notifications/resources/updated", "params": { "uri": URI } }).to_string())
    }
}

pub fn beschreibung() -> Value {
    json!({ "uri": URI, "name":"Engine-Ereignisse", "mimeType":"application/json",
        "description":"Begrenzte Ereignisfolge mit Herkunft, Verlustzähler und ausdrücklich abgeleiteten nominalen Endwarnungen; keine lückenlose Historie oder garantierte Modellreaktion." })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn punkt(stream: u64, quelle: u64, block: u64, ns: u64, rest: Option<u64>) -> Value {
        json!({ "streamGeneration": stream, "quellenEpoche": quelle, "blockFolge": block,
            "gemessenNs": ns, "ausgabeRate": 48000, "restAusgabeFrames": rest,
            "ungueltigGrund": if rest.is_some() { Value::Null } else { json!("pause") } })
    }

    fn messung(punkt: &Value, warn_folge: u64, warnung: Option<&Value>) -> Value {
        let mut m = punkt.clone();
        m["warnFolge"] = json!(warn_folge);
        m["letzteWarnung"] = warnung.cloned().unwrap_or(Value::Null);
        m["alterMs"] = json!(0);
        m
    }

    fn sende(a: &mut Archiv, m: &Value, verbindung: u64) {
        a.status(
            &json!({ "type": "status", "decks": [{ "deck": "a", "restMessung": m }] }),
            42,
            verbindung,
        );
    }

    #[test]
    fn endwarnung_selber_renderblock_neue_warnfolge_und_inklusive_schwelle() {
        let mut a = Archiv::default();
        let vor = punkt(1, 1, 7, 10, Some(1440001));
        sende(&mut a, &messung(&vor, 0, None), 1);
        assert_eq!(a.marke(), 0);
        let nach = punkt(1, 1, 7, 11, Some(1440000));
        let m = messung(&nach, 1, Some(&nach));
        sende(&mut a, &m, 1);
        sende(&mut a, &m, 1);
        let v = a.auszug();
        assert_eq!(v["bisFolge"], 1);
        let e = &v["ereignisse"][0];
        assert_eq!(e["quelle"], "adapter");
        assert_eq!(e["art"], "deckEndwarnung");
        assert_eq!(e["daten"]["messungAbgeleitet"], true);
        assert_eq!(e["daten"]["messpunkt"]["blockFolge"], 7);
        assert_eq!(e["daten"]["messpunkt"]["gemessenNs"], 11);
        assert_eq!(e["daten"]["historischOderUnklar"], false);
        // Eine neue Warnnummer wird selbst bei identischem aktuellen Punkt geprüft.
        let mut gleich = messung(&nach, 2, Some(&vor));
        gleich["letzteWarnung"]["restAusgabeFrames"] = json!(1440001);
        sende(&mut a, &gleich, 1);
        assert_eq!(a.auszug()["ereignisse"][1]["art"], "deckEndwarnungLuecke");
        assert_eq!(a.auszug()["ereignisse"][1]["daten"]["fehlendeWarnungen"], 1);
    }

    #[test]
    fn endwarnung_ungueltiger_heutiger_rest_erhaelt_gelatchte_warnung_alter_quelle() {
        let mut a = Archiv::default();
        let vor = punkt(1, 1, 1, 10, Some(1440001));
        sende(&mut a, &messung(&vor, 0, None), 1);
        let warnung = punkt(1, 1, 2, 20, Some(1440000));
        let heute = punkt(1, 2, 2, 30, None);
        sende(&mut a, &messung(&heute, 1, Some(&warnung)), 1);
        let v = a.auszug();
        assert_eq!(v["bisFolge"], 1);
        let d = &v["ereignisse"][0]["daten"];
        assert_eq!(d["quellenEpoche"], 1);
        assert_eq!(d["statusQuellenEpoche"], 2);
        assert_eq!(d["streamGeneration"], 1);
        assert_eq!(d["aktuelleMessungGueltig"], false);
        assert_eq!(d["historischOderUnklar"], true);
    }

    #[test]
    fn endwarnung_identischer_aktueller_punkt_unterdrueckt_keinen_neuen_warncounter() {
        let mut a = Archiv::default();
        let p = punkt(1, 1, 7, 11, Some(1440000));
        sende(&mut a, &messung(&p, 0, None), 1);
        sende(&mut a, &messung(&p, 1, Some(&p)), 1);
        assert_eq!(a.marke(), 1);
        assert_eq!(a.auszug()["ereignisse"][0]["art"], "deckEndwarnung");
        assert_eq!(a.auszug()["ereignisse"][0]["daten"]["warnFolge"], 1);
        sende(&mut a, &messung(&p, 1, Some(&p)), 1);
        assert_eq!(a.marke(), 1);
    }

    #[test]
    fn endwarnung_alte_quelle_bleibt_bei_frischem_gueltigem_status_historisch() {
        let mut a = Archiv::default();
        let vor = punkt(1, 1, 1, 500_000_000, Some(1_440_001));
        sende(&mut a, &messung(&vor, 0, None), 1);
        let warnung = punkt(1, 1, 2, 1_000_000_000, Some(1_440_000));
        let heute = punkt(1, 2, 3, 5_000_000_000, Some(1_440_001));
        sende(&mut a, &messung(&heute, 1, Some(&warnung)), 1);
        let v = a.auszug();
        assert_eq!(v["bisFolge"], 1);
        assert_eq!(v["ereignisse"][0]["art"], "deckEndwarnung");
        let d = &v["ereignisse"][0]["daten"];
        assert_eq!(d["quellenEpoche"], 1);
        assert_eq!(d["statusQuellenEpoche"], 2);
        assert_eq!(d["warnFolge"], 1);
        assert_eq!(d["fehlendeWarnungen"], 0);
        assert_eq!(d["alterMs"], 0.0);
        assert_eq!(d["warnAlterMs"], 4000.0);
        assert_eq!(d["aktuelleMessungGueltig"], true);
        assert_eq!(d["historischOderUnklar"], true);
    }

    #[test]
    fn endwarnung_alter_latch_derselben_quelle_bleibt_bei_frischem_status_historisch() {
        let mut a = Archiv::default();
        let vor = punkt(1, 1, 1, 500_000_000, Some(1_440_001));
        sende(&mut a, &messung(&vor, 0, None), 1);
        let warnung = punkt(1, 1, 2, 1_000_000_000, Some(1_440_000));
        let heute = punkt(1, 1, 3, 5_000_000_000, Some(1_440_001));
        sende(&mut a, &messung(&heute, 1, Some(&warnung)), 1);
        let v = a.auszug();
        assert_eq!(v["bisFolge"], 1);
        assert_eq!(v["ereignisse"][0]["art"], "deckEndwarnung");
        let d = &v["ereignisse"][0]["daten"];
        assert_eq!(d["quellenEpoche"], 1);
        assert_eq!(d["statusQuellenEpoche"], 1);
        assert_eq!(d["warnFolge"], 1);
        assert_eq!(d["fehlendeWarnungen"], 0);
        assert_eq!(d["alterMs"], 0.0);
        assert_eq!(d["warnAlterMs"], 4000.0);
        assert_eq!(d["aktuelleMessungGueltig"], true);
        assert_eq!(d["historischOderUnklar"], true);
    }

    #[test]
    fn endwarnung_ueberholte_warnungen_und_defekter_latch_bleiben_sichtbare_luecken() {
        let mut a = Archiv::default();
        let p = punkt(1, 1, 1, 1, Some(1440001));
        sende(&mut a, &messung(&p, 0, None), 1);
        let p = punkt(1, 1, 2, 2, Some(1440000));
        sende(&mut a, &messung(&p, 3, Some(&p)), 1);
        assert_eq!(a.auszug()["ereignisse"][0]["daten"]["fehlendeWarnungen"], 2);
        let p = punkt(1, 1, 3, 3, Some(1440000));
        let m = messung(&p, 5, None);
        sende(&mut a, &m, 1);
        sende(&mut a, &m, 1);
        let v = a.auszug();
        assert_eq!(v["bisFolge"], 2);
        assert_eq!(v["ereignisse"][1]["art"], "deckEndwarnungLuecke");
        assert_eq!(v["ereignisse"][1]["daten"]["fehlendeWarnungen"], 2);
        let p = punkt(1, 1, 4, 4, Some(1439999));
        sende(&mut a, &messung(&p, 6, Some(&p)), 1);
        assert_eq!(a.auszug()["ereignisse"][2]["daten"]["fehlendeWarnungen"], 0);
    }

    #[test]
    fn endwarnung_wiederverbindung_ist_ein_historischer_erststand_keine_echtzeitgarantie() {
        let mut a = Archiv::default();
        let p = punkt(1, 1, 9, 9, Some(1440000));
        let m = messung(&p, 1, Some(&p));
        sende(&mut a, &m, 1);
        sende(&mut a, &m, 2);
        sende(&mut a, &m, 2);
        let v = a.auszug();
        assert_eq!(v["bisFolge"], 2);
        assert_eq!(v["ereignisse"][1]["verbindung"], 2);
        assert_eq!(v["ereignisse"][1]["daten"]["anschluss"], "wiederverbindung");
        assert_eq!(v["ereignisse"][1]["daten"]["historischOderUnklar"], true);
        // Ein Engine-Neustart kann dieselben Streamnummern mit kleineren Blöcken liefern.
        let neu = punkt(1, 1, 1, 1, Some(1440000));
        sende(&mut a, &messung(&neu, 1, Some(&neu)), 3);
        assert_eq!(
            a.auszug()["ereignisse"][2]["daten"]["historischOderUnklar"],
            true
        );
    }

    #[test]
    fn endwarnung_alte_streams_warnzaehler_und_messpunkte_setzen_den_stand_nicht_zurueck() {
        let mut a = Archiv::default();
        let p = punkt(2, 2, 2, 20, Some(1440001));
        sende(&mut a, &messung(&p, 0, None), 1);
        let alt = punkt(1, 1, 1, 10, Some(1440000));
        sende(&mut a, &messung(&alt, 9, Some(&alt)), 1);
        assert_eq!(
            a.auszug()["ereignisse"][0]["daten"]["grund"],
            "identitaetAlt"
        );
        let p = punkt(2, 2, 3, 30, Some(1440000));
        sende(&mut a, &messung(&p, 1, Some(&p)), 1);
        sende(&mut a, &messung(&p, 0, None), 1);
        let alt = punkt(2, 1, 2, 20, Some(1440000));
        sende(&mut a, &messung(&alt, 1, Some(&alt)), 1);
        let v = a.auszug();
        assert_eq!(v["ereignisse"][1]["art"], "deckEndwarnung");
        assert_eq!(v["ereignisse"][2]["daten"]["grund"], "warnfolgeRuecklauf");
        assert_eq!(v["ereignisse"][3]["daten"]["grund"], "messpunktRuecklauf");
        assert_eq!(a.endwarnungen[0].stream, 2);
        assert_eq!(a.endwarnungen[0].warn_folge, 1);
        assert_eq!(a.endwarnungen[0].messkopf.unwrap().ns, 30);
    }

    #[test]
    fn endwarnung_torn_fremde_und_ueber_der_schwelle_liegende_warnpunkte_werden_nicht_erfunden() {
        for (feld, wert) in [
            ("streamGeneration", json!(2)),
            ("quellenEpoche", json!(2)),
            ("blockFolge", json!(99)),
            ("gemessenNs", json!(99)),
            ("ausgabeRate", json!(0)),
            ("restAusgabeFrames", json!(1440001)),
            ("ungueltigGrund", json!("pause")),
        ] {
            let mut a = Archiv::default();
            let vor = punkt(1, 1, 1, 1, Some(1440001));
            sende(&mut a, &messung(&vor, 0, None), 1);
            let p = punkt(1, 1, 2, 2, Some(1440000));
            let mut falsch = p.clone();
            falsch[feld] = wert;
            sende(&mut a, &messung(&p, 1, Some(&falsch)), 1);
            assert_eq!(
                a.auszug()["ereignisse"][0]["art"],
                "deckEndwarnungLuecke",
                "{feld}"
            );
            assert_eq!(
                a.auszug()["ereignisse"][0]["daten"]["fehlendeWarnungen"],
                1,
                "{feld}"
            );
        }
    }

    #[test]
    fn endwarnung_fehlende_und_alte_messungen_werden_begrenzt_markiert() {
        let mut a = Archiv::default();
        let p = punkt(1, 1, 1, 1, Some(1440001));
        sende(&mut a, &messung(&p, 0, None), 1);
        for _ in 0..200 {
            a.status(&json!({ "type": "status", "decks": [] }), 43, 1);
        }
        assert_eq!(a.marke(), 1);
        assert_eq!(
            a.auszug()["ereignisse"][0]["daten"]["grund"],
            "messungFehlt"
        );
        let p = punkt(1, 1, 2, 2, Some(1440000));
        let mut m = messung(&p, 1, Some(&p));
        m["alterMs"] = json!(2001);
        sende(&mut a, &m, 1);
        assert_eq!(a.auszug()["ereignisse"][1]["daten"]["grund"], "messungAlt");
        assert_eq!(
            a.auszug()["ereignisse"][2]["daten"]["historischOderUnklar"],
            true
        );
    }

    #[test]
    fn endwarnung_behaelt_ringverlust_und_das_bestehende_abonnement() {
        let mut a = Archiv::default();
        let p = punkt(1, 1, 1, 1, Some(1440001));
        sende(&mut a, &messung(&p, 0, None), 1);
        for n in 1..=130 {
            let p = punkt(1, 1, n + 1, n + 1, Some(1440000));
            sende(&mut a, &messung(&p, n, Some(&p)), 1);
        }
        let v = a.auszug();
        assert_eq!(v["bisFolge"], 130);
        assert_eq!(v["abFolge"], 3);
        assert_eq!(v["verworfen"], 2);
        assert_eq!(v["ereignisse"][127]["daten"]["warnFolge"], 130);
        let mut abo = Abonnement {
            handshake: true,
            initialisiert: true,
            aktiv: true,
            gemeldet: 0,
        };
        let m: Value = serde_json::from_str(&abo.meldung(a.marke()).unwrap()).unwrap();
        assert_eq!(m["params"]["uri"], URI);
        assert!(abo.meldung(a.marke()).is_none());
        abo.aktiv = false;
        assert!(abo.meldung(a.marke() + 1).is_none());
    }
    #[test]
    fn nur_echte_ausgewaehlte_ereignisse_mit_begrenzung() {
        let mut a = Archiv::default();
        for _ in 0..200 {
            a.engine(&json!({"type":"status", "decks":[]}), 1, 1);
        }
        assert_eq!(a.marke(), 0);
        for id in 1..=130 {
            a.engine(
                &json!({"type":"exportGestartet", "exportId":id, "auftrag":id, "art":"schnitt"}),
                id,
                2,
            );
        }
        let v = a.auszug();
        assert_eq!(v["verworfen"], 2);
        assert_eq!(v["abFolge"], 3);
        assert_eq!(v["ereignisse"][127]["daten"]["exportId"], 130);
        a.getrennt("Socket geschlossen", 131, 2);
        assert_eq!(a.auszug()["ereignisse"][127]["quelle"], "adapter");
    }
    #[test]
    fn keine_meldung_ohne_initialisierung_abo_oder_neue_folge() {
        let mut a = Abonnement::default();
        assert!(a.meldung(4).is_none());
        a.aktiv = true;
        assert!(a.meldung(4).is_none());
        a.initialisiert = true;
        let m: Value = serde_json::from_str(&a.meldung(4).unwrap()).unwrap();
        assert!(m.get("id").is_none());
        assert_eq!(m["params"]["uri"], URI);
        assert!(a.meldung(4).is_none());
        a.aktiv = false;
        assert!(a.meldung(5).is_none());
    }
}
