//! Tempo-Angleich je Clip — der Zeitdehner im Analysepfad.
//!
//! Ein Clip mit 128 BPM auf einer Fläche mit 124 wandert je Takt um 3,125 % gegen
//! das Lineal.
//!
//! Nichts hiervon läuft im Callback. Gedehnt wird offline — beim Bounce im
//! Renderthread, beim Abspielkopf in `spawn_blocking`, bevor der Plan steht. Der
//! Spieler liest fertige Blöcke und weiss von dieser Datei nichts.

#[path = "schnitt_warp_lokal.rs"]
mod lokal;
#[cfg(test)]
pub use lokal::aus_kanonisch;
pub use lokal::{
    LokalerMarker, WarpAbbildung, WarpKontext, WarpPunkt, aus_kanonisch_mit_zeiten,
    dehne_lokal_mit_abbruch, quellschluessel, quellstart,
};

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::audio::dsp::Wsola;
use crate::decode::{GeteilterTrack, TrackPuffer};

/// Wie weit die Dehnung höchstens von 1 abweichen darf.
pub const ABWEICHUNG_MAX: f64 = 0.08;

/// Die Rundungsluft an der Grenze — die sechs Nachkommastellen, auf die
/// Gitter und Dehnung gerundet werden.
///
/// Sie ist nötig: `(1,08 - 1,0).abs()` ist in `f64` nicht 0,08, sondern
/// 0,080000000000000071.
const RUNDUNGSLUFT: f64 = 1e-6;

/// Die eine Stelle, die entscheidet, ob und wie weit gedehnt wird.
///
/// Alles ausserhalb des Fensters — auch `NaN`, `0` und `inf` — ergibt 1,0,
/// also die Quelle unverändert. Das ist keine stille Halbwahrheit: Die
/// Oberfläche kennt dieselbe Grenze (`WARP_ABWEICHUNG_MAX` in
/// `schnitt-modell.js`) und schreibt an den Knopf der Kachel, warum nichts
/// geschieht — „150 → 124 BPM (+21,0 %) — zu weit, über ±8 % wird nicht
/// gedehnt" —, bevor dieser Wert überhaupt entsteht.
pub fn dehnung_sauber(roh: f64) -> f64 {
    if roh.is_finite() && roh > 0.0 && (roh - 1.0).abs() <= ABWEICHUNG_MAX + RUNDUNGSLUFT {
        roh
    } else {
        1.0
    }
}

/// Wo der Clip in der Quelle beginnt, die der Mischer wirklich liest.
///
/// Die eine Umrechnung, und beide Mischer rufen sie: `Quelle::binde` für den
/// Abspielkopf, `mische_clip` für den Bounce. `quelle_start_s` zählt überall sonst
/// in Originalsekunden — im Modell, auf dem Draht, im Auftrag.
pub fn quelle_start(quelle_start_s: f64, dehnung: f64) -> f64 {
    quelle_start_s * dehnung_sauber(dehnung)
}

/// Der Schlüssel, unter dem eine gedehnte Quelle gemerkt wird.
///
/// Die Bitfolge der bereinigten Zahl — zwei Aufträge mit demselben Faktor treffen
/// denselben Eintrag, und `1,0` ist immer derselbe Schlüssel. Ein `f64` selbst taugt
/// nicht als `HashMap`-Schlüssel (`NaN != NaN`).
pub fn schluessel(dehnung: f64) -> u64 {
    dehnung_sauber(dehnung).to_bits()
}

/// Die Quelle, wie der Clip sie braucht — gedehnt oder unverändert.
///
/// Bei 1,0 kommt derselbe `Arc` zurück, den sie bekommen hat. Das ist die
/// Zusicherung, an der die Abwärtskompatibilität hängt.
#[cfg(test)]
pub fn quelle_fuer(roh: GeteilterTrack, dehnung: f64) -> GeteilterTrack {
    let d = dehnung_sauber(dehnung);
    if d == 1.0 {
        return roh;
    }
    Arc::new(dehne(&roh, d))
}

/// Kontrollierter Abbruch eines laufenden Tempo-Angleichs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dehnabbruch;

impl std::fmt::Display for Dehnabbruch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tempo-Angleich abgebrochen")
    }
}

impl std::error::Error for Dehnabbruch {}

/// Dehnt einen ganzen Puffer, ohne die Tonhöhe zu ändern.
///
/// Ausgabe: Stereo, dieselbe Abtastrate, `round(frames * dehnung)`
/// Frames. Eine Monoquelle wird dabei zu Stereo — [`TrackPuffer::frame`]
/// legt sie ohnehin auf beide Seiten, und der Dehner rechnet zwei Kanäle.
pub fn dehne(quelle: &TrackPuffer, dehnung: f64) -> TrackPuffer {
    // Der bestehende Offline-Vertrag kennt keinen Abbruch. Interaktive
    // Aufrufer verwenden `dehne_mit_abbruch` und reichen ihren Laufschein
    // hinein.
    dehne_mit_abbruch(quelle, dehnung, || false)
        .expect("die unveraenderlich falsche Abbruchfunktion bricht niemals ab")
}

/// Wie [`dehne`], aber mit kooperativem Abbruch fuer einen Workerauftrag.
///
/// Die Abfrage liegt sowohl in der langen Ausgabeschleife als auch beim
/// Nachschieben von Eingangsframes.
pub fn dehne_mit_abbruch(
    quelle: &TrackPuffer,
    dehnung: f64,
    mut soll_abbrechen: impl FnMut() -> bool,
) -> Result<TrackPuffer, Dehnabbruch> {
    const ABBRUCH_INTERVALL_FRAMES: usize = 256;

    if soll_abbrechen() {
        return Err(Dehnabbruch);
    }
    let d = dehnung_sauber(dehnung);
    let frames = quelle.frames();
    let ziel_frames = ((frames as f64) * d).round().max(0.0) as usize;
    let mut pcm: Vec<f32> = Vec::with_capacity(ziel_frames * 2);

    let mut w = Wsola::neu();
    w.setze_dehnung(d);
    let mut i = 0usize;
    for ausgabe_frame in 0..ziel_frames {
        if ausgabe_frame % ABBRUCH_INTERVALL_FRAMES == 0 && soll_abbrechen() {
            return Err(Dehnabbruch);
        }
        // Nachschieben, bis der Dehner genug hat. Hinter dem Ende der
        // Quelle kommt Stille — dieselbe Antwort, die `frame()` dort gibt.
        loop {
            let fehlt = w.braucht();
            if fehlt == 0 {
                break;
            }
            for nachgeschoben in 0..fehlt {
                if nachgeschoben % ABBRUCH_INTERVALL_FRAMES == 0 && soll_abbrechen() {
                    return Err(Dehnabbruch);
                }
                let (l, r) = if i < frames {
                    quelle.frame(i)
                } else {
                    (0.0, 0.0)
                };
                w.schiebe(l, r);
                i += 1;
            }
        }
        let (l, r) = w.hole();
        pcm.push(l);
        pcm.push(r);
    }
    if soll_abbrechen() {
        return Err(Dehnabbruch);
    }
    Ok(TrackPuffer::aus_samples(
        pcm.into_boxed_slice(),
        2,
        quelle.abtastrate(),
        ziel_frames,
    ))
}

/// Ein Zwischenspeicher für gedehnte Quellen, je `(Pfad, Dehnung)` einer.
///
/// Der Deckel ist der Aufrufer. Der Bounce hält ihn für die Dauer eines Renderlaufs, damit acht
/// Clips derselben Datei mit demselben Faktor einmal geladen und gedehnt werden statt achtmal; danach
/// fällt er.
#[derive(Debug, Default)]
pub struct Dehnspeicher {
    karte: HashMap<(PathBuf, u64), GeteilterTrack>,
}

impl Dehnspeicher {
    pub fn neu() -> Self {
        Self::default()
    }

    /// Wie viele gedehnte Quellen gerade liegen — nur der Test fragt das.
    #[cfg(test)]
    pub fn anzahl(&self) -> usize {
        self.karte.len()
    }

    /// Prüft den Speicher, bevor `lade` die vollständige Quelle dekodiert.
    ///
    /// Ohne Warp wird immer geladen; derselbe gelieferte `Arc` kommt zurück
    /// und es entsteht kein Eintrag. Der Aufrufer behält seinen Fehlertyp.
    pub fn hole_mit<E>(
        &mut self,
        pfad: &std::path::Path,
        dehnung: f64,
        lade: impl FnOnce() -> Result<GeteilterTrack, E>,
    ) -> Result<GeteilterTrack, E> {
        let d = dehnung_sauber(dehnung);
        if d == 1.0 {
            return lade();
        }
        let key = (pfad.to_path_buf(), schluessel(d));
        if let Some(t) = self.karte.get(&key) {
            return Ok(Arc::clone(t));
        }
        let roh = lade()?;
        let neu: GeteilterTrack = Arc::new(dehne(&roh, d));
        self.karte.insert(key, Arc::clone(&neu));
        Ok(neu)
    }
    /// Der Aufrufer erzeugt eine bereits vollständig gewarpte Quelle unter dem Mapper-Schlüssel.
    pub fn hole_fertig_mit<E>(
        &mut self,
        pfad: &std::path::Path,
        key: u64,
        lade: impl FnOnce() -> Result<GeteilterTrack, E>,
    ) -> Result<GeteilterTrack, E> {
        let key = (pfad.to_path_buf(), key);
        if let Some(puffer) = self.karte.get(&key) {
            return Ok(Arc::clone(puffer));
        }
        let puffer = lade()?;
        self.karte.insert(key, Arc::clone(&puffer));
        Ok(puffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Ein Stereo-Sinus als Puffer, ohne Datei.
    fn sinus(hz: f64, frames: usize) -> TrackPuffer {
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let v = (std::f64::consts::TAU * hz * n as f64 / f64::from(RATE)).sin() as f32;
            pcm.push(v);
            pcm.push(v);
        }
        TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, RATE, frames)
    }

    /// Klicks in festem Abstand — kurze Rechteckstösse, an denen sich ein
    /// Zeitpunkt auf ein Frame genau ablesen lässt.
    fn klicks(abstand_s: f64, erster_s: f64, frames: usize) -> TrackPuffer {
        let mut pcm = vec![0.0f32; frames * 2];
        let mut k = 0usize;
        loop {
            let s = erster_s + k as f64 * abstand_s;
            let start = (s * f64::from(RATE)).round() as usize;
            if start >= frames {
                break;
            }
            for n in start..(start + 64).min(frames) {
                pcm[n * 2] = 0.9;
                pcm[n * 2 + 1] = 0.9;
            }
            k += 1;
        }
        TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, RATE, frames)
    }

    /// Wo die Klicks der gedehnten Ausgabe liegen, in Sekunden.
    fn klickzeiten(t: &TrackPuffer, schwelle: f32) -> Vec<f64> {
        let mut heraus = Vec::new();
        let mut drin = false;
        for i in 0..t.frames() {
            let a = t.frame(i).0.abs();
            if a > schwelle && !drin {
                heraus.push(i as f64 / f64::from(RATE));
                drin = true;
            } else if a <= schwelle * 0.5 {
                drin = false;
            }
        }
        heraus
    }

    /// Die Grundfrequenz über Nulldurchgänge — grob, aber unbestechlich.
    /// Dieselbe Messung wie in `wsola.rs`, und aus demselben Grund.
    fn frequenz(t: &TrackPuffer, von: usize, bis: usize) -> f64 {
        let mut durchgaenge = 0;
        let mut vorher = t.frame(von).0;
        for i in (von + 1)..bis {
            let jetzt = t.frame(i).0;
            if (vorher < 0.0) != (jetzt < 0.0) {
                durchgaenge += 1;
            }
            vorher = jetzt;
        }
        durchgaenge as f64 * f64::from(RATE) / (2.0 * (bis - von) as f64)
    }

    #[test]
    fn die_grenze_steht_an_einer_stelle() {
        // Innerhalb des Fensters bleibt der Wert stehen ...
        assert_eq!(dehnung_sauber(1.032258), 1.032258);
        // Genau auf der Grenze - und das geht nur mit der Rundungsluft:
        // `(1,08 - 1,0).abs()` ist 0,080000000000000071.
        assert_eq!(dehnung_sauber(1.08), 1.08);
        assert_eq!(dehnung_sauber(0.92), 0.92);
        // Kontrolle: Einen Hauch weiter draussen wird nicht gedehnt.
        assert_eq!(dehnung_sauber(1.0801), 1.0);
        assert_eq!(dehnung_sauber(0.9199), 1.0);
        // Und die Rundungsluft ist Luft, keine Tuer: 1e-5 daneben faellt
        // durch, 1e-7 nicht.
        assert_eq!(dehnung_sauber(1.08 + 1e-5), 1.0);
        assert_eq!(dehnung_sauber(1.08 + 1e-7), 1.08 + 1e-7);
        // ... und ausserhalb wird nicht geklemmt, sondern gar nicht gedehnt.
        // Klemmen hiesse, ein 150er Stück mit 8 % zu dehnen und zu
        // behaupten, es liege jetzt richtig.
        assert_eq!(dehnung_sauber(1.2097), 1.0);
        assert_eq!(dehnung_sauber(0.5), 1.0);
        assert_eq!(dehnung_sauber(f64::NAN), 1.0);
        assert_eq!(dehnung_sauber(0.0), 1.0);
        assert_eq!(dehnung_sauber(-1.03), 1.0);
        assert_eq!(dehnung_sauber(f64::INFINITY), 1.0);
        // Der Schluessel faellt fuer alles Ungueltige auf denselben Wert.
        assert_eq!(schluessel(f64::NAN), schluessel(1.0));
        assert_ne!(schluessel(1.032258), schluessel(1.0));
    }

    #[test]
    fn bei_eins_kommt_derselbe_puffer_zurueck() {
        // Die Zusicherung, an der die Abwaertskompatibilitaet haengt: keine
        // Kopie, kein Rechnen, derselbe Zeiger.
        let t: GeteilterTrack = Arc::new(sinus(440.0, 4_800));
        let zurueck = quelle_fuer(Arc::clone(&t), 1.0);
        assert!(Arc::ptr_eq(&t, &zurueck));
        // Und ebenso, wenn die Dehnung zu weit weg ist.
        let zurueck = quelle_fuer(Arc::clone(&t), 1.5);
        assert!(Arc::ptr_eq(&t, &zurueck));
        // Kontrolle: innerhalb des Fensters kommt ein anderer Puffer.
        let anders = quelle_fuer(Arc::clone(&t), 1.032258);
        assert!(!Arc::ptr_eq(&t, &anders));
    }

    #[test]
    fn laufende_dehnung_reagiert_auf_abbruch() {
        let ein = sinus(440.0, 4_800);
        let pruefungen = std::cell::Cell::new(0usize);
        let ergebnis = dehne_mit_abbruch(&ein, 1.05, || {
            let naechste = pruefungen.get() + 1;
            pruefungen.set(naechste);
            naechste >= 4
        });

        assert!(matches!(ergebnis, Err(Dehnabbruch)));
        assert!(
            pruefungen.get() >= 4,
            "der Abbruch wurde nicht innerhalb der Rechenschleife geprueft"
        );
    }

    #[test]
    fn die_laenge_folgt_der_dehnung() {
        // 2 s Quelle, 128 -> 124 bpm.
        let ein = sinus(220.0, RATE as usize * 2);
        let d = 128.0 / 124.0;
        let aus = dehne(&ein, d);
        let erwartet = (ein.frames() as f64 * d).round() as usize;
        assert_eq!(
            aus.frames(),
            erwartet,
            "die Laenge ist gerechnet, nicht gemessen"
        );
        assert_eq!(
            aus.abtastrate(),
            RATE,
            "die Rate bleibt, nur die Zeit dehnt sich"
        );
        assert_eq!(aus.kanaele(), 2);
        // Und andersherum: 124 -> 128 macht kuerzer.
        let kurz = dehne(&ein, 124.0 / 128.0);
        assert!(
            kurz.frames() < ein.frames(),
            "{} >= {}",
            kurz.frames(),
            ein.frames()
        );
    }

    #[test]
    fn die_tonhoehe_bleibt() {
        // Das ist der ganze Sinn: laenger, aber nicht tiefer. Ein 440-Hz-Sinus
        // bei 1,032258 gedehnt hat weiterhin 440 Hz - eine Umrechnung ueber
        // die Abtastrate haette 426 Hz ergeben.
        let ein = sinus(440.0, RATE as usize * 2);
        let aus = dehne(&ein, 128.0 / 124.0);
        // Ab 5000 Frames: das Einschwingen des ersten Fensters ist vorbei.
        let f = frequenz(&aus, 5_000, aus.frames() - 1_000);
        assert!((f - 440.0).abs() < 5.0, "Frequenz {f} statt 440");
        // Kontrolle: Reines Umrechnen der Rate wuerde die Tonhoehe senken -
        // um 440/1,032258 = 426,25 Hz. Diese Zahl darf nicht herauskommen.
        assert!(
            (f - 426.25).abs() > 5.0,
            "das klingt nach Varispeed, nicht nach WSOLA"
        );
    }

    #[test]
    fn die_klicks_landen_auf_dem_neuen_tempo() {
        let abstand = 60.0 / 128.0 / 2.0; // 0,234375 s - Achtel, damit in 4 s
        let ein = klicks(abstand, 0.2, RATE as usize * 4);
        let vorher = klickzeiten(&ein, 0.5);
        assert!(vorher.len() >= 8, "zu wenige Klicks: {}", vorher.len());

        let d = 128.0 / 124.0;
        let aus = dehne(&ein, d);
        let nachher = klickzeiten(&aus, 0.35);
        assert!(
            nachher.len() >= 8,
            "nach dem Dehnen nur {} Klicks",
            nachher.len()
        );

        // Der Abstand ist der Quellabstand mal Dehnung.
        let n = nachher.len().min(vorher.len());
        let strecke_aus = nachher[n - 2] - nachher[1];
        let strecke_ein = vorher[n - 2] - vorher[1];
        let gemessen = strecke_aus / (n - 3) as f64;
        let soll = abstand * d;
        assert!(
            (gemessen - soll).abs() < 0.002,
            "Klickabstand {gemessen} s statt {soll} s (vorher {} s)",
            strecke_ein / (n - 3) as f64
        );
        // Kontrolle: Ohne Dehnung steht derselbe Abstand still.
        let gleich = dehne(&ein, 1.0000001);
        let steht = klickzeiten(&gleich, 0.35);
        let m = steht.len().min(vorher.len());
        let ohne = (steht[m - 2] - steht[1]) / (m - 3) as f64;
        assert!(
            (ohne - abstand).abs() < 0.002,
            "ohne Dehnung {ohne} s statt {abstand} s"
        );
    }

    #[test]
    fn der_quellstart_wird_mitgedehnt() {
        // Eine Quellsekunde ist in der gedehnten Kopie `dehnung` Sekunden.
        let d = 128.0 / 124.0;
        assert!((quelle_start(2.0, d) - 2.0 * d).abs() < 1e-12);
        // Und ohne Dehnung bleibt sie, was sie ist - auch bei einem Wert,
        // der zu weit weg ist.
        assert_eq!(quelle_start(2.0, 1.0), 2.0);
        assert_eq!(quelle_start(2.0, 1.5), 2.0);
        assert_eq!(quelle_start(0.0, d), 0.0);
    }

    #[test]
    fn acht_gleiche_warp_clips_laden_nur_einmal() {
        let t: GeteilterTrack = Arc::new(sinus(220.0, 4_800));
        let pfad = std::path::Path::new("C:/musik/a.wav");
        let mut s = Dehnspeicher::neu();
        let mut geladen = 0;
        let mut clips = Vec::new();
        for _ in 0..8 {
            clips.push(
                s.hole_mit(pfad, 1.03, || {
                    geladen += 1;
                    Ok::<_, ()>(Arc::clone(&t))
                })
                .unwrap(),
            );
        }
        assert_eq!(
            geladen, 1,
            "ein Cachetreffer darf den Loader nicht aufrufen"
        );
        assert_eq!(s.anzahl(), 1);
        assert!(clips.iter().all(|t| Arc::ptr_eq(&clips[0], t)));
    }

    #[test]
    fn verschiedene_faktoren_haben_eigene_eintraege() {
        let t: GeteilterTrack = Arc::new(sinus(220.0, 4_800));
        let pfad = std::path::Path::new("C:/musik/a.wav");
        let mut s = Dehnspeicher::neu();
        let mut geladen = 0;
        let mut lade = || {
            geladen += 1;
            Ok::<_, ()>(Arc::clone(&t))
        };
        let a = s.hole_mit(pfad, 1.03, &mut lade).unwrap();
        let b = s.hole_mit(pfad, 1.05, &mut lade).unwrap();
        let c = s.hole_mit(pfad, 1.03, &mut lade).unwrap();
        assert_eq!(geladen, 2);
        assert!(!Arc::ptr_eq(&a, &b));
        assert!(Arc::ptr_eq(&a, &c));
        assert_eq!(s.anzahl(), 2);
    }

    #[test]
    fn ladefehler_belegt_keinen_cacheeintrag() {
        let pfad = std::path::Path::new("C:/musik/a.wav");
        let mut s = Dehnspeicher::neu();
        assert_eq!(
            s.hole_mit(pfad, 1.03, || Err("Quelle nicht lesbar"))
                .unwrap_err(),
            "Quelle nicht lesbar"
        );
        assert_eq!(s.anzahl(), 0);
        let t = s
            .hole_mit(pfad, 1.03, || Ok::<_, &str>(Arc::new(sinus(220.0, 4_800))))
            .unwrap();
        assert_eq!(s.anzahl(), 1);
        let treffer = s
            .hole_mit(pfad, 1.03, || Err("Treffer darf nicht neu laden"))
            .unwrap();
        assert!(Arc::ptr_eq(&t, &treffer));
    }

    #[test]
    fn ohne_warp_bleibt_der_loader_ungecached() {
        let t: GeteilterTrack = Arc::new(sinus(220.0, 480));
        let pfad = std::path::Path::new("C:/musik/a.wav");
        let mut s = Dehnspeicher::neu();
        let mut geladen = 0;
        for d in [1.0, 1.0, f64::NAN, 1.5] {
            let roh = s
                .hole_mit(pfad, d, || {
                    geladen += 1;
                    Ok::<_, ()>(Arc::clone(&t))
                })
                .unwrap();
            assert!(Arc::ptr_eq(&roh, &t));
        }
        assert_eq!(geladen, 4);
        assert_eq!(s.anzahl(), 0);
    }

    #[test]
    fn cacheausgabe_bleibt_bitgleich_zur_direkten_dehnung() {
        let pfad = std::path::Path::new("C:/musik/a.wav");
        let stereo: GeteilterTrack = Arc::new(sinus(220.0, 4_800));
        let mono = Arc::new(TrackPuffer::aus_samples(
            vec![0.25; 4_800].into_boxed_slice(),
            1,
            RATE,
            4_800,
        ));
        for t in [stereo, mono] {
            let mut s = Dehnspeicher::neu();
            for d in [0.92, 1.03, 1.08] {
                let erwartet = quelle_fuer(Arc::clone(&t), d);
                for _ in 0..2 {
                    let aus = s.hole_mit(pfad, d, || Ok::<_, ()>(Arc::clone(&t))).unwrap();
                    assert_eq!(aus.frames(), erwartet.frames());
                    assert_eq!(aus.kanaele(), erwartet.kanaele());
                    assert_eq!(aus.abtastrate(), erwartet.abtastrate());
                    for n in 0..aus.frames() {
                        let (l, r) = aus.frame(n);
                        let (el, er) = erwartet.frame(n);
                        assert_eq!((l.to_bits(), r.to_bits()), (el.to_bits(), er.to_bits()));
                    }
                }
            }
        }
    }

    #[test]
    fn ein_neuer_bounce_laesst_die_alte_fassung_zurueck() {
        let pfad = std::path::Path::new("C:/musik/a.wav");
        let mut erster = Dehnspeicher::neu();
        let alt = erster
            .hole_mit(pfad, 1.03, || Ok::<_, ()>(Arc::new(sinus(220.0, 4_800))))
            .unwrap();
        let im_lauf = erster
            .hole_mit(pfad, 1.03, || Ok::<_, ()>(Arc::new(sinus(880.0, 4_800))))
            .unwrap();
        assert!(
            Arc::ptr_eq(&alt, &im_lauf),
            "erste erfolgreiche Fassung je Lauf"
        );
        let mut zweiter = Dehnspeicher::neu();
        let neu = zweiter
            .hole_mit(pfad, 1.03, || Ok::<_, ()>(Arc::new(sinus(880.0, 4_800))))
            .unwrap();
        assert!(!Arc::ptr_eq(&alt, &neu));
        assert!((0..neu.frames()).any(|n| alt.frame(n) != neu.frame(n)));
    }

    /// Ein Ausschnitt der Quelle ab `von_frames`, als eigener Puffer.
    fn ausschnitt(t: &TrackPuffer, von: usize, laenge: usize) -> TrackPuffer {
        let mut pcm = Vec::with_capacity(laenge * 2);
        for n in 0..laenge {
            let (l, r) = t.frame(von + n);
            pcm.push(l);
            pcm.push(r);
        }
        TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, t.abtastrate(), laenge)
    }

    /// Warum `dehne` die ganze Quelle rechnet, obwohl das teuer ist.
    ///
    /// Der naheliegende Sparweg - nur den Ausschnitt dehnen, den der Clip liest - ist
    /// keine Optimierung, sondern eine Klangaenderung.
    ///
    /// WSOLA sucht sich seinen naechsten Block nach dem, was es zuletzt ausgegeben hat.
    #[test]
    fn ein_ausschnitt_ist_nicht_dasselbe_wie_die_volle_dehnung() {
        let d = 128.0 / 124.0;
        let ein = sinus(220.0, RATE as usize * 6);
        let voll = dehne(&ein, d);

        let von = RATE as usize * 2;
        let laenge = RATE as usize * 2;
        let teil = dehne(&ausschnitt(&ein, von, laenge), d);

        // Wo derselbe Abschnitt in der vollen Dehnung liegt.
        let versatz = ((von as f64) * d).round() as usize;
        let mut groesste = 0.0f32;
        let mut summe = 0.0f64;
        let n = teil.frames().min(voll.frames() - versatz);
        // Ab 1024: Das Aufblenden des ersten Fensters ist vorbei.
        for k in 1024..n {
            let ab = (teil.frame(k).0 - voll.frame(versatz + k).0).abs();
            if ab > groesste {
                groesste = ab;
            }
            summe += f64::from(ab) * f64::from(ab);
        }
        let rms = (summe / (n - 1024) as f64).sqrt();

        assert!(
            rms > 0.3,
            "unerwartet aehnlich (RMS {rms}, groesste {groesste})"
        );

        // Kontrolle: Zweimal derselbe Lauf ist Bit fuer Bit gleich - der
        // Melder misst also die Startstelle und nicht das Rauschen des
        // Verfahrens.
        let noch_mal = dehne(&ausschnitt(&ein, von, laenge), d);
        for k in 0..teil.frames() {
            assert_eq!(
                teil.frame(k),
                noch_mal.frame(k),
                "derselbe Startpunkt muss dasselbe Ergebnis geben (Frame {k})"
            );
        }
    }

    /// Der Anfang jedes Dehnlaufs blendet auf.
    ///
    /// An der Kante eines Clips ist das harmlos - dort liegt ohnehin die 5-ms-Huelle.
    /// Mitten in einem geteilten Clip waere es ein Loch: Genau dahin kaeme es, wenn
    /// jedes Stueck seinen eigenen Ausschnitt dehnte.
    #[test]
    fn der_anfang_eines_dehnlaufs_blendet_auf() {
        let d = 128.0 / 124.0;
        let ein = sinus(220.0, RATE as usize * 2);
        let aus = dehne(&ein, d);
        let leise: f64 = (0..256)
            .map(|k| f64::from(aus.frame(k).0.abs()))
            .sum::<f64>()
            / 256.0;
        let mitte: f64 = (24_000..24_256)
            .map(|k| f64::from(aus.frame(k).0.abs()))
            .sum::<f64>()
            / 256.0;
        assert!(
            leise < mitte * 0.6,
            "der Anfang sollte deutlich leiser sein: {leise} gegen {mitte}"
        );
    }

    #[test]
    fn eine_leere_quelle_stuerzt_nicht_ab() {
        let leer = TrackPuffer::aus_samples(Vec::new().into_boxed_slice(), 2, RATE, 0);
        let aus = dehne(&leer, 1.03);
        assert_eq!(aus.frames(), 0);
        // Und eine Monoquelle wird Stereo, ohne die Laenge zu verlieren.
        let mono = TrackPuffer::aus_samples(vec![0.25f32; 480].into_boxed_slice(), 1, RATE, 480);
        let aus = dehne(&mono, 1.05);
        assert_eq!(aus.kanaele(), 2);
        assert_eq!(aus.frames(), 504);
    }
}
