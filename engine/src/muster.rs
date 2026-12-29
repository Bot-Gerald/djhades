//! Muster speichern und laden.
//!
//! Steuer-Pfad. Datei-Zugriff — im Callback wäre das verboten.
//!
//! Alle Muster liegen in einer JSON-Datei, nicht in einer je Muster. Bei
//! einer Handvoll Mustern von je 64 Wahrheitswerten ist ein Verzeichnis voller
//! Dateien mehr Verwaltung als Gewinn — und eine einzelne Datei lässt sich
//! ansehen, sichern und von Hand bearbeiten.

use std::path::{Path, PathBuf};

use crate::audio::dsp;
use crate::audio::{MAX_STIMMEN, SCHRITTE, Stimme, stimme_faktor};
use crate::commands::{AudioBefehl, SeqBefehl, SeqListe, Seqadresse};
use crate::server::AppState;
use crate::server::GespeichertesMuster;

/// Wo die Muster liegen. Über `HADES_DATEN` umstellbar.
fn datei() -> PathBuf {
    crate::orte::daten().join("muster.json")
}

/// Eine Grenze, damit die Datei nicht unbemerkt wächst. Wer mehr braucht, braucht
/// eine Bibliothek.
const MAX_MUSTER: usize = 64;

/// Erzeugt eine neue, stabile Kennung.
///
/// Zeitstempel in Millisekunden, Base36, dazu ein laufender Zähler für den
/// Fall, dass zwei Muster in derselben Millisekunde entstehen. Das reicht
/// hier vollkommen: Die Kennungen müssen nur innerhalb einer Datei
/// eindeutig sein, nicht weltweit — ein UUID-Crate wäre eine Abhängigkeit
/// für ein Problem, das es nicht gibt.
fn neue_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static ZAEHLER: AtomicU32 = AtomicU32::new(0);

    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let n = ZAEHLER.fetch_add(1, Ordering::Relaxed);
    format!("m{}{}", basis36(millis as u64), basis36(u64::from(n)))
}

/// Eine Zahl als Ziffern und Kleinbuchstaben — kurz und dateinamenfreundlich.
fn basis36(mut zahl: u64) -> String {
    const ZEICHEN: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if zahl == 0 {
        return "0".to_string();
    }
    let mut aus = Vec::new();
    while zahl > 0 {
        aus.push(ZEICHEN[(zahl % 36) as usize]);
        zahl /= 36;
    }
    aus.reverse();
    String::from_utf8(aus).unwrap_or_default()
}

/// Liest alle gespeicherten Muster. Als leer gilt nur eine Datei, die es nicht gibt.
fn alle_aus(pfad: &Path) -> Result<Vec<GespeichertesMuster>, String> {
    let mut liste: Vec<GespeichertesMuster> = crate::bestandsdatei::lies(pfad)
        .map_err(|e| {
            format!(
                "Die gemerkten Muster sind nicht zu lesen; ihre Datei bleibt, wie sie ist. {}",
                e.satz()
            )
        })?
        .unwrap_or_default();

    // Ältere Dateien kennen keine Kennung. Sie bekommen hier eine — und weil
    // `speichere` und `loesche` danach die ganze Liste zurückschreiben, steht sie beim
    // nächsten Mal in der Datei.
    for m in &mut liste {
        if m.id.trim().is_empty() {
            m.id = neue_id();
        }
    }
    Ok(liste)
}

/// Liest den Bestand, ändert ihn und schreibt ihn zurück, einer nach dem anderen. Ist er nicht zu lesen, geschieht nichts.
/// `tat` sagt, ob es etwas zu schreiben gibt.
fn aendere(
    pfad: &Path,
    tat: impl FnOnce(&mut Vec<GespeichertesMuster>) -> Result<bool, String>,
) -> Result<bool, String> {
    static FOLGE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _folge = FOLGE.lock().unwrap_or_else(|e| e.into_inner());
    let mut liste = alle_aus(pfad)?;
    let geaendert = tat(&mut liste)?;
    if geaendert {
        let text = serde_json::to_string_pretty(&liste)
            .map_err(|e| format!("Muster nicht serialisierbar: {e}"))?;
        crate::bestandsdatei::ersetze(pfad, &text)?;
    }
    Ok(geaendert)
}

/// Rechnet aus, welche Schritte eine Fuellung setzt.
///
/// @param versatz Um wie viele Schritte die Reihe verschoben ist. Damit
/// liegt die Snare auf 5 und 13, ohne dass es dafuer einen zweiten Befehl
/// braucht.
pub fn fuellung(jeder: u8, versatz: u8) -> [bool; SCHRITTE] {
    let mut reihe = [false; SCHRITTE];
    if jeder == 0 {
        return reihe;
    }
    let j = usize::from(jeder);
    let v = usize::from(versatz) % SCHRITTE;
    let mut i = v;
    while i < SCHRITTE {
        reihe[i] = true;
        i += j;
    }
    reihe
}

pub fn namen() -> Result<Vec<String>, String> {
    let mut n: Vec<String> = alle_aus(&datei())?.into_iter().map(|m| m.name).collect();
    n.sort();
    Ok(n)
}

/// Prüft einen Namen, bevor er in die Datei geht.
fn pruefe_namen(name: &str) -> Result<String, String> {
    let sauber = name.trim();
    if sauber.is_empty() {
        return Err("Der Name darf nicht leer sein".to_string());
    }
    if sauber.chars().count() > 48 {
        return Err("Der Name ist zu lang (höchstens 48 Zeichen)".to_string());
    }
    // Steuerzeichen würden die Datei unlesbar machen und in der Oberfläche
    // Unsinn anrichten.
    if sauber.chars().any(|c| c.is_control()) {
        return Err("Der Name enthält Steuerzeichen".to_string());
    }
    Ok(sauber.to_string())
}

/// Speichert das aktuelle Muster unter einem Namen.
///
/// Ein vorhandener Name wird überschrieben — beim Programmieren will man
/// nachbessern, nicht jedes Mal einen neuen Namen erfinden.
pub fn speichere(state: &AppState, name: &str, adresse: Seqadresse) -> Result<(), String> {
    let neu = state.in_audio_spiegel_folge(|| momentaufnahme(state, name, adresse))?;
    aendere(&datei(), |liste| lege_ab(liste, neu)).map(|_| ())
}

/// Legt ein Muster in den Bestand; ein gleichnamiges wird ersetzt.
fn lege_ab(liste: &mut Vec<GespeichertesMuster>, neu: GespeichertesMuster) -> Result<bool, String> {
    if let Some(vorhanden) = liste.iter_mut().find(|m| m.name == neu.name) {
        // Die Kennung des vorhandenen Musters bleibt. Wer nachbessert und
        // unter demselben Namen speichert, hat dasselbe Muster verbessert —
        // eine neue Kennung würde jeden Verweis darauf zerreissen.
        let behalten = vorhanden.id.clone();
        *vorhanden = neu;
        vorhanden.id = behalten;
    } else {
        if liste.len() >= MAX_MUSTER {
            return Err(format!(
                "Es sind schon {MAX_MUSTER} Muster gespeichert — bitte eines überschreiben"
            ));
        }
        liste.push(neu);
    }
    Ok(true)
}

/// Vollständiger, kohärenter Samplerstand; Aufrufer hält die Audio-Spiegelfolge.
pub(crate) fn momentaufnahme(
    state: &AppState,
    name: &str,
    adresse: Seqadresse,
) -> Result<GespeichertesMuster, String> {
    let name = pruefe_namen(name)?;
    if !state.hat_audio() {
        return Err("Audio-Ausgabe läuft nicht".into());
    }
    if let Seqadresse::Deck(d) = adresse
        && (d.index() >= state.aktive_kanaele()
            || state.deck_inhalt(d) != crate::server::Deckinhalt::Sequenzer)
    {
        return Err("Das Deck hat keinen aktiven Sequenzer".into());
    }
    let seq = state.seq(adresse);
    let (bpm, note, stimmen) = (seq.seq_bpm(), seq.seq_note(), seq.seq_stimmen());
    // Jede Reihe je Spur so lang wie die Spurbreite: sechzehn, solange niemand den
    // Sequenzer über sechzehn Spuren hinaus erweitert. Mit der Decke stünden in jeder
    // Datei sechzehn leere Reihen mehr.
    let breite = seq.seq_breite();

    let muster = seq.seq_muster();
    // Art und Werte müssen aus derselben Spiegelgeneration stammen. Ein
    // Presetwechsel darf nicht als neue Art mit alten Reglern gespeichert
    // werden.
    let (klaenge, klang_werte, preset_ids) = seq.seq_klangstand();
    let m = state.seq_mischung(adresse);
    Ok(GespeichertesMuster {
        kanalzug: Some(crate::server::SeqKanalzug::aus_mischung(&m).mit_breite(breite)),
        groove: Some(seq.seq_groove()),
        // Für den Fall, dass es das Muster noch nicht gibt. Gibt es es
        // schon, wird die Kennung unten durch die vorhandene ersetzt.
        id: neue_id(),
        name: name.clone(),
        bpm,
        note,
        // Der Statusbericht trägt die Lautstärke nicht — sie steht im Spiegel der
        // Mischung.
        gain_db: m.seq_gain_db,
        muster: muster
            .iter()
            .take(breite)
            .map(|reihe| reihe.to_vec())
            .collect(),
        clip_pfade: seq
            .seq_clip_pfade()
            .into_iter()
            .take(breite)
            .map(|p| p.map(|p| p.to_string_lossy().into_owned()))
            .collect(),
        clip_ausschnitte: seq
            .seq_clip_ausschnitte()
            .into_iter()
            .take(breite)
            .collect(),
        // Alles, was ein Muster ausser dem An/Aus-Gitter ausmacht.
        noten: state.seq(adresse).seq_noten().to_vec(),
        // Alle vier Tonspuren. `noten` daneben bleibt die Bass-Reihe.
        noten_stimmen: state
            .seq(adresse)
            .seq_noten_alle()
            .iter()
            .take(breite)
            .map(|reihe| reihe.to_vec())
            .collect(),
        gates: state.seq(adresse).seq_gates().to_vec(),
        velocity: state
            .seq(adresse)
            .seq_velocity()
            .iter()
            .take(breite)
            .map(|reihe| reihe.to_vec())
            .collect(),
        // Ratchet und Choke gehören zum Muster: Ein Roll ist Teil des Beats, nicht eine
        // Einstellung des Geräts. Ohne diese beiden Zeilen käme ein gespeichertes Muster
        // flach zurück.
        ratchet: state
            .seq(adresse)
            .seq_ratchets()
            .iter()
            .take(breite)
            .map(|reihe| reihe.to_vec())
            .collect(),
        choke: state.seq(adresse).seq_choke()[..breite].to_vec(),
        // Welcher Klang auf welcher Spur liegt - als Namen, damit eine Datei lesbar bleibt
        // und ein Einschub in der Mitte der Aufzaehlung keine alte Datei umdeutet.
        klaenge: klaenge
            .iter()
            .take(breite)
            .map(|a| a.name().to_string())
            .collect(),
        // Die Regler je Spur, aus derselben Momentaufnahme wie die Klangarten darüber.
        klang_werte: klang_werte
            .iter()
            .take(breite)
            .map(|reihe| reihe.to_vec())
            .collect(),
        // Aus demselben Spiegel wie Art und Werte — ein Preset ist genau ihre Verbindung,
        // und drei getrennte Abfragen koennten waehrend eines Wechsels verschiedene
        // Generationen erwischen.
        preset_ids: preset_ids
            .iter()
            .take(breite)
            .map(|p| p.map(str::to_string))
            .collect(),
        // Vollständiger angenommener Stand, auch vor der Callbackanwendung.
        stimmen,
        automation: state.seq(adresse).seq_automation().into(),
        // Der Kanalzug je Stimme gehoert zum Muster, aus demselben Grund wie Ratchet und
        // Choke: Ein ausgeschnittenes Tiefband ist Teil des Beats, nicht eine Einstellung
        // des Geraets.
        stimmen_eq: m
            .seq_stimme_eq
            .iter()
            .take(breite)
            .map(|b| b.to_vec())
            .collect(),
        stimmen_isolator: m.seq_stimme_isolator[..breite].to_vec(),
        stimmen_filter: m.seq_stimme_filter[..breite].to_vec(),
        stimmen_guete: m.seq_stimme_guete[..breite].to_vec(),
        stimmen_filter_typ: m.seq_stimme_filter_typ[..breite].to_vec(),
    })
}

/// Welcher Klang fuer Spur `i` aus einer Datei gilt.
fn klang_aus(klaenge: &[String], i: usize) -> crate::audio::Klangart {
    klaenge
        .get(i)
        .and_then(|s| crate::audio::Klangart::von_name(s))
        .unwrap_or_else(|| crate::audio::Klangart::vorgabe(i))
}

/// Samplerquelle eines gespeicherten Musters; Originalpfad plus Originalframegrenzen.
pub struct GespeicherteClipQuelle {
    pub stimme: Stimme,
    pub pfad: Option<String>,
    pub ausschnitt: Option<crate::audio::SampleAusschnitt>,
}

/// Im asynchronen SeqLoad-Weg vor dem atomaren Senden vorbereiten.
/// Alte Muster ohne Samplefelder verändern die vorhandene Belegung weiterhin nicht.
fn clip_quellen_aus(m: &GespeichertesMuster) -> Result<Vec<GespeicherteClipQuelle>, String> {
    if m.clip_pfade.is_empty() && m.clip_ausschnitte.is_empty() {
        return Ok(Vec::new());
    }
    if m.clip_pfade.len() > MAX_STIMMEN || m.clip_ausschnitte.len() > MAX_STIMMEN {
        return Err("Das Muster enthält mehr Samplerquellen als Stimmen vorhanden sind".into());
    }
    let mut quellen = Vec::with_capacity(MAX_STIMMEN);
    for stimme in Stimme::alle_bis(MAX_STIMMEN) {
        let pfad = m.clip_pfade.get(stimme.index()).cloned().flatten();
        let ausschnitt = m.clip_ausschnitte.get(stimme.index()).copied().flatten();
        if ausschnitt.is_some() && pfad.as_ref().is_none_or(|p| p.is_empty()) {
            return Err("Ein gespeicherter Ausschnitt hat keine Originalquelle".into());
        }
        quellen.push(GespeicherteClipQuelle {
            stimme,
            pfad,
            ausschnitt,
        });
    }
    Ok(quellen)
}

/// Einmal aus der Datei gelesen, dann ohne I/O bis zur atomaren Übernahme.
pub struct MusterVorbereitung {
    adresse: Seqadresse,
    gespeichert: GespeichertesMuster,
    befehle: Vec<AudioBefehl>,
    pub clip_quellen: Vec<GespeicherteClipQuelle>,
}

impl MusterVorbereitung {
    pub fn nimm_befehle(&mut self) -> Vec<AudioBefehl> {
        core::mem::take(&mut self.befehle)
    }

    /// Wie viele Spuren das Muster mitbringt — für die Gesamtgrenze aller Sequenzer, bevor
    /// etwas gesendet wird.
    pub fn stimmen(&self) -> u8 {
        self.gespeichert.stimmen
    }

    /// Erst nach erfolgreichem Senden unter Audio-Spiegelfolge. Keine neue Befehlsallokation.
    pub fn spiegeln(self, state: &AppState) {
        let _ = muster_befehle(Some(state), &self.gespeichert, self.adresse);
    }
}

pub fn bereite_laden_vor(name: &str, adresse: Seqadresse) -> Result<MusterVorbereitung, String> {
    let name = pruefe_namen(name)?;
    let gespeichert = alle_aus(&datei())?
        .into_iter()
        .find(|m| m.name == name)
        .ok_or_else(|| format!("Muster „{name}“ gibt es nicht"))?;
    bereite_gespeichertes_vor_an(gespeichert, adresse)
}

#[cfg(test)]
pub(crate) fn bereite_gespeichertes_vor(
    gespeichert: GespeichertesMuster,
) -> Result<MusterVorbereitung, String> {
    bereite_gespeichertes_vor_an(gespeichert, Seqadresse::Global)
}

pub(crate) fn bereite_gespeichertes_vor_an(
    gespeichert: GespeichertesMuster,
    adresse: Seqadresse,
) -> Result<MusterVorbereitung, String> {
    if !(1..=MAX_STIMMEN as u8).contains(&gespeichert.stimmen) {
        return Err("Das Muster hat eine ungültige Stimmenzahl".into());
    }
    // Mehr Reihen, als die Engine Spuren hat, werden abgewiesen, bevor ein Befehl
    // entsteht — nicht still abgeschnitten.
    if dateibreite(&gespeichert) > MAX_STIMMEN {
        return Err(format!(
            "Das Muster trägt {} Spuren; höchstens {MAX_STIMMEN} sind erlaubt",
            dateibreite(&gespeichert)
        ));
    }
    if !gespeichert.bpm.is_finite() || !(40.0..=300.0).contains(&gespeichert.bpm) {
        return Err("Das Muster hat ein ungültiges Tempo".into());
    }
    if let Some(kanalzug) = gespeichert.kanalzug {
        kanalzug.pruefe()?;
    }
    if let Some(g) = gespeichert.groove
        && (!g.swing.is_finite()
            || !(crate::audio::SWING_VORGABE..=crate::audio::SWING_MAX).contains(&g.swing)
            || !g.humanize_ms.is_finite()
            || !(0.0..=30.0).contains(&g.humanize_ms)
            || !g.humanize_velocity.is_finite()
            || !(0.0..=0.5).contains(&g.humanize_velocity))
    {
        return Err("Das Muster hat einen ungültigen Groove".into());
    }
    let clip_quellen = clip_quellen_aus(&gespeichert)?;
    let befehle = muster_befehle(None, &gespeichert, adresse);
    Ok(MusterVorbereitung {
        adresse,
        gespeichert,
        befehle,
        clip_quellen,
    })
}

/// Wie viele Spuren eine Musterdatei trägt: die längste Liste je Spur darin und
/// ihre Stimmenzahl.
fn dateibreite(m: &GespeichertesMuster) -> usize {
    [
        m.muster.len(),
        m.noten_stimmen.len(),
        m.velocity.len(),
        m.ratchet.len(),
        m.choke.len(),
        m.klaenge.len(),
        m.klang_werte.len(),
        m.preset_ids.len(),
        m.clip_pfade.len(),
        m.clip_ausschnitte.len(),
        m.stimmen_eq.len(),
        m.stimmen_isolator.len(),
        m.stimmen_filter.len(),
        m.stimmen_guete.len(),
        m.stimmen_filter_typ.len(),
        m.kanalzug.map_or(0, |k| k.breite()),
        usize::from(m.stimmen),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
}

fn muster_befehle(
    state: Option<&AppState>,
    gespeichert: &GespeichertesMuster,
    adresse: Seqadresse,
) -> Vec<AudioBefehl> {
    let mut neu = [[false; SCHRITTE]; MAX_STIMMEN];
    let mut befehle = Vec::with_capacity(if state.is_none() {
        SCHRITTE * MAX_STIMMEN + 3
    } else {
        0
    });
    let mut push = |b: SeqBefehl| {
        if state.is_none() {
            befehle.seq_an(adresse, b);
        }
    };

    // Zuerst, damit die Schritte einer fünften Stimme auf eine Maschine treffen, die
    // sie schon führt.
    if state.is_none() {
        if usize::from(gespeichert.stimmen) > crate::audio::STARTSPUREN {
            push(SeqBefehl::Spurspeicher(
                Box::new(crate::audio::Spurspeicher::roh(usize::from(
                    gespeichert.stimmen,
                ))),
                gespeichert.stimmen,
            ));
        } else {
            push(SeqBefehl::StimmenZahl(gespeichert.stimmen));
        }
    }

    // Über alle acht Stimmen — eine Datei mit nur vier Reihen ist kein
    // Fehler: `get` liefert dann `None`, und die übrigen Reihen sind aus.
    for (i, stimme) in Stimme::alle_bis(MAX_STIMMEN).enumerate() {
        let leer: Vec<bool> = Vec::new();
        let reihe = gespeichert.muster.get(i).unwrap_or(&leer);
        for (schritt, ziel) in neu[stimme.index()].iter_mut().enumerate() {
            // Eine kürzere Reihe aus einer älteren Datei ist kein Fehler —
            // die fehlenden Schritte sind einfach aus.
            let an = reihe.get(schritt).copied().unwrap_or(false);
            *ziel = an;
            push(SeqBefehl::Schritt(stimme, schritt as u8, an));
        }
    }

    if gespeichert.bpm.is_finite() {
        push(SeqBefehl::Bpm(gespeichert.bpm));
        if let Some(state) = state {
            state.seq(adresse).setze_seq_bpm(gespeichert.bpm);
        }
    }
    push(SeqBefehl::Note(gespeichert.note));
    if let Some(state) = state {
        // Eine Musterdatei schreibt den ganzen Spurstand neu, und darum bestimmt sie die
        // Spurbreite neu.
        state
            .seq(adresse)
            .setze_seq_breite(dateibreite(gespeichert));
        state.seq(adresse).setze_seq_stimmen(gespeichert.stimmen);
        state.seq(adresse).setze_alle_seq_noten(gespeichert.note);
    }
    // `gain_db` der Datei bleibt liegen: Der Hörpegel gehört dem Hörer, nicht dem Muster.

    // Und alles, was ein Muster sonst noch ausmacht.
    //
    // Nach `SeqNote`: Der setzt alle Schritte auf einen Wert, und die einzelnen
    // Tonhöhen müssen ihn überschreiben, nicht umgekehrt.
    for (schritt, note) in gespeichert.noten.iter().enumerate().take(SCHRITTE) {
        push(SeqBefehl::SchrittNote(Stimme::Bass, schritt as u8, *note));
        if let Some(state) = state {
            let _ = state
                .seq(adresse)
                .setze_seq_note(Stimme::Bass, schritt, *note);
        }
    }
    // Eine neuere Datei traegt die Bass-Reihe doppelt und setzt sie hier noch einmal
    // auf denselben Wert - das ist billiger als eine Fallunterscheidung.
    for (i, stimme) in Stimme::alle_bis(MAX_STIMMEN).enumerate() {
        let leer: Vec<u8> = Vec::new();
        let reihe = gespeichert.noten_stimmen.get(i).unwrap_or(&leer);
        for (schritt, note) in reihe.iter().enumerate().take(SCHRITTE) {
            push(SeqBefehl::SchrittNote(stimme, schritt as u8, *note));
            if let Some(state) = state {
                let _ = state.seq(adresse).setze_seq_note(stimme, schritt, *note);
            }
        }
    }
    for (schritt, gate) in gespeichert.gates.iter().enumerate().take(SCHRITTE) {
        push(SeqBefehl::SchrittGate(schritt as u8, *gate));
        if let Some(state) = state {
            let _ = state.seq(adresse).setze_seq_gate(schritt, *gate);
        }
    }
    for (i, stimme) in Stimme::alle_bis(MAX_STIMMEN).enumerate() {
        let leer: Vec<u8> = Vec::new();
        let reihe = gespeichert.velocity.get(i).unwrap_or(&leer);
        for (schritt, wert) in reihe.iter().enumerate().take(SCHRITTE) {
            push(SeqBefehl::SchrittVelocity(stimme, schritt as u8, *wert));
            if let Some(state) = state {
                let _ = state
                    .seq(adresse)
                    .setze_seq_velocity(stimme, schritt, *wert);
            }
        }
    }
    // Ratchet und Choke. Eine kürzere Reihe aus einer älteren Datei ist kein Fehler.
    for (i, stimme) in Stimme::alle_bis(MAX_STIMMEN).enumerate() {
        let leer: Vec<u8> = Vec::new();
        let reihe = gespeichert.ratchet.get(i).unwrap_or(&leer);
        for (schritt, anzahl) in reihe.iter().enumerate().take(SCHRITTE) {
            push(SeqBefehl::SchrittRatchet(stimme, schritt as u8, *anzahl));
            if let Some(state) = state {
                let _ = state
                    .seq(adresse)
                    .setze_seq_ratchet(stimme, schritt, *anzahl);
            }
        }
    }
    for (i, stimme) in Stimme::alle_bis(MAX_STIMMEN).enumerate() {
        let gruppe = gespeichert.choke.get(i).copied().unwrap_or(0);
        push(SeqBefehl::Choke(stimme, gruppe));
        if let Some(state) = state {
            state.seq(adresse).setze_seq_choke(stimme, gruppe);
        }

        // Welcher Klang auf der Spur liegt. Ein unbekannter Name wird genauso behandelt -
        // lieber die Vorgabe als ein Raten.
        let art = klang_aus(&gespeichert.klaenge, i);
        push(SeqBefehl::Klang(stimme, art));

        // Die Regler dieser Spur. Nach dem Klang, nicht davor.
        let leer_f: Vec<f32> = Vec::new();
        let werte = gespeichert.klang_werte.get(i).unwrap_or(&leer_f);
        let mut klangstand_werte = crate::audio::KlangParam::vorgaben();
        for p in crate::audio::KlangParam::ALLE {
            let w = p.kanonisch(werte.get(p.index()).copied().unwrap_or_else(|| p.vorgabe()));
            push(SeqBefehl::KlangParam(stimme, p, w));
            klangstand_werte[p.index()] = w;
        }
        // Erst wenn die vollständige Zeile gebaut ist, zieht der Spiegel Art
        // und Werte unter einem Schloss nach. Leser sehen keinen halben
        // Musterstand.
        if let Some(state) = state {
            state
                .seq(adresse)
                .setze_seq_klangstand(stimme, art, klangstand_werte);
        }
        // Und die Beschriftung darueber. Danach, weil `setze_seq_klangstand` sie
        // loescht: Wer Art und Werte von Hand setzt, hat kein Preset mehr.
        if let Some(state) = state {
            state.seq(adresse).setze_seq_preset_kennung(
                stimme,
                gespeichert.preset_ids.get(i).and_then(|p| p.as_deref()),
            );
        }

        // Der Kanalzug. Eine Datei ohne diese Reihen ist kein Fehler: Dann steht jeder
        // Regler neutral, und der Zug wird umgangen.
        let leer: Vec<f32> = Vec::new();
        let bands = gespeichert.stimmen_eq.get(i).unwrap_or(&leer);
        let iso = gespeichert.stimmen_isolator.get(i).copied().unwrap_or(true);
        for (b, band) in [dsp::Band::Tief, dsp::Band::Mitte, dsp::Band::Hoch]
            .into_iter()
            .enumerate()
        {
            let wert = bands.get(b).copied().unwrap_or(0.5);
            push(SeqBefehl::StimmeEq(
                stimme,
                band,
                dsp::knopf_zu_gain(wert, iso, dsp::MAX_BOOST_DB, dsp::MIN_EQ_DB),
            ));
        }
        // `unwrap_or_default` ist hier `Filterwahl::Sweep` — das steht so
        // am Enum und nicht zweimal.
        let typ = gespeichert
            .stimmen_filter_typ
            .get(i)
            .copied()
            .unwrap_or_default();
        push(SeqBefehl::StimmeFilterTyp(stimme, typ.into()));
        push(SeqBefehl::StimmeFilter(
            stimme,
            gespeichert.stimmen_filter.get(i).copied().unwrap_or(0.0),
            gespeichert
                .stimmen_guete
                .get(i)
                .copied()
                .unwrap_or(dsp::Q_NEUTRAL),
        ));
        // Und in den Spiegel, damit ein Geraetewechsel danach dasselbe
        // wiederherstellt und `speichere` es wiederfindet.
        let stellung: [f32; 3] = std::array::from_fn(|b| bands.get(b).copied().unwrap_or(0.5));
        let u = gespeichert.stimmen_filter.get(i).copied().unwrap_or(0.0);
        let q = gespeichert
            .stimmen_guete
            .get(i)
            .copied()
            .unwrap_or(dsp::Q_NEUTRAL);
        if let Some(state) = state {
            state.spiegle_seq_mischung(adresse, |m| {
                m.seq_stimme_eq[i] = stellung;
                m.seq_stimme_isolator[i] = iso;
                m.seq_stimme_filter[i] = u;
                m.seq_stimme_guete[i] = q;
                m.seq_stimme_filter_typ[i] = typ;
            });
        }
    }
    let rampe: crate::audio::Automation = gespeichert.automation.into();
    push(SeqBefehl::AutomationSetzen(rampe));
    if let Some(state) = state {
        state.seq(adresse).setze_seq_automation(rampe);
    }

    // Der Steuer-Pfad führt dasselbe Muster für den Statusbericht.
    if let Some(state) = state {
        state.seq(adresse).setze_seq_muster(neu);
    }
    if let Some(groove) = gespeichert.groove {
        push(SeqBefehl::Swing(groove.swing_faktor()));
        push(SeqBefehl::Humanize(
            groove.humanize_ms,
            groove.humanize_velocity,
        ));
        if let Some(state) = state {
            state.seq(adresse).setze_seq_swing(groove.swing);
            state
                .seq(adresse)
                .setze_seq_humanize(groove.humanize_ms, groove.humanize_velocity);
        }
    }
    if let Some(kanalzug) = gespeichert.kanalzug {
        if let Some(state) = state {
            state.spiegle_seq_mischung(adresse, |m| {
                let stimmen = kanalzug.mischung();
                m.seq_stimme_gain_db = stimmen.seq_stimme_gain_db;
                m.seq_stimme_eq = stimmen.seq_stimme_eq;
                m.seq_stimme_isolator = stimmen.seq_stimme_isolator;
                m.seq_stimme_filter = stimmen.seq_stimme_filter;
                m.seq_stimme_guete = stimmen.seq_stimme_guete;
                m.seq_stimme_filter_typ = stimmen.seq_stimme_filter_typ;
                m.seq_stimme_send = stimmen.seq_stimme_send;
                m.seq_fx_typ = stimmen.seq_fx_typ;
                m.seq_fx_beats = stimmen.seq_fx_beats;
                m.seq_fx_laenge = stimmen.seq_fx_laenge;
                m.seq_fx_daempfung = stimmen.seq_fx_daempfung;
                m.seq_clip_tonhoehe = stimmen.seq_clip_tonhoehe;
            });
        } else {
            befehle.extend(kanalzug.befehle(adresse, gespeichert.bpm, gespeichert.stimmen));
        }
    }

    befehle
}

/// Nimmt ein gespeichertes Muster wieder aus der Datei.
///
/// Ein Name, den es nicht gibt, ist kein Fehler — das Ergebnis ist dasselbe: Danach
/// ist er weg.
pub fn loesche(name: &str) -> Result<bool, String> {
    let name = pruefe_namen(name)?;
    aendere(&datei(), |liste| {
        let vorher = liste.len();
        liste.retain(|m| m.name != name);
        Ok(liste.len() != vorher)
    })
}

// ── Ein Muster wird eine Datei
//
// Null Zeilen im Callback. Gerechnet wird mit einer zweiten
// `Sequenzer`-Instanz hier im Steuer-Pfad.

/// Wo die gerenderten Muster liegen. Über `HADES_DATEN` umstellbar.
///
/// Ein eigener Ordner und nicht `aufnahmen/` — der ist hart gesperrt.
pub fn beat_ordner() -> PathBuf {
    crate::orte::daten().join("beats")
}

/// Wo ein Messrender liegt: `daten/proben`.
///
/// Ein Geschwister des Beat-Ordners, wie die A/B-Paare in `daten/vorschau`: Läge er darunter, läse ihn der nächste
/// Beat in die Bibliothek ein (`trage_render_ein` nimmt den Ordner samt Unterordnern).
pub fn proben_ordner() -> PathBuf {
    beat_ordner().with_file_name("proben")
}

/// Wohin ein Render schreibt: in den Beat-Ordner oder zu den Messungen.
pub(crate) fn render_ordner(probe: bool) -> PathBuf {
    if probe {
        proben_ordner()
    } else {
        beat_ordner()
    }
}

/// So viel belegen Messrender zusammen höchstens. Ein Satz Einzelspuren eines ganzen Stücks hat 2,6 GB; mit einem Gigabyte
/// fiele beim zweiten schon der erste weg, und ein Vergleich wäre unmöglich.
const PROBEN_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Sind weniger als so viele Bytes auf der Platte frei, bleibt nur der Render, der gerade fertig ist.
const PLATTE_KNAPP_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// Hält `daten/proben` klein: Die neuesten Dateien bis zusammen [`PROBEN_MAX_BYTES`] bleiben, ältere fallen weg.
///
/// Wer `probe` setzt, sagt genau das zu: Die Datei ist zum Messen da. Gibt Anzahl und Bytes des Gelöschten zurück.
pub(crate) fn begrenze_proben(seit: std::time::SystemTime) -> (usize, u64) {
    let ordner = proben_ordner();
    let knapp = crate::schnitt::exportplatz::pruefe(&ordner, PLATTE_KNAPP_BYTES).is_err();
    begrenze_proben_in(&ordner, if knapp { 0 } else { PROBEN_MAX_BYTES }, seit)
}

fn begrenze_proben_in(
    ordner: &std::path::Path,
    grenze: u64,
    seit: std::time::SystemTime,
) -> (usize, u64) {
    let Ok(inhalt) = std::fs::read_dir(ordner) else {
        return (0, 0);
    };
    // Nur Dateien, die unmittelbar hier liegen; Unterordner und Verknüpfungen gehen diese Regel nichts an.
    let mut dateien: Vec<(std::time::SystemTime, u64, PathBuf)> = inhalt
        .flatten()
        .filter_map(|e| {
            let pfad = e.path();
            let meta = std::fs::symlink_metadata(&pfad).ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((meta.modified().ok()?, meta.len(), pfad))
        })
        .collect();
    dateien.sort_by_key(|d| std::cmp::Reverse(d.0));
    let (mut summe, mut anzahl, mut frei) = (0u64, 0usize, 0u64);
    for (zeit, laenge, pfad) in dateien {
        summe = summe.saturating_add(laenge);
        if summe <= grenze || zeit >= seit {
            continue;
        }
        // Hält ein anderes Programm die Datei fest, fällt sie beim nächsten Mal.
        if std::fs::remove_file(&pfad).is_ok() {
            anzahl += 1;
            frei += laenge;
        }
    }
    (anzahl, frei)
}

/// Die Abtastrate eines gerenderten Musters.
///
/// Fest, nicht die des Geräts — dieselbe Überlegung wie beim Schnitt-Bounce:
/// Ein Render soll auf jeder Maschine dieselbe Datei ergeben, und das Gerät kann
/// zwischen zwei Läufen wechseln.
pub const BEAT_RATE: u32 = 48_000;

/// Wie viele Takte ein Render des Rasters höchstens umfasst.
///
/// Sechzehn Takte sind bei 40 BPM 96 Sekunden — genug für ein Intro.
///
/// Technisch gebunden, nicht willkürlich: Die Reservierung des Rasterexports
/// ist fest [`RENDER_ARBEIT_MAX_BYTES`], bemessen auf diese sechzehn Takte bei 40
/// BPM samt Ausklang.
pub const MAX_TAKTE: u32 = 16;

/// Wie viele es sind, wenn niemand etwas sagt.
pub const VORGABE_TAKTE: u32 = 4;

/// Wie lange nach dem letzten Schlag höchstens ausgeklungen wird.
///
/// Die Stimmen klingen nach dem Anhalten aus — sonst risse der letzte Schlag ab.
/// Zwei Sekunden sind der Deckel für den Fall, dass ein langer Clip auf einer
/// Stimme liegt: Er wird dann abgeschnitten, aber die Datei bleibt endlich.
pub(crate) const AUSKLANG_MAX_S: f64 = 2.0;

/// Der Blocktakt, in dem der Callback rechnet: 480 Frames.
///
/// Er steht hier, weil `Mixer::rendere` die Denormal-Säuberung des Sequenzers
/// einmal je Block ruft. Wer offline in einem Zug rechnet, ruft sie einmal
/// statt hundertmal.
const BLOCK: u64 = 480;

/// Wie lange die Stimmenfader Zeit bekommen, bevor der erste Schlag fällt.
///
/// Der Grund ist eine Rampe. Die vier Fader je Stimme sind `Glaetter` und
/// starten bei 1,0; ein Ziel zu setzen heisst, dorthin zu *fahren*, nicht dort zu
/// *sein* (τ = 12 ms).
const VORLAUF_S: f64 = 0.2;

/// Arbeitsraum des Musterexports. Der groesste zulaessige Auftrag (16 Takte
/// bei 40 BPM plus Ausklang) braucht knapp 38 MiB Stereo-PCM. Die restlichen
/// rund 26 MiB decken Writer und DSP-Zustand.
pub const RENDER_ARBEIT_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Die Reservierung des Musterexports beim Broker: [`RENDER_ARBEIT_MAX_BYTES`] plus der Speicher, den
/// [`clip_fuer_render`] für diesen Auftrag anlegt.
///
/// * Ein gepinnter Puffer (`clip_puffer`, der Weg des Betriebs) mit einer Rate ungleich [`BEAT_RATE`] gibt eine
///   Mono-Kopie von `⌈Frames · BEAT_RATE / Rate⌉ · 4` Byte — es sei denn, sie läge über
///   [`SEQUENZER_CLIP_PCM_BYTES_MAX`]: Dann gilt das Original, und es wird nichts kopiert. Bei gleicher Rate
///   ebenso keine Kopie.
pub fn render_bytes_spitze(auftrag: &Klangauftrag) -> u64 {
    let mut sampler_resident = 0u64;
    let mut sampler_bau_extra = 0u64;
    for (i, track) in auftrag.clip_puffer.iter().enumerate() {
        let Some(track) = track else { continue };
        if !track.ist_sampler() || track.sampler_passt_fuer_rate(BEAT_RATE) {
            continue;
        }
        if auftrag.clip_puffer[..i]
            .iter()
            .flatten()
            .any(|p| std::sync::Arc::ptr_eq(p, track))
        {
            continue;
        }
        let Ok((bytes, peak)) = track.sampler_stereo_arbeitsgrenzen(BEAT_RATE) else {
            return u64::MAX;
        };
        sampler_resident = sampler_resident.saturating_add(bytes);
        sampler_bau_extra = sampler_bau_extra.max(peak.saturating_sub(bytes));
    }
    let hoechstens = crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64;
    let mut kopien = 0u64;
    for i in 0..MAX_STIMMEN {
        if let Some(puffer) = &auftrag.clip_puffer[i] {
            if puffer.ist_sampler() {
                continue;
            }
            if puffer.abtastrate() == BEAT_RATE || puffer.abtastrate() == 0 {
                continue;
            }
            // Die Mono-Kopie auf `BEAT_RATE`: Frames mal Verhältnis, aufgerundet, vier Byte je Sample.
            let frames = (puffer.frames() as u64)
                .saturating_mul(u64::from(BEAT_RATE))
                .div_ceil(u64::from(puffer.abtastrate()));
            let bytes = frames.saturating_mul(size_of::<f32>() as u64);
            if bytes <= hoechstens {
                kopien = kopien.saturating_add(bytes);
            }
        } else if auftrag.clips[i].is_some() {
            kopien = kopien.saturating_add(2 * hoechstens);
        }
    }
    RENDER_ARBEIT_MAX_BYTES
        .saturating_add(kopien)
        .max(sampler_bau_extra)
        .saturating_add(sampler_resident)
        .saturating_add(
            (MAX_STIMMEN
                * size_of::<(crate::decode::GeteilterTrack, crate::decode::GeteilterTrack)>())
                as u64,
        )
}

/// Der Clip, wie ihn das Instrument liest: Live bekommt der Callback einen Clip, den `ws::lade_clip` im
/// Steuerpfad auf die Rate des Geräts gebracht hat ([`crate::audio::clip_fuer_geraet`]: Mono, bandbegrenzter Kern
/// der Offlinestufe) — der Sequenzer liest ihn dann auf dem Gitter. Der Offline-Render rechnet in `BEAT_RATE`, und
/// derselbe Weg gilt hier: Vor `setze_clip` kommt der Clip auf diese Rate.
///
/// Bei gleicher Rate und wo die Wandlung `None` gibt (ungültig, leer, Ergebnis über der Grenze des
/// Sequenzer-Clips) gilt das Original — Live nimmt dort ebenso das Original, Bit für Bit.
fn clip_fuer_render(
    original: &crate::decode::GeteilterTrack,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<crate::decode::GeteilterTrack, String> {
    if original.ist_sampler() {
        let clip = if original.sampler_passt_fuer_rate(BEAT_RATE) {
            std::sync::Arc::clone(original)
        } else {
            original.sampler_stereo_fuer_rate(BEAT_RATE, abbruch)?
        };
        // Liest ein Gerät die Aufnahme, gehört ihre Stimme zur Rate, in der gerechnet wird.
        return Ok(crate::audio::geraete::kokytos_gut::fuer_rate(
            original,
            clip,
            BEAT_RATE as f32,
            true,
        ));
    }
    // Nur für rohe Test-/Pfadaufträge; alle Betriebsspiegel sind vorbereitete Quellen.
    Ok(crate::audio::clip_fuer_geraet(original, BEAT_RATE)
        .map_or_else(|| std::sync::Arc::clone(original), std::sync::Arc::new))
}

/// Alles, was ein Muster zum Klingen braucht — aus dem Spiegel gelesen.
///
/// Aus dem Spiegel und nicht aus dem Callback: Der Audio-Zustand wird nicht
/// angefasst, und in den Ring geht für einen Render kein einziger Befehl.
#[derive(Debug, Clone)]
pub struct Klangauftrag {
    /// Das Bau-Tempo. Es wird später exakt in die Bibliothek getragen.
    pub bpm: f64,
    pub takte: u32,
    /// Das An/Aus-Raster, je Stimme sechzehn Schritte.
    pub muster: [[bool; SCHRITTE]; MAX_STIMMEN],
    /// Die Tonhöhe der Bass-Stimme, für alle Schritte.
    pub note: u8,
    /// Die Tonhöhe je Stimme und Schritt — sie überschreibt [`Self::note`].
    pub noten: [[u8; SCHRITTE]; MAX_STIMMEN],
    /// Die Notenlänge je Schritt, in Sechzehnteln.
    pub gates: [u8; SCHRITTE],
    /// Die Anschlagstärke je Stimme und Schritt.
    pub velocity: [[u8; SCHRITTE]; MAX_STIMMEN],
    /// Wie oft ein Schritt auslöst, je Stimme und Schritt.
    pub ratchet: [[u8; SCHRITTE]; MAX_STIMMEN],
    /// Die Choke-Gruppe je Stimme. 0 heisst: keine.
    pub choke: [u8; MAX_STIMMEN],
    /// Welcher Klang auf welcher Spur liegt.
    pub klaenge: [crate::audio::Klangart; MAX_STIMMEN],
    /// Die Regler je Spur.
    pub klang_werte: [[f32; crate::audio::KLANG_PARAM_ZAHL]; MAX_STIMMEN],
    /// Der Kanalzug je Stimme: drei fertige Bandfaktoren, Filterstellung, Guete und
    /// Art.
    ///
    /// Fertige Faktoren und keine Reglerstellungen: Die Kennlinie rechnet der
    /// Steuer-Pfad, und `rechne` ist der Steuer-Pfad.
    pub zug_eq: [[f32; 3]; MAX_STIMMEN],
    pub zug_filter: [f32; MAX_STIMMEN],
    pub zug_guete: [f32; MAX_STIMMEN],
    pub zug_typ: [crate::audio::dsp::Filterart; MAX_STIMMEN],
    /// Der Send je Stimme in das Effektpaar der Stimmen, 0…1.
    ///
    /// Der Offline-Render muss ihn hören. Er ist der zweite Ort, an dem der
    /// Sequenzer läuft, und beide müssen denselben Klang liefern — sonst gäbe es zwei
    /// Wahrheiten über dasselbe Muster.
    pub stimme_send: [f32; MAX_STIMMEN],
    /// Typ, Zeit in Beats, Fahne und Höhen des Effektpaars.
    ///
    /// Die fertige Zeit rechnet `rechne` daraus und `auftrag.bpm` —
    /// über dieselbe Funktion wie der Steuer-Pfad
    /// (`protocol::seq_fx_befehl`), damit die Datei genauso klingt wie das
    /// Instrument.
    pub fx_typ: crate::server::EffektWahl,
    pub fx_beats: f64,
    pub fx_laenge: f32,
    pub fx_daempfung: f32,
    /// Wie viele Stimmen mitlaufen, 1–64.
    pub stimmen: u8,
    /// Die Zwei-Punkt-Rampe des Musters.
    pub automation: crate::audio::Automation,
    /// Swing und Humanize.
    ///
    /// Dieselbe Instanz-Logik, kein zweiter Pfad: Der Render setzt sie
    /// über dieselben Setter wie `Mixer::befehl`, und weil
    /// `Sequenzer::starte` die Saat des Groove-Zufalls zurückstellt, ergibt
    /// derselbe Auftrag zweimal dieselbe Datei.
    pub groove: crate::server::Groove,
    /// Der Pegel des ganzen Instruments, in Dezibel.
    pub gain_db: f32,
    /// Der Pegel je Stimme, in Dezibel.
    pub stimme_gain_db: [f32; MAX_STIMMEN],
    /// Die Tonhöhe des Clips je Stimme, in Halbtönen.
    ///
    /// Der Offline-Render muss sie hören — aus demselben Grund wie den
    /// Send weiter oben: Ein gestimmtes Sample, das in der Datei wieder in
    /// seiner Originallage stünde, wäre die zweite Wahrheit über dasselbe
    /// Muster.
    pub clip_tonhoehe: [f32; MAX_STIMMEN],
    /// Die Datei je Stimme, sofern eine aufliegt.
    pub clips: [Option<PathBuf>; MAX_STIMMEN],
    /// Derselbe gepinnte Puffer, den auch der Callback liest. Der
    /// Offline-Render dekodiert produktiv keine zweite Kopie.
    pub clip_puffer: [Option<crate::decode::GeteilterTrack>; MAX_STIMMEN],
}

#[derive(Debug, Clone)]
pub struct Gerendert {
    pub pfad: PathBuf,
    /// Der Dateiname ohne Pfad — so steht er in der Bibliothek.
    pub name: String,
    pub frames: u64,
    pub dauer_s: f64,
    /// Der höchste Betrag der geschriebenen Datei.
    ///
    /// Gemeldet und nicht still normalisiert — dieselbe Regel wie beim
    /// Schnitt-Bounce.
    pub spitze: f32,
    /// Das Bau-Tempo, für den Eintrag in die Bibliothek.
    pub bpm: f64,
    /// Die Endprüfung der Datei vor ihrer Veröffentlichung.
    pub endpruefung: Option<crate::schnitt::endpruefung::Endpruefung>,
    pub familie: Option<PathBuf>,
}

/// Sammelt den Auftrag aus dem Spiegel des Steuer-Pfads.
///
/// Nicht die Kette, sondern der bearbeitete Platz — der Spiegel hält genau ein
/// Muster (`state.rs`, `seq_muster`).
pub fn auftrag_aus(state: &AppState, takte: u32) -> Result<Klangauftrag, String> {
    if takte == 0 || takte > MAX_TAKTE {
        return Err(format!("takte muss zwischen 1 und {MAX_TAKTE} liegen"));
    }
    state.in_audio_spiegel_folge(|| auftrag_aus_spiegel(state, takte))
}

/// Vollständiger akzeptierter Exportstand; Aufrufer hält die Audio-Spiegelfolge.
fn auftrag_aus_spiegel(state: &AppState, takte: u32) -> Result<Klangauftrag, String> {
    if !state.hat_audio() {
        return Err("Audio-Ausgabe läuft nicht".into());
    }
    let seq = state.seq(Seqadresse::Global);
    let m = state.seq_mischung(Seqadresse::Global);

    let mut clips: [Option<PathBuf>; MAX_STIMMEN] = [const { None }; MAX_STIMMEN];
    for (ziel, pfad) in clips.iter_mut().zip(seq.seq_clip_pfade()) {
        *ziel = pfad;
    }
    // Die Presetkennungen interessieren den Render nicht: Was klingt, steht
    // vollstaendig in `klaenge` und `klang_werte`. Der Name ist Beschriftung und
    // wuerde hier nur mitgeschleppt.
    let (klaenge, klang_werte, _presets) = seq.seq_klangstand();

    Ok(Klangauftrag {
        bpm: seq.seq_bpm(),
        takte,
        muster: seq.seq_muster(),
        note: seq.seq_note(),
        noten: seq.seq_noten_alle(),
        gates: seq.seq_gates(),
        velocity: seq.seq_velocity(),
        ratchet: seq.seq_ratchets(),
        choke: seq.seq_choke(),
        klaenge,
        klang_werte,
        // Der Kanalzug je Stimme, aus der Mischung wie der Pegel darunter. Die Kennlinie
        // wird hier gerechnet, mit denselben Grenzen wie in `SeqVoiceEq`.
        zug_eq: std::array::from_fn(|i| {
            std::array::from_fn(|b| {
                dsp::knopf_zu_gain(
                    m.seq_stimme_eq[i][b],
                    m.seq_stimme_isolator[i],
                    dsp::MAX_BOOST_DB,
                    dsp::MIN_EQ_DB,
                )
            })
        }),
        zug_filter: m.seq_stimme_filter,
        zug_guete: m.seq_stimme_guete,
        zug_typ: std::array::from_fn(|i| m.seq_stimme_filter_typ[i].into()),
        // Das Effektpaar der Stimmen, aus derselben Mischung wie der Kanalzug darueber.
        // Die Zeit rechnet `rechne` selbst, aus diesen Beats und dem Tempo des Auftrags —
        // nicht aus dem Tempo, das der Sequenzer gerade live faehrt: Ein Muster, das mit
        // 90 BPM gerendert wird, soll sein Echo bei 90 BPM haben.
        stimme_send: m.seq_stimme_send,
        fx_typ: m.seq_fx_typ,
        fx_beats: m.seq_fx_beats,
        fx_laenge: m.seq_fx_laenge,
        fx_daempfung: m.seq_fx_daempfung,
        stimmen: seq.seq_stimmen(),
        automation: seq.seq_automation(),
        groove: seq.seq_groove(),
        // Der Hörpegel geht in keine Datei.
        gain_db: 0.0,
        stimme_gain_db: m.seq_stimme_gain_db,
        clip_tonhoehe: m.seq_clip_tonhoehe,
        clips,
        clip_puffer: seq.seq_clip_tracks(),
    })
}

/// Rechnet den Auftrag zu Stereo-PCM. Gibt Puffer und Spitze zurück.
///
/// Der Klangweg ist Zeile für Zeile der des Callbacks:
/// `sequenzer.naechstes_stereo() * seq_gain` — genau das, was `Mixer::rendere` als
/// `beat_l`/`beat_r` in die Summe legt.
#[cfg(test)]
pub fn rechne(auftrag: &Klangauftrag) -> Result<(Vec<f32>, f32), String> {
    rechne_mit_abbruch(auftrag, &mut || false)
}

#[cfg(test)]
thread_local! {
    /// Nur im Test-Build, je Thread. `0`: der Rückfall, wie er ist; `1`: ohne Haltung;
    /// `2`: gehalten, aber über den Pfad gelesen.
    static RUECKFALL_MUTANT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Liest einen Clip, der nur als Pfad im Auftrag steht, unter einer Haltung. Das ist der Rückfall für einen
/// Clip, dessen gepinnter Spiegelpuffer fehlt — der Betrieb setzt `clip_puffer` aus `seq_clip_tracks()`.
///
/// Wie der Export: erst die Lease ([`Quellenhaltung::nehmen`], `FILE_SHARE_READ | FILE_SHARE_DELETE` ohne
/// Schreibfreigabe, vor dem Lesen), dann dekodiert über einen Griff auf dem Anker der Haltung
/// ([`GriffQuelle`]), nie über den Pfad — eine Quelle, ein Griff, eine Fassung.
#[cfg(test)]
fn lese_clip_gehalten(
    pfad: &std::path::Path,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<crate::decode::TrackPuffer, String> {
    use crate::ressourcen::dateifassung::Fassungsfehler;
    use crate::ressourcen::quellanker::{GriffQuelle, Quellenhaltung};

    let nicht_lesbar =
        |grund: &dyn std::fmt::Display| format!("Clip {} nicht lesbar: {grund}", pfad.display());
    let max_bytes = crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX;
    let kanonisch = std::fs::canonicalize(pfad).map_err(|e| nicht_lesbar(&e))?;
    let haltung = Quellenhaltung::nehmen(&kanonisch, soll_abbrechen).map_err(|e| match e {
        Fassungsfehler::Abgebrochen => "Musterexport abgebrochen".to_string(),
        anderes => nicht_lesbar(&anderes),
    })?;
    #[cfg(test)]
    {
        let mutant = RUECKFALL_MUTANT.with(std::cell::Cell::get);
        if mutant == 1 {
            // Die Haltung fällt vor dem Tor — fiele sie danach, sähe die Probe sie noch gehalten.
            drop(haltung);
            crate::ressourcen::haltepunkt::an_der_datei(&kanonisch);
            return crate::decode::lade_begrenzt(pfad, max_bytes).map_err(|e| nicht_lesbar(&e));
        }
        crate::ressourcen::haltepunkt::an_der_datei(&kanonisch);
        if mutant == 2 {
            // Gehalten, aber über den Pfad gelesen: zwei Fassungen, wenn die Datei dazwischen ersetzt wird.
            return crate::decode::lade_begrenzt(pfad, max_bytes).map_err(|e| nicht_lesbar(&e));
        }
    }
    let griff = GriffQuelle::neu(
        std::sync::Arc::clone(haltung.anker()),
        haltung.fassung().laenge,
    );
    crate::decode::lade_begrenzt_aus(pfad, Box::new(griff), max_bytes).map_err(|e| nicht_lesbar(&e))
}

/// Wie viele Frames `takte` Takte des Rasters bei `bpm` tragen, ohne Ausklang.
///
/// Eine Rechnung für Render und Plan: [`rechne_mit_abbruch`] rechnet genau so
/// lange, und `seqRenderPlanen` nennt dieselbe Zahl, bevor gerechnet wird. Ein Takt
/// sind sechzehn Sechzehntel; bei 128 BPM und 48 kHz genau 90 000 Frames.
pub fn raster_frames(bpm: f64, takte: u32) -> u64 {
    let spss = 60.0 * f64::from(BEAT_RATE) / (bpm * 4.0);
    let takt = spss * SCHRITTE as f64;
    (takt * f64::from(takte)).round() as u64
}

fn rechne_mit_abbruch(
    auftrag: &Klangauftrag,
    soll_abbrechen: &mut impl FnMut() -> bool,
) -> Result<(Vec<f32>, f32), String> {
    if soll_abbrechen() {
        return Err("Musterexport abgebrochen".to_string());
    }
    // Der Export braucht denselben vorhandenen Platz wie der akzeptierte Auftrag.
    // Mindestens STARTSPUREN, damit die vier gebauten Stimmen immer Platz haben.
    let mut seq = crate::audio::Sequenzer::neu_mit_spuren(
        usize::from(auftrag.stimmen).max(crate::audio::STARTSPUREN),
        BEAT_RATE as f32,
    );
    seq.setze_bpm(auftrag.bpm);
    // Zuerst: Alles Weitere wird je Stimme gesetzt, und eine Stimme, die die Maschine
    // noch nicht führt, klingt nicht.
    seq.setze_stimmen_zahl(auftrag.stimmen);

    // Erst das Raster, dann alles, was ein Muster sonst noch ausmacht — über die
    // vorhandenen Setter und nicht über `AudioBefehl`.
    for stimme in Stimme::alle_bis(MAX_STIMMEN) {
        for (schritt, an) in auftrag.muster[stimme.index()].iter().enumerate() {
            seq.setze_schritt(stimme, schritt, *an);
        }
        for (schritt, wert) in auftrag.velocity[stimme.index()].iter().enumerate() {
            seq.setze_schritt_velocity(stimme, schritt, *wert);
        }
        // Ratchet und Choke — über dieselben Setter wie im Callback, aus demselben Grund
        // wie Swing weiter unten: Der Offline-Render muss dasselbe hören, sonst klingt die
        // Datei anders als das Instrument.
        for (schritt, anzahl) in auftrag.ratchet[stimme.index()].iter().enumerate() {
            seq.setze_schritt_ratchet(stimme, schritt, *anzahl);
        }
        seq.setze_choke(stimme, auftrag.choke[stimme.index()]);
        // Der gewaehlte Klang. Ohne diese Zeile renderte „Als Beat in die Bibliothek“ mit
        // der Vorgabe statt mit dem, was man gerade hoert.
        seq.setze_klang(stimme, auftrag.klaenge[stimme.index()]);
        // Und seine Regler - nach dem Klang, aus demselben Grund wie
        // beim Laden: `setze_klang` baut den Zustand neu.
        for p in crate::audio::KlangParam::ALLE {
            seq.setze_klang_param(stimme, p, auftrag.klang_werte[stimme.index()][p.index()]);
        }
        // Der Kanalzug — ueber dieselben Setter wie im Callback, aus demselben Grund wie
        // Ratchet und Choke: Der Offline-Render muss ihn hoeren, sonst klingt die Datei
        // anders als das Instrument. Erst die Art, dann die Stellung: `Sweep::setze_art`
        // deutet die stehende Stellung neu.
        for (b, band) in [dsp::Band::Tief, dsp::Band::Mitte, dsp::Band::Hoch]
            .into_iter()
            .enumerate()
        {
            seq.setze_stimme_eq(stimme, band, auftrag.zug_eq[stimme.index()][b]);
        }
        seq.setze_stimme_filter_art(stimme, auftrag.zug_typ[stimme.index()]);
        seq.setze_stimme_filter(
            stimme,
            auftrag.zug_filter[stimme.index()],
            auftrag.zug_guete[stimme.index()],
        );
        seq.setze_stimme_gain(
            stimme,
            stimme_faktor(auftrag.stimme_gain_db[stimme.index()]),
        );
        // Der Send in das Effektpaar — aus demselben Grund wie der Kanalzug darueber: Was
        // das Instrument klingen laesst, muss auch in der Datei stehen.
        seq.setze_stimme_send(stimme, auftrag.stimme_send[stimme.index()]);
        // Die Tonhöhe des Clips — derselbe Setter, den der Callback auf
        // `SeqBefehl::ClipTonhoehe` hin ruft, also dieselbe eine Umrechnung. Vor dem
        // Auflegen der Clips weiter unten oder danach ist gleich: Die Zahl gehört der
        // Stimme, nicht dem Puffer.
        seq.setze_clip_tonhoehe(stimme, auftrag.clip_tonhoehe[stimme.index()]);
    }
    // Und das Geraet selbst, einmal: Die Zeit kommt aus derselben Funktion
    // wie im Steuer-Pfad, gerechnet mit dem Tempo dieses Auftrags.
    let (fx_typ, fx_zeit, fx_laenge, fx_daempfung) = crate::server::seq_fx_werte(
        auftrag.fx_typ,
        auftrag.fx_beats,
        auftrag.fx_laenge,
        auftrag.fx_daempfung,
        auftrag.bpm,
    );
    seq.setze_stimmen_fx(fx_typ, fx_zeit, fx_laenge, fx_daempfung);
    // Nach dem Raster und vor den Schrittnoten: `setze_bass_note` setzt alle Schritte
    // auf einen Wert, und die einzelnen müssen ihn überschreiben, nicht umgekehrt.
    seq.setze_bass_note(auftrag.note);
    for stimme in Stimme::alle_bis(MAX_STIMMEN) {
        for (schritt, note) in auftrag.noten[stimme.index()].iter().enumerate() {
            seq.setze_schritt_note(stimme, schritt, *note);
        }
    }
    for (schritt, gate) in auftrag.gates.iter().enumerate() {
        seq.setze_schritt_gate(schritt, *gate);
    }
    seq.setze_automation(auftrag.automation);
    // Swing und Humanize — über dieselben Setter wie im Callback. Die Saat stellt
    // `starte()` weiter unten zurück, also klingt derselbe Auftrag zweimal gleich.
    seq.setze_swing(auftrag.groove.swing_faktor());
    seq.setze_humanize(auftrag.groove.humanize_ms, auftrag.groove.humanize_velocity);

    // Produktiv kommen die gepinnten Spiegelpuffer aus dem Steuerpfad. Das ist kein
    // Zugriff auf den Callback-Zustand: Derselbe Arc liegt hier bereits fuer den
    // Geraeteneuaufbau.
    let mut sampler_kopien: Vec<(crate::decode::GeteilterTrack, crate::decode::GeteilterTrack)> =
        Vec::with_capacity(MAX_STIMMEN);
    for (i, pfad) in auftrag.clips.iter().enumerate() {
        if soll_abbrechen() {
            return Err("Musterexport abgebrochen".to_string());
        }
        let stimme = Stimme::von_index(i);
        if let Some(puffer) = &auftrag.clip_puffer[i] {
            let vorbereitet = if let Some((_, fertig)) = sampler_kopien
                .iter()
                .find(|(basis, _)| std::sync::Arc::ptr_eq(basis, puffer))
            {
                std::sync::Arc::clone(fertig)
            } else {
                let fertig = clip_fuer_render(puffer, soll_abbrechen)?;
                sampler_kopien.push((
                    std::sync::Arc::clone(puffer),
                    std::sync::Arc::clone(&fertig),
                ));
                fertig
            };
            let _ = seq.setze_clip(stimme, Some(vorbereitet));
            continue;
        }
        let Some(pfad) = pfad else { continue };
        #[cfg(not(test))]
        return Err(format!(
            "Legacy-Sample {} wurde nicht vor der Renderadmission vorbereitet",
            pfad.display()
        ));
        #[cfg(test)]
        {
            let puffer = lese_clip_gehalten(pfad, &mut *soll_abbrechen)?;
            let _ = seq.setze_clip(
                stimme,
                Some(clip_fuer_render(
                    &std::sync::Arc::new(puffer),
                    soll_abbrechen,
                )?),
            );
        }
    }
    if soll_abbrechen() {
        return Err("Musterexport abgebrochen".to_string());
    }

    // Der Pegel des Instruments — als Faktor, konstant. Im Callback ist es
    // ein `Glaetter`, der auf seinem Ziel steht und deshalb Frame für Frame
    // denselben Wert liefert.
    let gain = crate::audio::dsp::db_zu_linear(auftrag.gain_db);

    // Der Vorlauf: Fader rampen lassen, ohne dass etwas auslöst.
    let vorlauf = (VORLAUF_S * f64::from(BEAT_RATE)) as u64;
    for _ in 0..vorlauf {
        let _ = seq.naechstes_stereo();
    }

    // Dieselbe Rechnung, mit der der Plan die Länge vor dem Render nennt.
    let nutz = raster_frames(auftrag.bpm, auftrag.takte);
    let ausklang_max = (AUSKLANG_MAX_S * f64::from(BEAT_RATE)) as u64;

    let samples_max = nutz
        .checked_add(ausklang_max)
        .ok_or_else(|| "Musterexport ist zu lang".to_string())?
        .checked_mul(2)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| "Musterexport ist zu lang".to_string())?;
    let bytes_max = (samples_max as u64)
        .checked_mul(std::mem::size_of::<f32>() as u64)
        .ok_or_else(|| "Musterexport ist zu gross".to_string())?;
    if bytes_max > RENDER_ARBEIT_MAX_BYTES {
        return Err(format!(
            "Musterexport braucht {:.1} MiB und ueberschreitet das Limit von 64 MiB",
            bytes_max as f64 / 1_048_576.0
        ));
    }
    let mut pcm: Vec<f32> = Vec::new();
    pcm.try_reserve_exact(samples_max)
        .map_err(|_| "Nicht genug Arbeitsspeicher fuer den Musterexport".to_string())?;
    let mut spitze = 0.0f32;
    // Verschachtelt links, rechts; die Spitze ist die der lauteren Seite.
    let schiebe = |pcm: &mut Vec<f32>, spitze: &mut f32, (links, rechts): (f32, f32)| {
        pcm.push(links * gain);
        pcm.push(rechts * gain);
        let betrag = (links * gain).abs().max((rechts * gain).abs());
        if betrag > *spitze {
            *spitze = betrag;
        }
    };

    seq.starte();
    for i in 0..nutz {
        if i.is_multiple_of(BLOCK) {
            if soll_abbrechen() {
                return Err("Musterexport abgebrochen".to_string());
            }
            seq.saeubere();
        }
        schiebe(&mut pcm, &mut spitze, seq.naechstes_stereo());
    }

    // Ausklingen: anhalten, dann weiterlaufen lassen, bis nichts mehr zu
    // rechnen ist — höchstens aber zwei Sekunden.
    seq.halte_an();
    for i in 0..ausklang_max {
        if seq.ruht() {
            break;
        }
        if (nutz + i).is_multiple_of(BLOCK) {
            if soll_abbrechen() {
                return Err("Musterexport abgebrochen".to_string());
            }
            seq.saeubere();
        }
        schiebe(&mut pcm, &mut spitze, seq.naechstes_stereo());
    }

    Ok((pcm, spitze))
}

/// Wohin und wie ein Beat geschrieben wird.
pub struct Ausgabe<'a> {
    pub ordner: &'a std::path::Path,
    pub wunsch: Option<&'a str>,
    pub ueberschreiben: bool,
    pub familie: bool,
    pub ziel_spitze_dbfs: Option<f32>,
}

/// Rechnet und schreibt eine WAV. Gibt zurück, was danach auf der Platte liegt.
///
/// Geschrieben wird mit [`crate::aufnahme::WavSchreiber`] — einem WAV-Kopf im
/// Projekt, nicht zweien.
pub fn nach_wav_mit_abbruch(
    auftrag: &Klangauftrag,
    ausgabe: &Ausgabe,
    soll_abbrechen: &mut impl FnMut() -> bool,
    bereinigung_melden: impl Fn(&std::path::Path, &std::io::Error),
) -> Result<Gerendert, String> {
    let &Ausgabe {
        ordner,
        wunsch,
        ueberschreiben,
        familie,
        ziel_spitze_dbfs,
    } = ausgabe;
    let name = beat_name_in(wunsch, ordner);
    let ziel = ordner.join(format!("{name}.wav"));
    let mut ziele = vec![ziel.clone()];
    if familie {
        ziele.push(crate::schnitt::exportfamilie::manifest_pfad(&ziel));
    }
    crate::schnitt::ExportDateien::mit_ersatz(ueberschreiben)
        .pruefe_ziele_vorab(&ziele)
        .map_err(|e| e.to_string())?;

    let (mut pcm, spitze) = rechne_mit_abbruch(auftrag, soll_abbrechen)?;
    let spitze = match ausgabespitze(ziel_spitze_dbfs, spitze) {
        None => spitze,
        ziel => normalisiere_spitze(&mut pcm, ziel, &mut *soll_abbrechen)?,
    };
    if familie {
        std::fs::create_dir_all(ordner).map_err(|e| e.to_string())?;
        return exportfamilie::schreibe(
            &ziel,
            &pcm,
            spitze,
            auftrag.bpm,
            ueberschreiben,
            soll_abbrechen,
            bereinigung_melden,
        );
    }
    schreibe_beat_mit_abschluss_in(
        ordner,
        &name,
        &pcm,
        spitze,
        auftrag.bpm,
        ueberschreiben,
        soll_abbrechen,
        bereinigung_melden,
        |_| Ok(()),
    )
}

/// Die Spitze, auf die ein Beat gebracht wird: die gewählte, sonst keine. Nur was über 0 dBFS hinausginge und beim
/// Abspielen abgeschnitten würde, wird auf −1 dBFS gesenkt. Angehoben wird nie.
pub(crate) fn ausgabespitze(gewaehlt: Option<f32>, spitze: f32) -> Option<f32> {
    gewaehlt.or((spitze > 1.0).then_some(-1.0))
}

/// Explizite Sample-Spitze; keine stille Normalisierung und kein
/// LUFS-/True-Peak-Master. Der Faktor wird nur auf den erzeugten Beat angewandt —
/// Länge, Ausklang und Dynamik bleiben, wie sie sind.
pub fn normalisiere_spitze(
    pcm: &mut [f32],
    ziel: Option<f32>,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<f32, String> {
    let mut spitze = 0.0f32;
    for block in pcm.chunks(8192) {
        if abbruch() {
            return Err("Render abgebrochen".into());
        }
        for wert in block {
            if !wert.is_finite() {
                return Err("Render enthält einen ungültigen Audiowert".into());
            }
            spitze = spitze.max(wert.abs());
        }
    }
    let Some(ziel) = ziel else { return Ok(spitze) };
    if !ziel.is_finite() || !(-24.0..=0.0).contains(&ziel) {
        return Err("Zielspitze muss zwischen -24 und 0 dBFS liegen".into());
    }
    if spitze == 0.0 {
        return Ok(0.0);
    }
    let faktor = f64::from(crate::audio::dsp::db_zu_linear(ziel)) / f64::from(spitze);
    let mut ergebnis = 0.0f32;
    for block in pcm.chunks_mut(8192) {
        if abbruch() {
            return Err("Render abgebrochen".into());
        }
        for wert in block {
            *wert = (f64::from(*wert) * faktor) as f32;
            ergebnis = ergebnis.max(wert.abs());
        }
    }
    Ok(ergebnis)
}

/// Der Dateiname eines Beats, ohne Endung: der Wunsch oder ein freier Zeitstempelname.
///
/// Alle Beatwege, das Raster ([`nach_wav_mit_abbruch`]) und ein Projekt des Studios, wählen im
/// tatsächlichen Zielordner. Für einen ausdrücklichen Wunsch gelten die Regeln für Konflikt
/// und Ersatz.
pub(crate) fn beat_name_in(wunsch: Option<&str>, ordner: &std::path::Path) -> String {
    if let Some(wunsch) = wunsch.map(str::trim).filter(|w| !w.is_empty()) {
        return crate::schnitt::sicherer_name(wunsch);
    }
    let zeit = crate::logdatei::zeitstempel_kompakt();
    #[cfg(test)]
    let zeit = BEAT_TESTZEIT
        .with(|z| z.get().map(str::to_owned))
        .unwrap_or(zeit);
    let basis = format!("beat-{zeit}");
    let mut name = basis.clone();
    let mut nummer = 2u64;
    // Auch ein Stemsatz belegt seinen Namen, obwohl er keine <name>.wav hat. Verwaiste
    // Familienmanifeste allein bleiben unberücksichtigt.
    while [
        ".wav",
        "-referenz.wav",
        ".stems.json",
        ".stems.projekt.json",
    ]
    .iter()
    .any(|suffix| ordner.join(format!("{name}{suffix}")).exists())
    {
        name = format!("{basis}-{nummer}");
        nummer += 1;
    }
    name
}

#[cfg(test)]
thread_local! {
    // Nur der jeweilige Testthread hält die Uhr an; keine globale Umgebungsänderung.
    pub(crate) static BEAT_TESTZEIT: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// Schreibt fertiges Stereo-PCM (48 kHz, verschachtelt) als Beat in [`beat_ordner`]
/// — der eine Schreibweg für beide Renderwege.
pub fn schreibe_beat(
    name: &str,
    pcm: &[f32],
    spitze: f32,
    bpm: f64,
    ueberschreiben: bool,
    soll_abbrechen: &mut impl FnMut() -> bool,
    bereinigung_melden: impl Fn(&std::path::Path, &std::io::Error),
) -> Result<Gerendert, String> {
    schreibe_beat_mit_abschluss(
        name,
        pcm,
        spitze,
        bpm,
        ueberschreiben,
        soll_abbrechen,
        bereinigung_melden,
        |_| Ok(()),
    )
}

/// Zusatzmetadaten gehören in die temporäre Datei, bevor der gemeinsame
/// Schreibweg sie veröffentlicht. Der Rasterweg benutzt einen leeren Abschluss.
#[allow(clippy::too_many_arguments)] // Derselbe Schreibvertrag plus Abschluss der eigenen Tempdatei.
pub(crate) fn schreibe_beat_mit_abschluss(
    name: &str,
    pcm: &[f32],
    spitze: f32,
    bpm: f64,
    ueberschreiben: bool,
    soll_abbrechen: &mut impl FnMut() -> bool,
    bereinigung_melden: impl Fn(&std::path::Path, &std::io::Error),
    abschliessen: impl FnOnce(&std::path::Path) -> Result<(), String>,
) -> Result<Gerendert, String> {
    let ordner = beat_ordner();
    schreibe_beat_mit_abschluss_in(
        &ordner,
        name,
        pcm,
        spitze,
        bpm,
        ueberschreiben,
        soll_abbrechen,
        bereinigung_melden,
        abschliessen,
    )
}

/// Derselbe produktive Schreibweg mit explizitem Ordner für hermetische Kontrollen.
#[allow(clippy::too_many_arguments)]
pub(crate) fn schreibe_beat_mit_abschluss_in(
    ordner: &std::path::Path,
    name: &str,
    pcm: &[f32],
    spitze: f32,
    bpm: f64,
    ueberschreiben: bool,
    soll_abbrechen: &mut impl FnMut() -> bool,
    bereinigung_melden: impl Fn(&std::path::Path, &std::io::Error),
    abschliessen: impl FnOnce(&std::path::Path) -> Result<(), String>,
) -> Result<Gerendert, String> {
    let frames = (pcm.len() / 2) as u64;
    std::fs::create_dir_all(ordner)
        .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", ordner.display()))?;
    let datei = format!("{name}.wav");
    let pfad = ordner.join(&datei);

    // Ersetzend geschrieben, nicht an Ort und Stelle. Die Datei entsteht als Temp-Datei neben
    // dem Ziel und ersetzt es bei ausdrücklichem Ersatz per rename.
    let pruefung = crate::ressourcen::schreibweg::schreiben_mit_wahl_mit_abbruch(
        &pfad,
        ueberschreiben,
        soll_abbrechen,
        |temp, soll_abbrechen| {
            let mut schreiber = crate::aufnahme::WavSchreiber::neu(temp, BEAT_RATE, 2)
                .map_err(|e| format!("{} nicht schreibbar: {e}", pfad.display()))?;
            for block in pcm.chunks(32 * 1024) {
                if soll_abbrechen() {
                    return Err("Musterexport abgebrochen".to_string());
                }
                schreiber
                    .schreibe(block)
                    .map_err(|e| format!("Schreiben fehlgeschlagen: {e}"))?;
            }
            schreiber
                .sichere()
                .map_err(|e| format!("Sichern fehlgeschlagen: {e}"))?;
            drop(schreiber);
            abschliessen(temp)?;
            // Dieselbe Endprüfung wie der Schnittexport, vor der Veröffentlichung: Eine defekte
            // oder gekürzte Datei wird kein erfolgreicher Beat.
            endpruefung_vor_veroeffentlichung(temp, &pfad, frames, soll_abbrechen)
        },
        |e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                format!(
                    "Exportziel existiert bereits: {}; zum bewussten Ersetzen ueberschreiben=true setzen",
                    pfad.display()
                )
            } else {
                format!("{} nicht schreibbar: {e}", pfad.display())
            }
        },
        || "Musterexport abgebrochen".to_string(),
        bereinigung_melden,
    )?;

    // Kein `canonicalize`. Es liefert unter Windows die Verbatim-Form
    // (`\\?\C:\...`), und die Bibliothek kennt einen Track an seinem vereinheitlichten
    // Pfad (`bibliothek::vereinheitliche`).
    Ok(Gerendert {
        pfad,
        name: datei,
        frames,
        dauer_s: frames as f64 / f64::from(BEAT_RATE),
        spitze,
        bpm,
        endpruefung: Some(pruefung),
        familie: None,
    })
}

/// Die strenge Endprüfung einer eigenen Beat-Tempdatei: vollständig dekodiert, genau `frames`
/// Frames bei [`BEAT_RATE`], Stereo. Der Abbruch bleibt ein Abbruch.
pub(crate) fn endpruefung_vor_veroeffentlichung(
    temp: &std::path::Path,
    ziel: &std::path::Path,
    frames: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<crate::schnitt::endpruefung::Endpruefung, String> {
    endpruefung_vor_veroeffentlichung_in_rate(temp, ziel, frames, BEAT_RATE, soll_abbrechen)
}

/// Dieselbe Endprüfung für eine Stereodatei in beliebiger Rate: die Übergabedatei des Deck-Transfers und die in
/// Geräterate gewandelte Datei des Deckplans liegen in der Rate des Geräts, nicht in [`BEAT_RATE`] — mit der
/// Beat-Rate geprüft, würde jede 44,1-kHz-Übergabe abgewiesen. Genau `frames` Frames bei `rate`; der Abbruch
/// bleibt ein Abbruch.
pub(crate) fn endpruefung_vor_veroeffentlichung_in_rate(
    temp: &std::path::Path,
    ziel: &std::path::Path,
    frames: u64,
    rate: u32,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<crate::schnitt::endpruefung::Endpruefung, String> {
    let pruefung = crate::schnitt::endpruefung::pruefe(temp, ziel, soll_abbrechen);
    if soll_abbrechen() {
        return Err("Musterexport abgebrochen".to_string());
    }
    let pruefung = pruefung?;
    pruefung.erwartet(frames as f64 / f64::from(rate), rate, 2)?;
    Ok(pruefung)
}

mod exportfamilie;

#[cfg(test)]
mod tests {

    #[test]
    fn beat_vorgabename_zaehlt_belegte_ziele_hoch() {
        let ordner = crate::testordner::Testordner::neu("beat-vorgabename");
        BEAT_TESTZEIT.with(|z| z.set(Some("20261026-123456")));
        let basis = "beat-20261026-123456";
        assert_eq!(beat_name_in(None, &ordner), basis);
        // Ein verwaistes Manifest sperrt weiterhin keinen neuen Master.
        std::fs::write(ordner.join(format!("{basis}.wav.familie.json")), b"alt").unwrap();
        assert_eq!(beat_name_in(Some("  "), &ordner), basis);
        std::fs::write(ordner.join(format!("{basis}.wav")), b"erster Beat").unwrap();
        assert_eq!(beat_name_in(None, &ordner), format!("{basis}-2"));
        // Stemsatz und belegter Ordner zählen ebenso; eine freie Lücke wird genutzt.
        std::fs::write(ordner.join(format!("{basis}-2.stems.json")), b"Stems").unwrap();
        std::fs::create_dir(ordner.join(format!("{basis}-3.wav"))).unwrap();
        std::fs::write(ordner.join(format!("{basis}-5.wav")), b"fuenfter Beat").unwrap();
        assert_eq!(beat_name_in(None, &ordner), format!("{basis}-4"));
        assert_eq!(
            std::fs::read(ordner.join(format!("{basis}.wav"))).unwrap(),
            b"erster Beat"
        );
        BEAT_TESTZEIT.with(|z| z.set(None));
    }

    #[test]
    fn beat_wunschname_bleibt_bei_belegtem_ziel_unveraendert() {
        let ordner = crate::testordner::Testordner::neu("beat-wunschname");
        std::fs::write(ordner.join("Mein_Beat.wav"), b"behalten").unwrap();
        assert_eq!(beat_name_in(Some("  Mein Beat  "), &ordner), "Mein_Beat");
        assert_eq!(beat_name_in(Some("../Mein Beat"), &ordner), "Mein_Beat");
        assert_eq!(
            std::fs::read(ordner.join("Mein_Beat.wav")).unwrap(),
            b"behalten"
        );
    }

    /// Messrender halten sich selbst klein: Die neuesten bis zur Grenze bleiben, ältere fallen. Der Render, der gerade
    /// fertig ist, bleibt auch über der Grenze, und Unterordner gehen die Regel nichts an.
    #[test]
    fn messrender_bleiben_bis_zur_grenze_und_der_laufende_immer() {
        use std::time::{Duration, SystemTime};
        let ordner = crate::testordner::Testordner::neu("proben-grenze");
        let beginn = SystemTime::now() - Duration::from_secs(3600);
        for (minute, name) in ["a.wav", "b.wav", "c.wav", "d.wav"].iter().enumerate() {
            let pfad = ordner.join(name);
            std::fs::write(&pfad, [0u8; 100]).unwrap();
            let datei = std::fs::File::options().write(true).open(&pfad).unwrap();
            datei
                .set_modified(beginn + Duration::from_secs(60 * minute as u64))
                .unwrap();
        }
        std::fs::create_dir(ordner.join("eigenes")).unwrap();
        std::fs::write(ordner.join("eigenes/x.wav"), [0u8; 500]).unwrap();
        let da = || {
            let mut namen: Vec<String> = std::fs::read_dir(ordner.pfad())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            namen.sort();
            namen
        };
        let jetzt = SystemTime::now();
        assert_eq!(begrenze_proben_in(&ordner, 250, jetzt), (2, 200));
        assert_eq!(da(), ["c.wav", "d.wav", "eigenes"]);
        assert_eq!(begrenze_proben_in(&ordner, 250, jetzt), (0, 0));
        let seit = beginn + Duration::from_secs(180);
        assert_eq!(begrenze_proben_in(&ordner, 50, seit), (1, 100));
        assert_eq!(da(), ["d.wav", "eigenes"]);
        assert!(ordner.join("eigenes/x.wav").is_file());
        assert_eq!(
            begrenze_proben_in(&ordner.join("fehlt"), 0, jetzt),
            (0, 0),
            "ohne Ordner ist nichts zu tun"
        );
    }

    /// Unter dem Beat-Ordner läse der nächste Beat die Messungen in die Bibliothek ein.
    #[test]
    fn messrender_liegen_neben_dem_beat_ordner() {
        assert_eq!(render_ordner(false), beat_ordner());
        assert_eq!(render_ordner(true), proben_ordner());
        assert_eq!(proben_ordner().parent(), beat_ordner().parent());
        assert_ne!(proben_ordner(), beat_ordner());
    }

    /// Die Fuellung setzt genau jeden n-ten Schritt.
    ///
    /// Mit Kontrolle in beide Richtungen: Ein Test, der nur zaehlt, wie
    /// viele Schritte an sind, bestuende auch bei den falschen.
    #[test]
    fn fuellung_setzt_jeden_nten_schritt() {
        // Vier auf den Boden.
        let vier = fuellung(4, 0);
        assert_eq!(
            vier.iter().filter(|x| **x).count(),
            4,
            "bei 16 Schritten und jedem vierten sind es vier"
        );
        for (i, an) in vier.iter().enumerate() {
            assert_eq!(*an, i % 4 == 0, "Schritt {i} steht falsch");
        }

        // Die Snare auf 5 und 13 - also Versatz 4, jeder achte.
        let snare = fuellung(8, 4);
        assert!(snare[4] && snare[12], "Versatz 4, jeder achte: 5 und 13");
        assert!(!snare[0] && !snare[8], "und NICHT auf 1 und 9");
        assert_eq!(snare.iter().filter(|x| **x).count(), 2);

        // Jeder Schritt.
        assert_eq!(fuellung(1, 0).iter().filter(|x| **x).count(), SCHRITTE);

        // Groesser als die Reihe: genau einer, naemlich der Versatz.
        let einer = fuellung(99, 3);
        assert_eq!(einer.iter().filter(|x| **x).count(), 1);
        assert!(einer[3]);

        // Null ergibt nichts - eine Fuellung mit Abstand null waere eine
        // Endlosschleife. Ohne diesen Fall haengt der Test statt zu fallen.
        assert_eq!(fuellung(0, 0).iter().filter(|x| **x).count(), 0);

        // Ein Versatz jenseits der Reihe faellt zurueck, statt nichts zu tun.
        let ueber = fuellung(4, SCHRITTE as u8 + 2);
        assert!(ueber[2], "Versatz 18 ist Versatz 2");
    }

    use super::*;

    /// Ein gespeichertes Muster behält, was es ausmacht.
    ///
    /// Verschiedene Tonhöhen, Notenlängen, Anschlagstärken und eine Rampe kommen beim
    /// Laden zurück, kein flaches Gitter.
    #[test]
    fn ein_gespeichertes_muster_behaelt_toene_laengen_und_rampe() {
        let m = GespeichertesMuster {
            id: "m1".to_string(),
            name: "Prüfmuster".to_string(),
            bpm: 128.0,
            note: 36,
            gain_db: -3.0,
            muster: vec![vec![true, false, true, false]],
            clip_pfade: Vec::new(),
            clip_ausschnitte: Vec::new(),
            // Absichtlich verschiedene Werte je Schritt. Gegen einen
            // einheitlichen Wert zu prüfen bestünde auch dann, wenn nur der
            // erste geschrieben und für alle gelesen würde.
            noten: vec![36, 40, 43, 48],
            noten_stimmen: Vec::new(),
            gates: vec![1, 4, 8, 16],
            velocity: vec![vec![100, 20, 127, 1]],
            // Wieder verschiedene Werte: Ein Muster aus lauter Einsen bestuende auch dann,
            // wenn das Feld gar nicht geschrieben wuerde.
            ratchet: vec![vec![1, 3, 2, 4]],
            choke: vec![0, 1, 1, 0],
            klaenge: Vec::new(),
            klang_werte: Vec::new(),
            preset_ids: Vec::new(),
            stimmen: crate::audio::VORGABE_STIMMEN as u8,
            automation: crate::server::AutomationBericht {
                an: true,
                ziel: crate::server::AutoZielWahl::Lautstaerke,
                von: 0.25,
                bis: 0.75,
                start: 2,
                laenge: 8,
            },
            stimmen_eq: Vec::new(),
            stimmen_isolator: Vec::new(),
            stimmen_filter: Vec::new(),
            stimmen_guete: Vec::new(),
            stimmen_filter_typ: Vec::new(),

            kanalzug: None,
            groove: None,
        };

        let text = serde_json::to_string(&m).expect("lässt sich schreiben");
        let zurueck: GespeichertesMuster =
            serde_json::from_str(&text).expect("lässt sich wieder lesen");

        assert_eq!(
            zurueck.noten,
            vec![36, 40, 43, 48],
            "die Tonhöhen je Schritt"
        );
        assert_eq!(zurueck.gates, vec![1, 4, 8, 16], "die Notenlängen");
        assert_eq!(
            zurueck.velocity,
            vec![vec![100, 20, 127, 1]],
            "die Anschlagstärken"
        );
        assert!(zurueck.automation.an, "die Rampe war eingeschaltet");
        assert_eq!(zurueck.automation.start, 2);
        assert_eq!(zurueck.automation.laenge, 8);
        assert!((zurueck.automation.von - 0.25).abs() < 1e-6);
        assert!((zurueck.automation.bis - 0.75).abs() < 1e-6);
        assert_eq!(
            zurueck.automation.ziel,
            crate::server::AutoZielWahl::Lautstaerke,
            "und ihr Ziel"
        );
    }

    /// Eine Musterdatei mit vier Reihen laedt weiter.
    #[test]
    fn alte_musterdatei_mit_vier_stimmen_laedt() {
        let alt = r#"{
            "id": "m4", "name": "vier", "bpm": 128.0, "note": 36,
            "gainDb": 0.0,
            "muster": [
                [true, false, false, false],
                [false, false, false, false],
                [false, true, false, true],
                [false, false, false, false]
            ],
            "velocity": [[100, 100], [100, 100], [100, 100], [100, 100]],
            "choke": [0, 0, 0, 0]
        }"#;
        let m: GespeichertesMuster =
            serde_json::from_str(alt).expect("eine Vierer-Datei darf nicht verworfen werden");

        assert_eq!(
            m.stimmen,
            crate::audio::VORGABE_STIMMEN as u8,
            "ohne das Feld gelten vier Stimmen"
        );
        assert_eq!(m.muster.len(), 4, "vier Reihen bleiben vier Reihen");
        assert!(m.muster[0][0], "und ihr Inhalt kommt unveraendert an");
        assert!(m.muster[2][1]);

        // Die Kontrolle: Eine Datei MIT dem Feld liest die Zahl auch.
        let neu = r#"{
            "id": "m8", "name": "acht", "bpm": 128.0, "note": 36,
            "gainDb": 0.0, "muster": [[true]], "stimmen": 6
        }"#;
        let n: GespeichertesMuster =
            serde_json::from_str(neu).expect("eine neue Datei muss ebenso lesbar sein");
        assert_eq!(n.stimmen, 6, "steht die Zahl da, gilt sie");
    }

    /// Die Klangwahl ueberlebt den Weg durch die Datei.
    #[test]
    fn ein_gespeichertes_muster_behaelt_die_klangwahl() {
        let mit = r#"{
            "id": "mk", "name": "klang", "bpm": 128.0, "note": 36,
            "gainDb": 0.0, "muster": [[true]],
            "klaenge": ["kick", "snare", "hihat", "bass", "kick"]
        }"#;
        let m: GespeichertesMuster = serde_json::from_str(mit).expect("lesbar");
        assert_eq!(m.klaenge.len(), 5);
        assert_eq!(m.klaenge[4], "kick", "die Kick auf Spur 5 kam nicht an");

        // Und zurueck durch `serde`.
        let text = serde_json::to_string(&m).expect("schreibbar");
        assert!(
            text.contains("klaenge"),
            "serde schreibt das Feld gar nicht: {text}"
        );
        let zurueck: GespeichertesMuster = serde_json::from_str(&text).expect("wieder lesbar");
        assert_eq!(zurueck.klaenge, m.klaenge);

        let ohne = r#"{
            "id": "ma", "name": "alt", "bpm": 128.0, "note": 36,
            "gainDb": 0.0, "muster": [[true]]
        }"#;
        let a: GespeichertesMuster = serde_json::from_str(ohne).expect("auch lesbar");
        assert!(a.klaenge.is_empty(), "leer heisst: es gilt die Vorgabe");
    }

    /// Die Regler des Klangs überleben den Weg durch die Datei.
    #[test]
    fn ein_gespeichertes_muster_behaelt_die_regler() {
        let mit = r#"{
            "id": "mr", "name": "regler", "bpm": 128.0, "note": 36,
            "gainDb": 0.0, "muster": [[true]],
            "klaenge": ["acid"],
            "klangWerte": [[0.35, 0.0, 6.5, 0.1, 7.5]]
        }"#;
        let m: GespeichertesMuster = serde_json::from_str(mit).expect("lesbar");
        assert_eq!(m.klang_werte.len(), 1);
        assert!(
            (m.klang_werte[0][4] - 7.5).abs() < 1e-6,
            "die Guete kam nicht an"
        );

        // Hin und zurueck durch serde.
        let text = serde_json::to_string(&m).expect("schreibbar");
        // Auf dem Draht heisst es `klangWerte`: Die Struktur traegt `rename_all =
        // camelCase`.
        assert!(text.contains("klangWerte"), "serde schreibt das Feld nicht");
        let zurueck: GespeichertesMuster = serde_json::from_str(&text).expect("wieder lesbar");
        assert_eq!(zurueck.klang_werte, m.klang_werte);

        let ohne = r#"{
            "id": "ma", "name": "alt", "bpm": 128.0, "note": 36,
            "gainDb": 0.0, "muster": [[true]]
        }"#;
        let a: GespeichertesMuster = serde_json::from_str(ohne).expect("auch lesbar");
        assert!(a.klang_werte.is_empty(), "leer heisst: es gilt die Vorgabe");
    }

    /// Und was aus einer leeren oder schiefen Angabe wird.
    #[test]
    fn eine_fehlende_klangangabe_ist_die_vorgabe() {
        let leer: Vec<String> = Vec::new();
        for i in 0..crate::audio::MAX_STIMMEN {
            assert_eq!(
                klang_aus(&leer, i),
                crate::audio::Klangart::vorgabe(i),
                "Spur {i} ohne Angabe"
            );
        }
        // Nicht `Stumm`: Ein `unwrap_or(Stumm)` haette hier die vier
        // gebauten Klaenge verstummen lassen — genau der Datenverlust, den
        // eine Vorgabe verhindern soll.
        assert_eq!(klang_aus(&leer, 0), crate::audio::Klangart::Kick);

        // Ein unbekannter Name faellt genauso zurueck.
        let schief = vec!["unbekannt!".to_string(), "".to_string()];
        assert_eq!(klang_aus(&schief, 0), crate::audio::Klangart::Kick);
        assert_eq!(klang_aus(&schief, 1), crate::audio::Klangart::Snare);

        // Und die Kontrolle: Steht ein gueltiger Name da, gilt er.
        let gut = vec!["bass".to_string()];
        assert_eq!(klang_aus(&gut, 0), crate::audio::Klangart::Bass);
    }

    /// Der Offline-Render hoert den gewaehlten Klang.
    ///
    /// Eine Spur klingt, weil man ihr ein Instrument gegeben hat - nicht, weil eine
    /// Datei auf ihr liegt. Gemessen wird am Offline-Render, also an dem, was "Als Beat
    /// in die Bibliothek" schreibt; ein Klang, den nur der Callback kennt, waere in der
    /// Datei nicht zu hoeren.
    #[test]
    fn offline_render_hoert_den_gewaehlten_klang() {
        // Spur 5 ist von Haus aus stumm - ohne Klangwahl und ohne Clip schweigt sie.
        let mut auftrag = kick_auftrag(1, 128.0);
        auftrag.muster = [[false; SCHRITTE]; MAX_STIMMEN];
        auftrag.muster[4][0] = true;
        auftrag.stimmen = 5;

        // Die Kontrolle zuerst. Ohne sie belegte eine Spitze ueber null
        // nur, dass irgendetwas klingt - nicht, dass die Klangwahl es tut.
        let (_, ohne) = rechne(&auftrag).expect("der Render laeuft");
        assert!(
            ohne < 0.001,
            "eine stumme Spur ohne Clip muss still sein, gemessen {ohne}"
        );

        // Und jetzt mit einem gewaehlten Klang - keine Datei im Spiel.
        auftrag.klaenge[4] = crate::audio::Klangart::Kick;
        let (_, mit) = rechne(&auftrag).expect("der Render laeuft");
        // 0,02: Ein einzelner gebauter Kick-Anschlag kommt auf 0,077.
        assert!(
            mit > 0.02,
            "die gewaehlte Kick auf Spur 5 klingt nicht, gemessen {mit}"
        );
    }

    /// Der Offline-Render hoert eine fuenfte Stimme mit Clip.
    ///
    /// Die Kontrolle steht zuerst: Derselbe Auftrag mit nur vier
    /// Stimmen muss still bleiben. Ohne sie belegte eine Zahl ueber null
    /// nur, dass irgendetwas klingt - nicht, dass die fuenfte Stimme es tut.
    #[test]
    fn offline_render_hoert_die_fuenfte_stimme() {
        let ordner = crate::testordner::Testordner::neu("stimme5");
        let wav = ordner.join("ton.wav");
        schreibe_pruefton(&wav);

        let mut auftrag = kick_auftrag(1, 128.0);
        // Nur die fuenfte Stimme schlaegt - die Kick wird stumm geschaltet,
        // damit die gemessene Spitze allein von ihr kommt.
        auftrag.muster = [[false; SCHRITTE]; MAX_STIMMEN];
        auftrag.muster[4][0] = true;
        auftrag.clips[4] = Some(wav.clone());

        auftrag.stimmen = 4;
        let (ohne, spitze_ohne) = rechne(&auftrag).expect("der Render laeuft");
        assert!(!ohne.is_empty());
        assert!(
            spitze_ohne < 0.001,
            "bei vier Stimmen darf die fuenfte nicht klingen, gemessen {spitze_ohne}"
        );

        auftrag.stimmen = 5;
        let (_mit, spitze_mit) = rechne(&auftrag).expect("der Render laeuft");
        assert!(
            spitze_mit > 0.1,
            "mit fuenf Stimmen muss der Clip klingen, gemessen {spitze_mit}"
        );

        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Schreibt eine kurze WAV mit einem lauten Sinus.
    ///
    /// Der Ton wird erzeugt und nicht gesucht: Eine fremde Testdatei
    /// koennte stumm sein, und dann maesse der Test seinen eigenen Fehler.
    fn schreibe_pruefton(pfad: &std::path::Path) {
        schreibe_pruefton_hz(pfad, 440.0);
    }

    /// Wie [`schreibe_pruefton`], mit wählbarer Frequenz (bei 440 Hz Byte für Byte dieselbe Datei).
    fn schreibe_pruefton_hz(pfad: &std::path::Path, hz: f32) {
        const FRAMES: u32 = 4_800;
        let mut daten: Vec<u8> = Vec::with_capacity(FRAMES as usize * 2);
        for i in 0..FRAMES {
            let wert = (f32::from(i as u16) / 48_000.0 * hz * std::f32::consts::TAU).sin();
            let roh = (wert * 30_000.0) as i16;
            daten.extend_from_slice(&roh.to_le_bytes());
        }
        let daten_len = daten.len() as u32;
        let mut aus: Vec<u8> = Vec::with_capacity(44 + daten.len());
        aus.extend_from_slice(b"RIFF");
        aus.extend_from_slice(&(36 + daten_len).to_le_bytes());
        aus.extend_from_slice(b"WAVEfmt ");
        aus.extend_from_slice(&16u32.to_le_bytes());
        aus.extend_from_slice(&1u16.to_le_bytes());
        aus.extend_from_slice(&1u16.to_le_bytes());
        aus.extend_from_slice(&48_000u32.to_le_bytes());
        aus.extend_from_slice(&96_000u32.to_le_bytes());
        aus.extend_from_slice(&2u16.to_le_bytes());
        aus.extend_from_slice(&16u16.to_le_bytes());
        aus.extend_from_slice(b"data");
        aus.extend_from_slice(&daten_len.to_le_bytes());
        aus.extend_from_slice(&daten);
        std::fs::write(pfad, aus).expect("Pruefton schreiben");
    }

    /// Ein fremdes Schreiben in die Datei: `None`, wenn es gelingt, sonst der Fehlercode des Betriebssystems
    /// (32 = `ERROR_SHARING_VIOLATION`: Die Datei ist gegen fremdes Schreiben gehalten).
    #[cfg(windows)]
    fn fremdes_schreiben(pfad: &std::path::Path) -> Option<i32> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(pfad)
            .err()
            .map(|e| e.raw_os_error().unwrap_or(-1))
    }

    /// Was ein Lauf des Rückfalls mit einem Tor mitten im Lesen ergeben hat.
    #[cfg(windows)]
    struct RueckfallLauf {
        /// Ein fremdes Schreiben, während der Rückfall am Tor steht: Erwartet `Some(32)`.
        waehrend: Option<i32>,
        /// Ob das Ersetzen der Datei per rename (erlaubt: `FILE_SHARE_DELETE`) gelang.
        ersetzt: bool,
        pcm: Vec<f32>,
        /// Ein fremdes Schreiben nach dem Ende der Arbeit: Erwartet `None` (der Kontrollfall).
        danach: Option<i32>,
    }

    /// Fährt den Rückfall (ein Clip nur als Pfad, kein gepinnter Puffer) mit einem Tor mitten im Lesen: Der Worker
    /// steht am Tor, ein Schreiber versucht die Datei, ein anderer ersetzt sie per rename, dann darf der Worker enden.
    #[cfg(windows)]
    fn rueckfall_lauf(mutant: u8) -> RueckfallLauf {
        let ordner = crate::testordner::Testordner::neu(&format!("muster-rueckfall-{mutant}"));
        let wav = ordner.join("rueckfall.wav");
        let andere = ordner.join("andere.wav");
        schreibe_pruefton_hz(&wav, 440.0);
        schreibe_pruefton_hz(&andere, 880.0);

        let mut auftrag = kick_auftrag(1, 128.0);
        auftrag.muster = [[false; SCHRITTE]; MAX_STIMMEN];
        auftrag.muster[4][0] = true;
        auftrag.stimmen = 5;
        auftrag.clips[4] = Some(wav.clone());

        let tor = crate::ressourcen::haltepunkt::schliessen(&wav);
        let worker = std::thread::spawn(move || {
            RUECKFALL_MUTANT.with(|m| m.set(mutant));
            rechne(&auftrag).expect("der Render läuft").0
        });
        assert!(
            tor.warte_bis_ein_leser_steht(std::time::Duration::from_secs(10)),
            "der Rückfall erreicht das Tor nie"
        );
        let waehrend = fremdes_schreiben(&wav);
        let ersetzt = std::fs::rename(&andere, &wav).is_ok();
        tor.oeffnen();
        let pcm = worker.join().expect("der Worker endet");
        let danach = fremdes_schreiben(&wav);
        RueckfallLauf {
            waehrend,
            ersetzt,
            pcm,
            danach,
        }
    }

    /// Der Rückfall des Beat-Renders hält seine Quelle.
    ///
    /// Im Betrieb liest genau ein Eintritt eine Audioquelle über den Pfad ohne Haltung mit einem Worker danach:
    /// `rechne_mit_abbruch`, der Rückfall für einen Clip, dessen gepinnter Spiegelpuffer fehlt. Ein Beat-Render kann
    /// Sekunden dauern, und so lange darf niemand in die Quelle schreiben, und sie darf nicht unter dem Lesen gegen
    /// eine andere ausgetauscht werden.
    #[cfg(windows)]
    #[test]
    fn der_rueckfall_des_beat_renders_haelt_seine_quelle_bis_er_gelesen_hat() {
        let ok = rueckfall_lauf(0);
        // Positivkontrolle: Der Pfad trägt jetzt die zweite Fassung, und sie klingt anders als die erste.
        let neu_vom_pfad = {
            let mut auftrag = kick_auftrag(1, 128.0);
            auftrag.muster = [[false; SCHRITTE]; MAX_STIMMEN];
            auftrag.muster[4][0] = true;
            auftrag.stimmen = 5;
            let ordner = crate::testordner::Testordner::neu("muster-rueckfall-ref");
            let wav = ordner.join("ref.wav");
            schreibe_pruefton_hz(&wav, 880.0);
            auftrag.clips[4] = Some(wav);
            rechne(&auftrag).expect("der Render läuft").0
        };
        let alt_vom_pfad = {
            let mut auftrag = kick_auftrag(1, 128.0);
            auftrag.muster = [[false; SCHRITTE]; MAX_STIMMEN];
            auftrag.muster[4][0] = true;
            auftrag.stimmen = 5;
            let ordner = crate::testordner::Testordner::neu("muster-rueckfall-ref2");
            let wav = ordner.join("ref.wav");
            schreibe_pruefton_hz(&wav, 440.0);
            auftrag.clips[4] = Some(wav);
            rechne(&auftrag).expect("der Render läuft").0
        };
        assert_ne!(
            neu_vom_pfad, alt_vom_pfad,
            "das Maß taugt nicht: 440 Hz und 880 Hz rendern gleich"
        );
        eprintln!(
            "Während des Lesens {:?}, ersetzt {}, danach {:?}",
            ok.waehrend, ok.ersetzt, ok.danach
        );
        assert!(
            ok.ersetzt,
            "das Ersetzen per rename muss gelingen (FILE_SHARE_DELETE)"
        );
        assert_eq!(
            ok.waehrend,
            Some(32),
            "Der Rückfall liest, und ein Schreiber darf in die Datei ({:?}): Die Quelle war nicht gehalten",
            ok.waehrend
        );
        assert_eq!(
            ok.pcm, alt_vom_pfad,
            "Der Render ist nicht der der alten Fassung: Die Datei wurde unter dem Lesen ausgetauscht"
        );
        assert_eq!(
            ok.danach, None,
            "Nach dem Ende der Arbeit ist die Datei wieder beschreibbar (Kontrollfall)"
        );

        let ohne = rueckfall_lauf(1);
        eprintln!(
            "Mutant ohne Haltung: während des Lesens {:?}",
            ohne.waehrend
        );
        assert_eq!(
            ohne.waehrend, None,
            "Mutant ohne Haltung: Das fremde Schreiben müsste gelingen, das Maß sieht die Haltung sonst nicht"
        );
        let pfad = rueckfall_lauf(2);
        eprintln!(
            "Mutant über den Pfad: während des Lesens {:?}, Render gleich der alten Fassung: {}",
            pfad.waehrend,
            pfad.pcm == alt_vom_pfad
        );
        assert_eq!(
            pfad.waehrend,
            Some(32),
            "Mutant über den Pfad: Die Haltung steht"
        );
        assert_ne!(
            pfad.pcm, alt_vom_pfad,
            "Mutant über den Pfad: Der Render müsste die neue Fassung tragen"
        );
    }

    /// Diese vier Felder tragen `serde(default)`. Ohne das würde eine ältere
    /// `muster.json` komplett verworfen.
    #[test]
    fn ein_muster_von_frueher_bleibt_lesbar() {
        let alt = r#"{
            "id": "m0", "name": "alt", "bpm": 120.0, "note": 36,
            "gainDb": 0.0, "muster": [[true, false]]
        }"#;
        let m: GespeichertesMuster =
            serde_json::from_str(alt).expect("eine ältere Datei darf nicht verworfen werden");
        assert_eq!(m.name, "alt");
        assert!(m.noten.is_empty(), "keine Tonhöhen — dann gilt, was gilt");
        assert!(m.gates.is_empty());
        assert!(m.velocity.is_empty());
        assert!(
            !m.automation.an,
            "und die Rampe steht auf ihrer Vorgabe: aus"
        );
    }

    #[test]
    fn kennungen_sind_eindeutig() {
        // Auch wenn sie in derselben Millisekunde entstehen: Der Zaehler
        // haengt hinten dran.
        let viele: Vec<String> = (0..1000).map(|_| neue_id()).collect();
        let einmalig: std::collections::HashSet<&String> = viele.iter().collect();
        assert_eq!(einmalig.len(), viele.len(), "Kennungen doppelt vergeben");
    }

    #[test]
    fn kennungen_sind_kurz_und_harmlos() {
        let id = neue_id();
        assert!(id.starts_with('m'), "beginnt mit einem Buchstaben: {id}");
        assert!(id.len() <= 16, "bleibt kurz: {id} ({} Zeichen)", id.len());
        assert!(
            id.chars().all(|c| c.is_ascii_alphanumeric()),
            "nur Ziffern und Kleinbuchstaben: {id}"
        );
    }

    #[test]
    fn basis36_rechnet_richtig() {
        assert_eq!(basis36(0), "0");
        assert_eq!(basis36(35), "z");
        assert_eq!(basis36(36), "10");
        assert_eq!(basis36(1295), "zz");
    }

    #[test]
    fn eine_aeltere_datei_bekommt_kennungen() {
        // Der Fall, den es in freier Wildbahn gibt: eine Datei aus der Zeit
        // vor den Kennungen. Sie darf nicht abgewiesen werden.
        let ohne = r#"[{"name":"Techno","bpm":128.0,"note":36,"muster":[]}]"#;
        let mut liste: Vec<GespeichertesMuster> = serde_json::from_str(ohne).unwrap();
        assert!(liste[0].id.is_empty(), "ohne Kennung gelesen");
        for m in &mut liste {
            if m.id.trim().is_empty() {
                m.id = neue_id();
            }
        }
        assert!(!liste[0].id.is_empty(), "und danach hat sie eine");
    }

    #[test]
    fn ueberschreiben_behaelt_die_kennung() {
        // Die Zusicherung, an der alles haengt: Wer nachbessert und unter
        // demselben Namen speichert, hat dasselbe Muster verbessert. Eine
        // neue Kennung wuerde jeden Verweis darauf zerreissen.
        let mut liste = [GespeichertesMuster {
            id: "m_alt".to_string(),
            name: "Techno".to_string(),
            bpm: 128.0,
            note: 36,
            gain_db: -6.0,
            muster: Vec::new(),
            clip_pfade: Vec::new(),
            clip_ausschnitte: Vec::new(),
            noten: Vec::new(),
            noten_stimmen: Vec::new(),
            gates: Vec::new(),
            velocity: Vec::new(),
            ratchet: Vec::new(),
            choke: Vec::new(),
            klaenge: Vec::new(),
            klang_werte: Vec::new(),
            preset_ids: Vec::new(),
            stimmen: crate::audio::VORGABE_STIMMEN as u8,
            automation: Default::default(),
            stimmen_eq: Vec::new(),
            stimmen_isolator: Vec::new(),
            stimmen_filter: Vec::new(),
            stimmen_guete: Vec::new(),
            stimmen_filter_typ: Vec::new(),

            kanalzug: None,
            groove: None,
        }];

        let neu = GespeichertesMuster {
            id: neue_id(),
            name: "Techno".to_string(),
            bpm: 140.0,
            note: 40,
            gain_db: -3.0,
            muster: Vec::new(),
            clip_pfade: Vec::new(),
            clip_ausschnitte: Vec::new(),
            noten: Vec::new(),
            noten_stimmen: Vec::new(),
            gates: Vec::new(),
            velocity: Vec::new(),
            ratchet: Vec::new(),
            choke: Vec::new(),
            klaenge: Vec::new(),
            klang_werte: Vec::new(),
            preset_ids: Vec::new(),
            stimmen: crate::audio::VORGABE_STIMMEN as u8,
            automation: Default::default(),
            stimmen_eq: Vec::new(),
            stimmen_isolator: Vec::new(),
            stimmen_filter: Vec::new(),
            stimmen_guete: Vec::new(),
            stimmen_filter_typ: Vec::new(),

            kanalzug: None,
            groove: None,
        };

        // Dieselben Zeilen wie in `speichere`.
        if let Some(vorhanden) = liste.iter_mut().find(|m| m.name == "Techno") {
            let behalten = vorhanden.id.clone();
            *vorhanden = neu;
            vorhanden.id = behalten;
        }

        assert_eq!(
            liste[0].id, "m_alt",
            "die Kennung ueberlebt das Ueberschreiben"
        );
        assert_eq!(liste[0].bpm, 140.0, "der Inhalt ist aber der neue");
    }

    #[test]
    fn muster_mit_bom_bleiben_lesbar() {
        let mit_bom = "\u{feff}[{\"name\":\"Techno\",\"bpm\":128.0,\"note\":36,\"muster\":[]}]";
        let sauber = mit_bom.strip_prefix('\u{feff}').unwrap_or(mit_bom);
        let liste: Vec<GespeichertesMuster> = serde_json::from_str(sauber).unwrap();
        assert_eq!(liste.len(), 1);
        assert_eq!(liste[0].name, "Techno");
        assert!(serde_json::from_str::<Vec<GespeichertesMuster>>(mit_bom).is_err());
        // Und die Lautstärke fehlt in dieser älteren Datei: Sie darf nicht
        // die ganze Datei verwerfen, sondern bekommt den Startwert.
        assert_eq!(liste[0].gain_db, crate::audio::SEQ_START_GAIN_DB);
    }

    #[test]
    fn leere_namen_werden_abgewiesen() {
        assert!(pruefe_namen("").is_err());
        assert!(pruefe_namen("   ").is_err());
    }

    #[test]
    fn zu_lange_namen_werden_abgewiesen() {
        assert!(pruefe_namen(&"x".repeat(49)).is_err());
        assert!(pruefe_namen(&"x".repeat(48)).is_ok());
    }

    #[test]
    fn steuerzeichen_werden_abgewiesen() {
        assert!(pruefe_namen("mein\nMuster").is_err());
        assert!(pruefe_namen("mein\0Muster").is_err());
    }

    #[test]
    fn namen_werden_beschnitten() {
        assert_eq!(pruefe_namen("  Techno  ").unwrap(), "Techno");
    }

    #[test]
    fn umlaute_und_leerzeichen_sind_erlaubt() {
        // Der Name landet in JSON, nicht in einem Dateinamen — es gibt keinen
        // Grund, hier etwas zu verbieten.
        assert_eq!(pruefe_namen("Straßen-Beat 2").unwrap(), "Straßen-Beat 2");
    }

    /// Löschen geht über dieselbe Namensprüfung wie Speichern.
    ///
    /// Ohne sie käme ein Name mit Steuerzeichen bis in den Dateizugriff —
    /// und ein Name, der nur aus Leerzeichen besteht, würde stillschweigend
    /// nichts treffen und trotzdem als Erfolg gelten.
    #[test]
    fn loeschen_prueft_den_namen_wie_speichern() {
        assert!(loesche("").is_err());
        assert!(loesche("   ").is_err());
        assert!(loesche("mit\nZeilenumbruch").is_err());
        assert!(loesche(&"x".repeat(49)).is_err());
    }

    /// Ein Name, den es nicht gibt, ist kein Fehler — aber auch keine Änderung.
    #[test]
    fn loeschen_eines_unbekannten_namens_meldet_false() {
        // Kein `HADES_DATEN` gesetzt: Es gibt keine Datei, also keine Muster,
        // und dann gibt es nichts zu entfernen.
        let ergebnis = loesche("gibtesnicht-4711");
        assert!(matches!(ergebnis, Ok(false)), "{ergebnis:?}");
    }

    #[test]
    fn eine_beschaedigte_musterdatei_bleibt_beim_sichern_unberuehrt() {
        let ordner = crate::testordner::Testordner::neu("muster-bestand");
        let datei = ordner.join("muster.json");
        let muster = |name: &str| -> GespeichertesMuster {
            serde_json::from_value(serde_json::json!({
                "name": name, "bpm": 120.0, "note": 36, "muster": [[true]]
            }))
            .unwrap()
        };
        for name in ["Alt", "Älter"] {
            assert_eq!(aendere(&datei, |l| lege_ab(l, muster(name))), Ok(true));
        }
        let heil = std::fs::read(&datei).unwrap();
        let kennung = alle_aus(&datei).unwrap()[0].id.clone();

        let kaputt = &heil[..heil.len() / 2];
        std::fs::write(&datei, kaputt).unwrap();
        let satz = aendere(&datei, |l| lege_ab(l, muster("Neu"))).unwrap_err();
        assert!(satz.contains("ihre Datei bleibt, wie sie ist"), "{satz}");
        assert_eq!(std::fs::read(&datei).unwrap(), kaputt);

        std::fs::write(&datei, &heil).unwrap();
        aendere(&datei, |l| lege_ab(l, muster("Neu"))).unwrap();
        let namen: Vec<String> = alle_aus(&datei)
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect();
        assert_eq!(namen, ["Alt", "Älter", "Neu"]);
        // Ein gleichnamiges ersetzt und behält seine Kennung.
        aendere(&datei, |l| lege_ab(l, muster("Alt"))).unwrap();
        let liste = alle_aus(&datei).unwrap();
        assert_eq!((liste.len(), &liste[0].id), (3, &kennung));
    }

    // -- Der Offline-Render ---------------------------------

    /// Ein Auftrag mit einer Kick auf jedem Viertel, sonst Vorgabe.
    fn kick_auftrag(takte: u32, bpm: f64) -> Klangauftrag {
        let mut muster = [[false; SCHRITTE]; MAX_STIMMEN];
        for (schritt, an) in muster[Stimme::Kick.index()].iter_mut().enumerate() {
            *an = schritt.is_multiple_of(4);
        }
        Klangauftrag {
            bpm,
            takte,
            muster,
            note: 36,
            groove: crate::server::Groove::default(),
            noten: [[36; SCHRITTE]; MAX_STIMMEN],
            gates: [1; SCHRITTE],
            velocity: [[crate::audio::VELOCITY_VORGABE; SCHRITTE]; MAX_STIMMEN],
            ratchet: [[crate::audio::RATCHET_VORGABE; SCHRITTE]; MAX_STIMMEN],
            choke: [0; MAX_STIMMEN],
            klaenge: std::array::from_fn(crate::audio::Klangart::vorgabe),
            klang_werte: [crate::audio::KlangParam::vorgaben(); MAX_STIMMEN],
            stimmen: crate::audio::VORGABE_STIMMEN as u8,
            automation: crate::audio::Automation::default(),
            // Der Startwert des Mixers. Beide Seiten müssen denselben Pegel
            // rechnen, sonst vergleicht der Test zwei Lautstärken.
            gain_db: crate::audio::SEQ_START_GAIN_DB,
            stimme_gain_db: [0.0; MAX_STIMMEN],
            clip_tonhoehe: [0.0; MAX_STIMMEN],
            // Der Kanalzug neutral: Faktor 1,0 je Band, Filter in der Totzone. Genau das, was
            // ein umgangener Zug meint.
            zug_eq: [[1.0; 3]; MAX_STIMMEN],
            zug_filter: [0.0; MAX_STIMMEN],
            zug_guete: [dsp::Q_NEUTRAL; MAX_STIMMEN],
            zug_typ: [dsp::Filterart::Sweep; MAX_STIMMEN],
            // Alle Sends zu: Das Effektpaar wird uebersprungen, und der Vergleich mit
            // `Mixer::rendere` misst den Klang ohne Effekt. Ein Test, der den Effekt
            // mitrechnete, muesste ihn auf beiden Seiten mitrechnen.
            stimme_send: [0.0; MAX_STIMMEN],
            fx_typ: crate::server::EffektWahl::Echo,
            fx_beats: 0.5,
            fx_laenge: 2.0,
            fx_daempfung: 0.5,
            clips: [const { None }; MAX_STIMMEN],
            clip_puffer: [const { None }; MAX_STIMMEN],
        }
    }

    /// Ein Effektpaar mit Echo verlängert den Ausklang des Renders — gemessen, nicht angenommen.
    /// Der Ausklang läuft, bis `Sequenzer::ruht` sagt, dass nichts mehr zu rechnen ist, höchstens aber
    /// `AUSKLANG_MAX_S`. Ohne Effekt (alle Sends zu, die Vorgabe) ändert sich nichts: Das Paar ist
    /// übersprungen und ruht von Anfang an.
    #[test]
    fn ein_echo_im_effektpaar_verlaengert_den_ausklang_ohne_echo_bleibt_er_wie_er_war() {
        const BPM: f64 = 128.0;
        let ohne = kick_auftrag(1, BPM);
        let nutz = (60.0 * f64::from(BEAT_RATE) / (BPM * 4.0) * SCHRITTE as f64).round() as usize;
        let (pcm_ohne, _) = rechne(&ohne).expect("Render ohne Effekt");
        let frames_ohne = pcm_ohne.len() / 2;
        assert!(
            frames_ohne < nutz + 48_000,
            "ohne Effekt klingt die Kick in weniger als einer Sekunde aus: {} Frames Ausklang",
            frames_ohne - nutz
        );

        // Mit einem Achtel-Echo (ein halber Schlag) ohne Rückkopplung, Kick voll in den Send.
        let mut mit = kick_auftrag(1, BPM);
        mit.stimme_send[Stimme::Kick.index()] = 1.0;
        mit.fx_typ = crate::server::EffektWahl::Echo;
        mit.fx_beats = 0.5;
        mit.fx_laenge = 0.0;
        mit.fx_daempfung = 0.0;
        let (pcm_mit, _) = rechne(&mit).expect("Render mit Echo");
        let frames_mit = pcm_mit.len() / 2;
        let ausklang_mit = frames_mit - nutz;
        let deckel = (AUSKLANG_MAX_S * f64::from(BEAT_RATE)) as usize;
        assert!(
            ausklang_mit > 3 * 48_000 / 2 && ausklang_mit <= deckel,
            "mit Echo läuft der Ausklang, bis der Ring rundum still war (höchstens {deckel} Frames): \
             {ausklang_mit} Frames"
        );
        eprintln!(
            "Ausklang ohne Effekt {} Frames, mit Echo {ausklang_mit} Frames (Deckel {deckel})",
            frames_ohne - nutz
        );
    }

    /// Was offline gerechnet wird, ist Sample für Sample das, was der Callback in die
    /// Summe legt.
    ///
    /// Gemessen wird gegen `Mixer::rendere` mit leeren Decks — also gegen
    /// den echten Klangweg, nicht gegen eine zweite Rechnung derselben
    /// Sorte. Ein Test, der die Offline-Instanz gegen eine weitere
    /// Offline-Instanz hielte, bestünde immer.
    #[test]
    fn muster_offline_klingt_wie_im_callback() {
        use crate::audio::dsp::{klemme, soft_clip};
        use crate::commands::SeqBefehl;

        const BPM: f64 = 128.0;
        // Ein halber Takt reicht: Der erste Schlag, sein Ausklang und der
        // zweite Schlag liegen darin. Vier Sekunden zu vergleichen kostet
        // nur Zeit und beweist nichts Zusätzliches.
        let frames = 24_000usize;

        let auftrag = kick_auftrag(1, BPM);
        let (offline, _) = rechne(&auftrag).expect("der Offline-Render läuft");

        let mut m = crate::audio::Mixer::neu(BEAT_RATE as f32);
        // `let _`, weil `befehl` den verdrängten Track zurückgibt — hier
        // verdrängt keiner einen, aber die Warnung gilt trotzdem.
        let _ = m.seq_global(SeqBefehl::Bpm(BPM));
        for (schritt, an) in auftrag.muster[Stimme::Kick.index()].iter().enumerate() {
            let _ = m.seq_global(SeqBefehl::Schritt(Stimme::Kick, schritt as u8, *an));
        }
        let _ = m.seq_global(SeqBefehl::Start);

        // Blockweise, wie die Soundkarte. In einem Zug gerendert liefe die
        // Denormal-Säuberung des Sequenzers genau einmal statt alle 480 Frames.
        let mut aus = vec![0.0f32; BLOCK as usize * 2];
        let mut ausgabe: Vec<f32> = Vec::with_capacity(frames * 2);
        while ausgabe.len() < frames * 2 {
            aus.fill(0.0);
            m.rendere(&mut aus, 2);
            ausgabe.extend_from_slice(&aus);
        }

        let mut groesste = 0.0f32;
        let mut wo = 0usize;
        for i in 0..frames {
            let erwartet = klemme(soft_clip(offline[i * 2]));
            let ist = ausgabe[i * 2];
            let d = (erwartet - ist).abs();
            if d > groesste {
                groesste = d;
                wo = i;
            }
        }
        assert!(
            groesste < 1e-5,
            "grösste Abweichung {groesste} bei Frame {wo} — offline und Callback laufen auseinander"
        );

        // Kontrolle: Der Vergleich muss überhaupt etwas messen können.
        // Wären beide Seiten still, bestünde er auch dann, wenn gar nichts
        // klingt.
        let spitze = ausgabe
            .iter()
            .take(frames * 2)
            .fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            spitze > 0.05,
            "im Vergleich ist gar kein Ton (Spitze {spitze})"
        );
    }

    /// Der Stereo-Stimmenbus klingt offline wie im Callback, auf beiden Seiten. Der Test darüber vergleicht
    /// nur die linke Seite eines Monolaufs. Es gibt nur den einen Rechenweg (`Sequenzer::naechstes_stereo`).
    #[test]
    fn der_stereobus_klingt_offline_wie_im_callback() {
        use crate::audio::dsp::{klemme, soft_clip};
        use crate::commands::SeqBefehl;

        const BPM: f64 = 128.0;
        const SEND: f32 = 0.8;
        let frames = 24_000usize;

        let mut auftrag = kick_auftrag(1, BPM);
        auftrag.stimme_send[Stimme::Kick.index()] = SEND;
        auftrag.fx_typ = crate::server::EffektWahl::Hall;
        auftrag.fx_laenge = 0.5;
        auftrag.fx_daempfung = 0.5;
        let (offline, _) = rechne(&auftrag).expect("der Offline-Render läuft");

        let mut m = crate::audio::Mixer::neu(BEAT_RATE as f32);
        let _ = m.seq_global(SeqBefehl::Bpm(BPM));
        for (schritt, an) in auftrag.muster[Stimme::Kick.index()].iter().enumerate() {
            let _ = m.seq_global(SeqBefehl::Schritt(Stimme::Kick, schritt as u8, *an));
        }
        let (typ, zeit_s, laenge, daempfung) = crate::server::seq_fx_werte(
            auftrag.fx_typ,
            auftrag.fx_beats,
            auftrag.fx_laenge,
            auftrag.fx_daempfung,
            auftrag.bpm,
        );
        let _ = m.seq_global(SeqBefehl::StimmenFx {
            typ,
            zeit_s,
            laenge,
            daempfung,
        });
        let _ = m.seq_global(SeqBefehl::StimmeSend(Stimme::Kick, SEND));

        let mut aus = vec![0.0f32; BLOCK as usize * 2];
        let vorlauf_bloecke = (VORLAUF_S * f64::from(BEAT_RATE) / BLOCK as f64).ceil() as usize;
        for _ in 0..vorlauf_bloecke {
            aus.fill(0.0);
            m.rendere(&mut aus, 2);
        }
        let _ = m.seq_global(SeqBefehl::Start);
        let mut ausgabe: Vec<f32> = Vec::with_capacity(frames * 2);
        while ausgabe.len() < frames * 2 {
            aus.fill(0.0);
            m.rendere(&mut aus, 2);
            ausgabe.extend_from_slice(&aus);
        }

        let mut groesste = 0.0f32;
        let mut wo = (0usize, 0usize);
        let mut verschieden = 0usize;
        for i in 0..frames {
            for seite in 0..2 {
                let erwartet = klemme(soft_clip(offline[i * 2 + seite]));
                let d = (erwartet - ausgabe[i * 2 + seite]).abs();
                if d > groesste {
                    groesste = d;
                    wo = (i, seite);
                }
            }
            if ausgabe[i * 2].to_bits() != ausgabe[i * 2 + 1].to_bits() {
                verschieden += 1;
            }
        }
        assert!(
            groesste < 1e-5,
            "grösste Abweichung {groesste} bei Frame {} auf Seite {} — offline und Callback laufen auseinander",
            wo.0,
            wo.1
        );
        assert!(
            verschieden > frames / 4,
            "Kontrolle: mit Hall im Send tragen die Seiten Verschiedenes, nur {verschieden} von {frames} Frames"
        );
        let spitze = ausgabe
            .iter()
            .take(frames * 2)
            .fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            spitze > 0.05,
            "im Vergleich ist gar kein Ton (Spitze {spitze})"
        );
    }

    /// Der Offline-Render liest einen Audio-Clip wie das Instrument: Live bekommt der Callback einen Clip, den
    /// `ws::lade_clip` im Steuerpfad auf die Geräterate gebracht hat (`audio::clip_fuer_geraet`); der Sequenzer
    /// liest ihn auf dem Gitter.
    #[test]
    fn die_reservierung_des_musterexports_rechnet_die_clip_kopien_ein() {
        use crate::decode::TrackPuffer;
        let clip = |rate: u32, frames: usize| -> crate::decode::GeteilterTrack {
            std::sync::Arc::new(TrackPuffer::aus_samples(
                vec![0.0f32; frames * 2].into_boxed_slice(),
                2,
                rate,
                frames,
            ))
        };
        let grund = RENDER_ARBEIT_MAX_BYTES
            + (MAX_STIMMEN
                * size_of::<(crate::decode::GeteilterTrack, crate::decode::GeteilterTrack)>())
                as u64;
        let mut auftrag = kick_auftrag(1, 128.0);
        assert_eq!(
            render_bytes_spitze(&auftrag),
            grund,
            "ohne Clip: Arbeitskonstante plus echte Paar-Vec-Reserve"
        );

        // Eine Sekunde bei 44,1 kHz wird eine Sekunde Mono bei 48 kHz: 48 000 Frames zu vier Byte.
        auftrag.clip_puffer[Stimme::Kick.index()] = Some(clip(44_100, 44_100));
        assert_eq!(
            render_bytes_spitze(&auftrag),
            grund + 48_000 * 4,
            "eine gewandelte Mono-Kopie zählt"
        );
        // Ein zweiter Clip ebenso — die Summe läuft über die Stimmen.
        auftrag.clip_puffer[Stimme::Snare.index()] = Some(clip(96_000, 96_000));
        assert_eq!(
            render_bytes_spitze(&auftrag),
            grund + 2 * 48_000 * 4,
            "jede Stimme mit anderer Rate"
        );
        // Gleiche Rate: keine Kopie.
        auftrag.clip_puffer[Stimme::Snare.index()] = Some(clip(BEAT_RATE, 48_000));
        assert_eq!(
            render_bytes_spitze(&auftrag),
            grund + 48_000 * 4,
            "bei gleicher Rate gibt es keine Kopie"
        );
        // Eine Kopie über der Grenze gibt es nicht: Dann gilt das Original (`clip_fuer_geraet` gibt `None`).
        let zu_gross = crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX / 4 + 1_000;
        auftrag.clip_puffer[Stimme::Snare.index()] = Some(clip(24_000, zu_gross));
        assert_eq!(
            render_bytes_spitze(&auftrag),
            grund + 48_000 * 4,
            "über der Grenze wird nichts kopiert"
        );
        // Nur als Pfad: erst dekodiert, dann gewandelt — im ungünstigsten Fall zwei Puffer der Grenzgrösse.
        auftrag.clip_puffer[Stimme::Snare.index()] = None;
        auftrag.clips[Stimme::Snare.index()] = Some(std::path::PathBuf::from("irgendwo.wav"));
        assert_eq!(
            render_bytes_spitze(&auftrag),
            grund + 48_000 * 4 + 2 * crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64,
            "ein Clip nur als Pfad"
        );
    }

    #[test]
    fn offline_render_liest_einen_clip_wie_live_auf_dem_gitter() {
        use crate::audio::dsp::{klemme, soft_clip};
        use crate::commands::SeqBefehl;
        use crate::decode::TrackPuffer;

        const BPM: f64 = 128.0;
        let frames = 24_000usize;
        // Ein Clip mit einem 15-kHz-Ton bei 44,1 kHz (Stereo, gleiche Kanäle, 0,5 s).
        let rate = 44_100u32;
        let n = rate as usize / 2;
        let pcm: Vec<f32> = (0..n)
            .flat_map(|i| {
                let x = (0.5
                    * (std::f64::consts::TAU * 15_000.0 * i as f64 / f64::from(rate)).sin())
                    as f32;
                [x, x]
            })
            .collect();
        let original: crate::decode::GeteilterTrack =
            std::sync::Arc::new(TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, rate, n));

        let mut auftrag = kick_auftrag(1, BPM);
        auftrag.clip_puffer[Stimme::Kick.index()] = Some(std::sync::Arc::clone(&original));
        let (offline, _) = rechne(&auftrag).expect("der Offline-Render laeuft");

        // Live: derselbe Mixer wie im Callback; der Clip kommt so an, wie `lade_clip` ihn schickt (gewandelt).
        //
        // Die Live-Seite ruft die Wandlung selbst (`audio::clip_fuer_geraet`, wie `ws::lade_clip`) und nicht
        // `clip_fuer_render`: Sonst träfe jede Änderung dieser Funktion beide Seiten zugleich, und der Vergleich
        // bliebe gleich.
        let live = |gewandelt: bool| -> Vec<f32> {
            let mut m = crate::audio::Mixer::neu(BEAT_RATE as f32);
            let _ = m.seq_global(SeqBefehl::Bpm(BPM));
            for (schritt, an) in auftrag.muster[Stimme::Kick.index()].iter().enumerate() {
                let _ = m.seq_global(SeqBefehl::Schritt(Stimme::Kick, schritt as u8, *an));
            }
            let fuer_callback = if gewandelt {
                crate::audio::clip_fuer_geraet(&original, BEAT_RATE)
                    .map_or_else(|| std::sync::Arc::clone(&original), std::sync::Arc::new)
            } else {
                std::sync::Arc::clone(&original)
            };
            let _ = m.seq_global(SeqBefehl::Clip(Stimme::Kick, Some(fuer_callback)));
            let _ = m.seq_global(SeqBefehl::Start);
            let mut aus = vec![0.0f32; BLOCK as usize * 2];
            let mut ausgabe: Vec<f32> = Vec::with_capacity(frames * 2);
            while ausgabe.len() < frames * 2 {
                aus.fill(0.0);
                m.rendere(&mut aus, 2);
                ausgabe.extend_from_slice(&aus);
            }
            ausgabe
        };
        // Der Abstand zwischen der Datei (nach Soft-Clip und Klemme des Pults, wie in den Tests darüber) und
        // dem Live-Ausgang, größter Betrag über die ersten `frames` Frames des linken Kanals.
        let abstand = |ausgabe: &[f32]| -> f32 {
            (0..frames)
                .map(|i| (klemme(soft_clip(offline[i * 2])) - ausgabe[i * 2]).abs())
                .fold(0.0f32, f32::max)
        };

        let gewandelt = live(true);
        let spitze = gewandelt
            .iter()
            .take(frames * 2)
            .fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            spitze > 0.05,
            "im Vergleich ist gar kein Ton (Spitze {spitze})"
        );
        let d = abstand(&gewandelt);
        assert!(
            d < 1e-5,
            "größte Abweichung {d} — die Datei liest den Clip nicht wie das Instrument"
        );

        // Kontrolle: Mit dem ungewandelten Original (linear, 15 kHz um 3 bis 4 dB zu leise) klingt Live anders
        // als die Datei — wäre es gleich, sähe der Vergleich oben nichts.
        let alt = abstand(&live(false));
        assert!(
            alt > 0.01,
            "der lineare Weg klingt wie die Datei ({alt}): das Maß misst nichts"
        );
    }

    /// Der Offline-Render hoert die Tonhoehe eines Clips.
    ///
    /// Sieben Halbtoene, damit zwischen zwei Frames gelesen wird: Eine Oktave traefe
    /// nur ganze Frames und saehe einen Interpolationsfehler nicht.
    #[test]
    fn offline_render_hoert_die_tonhoehe_des_clips() {
        use crate::audio::dsp::{klemme, soft_clip};
        use crate::commands::SeqBefehl;
        use crate::decode::TrackPuffer;

        const BPM: f64 = 128.0;
        const HALBTOENE: f32 = 7.0;
        let frames = 24_000usize;
        // Ein 220-Hz-Ton in der Rate des Renders: keine Ratenwandlung, nur
        // die Tonhoehe unterscheidet die Seiten.
        let n = 12_000usize;
        let pcm: Vec<f32> = (0..n)
            .map(|i| {
                (0.5 * (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(BEAT_RATE)).sin())
                    as f32
            })
            .collect();
        let clip: crate::decode::GeteilterTrack = std::sync::Arc::new(TrackPuffer::aus_samples(
            pcm.into_boxed_slice(),
            1,
            BEAT_RATE,
            n,
        ));

        let mut auftrag = kick_auftrag(1, BPM);
        auftrag.clip_puffer[Stimme::Kick.index()] = Some(std::sync::Arc::clone(&clip));
        auftrag.clip_tonhoehe[Stimme::Kick.index()] = HALBTOENE;
        let (offline, _) = rechne(&auftrag).expect("der Offline-Render laeuft");

        let live = |halbtoene: Option<f32>| -> Vec<f32> {
            let mut m = crate::audio::Mixer::neu(BEAT_RATE as f32);
            let _ = m.seq_global(SeqBefehl::Bpm(BPM));
            for (schritt, an) in auftrag.muster[Stimme::Kick.index()].iter().enumerate() {
                let _ = m.seq_global(SeqBefehl::Schritt(Stimme::Kick, schritt as u8, *an));
            }
            let _ = m.seq_global(SeqBefehl::Clip(
                Stimme::Kick,
                Some(std::sync::Arc::clone(&clip)),
            ));
            if let Some(h) = halbtoene {
                let _ = m.seq_global(SeqBefehl::ClipTonhoehe(Stimme::Kick, h));
            }
            let _ = m.seq_global(SeqBefehl::Start);
            let mut aus = vec![0.0f32; BLOCK as usize * 2];
            let mut ausgabe: Vec<f32> = Vec::with_capacity(frames * 2);
            while ausgabe.len() < frames * 2 {
                aus.fill(0.0);
                m.rendere(&mut aus, 2);
                ausgabe.extend_from_slice(&aus);
            }
            ausgabe
        };
        let abstand = |ausgabe: &[f32]| -> f32 {
            (0..frames)
                .map(|i| (klemme(soft_clip(offline[i * 2])) - ausgabe[i * 2]).abs())
                .fold(0.0f32, f32::max)
        };

        let gestimmt = live(Some(HALBTOENE));
        let spitze = gestimmt
            .iter()
            .take(frames * 2)
            .fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            spitze > 0.05,
            "im Vergleich ist gar kein Ton (Spitze {spitze})"
        );
        let d = abstand(&gestimmt);
        assert!(
            d < 1e-5,
            "größte Abweichung {d} — die Datei stimmt den Clip nicht wie das Instrument"
        );

        // Kontrolle: Das ungestimmte Instrument klingt anders als die
        // gestimmte Datei — sonst sähe der Vergleich oben die Tonhöhe nicht.
        let ungestimmt = abstand(&live(None));
        assert!(
            ungestimmt > 0.05,
            "ohne Tonhöhe klingt Live wie die gestimmte Datei ({ungestimmt}): das Maß misst nichts"
        );
    }

    /// Der Offline-Render hoert den Kanalzug einer Stimme.
    ///
    /// Gemessen wird gegen `Mixer::rendere`, also gegen den echten
    /// Klangweg - eine zweite Offline-Rechnung gegen die erste zu halten
    /// bestuende immer.
    #[test]
    fn offline_render_hoert_den_stimmenzug() {
        use crate::audio::dsp::{klemme, soft_clip};
        use crate::commands::SeqBefehl;

        const BPM: f64 = 128.0;
        let frames = 24_000usize;

        let mut auftrag = kick_auftrag(1, BPM);
        // Tiefband der Kick zu, Mitte angehoben, Filter halb im Tiefpass -
        // drei verschiedene Griffe, damit ein Render, der nur den ersten
        // liest, auffliegt.
        auftrag.zug_eq[Stimme::Kick.index()] = [0.0, 1.5, 1.0];
        auftrag.zug_filter[Stimme::Kick.index()] = -0.4;
        let (offline, _) = rechne(&auftrag).expect("der Offline-Render laeuft");

        let mut m = crate::audio::Mixer::neu(BEAT_RATE as f32);
        let _ = m.seq_global(SeqBefehl::Bpm(BPM));
        for (schritt, an) in auftrag.muster[Stimme::Kick.index()].iter().enumerate() {
            let _ = m.seq_global(SeqBefehl::Schritt(Stimme::Kick, schritt as u8, *an));
        }
        for (b, band) in [dsp::Band::Tief, dsp::Band::Mitte, dsp::Band::Hoch]
            .into_iter()
            .enumerate()
        {
            let _ = m.seq_global(SeqBefehl::StimmeEq(
                Stimme::Kick,
                band,
                auftrag.zug_eq[Stimme::Kick.index()][b],
            ));
        }
        let _ = m.seq_global(SeqBefehl::StimmeFilterTyp(
            Stimme::Kick,
            dsp::Filterart::Sweep,
        ));
        let _ = m.seq_global(SeqBefehl::StimmeFilter(Stimme::Kick, -0.4, dsp::Q_NEUTRAL));
        // Derselbe Vorlauf wie in `rechne`: Dort laeuft der Sequenzer VORLAUF_S lang,
        // bevor er startet - damit die Rampen an ihrem Ziel stehen, wenn der erste Schlag
        // kommt. Der Kanalzug hat vier davon (drei Baender und die Blende des Filters);
        // ohne diesen Vorlauf vergleicht der Test zwei verschieden weit eingelaufene
        // Rampen.
        let mut vor = vec![0.0f32; BLOCK as usize * 2];
        let vorlauf_frames = (VORLAUF_S * f64::from(BEAT_RATE)) as usize;
        let mut gelaufen = 0usize;
        while gelaufen < vorlauf_frames {
            vor.fill(0.0);
            m.rendere(&mut vor, 2);
            gelaufen += BLOCK as usize;
        }
        let _ = m.seq_global(SeqBefehl::Start);

        let mut aus = vec![0.0f32; BLOCK as usize * 2];
        let mut ausgabe: Vec<f32> = Vec::with_capacity(frames * 2);
        while ausgabe.len() < frames * 2 {
            aus.fill(0.0);
            m.rendere(&mut aus, 2);
            ausgabe.extend_from_slice(&aus);
        }

        let mut groesste = 0.0f32;
        let mut wo = 0usize;
        for i in 0..frames {
            let d = (klemme(soft_clip(offline[i * 2])) - ausgabe[i * 2]).abs();
            if d > groesste {
                groesste = d;
                wo = i;
            }
        }
        assert!(
            groesste < 1e-5,
            "groesste Abweichung {groesste} bei Frame {wo} - offline und Callback \
             hoeren verschiedene Kanalzuege"
        );

        // Kontrolle: Ohne den Zug klingt es anders. Ohne diese Zeilen
        // bestuende der Test auch dann, wenn beide Seiten ihn ueberspraengen.
        let mut flach = auftrag.clone();
        flach.zug_eq = [[1.0; 3]; MAX_STIMMEN];
        flach.zug_filter = [0.0; MAX_STIMMEN];
        let (ohne, _) = rechne(&flach).expect("auch der flache Render laeuft");
        let mut unterschied = 0.0f32;
        for i in 0..frames {
            unterschied = unterschied.max((ohne[i * 2] - offline[i * 2]).abs());
        }
        assert!(
            unterschied > 0.01,
            "mit und ohne Kanalzug klingt gleich ({unterschied}) - der Vergleich misst nichts"
        );
    }

    /// Eine Musterdatei MIT Kanalzug laedt, eine alte ohne ebenfalls.
    #[test]
    fn musterdatei_mit_eq_laedt_und_alte_ohne() {
        // Die alte Form: kein einziges Zug-Feld.
        let alt = r#"{
            "id": "m1", "name": "alt", "bpm": 128.0, "note": 36,
            "gainDb": 0.0, "muster": [[true]], "choke": [0, 0, 0, 0]
        }"#;
        let a: GespeichertesMuster = serde_json::from_str(alt)
            .expect("eine Datei ohne Kanalzug darf nicht verworfen werden");
        assert!(a.stimmen_eq.is_empty(), "ohne Feld bleibt die Reihe leer");
        assert!(a.stimmen_filter.is_empty());
        assert!(a.stimmen_filter_typ.is_empty());

        // Und die neue Form.
        let neu = r#"{
            "id": "m2", "name": "neu", "bpm": 128.0, "note": 36,
            "gainDb": 0.0, "muster": [[true]],
            "stimmenEq": [[0.0, 0.5, 0.75], [0.5, 0.5, 0.5]],
            "stimmenIsolator": [true, false],
            "stimmenFilter": [-0.4, 0.0],
            "stimmenGuete": [1.5, 0.7071068],
            "stimmenFilterTyp": ["lp", "sweep"]
        }"#;
        let n: GespeichertesMuster =
            serde_json::from_str(neu).expect("eine neue Datei muss ebenso lesbar sein");
        assert_eq!(n.stimmen_eq[0], vec![0.0, 0.5, 0.75]);
        assert!(!n.stimmen_isolator[1]);
        assert!((n.stimmen_filter[0] + 0.4).abs() < 1e-6);
        assert!((n.stimmen_guete[0] - 1.5).abs() < 1e-6);
        // Ueber die Umwandlung geprueft, nicht ueber den Namen des Enums:
        // `Filterwahl` ist ausserhalb von `server::protocol` nicht sichtbar,
        // und dafuer eine Datei mehr aufzumachen waere der falsche Preis.
        let art: dsp::Filterart = n.stimmen_filter_typ[0].into();
        assert_eq!(
            art,
            dsp::Filterart::Tief,
            "die Filterart kommt als Kurzname an"
        );

        // Und die Runde zurueck: Was `speichere` schreibt, liest `serde`
        // wieder ein.
        let text = serde_json::to_string(&n).expect("schreiben");
        let zurueck: GespeichertesMuster = serde_json::from_str(&text).expect("lesen");
        assert_eq!(zurueck.stimmen_eq[0], vec![0.0, 0.5, 0.75]);
        assert_eq!(zurueck.stimmen_filter_typ.len(), 2);
    }

    /// Der Offline-Render hoert Ratchets und Choke.
    ///
    /// Dieselbe Instanz-Logik, kein zweiter Pfad: Was `rechne` liefert,
    /// muss Sample fuer Sample das sein, was `Mixer::rendere` in die Summe
    /// legt - auch mit Rolls und Choke-Gruppen.
    ///
    /// Was dieser Test nicht zeigt: dass ein Choke hoerbar ist.
    #[test]
    fn offline_render_hoert_ratchet_und_choke() {
        use crate::audio::dsp::{klemme, soft_clip};
        use crate::commands::SeqBefehl;

        const BPM: f64 = 128.0;
        let frames = 24_000usize;

        let mut auftrag = kick_auftrag(1, BPM);
        auftrag.ratchet[Stimme::Kick.index()][0] = 4;
        auftrag.ratchet[Stimme::Kick.index()][8] = 3;
        auftrag.choke[Stimme::Kick.index()] = 1;
        auftrag.choke[Stimme::Snare.index()] = 1;
        let (offline, _) = rechne(&auftrag).expect("der Offline-Render laeuft");

        let mut m = crate::audio::Mixer::neu(BEAT_RATE as f32);
        let _ = m.seq_global(SeqBefehl::Bpm(BPM));
        for (schritt, an) in auftrag.muster[Stimme::Kick.index()].iter().enumerate() {
            let _ = m.seq_global(SeqBefehl::Schritt(Stimme::Kick, schritt as u8, *an));
        }
        for (schritt, anzahl) in auftrag.ratchet[Stimme::Kick.index()].iter().enumerate() {
            let _ = m.seq_global(SeqBefehl::SchrittRatchet(
                Stimme::Kick,
                schritt as u8,
                *anzahl,
            ));
        }
        let _ = m.seq_global(SeqBefehl::Choke(Stimme::Kick, 1));
        let _ = m.seq_global(SeqBefehl::Choke(Stimme::Snare, 1));
        let _ = m.seq_global(SeqBefehl::Start);

        let mut aus = vec![0.0f32; BLOCK as usize * 2];
        let mut ausgabe: Vec<f32> = Vec::with_capacity(frames * 2);
        while ausgabe.len() < frames * 2 {
            aus.fill(0.0);
            m.rendere(&mut aus, 2);
            ausgabe.extend_from_slice(&aus);
        }

        let mut groesste = 0.0f32;
        let mut wo = 0usize;
        for i in 0..frames {
            let d = (klemme(soft_clip(offline[i * 2])) - ausgabe[i * 2]).abs();
            if d > groesste {
                groesste = d;
                wo = i;
            }
        }
        assert!(
            groesste < 1e-5,
            "groesste Abweichung {groesste} bei Frame {wo} - offline und Callback hoeren verschiedene Rolls"
        );

        // Kontrolle: Ohne Ratchets klingt es anders.
        let mut flach = auftrag.clone();
        flach.ratchet = [[crate::audio::RATCHET_VORGABE; SCHRITTE]; MAX_STIMMEN];
        let (ohne, _) = rechne(&flach).expect("auch der flache Render laeuft");
        let mut unterschied = 0.0f32;
        for i in 0..frames {
            unterschied = unterschied.max((offline[i * 2] - ohne[i * 2]).abs());
        }
        assert!(
            unterschied > 0.05,
            "mit und ohne Ratchet klingt gleich (groesster Unterschied {unterschied}) - der Render hoert sie nicht"
        );
    }

    /// Der Offline-Render hoert Swing und Humanize.
    ///
    /// Dieselbe Instanz-Logik, kein zweiter Pfad: Was `rechne` liefert,
    /// muss Sample fuer Sample das sein, was `Mixer::rendere` in die Summe
    /// legt - auch mit Groove. Die Saat des Zufalls stellt `starte()`
    /// zurueck, deshalb ist ein gerendertes Muster mit Humanize
    /// reproduzierbar.
    #[test]
    fn offline_render_hoert_swing_und_humanize() {
        use crate::audio::dsp::{klemme, soft_clip};
        use crate::commands::SeqBefehl;

        const BPM: f64 = 128.0;
        let frames = 24_000usize;

        let mut auftrag = kick_auftrag(1, BPM);
        auftrag.groove = crate::server::Groove {
            swing: 0.66,
            humanize_ms: 12.0,
            humanize_velocity: 0.3,
        };
        let (offline, _) = rechne(&auftrag).expect("der Offline-Render läuft");

        let mut m = crate::audio::Mixer::neu(BEAT_RATE as f32);
        let _ = m.seq_global(SeqBefehl::Bpm(BPM));
        let _ = m.seq_global(SeqBefehl::Swing(auftrag.groove.swing_faktor()));
        let _ = m.seq_global(SeqBefehl::Humanize(
            auftrag.groove.humanize_ms,
            auftrag.groove.humanize_velocity,
        ));
        for (schritt, an) in auftrag.muster[Stimme::Kick.index()].iter().enumerate() {
            let _ = m.seq_global(SeqBefehl::Schritt(Stimme::Kick, schritt as u8, *an));
        }
        let _ = m.seq_global(SeqBefehl::Start);

        let mut aus = vec![0.0f32; BLOCK as usize * 2];
        let mut ausgabe: Vec<f32> = Vec::with_capacity(frames * 2);
        while ausgabe.len() < frames * 2 {
            aus.fill(0.0);
            m.rendere(&mut aus, 2);
            ausgabe.extend_from_slice(&aus);
        }

        let mut groesste = 0.0f32;
        let mut wo = 0usize;
        for i in 0..frames {
            let d = (klemme(soft_clip(offline[i * 2])) - ausgabe[i * 2]).abs();
            if d > groesste {
                groesste = d;
                wo = i;
            }
        }
        assert!(
            groesste < 1e-5,
            "grösste Abweichung {groesste} bei Frame {wo} — offline und Callback hören verschiedenen Groove"
        );

        // Kontrolle: Ohne Groove klingt es anders. Ohne diese Zeile
        // bestünde der Vergleich auch, wenn beide Seiten den Groove
        // ignorierten.
        let (ohne, _) = rechne(&kick_auftrag(1, BPM)).expect("läuft");
        let unterschied = (0..frames)
            .map(|i| (ohne[i * 2] - offline[i * 2]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            unterschied > 0.01,
            "mit und ohne Groove klingt gleich (grösster Unterschied {unterschied}) — der Render hört ihn nicht"
        );

        // Und derselbe Auftrag ergibt zweimal dieselbe Datei.
        let (nochmal, _) = rechne(&auftrag).expect("läuft");
        assert_eq!(
            offline, nochmal,
            "derselbe Auftrag muss zweimal gleich klingen"
        );
    }

    /// Die Länge stimmt: ein Takt bei 128 BPM sind genau 90 000 Frames
    /// Nutzteil, dazu der Ausklang.
    ///
    /// 4 × 60/128 s = 1,875 s, bei 48 kHz also 90 000. Der Ausklang kommt
    /// oben drauf und ist auf zwei Sekunden gedeckelt — die Datei ist
    /// deshalb nie kürzer als der Nutzteil und nie länger als er plus 96 000.
    #[test]
    fn ein_takt_bei_128_bpm_sind_90000_frames() {
        let (pcm, spitze) = rechne(&kick_auftrag(1, 128.0)).expect("läuft");
        let frames = pcm.len() / 2;
        assert!(
            (90_000..=90_000 + 96_000).contains(&frames),
            "{frames} Frames — erwartet 90 000 plus Ausklang"
        );
        assert!(spitze > 0.05, "eine Kick auf jedem Viertel ist zu hören");

        // Zwei Takte sind doppelt so lang — der Nutzteil, nicht der Ausklang.
        let (zwei, _) = rechne(&kick_auftrag(2, 128.0)).expect("läuft");
        assert!(
            zwei.len() / 2 >= 180_000,
            "zwei Takte sind 180 000 Frames Nutzteil, gemessen {}",
            zwei.len() / 2
        );
    }

    /// Plan und Render zählen dieselben Frames: `raster_frames` ist die Zahl, die
    /// `seqRenderPlanen` vor dem Rechnen nennt, und der Render ist nie kürzer als sie
    /// und nie länger als sie plus Ausklang. Kontrolle: Ein Takt mehr ist eine andere
    /// Zahl.
    #[test]
    fn raster_frames_ist_der_nutzteil_den_der_render_schreibt() {
        assert_eq!(raster_frames(128.0, 1), 90_000);
        assert_eq!(raster_frames(128.0, 4), 360_000);
        assert_eq!(raster_frames(120.0, 16), 16 * 96_000);
        assert_ne!(raster_frames(128.0, 5), raster_frames(128.0, 4));
        let plan = raster_frames(128.0, 3);
        let ausklang = (AUSKLANG_MAX_S * f64::from(BEAT_RATE)) as u64;
        let (pcm, _) = rechne(&kick_auftrag(3, 128.0)).expect("läuft");
        let frames = (pcm.len() / 2) as u64;
        assert!(
            (plan..=plan + ausklang).contains(&frames),
            "{frames} Frames gegen den Plan {plan} plus höchstens {ausklang}"
        );
    }

    /// Eine Zielspitze verändert weder Nutzteil noch Ausklang des Rasters.
    #[test]
    fn raster_normalisierung_erhaelt_laenge_und_zeitraum() {
        let (pcm, _) = rechne(&kick_auftrag(2, 128.0)).expect("Raster");
        let mut normalisiert = pcm.clone();
        let ziel =
            normalisiere_spitze(&mut normalisiert, Some(-3.0), &mut || false).expect("Zielspitze");
        assert_eq!(normalisiert.len(), pcm.len());
        assert!((ziel - dsp::db_zu_linear(-3.0)).abs() < 1e-6);
        assert_ne!(normalisiert, pcm, "Kontrolle: Der Pegel ändert sich");
        let faktor = ziel / pcm.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        for (roh, norm) in pcm.iter().zip(&normalisiert) {
            assert!((norm - roh * faktor).abs() < 1e-6);
        }
    }

    /// Ohne Wahl bleibt der Pegel. Gesenkt wird nur, was beim Abspielen abgeschnitten würde, angehoben nie.
    #[test]
    fn ohne_wahl_wird_nur_uebersteuertes_gesenkt() {
        for leise in [0.0, 0.03, 0.9, 1.0] {
            assert_eq!(ausgabespitze(None, leise), None, "{leise}");
        }
        assert_eq!(ausgabespitze(None, 1.01), Some(-1.0));
        for spitze in [0.03, 1.01] {
            assert_eq!(ausgabespitze(Some(-6.0), spitze), Some(-6.0));
        }
    }

    /// Kontrolle zur Spitze: Ein leeres Muster ergibt Stille.
    ///
    /// Ohne diesen Fall bestünde jede Pegelmessung auch dann, wenn der
    /// Render Rauschen schriebe — und „die Datei ist da" hätte nichts über
    /// ihren Inhalt gesagt.
    #[test]
    fn ein_leeres_muster_ergibt_stille() {
        let mut auftrag = kick_auftrag(1, 128.0);
        auftrag.muster = [[false; SCHRITTE]; MAX_STIMMEN];
        let (pcm, spitze) = rechne(&auftrag).expect("läuft");
        assert!(
            spitze < 1e-6,
            "ein leeres Muster klingt nicht, Spitze {spitze}"
        );
        assert!(!pcm.is_empty(), "eine Datei entsteht trotzdem");
    }

    /// Der Auftrag weist Taktzahlen ausserhalb des Bereichs ab — und zwar
    /// bevor er den Spiegel überhaupt anfasst.
    ///
    /// Gegen den Grund geprüft, nicht nur gegen `is_err`. Dieser Zustand hat keine
    /// Audio-Ausgabe, also scheitert `auftrag_aus` ohnehin — an der Telemetrie.
    #[test]
    fn takte_ausserhalb_des_bereichs_werden_abgewiesen() {
        let state = crate::server::AppState::mit_audio("127.0.0.1:7799", None, None, false)
            .expect("Zustand");
        for takte in [0, MAX_TAKTE + 1] {
            let grund = auftrag_aus(&state, takte).unwrap_err();
            assert!(grund.contains("takte"), "bei {takte} Takten kam: {grund}");
        }
        // Und die Kontrolle: Eine gültige Zahl kommt an der Prüfung vorbei
        // und scheitert erst an der fehlenden Ausgabe.
        let grund = auftrag_aus(&state, VORGABE_TAKTE).unwrap_err();
        assert!(grund.contains("Audio"), "bei gültigen Takten kam: {grund}");
    }

    #[test]
    fn offline_render_hoert_pad16_bis_32_samplegleich_zum_selben_clip_auf_pad1() {
        let mut referenz = kick_auftrag(1, 128.0);
        referenz.muster = [[false; SCHRITTE]; MAX_STIMMEN];
        referenz.klaenge = [crate::audio::Klangart::Stumm; MAX_STIMMEN];
        referenz.muster[0][0] = true;
        referenz.muster[0][8] = true;
        let clip = std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![0.25f32; 12_000].into_boxed_slice(),
            1,
            BEAT_RATE,
            12_000,
        ));
        referenz.clip_puffer[0] = Some(std::sync::Arc::clone(&clip));
        let (erwartet, spitze) = rechne(&referenz).unwrap();
        assert!(spitze > 0.05, "Die Referenz muss wirklich klingen");

        for voices in [16, 17, 31, 32, 33, 63, 64] {
            let mut erweitert = referenz.clone();
            erweitert.stimmen = voices as u8;
            erweitert.muster[0] = [false; SCHRITTE];
            erweitert.muster[voices - 1] = referenz.muster[0];
            erweitert.clip_puffer[0] = None;
            erweitert.clip_puffer[voices - 1] = Some(std::sync::Arc::clone(&clip));
            let (tatsaechlich, peak) = rechne(&erweitert).unwrap();
            assert_eq!(tatsaechlich, erwartet, "Pad {voices}: dasselbe Stereo-PCM");
            assert_eq!(peak, spitze);
            erweitert.stimmen = 8;
            let (stumm, peak) = rechne(&erweitert).unwrap();
            assert_eq!(
                peak, 0.0,
                "Die nicht aktive Stimme {voices} darf nicht auslösen"
            );
            assert!(stumm.iter().all(|s| *s == 0.0));
        }
    }
}
