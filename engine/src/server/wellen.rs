//! Die Wellenrouten: `/wellenform-datei`, `/wellen-ausschnitt`,
//! `/wellen-samples` — jede Anfrage als Auftrag an den einen Haushalt.
//!
//! Ein ganz dekodierter Fünf-Minuten-Track kostet rund 105 MiB `f32`; ein Dutzend
//! davon gleichzeitig wäre mehr als ein Gigabyte Spitzenspeicher und zwölf Kerne
//! voll Arbeit, die elfmal weggeworfen wird. Hier steht der Weg von der Route zum
//! Auftrag: Quellenprobe, Kennung, Bedarf, und das Ergebnis als geliehene Bytes
//! ohne Kopie.

use std::mem::{size_of, size_of_val};
use std::path::PathBuf;
use std::sync::Arc;

#[path = "wellen_instrumente.rs"]
mod instrumente;

use crate::projekt::Fingerprint;
use crate::ressourcen::broker::{Brokerfehler, Erzeugt, Laufzeitbroker};
use crate::ressourcen::dateifassung::{Dateifassung, inhaltsquelle};
use crate::ressourcen::pcm_stream::{PCM_STREAM_DECODER_REVISION, PcmQuelle};
use crate::ressourcen::quellanker::{Quellanker, Quellenhaltung};
use crate::ressourcen::spektrogramm::Materialwahl;
use crate::ressourcen::wellenfenster::{
    Analysebereich, Pyramidenanfrage, Quellenmetadaten, SAMPLE_ARBEIT_MAX_BYTES,
    SAMPLE_ERGEBNIS_MAX_BYTES, SAMPLE_FRAMES_MAX, WELLEN_ARBEIT_MAX_BYTES,
    WELLEN_ERGEBNIS_MAX_BYTES, Wellenquelle, analyse_fenster_ab, hwp_gesamt_in_hwf_begrenzt,
    pyramiden_ausschnitt, samples_fenster,
};
use crate::ressourcen::{
    Absicht, Bedarf, Jobklasse, RessourcenLeihe, Ressourcenart, Ressourcenschluessel,
};

/// Decoder-/Nullpunktrevision des begrenzten Symphonia-Pfads. Sie ist Teil
/// jeder Quellenkennung; eine semantische Aenderung darf keinen alten
/// Cacheeintrag als neues Resultat ausgeben.
pub const WELLEN_DECODER_REVISION: u32 = 2;

/// Ein Quellenvergleich scheitert vor Decoder und Ergebnisauftrag.
#[derive(Debug)]
pub(super) enum QuellenauftragFehler {
    Broker(Brokerfehler),
    Fassung,
}
impl From<Brokerfehler> for QuellenauftragFehler {
    fn from(e: Brokerfehler) -> Self {
        Self::Broker(e)
    }
}
impl std::fmt::Display for QuellenauftragFehler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Broker(e) => std::fmt::Display::fmt(e, f),
            Self::Fassung => f.write_str("Die Quelldatei wurde seit der Anzeige ersetzt. Quelle erneut pruefen und Ausschnitt neu waehlen."),
        }
    }
}
impl QuellenauftragFehler {
    pub(super) fn in_broker(self) -> Brokerfehler {
        match self {
            Self::Broker(e) => e,
            Self::Fassung => Brokerfehler::Arbeit(Self::Fassung.to_string().into()),
        }
    }
}

/// Identitaet des echten held Producers, identisch zum Header der Wellenlease.
pub(super) fn pruefe_quellenfassung(
    fassung: &Dateifassung,
    erwartet: Option<&str>,
) -> Result<(), QuellenauftragFehler> {
    let Some(erwartet) = erwartet else {
        return Ok(());
    };
    if erwartet.len() > WELLEN_FASSUNGS_BYTES as usize || !erwartet.is_ascii() {
        return Err(QuellenauftragFehler::Fassung);
    }
    let s = fassung
        .quellschluessel(WELLEN_DECODER_REVISION)
        .map_err(arbeitsfehler)?;
    let wirklich = format!("{}:{}:{}", s.algorithmus, s.decoder_revision, s.fingerprint);
    if erwartet != wirklich {
        return Err(QuellenauftragFehler::Fassung);
    }
    Ok(())
}

/// HWP/HWS-Verfahrensrevision des fensterweisen Pfads. Der Bytevertrag bleibt
/// Version 1, die Berechnung langer Farb-/Onsetspuren geschieht jedoch mit
/// begrenztem Kontext und braucht deshalb eine eigene Cachegeneration.
const WELLEN_VERFAHREN_REVISION: u32 = 2;

/// Fuer sehr lange Quellen darf die Uebersicht grober werden, aber nie ueber diese
/// feste Zahl residenter Spalten hinauswachsen.
pub const UEBERSICHT_BUCKETS_MAX: u32 = 100_000;

const MIB: u64 = 1024 * 1024;
const QUELLENPROBE_ARBEIT_MAX_BYTES: u64 = 48 * MIB;
const QUELLENPROBE_ERGEBNIS_MAX_BYTES: u64 = 128 * 1024;
const QUELLENPROBE_REVISION: u32 = 1;
const GESAMTWELLE_VERFAHREN_REVISION: u32 = 3;
const GESAMTWELLE_ERGEBNIS_MAX_BYTES: u64 = 32 + UEBERSICHT_BUCKETS_MAX as u64 * 4;

/// Die Antwort der Dateirouten auf einen Auftragsfehler, der weder ein Absturz (`Worker`, 500) noch
/// ein überholter Auftrag (409 an `/stems-trennen`) ist.
///
/// 423 Locked heißt: nicht der Inhalt, die Sperre. Der Client unterscheidet damit zwischen
/// „warte“ (423) und „diese Datei geht nicht“ (422), und `schnitt.js` hält 423 wie 422 für „die
/// Datei gibt es, nur dieser Ausschnitt geht nicht“ (nur 404 heißt: es gibt sie nicht).
pub(super) fn auftragsfehler_antwort(e: &Brokerfehler) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    match e {
        Brokerfehler::QuelleBelegt => (StatusCode::LOCKED, e.to_string()).into_response(),
        _ => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("nicht dekodierbar: {e:?}"),
        )
            .into_response(),
    }
}

/// Zusaetzliche, strikt begrenzte Metadaten neben unveraenderten Wellenbytes.
const WELLEN_FASSUNGS_BYTES: u64 = 1024;

#[derive(Debug)]
pub struct Wellenbytes {
    bytes: Vec<u8>,
    quellenfassung: String,
}

/// Die Quellenfassung einer Datei, wie die Wellenrouten sie im Kopf `x-hades-quellen-fassung` nennen — `None`, wenn die
/// Datei sich unter der Haltung schon geändert hat.
///
/// Eine Formel für zwei Antworten: Die Welle (`Wellenbytes::aus`) und der Dateikopf (`/wellenform-datei?kopf=true`)
/// rechnen sie hier. Nur wenn beide dieselbe Zeichenkette liefern, kann eine offene Schnittseite mit dem billigen Kopf
/// fragen, ob ihre gezeichnete Welle noch zur Datei gehört.
pub fn wellen_quellenfassung(fassung: &Dateifassung) -> Option<String> {
    let schluessel = fassung.quellschluessel(WELLEN_DECODER_REVISION).ok()?;
    Some(format!(
        "{}:{}:{}",
        schluessel.algorithmus, schluessel.decoder_revision, schluessel.fingerprint
    ))
}

impl Wellenbytes {
    fn aus(
        bytes: Vec<u8>,
        fassung: &Dateifassung,
    ) -> Result<Self, crate::ressourcen::wellenfenster::Fensterfehler> {
        let quellenfassung = wellen_quellenfassung(fassung)
            .ok_or(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
        let meta = quellenfassung.capacity() as u64 + size_of::<Self>() as u64;
        if meta > WELLEN_FASSUNGS_BYTES {
            return Err(
                crate::ressourcen::wellenfenster::Fensterfehler::ErgebnisZuGross {
                    bytes: meta,
                    grenze: WELLEN_FASSUNGS_BYTES,
                },
            );
        }
        Ok(Self {
            bytes,
            quellenfassung,
        })
    }

    pub fn quellenfassung(&self) -> &str {
        &self.quellenfassung
    }
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }
    fn resident(&self) -> u64 {
        self.bytes.capacity() as u64
            + self.quellenfassung.capacity() as u64
            + size_of::<Self>() as u64
    }
}

impl std::ops::Deref for Wellenbytes {
    type Target = [u8];
    fn deref(&self) -> &Self::Target {
        &self.bytes
    }
}

struct GelieheneAntwort(RessourcenLeihe<Wellenbytes>);

impl AsRef<[u8]> for GelieheneAntwort {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// Uebergibt die Cache-Leihe ohne Kopie an Axum. Solange die Antwort lebt,
/// ist der Eintrag gepinnt; der Cache kann ihren Puffer weder verdraengen
/// noch als letzten Besitzer im Audiocallback freigeben.
pub fn antwortbytes(leihe: RessourcenLeihe<Wellenbytes>) -> axum::body::Bytes {
    axum::body::Bytes::from_owner(GelieheneAntwort(leihe))
}

/// Die Quellenprobe liest bei VBR-Dateien notfalls bis EOF, baut dabei aber kein
/// PCM auf. Auch sie ist dedupliziert und abbrechbar. Danach rechnet die
/// Wellenpyramide in festen PCM-Fenstern; die abschliessende HWP1->HWF1-Abbildung
/// bleibt auf 100.000 Buckets begrenzt.
pub async fn gesamtwellenform(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
) -> Result<RessourcenLeihe<Wellenbytes>, Brokerfehler> {
    // Der Worker der Pyramide haelt sie selbst: Geht der letzte Warter vor ihm, bleibt die Datei gehalten, bis er endet.
    let (quelle, lease) = pcm_quelle_anfordern(broker, pfad).await?;
    let info = quelle.info();
    let frames = info
        .frames
        .ok_or_else(|| arbeitsfehler("spielbare Quellenlaenge ist unbekannt"))?;
    if frames == 0 || info.abtastrate == 0 {
        return Err(arbeitsfehler("Audiodatei enthaelt keine spielbaren Frames"));
    }

    // `pyramiden_ausschnitt` nimmt Sekunden und bildet das Ende mit `floor` zurueck
    // auf Frames ab. Die unmittelbar naechste darstellbare Zahl verhindert, dass
    // Rundung dabei genau den letzten Frame verliert; sie ist deutlich kleiner als ein
    // Audioframe.
    let dauer_s = f64::from_bits(
        (frames as f64 / f64::from(info.abtastrate))
            .to_bits()
            .saturating_add(1),
    );
    if !dauer_s.is_finite() || dauer_s <= 0.0 {
        return Err(arbeitsfehler("spielbare Quellenlaenge ist ungueltig"));
    }
    let spalten = frames
        .div_ceil(128)
        .clamp(1, u64::from(UEBERSICHT_BUCKETS_MAX)) as u32;
    let fassung = quelle.fassung().clone();
    let ressourcenquelle = dateiquelle(&fassung, None)?;
    let bedarf = Bedarf {
        klasse: Jobklasse::SichtbareWelle,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: WELLEN_ARBEIT_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        bytes_ergebnis_max: GESAMTWELLE_ERGEBNIS_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle: ressourcenquelle,
            art: Ressourcenart::Wellenpyramide,
            verfahrens_revision: GESAMTWELLE_VERFAHREN_REVISION,
            parameter_digest: digest_u64(&[
                frames,
                u64::from(info.abtastrate),
                u64::from(UEBERSICHT_BUCKETS_MAX),
            ]),
        }),
        absicht: None,
    };
    broker
        .anfordern_haltend(lease.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let hwp = pyramiden_ausschnitt(
                &lease,
                Pyramidenanfrage {
                    von_s: 0.0,
                    bis_s: dauer_s,
                    spalten,
                    mit_farbe: true,
                    mit_onsets: false,
                },
                &mut abbrechen,
            )?;
            let hwf = hwp_gesamt_in_hwf_begrenzt(
                &hwp.bytes,
                frames,
                UEBERSICHT_BUCKETS_MAX,
                &mut abbrechen,
            )?;
            let danach = lease
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            let bytes = hwf.bytes;
            let resident = bytes.capacity() as u64;
            if resident > GESAMTWELLE_ERGEBNIS_MAX_BYTES {
                return Err(
                    crate::ressourcen::wellenfenster::Fensterfehler::ErgebnisZuGross {
                        bytes: resident,
                        grenze: GESAMTWELLE_ERGEBNIS_MAX_BYTES,
                    },
                );
            }
            let ergebnis = Wellenbytes::aus(bytes, &fassung)?;
            let resident = ergebnis.resident();
            Ok(Erzeugt::neu(ergebnis, resident))
        })
        .await
}

/// Die Quellenprobe fuer eine Welle — mit der Lease, die der Aufrufer fuer die
/// Dauer seiner Arbeit behaelt (`let (quelle, _lease) = …`; ein `_` allein liesse
/// sie sofort los).
async fn pcm_quelle_anfordern(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
) -> Result<(RessourcenLeihe<PcmQuelle>, Quellenhaltung), Brokerfehler> {
    let haltung = broker
        .quelle_halten(&pfad, Jobklasse::SichtbareWelle)
        .await?;
    let fassung = haltung.fassung().clone();
    let quellschluessel = fassung
        .quellschluessel(PCM_STREAM_DECODER_REVISION)
        .map_err(arbeitsfehler)?;
    let bedarf = Bedarf {
        klasse: Jobklasse::SichtbareWelle,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: QUELLENPROBE_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: QUELLENPROBE_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle: quellschluessel,
            art: Ressourcenart::Quelleninfo,
            verfahrens_revision: QUELLENPROBE_REVISION,
            parameter_digest: 0,
        }),
        absicht: None,
    };
    let unter_der_lease = haltung.clone();
    let quelle = broker
        .anfordern(bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            // Die Fassung ist schon bestimmt (samt Hash, wo es keine ChangeTime gibt)
            // und die Lease gehalten: Der Job liest die Bytes ueber denselben Griff
            // und prueft am Ende billig dessen Fassung. Die Quelle, die in den
            // Zwischenspeicher geht, traegt den Griff nicht.
            let quelle = PcmQuelle::aus_haltung(&unter_der_lease, &mut abbrechen)?;
            let resident = size_of::<PcmQuelle>() as u64
                + quelle.pfad().as_os_str().to_string_lossy().len() as u64
                + quelle.schluessel().algorithmus.len() as u64
                + quelle.schluessel().fingerprint.len() as u64;
            Ok::<_, crate::ressourcen::pcm_stream::Streamfehler>(Erzeugt::neu(quelle, resident))
        })
        .await?;
    Ok((quelle, haltung))
}

/// Der Pfadfall ist fuer eigenstaendige Auftraege.
pub enum Analysequelle {
    Gehalten(Quellenhaltung),
    Pfad(PathBuf),
}
impl From<PathBuf> for Analysequelle {
    fn from(pfad: PathBuf) -> Self {
        Self::Pfad(pfad)
    }
}
impl From<Quellenhaltung> for Analysequelle {
    fn from(haltung: Quellenhaltung) -> Self {
        Self::Gehalten(haltung)
    }
}
impl Analysequelle {
    async fn halten(self, broker: &Laufzeitbroker) -> Result<Quellenhaltung, Brokerfehler> {
        match self {
            Self::Gehalten(haltung) => Ok(haltung),
            Self::Pfad(pfad) => broker.quelle_halten(&pfad, Jobklasse::Analyse).await,
        }
    }
}

/// Abtastrate, Kanäle und Länge einer Quelle für die Routen, die ihren Bereich in Sekunden bekommen und in
/// Frames rechnen müssen (`/schnitt-slices`, `/schnitt-lautheit`, `/noten-vorschlag`) — gelesen im Haushalt
/// unter der Haltung.
///
/// Eine gesperrte Datei antwortet hier wie im Auftrag: `Brokerfehler::QuelleBelegt` (423 mit dem Satz).
pub async fn quellenkopf(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
) -> Result<(Quellenmetadaten, Quellenhaltung), Brokerfehler> {
    // Die Haltung bleibt gehalten, bis die Probe zurück ist (ein `_` allein liesse sie sofort los).
    let (quelle, haltung) = pcm_quelle_anfordern(broker, pfad.clone()).await?;
    let info = quelle.info();
    #[cfg(test)]
    crate::ressourcen::haltepunkt::an_der_datei(&pfad.with_extension("kopf-vor-resultat"));
    Ok((
        Quellenmetadaten {
            abtastrate: info.abtastrate,
            kanaele: info.kanaele,
            frames: info.frames,
        },
        haltung,
    ))
}

fn arbeitsfehler(fehler: impl std::fmt::Display) -> Brokerfehler {
    Brokerfehler::Arbeit(Arc::from(fehler.to_string()))
}

fn dateiquelle(
    fassung: &Dateifassung,
    fingerprint: Option<&Fingerprint>,
) -> Result<crate::ressourcen::Quellschluessel, Brokerfehler> {
    match fingerprint {
        Some(fingerprint) => inhaltsquelle(
            &fingerprint.algorithm,
            &fingerprint.value,
            WELLEN_DECODER_REVISION,
        ),
        None => fassung.quellschluessel(WELLEN_DECODER_REVISION),
    }
    .map_err(arbeitsfehler)
}

fn digest_u64(teile: &[u64]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for teil in teile {
        for byte in teil.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

fn sekunden_bits(wert: f64) -> u64 {
    if wert == 0.0 { 0 } else { wert.to_bits() }
}

pub(super) fn material_quellenfassung(
    fassung: &Dateifassung,
) -> Result<String, crate::ressourcen::wellenfenster::Fensterfehler> {
    let q = fassung
        .quellschluessel(WELLEN_DECODER_REVISION)
        .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
    Ok(format!(
        "{}:{}:{}",
        q.algorithmus, q.decoder_revision, q.fingerprint
    ))
}

/// Die Dateifassung wird vor und nach dem Decode verglichen, damit eine gerade
/// ersetzte Quelldatei niemals unter einer alten Kennung erscheint.
pub async fn pyramidenfenster(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
    fingerprint: Option<Fingerprint>,
    anfrage: Pyramidenanfrage,
    absicht: Option<Absicht>,
) -> Result<RessourcenLeihe<Wellenbytes>, Brokerfehler> {
    pyramidenfenster_mit_abbruch(broker, pfad, fingerprint, anfrage, absicht, || false).await
}

/// Wie [`pyramidenfenster`], mit einem zusaetzlichen Abbruchsignal des
/// aufrufenden Bedienvorgangs. Damit beendet auch Entladen oder ein neuerer
/// Deckauftrag die bereits laufende, lange Gesamtwelle am naechsten Paket.
pub async fn pyramidenfenster_mit_abbruch<F>(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
    fingerprint: Option<Fingerprint>,
    anfrage: Pyramidenanfrage,
    absicht: Option<Absicht>,
    mut soll_zusaetzlich_abbrechen: F,
) -> Result<RessourcenLeihe<Wellenbytes>, Brokerfehler>
where
    F: FnMut() -> bool + Send + 'static,
{
    if soll_zusaetzlich_abbrechen() {
        return Err(Brokerfehler::Abgebrochen);
    }
    let haltung = broker
        .quelle_halten(&pfad, Jobklasse::SichtbareWelle)
        .await?;
    let gehalten = (Arc::clone(haltung.anker()), haltung.fassung().clone());
    pyramidenfenster_aus_anker(
        broker,
        gehalten,
        fingerprint,
        anfrage,
        absicht,
        soll_zusaetzlich_abbrechen,
    )
    .await
}

pub async fn pyramidenfenster_gehalten_mit_abbruch<F>(
    broker: &Laufzeitbroker,
    quelle: &PcmQuelle,
    anfrage: Pyramidenanfrage,
    absicht: Option<Absicht>,
    soll_zusaetzlich_abbrechen: F,
) -> Result<RessourcenLeihe<Wellenbytes>, Brokerfehler>
where
    F: FnMut() -> bool + Send + 'static,
{
    let anker = quelle
        .anker()
        .cloned()
        .ok_or_else(|| arbeitsfehler("Deckquelle hat keinen gehaltenen Dateigriff"))?;
    pyramidenfenster_aus_anker(
        broker,
        (anker, quelle.fassung().clone()),
        None,
        anfrage,
        absicht,
        soll_zusaetzlich_abbrechen,
    )
    .await
}

async fn pyramidenfenster_aus_anker<F>(
    broker: &Laufzeitbroker,
    gehalten: (Arc<Quellanker>, Dateifassung),
    fingerprint: Option<Fingerprint>,
    anfrage: Pyramidenanfrage,
    absicht: Option<Absicht>,
    mut soll_zusaetzlich_abbrechen: F,
) -> Result<RessourcenLeihe<Wellenbytes>, Brokerfehler>
where
    F: FnMut() -> bool + Send + 'static,
{
    if soll_zusaetzlich_abbrechen() {
        return Err(Brokerfehler::Abgebrochen);
    }
    let (anker, fassung) = gehalten;
    let quelle = dateiquelle(&fassung, fingerprint.as_ref())?;
    let parameter_digest = digest_u64(&[
        sekunden_bits(anfrage.von_s),
        sekunden_bits(anfrage.bis_s),
        u64::from(anfrage.spalten),
        u64::from(anfrage.mit_farbe),
        u64::from(anfrage.mit_onsets),
    ]);
    let bedarf = Bedarf {
        klasse: Jobklasse::SichtbareWelle,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: WELLEN_ARBEIT_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        bytes_ergebnis_max: WELLEN_ERGEBNIS_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Wellenpyramide,
            verfahrens_revision: WELLEN_VERFAHREN_REVISION,
            parameter_digest,
        }),
        absicht,
    };
    let ergebnis = broker
        .anfordern_haltend(Arc::clone(&anker), bedarf, move |schein| {
            // Ein Cacheproduzent kann mehreren HTTP-/Deckverbrauchern
            // gehoeren. Nur sein Laufschein bildet ab, ob alle Verbraucher
            // fort sind; das lokale Signal entscheidet lediglich, ob dieser
            // Aufrufer das Ergebnis noch annehmen darf.
            let mut abbrechen = || schein.soll_abbrechen();
            let gerechnet = pyramiden_ausschnitt(
                Wellenquelle::aus_anker(&fassung, &anker),
                anfrage,
                &mut abbrechen,
            )?;
            let danach = anker
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            let bytes = gerechnet.bytes;
            let resident = bytes.capacity() as u64;
            if resident > WELLEN_ERGEBNIS_MAX_BYTES {
                return Err(
                    crate::ressourcen::wellenfenster::Fensterfehler::ErgebnisZuGross {
                        bytes: resident,
                        grenze: WELLEN_ERGEBNIS_MAX_BYTES,
                    },
                );
            }
            let ergebnis = Wellenbytes::aus(bytes, &fassung)?;
            let resident = ergebnis.resident();
            Ok(Erzeugt::neu(ergebnis, resident))
        })
        .await;
    if soll_zusaetzlich_abbrechen() {
        return Err(Brokerfehler::Abgebrochen);
    }
    ergebnis
}

/// Begrenzt dekodiertes HWS1-Samplefenster ueber denselben Broker und
/// dieselbe Quellenidentitaet wie [`pyramidenfenster`].
pub async fn samplefenster(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
    fingerprint: Option<Fingerprint>,
    von_frame: u64,
    anzahl: u32,
    absicht: Option<Absicht>,
) -> Result<RessourcenLeihe<Wellenbytes>, Brokerfehler> {
    let anzahl = anzahl.min(SAMPLE_FRAMES_MAX);
    let haltung = broker
        .quelle_halten(&pfad, Jobklasse::SichtbareWelle)
        .await?;
    let fassung = haltung.fassung().clone();
    let quelle = dateiquelle(&fassung, fingerprint.as_ref())?;
    let bedarf = Bedarf {
        klasse: Jobklasse::SichtbareWelle,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: SAMPLE_ARBEIT_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        bytes_ergebnis_max: SAMPLE_ERGEBNIS_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Wellensamples,
            verfahrens_revision: WELLEN_VERFAHREN_REVISION,
            parameter_digest: digest_u64(&[von_frame, u64::from(anzahl)]),
        }),
        absicht,
    };
    broker
        .anfordern_haltend(haltung.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let bytes = samples_fenster(&haltung, von_frame, anzahl, &mut abbrechen)?;
            let danach = haltung
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            let resident = bytes.capacity() as u64;
            if resident > SAMPLE_ERGEBNIS_MAX_BYTES {
                return Err(
                    crate::ressourcen::wellenfenster::Fensterfehler::ErgebnisZuGross {
                        bytes: resident,
                        grenze: SAMPLE_ERGEBNIS_MAX_BYTES,
                    },
                );
            }
            let ergebnis = Wellenbytes::aus(bytes, &fassung)?;
            let resident = ergebnis.resident();
            Ok(Erzeugt::neu(ergebnis, resident))
        })
        .await
}

/// Verfahrensrevision der Slice-Vorschläge.
///
/// Eigene Zahl neben `ANALYSE_REVISION` in `deck_stream.rs`, obwohl beide
/// unter [`Ressourcenart::Analyse`] liegen: Der Schlüssel besteht aus Quelle,
/// Art, Revision und Parameterabdruck — zwei verschiedene Revisionen
/// können also nie denselben Eintrag treffen. Eine eigene `Ressourcenart`
/// wäre eine Änderung an `ressourcen/`, für eine Unterscheidung, die der
/// Schlüssel schon trägt.
const SLICE_VERFAHREN_REVISION: u32 = 2;

/// Wieviel Arbeitsspeicher ein Slice-Lauf höchstens braucht — dieselbe
/// Grössenordnung wie die Deckanalyse: 90 s Stereo-`f32` sind 34,5 MiB, dazu
/// Monokopie und neun Bandpuffer.
const SLICE_ARBEIT_MAX_BYTES: u64 = 96 * MIB;

/// Höchstens so viele Vorschläge kommen zurück — 24 Byte je Eintrag.
///
/// 4096 Einsätze wären bei 90 s ein Anschlag alle 22 ms, also dichter als
/// der kleinste zulässige Mindestabstand. Die Grenze ist damit keine
/// Einschränkung, sondern der Deckel, den der Haushalt verlangt.
pub const SLICE_ANZAHL_MAX: usize = 4096;
const SLICE_ERGEBNIS_MAX_BYTES: u64 = (SLICE_ANZAHL_MAX * 24) as u64;

/// Die Einsätze einer Quelle als Slice-Vorschläge, über denselben Haushalt wie
/// Welle und Analyse.
///
/// Dasselbe Fenster wie die Deckanalyse — aber irgendwo in der Quelle:
/// `bereich` nennt Anfang und Ende in Frames der Datei.
///
/// Die Einsätze stehen in Frames der Datei, nicht des Fensters.
pub async fn slicefenster(
    broker: &Laufzeitbroker,
    quelle: impl Into<Analysequelle>,
    bereich: Analysebereich,
    wahl: crate::analyze::Slicewahl,
) -> Result<RessourcenLeihe<Slicebefund>, Brokerfehler> {
    let wahl = wahl.sauber();
    let haltung = quelle.into().halten(broker).await?;
    let fassung = haltung.fassung().clone();
    let quelle = dateiquelle(&fassung, None)?;
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: SLICE_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: SLICE_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Analyse,
            verfahrens_revision: SLICE_VERFAHREN_REVISION,
            parameter_digest: digest_u64(&[
                u64::from(wahl.empfindlichkeit.to_bits()),
                sekunden_bits(wahl.mindest_abstand_s),
                bereich.dekodiert_ab,
                bereich.von,
                bereich.bis,
            ]),
        }),
        absicht: None,
    };
    broker
        .anfordern_haltend(haltung.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let puffer = analyse_fenster_ab(
                &haltung,
                bereich.dekodiert_ab,
                bereich.dekodierte_frames(),
                &mut abbrechen,
            )?;
            if schein.soll_abbrechen() {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen);
            }
            let gelesen_bis = bereich
                .dekodiert_ab
                .saturating_add(puffer.frames() as u64)
                .clamp(bereich.von, bereich.bis);
            let roh = crate::analyze::slice_vorschlaege_ab_mit_abbruch(
                &puffer,
                wahl,
                bereich.am_dateianfang(),
                &mut abbrechen,
            )
            .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen)?;
            drop(puffer);
            // Frames des Puffers -> Frames der Datei; der Vorlauf faellt weg.
            let mut einsaetze: Vec<crate::analyze::Onset> = roh
                .into_iter()
                .map(|o| crate::analyze::Onset {
                    frame: o.frame.saturating_add(bereich.dekodiert_ab),
                    staerke: o.staerke,
                })
                .filter(|o| o.frame >= bereich.von && o.frame < bereich.bis)
                .collect();
            einsaetze.truncate(SLICE_ANZAHL_MAX);
            let danach = haltung
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            let quellen_fassung = material_quellenfassung(&fassung)?;
            let resident = (einsaetze.capacity() * size_of::<crate::analyze::Onset>()
                + quellen_fassung.capacity()) as u64;
            Ok(Erzeugt::neu(
                Slicebefund {
                    einsaetze,
                    von_frame: bereich.von,
                    bis_frame: gelesen_bis,
                    quellen_fassung,
                },
                resident.max(1),
            ))
        })
        .await
}

/// Was ein Slice-Lauf zurückgibt: die Einsätze und der Bereich, den er wirklich
/// gesehen hat. Alles in Frames der Datei.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slicebefund {
    pub einsaetze: Vec<crate::analyze::Onset>,
    pub von_frame: u64,
    pub bis_frame: u64,
    pub quellen_fassung: String,
}

/// Eigene Revision neben `SLICE_VERFAHREN_REVISION` — derselbe Grund:
/// Schlüssel und Revision trennen die Ergebnisse, ohne dass `ressourcen/`
/// eine weitere Art bekäme.
const LAUTHEIT_VERFAHREN_REVISION: u32 = 3;

/// Dieselbe Grössenordnung wie ein Slice-Lauf: 90 s Stereo-`f32` sind
/// 34,5 MiB, dazu der Decoder. Die Lautheitsmessung selbst hält je 100 ms
/// eine Zahl und wiegt damit nichts.
const LAUTHEIT_ARBEIT_MAX_BYTES: u64 = 96 * MIB;

/// Das Ergebnis ist eine Handvoll `f64`.
const LAUTHEIT_ERGEBNIS_MAX_BYTES: u64 = 256;

/// Misst die Lautheit eines ausdrücklich genannten Bereichs einer Quelle, über
/// denselben Haushalt wie Welle, Analyse und Slices.
///
/// Der Bereich ist höchstens so lang wie das Analysefenster, liegt aber
/// irgendwo in der Quelle. Dekodiert wird ab `bereich.dekodiert_ab`.
pub async fn lautheitsfenster(
    broker: &Laufzeitbroker,
    quelle: impl Into<Analysequelle>,
    bereich: Analysebereich,
) -> Result<RessourcenLeihe<crate::analyze::lautheit::Lautheit>, Brokerfehler> {
    let haltung = quelle.into().halten(broker).await?;
    let fassung = haltung.fassung().clone();
    let quelle = dateiquelle(&fassung, None)?;
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: LAUTHEIT_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: LAUTHEIT_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Analyse,
            verfahrens_revision: LAUTHEIT_VERFAHREN_REVISION,
            parameter_digest: digest_u64(&[bereich.dekodiert_ab, bereich.von, bereich.bis]),
        }),
        absicht: None,
    };
    broker
        .anfordern_haltend(haltung.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let puffer = analyse_fenster_ab(
                &haltung,
                bereich.dekodiert_ab,
                bereich.dekodierte_frames(),
                &mut abbrechen,
            )?;
            if schein.soll_abbrechen() {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen);
            }
            // Im Puffer liegt der Bereich hinter dem Vorlauf; im Ergebnis
            // steht er wieder dort, wo er in der Datei liegt.
            let lokal_von = bereich.vorlauf();
            let lokal_bis = bereich.dekodierte_frames();
            let mut ergebnis = crate::analyze::lautheit::aus_track_mit_abbruch(
                &puffer,
                lokal_von,
                lokal_bis,
                &mut abbrechen,
            )
            .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen)?;
            ergebnis.bereich.von_frame = ergebnis
                .bereich
                .von_frame
                .saturating_add(bereich.dekodiert_ab);
            ergebnis.bereich.bis_frame = ergebnis
                .bereich
                .bis_frame
                .saturating_add(bereich.dekodiert_ab);
            let danach = haltung
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            Ok(Erzeugt::neu(ergebnis, LAUTHEIT_ERGEBNIS_MAX_BYTES))
        })
        .await
}

// ─────────────────────────────────────────────────────────────────────────
// Spektral gezielt arbeiten
// ─────────────────────────────────────────────────────────────────────────

/// Verfahrensrevision des Spektrogrammbilds. Eigene Zahl neben
/// `SLICE_VERFAHREN_REVISION` und `LAUTHEIT_VERFAHREN_REVISION`, aus
/// demselben Grund: Der Schlüssel trägt die Revision, zwei Revisionen
/// können also nie denselben Cacheeintrag treffen.
const SPEKTRO_VERFAHREN_REVISION: u32 = 1;

/// Und eine eigene für die Dämpfung — sie liest dieselbe Quelle, gibt aber
/// etwas ganz anderes zurück.
const DAEMPFUNG_VERFAHREN_REVISION: u32 = 2;

/// Das `HSG1`-Bild eines Zeitausschnitts, über denselben Haushalt wie Welle,
/// Analyse, Slices und Lautheit.
///
/// Der Cacheschlüssel unterscheidet die Parameter. Quelle, Art,
/// Revision und der Abdruck aus Zeitspanne, Spalten und Zeilen — zwei
/// Anfragen mit verschiedenem Ausschnitt oder verschiedener Auflösung sind
/// zwei Einträge, zwei gleiche teilen einen Worker.
pub async fn spektrogrammfenster(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
    anfrage: crate::ressourcen::spektrogramm::Bildanfrage,
) -> Result<RessourcenLeihe<Wellenbytes>, Brokerfehler> {
    use crate::ressourcen::spektrogramm::{SPEKTRO_ARBEIT_MAX_BYTES, SPEKTRO_ERGEBNIS_MAX_BYTES};
    let anfrage = anfrage.sauber();
    let haltung = broker.quelle_halten(&pfad, Jobklasse::Analyse).await?;
    let fassung = haltung.fassung().clone();
    let quelle = dateiquelle(&fassung, None)?;
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: SPEKTRO_ARBEIT_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        bytes_ergebnis_max: SPEKTRO_ERGEBNIS_MAX_BYTES + WELLEN_FASSUNGS_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Analyse,
            verfahrens_revision: SPEKTRO_VERFAHREN_REVISION,
            parameter_digest: digest_u64(&[
                sekunden_bits(anfrage.von_s),
                sekunden_bits(anfrage.bis_s),
                u64::from(anfrage.spalten),
                u64::from(anfrage.zeilen),
            ]),
        }),
        absicht: None,
    };
    broker
        .anfordern_haltend(haltung.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let bytes = crate::ressourcen::spektrogramm::spektrogramm_fenster(
                &haltung,
                anfrage,
                &mut abbrechen,
            )?;
            let danach = haltung
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            let ergebnis = Wellenbytes::aus(bytes, &fassung)?;
            let resident = ergebnis.resident();
            Ok(Erzeugt::neu(ergebnis, resident))
        })
        .await
}

/// Schreibt die gedämpfte Fassung einer Quelle und gibt den Ort zurück.
///
/// Derselbe Auftrag gibt dieselbe Datei. Der Zielname ist ein Abdruck
/// über Quelle und Maske; zwei gleiche Anfragen teilen sich einen Worker
/// und danach den Cacheeintrag, statt zweimal dieselbe WAV zu schreiben.
async fn daempfungsjob(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
    maske: crate::analyze::spektrum::Maske,
    materialwahl: Materialwahl,
    erwartete_fassung: Option<&str>,
) -> Result<RessourcenLeihe<crate::ressourcen::spektrogramm::Materialableitung>, QuellenauftragFehler>
{
    use crate::ressourcen::spektrogramm::{
        DAEMPFUNG_ARBEIT_MAX_BYTES, DAEMPFUNG_ERGEBNIS_MAX_BYTES,
    };
    let maske = maske.sauber();
    materialwahl.pruefen().map_err(arbeitsfehler)?;
    let haltung = broker.quelle_halten(&pfad, Jobklasse::Analyse).await?;
    let fassung = haltung.fassung().clone();
    pruefe_quellenfassung(&fassung, erwartete_fassung)?;
    let quelle = dateiquelle(&fassung, None)?;
    let abdruck = digest_u64(&[
        sekunden_bits(maske.von_s),
        sekunden_bits(maske.bis_s),
        sekunden_bits(maske.von_hz),
        sekunden_bits(maske.bis_hz),
        sekunden_bits(maske.faktor),
        sekunden_bits(materialwahl.von_s.unwrap_or(0.0)),
        sekunden_bits(materialwahl.bis_s.unwrap_or(0.0)),
    ]);
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: DAEMPFUNG_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: DAEMPFUNG_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Analyse,
            verfahrens_revision: DAEMPFUNG_VERFAHREN_REVISION,
            parameter_digest: abdruck,
        }),
        absicht: None,
    };
    let pfad = fassung.kanonischer_pfad.clone();
    let stamm = pfad
        .file_stem()
        .map(|s| crate::schnitt::sicherer_name(&s.to_string_lossy()))
        .unwrap_or_else(|| "quelle".to_string());
    // Der Dateiname trägt die Fassung der Quelle, wie der Schlüssel des Brokers (`quelle`).
    let name = digest_u64(&[abdruck, fassung.namensabdruck()]);
    let ziel =
        crate::ressourcen::spektrogramm::ordner().join(format!("{stamm}-spektrum-{name:016x}.wav"));
    broker
        .anfordern_haltend(haltung.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let mut ergebnis = crate::ressourcen::spektrogramm::daempfung_schreiben_bereich(
                &haltung,
                &ziel,
                maske,
                materialwahl,
                &mut abbrechen,
            )?;
            let danach = haltung
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            ergebnis.material.quellen_fassung = Some(material_quellenfassung(&fassung)?);
            let resident = size_of_val(&ergebnis) as u64
                + ergebnis.datei.pfad.capacity() as u64
                + ergebnis.material.resident();
            if resident > DAEMPFUNG_ERGEBNIS_MAX_BYTES {
                return Err(
                    crate::ressourcen::wellenfenster::Fensterfehler::ErgebnisZuGross {
                        bytes: resident,
                        grenze: DAEMPFUNG_ERGEBNIS_MAX_BYTES,
                    },
                );
            }
            Ok(Erzeugt::neu(ergebnis, resident))
        })
        .await
        .map_err(QuellenauftragFehler::from)
}

/// Wonach `GET /spektrogramm` gefragt wird.
#[derive(serde::Deserialize)]
struct SpektrogrammAnfrage {
    pfad: String,
    /// Dasselbe Sitzungstoken wie beim WebSocket. Siehe `wellenform_datei`
    /// in `server/mod.rs` — die Route nimmt einen Pfad entgegen.
    #[serde(default)]
    token: String,
    von_s: f64,
    bis_s: f64,
    #[serde(default)]
    spalten: u32,
    #[serde(default)]
    zeilen: u32,
}

/// Wonach `POST /spektrum-daempfen` gefragt wird.
#[derive(serde::Deserialize)]
struct DaempfungAnfrage {
    pfad: String,
    #[serde(default)]
    token: String,
    von_s: f64,
    bis_s: f64,
    von_hz: f64,
    bis_hz: f64,
    /// Die Verstärkung im Rechteck: `0` löscht, `1` lässt alles.
    #[serde(default)]
    faktor: f64,
    #[serde(default, rename = "quellenFassung", alias = "quellen_fassung")]
    quellen_fassung: Option<String>,
    /// Umfang der neuen WAV in Dateisekunden, getrennt vom Maskenrechteck.
    #[serde(default)]
    material_von_s: Option<f64>,
    #[serde(default)]
    material_bis_s: Option<f64>,
}

/// Warum hier und nicht in `server/mod.rs`. Der Weg von der Route zum Auftrag
/// steht in dieser Datei — Quellenprobe, Kennung, Bedarf, geliehene Bytes. Zwei
/// Handler, die nichts anderes tun, gehören daneben und nicht zweihundert Zeilen
/// entfernt.
pub fn spektrum_routen() -> axum::Router<Arc<crate::server::AppState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/spektrogramm", get(spektrogramm_bild))
        .route("/spektrum-daempfen", post(spektrum_daempfen))
}

/// Liefert das Spektrogramm eines Zeitausschnitts als `HSG1`-Block.
async fn spektrogramm_bild(
    axum::extract::State(state): axum::extract::State<Arc<crate::server::AppState>>,
    axum::extract::Query(anfrage): axum::extract::Query<SpektrogrammAnfrage>,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    if !anfrage.von_s.is_finite() || !anfrage.bis_s.is_finite() || anfrage.bis_s <= anfrage.von_s {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "bis_s muss groesser als von_s sein",
        )
            .into_response();
    }
    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    let wunsch = crate::ressourcen::spektrogramm::Bildanfrage {
        von_s: anfrage.von_s,
        bis_s: anfrage.bis_s,
        spalten: anfrage.spalten,
        zeilen: anfrage.zeilen,
    };
    match spektrogrammfenster(state.ressourcen(), erlaubt, wunsch).await {
        Ok(leihe) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                // Eine Pfad-URL kann spaeter eine neue Dateifassung tragen;
                // der Browser muss den Broker erneut fragen.
                (header::CACHE_CONTROL, "private, no-cache"),
            ],
            [(
                "x-hades-quellen-fassung",
                leihe.quellenfassung().to_string(),
            )],
            antwortbytes(leihe),
        )
            .into_response(),
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            tracing::error!(fehler = %e, "Spektrogramm-Rechnung abgestuerzt");
            (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response()
        }
        Err(e) => auftragsfehler_antwort(&e),
    }
}

/// Dämpft ein Rechteck in Zeit und Frequenz und legt das Ergebnis als neue Quelle
/// ab.
///
/// ## Warum `POST` und nicht `GET`
///
/// Weil hier eine Datei entsteht. Alle anderen Routen dieser Datei sind rein lesend
/// und dürfen deshalb `GET` sein; diese schreibt, auch wenn sie idempotent ist —
/// derselbe Auftrag ergibt denselben Dateinamen.
async fn spektrum_daempfen(
    axum::extract::State(state): axum::extract::State<Arc<crate::server::AppState>>,
    axum::extract::Query(anfrage): axum::extract::Query<DaempfungAnfrage>,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    let maske = crate::analyze::spektrum::Maske {
        von_s: anfrage.von_s,
        bis_s: anfrage.bis_s,
        von_hz: anfrage.von_hz,
        bis_hz: anfrage.bis_hz,
        faktor: anfrage.faktor,
    }
    .sauber();
    if !maske.wirkt() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "das Rechteck hat keine Ausdehnung oder der Faktor ist 1",
        )
            .into_response();
    }
    match daempfungsjob(
        state.ressourcen(),
        erlaubt,
        maske,
        Materialwahl {
            von_s: anfrage.material_von_s,
            bis_s: anfrage.material_bis_s,
        },
        anfrage.quellen_fassung.as_deref(),
    )
    .await
    {
        Ok(leihe) => (
            [(header::CACHE_CONTROL, "private, no-cache")],
            axum::Json(serde_json::json!({
                "quelle": leihe.pfad.to_string_lossy(),
                "name": leihe
                    .pfad
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                "abtastrate": leihe.abtastrate,
                "frames": leihe.frames,
                "fensterS": leihe.fenster_s,
                "gekuerzt": leihe.gekuerzt,
                "vonS": maske.von_s,
                "bisS": maske.bis_s,
                "vonHz": maske.von_hz,
                "bisHz": maske.bis_hz,
                "faktor": maske.faktor,
                "material": leihe.material,
            })),
        )
            .into_response(),
        Err(QuellenauftragFehler::Broker(crate::ressourcen::broker::Brokerfehler::Worker(e))) => {
            tracing::error!(fehler = %e, "Spektrale Daempfung abgestuerzt");
            (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response()
        }
        Err(QuellenauftragFehler::Fassung) => (
            StatusCode::CONFLICT,
            QuellenauftragFehler::Fassung.to_string(),
        )
            .into_response(),
        Err(QuellenauftragFehler::Broker(e)) => auftragsfehler_antwort(&e),
    }
}

// ─────────────────────────────────────────────────────────────────────────
// Noten- und Groove-Vorschläge aus Audio
// ─────────────────────────────────────────────────────────────────────────

/// Eigene Revision neben denen darüber — derselbe Grund: Schlüssel und
/// Revision trennen die Ergebnisse, ohne dass `ressourcen/` eine weitere Art
/// bekäme.
const NOTEN_VERFAHREN_REVISION: u32 = 3;

/// Der längste Ausschnitt, über den Noten vorgeschlagen werden: 60 Sekunden.
///
/// Drei Monokopien sind bei 44,1 kHz 30,5 MiB und damit unter dem Budget des
/// Haushalts.
pub const NOTEN_FENSTER_S_MAX: f64 = 60.0;

/// Der Bereich, in dem ein Notenlauf arbeitet.
///
/// Dekodiert wird bis `bis_frame` und damit im schlimmsten Fall über das ganze
/// Analysefenster (90 s Stereo-`f32` sind 34,5 MiB), dazu der Monoausschnitt
/// und die beiden Puffer des Onset-Detektors.
const NOTEN_ARBEIT_MAX_BYTES: u64 = 128 * MIB;

/// Höchstens so viele Vorschläge kommen zurück.
pub const NOTEN_ANZAHL_MAX: usize = 4096;

const NOTEN_ERGEBNIS_MAX_BYTES: u64 = 512 * 1024;

/// Der Bereich, unter dem ein Notenauftrag abgebrochen werden kann.
///
/// Ein Name für alle Aufträge dieser Art, nicht einer je Kachel: Die
/// Rolle fragt immer für eine Quelle zugleich, und ein neuer Auftrag soll den
/// alten ablösen — genau das leistet eine höhere Generation im selben
/// Bereich (`ressourcen::Absicht`).
pub const NOTEN_BEREICH: &str = "noten-vorschlag";

/// Der Monoausschnitt `[von, bis)` einer Quelle als eigene Zahlenreihe.
///
/// Mono und nicht Stereo, und zwar hier und nur hier: Die Tonhöhensuche
/// arbeitet auf einer Zahlenreihe, und jede weitere Kopie desselben Signals wäre
/// ein zweites Mal derselbe Speicher.
fn mono_ausschnitt(puffer: &crate::decode::TrackPuffer, von: u64, bis: u64) -> Vec<f32> {
    let gesamt = puffer.frames() as u64;
    let von = von.min(gesamt) as usize;
    let bis = bis.clamp(von as u64, gesamt) as usize;
    let mut mono = Vec::with_capacity(bis - von);
    for i in von..bis {
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        mono.push(if m.is_finite() { m } else { 0.0 });
    }
    mono
}

/// Noten- und Groove-Vorschläge eines ausdrücklich genannten Bereichs, über
/// denselben Haushalt wie Welle, Analyse und Slices.
///
/// Dekodiert wird ab `bereich.dekodiert_ab`. Die Route nennt daneben die Zeit in
/// der Datei.
pub async fn notenfenster(
    broker: &Laufzeitbroker,
    quelle: impl Into<Analysequelle>,
    bereich: Analysebereich,
    wahl: crate::analyze::tonhoehe::Tonhoehenwahl,
    absicht: Option<Absicht>,
) -> Result<RessourcenLeihe<crate::analyze::tonhoehe::Notenbefund>, Brokerfehler> {
    let wahl = wahl.sauber();
    let haltung = quelle.into().halten(broker).await?;
    let fassung = haltung.fassung().clone();
    let quelle = dateiquelle(&fassung, None)?;
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: NOTEN_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: NOTEN_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Analyse,
            verfahrens_revision: NOTEN_VERFAHREN_REVISION,
            parameter_digest: digest_u64(&[
                bereich.dekodiert_ab,
                bereich.von,
                bereich.bis,
                u64::from(wahl.schwelle.to_bits()),
                sekunden_bits(wahl.min_hz),
                sekunden_bits(wahl.max_hz),
                sekunden_bits(wahl.mindest_dauer_s),
            ]),
        }),
        absicht,
    };
    broker
        .anfordern_haltend(haltung.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let puffer = analyse_fenster_ab(
                &haltung,
                bereich.dekodiert_ab,
                bereich.dekodierte_frames(),
                &mut abbrechen,
            )?;
            if schein.soll_abbrechen() {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen);
            }
            // Erst der Ausschnitt, dann den Quellpuffer los. Sonst lägen
            // Stereoquelle, Monoausschnitt und die beiden Puffer des
            // Onset-Detektors gleichzeitig im Speicher.
            let rate = puffer.abtastrate();
            // Groove besitzt den Dateianfangs-/Vorlaufvertrag des Slicewegs.
            // YIN und seine Notenvorschläge bleiben unverändert.
            let groove = crate::analyze::slice_vorschlaege_ab_mit_abbruch(
                &puffer,
                crate::analyze::Slicewahl::default(),
                bereich.am_dateianfang(),
                &mut abbrechen,
            )
            .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen)?;
            let mono = mono_ausschnitt(&puffer, bereich.vorlauf(), bereich.dekodierte_frames());
            drop(puffer);
            let frames = mono.len();
            let ausschnitt =
                crate::decode::TrackPuffer::aus_samples(mono.into_boxed_slice(), 1, rate, frames);
            let mut befund = crate::analyze::tonhoehe::analysiere(&ausschnitt, wahl, &mut || {
                schein.soll_abbrechen()
            })
            .ok_or(crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen)?;
            befund.einsaetze = groove
                .into_iter()
                .map(|o| o.frame.saturating_add(bereich.dekodiert_ab))
                .filter(|f| *f >= bereich.von && *f < bereich.bis)
                .map(|f| f - bereich.von)
                .collect();
            befund.noten.truncate(NOTEN_ANZAHL_MAX);
            befund.einsaetze.truncate(NOTEN_ANZAHL_MAX);
            let danach = haltung
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            let resident = (befund.noten.capacity()
                * size_of::<crate::analyze::tonhoehe::Notenvorschlag>()
                + befund.einsaetze.capacity() * size_of::<u64>()) as u64;
            Ok(Erzeugt::neu(befund, resident.max(1)))
        })
        .await
}

// ─────────────────────────────────────────────────────────────────────────
// Quellentrennung als aktivierbares Werkzeug
// ─────────────────────────────────────────────────────────────────────────

/// Eigene Revision neben denen darüber — derselbe Grund: Schlüssel und
/// Revision trennen die Ergebnisse, ohne dass `ressourcen/` eine weitere
/// Art bekäme.
const TRENNUNG_VERFAHREN_REVISION: u32 = 2;

/// Der Bereich, unter dem ein Trennauftrag abgebrochen werden kann.
///
/// Ein Name für alle Aufträge dieser Art, wie bei den Notenvorschlägen:
/// Die Klappe fragt immer für einen Clip zugleich, und ein neuer Auftrag
/// soll den alten ablösen.
pub const STEMS_BEREICH: &str = "stems-trennung";

/// Trennt eine Quelle in zwei Stems und legt sie als abgeleitete Quellen ab.
///
/// Derselbe Auftrag gibt dieselben Dateien. Die Zielnamen tragen einen
/// Abdruck über Quelle und Anbieter; zwei gleiche Anfragen teilen sich einen
/// Worker und danach den Cacheeintrag, statt zweimal dieselben WAVs zu
/// schreiben.
pub async fn trennungsjob(
    broker: &Laufzeitbroker,
    pfad: PathBuf,
    kennung: String,
    absicht: Option<Absicht>,
    materialwahl: Materialwahl,
) -> Result<RessourcenLeihe<crate::ressourcen::trennung::Trennergebnis>, Brokerfehler> {
    use crate::ressourcen::trennung::{
        TRENNUNG_ARBEIT_MAX_BYTES, TRENNUNG_ERGEBNIS_MAX_BYTES, anbieter_fuer,
    };
    let trenner = anbieter_fuer(&kennung).ok_or_else(|| arbeitsfehler("unbekannter Anbieter"))?;
    materialwahl.pruefen().map_err(arbeitsfehler)?;
    let haltung = broker.quelle_halten(&pfad, Jobklasse::Analyse).await?;
    let fassung = haltung.fassung().clone();
    let quelle = dateiquelle(&fassung, None)?;
    let mut parameter = kennung.bytes().map(u64::from).collect::<Vec<u64>>();
    parameter.extend([
        sekunden_bits(materialwahl.von_s.unwrap_or(0.0)),
        sekunden_bits(materialwahl.bis_s.unwrap_or(0.0)),
    ]);
    let abdruck = digest_u64(&parameter);
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: TRENNUNG_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: TRENNUNG_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle,
            art: Ressourcenart::Analyse,
            verfahrens_revision: TRENNUNG_VERFAHREN_REVISION,
            parameter_digest: abdruck,
        }),
        absicht,
    };
    let pfad = fassung.kanonischer_pfad.clone();
    let stamm = pfad
        .file_stem()
        .map(|s| crate::schnitt::sicherer_name(&s.to_string_lossy()))
        .unwrap_or_else(|| "quelle".to_string());
    let ordner = crate::ressourcen::trennung::ordner();
    let name = digest_u64(&[abdruck, fassung.namensabdruck()]);
    let ziel_h = ordner.join(format!("{stamm}-harmonisch-{name:016x}.wav"));
    let ziel_p = ordner.join(format!("{stamm}-perkussiv-{name:016x}.wav"));
    broker
        .anfordern_haltend(haltung.clone(), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let mut ergebnis = crate::ressourcen::trennung::trennung_schreiben_bereich(
                &haltung,
                &ziel_h,
                &ziel_p,
                trenner.as_ref(),
                materialwahl,
                &mut abbrechen,
            )?;
            let danach = haltung
                .anker()
                .fassung()
                .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
            if danach != fassung {
                return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
            }
            ergebnis.material.quellen_fassung = Some(material_quellenfassung(&fassung)?);
            let resident = size_of_val(&ergebnis) as u64
                + ergebnis.harmonisch.capacity() as u64
                + ergebnis.perkussiv.capacity() as u64
                + ergebnis.anbieter.capacity() as u64
                + ergebnis.material.resident();
            if resident > TRENNUNG_ERGEBNIS_MAX_BYTES {
                return Err(
                    crate::ressourcen::wellenfenster::Fensterfehler::ErgebnisZuGross {
                        bytes: resident,
                        grenze: TRENNUNG_ERGEBNIS_MAX_BYTES,
                    },
                );
            }
            Ok(Erzeugt::neu(ergebnis, resident))
        })
        .await
}

/// Wonach `POST /stems-trennen` gefragt wird.
#[derive(serde::Deserialize)]
struct TrennAnfrage {
    pfad: String,
    /// Dasselbe Sitzungstoken wie beim WebSocket.
    #[serde(default)]
    token: String,
    /// Die Kennung des Anbieters. Fehlt sie, rechnet das eingebaute
    /// Verfahren — es ist das einzige, das ohne Modell auskommt.
    #[serde(default)]
    anbieter: Option<String>,
    /// Die Auftragsnummer, unter der dieser Lauf abgebrochen werden kann.
    #[serde(default)]
    auftrag: Option<u64>,
    #[serde(default)]
    von_s: Option<f64>,
    #[serde(default)]
    bis_s: Option<f64>,
}

/// Wonach die drei kleinen Routen gefragt werden.
#[derive(serde::Deserialize)]
struct StemsAnfrage {
    #[serde(default)]
    token: String,
    /// `/stems-aktiv`: der neue Zustand des Schalters.
    #[serde(default)]
    an: Option<bool>,
    /// `/stems-abbruch`: die Nummer des Auftrags, der aufhören soll.
    #[serde(default)]
    auftrag: Option<u64>,
    /// `/stems-modell-entfernen`: der Name der Modelldatei.
    #[serde(default)]
    name: Option<String>,
}

pub fn stems_routen() -> axum::Router<Arc<crate::server::AppState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/stems-anbieter", get(stems_anbieter))
        .route("/stems-aktiv", post(stems_aktiv))
        .route("/stems-trennen", post(stems_trennen))
        .route("/stems-abbruch", post(stems_abbruch))
        .route("/stems-modell-entfernen", post(stems_modell_entfernen))
        .route("/stems-instrumente", post(instrumente::trennen))
        .route("/stems-instrumente-status", get(instrumente::status))
        .route("/stems-instrumente-verwerfen", post(instrumente::verwerfen))
}

/// Nennt die Anbieter, ihre Grösse und den Zustand des Schalters.
async fn stems_anbieter(
    axum::extract::State(state): axum::extract::State<Arc<crate::server::AppState>>,
    axum::extract::Query(anfrage): axum::extract::Query<StemsAnfrage>,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let liste: Vec<serde_json::Value> = crate::ressourcen::trennung::anbieter()
        .iter()
        .map(|a| {
            let (verfuegbar, grund) = match a.verfuegbar() {
                Ok(()) => (true, String::new()),
                Err(grund) => (false, grund),
            };
            serde_json::json!({
                "kennung": a.kennung(),
                "name": a.name(),
                "groesseBytes": a.groesse_bytes(),
                "verfuegbar": verfuegbar,
                "grund": grund,
            })
        })
        .collect();
    let dateien: Vec<serde_json::Value> = crate::ressourcen::trennung::modelldateien()
        .into_iter()
        .map(|(name, bytes)| serde_json::json!({ "name": name, "bytes": bytes }))
        .collect();
    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(serde_json::json!({
            "aktiv": crate::ressourcen::trennung::aktiv(),
            "modellordner": crate::ressourcen::trennung::modellordner().to_string_lossy(),
            "anbieter": liste,
            "modelldateien": dateien,
            "fensterFramesMax": crate::ressourcen::trennung::TRENNUNG_FRAMES_MAX,
        })),
    )
        .into_response()
}

/// Legt den Schalter um. Vorgabe ist aus, und ohne ihn antwortet
/// `/stems-trennen` mit einem Satz statt mit einer Rechnung.
async fn stems_aktiv(
    axum::extract::State(state): axum::extract::State<Arc<crate::server::AppState>>,
    axum::extract::Query(anfrage): axum::extract::Query<StemsAnfrage>,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let Some(an) = anfrage.an else {
        return (StatusCode::BAD_REQUEST, "an fehlt").into_response();
    };
    if let Err(grund) = crate::ressourcen::trennung::setze_aktiv(an) {
        return (StatusCode::INTERNAL_SERVER_ERROR, grund).into_response();
    }
    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(serde_json::json!({ "aktiv": crate::ressourcen::trennung::aktiv() })),
    )
        .into_response()
}

/// Trennt eine Quelle in zwei Stems.
///
/// ## Warum `POST` und nicht `GET`
///
/// Aus demselben Grund wie bei der spektralen Dämpfung: Hier entstehen
/// Dateien. Ein Browser, der eine `GET`-URL vorlädt, soll keine zwei WAVs
/// schreiben.
async fn stems_trennen(
    axum::extract::State(state): axum::extract::State<Arc<crate::server::AppState>>,
    axum::extract::Query(anfrage): axum::extract::Query<TrennAnfrage>,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    if !crate::ressourcen::trennung::aktiv() {
        return (
            StatusCode::FORBIDDEN,
            "Die Quellentrennung ist ausgeschaltet. Der Haken in der \
             Stems-Klappe schaltet sie ein.",
        )
            .into_response();
    }
    let kennung = anfrage
        .anbieter
        .unwrap_or_else(|| crate::ressourcen::trennung::KENNUNG_HPSS.to_string());
    let Some(trenner) = crate::ressourcen::trennung::anbieter_fuer(&kennung) else {
        return (StatusCode::UNPROCESSABLE_ENTITY, "unbekannter Anbieter").into_response();
    };
    if let Err(grund) = trenner.verfuegbar() {
        return (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response();
    }
    let roh = std::path::PathBuf::from(&anfrage.pfad);
    let erlaubt = match crate::server::ws::pfad_erlaubt(&roh, &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    let absicht = anfrage
        .auftrag
        .filter(|n| *n > 0)
        .map(|generation| Absicht {
            bereich: STEMS_BEREICH.to_string(),
            generation,
        });
    match trennungsjob(
        state.ressourcen(),
        erlaubt,
        kennung,
        absicht,
        Materialwahl {
            von_s: anfrage.von_s,
            bis_s: anfrage.bis_s,
        },
    )
    .await
    {
        Ok(leihe) => (
            [(header::CACHE_CONTROL, "private, no-cache")],
            axum::Json(serde_json::json!({
                "anbieter": leihe.anbieter,
                "harmonisch": leihe.harmonisch.to_string_lossy(),
                "perkussiv": leihe.perkussiv.to_string_lossy(),
                "abtastrate": leihe.abtastrate,
                "frames": leihe.frames,
                "fensterS": leihe.fenster_s,
                "gekuerzt": leihe.gekuerzt,
                "differenzDb": endlich(leihe.differenz_db),
                "originalDb": endlich(leihe.original_db),
                "harmonischDb": endlich(leihe.harmonisch_db),
                "perkussivDb": endlich(leihe.perkussiv_db),
                "dauerMs": leihe.dauer_ms,
                "arbeitBytes": leihe.arbeit_bytes,
                "material": leihe.material,
            })),
        )
            .into_response(),
        Err(crate::ressourcen::broker::Brokerfehler::Worker(e)) => {
            tracing::error!(fehler = %e, "Quellentrennung abgestuerzt");
            (StatusCode::INTERNAL_SERVER_ERROR, "Analyse abgestürzt").into_response()
        }
        // Ein überholter Auftrag ist kein Dateifehler. `409` sagt: nicht die Quelle,
        // die Reihenfolge.
        Err(
            e @ (crate::ressourcen::broker::Brokerfehler::Ueberholt
            | crate::ressourcen::broker::Brokerfehler::Abgebrochen
            | crate::ressourcen::broker::Brokerfehler::Abgewiesen(
                crate::ressourcen::Ablehnung::UeberholteAbsicht,
            )),
        ) => (
            StatusCode::CONFLICT,
            format!("Der Auftrag wurde abgelöst: {e}"),
        )
            .into_response(),
        Err(e) => auftragsfehler_antwort(&e),
    }
}

/// `-inf` ist in JSON kein Wert. Stille bekommt deshalb `null` und keine
/// erfundene Zahl — die Oberfläche schreibt dafür „−∞ dB", wie überall.
fn endlich(db: f64) -> Option<f64> {
    db.is_finite().then_some(db)
}

/// Bricht einen laufenden Trennauftrag ab.
///
/// Derselbe kooperative Weg wie beim Notenvorschlag: eine höhere Generation
/// im Bereich, und der laufende Auftrag sieht beim nächsten Blick, dass
/// niemand mehr wartet.
async fn stems_abbruch(
    axum::extract::State(state): axum::extract::State<Arc<crate::server::AppState>>,
    axum::extract::Query(anfrage): axum::extract::Query<StemsAnfrage>,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let Some(auftrag) = anfrage.auftrag.filter(|n| *n > 0) else {
        return (StatusCode::BAD_REQUEST, "auftrag beginnt bei 1").into_response();
    };
    let ergebnis = state.ressourcen().absicht_verwerfen(Absicht {
        bereich: STEMS_BEREICH.to_string(),
        generation: auftrag,
    });
    let (verworfen, grund) = match ergebnis {
        Ok(true) => (true, String::new()),
        Ok(false) => (false, "kein Auftrag unter dieser Nummer".to_string()),
        Err(e) => (false, format!("{e:?}")),
    };
    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(serde_json::json!({
            "verworfen": verworfen,
            "auftrag": auftrag,
            "grund": grund,
        })),
    )
        .into_response()
}

/// Entfernt eine werkzeugeigene Modelldatei.
///
/// Die Pfadwache steht in `ressourcen/trennung.rs` und nicht hier: Sie
/// gehört zum Ordner, nicht zur Route — und eine zweite Prüfung an einer
/// zweiten Stelle wäre eine zweite Wahrheit darüber, was ein zulässiger
/// Name ist.
async fn stems_modell_entfernen(
    axum::extract::State(state): axum::extract::State<Arc<crate::server::AppState>>,
    axum::extract::Query(anfrage): axum::extract::Query<StemsAnfrage>,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let Some(name) = anfrage.name else {
        return (StatusCode::BAD_REQUEST, "name fehlt").into_response();
    };
    match crate::ressourcen::trennung::modell_entfernen(&name) {
        Ok(bytes) => (
            [(header::CACHE_CONTROL, "private, no-cache")],
            axum::Json(serde_json::json!({ "entfernt": name, "bytes": bytes })),
        )
            .into_response(),
        Err(grund) => (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn notengroove_am_dateianfang_verliert_den_ersten_klick_nicht() {
        let (_ordner, pfad) = broker_testwav();
        let mut bytes = std::fs::read(&pfad).unwrap();
        bytes[44..].fill(0);
        for start in [0, 4_000, 8_000, 12_000] {
            for k in 0..80 {
                let t = k as f32 / 8_000.0;
                let x = ((std::f32::consts::TAU * 1_000.0 * t).sin()
                    * (-t * 400.0).exp()
                    * 24_000.0) as i16;
                let ab = 44 + (start + k) * 2;
                bytes[ab..ab + 2].copy_from_slice(&x.to_le_bytes());
            }
        }
        std::fs::write(&pfad, bytes).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let befund = notenfenster(
            &broker,
            pfad.clone(),
            Analysebereich {
                dekodiert_ab: 0,
                von: 0,
                bis: 16_000,
            },
            crate::analyze::tonhoehe::Tonhoehenwahl::default(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(befund.einsaetze.len(), 4, "{:?}", befund.einsaetze);
        assert!(
            befund.einsaetze[0] <= 16,
            "erster Klick liegt innerhalb von2ms an0"
        );
        // Ein Schnitt mitten in die Quelle behauptet keine Stille davor.
        let befund = notenfenster(
            &broker,
            pfad,
            Analysebereich {
                dekodiert_ab: 512,
                von: 2_000,
                bis: 16_000,
            },
            crate::analyze::tonhoehe::Tonhoehenwahl::default(),
            None,
        )
        .await
        .unwrap();
        assert!(befund.einsaetze.iter().all(|f| *f > 16));
    }

    #[tokio::test]
    async fn spektrummaske_verwirft_neue_pfadquelle_b_vor_dsp_und_schreibauftrag() {
        use axum::extract::{Query, State};
        use axum::http::StatusCode;
        let (ordner, pfad) = broker_testwav();
        let ersatz = ordner.join("ersatz-maske.wav");
        let mut b = std::fs::read(&pfad).unwrap();
        b[44..].fill(0);
        std::fs::write(&ersatz, b).unwrap();
        let s = crate::server::AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let fassung_a = samplefenster(s.ressourcen(), pfad.clone(), None, 0, 128, None)
            .await
            .unwrap()
            .quellenfassung()
            .to_string();
        let anfrage = |quellen_fassung: Option<String>| DaempfungAnfrage {
            pfad: pfad.to_string_lossy().to_string(),
            token: s.token.clone(),
            von_s: 0.0,
            bis_s: 1.0,
            von_hz: 100.0,
            bis_hz: 1000.0,
            faktor: 0.0,
            quellen_fassung,
            material_von_s: None,
            material_bis_s: None,
        };
        let ok_a =
            spektrum_daempfen(State(s.clone()), Query(anfrage(Some(fassung_a.clone())))).await;
        assert_eq!(ok_a.status(), StatusCode::OK);
        let a_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(ok_a.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        let a_pcm =
            crate::decode::lade(std::path::Path::new(a_json["quelle"].as_str().unwrap())).unwrap();
        assert!(
            (0..a_pcm.frames()).any(|n| a_pcm.frame(n) != (0.0, 0.0)),
            "echtes positives A-Orakel enthaelt PCM"
        );
        std::fs::rename(&ersatz, &pfad).unwrap();
        let worker_vor = s.ressourcen().bilanz().worker_gestartet;
        let alt = spektrum_daempfen(State(s.clone()), Query(anfrage(Some(fassung_a)))).await;
        assert_eq!(alt.status(), StatusCode::CONFLICT);
        assert_eq!(
            s.ressourcen().bilanz().worker_gestartet,
            worker_vor + 1,
            "nur Haltung; kein DSP-/Schreibauftrag bei alter Markierung"
        );
        let fassung_b = samplefenster(s.ressourcen(), pfad.clone(), None, 0, 128, None)
            .await
            .unwrap()
            .quellenfassung()
            .to_string();
        let ok_b = spektrum_daempfen(State(s.clone()), Query(anfrage(Some(fassung_b)))).await;
        assert_eq!(ok_b.status(), StatusCode::OK);
        let b_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(ok_b.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_ne!(
            a_json["quelle"], b_json["quelle"],
            "Zielidentitaet folgt echter Quellenfassung"
        );
        let b_pcm =
            crate::decode::lade(std::path::Path::new(b_json["quelle"].as_str().unwrap())).unwrap();
        assert!(
            (0..b_pcm.frames()).all(|n| b_pcm.frame(n) == (0.0, 0.0)),
            "neue bestaetigte B-Quelle ist die echte Nullfixture"
        );
        let legacy = spektrum_daempfen(State(s.clone()), Query(anfrage(None))).await;
        assert_eq!(
            legacy.status(),
            StatusCode::OK,
            "fehlende Erwartung bleibt frischer kompatibler Pfadweg"
        );
    }

    #[tokio::test]
    async fn spektrogrammheader_kommt_aus_derselben_ergebnislease() {
        use axum::extract::{Query, State};
        use axum::http::{StatusCode, header};
        let (ordner, pfad) = broker_testwav();
        let s = crate::server::AppState::mit_audio("127.0.0.1:7796", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let bereich = crate::ressourcen::spektrogramm::Bildanfrage {
            von_s: 0.0,
            bis_s: 1.0,
            spalten: 64,
            zeilen: 32,
        };
        let erwartet = spektrogrammfenster(s.ressourcen(), pfad.clone(), bereich)
            .await
            .unwrap();
        let antwort = spektrogramm_bild(
            State(s.clone()),
            Query(SpektrogrammAnfrage {
                pfad: pfad.to_string_lossy().to_string(),
                token: s.token.clone(),
                von_s: 0.0,
                bis_s: 1.0,
                spalten: 64,
                zeilen: 32,
            }),
        )
        .await;
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(
            antwort.headers()["x-hades-quellen-fassung"],
            erwartet.quellenfassung()
        );
        assert_eq!(
            antwort.headers()[header::CACHE_CONTROL],
            "private, no-cache"
        );
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&bytes[..4], b"HSG1");
        assert_eq!(&bytes[..], erwartet.as_slice());
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn deckhintergrundwelle_folgt_gehaltener_a_quelle_nicht_neuem_b_pfad() {
        let (ordner, pfad) = broker_testwav();
        struct OhneChangeTime(PathBuf);
        impl Drop for OhneChangeTime {
            fn drop(&mut self) {
                crate::ressourcen::dateifassung::setze_ohne_aenderungszeit(&self.0, false);
            }
        }
        crate::ressourcen::dateifassung::setze_ohne_aenderungszeit(&pfad, true);
        let _ohne_changetime = OhneChangeTime(pfad.clone());
        let b_pfad = ordner.join("b-wave.wav");
        let a_backup = ordner.join("a-gehalten.wav");
        let mut b = std::fs::read(&pfad).unwrap();
        for sample in b[44..].as_chunks_mut::<2>().0 {
            sample.copy_from_slice(&0_i16.to_le_bytes());
        }
        std::fs::write(&b_pfad, b).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let (probe, haltung) = pcm_quelle_anfordern(&broker, pfad.clone()).await.unwrap();
        let deck_quelle = (*probe).clone().mit_anker(Arc::clone(haltung.anker()));
        let anfrage = kachel(1000);
        let mut nie = || false;
        let a_bytes = pyramiden_ausschnitt(&haltung, anfrage, &mut nie)
            .unwrap()
            .bytes;
        let b_bytes = pyramiden_ausschnitt(&b_pfad, anfrage, &mut nie)
            .unwrap()
            .bytes;
        assert_ne!(
            a_bytes, b_bytes,
            "A und B sind verschiedene tatsaechliche Wellen"
        );
        std::fs::rename(&pfad, &a_backup).unwrap();
        std::fs::rename(&b_pfad, &pfad).unwrap();
        let gehalten =
            pyramidenfenster_gehalten_mit_abbruch(&broker, &deck_quelle, anfrage, None, || false)
                .await
                .unwrap();
        assert_eq!(
            gehalten.as_slice(),
            a_bytes.as_slice(),
            "geladene Deckgeneration bleibt A"
        );
        let schluessel = deck_quelle
            .fassung()
            .quellschluessel(WELLEN_DECODER_REVISION)
            .unwrap();
        assert_eq!(
            gehalten.quellenfassung(),
            format!(
                "{}:{}:{}",
                schluessel.algorithmus, schluessel.decoder_revision, schluessel.fingerprint
            )
        );
        let neu = pyramidenfenster(&broker, pfad, None, anfrage, None)
            .await
            .unwrap();
        assert_eq!(
            neu.as_slice(),
            b_bytes.as_slice(),
            "ausdrueckliche neue Pfadaktion liest B"
        );
        assert_ne!(gehalten.quellenfassung(), neu.quellenfassung());
        let abbruch =
            pyramidenfenster_gehalten_mit_abbruch(&broker, &deck_quelle, anfrage, None, || true)
                .await
                .expect_err("ueberholte Welle wird auch bei Cachetreffer nicht angenommen");
        assert_eq!(abbruch, Brokerfehler::Abgebrochen);
        let frei = deck_quelle.ohne_anker();
        assert!(
            pyramidenfenster_gehalten_mit_abbruch(&broker, &frei, anfrage, None, || false)
                .await
                .is_err(),
            "kein Pfadfallback fuer vermeintlich gehaltene Deckquelle"
        );
    }

    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};

    static BROKER_TESTWAV_NUMMER: AtomicU32 = AtomicU32::new(0);

    fn broker_testwav() -> (crate::testordner::Testordner, PathBuf) {
        // Diese beiden Tests laufen in derselben Testbinary parallel. Ein fester
        // Ordnername liesse den zweiten Aufruf die Quelldatei des ersten entfernen und neu
        // anlegen.
        let nummer = BROKER_TESTWAV_NUMMER.fetch_add(1, Ordering::Relaxed);
        let ordner = crate::testordner::Testordner::neu(&format!("wellenbroker-{nummer}"));
        // Mit Nummer im Dateinamen: Die Haken der Fassungslesung
        // (`setze_lese_verzoegerung`) haengen am Namen, nicht am Ordner — eine
        // Verzoegerung fuer „quelle.wav“ bremste sonst jede Fixture dieser Datei.
        let pfad = ordner.join(format!("wellen-quelle-{nummer}.wav"));
        let rate = 8_000u32;
        let frames = 48_000u32;
        let daten_bytes = frames * 2;
        let mut datei = std::fs::File::create(&pfad).unwrap();
        datei.write_all(b"RIFF").unwrap();
        datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
        datei.write_all(b"WAVEfmt ").unwrap();
        datei.write_all(&16u32.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&rate.to_le_bytes()).unwrap();
        datei.write_all(&(rate * 2).to_le_bytes()).unwrap();
        datei.write_all(&2u16.to_le_bytes()).unwrap();
        datei.write_all(&16u16.to_le_bytes()).unwrap();
        datei.write_all(b"data").unwrap();
        datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
        let mut block = Vec::with_capacity(8_192);
        for frame in 0..frames {
            let wert = ((frame % 16_000) as i16).wrapping_sub(8_000);
            block.extend_from_slice(&wert.to_le_bytes());
            if block.len() >= 8_192 {
                datei.write_all(&block).unwrap();
                block.clear();
            }
        }
        datei.write_all(&block).unwrap();
        datei.sync_all().unwrap();
        drop(datei);
        (ordner, pfad)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn begrenzter_wellenadapter_teilt_einen_decode_und_cacht_das_ergebnis() {
        let (_ordner, pfad) = broker_testwav();
        let broker = Laufzeitbroker::speicherschonend();
        let anfrage = Pyramidenanfrage {
            von_s: 0.0,
            bis_s: 6.0,
            spalten: 1_000,
            mit_farbe: true,
            mit_onsets: true,
        };

        let (a, b) = tokio::join!(
            pyramidenfenster(&broker, pfad.clone(), None, anfrage, None),
            pyramidenfenster(&broker, pfad.clone(), None, anfrage, None),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(&**a, &**b, "beide Abonnenten erhalten dieselben HWP1-Bytes");
        assert_eq!(
            broker.bilanz().worker_gestartet,
            2,
            "identische Gleichzeitanfragen bestimmen die Fassung einmal und dekodieren einmal"
        );
        drop(a);
        drop(b);

        let aus_cache = pyramidenfenster(&broker, pfad, None, anfrage, None)
            .await
            .unwrap();
        assert_eq!(&aus_cache[..4], b"HWP1");
        let bilanz = broker.bilanz();
        assert_eq!(
            bilanz.worker_gestartet, 3,
            "der Cachetreffer dekodiert nicht noch einmal; nur die Fassung wird neu bestimmt \
             (kein Merker ueber den Abschluss hinaus)"
        );
        assert!(
            bilanz.cachetreffer >= 1,
            "der Treffer wird sichtbar gezaehlt"
        );
    }

    /// Hier läuft derselbe Weg wie in der Route (`pyramidenfenster`, ohne Fingerprint und ohne Absicht) in den beiden
    /// Lagen, die ein Browser erzeugt, zugleich und gestaffelt. Zugleich: Die Fassungsbestimmung steht 150 ms,
    ///
    /// alle zwölf treffen sie laufend an: eine geteilte Bestimmung und eine geteilte Rechnung, zwei Läufe.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn zwoelf_gleiche_kacheln_teilen_die_rechnung_und_bestimmen_die_fassung_je_anfrage() {
        let gleich = Pyramidenanfrage {
            von_s: 0.0,
            bis_s: 2.0,
            spalten: 800,
            mit_farbe: true,
            mit_onsets: true,
        };

        // (1) Zugleich: Die Bestimmung steht 150 ms, alle zwölf treffen sie laufend an.
        let (_ordner, pfad) = broker_testwav();
        setze_lese_verzoegerung(&pfad, 150);
        let broker = Laufzeitbroker::speicherschonend();
        let rudel: Vec<_> = (0..12)
            .map(|_| {
                let broker = broker.clone();
                let pfad = pfad.clone();
                tokio::spawn(async move {
                    pyramidenfenster(&broker, pfad, None, gleich, None)
                        .await
                        .map(|leihe| leihe.len())
                })
            })
            .collect();
        for aufgabe in rudel {
            assert!(
                aufgabe.await.unwrap().unwrap() > 4,
                "jede der zwölf Anfragen bekommt ihre Kachel"
            );
        }
        setze_lese_verzoegerung(&pfad, 0);
        let zugleich = broker.bilanz();
        assert_eq!(
            zugleich.worker_cachebar_gestartet, 1,
            "zwölf gleiche Kacheln zugleich teilen eine Rechnung: {zugleich:?}"
        );
        assert_eq!(
            zugleich.worker_gestartet, 2,
            "zugleich: eine geteilte Fassungsbestimmung und eine geteilte Rechnung: {zugleich:?}"
        );

        // (2) Gestaffelt: ein frischer Broker, jede Anfrage nach dem Ende der vorigen.
        let broker = Laufzeitbroker::speicherschonend();
        for _ in 0..12 {
            let leihe = pyramidenfenster(&broker, pfad.clone(), None, gleich, None)
                .await
                .unwrap();
            assert_eq!(&leihe[..4], b"HWP1");
        }
        let gestaffelt = broker.bilanz();
        assert_eq!(
            gestaffelt.worker_cachebar_gestartet, 1,
            "auch gestaffelt rechnet nur die erste Anfrage: {gestaffelt:?}"
        );
        assert_eq!(
            gestaffelt.cachetreffer, 11,
            "die übrigen elf treffen den Zwischenspeicher: {gestaffelt:?}"
        );
        assert_eq!(
            gestaffelt.worker_gestartet, 13,
            "die gemessene 13: zwölf Fassungsbestimmungen, je Anfrage eine, und eine Rechnung: \
             {gestaffelt:?}"
        );

        // Kontrolle: zwölf verschiedene Fenster sind zwölf Rechnungen. Nacheinander, weil die Klasse
        // `sichtbare_welle` im Sparprofil nur sechs offene Aufträge zulässt.
        let broker = Laufzeitbroker::speicherschonend();
        for i in 0..12_u32 {
            let von_s = f64::from(i) * 0.25;
            let anders = Pyramidenanfrage {
                von_s,
                bis_s: von_s + 2.0,
                ..gleich
            };
            pyramidenfenster(&broker, pfad.clone(), None, anders, None)
                .await
                .unwrap();
        }
        let verschieden = broker.bilanz();
        assert_eq!(
            verschieden.worker_cachebar_gestartet, 12,
            "Kontrolle: zwölf verschiedene Fenster sind zwölf cachebare Läufe: {verschieden:?}"
        );
        assert_eq!(
            verschieden.worker_gestartet, 24,
            "zwölf Fassungsbestimmungen und zwölf Rechnungen: {verschieden:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gesamtwelle_teilt_quellenprobe_und_hwf_rechnung() {
        let (_ordner, pfad) = broker_testwav();
        let broker = Laufzeitbroker::speicherschonend();

        let (a, b) = tokio::join!(
            gesamtwellenform(&broker, pfad.clone()),
            gesamtwellenform(&broker, pfad.clone()),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(&a[..4], b"HWF1");
        assert_eq!(&**a, &**b);
        assert!(a.len() as u64 <= GESAMTWELLE_ERGEBNIS_MAX_BYTES);
        assert!(u32::from_le_bytes(a[16..20].try_into().unwrap()) <= UEBERSICHT_BUCKETS_MAX);
        assert_eq!(
            broker.bilanz().worker_gestartet,
            3,
            "eine geteilte Fassungsbestimmung, eine geteilte Quellenprobe und eine geteilte \
             HWF-Rechnung"
        );
        drop(a);
        drop(b);

        let aus_cache = gesamtwellenform(&broker, pfad).await.unwrap();
        assert_eq!(&aus_cache[..4], b"HWF1");
        assert_eq!(
            broker.bilanz().worker_gestartet,
            4,
            "Quellenprobe und Welle kommen aus dem Cache; nur die Fassung wird neu bestimmt"
        );
        assert!(broker.bilanz().cachetreffer >= 2);
    }

    use crate::ressourcen::dateifassung::setze_lese_verzoegerung;
    use std::time::{Duration, Instant};

    fn kachel(spalten: u32) -> Pyramidenanfrage {
        Pyramidenanfrage {
            von_s: 0.0,
            bis_s: 1.0,
            spalten,
            mit_farbe: false,
            mit_onsets: false,
        }
    }

    /// Die Datei hier braucht kuenstliche 400 ms zum Lesen (der Haken schlaeft im
    /// lesenden Thread, wie ein langsamer Datentraeger ihn blockierte), vier Anfragen
    /// fragen zugleich, und der Executor hat zwei Faeden.
    ///
    /// Gemessen wird, was ein anderer Task auf demselben Executor erlebt: ein
    /// Ticker, der alle 5 ms schlagen will. Auf dem Executor gelesen, steht er so
    /// lange still, wie die Faeden lesen (rot: rund 400 ms Verspaetung); im
    /// Worker des Brokers gelesen, schlaegt er im Takt.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn eine_langsame_fassungsbestimmung_haelt_den_executor_nicht_an() {
        let (_ordner, pfad) = broker_testwav();
        setze_lese_verzoegerung(&pfad, 400);
        let broker = Laufzeitbroker::speicherschonend();
        let rudel: Vec<_> = (0..4_u32)
            .map(|i| {
                let broker = broker.clone();
                let pfad = pfad.clone();
                tokio::spawn(async move {
                    pyramidenfenster(&broker, pfad, None, kachel(16 + i), None).await
                })
            })
            .collect();

        let ende = Instant::now() + Duration::from_millis(900);
        let mut groesste_verspaetung = Duration::ZERO;
        while Instant::now() < ende {
            let beginn = Instant::now();
            tokio::time::sleep(Duration::from_millis(5)).await;
            groesste_verspaetung =
                groesste_verspaetung.max(beginn.elapsed().saturating_sub(Duration::from_millis(5)));
        }
        setze_lese_verzoegerung(&pfad, 0);
        for aufgabe in rudel {
            aufgabe.abort();
        }
        assert!(
            groesste_verspaetung < Duration::from_millis(150),
            "der Executor stand {groesste_verspaetung:?} still: Die Fassung wird auf ihm gelesen"
        );
    }

    /// Dasselbe als Abbruch: Wer eine Wellenanfrage nach 60 ms aufgibt (die
    /// Verbindung endet), muss das auch bei einem langsamen Datentraeger nach 60 ms
    /// sein. Liest die Anfrage auf dem Executor, kann ihr Zeitgeber erst feuern,
    /// wenn das Lesen vorbei ist (rot: rund 400 ms).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_abbruch_kommt_auch_bei_langsamer_fassungsbestimmung_an() {
        let (_ordner, pfad) = broker_testwav();
        setze_lese_verzoegerung(&pfad, 400);
        let broker = Laufzeitbroker::speicherschonend();
        let beginn = Instant::now();
        let ergebnis = tokio::time::timeout(
            Duration::from_millis(60),
            pyramidenfenster(&broker, pfad.clone(), None, kachel(99), None),
        )
        .await;
        let dauer = beginn.elapsed();
        setze_lese_verzoegerung(&pfad, 0);
        assert!(ergebnis.is_err(), "die Anfrage war nach 60 ms nicht fertig");
        assert!(
            dauer < Duration::from_millis(250),
            "der Abbruch kam erst nach {dauer:?}: Der Executor las die Fassung"
        );
    }

    /// Ein fremder Schreibgriff ist vor einem Wellenjob offen: Der Job lehnt ab — nach
    /// dem budgetierten Warten, mit `QuelleBelegt` —, es wird nichts dekodiert und
    /// nichts gecacht. Schliesst das andere Programm, kommt die Welle, und erst jetzt
    /// wird gerechnet.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_fremder_schreibgriff_vor_einem_wellenjob_lehnt_den_job_ab() {
        let (_ordner, pfad) = broker_testwav();
        let fremd = std::fs::OpenOptions::new().write(true).open(&pfad).unwrap();
        let broker = Laufzeitbroker::speicherschonend();

        let beginn = Instant::now();
        let fehler = pyramidenfenster(&broker, pfad.clone(), None, kachel(32), None)
            .await
            .expect_err("unter einem offenen Schreiber wird nicht gerechnet");
        let gewartet = beginn.elapsed();
        assert_eq!(fehler, Brokerfehler::QuelleBelegt);
        assert!(
            gewartet >= Duration::from_millis(1_400),
            "dreimal 500 ms Wiederholung vor der Ablehnung: {gewartet:?}"
        );
        let bilanz = broker.bilanz();
        assert_eq!(
            bilanz.worker_gestartet, 4,
            "vier kurze Haltungsversuche, kein Decode"
        );
        assert_eq!(bilanz.cachetreffer, 0);

        // Auch die Gesamtwelle (eigene Quellenprobe) lehnt ab.
        let fehler = gesamtwellenform(&broker, pfad.clone())
            .await
            .expect_err("auch die Gesamtwelle haelt die Datei, bevor sie sie liest");
        assert_eq!(fehler, Brokerfehler::QuelleBelegt);

        drop(fremd);
        let welle = pyramidenfenster(&broker, pfad.clone(), None, kachel(32), None)
            .await
            .expect("nach dem Schliessen des Schreibers kommt die Welle");
        assert_eq!(&welle[..4], b"HWP1");
        // Gleich danach: derselbe Auftrag trifft den Cache.
        drop(welle);
        let noch_einmal = pyramidenfenster(&broker, pfad, None, kachel(32), None)
            .await
            .unwrap();
        assert_eq!(&noch_einmal[..4], b"HWP1");
        assert!(broker.bilanz().cachetreffer >= 1);
    }

    /// Ein Wellenjob haelt die Datei fuer seine Dauer: Waehrend er rechnet,
    /// bekommt ein anderes Programm, das hineinschreiben will, einen
    /// Sharing-Fehler — und danach ist die Datei wieder frei.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_wellenjob_haelt_die_datei_fuer_seine_dauer() {
        let (_ordner, pfad) = broker_testwav();
        let broker = Laufzeitbroker::speicherschonend();
        // Das Lesen der Fassung dauert 400 ms: Waehrend dieser Zeit (der Job haelt
        // schon, liest aber noch) probiert ein anderes Programm zu schreiben.
        setze_lese_verzoegerung(&pfad, 400);
        let rechnung = {
            let broker = broker.clone();
            let pfad = pfad.clone();
            tokio::spawn(
                async move { pyramidenfenster(&broker, pfad, None, kachel(48), None).await },
            )
        };
        tokio::time::sleep(Duration::from_millis(200)).await;
        // Der Griff ist zu diesem Zeitpunkt schon offen (der Haken schlaeft nach
        // dem Oeffnen, beim Lesen der Fassung): Schreiben scheitert.
        let versuch = std::fs::OpenOptions::new().write(true).open(&pfad);
        assert_eq!(
            versuch
                .expect_err("waehrend der Job die Datei haelt, schreibt niemand hinein")
                .raw_os_error(),
            Some(32),
            "ERROR_SHARING_VIOLATION"
        );
        let ergebnis = rechnung.await.unwrap();
        setze_lese_verzoegerung(&pfad, 0);
        let welle = ergebnis.expect("die Welle kommt");
        assert_eq!(&welle[..4], b"HWP1");
        drop(welle);
        // Nach dem Job ist niemand mehr dabei, die Datei zu halten.
        assert!(
            std::fs::OpenOptions::new().write(true).open(&pfad).is_ok(),
            "nach dem Job ist die Datei wieder beschreibbar"
        );
    }

    // -----------------------------------------------------------------------
    // Die Lease gehoert dem Worker, nicht dem Warter
    // -----------------------------------------------------------------------

    /// Ob ein anderes Programm in die Datei schreiben koennte — der Weg (`OpenOptions` mit
    /// `write(true)`): `Some(32)` ist `ERROR_SHARING_VIOLATION`, die Datei ist gehalten; `None`
    /// heisst, das Oeffnen ist gelungen (der Griff faellt sofort wieder).
    #[cfg(windows)]
    fn schreiben_scheitert_mit(pfad: &std::path::Path) -> Option<i32> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(pfad)
            .err()
            .and_then(|fehler| fehler.raw_os_error())
    }

    /// Eine Wellenanfrage haelt die Datei, aber haelt sie auch der Worker, der sie liest, bis er
    /// endet — oder nur der Warter, der auf ihn wartet? Geht der letzte Warter, setzt der Broker
    /// nur ein Abbruchsignal. Ein Schreiber, der in diesem Fenster kommt, ruiniert ihm die Datei
    /// unter den Fuessen.
    #[cfg(windows)]
    async fn lease_haelt_bis_workerende<F, Fut>(wer: &str, starte: F)
    where
        F: FnOnce(Laufzeitbroker, PathBuf) -> Fut,
        Fut: std::future::Future + Send + 'static,
        Fut::Output: Send + 'static,
    {
        let (_ordner, pfad) = broker_testwav();
        let broker = Laufzeitbroker::speicherschonend();
        let tor = crate::ressourcen::haltepunkt::schliessen(&pfad);
        let warter = tokio::spawn(starte(broker.clone(), pfad.clone()));
        let steht =
            tokio::task::block_in_place(|| tor.warte_bis_ein_leser_steht(Duration::from_secs(10)));
        assert!(steht, "{wer}: der Worker erreicht das Tor nie");

        // Der letzte Warter geht: Seine Future faellt, die Anfragewache meldet ihn ab.
        warter.abort();
        let _ = warter.await;
        let waehrend = schreiben_scheitert_mit(&pfad);

        // Erst jetzt darf der Worker enden.
        tor.oeffnen();
        let frist = Instant::now() + Duration::from_secs(10);
        while broker.haushalt().bilanz().offen > 0 && Instant::now() < frist {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let offen = broker.haushalt().bilanz().offen;
        let danach = schreiben_scheitert_mit(&pfad);

        assert_eq!(
            waehrend,
            Some(32),
            "{wer}: Der letzte Warter ist weg, der Worker liest noch — und ein Schreiber darf in die \
             Datei ({waehrend:?}): Die Lease gehoerte dem Warter, nicht dem Worker"
        );
        assert_eq!(
            offen, 0,
            "{wer}: Der Worker endet, nachdem das Tor offen ist"
        );
        assert_eq!(
            danach, None,
            "{wer}: Nach dem Ende des Workers ist die Datei wieder frei (Kontrollfall)"
        );
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn die_lease_haelt_bis_der_worker_endet_beim_pyramidenfenster() {
        lease_haelt_bis_workerende("pyramidenfenster", |broker, pfad| async move {
            pyramidenfenster(&broker, pfad, None, kachel(48), None)
                .await
                .map(|_| ())
        })
        .await;
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn die_lease_haelt_bis_der_worker_endet_beim_samplefenster() {
        lease_haelt_bis_workerende("samplefenster", |broker, pfad| async move {
            samplefenster(&broker, pfad, None, 0, 1_024, None)
                .await
                .map(|_| ())
        })
        .await;
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn die_lease_haelt_bis_der_worker_endet_bei_der_gesamtwelle() {
        lease_haelt_bis_workerende("gesamtwellenform", |broker, pfad| async move {
            gesamtwellenform(&broker, pfad).await.map(|_| ())
        })
        .await;
    }

    // -----------------------------------------------------------------------
    // Die Kopfleser der drei Routen lesen unter der Haltung
    // -----------------------------------------------------------------------

    /// Wer hält die Datei, während eine Route ihren Kopf liest? Die drei Routen `/schnitt-slices`,
    /// `/schnitt-lautheit` und `/noten-vorschlag` brauchen die Abtastrate, um Sekunden in Frames zu rechnen.
    ///
    /// Der Ablauf, mit einem Tor vor jedem Lesen der Datei (`ressourcen::haltepunkt`, im Kopfleser `metadaten` und
    /// mitten im Dekodieren): Der erste Leser, der am Tor steht, wird festgehalten, ein Schreiber versucht die
    /// Datei zu öffnen — erwartet: gesperrt (`ERROR_SHARING_VIOLATION`, 32).
    #[cfg(windows)]
    async fn kopfleser_haelt_die_datei<F, Fut>(wer: &str, route: F)
    where
        F: FnOnce(Arc<crate::server::AppState>, String) -> Fut,
        Fut: std::future::Future<Output = axum::response::Response> + Send + 'static,
    {
        use axum::http::StatusCode;
        let (ordner, pfad) = broker_testwav();
        let s = crate::server::AppState::mit_audio("127.0.0.1:7912", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let tor = crate::ressourcen::haltepunkt::schliessen(&pfad);
        let anfrage = tokio::spawn(route(Arc::clone(&s), pfad.to_string_lossy().to_string()));
        let steht =
            tokio::task::block_in_place(|| tor.warte_bis_ein_leser_steht(Duration::from_secs(10)));
        assert!(steht, "{wer}: kein Leser erreicht je das Tor");

        // Ein Leser steht am Tor, mitten im Lesen: Wer hält die Datei?
        let waehrend = schreiben_scheitert_mit(&pfad);
        tor.oeffnen();
        let antwort = anfrage.await.expect("die Route stürzt nicht ab");

        assert_eq!(
            waehrend,
            Some(32),
            "{wer}: Der erste Leser steht am Tor — und ein Schreiber darf in die Datei ({waehrend:?}): \
             Der Kopf der Quelle wurde ohne Haltung gelesen"
        );
        assert_eq!(
            antwort.status(),
            StatusCode::OK,
            "{wer}: Kontrollfall — nach dem Öffnen des Tors antwortet die Route"
        );
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_kopf_der_slice_route_wird_unter_der_haltung_gelesen() {
        kopfleser_haelt_die_datei("/schnitt-slices", |s, pfad| async move {
            crate::server::schnitt_slices(
                axum::extract::State(s.clone()),
                axum::extract::Query(crate::server::SliceAnfrage {
                    pfad,
                    token: s.token.clone(),
                    empfindlichkeit: None,
                    abstand_s: None,
                    tempo: None,
                    schritte: None,
                    von_s: None,
                    bis_s: None,
                }),
            )
            .await
        })
        .await;
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_kopf_der_lautheitsroute_wird_unter_der_haltung_gelesen() {
        kopfleser_haelt_die_datei("/schnitt-lautheit", |s, pfad| async move {
            crate::server::schnitt_lautheit(
                axum::extract::State(s.clone()),
                axum::extract::Query(crate::server::LautheitAnfrage {
                    pfad,
                    token: s.token.clone(),
                    von_s: None,
                    bis_s: None,
                    ziel_lufs: None,
                    ziel_dbtp: None,
                }),
            )
            .await
        })
        .await;
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_kopf_der_notenroute_wird_unter_der_haltung_gelesen() {
        kopfleser_haelt_die_datei("/noten-vorschlag", |s, pfad| async move {
            crate::server::noten_vorschlag(
                axum::extract::State(s.clone()),
                axum::extract::Query(crate::server::NotenAnfrage {
                    pfad,
                    token: s.token.clone(),
                    von_s: None,
                    bis_s: None,
                    tempo: None,
                    schwelle: None,
                    min_hz: None,
                    max_hz: None,
                    auftrag: None,
                }),
            )
            .await
        })
        .await;
    }

    /// 423 statt 422 auch an den Spektrumrouten. Die Kontrolle am Bild: Ohne den Schreiber
    /// antwortet dieselbe Route mit 200. Die Dämpfung hat keine Kontrolle — sie schriebe eine Datei
    /// nach `daten/`, und kein Test tut das.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_fremder_schreibgriff_antwortet_die_spektrumrouten_mit_423_und_dem_satz() {
        use axum::http::StatusCode;
        let (ordner, pfad) = broker_testwav();
        let s = crate::server::AppState::mit_audio("127.0.0.1:7912", None, None, false).unwrap();
        s.erlaube_wurzel(ordner.to_path_buf());
        let pfad_text = pfad.to_string_lossy().to_string();
        let bild = |s: &Arc<crate::server::AppState>| {
            spektrogramm_bild(
                axum::extract::State(s.clone()),
                axum::extract::Query(SpektrogrammAnfrage {
                    pfad: pfad_text.clone(),
                    token: s.token.clone(),
                    von_s: 0.0,
                    bis_s: 1.0,
                    spalten: 64,
                    zeilen: 32,
                }),
            )
        };
        let daempfung = |s: &Arc<crate::server::AppState>| {
            spektrum_daempfen(
                axum::extract::State(s.clone()),
                axum::extract::Query(DaempfungAnfrage {
                    pfad: pfad_text.clone(),
                    token: s.token.clone(),
                    von_s: 0.0,
                    bis_s: 1.0,
                    von_hz: 100.0,
                    bis_hz: 1_000.0,
                    faktor: 0.0,
                    quellen_fassung: None,
                    material_von_s: None,
                    material_bis_s: None,
                }),
            )
        };

        let fremd = std::fs::OpenOptions::new().write(true).open(&pfad).unwrap();
        let (a, b) = tokio::join!(bild(&s), daempfung(&s));
        for (route, antwort) in [("/spektrogramm", a), ("/spektrum-daempfen", b)] {
            let status = antwort.status();
            let rumpf = axum::body::to_bytes(antwort.into_body(), usize::MAX)
                .await
                .expect("Rumpf");
            assert_eq!(status, StatusCode::LOCKED, "{route}");
            assert_eq!(
                std::str::from_utf8(&rumpf).expect("Text"),
                crate::ressourcen::dateifassung::BELEGT_SATZ,
                "{route}: der Satz für den Menschen, kein Debugtext"
            );
        }

        drop(fremd);
        let frei = bild(&s).await;
        assert_eq!(
            frei.status(),
            StatusCode::OK,
            "ohne fremden Schreiber wird das Bild geliefert"
        );
    }

    /// Der gemeinsame Weg der Fehlerantworten: Nur eine Sperre ist 423. Auch für die Routen, die diese
    /// Probe nicht einzeln fährt (`/stems-trennen` braucht den Schalter der Datei `modelle/stems.json`).
    #[test]
    fn nur_eine_sperre_antwortet_423_jeder_andere_auftragsfehler_bleibt_422() {
        use axum::http::StatusCode;
        let gesperrt = auftragsfehler_antwort(&Brokerfehler::QuelleBelegt);
        assert_eq!(gesperrt.status(), StatusCode::LOCKED);
        for fehler in [
            Brokerfehler::Abgebrochen,
            Brokerfehler::Ueberholt,
            Brokerfehler::Typkonflikt,
            Brokerfehler::Arbeit("kaputt".into()),
            Brokerfehler::ErgebniskanalGeschlossen,
        ] {
            assert_eq!(
                auftragsfehler_antwort(&fehler).status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{fehler:?} bleibt ein 422"
            );
        }
    }
    /// Tatsachlicher Brokerweg: die gehaltene A-Fassung darf durch einen
    /// vorubergehend anderen Namen nicht B-PCM unter dem A-Schlussel cachen.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn rename_ruecktausch_cacht_keine_fremden_samples_unter_altem_schluessel() {
        let (ordner, pfad) = broker_testwav();
        // Erzwungener, bereits vorhandener Nicht-NTFS-Fallback: echter Windows-Griff,
        // echter Vollhashschluessel. Rename-Metadaten konnen diesen Test nicht verdecken.
        struct OhneChangeTime(PathBuf);
        impl Drop for OhneChangeTime {
            fn drop(&mut self) {
                crate::ressourcen::dateifassung::setze_ohne_aenderungszeit(&self.0, false);
            }
        }
        crate::ressourcen::dateifassung::setze_ohne_aenderungszeit(&pfad, true);
        let _ohne_changetime = OhneChangeTime(pfad.clone());
        let ersatz = ordner.join("ersatz.wav");
        let backup = ordner.join("original-gehalten.wav");
        let mut b = std::fs::read(&pfad).expect("echte A-WAV");
        for sample in b[44..].as_chunks_mut::<2>().0 {
            sample.copy_from_slice(&12_000_i16.to_le_bytes());
        }
        std::fs::write(&ersatz, b).expect("echte B-WAV");
        let mut nie = || false;
        let erwartet_a = samples_fenster(&pfad, 32, 128, &mut nie).unwrap();
        let erwartet_b = samples_fenster(&ersatz, 32, 128, &mut nie).unwrap();
        assert_ne!(erwartet_a, erwartet_b, "Orakel trennt tatsachliche A/B-PCM");
        let fassung_a = Dateifassung::lesen(&pfad).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let vor = crate::ressourcen::haltepunkt::schliessen(&pfad.with_extension("vor-oeffnen"));
        let nach = crate::ressourcen::haltepunkt::schliessen(&pfad.with_extension("nach-oeffnen"));
        let job = {
            let broker = broker.clone();
            let pfad = pfad.clone();
            tokio::spawn(async move { samplefenster(&broker, pfad, None, 32, 128, None).await })
        };
        assert!(
            tokio::task::block_in_place(|| {
                vor.warte_bis_ein_leser_steht(Duration::from_secs(10))
            }),
            "echter Worker steht VOR dem Decoder-Fileopen"
        );
        assert_eq!(
            schreiben_scheitert_mit(&pfad),
            Some(32),
            "A ist tatsachlich durch Windows-Quellenhaltung gegen Schreiben gesperrt"
        );
        std::fs::rename(&pfad, &backup).expect("A-Griff erlaubt FILE_SHARE_DELETE");
        std::fs::rename(&ersatz, &pfad).expect("vorubergehend steht B am selben Namen");
        vor.oeffnen();
        assert!(
            tokio::task::block_in_place(|| {
                nach.warte_bis_ein_leser_steht(Duration::from_secs(10))
            }),
            "Decoder hat seine echte Bytequelle geoffnet, noch nichts analysiert"
        );
        std::fs::rename(&pfad, &ersatz).expect("offener Decoder erlaubt Rename");
        std::fs::rename(&backup, &pfad).expect("Originalname vor abschliessender Kontrolle zuruck");
        assert_eq!(
            Dateifassung::lesen(&pfad).unwrap(),
            fassung_a,
            "Pfadgegenprobe ist exakt A, kein geratenes Metadatum"
        );
        nach.oeffnen();
        let wirklich = tokio::time::timeout(Duration::from_secs(10), job)
            .await
            .expect("Worker endet")
            .expect("Tokio-Task")
            .expect("echtes Brokerresultat");
        let cache_vor = broker.bilanz().cachetreffer;
        let nochmal = samplefenster(&broker, pfad.clone(), None, 32, 128, None)
            .await
            .expect("derselbe Originalauftrag nach Ruecktausch");
        assert!(
            broker.bilanz().cachetreffer > cache_vor,
            "zweiter Auftrag trifft wirklichen Cache"
        );
        assert_eq!(
            &wirklich[..],
            &nochmal[..],
            "Cache liefert wirklich das erste Ergebnis"
        );
        eprintln!(
            "original={} ersatz={} cached={} cachetreffer={}",
            wirklich[..] == erwartet_a[..],
            wirklich[..] == erwartet_b[..],
            nochmal[..] == erwartet_b[..],
            broker.bilanz().cachetreffer
        );
        assert_eq!(
            &wirklich[..],
            &erwartet_a[..],
            "gehaltene A-Fassung muss A-Samples liefern; B unter A-Schlussel ist der echte Defekt"
        );
    }
}
