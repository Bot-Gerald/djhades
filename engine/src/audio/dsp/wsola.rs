//! Zeitdehnung ohne Tonhöhenänderung — WSOLA (Waveform Similarity
//! Overlap-Add) nach Verhelst & Roelands, ICASSP 1993.
//!
//! Läuft im Audio-Callback. Alle Puffer entstehen beim Aufbau.
//!
//! ## Wofür
//!
//! Ohne Zeitdehnung sind Tempo und Tonhöhe eine einzige Zahl: Wer schneller liest,
//! liest auch höher. Key-Lock löst diese Kopplung — der Track läuft schneller und
//! klingt trotzdem gleich.

/// Die Sprungweite am Ausgang, in Frames.
///
/// 512 bei 48 kHz sind gut 10 ms. Kürzer wird die Suche teuer und das Fenster
/// zu kurz für tiefe Töne; länger verschmiert es Transienten hörbar.
const HS: usize = 512;

/// Die Fensterlänge. Doppelt so lang wie die Sprungweite — so überlappt jedes
/// Fenster genau mit seinem Nachbarn, und die Fensterfunktion summiert sich
/// zu eins.
const FENSTER: usize = HS * 2;

/// Wie weit das Eingangsfenster von seiner Sollstelle abweichen darf.
///
/// Bei 48 kHz sind 512 Frames rund 10 ms — genug, um bei jeder Tonhöhe über
/// 100 Hz mindestens eine ganze Periode zu verschieben.
const TOLERANZ: usize = 512;

/// Er muss die Fensterlänge, die Toleranz nach beiden Seiten und den
/// grössten Analysesprung fassen. Grosszügig gerechnet und aufgerundet: Der
/// Speicher ist einmalig und billig, ein Unterlauf wäre ein Aussetzer.
const PUFFER: usize = FENSTER + TOLERANZ * 2 + HS * 8;

/// Abstand zweier Kandidaten der Suche, in Frames ([`Wsola::suche_anfang`]): bei 48 kHz 0,08 ms.
const SUCHSCHRITT: usize = 4;
/// Abstand zweier Stützstellen der Ähnlichkeit ([`Wsola::aehnlichkeit`]): jedes achte Sample der ersten Fensterhälfte.
const STUETZABSTAND: usize = 8;
/// Stützstellen je Kandidat: 64.
const STUETZSTELLEN: usize = HS / STUETZABSTAND;
/// Kandidaten im ganzen Toleranzbereich `soll ± TOLERANZ`: 257.
const KANDIDATEN_MAX: usize = TOLERANZ * 2 / SUCHSCHRITT + 1;
/// Jeder hat seine eigenen zwei Summen in seiner eigenen Spur; Reihenfolge und Rundung je Kandidat bleiben die der
/// Einzelrechnung.
const SPUREN: usize = 8;
/// Die Monosummen des Suchbereichs im Raster [`SUCHSCHRITT`]: Kandidat `c`, Stützstelle `k` liest den Eintrag
/// `c + k · STUETZABSTAND / SUCHSCHRITT`. Aufgerundet auf ganze Spurgruppen, damit die letzte Gruppe ohne Prüfung liest.
const SUCHREIHE: usize =
    KANDIDATEN_MAX.div_ceil(SPUREN) * SPUREN + (STUETZSTELLEN - 1) * (STUETZABSTAND / SUCHSCHRITT);
const _: () =
    assert!(STUETZABSTAND.is_multiple_of(SUCHSCHRITT) && TOLERANZ.is_multiple_of(SUCHSCHRITT));

/// Der grösste Dehnungsfaktor. Darüber wird der Analysesprung grösser als das
/// Fenster, und es entstehen hörbare Lücken.
pub const S_MAX: f64 = 4.0;
/// Der kleinste. Darunter wird derselbe Ausschnitt so oft wiederholt, dass es
/// flattert.
pub const S_MIN: f64 = 0.25;

/// Der größte Nachschub, den [`Wsola::braucht`] bei einem Tempo auf einmal verlangt, in Eingangsframes
/// (`tempo = 1 / s`, das Tempo des Decks mit Key-Lock): ein Analysesprung `HS · tempo`, aufgerundet, plus die
/// Suchtoleranz [`TOLERANZ`], die erst der zweite Block mitzählt (`naechster_anfang_max`) — mindestens aber
/// der Anlauf, das ganze Fenster ([`FENSTER`]) des ersten Blocks. Tempi über `1 / S_MIN` klemmt
/// [`Wsola::setze_dehnung`]; die Formel klemmt ebenso.
///
/// Dass die Formel das Verlangte trifft, belegt `der_bedarf_folgt_der_formel_bei_jedem_tempo`.
pub const fn bedarf_je_block_max(tempo: f64) -> usize {
    let tempo = if tempo > 1.0 / S_MIN {
        1.0 / S_MIN
    } else {
        tempo
    };
    let sprung = HS as f64 * tempo;
    let ganz = sprung as usize;
    let aufgerundet = if (ganz as f64) < sprung {
        ganz + 1
    } else {
        ganz
    };
    let nachschub = aufgerundet + TOLERANZ;
    if nachschub > FENSTER {
        nachschub
    } else {
        FENSTER
    }
}

/// Nur im Test: welchen Weg die Suche nimmt. Die Vorgabe ist der Weg des Betriebs; die anderen zwei braucht die
/// Messung des Callbacks bei sechzehn Decks — `WieVorher` als Kontrolle, `Aus` für die Zerlegung (der Dehner ohne
/// Suche: was Nachschub, Fenster und Kopien allein kosten; der Ton ist dann ein anderer). Je Faden, damit parallel
/// laufende Tests einander nicht umstellen.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Suchweg {
    Spuren,
    WieVorher,
    Aus,
}

#[cfg(test)]
thread_local! {
    pub(crate) static SUCHWEG: std::cell::Cell<Suchweg> = const { std::cell::Cell::new(Suchweg::Spuren) };
}

/// Zeitdehnung eines Stereosignals, ohne die Tonhöhe zu ändern.
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct Wsola {
    /// Eingangs-Ringpuffer je Kanal. Beim Aufbau angelegt.
    ein: [Vec<f32>; 2],
    geschrieben: u64,

    /// Ausgangspuffer für den gerade zusammengesetzten Block.
    aus: [Vec<f32>; 2],
    gelesen: usize,
    gefuellt: usize,

    /// Die Fensterfunktion. Einmal gerechnet, danach nur gelesen.
    fenster: Vec<f32>,

    /// Der Sollzeiger im Eingang, in Frames. Bruchteil bleibt erhalten —
    /// bei `s = 1,5` ist `Ha` keine ganze Zahl.
    soll: f64,
    /// Nominaler Start und Faktor des bereits gebauten Ausgabeblocks.
    /// Ein Tempowechsel darf seine schon gerechneten Frames nicht umdatieren.
    block_soll: f64,
    block_s: f64,
    /// Wo das zuletzt genommene Fenster wirklich anfing.
    letzter: u64,
    laeuft: bool,

    /// Der Dehnungsfaktor.
    s: f64,
}

impl Wsola {
    pub fn neu() -> Self {
        // Ein Sinusfenster (`sin²` über die Fensterlänge): Zwei um `Hs`
        // versetzte Kopien summieren sich exakt zu eins, sonst pumpte die
        // Lautstärke im Takt der Blöcke.
        let fenster = (0..FENSTER)
            .map(|n| {
                let x = std::f32::consts::PI * n as f32 / FENSTER as f32;
                x.sin() * x.sin()
            })
            .collect();
        Self {
            ein: [vec![0.0; PUFFER], vec![0.0; PUFFER]],
            geschrieben: 0,
            aus: [vec![0.0; FENSTER], vec![0.0; FENSTER]],
            gelesen: 0,
            gefuellt: 0,
            fenster,
            soll: 0.0,
            block_soll: 0.0,
            block_s: 1.0,
            letzter: 0,
            laeuft: false,
            s: 1.0,
        }
    }

    /// Setzt den Dehnungsfaktor. `1,0` gibt das Eingangssignal unverändert.
    ///
    /// Grösser als 1 heisst länger (langsamer), kleiner heisst kürzer.
    pub fn setze_dehnung(&mut self, s: f64) {
        self.s = s.clamp(S_MIN, S_MAX);
    }

    /// Der Analysepfad stellt seinen Sollzeiger nur zwischen zwei vollständig ausgegebenen Blöcken.
    pub(crate) fn an_blockanfang(&self) -> bool {
        self.gelesen >= self.gefuellt
    }

    /// Sämtliche beim Aufbau angelegten PCM-/Fenstervektoren, für das echte Jobbudget.
    pub(crate) const fn arbeitsbytes() -> u64 {
        ((2 * PUFFER + 3 * FENSTER) * size_of::<f32>()) as u64
    }

    /// Nur der Offline-Warp steuert absolute Positionen; ein teilweise gelesener Block bleibt unverändert.
    pub(crate) fn naechster_block_bei(&mut self, quelle_frame: f64) {
        if self.gelesen >= self.gefuellt && quelle_frame.is_finite() && quelle_frame >= 0.0 {
            self.soll = quelle_frame;
        }
    }

    /// Wirft alles weg. Nach einem Sprung im Track muss das sein, sonst klebt
    /// die alte Stelle an der neuen.
    pub fn leere(&mut self) {
        for p in &mut self.ein {
            p.fill(0.0);
        }
        for p in &mut self.aus {
            p.fill(0.0);
        }
        self.geschrieben = 0;
        self.gelesen = 0;
        self.gefuellt = 0;
        self.soll = 0.0;
        self.block_soll = 0.0;
        self.block_s = 1.0;
        self.letzter = 0;
        self.laeuft = false;
    }

    /// Schiebt einen Eingangsframe hinein.
    #[inline]
    pub fn schiebe(&mut self, links: f32, rechts: f32) {
        let i = (self.geschrieben % PUFFER as u64) as usize;
        self.ein[0][i] = links;
        self.ein[1][i] = rechts;
        self.geschrieben += 1;
    }

    /// Wie viele Eingangsframes noch fehlen, bevor der nächste Block gebaut
    /// werden kann. 0 heisst: [`Self::hole`] liefert sofort.
    ///
    /// Der Aufrufer schiebt so lange nach, bis hier 0 steht.
    #[inline]
    pub fn braucht(&self) -> usize {
        if self.gelesen < self.gefuellt {
            return 0;
        }
        // Für den nächsten Block wird bis `anfang + FENSTER` gelesen, und die
        // Suche darf bis `+ TOLERANZ` darüber hinausgehen.
        let noetig = self.naechster_anfang_max() + FENSTER as u64;
        noetig.saturating_sub(self.geschrieben) as usize
    }

    /// Die grösste Stelle, an der der nächste Block anfangen könnte.
    ///
    /// Die Suchtoleranz zählt erst ab dem zweiten Block mit; der erste braucht nur sein Fenster
    /// (`der_erste_block_braucht_nur_sein_fenster_und_der_ton_bleibt_bitgleich`).
    #[inline]
    fn naechster_anfang_max(&self) -> u64 {
        let soll = self.soll.max(0.0) as u64;
        if self.laeuft {
            soll + TOLERANZ as u64
        } else {
            soll
        }
    }

    #[inline]
    pub(crate) fn eingangsframes(&self) -> u64 {
        self.geschrieben
    }

    /// Nominale Eingangszeit bis einschliesslich des zuletzt ausgegebenen Frames.
    /// Suchversatz und neuer Wunschfaktor aendern den gebauten Block nicht.
    #[inline]
    pub(crate) fn ausgegebene_quellzeit(&self) -> Option<f64> {
        self.laeuft
            .then(|| self.block_soll + self.gelesen as f64 / self.block_s)
    }

    /// Nominale noch auszugebende Frames bis zur Eingangszeit des EOF.
    /// Der bereits gebaute Block behält seinen Faktor; erst der nächste
    /// Block benutzt `s`. Keine Quelllesung und keine Änderung des Dehners.
    pub(crate) fn rest_ausgabe_bis(&self, ende: f64) -> Option<u64> {
        if !ende.is_finite() || ende < 0.0 || !self.s.is_finite() || self.s <= 0.0 {
            return None;
        }
        let rest = if self.gelesen < self.gefuellt {
            let jetzt = self.block_soll + self.gelesen as f64 / self.block_s;
            let block_ende = self.block_soll + self.gefuellt as f64 / self.block_s;
            if ende <= block_ende {
                ((ende - jetzt).max(0.0) * self.block_s).ceil()
            } else {
                (self.gefuellt - self.gelesen) as f64
                    + ((ende - self.soll).max(0.0) * self.s).ceil()
            }
        } else {
            ((ende - self.soll).max(0.0) * self.s).ceil()
        };
        (rest.is_finite() && rest >= 0.0 && rest < u64::MAX as f64).then_some(rest as u64)
    }

    /// Holt den nächsten Ausgangsframe.
    ///
    /// Nur aufrufen, wenn [`Self::braucht`] 0 meldet — sonst kommt Stille.
    #[inline]
    pub fn hole(&mut self) -> (f32, f32) {
        if self.gelesen >= self.gefuellt {
            if self.braucht() > 0 {
                return (0.0, 0.0);
            }
            self.baue_block();
        }
        let i = self.gelesen;
        self.gelesen += 1;
        (self.aus[0][i], self.aus[1][i])
    }

    /// Setzt den nächsten Block aus zwei überlappenden Fenstern zusammen.
    fn baue_block(&mut self) {
        // Die erste Hälfte des vorigen Blocks ist ausgegeben; ihre zweite
        // Hälfte bleibt stehen und wird jetzt mit dem neuen Fenster
        // überlagert. Deshalb wird um `HS` nach vorn geschoben.
        self.aus[0].copy_within(HS.., 0);
        self.aus[1].copy_within(HS.., 0);
        for k in 0..2 {
            self.aus[k][HS..].fill(0.0);
        }

        let anfang = self.suche_anfang();
        // Das Fenster liegt im Ring an einem Stück oder an zweien (am Umlauf): zwei lineare Abschnitte statt eines
        // Modulos je Frame.
        let start = (anfang % PUFFER as u64) as usize;
        let vorn = (PUFFER - start).min(FENSTER);
        for (aus, ein) in self.aus.iter_mut().zip(self.ein.iter()) {
            let (aus_vorn, aus_hinten) = aus.split_at_mut(vorn);
            for ((o, &e), &w) in aus_vorn
                .iter_mut()
                .zip(&ein[start..start + vorn])
                .zip(&self.fenster[..vorn])
            {
                *o += e * w;
            }
            for ((o, &e), &w) in aus_hinten
                .iter_mut()
                .zip(&ein[..FENSTER - vorn])
                .zip(&self.fenster[vorn..])
            {
                *o += e * w;
            }
        }

        self.block_soll = self.soll;
        self.block_s = self.s;
        self.letzter = anfang;
        self.laeuft = true;
        // Vom Soll, nicht vom Treffer: Sonst summiert sich der gefundene
        // Versatz auf und das Tempo driftet über Minuten weg.
        self.soll += HS as f64 / self.s;
        self.gelesen = 0;
        self.gefuellt = HS;
    }

    /// Sucht im Toleranzbereich die Stelle, die am besten an das zuletzt
    /// genommene Fenster anschliesst.
    fn suche_anfang(&self) -> u64 {
        let soll = self.soll.max(0.0) as u64;
        if !self.laeuft {
            return soll;
        }

        // Die natürliche Fortsetzung: dasselbe Fenster, um `HS` weiter.
        let ziel = self.letzter + HS as u64;

        // Liegt sie genau auf dem Soll, ist die Suche beweisbar überflüssig.
        //
        // [`Self::aehnlichkeit`] ist `Summe(x*y) / Wurzel(Summe(x*x))` mit `y` am Ziel und
        // `x` am Kandidaten.
        if ziel == soll {
            return soll;
        }

        #[cfg(test)]
        match SUCHWEG.with(std::cell::Cell::get) {
            Suchweg::Spuren => {}
            Suchweg::WieVorher => return self.suche_wie_vorher(soll, ziel),
            Suchweg::Aus => return soll,
        }
        self.suche_in_spuren(soll, ziel)
    }

    /// Die Suche über den Toleranzbereich, acht Kandidaten nebeneinander.
    ///
    /// Sie rechnet für jeden Kandidaten dieselben Zahlen in derselben Reihenfolge wie [`Self::aehnlichkeit`] —
    /// dieselbe Monosumme `links + rechts` je Stützstelle, dieselben zwei Summen `Σ x·y` und `Σ x·x`, Stützstelle für
    /// Stützstelle von vorn nach hinten, kein FMA, keine Umordnung, dieselbe Normierung und derselbe Vergleich mit
    /// strengem `>` in aufsteigender Kandidatenfolge. Das Ergebnis ist darum bitgleich zur Einzelrechnung
    /// (`die_spurensuche_findet_in_jedem_block_dasselbe_wie_die_einzelrechnung`, der Ton dazu
    /// `der_ton_bleibt_mit_der_spurensuche_bitgleich`).
    fn suche_in_spuren(&self, soll: u64, ziel: u64) -> u64 {
        let von = soll.saturating_sub(TOLERANZ as u64);
        let bis = soll + TOLERANZ as u64;
        // In Schritten von vier: Bei 48 kHz sind das 0,08 ms. Feiner bringt
        // hörbar nichts und kostet das Vierfache an Rechenzeit.
        let kandidaten = ((bis - von) / SUCHSCHRITT as u64) as usize + 1;
        let ring = PUFFER as u64;
        let mono = |frame: u64| {
            let i = (frame % ring) as usize;
            self.ein[0][i] + self.ein[1][i]
        };
        let mut y = [0.0f32; STUETZSTELLEN];
        for (k, wert) in y.iter_mut().enumerate() {
            *wert = mono(ziel + (k * STUETZABSTAND) as u64);
        }
        let versatz = STUETZABSTAND / SUCHSCHRITT;
        let mut x = [0.0f32; SUCHREIHE];
        for (m, wert) in x
            .iter_mut()
            .take(kandidaten + (STUETZSTELLEN - 1) * versatz)
            .enumerate()
        {
            *wert = mono(von + (m * SUCHSCHRITT) as u64);
        }

        let mut beste = soll;
        let mut bester_wert = f32::NEG_INFINITY;
        let mut gruppe = 0;
        while gruppe < kandidaten {
            let mut summe = [0.0f32; SPUREN];
            let mut energie = [0.0f32; SPUREN];
            for (k, &yk) in y.iter().enumerate() {
                let anfang = gruppe + k * versatz;
                let Some(xs) = x.get(anfang..anfang + SPUREN) else {
                    return soll;
                };
                for ((s, e), &xv) in summe.iter_mut().zip(energie.iter_mut()).zip(xs) {
                    *s += xv * yk;
                    *e += xv * xv;
                }
            }
            for (spur, (&s, &e)) in summe
                .iter()
                .zip(energie.iter())
                .take(kandidaten - gruppe)
                .enumerate()
            {
                let wert = if e <= 1e-12 { 0.0 } else { s / e.sqrt() };
                if wert > bester_wert {
                    bester_wert = wert;
                    beste = von + ((gruppe + spur) * SUCHSCHRITT) as u64;
                }
            }
            gruppe += SPUREN;
        }
        beste
    }

    #[cfg(test)]
    fn suche_wie_vorher(&self, soll: u64, ziel: u64) -> u64 {
        let von = soll.saturating_sub(TOLERANZ as u64);
        let bis = soll + TOLERANZ as u64;

        let mut beste = soll;
        let mut bester_wert = f32::NEG_INFINITY;
        let mut a = von;
        while a <= bis {
            let wert = self.aehnlichkeit(a, ziel);
            if wert > bester_wert {
                bester_wert = wert;
                beste = a;
            }
            a += SUCHSCHRITT as u64;
        }
        beste
    }

    /// Wie ähnlich sich zwei Ausschnitte sind — Kreuzkorrelation über die
    /// Überlappung, auf die Energie normiert.
    ///
    /// Ohne die Normierung gewinnt schlicht die lauteste Stelle: An einem
    /// Anschlag rastete die Suche sonst immer auf denselben Punkt ein.
    #[cfg(test)]
    #[inline]
    fn aehnlichkeit(&self, a: u64, ziel: u64) -> f32 {
        let mut summe = 0.0f32;
        let mut energie = 0.0f32;
        // Nur über die erste Fensterhälfte: Dort klebt der neue Ausschnitt
        // an der zweiten Hälfte des vorigen.
        let mut n = 0;
        while n < HS {
            let i = ((a + n as u64) % PUFFER as u64) as usize;
            let j = ((ziel + n as u64) % PUFFER as u64) as usize;
            // Mono-Summe: Ein Stereobild, das links und rechts verschieden
            // klebt, gibt es nicht - beide Kanäle müssen denselben Versatz
            // bekommen, sonst wandert die Phase zwischen ihnen.
            let x = self.ein[0][i] + self.ein[1][i];
            let y = self.ein[0][j] + self.ein[1][j];
            summe += x * y;
            energie += x * x;
            // Jedes achte Sample reicht: Die Ähnlichkeitskurve ist glatt,
            // und die Suche läuft im Callback.
            n += 8;
        }
        if energie <= 1e-12 {
            return 0.0;
        }
        summe / energie.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Schiebt `ein` durch und sammelt so viele Ausgangsframes wie möglich.
    fn durch(w: &mut Wsola, ein: &[f32]) -> Vec<f32> {
        let mut aus = Vec::new();
        let mut i = 0;
        loop {
            let fehlt = w.braucht();
            if fehlt > 0 {
                if i + fehlt > ein.len() {
                    break;
                }
                for _ in 0..fehlt {
                    w.schiebe(ein[i], ein[i]);
                    i += 1;
                }
            }
            for _ in 0..HS {
                aus.push(w.hole().0);
            }
        }
        aus
    }

    fn sinus(hz: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin())
            .collect()
    }

    /// Die Grundfrequenz über Nulldurchgänge — grob, aber unbestechlich.
    fn frequenz(v: &[f32]) -> f32 {
        let mut durchgaenge = 0;
        for p in v.windows(2) {
            if (p[0] < 0.0) != (p[1] < 0.0) {
                durchgaenge += 1;
            }
        }
        durchgaenge as f32 * 48_000.0 / (2.0 * v.len() as f32)
    }

    #[test]
    fn bei_faktor_eins_kommt_dasselbe_heraus() {
        // Der wichtigste Test: Key-Lock aus muss exakt nichts tun.
        let mut w = Wsola::neu();
        w.setze_dehnung(1.0);
        let ein = sinus(440.0, 48_000);
        let aus = durch(&mut w, &ein);
        assert!(aus.len() > 20_000, "zu wenig herausgekommen: {}", aus.len());

        // Nach dem Einschwingen muss das Ausgangssignal dem Eingang gleichen.
        // Verglichen wird ueber die Frequenz und die Energie, nicht Sample
        // fuer Sample: Das erste Fenster faehrt ueber `sin²` hoch.
        let f = frequenz(&aus[5_000..]);
        assert!((f - 440.0).abs() < 5.0, "Frequenz {f} statt 440");
        let leistung: f32 =
            aus[5_000..].iter().map(|x| x * x).sum::<f32>() / (aus.len() - 5_000) as f32;
        assert!(
            (leistung - 0.5).abs() < 0.05,
            "Leistung {leistung} statt 0,5 (Sinus mit Amplitude 1)"
        );
    }

    #[test]
    fn die_tonhoehe_bleibt_beim_dehnen() {
        // Das ist der ganze Zweck: laenger, aber nicht tiefer.
        for s in [0.5, 0.75, 1.5, 2.0] {
            let mut w = Wsola::neu();
            w.setze_dehnung(s);
            let ein = sinus(440.0, 96_000);
            let aus = durch(&mut w, &ein);
            assert!(aus.len() > 10_000, "s={s}: zu wenig Ausgabe");
            let f = frequenz(&aus[5_000..]);
            assert!(
                (f - 440.0).abs() < 10.0,
                "s={s}: Frequenz {f} statt 440 - die Tonhoehe darf sich NICHT aendern"
            );
        }
    }

    #[test]
    fn die_laenge_folgt_dem_faktor() {
        // Bei s = 2 muss aus derselben Eingangsmenge doppelt so viel
        // Ausgabe entstehen.
        let messe = |s: f64| {
            let mut w = Wsola::neu();
            w.setze_dehnung(s);
            let ein = sinus(220.0, 96_000);
            durch(&mut w, &ein).len()
        };
        let einfach = messe(1.0);
        let doppelt = messe(2.0);
        let halb = messe(0.5);
        // Zwei Bloecke Toleranz fuer Ein- und Ausschwingen.
        let toleranz = HS * 3;
        assert!(
            (doppelt as i64 - einfach as i64 * 2).unsigned_abs() as usize <= toleranz,
            "s=2 gab {doppelt}, erwartet rund {}",
            einfach * 2
        );
        assert!(
            (halb as i64 * 2 - einfach as i64).unsigned_abs() as usize <= toleranz,
            "s=0,5 gab {halb}, erwartet rund {}",
            einfach / 2
        );
    }

    #[test]
    fn das_tempo_driftet_nicht_ueber_die_zeit() {
        // Wer den Analysezeiger vom letzten Treffer statt vom Soll fortschreibt, sammelt
        // bei jedem Block einen kleinen Fehler ein. Nach ein paar Sekunden faellt das
        // nicht auf - nach Minuten schon.
        let mut w = Wsola::neu();
        w.setze_dehnung(1.5);
        let ein = sinus(220.0, 48_000 * 60); // eine Minute
        let mut i = 0;
        let mut bloecke = 0u64;
        loop {
            let fehlt = w.braucht();
            if fehlt > 0 {
                if i + fehlt > ein.len() {
                    break;
                }
                for _ in 0..fehlt {
                    w.schiebe(ein[i], ein[i]);
                    i += 1;
                }
            }
            for _ in 0..HS {
                let _ = w.hole();
            }
            bloecke += 1;
        }
        assert!(bloecke > 1_000, "zu wenige Bloecke: {bloecke}");
        let erwartet = bloecke as f64 * HS as f64 / 1.5;
        assert!(
            (w.soll - erwartet).abs() < 1e-6,
            "nach {bloecke} Bloecken steht der Sollzeiger bei {}, gerechnet {erwartet}",
            w.soll
        );
    }

    #[test]
    fn die_suche_bleibt_im_toleranzbereich() {
        let mut w = Wsola::neu();
        w.setze_dehnung(1.3);
        let ein = sinus(220.0, 48_000 * 5);
        let mut i = 0;
        loop {
            let fehlt = w.braucht();
            if fehlt > 0 {
                if i + fehlt > ein.len() {
                    break;
                }
                for _ in 0..fehlt {
                    w.schiebe(ein[i], ein[i]);
                    i += 1;
                }
            }
            for _ in 0..HS {
                let _ = w.hole();
            }
            let soll = w.soll as u64;
            let abstand = (w.letzter as i64 - soll as i64).abs();
            assert!(
                abstand <= (TOLERANZ + HS) as i64,
                "der Treffer lag {abstand} Frames vom Soll entfernt"
            );
        }
    }

    #[test]
    fn ein_faktor_ausserhalb_der_grenzen_wird_geklemmt() {
        let mut w = Wsola::neu();
        w.setze_dehnung(100.0);
        assert_eq!(w.s, S_MAX);
        w.setze_dehnung(0.001);
        assert_eq!(w.s, S_MIN);
    }

    #[test]
    fn nach_dem_leeren_faengt_er_von_vorn_an() {
        let mut w = Wsola::neu();
        w.setze_dehnung(1.5);
        let ein = sinus(440.0, 48_000);
        let _ = durch(&mut w, &ein);
        assert!(w.soll > 0.0);
        w.leere();
        assert_eq!(w.soll, 0.0);
        assert_eq!(w.geschrieben, 0);
        assert!(!w.laeuft);
    }

    fn suche_erschoepfend(w: &Wsola) -> u64 {
        let soll = w.soll.max(0.0) as u64;
        if !w.laeuft {
            return soll;
        }
        let ziel = w.letzter + HS as u64;
        let von = soll.saturating_sub(TOLERANZ as u64);
        let bis = soll + TOLERANZ as u64;
        let mut beste = soll;
        let mut bester_wert = f32::NEG_INFINITY;
        let mut a = von;
        while a <= bis {
            let wert = w.aehnlichkeit(a, ziel);
            if wert > bester_wert {
                bester_wert = wert;
                beste = a;
            }
            a += 4;
        }
        beste
    }

    /// Schiebt Frames nach, bis der naechste Block gebaut werden kann - ohne
    /// ihn zu bauen. So laesst sich der Zustand vor der Suche befragen.
    fn fuellen(w: &mut Wsola, ein: &[f32], i: &mut usize) -> bool {
        let fehlt = w.braucht();
        if *i + fehlt > ein.len() {
            return false;
        }
        for _ in 0..fehlt {
            w.schiebe(ein[*i], ein[*i]);
            *i += 1;
        }
        true
    }

    /// Bei Dehnung 1,0 liefert die Abkuerzung genau das, was die vollstaendige Suche
    /// geliefert haette - in jedem Block. Verglichen wird nicht mit einer erwarteten
    /// Zahl, sondern mit der vollstaendigen Suche selbst.
    #[test]
    fn bei_dehnung_eins_findet_die_abkuerzung_dasselbe_wie_die_suche() {
        let mut w = Wsola::neu();
        w.setze_dehnung(1.0);
        // Ein Signal mit Anschlaegen: Bei reinem Sinus waeren viele Stellen
        // gleich gut, und der Vergleich bewiese wenig.
        let ein: Vec<f32> = (0..48_000 * 2)
            .map(|i| {
                let seit = (i % 12_000) as f32 / 48_000.0;
                let huelle = (-seit / 0.03).exp();
                huelle * (std::f32::consts::TAU * 330.0 * i as f32 / 48_000.0).sin()
            })
            .collect();
        let mut i = 0usize;
        let mut bloecke = 0;
        while fuellen(&mut w, &ein, &mut i) {
            let erschoepfend = suche_erschoepfend(&w);
            let abgekuerzt = w.suche_anfang();
            assert_eq!(
                abgekuerzt, erschoepfend,
                "Block {bloecke}: Abkuerzung {abgekuerzt}, vollstaendige Suche {erschoepfend}"
            );
            // Und weiter, damit der naechste Block einen echten Vorgaenger hat.
            w.baue_block();
            for _ in 0..HS {
                let _ = w.hole();
            }
            bloecke += 1;
        }
        assert!(
            bloecke >= 8,
            "nur {bloecke} Bloecke geprueft - das belegt nichts"
        );
    }

    /// Der eine Fall, in dem sich die beiden Antworten unterscheiden.
    ///
    /// Ist die Energie jedes Kandidaten unter `1e-12`, gibt `aehnlichkeit` ueberall 0,0
    /// zurueck; das strikte `>` in der vollstaendigen Suche laesst dann den ersten
    /// gewinnen (`soll - TOLERANZ`), die Abkuerzung liefert `soll`. Der Test haelt
    /// beide Antworten nebeneinander und zeigt zugleich, dass die Ausgabe in beiden
    /// Faellen unter jeder Hoerschwelle bleibt - der Unterschied ist einer im Zeiger,
    /// keiner im Ton.
    #[test]
    fn stille_ist_der_eine_fall_in_dem_sich_die_antworten_unterscheiden() {
        let mut w = Wsola::neu();
        w.setze_dehnung(1.0);
        let ein = vec![0.0f32; 48_000];
        let mut i = 0usize;
        // Den ersten Block bauen, damit `laeuft` steht und die Suche
        // ueberhaupt zustaendig ist.
        assert!(fuellen(&mut w, &ein, &mut i));
        w.baue_block();
        for _ in 0..HS {
            let _ = w.hole();
        }
        assert!(fuellen(&mut w, &ein, &mut i));

        let soll = w.soll.max(0.0) as u64;
        let erschoepfend = suche_erschoepfend(&w);
        let abgekuerzt = w.suche_anfang();
        assert_eq!(abgekuerzt, soll, "die Abkuerzung liefert das Soll");
        assert_eq!(
            erschoepfend,
            soll - TOLERANZ as u64,
            "die vollstaendige Suche nimmt in Stille den ersten Kandidaten - das ist die Ausnahme"
        );
        assert_ne!(
            abgekuerzt, erschoepfend,
            "wenn hier kein Unterschied waere, belegte dieser Test nichts"
        );

        // Und der Ton: In beiden Faellen Stille. Der Unterschied steht in
        // `letzter`, nicht im Ausgang.
        w.baue_block();
        let mut groesste = 0.0f32;
        for _ in 0..HS {
            let (l, r) = w.hole();
            groesste = groesste.max(l.abs()).max(r.abs());
        }
        assert!(
            groesste < 1e-6,
            "die Ausgabe muss still bleiben, war aber {groesste}"
        );
    }

    /// Kontrolle: Bei einer echten Dehnung laeuft die Suche weiter - und
    /// sie findet auch etwas anderes als das blosse Soll.
    #[test]
    fn bei_echter_dehnung_sucht_er_weiter() {
        let mut w = Wsola::neu();
        w.setze_dehnung(1.0 / 1.08);
        let ein: Vec<f32> = (0..48_000 * 2)
            .map(|i| {
                let seit = (i % 12_000) as f32 / 48_000.0;
                let huelle = (-seit / 0.03).exp();
                huelle * (std::f32::consts::TAU * 330.0 * i as f32 / 48_000.0).sin()
            })
            .collect();
        let mut i = 0usize;
        let mut bloecke = 0;
        let mut abweichend = 0;
        while fuellen(&mut w, &ein, &mut i) {
            let soll = w.soll.max(0.0) as u64;
            let gefunden = w.suche_anfang();
            if gefunden != soll {
                abweichend += 1;
            }
            w.baue_block();
            for _ in 0..HS {
                let _ = w.hole();
            }
            bloecke += 1;
        }
        assert!(bloecke >= 8, "nur {bloecke} Bloecke");
        assert!(
            abweichend > 0,
            "die Suche fand in {bloecke} Bloecken nie etwas anderes als das Soll - \
             dann waere sie wirkungslos und die Abkuerzung oben ohne Aussage"
        );
    }

    /// Material mit Anschlägen und Tonwechseln: Wo viele Stellen gleich gut passen, bewiese ein
    /// Bitvergleich wenig.
    fn anschlaege(frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                let seit = (i % 9_000) as f32 / 48_000.0;
                let huelle = (-seit / 0.04).exp();
                let hz = if (i / 9_000) % 2 == 0 { 330.0 } else { 495.0 };
                huelle * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin()
            })
            .collect()
    }

    /// Der erste Block wird nicht gesucht (`suche_anfang`: das Soll, solange kein Block gebaut ist),
    /// er liest nur `FENSTER` Frames. Darum zählt `braucht()` für ihn die Suchtoleranz nicht mit:
    /// 1024 statt 1536 Frames im ersten Ausgabeframe jedes Key-Lock-Starts. Zum Vergleich wird der
    /// Vorlauf vor dem ersten Block auf 1536 Frames gebracht, das Fenster samt Suchtoleranz.
    #[test]
    fn der_erste_block_braucht_nur_sein_fenster_und_der_ton_bleibt_bitgleich() {
        assert_eq!(Wsola::neu().braucht(), FENSTER, "ein frischer Dehner");
        let mut geleert = Wsola::neu();
        geleert.schiebe(1.0, 1.0);
        geleert.leere();
        assert_eq!(geleert.braucht(), FENSTER, "ein geleerter Dehner");

        let ein = anschlaege(48_000 * 3);
        for s in [0.5, 0.8, 1.0, 1.3, 2.0, 4.0] {
            let lauf = |alt: bool| -> Vec<u32> {
                let mut w = Wsola::neu();
                w.setze_dehnung(s);
                let mut i = 0usize;
                if alt {
                    for _ in 0..FENSTER + TOLERANZ {
                        w.schiebe(ein[i], ein[i]);
                        i += 1;
                    }
                }
                let mut aus = Vec::new();
                loop {
                    let fehlt = w.braucht();
                    if i + fehlt > ein.len() {
                        break;
                    }
                    for _ in 0..fehlt {
                        w.schiebe(ein[i], ein[i]);
                        i += 1;
                    }
                    for _ in 0..HS {
                        let (l, r) = w.hole();
                        aus.push(l.to_bits());
                        aus.push(r.to_bits());
                    }
                }
                aus
            };
            let neu = lauf(false);
            let alt = lauf(true);
            assert!(neu.len() > 100_000, "s={s}: nur {} Werte", neu.len());
            assert_eq!(neu, alt, "s={s}: der Ton hat sich geändert");
        }
    }

    /// Der Bedarf eines Blocks bleibt im Bereich des Decks unter der Grenze: ein Analysesprung (`HS
    /// / s`, bei Tempo 2,0 = 1024) plus die Suchtoleranz (512) ist das Größte, was `braucht()` für `s`
    /// zwischen 0,5 und 2 je verlangt — auch wenn `s` mitten im Lauf wechselt. Das Deck deckelt seine
    /// Lesungen je Ausgabeframe knapp darüber (`KEYLOCK_LESEN_MAX`).
    #[test]
    fn der_bedarf_bleibt_im_bereich_des_decks_bei_1536() {
        let ein = anschlaege(48_000 * 4);
        // Der größte Bedarf eines Blocks über einen Lauf mit der Dehnungsfolge `folge` (je sieben
        // Blöcke einer).
        let groesster_bedarf = |folge: &[f64]| -> usize {
            let mut groesster = 0usize;
            let mut w = Wsola::neu();
            let mut i = 0usize;
            let mut bloecke = 0usize;
            loop {
                w.setze_dehnung(folge[(bloecke / 7) % folge.len()]);
                let fehlt = w.braucht();
                groesster = groesster.max(fehlt);
                if i + fehlt > ein.len() {
                    break;
                }
                for _ in 0..fehlt {
                    w.schiebe(ein[i], ein[i]);
                    i += 1;
                }
                for _ in 0..HS {
                    let _ = w.hole();
                }
                bloecke += 1;
            }
            assert!(bloecke > 60, "nur {bloecke} Blöcke");
            groesster
        };
        // Der Höchstwert: von Anfang an Tempo 2,0 (s = 0,5). Der zweite Block verlangt den
        // Analysesprung 1024 und die Suchtoleranz 512 auf einmal.
        assert_eq!(
            groesster_bedarf(&[0.5]),
            TOLERANZ + 2 * HS,
            "der größte Bedarf eines Blocks bei s zwischen 0,5 und 2"
        );
        // Darunter bleibt alles, auch bei Wechseln mitten im Lauf.
        let folgen: [&[f64]; 4] = [
            &[1.0],
            &[2.0],
            &[1.0, 0.5, 2.0, 0.5, 1.25, 2.0, 0.8, 2.0, 0.5, 1.0],
            &[0.5, 2.0],
        ];
        for folge in folgen {
            let g = groesster_bedarf(folge);
            assert!(g <= TOLERANZ + 2 * HS, "Folge {folge:?}: Bedarf {g}");
        }
    }

    /// Die Formel [`bedarf_je_block_max`] trifft das Verlangte. Auf ihr beruht die Zusicherung des Decks, sein
    /// Deckel `KEYLOCK_LESEN_MAX` greife bei `MAX_PITCH` nie (`const _: () = assert!` in `deck/player.rs`); eine
    /// falsche Formel ließe sie ins Leere laufen.
    #[test]
    fn der_bedarf_folgt_der_formel_bei_jedem_tempo() {
        let ein = anschlaege(48_000 * 5);
        let groesster_bedarf = |s: f64| -> usize {
            let mut groesster = 0usize;
            let mut w = Wsola::neu();
            w.setze_dehnung(s);
            let mut i = 0usize;
            let mut bloecke = 0usize;
            loop {
                let fehlt = w.braucht();
                groesster = groesster.max(fehlt);
                if i + fehlt > ein.len() {
                    break;
                }
                for _ in 0..fehlt {
                    w.schiebe(ein[i], ein[i]);
                    i += 1;
                }
                for _ in 0..HS {
                    let _ = w.hole();
                }
                bloecke += 1;
            }
            assert!(bloecke > 60, "s = {s}: nur {bloecke} Blöcke");
            groesster
        };
        for s in [S_MIN, 0.3, 0.5, 0.7, 0.8, 1.0, 1.25, 2.0, S_MAX] {
            let formel = bedarf_je_block_max(1.0 / s);
            let gemessen = groesster_bedarf(s);
            assert!(
                gemessen <= formel && gemessen + 1 >= formel,
                "s = {s}: gemessen {gemessen}, Formel {formel}"
            );
        }
        // Tempi über 1 / S_MIN klemmt `setze_dehnung` — und die Formel ebenso.
        assert_eq!(bedarf_je_block_max(100.0), bedarf_je_block_max(1.0 / S_MIN));
        // Kontrolle: Das Maß sieht das Tempo. Die Formel ist nicht konstant, und das Gemessene bei s = 0,5 liegt
        // über dem, was ein Tempo von 1,0 braucht.
        assert!(groesster_bedarf(0.5) > bedarf_je_block_max(1.0));
        assert_eq!(bedarf_je_block_max(2.0), TOLERANZ + 2 * HS);
    }
    #[test]
    fn ausgabezeit_behaelt_den_faktor_des_gebauten_blocks() {
        let mut w = Wsola::neu();
        for _ in 0..w.braucht() {
            w.schiebe(0.25, -0.125);
        }
        for _ in 0..128 {
            let _ = w.hole();
        }
        assert_eq!(w.ausgegebene_quellzeit(), Some(128.0));
        w.setze_dehnung(0.5);
        for _ in 128..HS {
            let _ = w.hole();
        }
        assert_eq!(w.ausgegebene_quellzeit(), Some(HS as f64));
        for _ in 0..w.braucht() {
            w.schiebe(0.25, -0.125);
        }
        let _ = w.hole();
        assert_eq!(w.ausgegebene_quellzeit(), Some(HS as f64 + 2.0));
    }

    #[test]
    fn leeren_verwirft_ausgabezeit_und_neuer_block_bindet_seinen_sollstart() {
        let mut w = Wsola::neu();
        assert_eq!(w.ausgegebene_quellzeit(), None);
        w.setze_dehnung(2.0);
        w.naechster_block_bei(100.0);
        for _ in 0..w.braucht() {
            w.schiebe(0.25, -0.125);
        }
        let _ = w.hole();
        assert_eq!(w.ausgegebene_quellzeit(), Some(100.5));
        w.naechster_block_bei(1_000.0);
        let _ = w.hole();
        assert_eq!(w.ausgegebene_quellzeit(), Some(101.0));
        w.leere();
        assert_eq!(w.eingangsframes(), 0);
        assert_eq!(w.ausgegebene_quellzeit(), None);
        for _ in 0..w.braucht() {
            w.schiebe(0.0, 0.0);
        }
        let _ = w.hole();
        assert_eq!(w.ausgegebene_quellzeit(), Some(0.5));
    }

    #[test]
    fn restzaehlt_wirkliche_ausgaben_mit_altem_blockfaktor() {
        for alt in [0.5, 1.0, 2.0] {
            for neu in [0.5, 1.0, 2.0] {
                let mut w = Wsola::neu();
                w.setze_dehnung(alt);
                for _ in 0..w.braucht() {
                    w.schiebe(0.25, -0.125);
                }
                for _ in 0..128 {
                    let _ = w.hole();
                }
                w.setze_dehnung(neu);
                let ende = 4093.0;
                let rest = w.rest_ausgabe_bis(ende).unwrap();
                let mut ausgegeben = 0u64;
                while w.ausgegebene_quellzeit().is_none_or(|t| t < ende) {
                    for _ in 0..w.braucht() {
                        w.schiebe(0.25, -0.125);
                    }
                    let _ = w.hole();
                    ausgegeben += 1;
                    assert!(ausgegeben < 20_000);
                }
                assert!(
                    rest.abs_diff(ausgegeben) <= 1,
                    "alt={alt}, neu={neu}: {rest}/{ausgegeben}"
                );
            }
        }
        let w = Wsola::neu();
        assert_eq!(w.rest_ausgabe_bis(0.0), Some(0));
        assert_eq!(w.rest_ausgabe_bis(f64::NAN), None);
        assert_eq!(w.rest_ausgabe_bis(f64::INFINITY), None);
        assert_eq!(w.rest_ausgabe_bis(-1.0), None);
    }

    /// Stellt den Suchweg dieses Fadens für die Dauer eines Tests um und danach zurück, auch wenn er fällt.
    struct SuchwegGriff(Suchweg);

    impl SuchwegGriff {
        fn neu(weg: Suchweg) -> Self {
            Self(SUCHWEG.with(|z| z.replace(weg)))
        }
    }

    impl Drop for SuchwegGriff {
        fn drop(&mut self) {
            SUCHWEG.with(|z| z.set(self.0));
        }
    }

    /// Breitbandiges, links und rechts verschiedenes Material aus einem festen Zufallsgenerator (LCG): Dort liegen die
    /// Ähnlichkeiten der Kandidaten eng beieinander, und eine Abweichung in der letzten Stelle entschiede die Suche um.
    fn rauschen_stereo(frames: usize, saat: u32) -> Vec<(f32, f32)> {
        let mut z = saat;
        let mut zahl = move || {
            z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (z >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        };
        (0..frames)
            .map(|i| {
                let ton = (std::f32::consts::TAU * 110.0 * i as f32 / 48_000.0).sin();
                (0.3 * ton + 0.2 * zahl(), 0.25 * ton - 0.2 * zahl())
            })
            .collect()
    }

    /// Das Material der Vergleiche: Anschläge (mono), Rauschen mit Ton (stereo), der fast gleichförmige Grundton der
    /// Callback-Messung (`owned_quellen` in `callback.rs`) und Stille (der Fall, in dem jede Ähnlichkeit 0 ist).
    fn vergleichsmaterial(frames: usize) -> Vec<(&'static str, Vec<(f32, f32)>)> {
        vec![
            (
                "anschlaege",
                anschlaege(frames).into_iter().map(|x| (x, x)).collect(),
            ),
            ("rauschen", rauschen_stereo(frames, 7)),
            (
                "grundton",
                (0..frames)
                    .map(|n| {
                        (
                            0.02 + (n as f32 * 0.017).sin() * 0.002,
                            0.025 + (n as f32 * 0.011).cos() * 0.002,
                        )
                    })
                    .collect(),
            ),
            ("stille", vec![(0.0, 0.0); frames]),
        ]
    }

    /// Die Dehnungen der Vergleiche.
    const VERGLEICHSDEHNUNGEN: [f64; 8] = [1.0 / 1.08, 1.0 / 0.92, 0.8, 1.0, 0.5, 2.0, 0.27, 3.9];

    /// Die Spurensuche findet in jedem Block dasselbe wie die Einzelrechnung: an jeder Stelle, an der der
    /// Callback sucht — auch am Anfang, wo `soll < TOLERANZ` den Bereich kürzt und die letzte Spurgruppe nur zum
    /// Teil belegt ist, und über viele Umläufe des Ringpuffers.
    #[test]
    fn die_spurensuche_findet_in_jedem_block_dasselbe_wie_die_einzelrechnung() {
        let frames = 48_000 * 3;
        let mut verglichen = 0usize;
        let mut gekuerzt = 0usize;
        let mut abseits = 0usize;
        for (name, ein) in vergleichsmaterial(frames) {
            for s in VERGLEICHSDEHNUNGEN {
                let mut w = Wsola::neu();
                w.setze_dehnung(s);
                let mut i = 0usize;
                loop {
                    let fehlt = w.braucht();
                    if i + fehlt > ein.len() {
                        break;
                    }
                    for &(l, r) in &ein[i..i + fehlt] {
                        w.schiebe(l, r);
                    }
                    i += fehlt;
                    if w.laeuft {
                        let soll = w.soll.max(0.0) as u64;
                        let ziel = w.letzter + HS as u64;
                        let spuren = w.suche_in_spuren(soll, ziel);
                        let einzeln = w.suche_wie_vorher(soll, ziel);
                        assert_eq!(
                            spuren, einzeln,
                            "{name}, s={s}, soll {soll}: Spurensuche {spuren}, Einzelrechnung {einzeln}"
                        );
                        verglichen += 1;
                        if soll < TOLERANZ as u64 {
                            gekuerzt += 1;
                        }
                        if spuren != soll {
                            abseits += 1;
                        }
                    }
                    w.baue_block();
                    for _ in 0..HS {
                        let _ = w.hole();
                    }
                }
            }
        }
        assert!(verglichen > 2_000, "nur {verglichen} Suchen verglichen");
        assert!(
            gekuerzt >= 8,
            "der gekürzte Anfang kam nur {gekuerzt}-mal vor"
        );
        // Kontrolle des Vergleichs: Er fände einen Unterschied nur, wenn die Suchen etwas anderes als das Soll fänden.
        assert!(
            abseits > verglichen / 4,
            "nur {abseits} von {verglichen} Suchen fanden etwas anderes als das Soll - der Vergleich bewiese wenig"
        );
    }

    /// Der Ton bleibt mit der Spurensuche Bit für Bit derselbe. Kontrolle: Ohne Suche (`Suchweg::Aus`) unterscheidet
    /// sich der Ton — der Vergleich sieht also eine falsche Suche.
    #[test]
    fn der_ton_bleibt_mit_der_spurensuche_bitgleich() {
        let lauf = |ein: &[(f32, f32)], s: f64, weg: Suchweg| -> Vec<u32> {
            let _griff = SuchwegGriff::neu(weg);
            let mut w = Wsola::neu();
            w.setze_dehnung(s);
            let mut i = 0usize;
            let mut aus = Vec::new();
            loop {
                let fehlt = w.braucht();
                if i + fehlt > ein.len() {
                    break;
                }
                for &(l, r) in &ein[i..i + fehlt] {
                    w.schiebe(l, r);
                }
                i += fehlt;
                for _ in 0..HS {
                    let (l, r) = w.hole();
                    aus.push(l.to_bits());
                    aus.push(r.to_bits());
                }
            }
            aus
        };
        let mut gegenprobe_sah = 0;
        for (name, ein) in vergleichsmaterial(48_000 * 2) {
            for s in VERGLEICHSDEHNUNGEN {
                let neu = lauf(&ein, s, Suchweg::Spuren);
                let alt = lauf(&ein, s, Suchweg::WieVorher);
                assert!(neu.len() > 40_000, "{name}, s={s}: nur {} Werte", neu.len());
                assert_eq!(neu, alt, "{name}, s={s}: der Ton hat sich geändert");
                if s != 1.0 && name != "stille" && lauf(&ein, s, Suchweg::Aus) != neu {
                    gegenprobe_sah += 1;
                }
            }
        }
        assert!(
            gegenprobe_sah >= 15,
            "ohne Suche unterschied sich der Ton nur in {gegenprobe_sah} Fällen - der Vergleich sähe eine falsche Suche nicht"
        );
        assert_eq!(
            SUCHWEG.with(std::cell::Cell::get),
            Suchweg::Spuren,
            "der Griff stellt zurück"
        );
    }

    fn baue_block_wie_vorher(w: &mut Wsola) {
        w.aus[0].copy_within(HS.., 0);
        w.aus[1].copy_within(HS.., 0);
        for k in 0..2 {
            w.aus[k][HS..].fill(0.0);
        }
        let anfang = w.suche_anfang();
        for n in 0..FENSTER {
            let i = ((anfang + n as u64) % PUFFER as u64) as usize;
            let f = w.fenster[n];
            w.aus[0][n] += w.ein[0][i] * f;
            w.aus[1][n] += w.ein[1][i] * f;
        }
        w.block_soll = w.soll;
        w.block_s = w.s;
        w.letzter = anfang;
        w.laeuft = true;
        w.soll += HS as f64 / w.s;
        w.gelesen = 0;
        w.gefuellt = HS;
    }

    /// Das Fenster in zwei Abschnitten ist bitgleich, auch am Umlauf des Rings.
    #[test]
    fn das_fenster_in_zwei_abschnitten_ist_bitgleich_auch_am_umlauf() {
        let mut bloecke = 0usize;
        let mut umlauf = 0usize;
        for (name, ein) in vergleichsmaterial(48_000 * 2) {
            for s in VERGLEICHSDEHNUNGEN {
                let mut w = Wsola::neu();
                w.setze_dehnung(s);
                let mut i = 0usize;
                loop {
                    let fehlt = w.braucht();
                    if i + fehlt > ein.len() {
                        break;
                    }
                    for &(l, r) in &ein[i..i + fehlt] {
                        w.schiebe(l, r);
                    }
                    i += fehlt;
                    let mut alt = w.clone();
                    let anfang = alt.suche_anfang();
                    if (anfang % PUFFER as u64) as usize + FENSTER > PUFFER {
                        umlauf += 1;
                    }
                    w.baue_block();
                    baue_block_wie_vorher(&mut alt);
                    for k in 0..2 {
                        assert!(
                            w.aus[k]
                                .iter()
                                .zip(&alt.aus[k])
                                .all(|(a, b)| a.to_bits() == b.to_bits()),
                            "{name}, s={s}, Block {bloecke}, Kanal {k}: das Fenster weicht ab"
                        );
                    }
                    assert_eq!((w.letzter, w.gefuellt), (alt.letzter, alt.gefuellt));
                    w.gelesen = w.gefuellt;
                    bloecke += 1;
                }
            }
        }
        assert!(bloecke > 1_000, "nur {bloecke} Blöcke");
        assert!(umlauf > 50, "der Umlauf kam nur {umlauf}-mal vor");
    }

    /// Was die Suche je Block kostet — gemeldet, ohne Urteil. Nur im Release-Testbau aussagekräftig.
    #[test]
    #[ignore = "Mikromessung der Suche, nur im eigenen Release-Messfenster"]
    fn wsola_suche_kosten_je_block_release() {
        use std::hint::black_box;
        use std::time::Instant;
        let ein: Vec<(f32, f32)> = rauschen_stereo(48_000 * 4, 11);
        for s in [1.0 / 1.08, 1.0 / 0.92] {
            // Die Zustände vor jeder Suche einsammeln (Kopien des Dehners), dann jede Suche einzeln messen.
            let mut w = Wsola::neu();
            w.setze_dehnung(s);
            let mut i = 0usize;
            let mut zustaende = Vec::new();
            loop {
                let fehlt = w.braucht();
                if i + fehlt > ein.len() {
                    break;
                }
                for &(l, r) in &ein[i..i + fehlt] {
                    w.schiebe(l, r);
                }
                i += fehlt;
                if w.laeuft && w.soll as usize > TOLERANZ {
                    zustaende.push((w.soll.max(0.0) as u64, w.letzter + HS as u64));
                }
                w.baue_block();
                for _ in 0..HS {
                    let _ = w.hole();
                }
            }
            // Der letzte Zustand liegt im Ring; ältere Suchen lesen überschriebene Frames — für die Zeit gleichgültig.
            let zeit = |f: &dyn Fn(u64, u64) -> u64| -> (f64, f64) {
                let mut je: Vec<f64> = Vec::with_capacity(zustaende.len() * 4);
                for _ in 0..4 {
                    for &(soll, ziel) in &zustaende {
                        let t = Instant::now();
                        black_box(f(black_box(soll), black_box(ziel)));
                        je.push(t.elapsed().as_nanos() as f64);
                    }
                }
                je.sort_by(f64::total_cmp);
                (je[je.len() / 2], je[je.len() * 999 / 1000])
            };
            let (spuren_med, spuren_p999) = zeit(&|soll, ziel| w.suche_in_spuren(soll, ziel));
            let (alt_med, alt_p999) = zeit(&|soll, ziel| w.suche_wie_vorher(soll, ziel));
            // Ein gebauter Block ohne Suche: Fenster, Kopie, Leeren.
            let _griff = SuchwegGriff::neu(Suchweg::Aus);
            let mut block_ns = Vec::with_capacity(4_000);
            for _ in 0..4_000 {
                let t = Instant::now();
                w.baue_block();
                block_ns.push(t.elapsed().as_nanos() as f64);
                w.gelesen = HS;
            }
            block_ns.sort_by(f64::total_cmp);
            println!(
                "WSOLA_KOSTEN,s={s:.4},suchen={},spurenMedianNs={spuren_med:.0},spurenP999Ns={spuren_p999:.0},vorherMedianNs={alt_med:.0},vorherP999Ns={alt_p999:.0},blockOhneSucheMedianNs={:.0},blockOhneSucheP999Ns={:.0}",
                zustaende.len(),
                block_ns[block_ns.len() / 2],
                block_ns[block_ns.len() * 999 / 1000],
            );
        }
    }
}
