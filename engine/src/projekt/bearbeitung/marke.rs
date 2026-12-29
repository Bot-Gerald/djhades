//! Woher die Worte kommen. Die Engine sieht die Geste nicht, nur zwei Staende des Dokuments. Die
//! Marke wird darum aus der Operation gebildet — aus dem, was der Schritt an den Objekten getan hat
//! (hinzugefuegt, entfernt, verschoben, gekuerzt, ...) — und so grob, wie der Unterschied es traegt. Wo er
//! mehr nicht hergibt, steht eine ehrliche, richtig gebeugte Kurzform da („Clip geaendert").

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

use super::{EditOperation, Glied, Strukturschritt, Transaction, pfad};
use crate::projekt::{
    AutomationPoint, Clip, ClipContent, Flam, MusicalTime, Note, NoteMode, ObjectId, RatchetShape,
    Rundenwahl, SourceTime, Track, TrackContent,
};

/// „Clip geteilt" (eins) oder „3 Clips verschoben" (mehr): Zahl, Wort und Tat.
fn zaehlung(n: usize, ein: &str, mehr: &str, tat: &str) -> String {
    if n == 1 {
        format!("{ein} {tat}")
    } else {
        format!("{n} {mehr} {tat}")
    }
}

/// „Pegel eines Clips geändert" (eins) oder „Pegel von 3 Clips geändert" (mehr).
fn eigenschaft(n: usize, was: &str, tat: &str) -> String {
    if n == 1 {
        format!("{was} eines Clips {tat}")
    } else {
        format!("{was} von {n} Clips {tat}")
    }
}

// ── Noten ───────────────────────────────────────────────────────────────

/// Was an den Noten eines oder mehrerer Muster anders ist — als Zahlen.
#[derive(Default)]
struct NotenZahlen {
    gesetzt: usize,
    geloescht: usize,
    verschoben: usize,
    laenge: usize,
    staerke: usize,
}

/// Lage einer Note: Einsatz, Tonhöhe und der Einsatz vor dem Quantisieren.
type Lage = (MusicalTime, u8, Option<MusicalTime>);

/// Was an einer Note bleibt, wenn man sie verschiebt, dehnt oder anders anschlägt.
type Zusatz<'a> = (
    &'a ObjectId,
    u8,
    NoteMode,
    u8,
    Option<RatchetShape>,
    Option<Flam>,
    Option<u8>,
    Option<Rundenwahl>,
    Option<u8>,
);

/// Eine Note ohne ihre Kennung, zerlegt in das, was eine Handlung ändert. Die Piano-Roll vergibt ihre Kennungen bei
/// jedem Holen neu (`n1`, `n2`, ...), eine Kennung sagt nichts darüber, welche Note gemeint ist.
///
/// Die Note wird vollständig zerlegt.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Notenbild<'a> {
    lage: Lage,
    laenge: MusicalTime,
    staerke: u8,
    rest: Zusatz<'a>,
}

impl<'a> From<&'a Note> for Notenbild<'a> {
    fn from(note: &'a Note) -> Self {
        let Note {
            id: _,
            track_id,
            start,
            duration,
            pitch,
            velocity,
            release_velocity,
            mode,
            ratchet,
            original_start,
            ratchet_shape,
            flam,
            chance,
            runde,
            silbe,
        } = note;
        Self {
            lage: (*start, *pitch, *original_start),
            laenge: *duration,
            staerke: *velocity,
            rest: (
                track_id,
                *release_velocity,
                *mode,
                *ratchet,
                *ratchet_shape,
                *flam,
                *chance,
                *runde,
                *silbe,
            ),
        }
    }
}

/// Der vorderste Platz einer Reihe, der noch frei ist.
fn vorderster<K: Eq + Hash>(
    reihen: &mut HashMap<K, VecDeque<usize>>,
    schluessel: &K,
    frei: &[bool],
) -> Option<usize> {
    let reihe = reihen.get_mut(schluessel)?;
    while reihe.front().is_some_and(|i| !frei[*i]) {
        reihe.pop_front();
    }
    reihe.front().copied()
}

/// Zaehlt, was von `alt` nach `neu` an den Noten geschah. Gleiche Noten heben sich auf.
///
/// Der Aufwand wächst mit den Noten, nicht mit ihren Paaren.
fn noten_diff(alt: &[Note], neu: &[Note], z: &mut NotenZahlen) {
    let bilder: Vec<Notenbild> = neu.iter().map(Notenbild::from).collect();
    let mut gleiche: HashMap<Notenbild, VecDeque<usize>> = HashMap::with_capacity(bilder.len());
    for (i, bild) in bilder.iter().enumerate() {
        gleiche.entry(*bild).or_default().push_back(i);
    }
    let mut frei = vec![true; bilder.len()];
    let mut weg: Vec<Notenbild> = Vec::new();
    for bild in alt.iter().map(Notenbild::from) {
        match gleiche.get_mut(&bild).and_then(VecDeque::pop_front) {
            Some(i) => frei[i] = false,
            None => weg.push(bild),
        }
    }
    // Zwei Wege, auf denen eine Note ihr Gegenstück findet: gleich angeschlagen, aber woanders oder anders lang; oder
    // dieselbe Stelle und Länge, aber anders angeschlagen.
    let mut gleich_stark: HashMap<(Zusatz, u8), VecDeque<usize>> = HashMap::new();
    let mut gleiche_stelle: HashMap<(Zusatz, Lage, MusicalTime), VecDeque<usize>> = HashMap::new();
    for (i, n) in bilder.iter().enumerate().filter(|(i, _)| frei[*i]) {
        gleich_stark
            .entry((n.rest, n.staerke))
            .or_default()
            .push_back(i);
        gleiche_stelle
            .entry((n.rest, n.lage, n.laenge))
            .or_default()
            .push_back(i);
    }
    for w in weg {
        let paar = [
            vorderster(&mut gleich_stark, &(w.rest, w.staerke), &frei),
            vorderster(&mut gleiche_stelle, &(w.rest, w.lage, w.laenge), &frei),
        ];
        let Some(i) = paar.into_iter().flatten().min() else {
            z.geloescht += 1;
            continue;
        };
        frei[i] = false;
        if w.staerke != bilder[i].staerke {
            z.staerke += 1;
        } else if w.lage == bilder[i].lage {
            z.laenge += 1;
        } else {
            z.verschoben += 1;
        }
    }
    z.gesetzt += frei.iter().filter(|f| **f).count();
}

fn noten_text(z: &NotenZahlen) -> Vec<String> {
    let mut t = Vec::new();
    if z.gesetzt > 0 {
        t.push(zaehlung(z.gesetzt, "Note", "Noten", "gesetzt"));
    }
    if z.geloescht > 0 {
        t.push(zaehlung(z.geloescht, "Note", "Noten", "gelöscht"));
    }
    if z.verschoben > 0 {
        t.push(zaehlung(z.verschoben, "Note", "Noten", "verschoben"));
    }
    if z.laenge > 0 {
        t.push(zaehlung(z.laenge, "Notenlänge", "Notenlängen", "geändert"));
    }
    if z.staerke > 0 {
        t.push(zaehlung(
            z.staerke,
            "Anschlagstärke",
            "Anschlagstärken",
            "geändert",
        ));
    }
    t
}

// ── Automationspunkte ───────────────────────────────────────────────────

#[derive(Default)]
struct PunktZahlen {
    gesetzt: usize,
    geloescht: usize,
    verschoben: usize,
    kurve: usize,
}

/// Zaehlt, was an den Punkten einer Spur geschah. Die Kennung eines Punktes entsteht aus seiner Lage;
/// verglichen wird darum der Inhalt (Zeit, Wert, Kurve).
fn punkte_diff(alt: &[AutomationPoint], neu: &[AutomationPoint], z: &mut PunktZahlen) {
    let gleich = |a: &AutomationPoint, b: &AutomationPoint| {
        a.at == b.at && a.value == b.value && a.curve == b.curve
    };
    let mut uebrig: Vec<&AutomationPoint> = neu.iter().collect();
    let mut weg: Vec<&AutomationPoint> = Vec::new();
    for a in alt {
        match uebrig.iter().position(|n| gleich(a, n)) {
            Some(i) => {
                uebrig.remove(i);
            }
            None => weg.push(a),
        }
    }
    let paare = weg.len().min(uebrig.len());
    for (alt, neu) in weg.iter().zip(uebrig.iter()) {
        if alt.at == neu.at && alt.value == neu.value {
            z.kurve += 1;
        } else {
            z.verschoben += 1;
        }
    }
    z.geloescht += weg.len() - paare;
    z.gesetzt += uebrig.len() - paare;
}

fn punkte_text(z: &PunktZahlen) -> Vec<String> {
    let mut t = Vec::new();
    let (e, m) = ("Automationspunkt", "Automationspunkte");
    if z.gesetzt > 0 {
        t.push(zaehlung(z.gesetzt, e, m, "gesetzt"));
    }
    if z.geloescht > 0 {
        t.push(zaehlung(z.geloescht, e, m, "gelöscht"));
    }
    if z.verschoben > 0 {
        t.push(zaehlung(z.verschoben, e, m, "verschoben"));
    }
    if z.kurve > 0 {
        t.push(zaehlung(z.kurve, "Punktkurve", "Punktkurven", "geändert"));
    }
    t
}

// ── Clips ───────────────────────────────────────────────────────────────

fn ist_teilung(alt: &Clip, links: &Clip, rechts: &Clip) -> bool {
    let nah = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let ende = |c: &Clip| c.start.quarters() + c.duration.quarters();
    links.track_id == rechts.track_id
        && links.arrangement_id == rechts.arrangement_id
        && nah(links.start.quarters(), alt.start.quarters())
        && nah(ende(links), rechts.start.quarters())
        && nah(ende(rechts), ende(alt))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipArt {
    /// Nur die Quelldauer in Sekunden hat sich bewegt: die Folge eines neuen Tempos, keine Handlung.
    Folge,
    Verschoben,
    Gekuerzt,
    Verlaengert,
    Pegel,
    Blende,
    Polaritaet,
    Zeitlage,
    Tonhoehe,
    /// Nur die Quelle (der Bezug auf eine andere Datei) ist eine andere. Anfang, Länge, Ausschnitt, Pegel, Blenden,
    /// Tonhöhe, Polarität und Zeitlage sind dieselben.
    Quelle,
    Umbenannt,
    Stumm,
    Farbe,
    Sonst,
}

/// Der Clip ohne die Dauer seines Quellausschnitts in Sekunden.
///
/// Sie folgt dem Tempo. Ein Clip liegt in Takten, sein Ausschnitt der Quelle misst Sekunden: Wer das
/// Tempo aendert — oder ein Schreiben der Flaeche, das es mitschreibt —, aendert sie an jedem Audioclip,
/// ohne etwas an ihm getan zu haben.
fn ohne_quelldauer(clip: &Clip) -> Clip {
    let mut c = clip.clone();
    if let ClipContent::Audio {
        source_duration, ..
    } = &mut c.content
    {
        *source_duration = SourceTime(0.0);
    }
    c
}

/// Was sich an einem Clip geaendert hat — die erste Antwort, die allein den Unterschied erklaert.
fn clip_art(alt: &Clip, neu: &Clip) -> ClipArt {
    let (alt, neu) = (&ohne_quelldauer(alt), &ohne_quelldauer(neu));
    if alt == neu {
        return ClipArt::Folge;
    }
    let nur = |setze: &dyn Fn(&mut Clip)| {
        let mut probe = alt.clone();
        setze(&mut probe);
        probe == *neu
    };
    if nur(&|p: &mut Clip| {
        p.start = neu.start;
        p.track_id = neu.track_id.clone();
    }) {
        ClipArt::Verschoben
    } else if alt.duration != neu.duration
        && nur(&|p: &mut Clip| {
            p.start = neu.start;
            p.duration = neu.duration;
            p.content = neu.content.clone();
            p.fades = neu.fades.clone();
        })
    {
        // Nur bei einer echten Aenderung der Dauer: gleiche Dauer heisst nicht „verlaengert".
        if neu.duration < alt.duration {
            ClipArt::Gekuerzt
        } else {
            ClipArt::Verlaengert
        }
    } else if nur(&|p: &mut Clip| p.gain_db = neu.gain_db) {
        ClipArt::Pegel
    } else if nur(&|p: &mut Clip| p.fades = neu.fades.clone()) {
        ClipArt::Blende
    } else if nur(&|p: &mut Clip| p.polarity = neu.polarity) {
        ClipArt::Polaritaet
    } else if nur(&|p: &mut Clip| p.offset_ms = neu.offset_ms) {
        ClipArt::Zeitlage
    } else if nur(&|p: &mut Clip| {
        p.pitch_semitones = neu.pitch_semitones;
        p.pitch_mode = neu.pitch_mode;
    }) {
        ClipArt::Tonhoehe
    } else if matches!(
        (&alt.content, &neu.content),
        (
            ClipContent::Audio { source_id: a, .. },
            ClipContent::Audio { source_id: b, .. }
        ) if a != b
    ) && nur(&|p: &mut Clip| {
        p.content = neu.content.clone();
        // Der Vorgabename eines Clips ist sein alter Pfad; die Fläche setzt ihn mit der Quelle um - das ist keine eigene
        // Handlung („Clip umbenannt“ meint den Namen allein, und dann ist die Quelle dieselbe).
        p.name = neu.name.clone();
    }) {
        ClipArt::Quelle
    } else if nur(&|p: &mut Clip| p.muted = neu.muted) {
        ClipArt::Stumm
    } else if nur(&|p: &mut Clip| p.color = neu.color) {
        ClipArt::Farbe
    } else if nur(&|p: &mut Clip| p.name = neu.name.clone()) {
        ClipArt::Umbenannt
    } else {
        ClipArt::Sonst
    }
}

/// Die Teile der Marke, die die Clips erzählen.
fn clip_teile(hin: &Strukturschritt, zurueck: &Strukturschritt) -> (Vec<String>, bool) {
    // Was neu ist, steht im Rueckweg als „weg"; was nur anders aussieht, steht in beiden.
    let neu_ids: Vec<&ObjectId> = zurueck.clips_weg.iter().collect();
    let mut neue: Vec<&Clip> = hin
        .clips
        .iter()
        .filter(|c| neu_ids.contains(&&c.id))
        .collect();
    let mut geaendert: Vec<(&Clip, &Clip)> = hin
        .clips
        .iter()
        .filter(|c| !neu_ids.contains(&&c.id))
        .filter_map(|n| zurueck.clips.iter().find(|a| a.id == n.id).map(|a| (a, n)))
        .collect();
    let weg = hin.clips_weg.len();

    let mut geteilt = 0usize;
    neue.retain(|n| {
        let paar = geaendert
            .iter()
            .position(|(alt, jetzt)| ist_teilung(alt, jetzt, n));
        match paar {
            Some(i) => {
                geaendert.remove(i);
                geteilt += 1;
                false
            }
            None => true,
        }
    });

    let mut arten: Vec<ClipArt> = Vec::new();
    for (alt, jetzt) in &geaendert {
        arten.push(clip_art(alt, jetzt));
    }
    let anzahl = |a: ClipArt| arten.iter().filter(|x| **x == a).count();

    let mut t = Vec::new();
    if geteilt > 0 {
        t.push(zaehlung(geteilt, "Clip", "Clips", "geteilt"));
    }
    if !neue.is_empty() {
        t.push(zaehlung(neue.len(), "Clip", "Clips", "hinzugefügt"));
    }
    if weg > 0 {
        t.push(zaehlung(weg, "Clip", "Clips", "gelöscht"));
    }
    let verschoben = anzahl(ClipArt::Verschoben);
    if verschoben > 0 {
        t.push(zaehlung(verschoben, "Clip", "Clips", "verschoben"));
    }
    let (kuerzer, laenger) = (anzahl(ClipArt::Gekuerzt), anzahl(ClipArt::Verlaengert));
    if kuerzer + laenger > 0 {
        let tat = if laenger == 0 {
            "gekürzt"
        } else if kuerzer == 0 {
            "verlängert"
        } else {
            "in der Länge geändert"
        };
        t.push(zaehlung(kuerzer + laenger, "Clip", "Clips", tat));
    }
    // Die Wörter der Fläche (`schrittName` in `schnitt-modell.js`): „Quelle ersetzt“, „Quelle von 3 Clips ersetzt“.
    let quelle = anzahl(ClipArt::Quelle);
    if quelle > 0 {
        t.push(if quelle == 1 {
            "Quelle ersetzt".to_string()
        } else {
            format!("Quelle von {quelle} Clips ersetzt")
        });
    }
    for (art, was) in [
        (ClipArt::Pegel, "Pegel"),
        (ClipArt::Blende, "Blende"),
        (ClipArt::Polaritaet, "Polarität"),
        (ClipArt::Zeitlage, "Zeitlage"),
        (ClipArt::Tonhoehe, "Tonhöhe"),
        (ClipArt::Stumm, "Stummzustand"),
        (ClipArt::Farbe, "Farbe"),
    ] {
        let n = anzahl(art);
        if n > 0 {
            t.push(eigenschaft(n, was, "geändert"));
        }
    }
    let umbenannt = anzahl(ClipArt::Umbenannt);
    if umbenannt > 0 {
        t.push(zaehlung(umbenannt, "Clip", "Clips", "umbenannt"));
    }
    let sonst = anzahl(ClipArt::Sonst);
    if sonst > 0 {
        t.push(zaehlung(sonst, "Clip", "Clips", "geändert"));
    }
    (t, quelle > 0)
}

// ── Spuren, Abschnitte, Quellen, Muster, Automationsspuren ────────────────

/// Eine Spur, die nur die Anpassung der Altformat-Sicht trägt, ist keine Handlung.
fn spur_art(alt: &Track, neu: &Track) -> Option<&'static str> {
    let nur = |setze: &dyn Fn(&mut Track)| {
        let mut probe = alt.clone();
        setze(&mut probe);
        probe == *neu
    };
    if nur(&|p: &mut Track| {
        p.channel.legacy_parameters = neu.channel.legacy_parameters.clone();
    }) {
        None
    } else if nur(&|p: &mut Track| p.channel.gain_db = neu.channel.gain_db) {
        Some("pegel")
    } else if nur(&|p: &mut Track| p.name = neu.name.clone()) {
        Some("name")
    } else {
        Some("sonst")
    }
}

/// Alles, was ein Strukturschritt ausser den Clips erzaehlt — in der Reihenfolge, in der es gesagt wird.
#[derive(Default)]
struct Rest {
    spuren: Vec<String>,
    abschnitte: Vec<String>,
    quellen: Vec<String>,
    muster: Vec<String>,
    automation: Vec<String>,
    /// Ein neues Muster oder eine neue Spur erklaert Sequenzer und Routing.
    erklaert: bool,
    ignoriert: bool,
}

fn rest_teile(
    hin: &Strukturschritt,
    zurueck: &Strukturschritt,
    noten: &mut NotenZahlen,
    punkte: &mut PunktZahlen,
) -> Rest {
    let mut r = Rest::default();
    // Die Platznummern der Vorgabenamen folgen dem Umzug.
    let mut umzug_namen = Vec::new();
    let mut spurfolge = false;
    for neu in &hin.arrangements {
        let Some(alt) = zurueck.arrangements.iter().find(|a| a.id == neu.id) else {
            continue;
        };
        if alt.track_ids == neu.track_ids
            || alt.track_ids.len() != neu.track_ids.len()
            || !alt.track_ids.iter().all(|id| neu.track_ids.contains(id))
        {
            continue;
        }
        spurfolge = true;
        for (vor, id) in alt.track_ids.iter().enumerate() {
            let nach = neu.track_ids.iter().position(|n| n == id).unwrap_or(vor);
            let vorher = zurueck.spuren.iter().find(|s| &s.id == id);
            let nachher = hin.spuren.iter().find(|s| &s.id == id);
            if let (Some(a), Some(b)) = (vorher, nachher)
                && a.name == format!("Spur {}", vor + 1)
                && b.name == format!("Spur {}", nach + 1)
            {
                umzug_namen.push(id);
            }
        }
    }
    if spurfolge {
        r.spuren.push("Spur verschoben".to_string());
    }

    // Muster: ein neues mit Noten ist „Noten gesetzt"; eines ohne Noten „Muster angelegt".
    let (mut leere_muster, mut geaendert_muster) = (0usize, 0usize);
    for m in &hin.muster {
        match zurueck.muster.iter().find(|a| a.id == m.id) {
            Some(alt) => {
                noten_diff(&alt.notes, &m.notes, noten);
                geaendert_muster += 1;
            }
            None if zurueck.muster_weg.contains(&m.id) => {
                r.erklaert = true;
                if m.notes.is_empty() {
                    leere_muster += 1;
                } else {
                    noten.gesetzt += m.notes.len();
                }
            }
            None => geaendert_muster += 1,
        }
    }
    if leere_muster > 0 {
        r.muster
            .push(zaehlung(leere_muster, "Muster", "Muster", "angelegt"));
    }
    if !hin.muster_weg.is_empty() {
        r.muster.push(zaehlung(
            hin.muster_weg.len(),
            "Muster",
            "Muster",
            "entfernt",
        ));
    }
    if geaendert_muster > 0 {
        r.muster
            .push(zaehlung(geaendert_muster, "Muster", "Muster", "geändert"));
    }

    // Spuren.
    let neue_spuren: Vec<&Track> = hin
        .spuren
        .iter()
        .filter(|s| zurueck.spuren_weg.contains(&s.id))
        .collect();
    let ohne_wort = neue_spuren
        .iter()
        .filter(|s| r.erklaert && matches!(s.content, TrackContent::Instrument { .. }))
        .count();
    if !neue_spuren.is_empty() && ohne_wort < neue_spuren.len() {
        r.erklaert = true;
        let n = neue_spuren.len() - ohne_wort;
        r.spuren.push(zaehlung(n, "Spur", "Spuren", "angelegt"));
    } else if !neue_spuren.is_empty() {
        r.erklaert = true;
    }
    if !hin.spuren_weg.is_empty() {
        r.spuren
            .push(zaehlung(hin.spuren_weg.len(), "Spur", "Spuren", "entfernt"));
    }
    let (mut pegel, mut name, mut sonst) = (0usize, 0usize, 0usize);
    for s in hin
        .spuren
        .iter()
        .filter(|s| !zurueck.spuren_weg.contains(&s.id))
    {
        let Some(alt) = zurueck.spuren.iter().find(|a| a.id == s.id) else {
            continue;
        };
        match spur_art(alt, s) {
            None => r.ignoriert = true,
            Some("pegel") => pegel += 1,
            Some("name") if umzug_namen.contains(&&s.id) => {}
            Some("name") => name += 1,
            Some(_) => sonst += 1,
        }
    }
    if pegel > 0 {
        r.spuren
            .push(zaehlung(pegel, "Spurpegel", "Spurpegel", "geändert"));
    }
    if name > 0 {
        r.spuren.push(zaehlung(name, "Spur", "Spuren", "umbenannt"));
    }
    if sonst > 0 {
        r.spuren.push(zaehlung(sonst, "Spur", "Spuren", "geändert"));
    }

    // Abschnitte (Arrangements). Seine Laenge folgt aus den Clips; Marken und Bereiche sind Handlungen.
    let neue_abschnitte = hin
        .arrangements
        .iter()
        .filter(|a| zurueck.arrangements_weg.contains(&a.id))
        .count();
    if neue_abschnitte > 0 {
        r.abschnitte.push(zaehlung(
            neue_abschnitte,
            "Abschnitt",
            "Abschnitte",
            "angelegt",
        ));
    }
    if !hin.arrangements_weg.is_empty() {
        r.abschnitte.push(zaehlung(
            hin.arrangements_weg.len(),
            "Abschnitt",
            "Abschnitte",
            "entfernt",
        ));
    }
    let (mut marken, mut bereiche) = (0usize, 0usize);
    for a in hin
        .arrangements
        .iter()
        .filter(|a| !zurueck.arrangements_weg.contains(&a.id))
    {
        let Some(alt) = zurueck.arrangements.iter().find(|x| x.id == a.id) else {
            continue;
        };
        if alt.markers != a.markers {
            marken += 1;
        }
        if alt.regions != a.regions {
            bereiche += 1;
        }
    }
    if marken > 0 {
        r.abschnitte.push("Marken geändert".to_string());
    }
    if bereiche > 0 {
        r.abschnitte.push("Bereiche geändert".to_string());
    }

    // Quellen.
    let neue_quellen = hin
        .quellen
        .iter()
        .filter(|q| zurueck.quellen_weg.contains(&q.id))
        .count();
    let geaenderte_quellen = hin.quellen.len() - neue_quellen;
    if neue_quellen > 0 {
        r.quellen
            .push(zaehlung(neue_quellen, "Quelle", "Quellen", "hinzugefügt"));
    }
    if !hin.quellen_weg.is_empty() {
        r.quellen.push(zaehlung(
            hin.quellen_weg.len(),
            "Quelle",
            "Quellen",
            "entfernt",
        ));
    }
    if geaenderte_quellen > 0 {
        r.quellen.push(zaehlung(
            geaenderte_quellen,
            "Quelle",
            "Quellen",
            "geändert",
        ));
    }

    // Automationsspuren: Die Punkte einer neuen Spur sind „Automationspunkt gesetzt".
    let (mut leere_spuren, mut geaenderte_spuren) = (0usize, 0usize);
    for l in &hin.automation {
        match zurueck.automation.iter().find(|a| a.id == l.id) {
            Some(alt) => {
                punkte_diff(&alt.points, &l.points, punkte);
                geaenderte_spuren += 1;
            }
            None if zurueck.automation_weg.contains(&l.id) => {
                if l.points.is_empty() {
                    leere_spuren += 1;
                } else {
                    punkte.gesetzt += l.points.len();
                }
            }
            None => geaenderte_spuren += 1,
        }
    }
    if leere_spuren > 0 {
        r.automation.push(zaehlung(
            leere_spuren,
            "Automationsspur",
            "Automationsspuren",
            "angelegt",
        ));
    }
    if !hin.automation_weg.is_empty() {
        r.automation.push(zaehlung(
            hin.automation_weg.len(),
            "Automationsspur",
            "Automationsspuren",
            "entfernt",
        ));
    }
    if geaenderte_spuren > 0 {
        r.automation.push(zaehlung(
            geaenderte_spuren,
            "Automationsspur",
            "Automationsspuren",
            "geändert",
        ));
    }
    r
}

/// „Tempo geändert", „Tempo und Master geändert", „Tempo, Master und Mixer geändert".
fn felder_text(felder: &[String]) -> String {
    let (letztes, vorn) = match felder.split_last() {
        Some(x) => x,
        None => return String::new(),
    };
    if vorn.is_empty() {
        format!("{letztes} geändert")
    } else {
        format!("{} und {letztes} geändert", vorn.join(", "))
    }
}

/// Die Marke eines Schritts — erst die Noten, dann die Struktur, die Automation und zuletzt die
/// Kopfwerte, durch Komma getrennt.
pub(super) fn marke(transaktion: &Transaction) -> String {
    let mut noten = NotenZahlen::default();
    let mut punkte = PunktZahlen::default();

    // Die Noten vorhandener Muster und die Punkte vorhandener Automationsspuren.
    let mut modi = 0usize;
    let mut schwung = 0usize;
    let mut tempo = false;
    for op in &transaktion.forward {
        match op {
            EditOperation::Noten { pattern, notes } => {
                let alt = transaktion.backward.iter().find_map(|b| match b {
                    EditOperation::Noten {
                        pattern: p,
                        notes: n,
                    } if p == pattern => Some(n.as_slice()),
                    _ => None,
                });
                noten_diff(alt.unwrap_or(&[]), notes, &mut noten);
            }
            // Der Teilschritt nennt nur, was sich änderte: Was er setzt, ist die neue Seite, was sein Rückweg
            // setzt, die alte. Die unberührten Noten fehlen auf beiden Seiten — gezählt wird dasselbe wie mit den
            // ganzen Listen, in denen sie sich gegenseitig aufheben.
            EditOperation::NotenTeil {
                pattern, setzen, ..
            } => {
                let alt: Vec<Note> = transaktion
                    .backward
                    .iter()
                    .find_map(|b| match b {
                        EditOperation::NotenTeil {
                            pattern: p,
                            setzen: s,
                            ..
                        } if p == pattern => Some(s.iter().map(|x| x.note.clone()).collect()),
                        _ => None,
                    })
                    .unwrap_or_default();
                let neu: Vec<Note> = setzen.iter().map(|x| x.note.clone()).collect();
                noten_diff(&alt, &neu, &mut noten);
            }
            EditOperation::Automation { lane, points } => {
                let alt = transaktion.backward.iter().find_map(|b| match b {
                    EditOperation::Automation { lane: l, points: p } if l == lane => {
                        Some(p.as_slice())
                    }
                    _ => None,
                });
                punkte_diff(alt.unwrap_or(&[]), points, &mut punkte);
            }
            EditOperation::AutomationModus { .. } => modi += 1,
            EditOperation::MusterGroove { .. } => schwung += 1,
            EditOperation::MusterTempo { .. } => tempo = true,
            EditOperation::Struktur(_)
            | EditOperation::Feld { .. }
            | EditOperation::Folge { .. } => {}
        }
    }

    // Die Struktur: Hin- und Rueckweg zusammen sagen, was neu ist, was weg ist und was sich aenderte.
    let hin = transaktion.forward.iter().find_map(|o| match o {
        EditOperation::Struktur(s) => Some(&**s),
        _ => None,
    });
    let zurueck = transaktion.backward.iter().find_map(|o| match o {
        EditOperation::Struktur(s) => Some(&**s),
        _ => None,
    });
    let mut clips = Vec::new();
    let mut quelle_ersetzt = false;
    let mut rest = Rest::default();
    if let (Some(hin), Some(zurueck)) = (hin, zurueck) {
        (clips, quelle_ersetzt) = clip_teile(hin, zurueck);
        rest = rest_teile(hin, zurueck, &mut noten, &mut punkte);
    }
    // Eine Quelle, die nur dazukam, weil ein Clip sie jetzt benutzt, gehört zu „Quelle ersetzt“ und ist keine eigene Handlung.
    if quelle_ersetzt {
        rest.quellen.retain(|t| !t.ends_with("hinzugefügt"));
    }

    // Die Kopfwerte und Erweiterungen — je Wort einmal, in der Reihenfolge der
    // Operationen (die Kopffelder in der von `FELDER`, dann die Erweiterungen). Ein
    // neues Muster oder eine neue Spur erklaert Sequenzer und Routing.
    let mut felder: Vec<String> = Vec::new();
    for weg in transaktion.forward.iter().filter_map(pfad::pfad_von) {
        let erklaert = rest.erklaert
            && matches!(weg.first(), Some(Glied::Schluessel(f)) if f == "globalSequencer" || f == "routes");
        let wort = pfad::wort(weg);
        if !erklaert && !felder.contains(&wort) {
            felder.push(wort);
        }
    }

    let mut teile: Vec<String> = Vec::new();
    teile.extend(noten_text(&noten));
    if schwung > 0 {
        teile.push("Schwung geändert".to_string());
    }
    if tempo {
        teile.push("Tempo des Musters geändert".to_string());
    }
    teile.extend(clips);
    teile.extend(rest.spuren);
    teile.extend(rest.abschnitte);
    teile.extend(rest.quellen);
    teile.extend(rest.muster);
    teile.extend(punkte_text(&punkte));
    teile.extend(rest.automation);
    if modi > 0 {
        teile.push(zaehlung(
            modi,
            "Automationsmodus",
            "Automationsmodi",
            "geändert",
        ));
    }
    if !felder.is_empty() {
        teile.push(felder_text(&felder));
    }
    if teile.is_empty() {
        return if rest.ignoriert {
            "Spurparameter angeglichen".to_string()
        } else {
            "Projekt geändert".to_string()
        };
    }
    teile.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{
        AutomationLane, AutomationMode, ClipContent, Fades, Pattern, PitchMode, Project,
        SourceTime, Warp,
    };

    fn note(id: &str, start: i64, pitch: u8) -> Note {
        Note {
            id: ObjectId(id.into()),
            track_id: ObjectId("spur".into()),
            start: MusicalTime::ticks(start),
            duration: MusicalTime::ticks(240),
            pitch,
            velocity: 100,
            release_velocity: 0,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance: None,
            runde: None,
            silbe: None,
        }
    }

    fn clip(id: &str, start: i64, dauer: i64) -> Clip {
        Clip {
            muted: false,
            color: None,
            id: ObjectId(id.into()),
            name: id.into(),
            arrangement_id: ObjectId("root".into()),
            track_id: ObjectId("spur".into()),
            start: MusicalTime::ticks(start),
            duration: MusicalTime::ticks(dauer),
            gain_db: 0.0,
            fades: Fades::default(),
            content: ClipContent::Audio {
                source_id: ObjectId("q".into()),
                source_start: SourceTime(0.0),
                source_duration: SourceTime(4.0),
                warp: Warp::default(),
            },
            processing: Vec::new(),
            polarity: false,
            offset_ms: 0.0,
            pitch_semitones: 0.0,
            pitch_mode: PitchMode::Speed,
        }
    }

    fn punkt(tick: i64, wert: f64) -> AutomationPoint {
        AutomationPoint {
            id: ObjectId(format!("p{tick}")),
            at: MusicalTime::ticks(tick),
            value: wert,
            curve: "linear".into(),
        }
    }

    /// Die Marke zweier Staende, wie der Dienst sie bildet.
    fn marke_von(alt: &Project, neu: &Project) -> String {
        let t = super::super::difference(alt, neu).expect("der Dienst kennt den Unterschied");
        marke(&t)
    }

    fn leeres_projekt() -> Project {
        let mut p = Project::with_id(ObjectId("p".into()), "P".into());
        p.sources.push(crate::projekt::Source {
            id: ObjectId("q".into()),
            name: "q".into(),
            location: "q.wav".into(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: crate::projekt::SourceOrigin::Imported,
        });
        p.tracks.push(Track {
            id: ObjectId("spur".into()),
            name: "Spur 1".into(),
            enabled: true,
            deck_id: None,
            color: 1,
            height: 110.0,
            content: TrackContent::Audio,
            channel: crate::projekt::ChannelSettings::default(),
        });
        p.arrangements[0].track_ids.push(ObjectId("spur".into()));
        p
    }

    #[test]
    fn die_zaehlung_beugt_richtig() {
        assert_eq!(zaehlung(1, "Clip", "Clips", "geteilt"), "Clip geteilt");
        assert_eq!(
            zaehlung(3, "Clip", "Clips", "verschoben"),
            "3 Clips verschoben"
        );
        assert_eq!(
            eigenschaft(1, "Pegel", "geändert"),
            "Pegel eines Clips geändert"
        );
        assert_eq!(
            eigenschaft(2, "Pegel", "geändert"),
            "Pegel von 2 Clips geändert"
        );
    }

    #[test]
    fn spur_umziehen_ist_keine_umbenennung() {
        let mut alt = leeres_projekt();
        let mut zweite = alt.tracks[0].clone();
        zweite.id = ObjectId("zweite".into());
        zweite.name = "Spur 2".into();
        alt.arrangements[0].track_ids.push(zweite.id.clone());
        alt.tracks.push(zweite);
        let mut neu = alt.clone();
        neu.arrangements[0].track_ids.swap(0, 1);
        neu.tracks[0].name = "Spur 2".into();
        neu.tracks[1].name = "Spur 1".into();
        assert_eq!(marke_von(&alt, &neu), "Spur verschoben");
        assert_eq!(marke_von(&neu, &alt), "Spur verschoben");
        // Ein eigener Name ist weiterhin eine eigene Handlung.
        neu.tracks[0].name = "Bass".into();
        assert_eq!(marke_von(&alt, &neu), "Spur verschoben, Spur umbenannt");
        let mut nur_name = alt.clone();
        nur_name.tracks[0].name = "Bass".into();
        assert_eq!(marke_von(&alt, &nur_name), "Spur umbenannt");
    }

    fn paarweise(alt: &[Note], neu: &[Note]) -> [usize; 5] {
        let gleich = |a: &Note, b: &Note, setze: &dyn Fn(&mut Note)| {
            let mut probe = a.clone();
            probe.id = b.id.clone();
            setze(&mut probe);
            probe == *b
        };
        let mut uebrig: Vec<&Note> = neu.iter().collect();
        let mut weg: Vec<&Note> = Vec::new();
        for a in alt {
            match uebrig.iter().position(|n| gleich(a, n, &|_| {})) {
                Some(i) => {
                    uebrig.remove(i);
                }
                None => weg.push(a),
            }
        }
        let mut z = [0usize; 5];
        for w in weg {
            let paar = uebrig.iter().enumerate().find_map(|(i, n)| {
                if gleich(w, n, &|p| p.duration = n.duration) {
                    Some((i, 3usize))
                } else if gleich(w, n, &|p| p.velocity = n.velocity) {
                    Some((i, 4))
                } else if gleich(w, n, &|p| {
                    p.start = n.start;
                    p.pitch = n.pitch;
                    p.duration = n.duration;
                    p.original_start = n.original_start;
                }) {
                    Some((i, 2))
                } else {
                    None
                }
            });
            match paar {
                Some((i, art)) => {
                    uebrig.remove(i);
                    z[art] += 1;
                }
                None => z[1] += 1,
            }
        }
        z[0] = uebrig.len();
        z
    }

    fn zahlen(alt: &[Note], neu: &[Note]) -> [usize; 5] {
        let mut z = NotenZahlen::default();
        noten_diff(alt, neu, &mut z);
        [z.gesetzt, z.geloescht, z.verschoben, z.laenge, z.staerke]
    }

    /// Der Satz im Verlauf zählt dasselbe wie der paarweise Vergleich: vierhundert Paare kleiner Notenlisten aus einem
    /// engen Vorrat, damit gleiche, doppelte und mehrdeutige Noten vorkommen. Und er bleibt bei 60 000 geänderten Noten
    /// schnell; paarweise wären das 1,8 Milliarden Vergleiche.
    #[test]
    fn die_notenzaehlung_ist_die_paarweise_und_waechst_linear() {
        let mut saat = 0x2F_31_77u32;
        let mut wurf = |bis: u32| {
            saat ^= saat << 13;
            saat ^= saat >> 17;
            saat ^= saat << 5;
            saat % bis
        };
        let mut arten = [0usize; 5];
        for lauf in 0..400 {
            let mut liste = |n: u32| -> Vec<Note> {
                (0..n)
                    .map(|i| {
                        let mut x = note(
                            &format!("n{lauf}-{i}"),
                            240 * i64::from(wurf(4)),
                            60 + wurf(2) as u8,
                        );
                        x.duration = MusicalTime::ticks(120 * (1 + i64::from(wurf(2))));
                        x.velocity = 90 + wurf(2) as u8;
                        x.chance = (wurf(5) == 0).then_some(50);
                        x
                    })
                    .collect()
            };
            let (alt, neu) = (liste(7), liste(8));
            let ist = zahlen(&alt, &neu);
            assert_eq!(ist, paarweise(&alt, &neu), "Lauf {lauf}: {alt:?} {neu:?}");
            for (summe, n) in arten.iter_mut().zip(ist) {
                *summe += n;
            }
        }
        assert!(arten.iter().all(|n| *n > 20), "jede Art kam vor: {arten:?}");

        let alt: Vec<Note> = (0..60_000)
            .map(|i| note(&format!("g{i}"), 240 * i, 60))
            .collect();
        let mut neu = alt.clone();
        for n in &mut neu {
            n.velocity = 64;
        }
        let beginn = std::time::Instant::now();
        assert_eq!(zahlen(&alt, &neu), [0, 0, 0, 0, 60_000]);
        let dauer = beginn.elapsed();
        assert!(dauer.as_secs() < 5, "60 000 Noten in {dauer:?}");
    }

    #[test]
    fn noten_werden_gesetzt_geloescht_und_verschoben() {
        let mut alt = leeres_projekt();
        alt.patterns.push(Pattern {
            id: ObjectId("m".into()),
            name: "Muster".into(),
            owner_id: None,
            length: MusicalTime::ticks(3840),
            notes: vec![note("n1", 0, 60), note("n2", 240, 62)].into(),
            groove: crate::projekt::Groove::default(),
            automation_ids: Vec::new(),
            tempo_bpm: None,
        });
        let mut neu = alt.clone();
        neu.patterns[0].notes.push(note("n3", 480, 64));
        assert_eq!(marke_von(&alt, &neu), "Note gesetzt");
        neu.patterns[0].notes.push(note("n4", 720, 65));
        assert_eq!(marke_von(&alt, &neu), "2 Noten gesetzt");
        let mut weniger = alt.clone();
        weniger.patterns[0].notes.pop();
        assert_eq!(marke_von(&alt, &weniger), "Note gelöscht");
        // Eine Note, die in Lage und Tonhoehe wandert (die Kennung aendert sich nicht einmal), ist verschoben.
        let mut bewegt = alt.clone();
        bewegt.patterns[0].notes[0].start = MusicalTime::ticks(960);
        bewegt.patterns[0].notes[0].pitch = 67;
        assert_eq!(marke_von(&alt, &bewegt), "Note verschoben");
        // Und eine Note, deren Kennung die Piano-Roll beim Holen neu vergeben hat, ist nicht „gelöscht und gesetzt".
        let mut umnummeriert = alt.clone();
        umnummeriert.patterns[0].notes[0].id = ObjectId("n9".into());
        umnummeriert.patterns[0].notes[0].velocity = 90;
        assert_eq!(marke_von(&alt, &umnummeriert), "Anschlagstärke geändert");
        let mut lang = alt.clone();
        lang.patterns[0].notes[1].duration = MusicalTime::ticks(480);
        assert_eq!(marke_von(&alt, &lang), "Notenlänge geändert");
    }

    #[test]
    fn die_erste_note_eines_projekts_ist_eine_note() {
        let alt = leeres_projekt();
        let mut neu = alt.clone();
        neu.patterns.push(Pattern {
            id: ObjectId("m".into()),
            name: "Piano-Roll".into(),
            owner_id: None,
            length: MusicalTime::ticks(3840),
            notes: vec![note("n1", 0, 60)].into(),
            groove: crate::projekt::Groove::default(),
            automation_ids: Vec::new(),
            tempo_bpm: None,
        });
        neu.tracks.push(Track {
            id: ObjectId("roll".into()),
            name: "Piano-Roll".into(),
            enabled: true,
            deck_id: None,
            color: 4,
            height: 110.0,
            content: TrackContent::Instrument {
                instrument: crate::projekt::Instrument {
                    name: "bass".into(),
                    sample_source_id: None,
                    root_note: 36,
                    voice_mode: crate::projekt::VoiceMode::Poly,
                    note_mode: NoteMode::Gate,
                    voice_limit: 8,
                    glide_ms: 0.0,
                    choke_group: 0,
                    parameters: crate::projekt::Parameters::new(),
                },
            },
            channel: crate::projekt::ChannelSettings::default(),
        });
        neu.global_sequencer = None;
        // Spur und Muster sind die Folge, nicht die Handlung.
        assert_eq!(marke_von(&alt, &neu), "Note gesetzt");
    }

    #[test]
    fn clips_werden_geteilt_verschoben_geloescht_und_gekuerzt() {
        let mut alt = leeres_projekt();
        alt.clips.push(clip("a", 0, 15360));
        alt.clips.push(clip("b", 20000, 3840));
        let mut geteilt = alt.clone();
        geteilt.clips[0].duration = MusicalTime::ticks(7680);
        geteilt.clips.push(clip("a2", 7680, 7680));
        assert_eq!(marke_von(&alt, &geteilt), "Clip geteilt");
        // Zwei Clips um dasselbe verschoben.
        let mut bewegt = alt.clone();
        bewegt.clips[0].start = MusicalTime::ticks(3840);
        bewegt.clips[1].start = MusicalTime::ticks(23840);
        assert_eq!(marke_von(&alt, &bewegt), "2 Clips verschoben");
        // Geloescht, und der Rest rueckt nach (Ripple).
        let mut ripple = alt.clone();
        ripple.clips.remove(0);
        ripple.clips[0].start = MusicalTime::ticks(4640);
        assert_eq!(marke_von(&alt, &ripple), "Clip gelöscht, Clip verschoben");
        let mut kurz = alt.clone();
        kurz.clips[0].duration = MusicalTime::ticks(7680);
        assert_eq!(marke_von(&alt, &kurz), "Clip gekürzt");
        let mut pegel = alt.clone();
        pegel.clips[1].gain_db = -6.0;
        assert_eq!(marke_von(&alt, &pegel), "Pegel eines Clips geändert");
        let mut neu = alt.clone();
        neu.clips.push(clip("c", 40000, 3840));
        assert_eq!(marke_von(&alt, &neu), "Clip hinzugefügt");
    }

    /// Eine fehlende Quelle wird einem Clip zugeordnet: derselbe Clip, ein anderer Bezug. Die Marke sagt „Quelle ersetzt“ — in
    /// den Wörtern der Fläche — und nicht „Clip geändert, Quelle hinzugefügt“; dass die neue Quelle im Dokument neu ist, ist die
    /// Folge, nicht die Handlung.
    #[test]
    fn die_quelle_eines_clips_wird_ersetzt() {
        let mut alt = leeres_projekt();
        alt.clips.push(clip("a", 0, 3840));
        alt.clips.push(clip("b", 7680, 3840));
        alt.clips.push(clip("c", 15360, 3840));
        let mut mit_neuer_quelle = alt.clone();
        mit_neuer_quelle.sources.push(crate::projekt::Source {
            id: ObjectId("q2".into()),
            name: "q2".into(),
            location: "q2.wav".into(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: crate::projekt::SourceOrigin::Imported,
        });
        let auf_neue_quelle = |p: &mut Project, nr: usize| {
            if let ClipContent::Audio { source_id, .. } = &mut p.clips[nr].content {
                *source_id = ObjectId("q2".into());
            }
        };
        // Ein Clip.
        let mut eins = mit_neuer_quelle.clone();
        auf_neue_quelle(&mut eins, 0);
        assert_eq!(marke_von(&alt, &eins), "Quelle ersetzt");
        // Zwei Clips mit derselben Quelle: ein Schritt, in der Mehrzahl der Fläche.
        let mut zwei = mit_neuer_quelle.clone();
        auf_neue_quelle(&mut zwei, 0);
        auf_neue_quelle(&mut zwei, 1);
        assert_eq!(marke_von(&alt, &zwei), "Quelle von 2 Clips ersetzt");
        // Kontrolle: Eine Quelle, die nur dazukommt (kein Clip benutzt sie), bleibt „Quelle hinzugefügt“ ...
        assert_eq!(
            marke_von(&alt, &mit_neuer_quelle),
            "Quelle hinzugefügt",
            "ohne einen Clip, der sie benutzt, ist die neue Quelle die Handlung"
        );
        // ... und ein neuer Clip auf der neuen Quelle ist kein Ersetzen.
        let mut neuer_clip = mit_neuer_quelle.clone();
        neuer_clip.clips.push(clip("d", 30000, 3840));
        auf_neue_quelle(&mut neuer_clip, 3);
        assert_eq!(
            marke_von(&alt, &neuer_clip),
            "Clip hinzugefügt, Quelle hinzugefügt"
        );
        // Und mit der Quelle ändert sich etwas anderes (hier der Pegel).
        let mut mehr = eins.clone();
        mehr.clips[0].gain_db = -3.0;
        assert_eq!(marke_von(&alt, &mehr), "Clip geändert, Quelle hinzugefügt");
        // Der echte Tausch der Fläche: der Bezug und der Vorgabename (der alte Pfad) folgen der neuen Quelle.
        let mut mit_name = mit_neuer_quelle.clone();
        for nr in [0, 1] {
            auf_neue_quelle(&mut mit_name, nr);
            mit_name.clips[nr].name = "q2.wav".into();
        }
        assert_eq!(marke_von(&alt, &mit_name), "Quelle von 2 Clips ersetzt");
        // Kontrolle: Der Name allein ist ein Name (die Quelle bleibt dieselbe).
        let mut nur_name = alt.clone();
        nur_name.clips[0].name = "anders".into();
        assert_eq!(marke_von(&alt, &nur_name), "Clip umbenannt");
    }

    #[test]
    fn spurparameter_der_altformat_sicht_sind_keine_handlung() {
        let mut alt = leeres_projekt();
        alt.clips.push(clip("a", 0, 15360));
        let mut neu = alt.clone();
        neu.clips[0].duration = MusicalTime::ticks(7680);
        neu.clips.push(clip("a2", 7680, 7680));
        neu.tracks[0]
            .channel
            .legacy_parameters
            .insert("farbe".into(), serde_json::json!(3));
        assert_eq!(marke_von(&alt, &neu), "Clip geteilt");
        // Allein ist es ehrlich benannt.
        let mut nur = alt.clone();
        nur.tracks[0]
            .channel
            .legacy_parameters
            .insert("farbe".into(), serde_json::json!(3));
        assert_eq!(marke_von(&alt, &nur), "Spurparameter angeglichen");
    }

    #[test]
    fn automationspunkte_und_kopfwerte() {
        let mut alt = leeres_projekt();
        alt.automation.push(AutomationLane {
            id: ObjectId("l".into()),
            target_id: ObjectId("spur".into()),
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Touch,
            points: vec![punkt(0, 0.5)],
        });
        let mut neu = alt.clone();
        neu.automation[0].points.push(punkt(960, 0.7));
        assert_eq!(marke_von(&alt, &neu), "Automationspunkt gesetzt");
        let mut leer = alt.clone();
        leer.automation[0].points.clear();
        assert_eq!(marke_von(&alt, &leer), "Automationspunkt gelöscht");
        let mut weiter = alt.clone();
        weiter.automation[0].points[0] = punkt(480, 0.5);
        assert_eq!(marke_von(&alt, &weiter), "Automationspunkt verschoben");
        let mut modus = alt.clone();
        modus.automation[0].mode = AutomationMode::Write;
        assert_eq!(marke_von(&alt, &modus), "Automationsmodus geändert");
        let mut tempo = alt.clone();
        tempo.tempo.0[0].bpm = 133.0;
        assert_eq!(marke_von(&alt, &tempo), "Tempo geändert");
        tempo.master.channel.gain_db = -3.0;
        tempo.mixer.crossfader = 0.5;
        // In der Reihenfolge der Kopfwerte des Dokuments (`FELDER`): Tempo, Mixer, Master.
        assert_eq!(marke_von(&alt, &tempo), "Tempo, Mixer und Master geändert");
    }

    #[test]
    fn eine_neue_automationsspur_mit_punkt_ist_ein_gesetzter_punkt() {
        let alt = leeres_projekt();
        let mut neu = alt.clone();
        neu.automation.push(AutomationLane {
            id: ObjectId("l".into()),
            target_id: ObjectId("spur".into()),
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Touch,
            points: vec![punkt(0, 0.5)],
        });
        assert_eq!(marke_von(&alt, &neu), "Automationspunkt gesetzt");
    }

    /// Ein neues Tempo ändert die Quelldauer jedes Audioclips; die Marke darf daraus
    /// keine Verlängerung machen.
    #[test]
    fn das_tempo_zieht_die_quelldauer_der_clips_mit_und_sagt_nichts_davon() {
        let mut alt = leeres_projekt();
        alt.clips.push(clip("a", 0, 15360));
        alt.clips.push(clip("b", 20000, 3840));
        let mut neu = alt.clone();
        neu.tempo.0[0].bpm = 133.0;
        for c in &mut neu.clips {
            if let ClipContent::Audio {
                source_duration, ..
            } = &mut c.content
            {
                source_duration.0 *= 120.0 / 133.0;
            }
        }
        assert_eq!(marke_von(&alt, &neu), "Tempo geändert");
        // Ein verschobener Clip heisst verschoben, nicht verlängert.
        neu.clips[1].start = MusicalTime::ticks(23840);
        assert_eq!(marke_von(&alt, &neu), "Clip verschoben, Tempo geändert");
        // Kontrolle: Eine echte Verlängerung (Dauer und Ausschnitt) heisst weiter so.
        let mut lang = alt.clone();
        lang.clips[1].duration = MusicalTime::ticks(7680);
        if let ClipContent::Audio {
            source_duration, ..
        } = &mut lang.clips[1].content
        {
            source_duration.0 = 8.0;
        }
        assert_eq!(marke_von(&alt, &lang), "Clip verlängert");
    }
}
