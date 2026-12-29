//! Kanonischer Stereo-Kanalzug für Instrumente, Audiospuren und Gruppen. Aufbau im
//! Steuer-/Workerpfad: Trim → EQ → Filter → FX → Fader/Balance.
use super::dsp::{Filterart, Glaetter, Isolator, Modus, Sweep, abbildung_fuer, knopf_zu_gain};
use super::effektfolge::{Kette, Kettenplatz, MAX_KANAL_EFFEKTE};
use crate::projekt::effekt_parameter::{
    bewegung_parameter, filter_parameter, kompressor_parameter, saettigung_parameter,
    takttor_parameter, verzerrer_parameter,
};
use crate::projekt::{ChannelSettings, Effect, EffectKind, FilterKind, ObjectId};

mod tausch;
pub(crate) use tausch::{Wandel, laege_offen};

/// Zeitkonstante, mit der der Trocken/Nass-Anteil eines Vollsignal-Inserts seinem Ziel folgt. Eine Mixbahn ist eine
/// Treppe von Abtastwert zu Abtastwert.
const TAU_MIX_MS: f32 = 3.0;

/// Zeitkonstante der Live-Werte von Echo und Hall: Rückkopplung bzw. Raumgrösse und Dämpfung folgen einem
/// Live-Wert ([`KanonischerKanal::effekt_live`]) über einen One-Pole-Glätter (`k = 1 − e^(−1/(τ·fs))`, `y += (ziel
/// − y)·k`, [`Glaetter`]) mit τ = 10 ms — derselben Konstante wie die Parameter der Vollsignal-Inserts
/// (`insert_fx.rs`). Eine Hand liefert rund 60 Werte je Sekunde; ohne Glätter spränge die Rückkopplung im Ring
/// 60-mal je Sekunde, mit ihm ist jede Stufe nach rund 46 ms (4,6 τ) auf 99 %. Der Send gleitet mit [`TAU_MIX_MS`]
/// wie der Mix der Vollsignal-Inserts.
const TAU_LIVE_MS: f32 = 10.0;

/// Kontrolltakt der Live-Rampen in Frames — derselbe wie die Fahrten und die Geräte-Rampen.
const RAMPE_TAKT: u32 = 64;
/// Kürzeste und längste Live-Rampe: ein Wert je Bild bei 60 Hz mit Reserve, bis 30 Werte je Sekunde.
const RAMPE_MIN_S: f32 = 0.030;
const RAMPE_MAX_S: f32 = 0.040;
/// So lange nach dem letzten Live-Wert bleibt sein Platz belegt, damit der nächste seinen Abstand kennt.
const RAMPE_NACHLAUF_S: f32 = 0.100;
/// Plätze der Live-Rampen eines Kanals: zwei Hände an je einem Regler und Reserve.
const RAMPEN_MAX: usize = 8;
/// Die Kennung der Grenzfrequenz in `effektfolge::EFFEKT_LIVE_PARAMETER`: Sie gleitet in Oktaven.
const LIVE_CUTOFF: u8 = 4;

/// Eine Live-Rampe: Regler (`index`, `kennung`), Anfang und Ende in Rechenlage, Dauer und Lauf in Frames.
#[derive(Clone, Copy)]
struct Rampe {
    index: u8,
    kennung: u8,
    /// In Oktaven geführt (Grenzfrequenzen und freie Echozeiten).
    log: bool,
    a: f32,
    b: f32,
    /// Der gelieferte Wert: Er gilt exakt ab `lauf ≥ dauer`.
    ziel: f32,
    dauer: u32,
    lauf: u32,
    wert: f32,
}

const RAMPE_LEER: Rampe = Rampe {
    index: 0,
    kennung: 0,
    log: false,
    a: 0.0,
    b: 0.0,
    ziel: 0.0,
    dauer: 0,
    lauf: 0,
    wert: 0.0,
};

impl Rampe {
    /// Der Wert beim heutigen Lauf; ab `dauer` exakt das Ziel.
    #[inline]
    fn wert_bei(&self) -> f32 {
        if self.lauf >= self.dauer {
            return self.ziel;
        }
        let t = self.lauf as f32 / self.dauer as f32;
        let w = self.a + (self.b - self.a) * t;
        if self.log { w.exp2() } else { w }
    }
}

/// Der Wert in Rechenlage: Oktaven für die Grenzfrequenz (ihr Bereich liegt über null), sonst der Wert selbst.
#[inline]
fn rechenlage(wert: f32, log: bool) -> f32 {
    if log {
        wert.max(f32::MIN_POSITIVE).log2()
    } else {
        wert
    }
}

/// Die Live-Rampen eines Kanals. Eine Hand liefert je Bild einen Wert, 16–33 ms auseinander. Send und Mix gleiten
/// mit 3 ms, Länge, Dämpfung und die Insert-Parameter mit 10 ms — nach 16,7 ms stehen sie bei 99,6 % bzw. 81 %: Der
/// Wert rennt am Anfang jedes Abstands los und steht an seinem Ende fast still, eine Treppe.
#[derive(Clone, Copy)]
struct LiveRampen {
    plaetze: [Rampe; RAMPEN_MAX],
    /// Bit i: Platz i gehört einem Regler (rampend oder im Nachlauf).
    belegt: u8,
    /// Bit i: Platz i rampt noch.
    laufend: u8,
    /// Grenzen in Frames, aus der Abtastrate.
    min: u32,
    max: u32,
    nachlauf: u32,
}

impl LiveRampen {
    fn neu(rate: u32) -> Self {
        let frames = |s: f32| ((s * rate.max(1) as f32).round() as u32).max(1);
        Self {
            plaetze: [RAMPE_LEER; RAMPEN_MAX],
            belegt: 0,
            laufend: 0,
            min: frames(RAMPE_MIN_S),
            max: frames(RAMPE_MAX_S),
            nachlauf: frames(RAMPE_NACHLAUF_S),
        }
    }

    /// Ob ein Platz belegt ist; ohne Live-Wert der einzige Vergleich je Frame.
    #[inline]
    fn laeuft(&self) -> bool {
        self.belegt != 0
    }

    /// Dieselben Rampen für eine umgebaute Kette: `zieht` nennt je altem Platz den neuen. Wessen Effekt nicht mitzieht,
    /// dessen Rampe endet.
    fn umgezogen(mut self, zieht: impl Fn(usize) -> Option<usize>) -> Self {
        for (i, p) in self.plaetze.iter_mut().enumerate() {
            let bit = 1u8.checked_shl(i as u32).unwrap_or(0);
            if self.belegt & bit == 0 {
                continue;
            }
            match zieht(usize::from(p.index)).and_then(|j| u8::try_from(j).ok()) {
                Some(j) => p.index = j,
                None => {
                    self.belegt &= !bit;
                    self.laufend &= !bit;
                }
            }
        }
        self
    }

    #[inline]
    fn platz_von(&self, index: u8, kennung: u8) -> Option<usize> {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(p) = self.plaetze.get(i)
                && p.index == index
                && p.kennung == kennung
            {
                return Some(i);
            }
        }
        None
    }

    /// Ein Satz (Tat, Laden) auf diesem Regler: Die Rampe endet, der Satz gilt.
    #[inline]
    fn verwirf(&mut self, index: u8, kennung: u8) {
        if let Some(i) = self.platz_von(index, kennung) {
            let bit = 1u8 << i;
            self.belegt &= !bit;
            self.laufend &= !bit;
        }
    }

    /// Ein Wert der Hand. `true`: Die Rampe führt ihn ab dem nächsten Takt.
    #[inline]
    fn live(&mut self, index: u8, kennung: u8, ziel: f32) -> bool {
        let log = kennung == LIVE_CUTOFF || super::effektfolge::effekt_live_gang(kennung).1;
        if let Some(i) = self.platz_von(index, kennung) {
            let (min, max) = (self.min, self.max);
            let Some(p) = self.plaetze.get_mut(i) else {
                return false;
            };
            // Derselbe Wert noch einmal (Nachzügler, Wiederholung nach `ueberlastet`): Die Rampe läuft weiter.
            if p.ziel.to_bits() == ziel.to_bits() {
                return true;
            }
            // `max` und `min` statt `clamp`: im Callback keine Zusicherung, die bei vertauschten Grenzen hielte.
            let dauer = p.lauf.saturating_add(p.lauf / 4).max(min).min(max);
            *p = Rampe {
                index,
                kennung,
                log,
                a: rechenlage(p.wert, log),
                b: rechenlage(ziel, log),
                ziel,
                dauer,
                lauf: 0,
                wert: p.wert,
            };
            self.laufend |= 1u8 << i;
            return true;
        }
        let frei = !self.belegt;
        if frei != 0 {
            let i = frei.trailing_zeros() as usize;
            if let Some(p) = self.plaetze.get_mut(i) {
                *p = Rampe {
                    index,
                    kennung,
                    log,
                    ziel,
                    wert: ziel,
                    ..RAMPE_LEER
                };
                self.belegt |= 1u8 << i;
            }
        }
        false
    }

    /// Ein Frame: zählt jeden Platz weiter und gibt im Takt (und am Ende einer Rampe) das neue Ziel über `setze` aus.
    #[inline]
    fn schritt(&mut self, mut setze: impl FnMut(u8, u8, f32)) {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            let bit = 1u8 << i;
            let Some(p) = self.plaetze.get_mut(i) else {
                continue;
            };
            p.lauf = p.lauf.saturating_add(1);
            if self.laufend & bit != 0 {
                let ende = p.lauf >= p.dauer;
                if ende || p.lauf.is_multiple_of(RAMPE_TAKT) {
                    let neu = p.wert_bei();
                    if neu.to_bits() != p.wert.to_bits() {
                        p.wert = neu;
                        setze(p.index, p.kennung, neu);
                    }
                }
                if ende {
                    self.laufend &= !bit;
                }
            } else if p.lauf >= self.nachlauf {
                self.belegt &= !bit;
            }
        }
    }
}

/// Bekommt ein Effekt DSP? Die eine Regel für den Kanalaufbau und für jedes Budget davor: eingeschaltet, nicht umgangen,
/// mit Signal — ein Vollsignal-Insert immer, ein Send nur bei `effekt_send_faktor() > 0` — und mit einem Mix über null oder
/// einer Mixbahn, die ihn hörbar macht. `mixbahn` wird nur gefragt, wenn der Mix null ist.
pub(crate) fn effekt_aktiv(
    kanal: &ChannelSettings,
    effekt: &Effect,
    mixbahn: impl FnOnce() -> bool,
) -> bool {
    effekt.enabled
        && !effekt.bypassed
        && (effekt.kind.ist_vollsignal_insert() || kanal.effekt_send_faktor() > 0.0)
        && (effekt.mix > 0.0 || mixbahn())
}

pub(crate) struct KanonischerKanal {
    eq: [Isolator; 2],
    gains: [f32; 3],
    filter: Sweep,
    filter_art: Filterart,
    filter_aktiv: bool,
    resonanz: f32,
    position: f32,
    effekte: Vec<Effekt>,
    trim: f32,
    gain: f32,
    /// Der Klangpegel je Muster gleitet wie live: derselbe Glätter wie der Stimmenpegel des Sequenzers
    /// (`TAU_STIMME_MS`). `None`, bis das erste Planereignis `Klang` kommt.
    gain_glatt: Option<Glaetter>,
    /// Führt gerade eine Pegelbahn des Musters den Glätter? `gain` bleibt dann der Pegel der Spur und gilt wieder,
    /// wenn die Bahn endet.
    gain_bahn: bool,
    /// War der Eingang des letzten Frames still (beide Seiten genau null; vor dem ersten Frame wahr)? Mit ruhenden
    /// Effekten heisst das: Der Kanal klingt gerade gar nicht, und der Pegel eines Musters gilt sofort — wie live
    /// der Stimmenpegel einer ruhenden Stimme.
    eingang_still: bool,
    /// Die Abtastrate, für den Glätter des Klangpegels.
    rate: f32,
    balance: (f32, f32),
    /// Das Tempo der Echozeiten (Bau und [`KanonischerKanal::tempo`]); ein Live-Wert für Beats rechnet damit.
    bpm: f64,
    /// Die Rampen der Werte einer Hand; leer, solange keine Hand zieht.
    rampen: LiveRampen,
}
enum Werk {
    Echo(super::dsp::Echo),
    Hall(Box<super::dsp::Hall>),
    Filter(super::dsp::InsertFilter),
    Saturation(super::dsp::InsertSaturation),
    Compressor(super::dsp::InsertCompressor),
    /// Die Verzerrerkette, rund 3,3 KB Zustand, darum in einer `Box` wie der Hall.
    DistortionChain(Box<super::dsp::DistortionChain>),
    /// Die Bewegung: mischt ebenfalls selbst (gleiche Leistung, nur über der Weiche).
    Movement(Box<super::dsp::Bewegung>),
    /// Das Takttor; sein Mix ist der gewöhnliche Trocken/Nass-Weg.
    Gate(Box<super::dsp::Takttor>),
    Spureffekt(Box<dyn super::dsp::Spureffekt>),
}
struct Effekt {
    id: ObjectId,
    werk: Werk,
    /// Trocken/Nass eines Vollsignal-Inserts, geglättet ([`TAU_MIX_MS`]). Steht er, ist er genau sein Ziel: Mix 0 ist
    /// dann Bit für Bit trocken, Mix 1 Bit für Bit bearbeitet (`vollsignal_mix`). Echo und Hall lesen ihn nicht —
    /// ihr Mix ist der Send.
    mix: Glaetter,
    send: f32,
    send_faktor: f32,
    beats: f64,
    sidechain: Option<usize>,
    /// Live-Glätter für Echo und Hall: Send ([`TAU_MIX_MS`]), Länge — Rückkopplung bzw. Raumgrösse — und
    /// Dämpfung ([`TAU_LIVE_MS`]). Sie stehen auf den gebauten Werten und werden nur gelesen, solange `gleitet`
    /// gilt; die direkten Setter des Gruppenbusses setzen sie ohne Rampe mit, damit beide Wege dasselbe meinen.
    send_glatt: Glaetter,
    laenge: Glaetter,
    daempfung: Glaetter,
    gleitet: bool,
    kurz: u32,
    basis: [f32; super::effektfolge::EFFEKT_LIVE_PARAMETER.len()],
    gefahren: u128,
    hand: u128,
    bau: u64,
    fahne: bool,
    /// Er hält Ton zurück (Filter, Tor): Zieht er in der Kette um, steht er kurz an beiden Plätzen.
    haelt: bool,
}

impl Effekt {
    /// Ob sein Inhalt gerade steht („Halten“): Er nimmt nichts Neues auf und klingt nicht aus.
    fn steht(&self) -> bool {
        matches!(&self.werk, Werk::Spureffekt(w) if w.steht())
    }

    /// Ein Schritt der Live-Glätter von Echo und Hall (nur, solange `gleitet`). Die Setter klemmen wie beim Bau;
    /// steht jeder Glätter genau auf seinem Ziel, ruht der Weg wieder und der letzte Wert ist Bit für Bit der
    /// gelieferte.
    #[inline]
    fn ziehe_live_nach(&mut self) {
        self.send = self.send_glatt.naechstes();
        let laenge = self.laenge.naechstes();
        let daempfung = self.daempfung.naechstes();
        match &mut self.werk {
            Werk::Echo(w) => {
                w.setze_rueckkopplung(laenge);
                w.setze_daempfung(daempfung);
            }
            Werk::Hall(w) => {
                w.setze_groesse(laenge);
                w.setze_daempfung(daempfung);
            }
            Werk::Filter(_)
            | Werk::Saturation(_)
            | Werk::Compressor(_)
            | Werk::DistortionChain(_)
            | Werk::Movement(_)
            | Werk::Gate(_)
            | Werk::Spureffekt(_) => {}
        }
        if self.send_glatt.fest().is_some()
            && self.laenge.fest().is_some()
            && self.daempfung.fest().is_some()
        {
            self.gleitet = false;
        }
    }
}

/// Das Ziel des Glätters, den ein Live-Wert meint: Send bzw. Mix, Länge (Rückkopplung, Raumgrösse) und Dämpfung
/// von Echo und Hall, die benannten Parameter der Vollsignal-Inserts. Dieselbe Rechnung für einen Satz, für den
/// ersten Wert einer Hand und für jeden Takt einer Rampe. Beats gehen nicht hierüber, sie brauchen das Tempo
/// ([`KanonischerKanal::effekt_live`]).
#[inline]
fn setze_live_ziel(effekte: &mut [Effekt], index: usize, kennung: u8, wert: f32) {
    use super::effektfolge::{
        EFFEKT_LIVE_PARAMETER, LIVE_BEATS, LIVE_DAEMPFUNG, LIVE_LAENGE, LIVE_MIX,
    };
    let Some(e) = effekte.get_mut(index) else {
        return;
    };
    let echo_oder_hall = matches!(e.werk, Werk::Echo(_) | Werk::Hall(_));
    match kennung {
        LIVE_MIX if echo_oder_hall => {
            e.send_glatt
                .setze_ziel(wert.clamp(0.0, 1.0) * e.send_faktor);
            e.gleitet = true;
        }
        LIVE_MIX => match &mut e.werk {
            Werk::DistortionChain(w) => w.setze(super::dsp::VERZERRER_MIX, wert.clamp(0.0, 1.0)),
            Werk::Movement(w) => w.parameter("mix", f64::from(wert)),
            Werk::Spureffekt(w) => w.parameter("mix", f64::from(wert)),
            _ => e.mix.setze_ziel(wert.clamp(0.0, 1.0)),
        },
        LIVE_LAENGE if echo_oder_hall => {
            e.laenge.setze_ziel(wert);
            e.gleitet = true;
        }
        LIVE_DAEMPFUNG if echo_oder_hall => {
            e.daempfung.setze_ziel(wert);
            e.gleitet = true;
        }
        LIVE_BEATS => {}
        k => {
            let Some(name) = EFFEKT_LIVE_PARAMETER.get(usize::from(k)) else {
                return;
            };
            let wert = f64::from(wert);
            match &mut e.werk {
                Werk::Filter(w) => w.parameter(name, wert),
                Werk::Saturation(w) => w.parameter(name, wert),
                Werk::Compressor(w) => w.parameter(name, wert),
                Werk::DistortionChain(w) => w.parameter(name, wert),
                Werk::Movement(w) => w.parameter(name, wert),
                Werk::Gate(w) => w.parameter(name, wert),
                Werk::Spureffekt(w) => w.parameter(name, wert),
                Werk::Echo(_) | Werk::Hall(_) => {}
            }
        }
    }
}
fn filterart(k: FilterKind) -> Filterart {
    match k {
        FilterKind::Sweep => Filterart::Sweep,
        FilterKind::Lp => Filterart::Tief,
        FilterKind::Hp => Filterart::Hoch,
        FilterKind::Bp => Filterart::Band,
    }
}
impl KanonischerKanal {
    #[cfg(test)]
    pub(crate) fn test_effekt_anzahl(&self) -> usize {
        self.effekte.len()
    }

    #[cfg(test)]
    pub(crate) fn test_effekt_send(&self, id: &ObjectId) -> Option<f32> {
        self.effekte
            .iter()
            .find(|effekt| &effekt.id == id)
            .map(|effekt| effekt.send)
    }

    pub(crate) fn neu(c: &ChannelSettings, rate: u32, bpm: f64) -> Result<Self, String> {
        Self::neu_mit_fx_bahnen(c, rate, bpm, &[])
    }

    pub(crate) fn neu_mit_fx_bahnen(
        c: &ChannelSettings,
        rate: u32,
        bpm: f64,
        automatisierte_mix_ids: &[ObjectId],
    ) -> Result<Self, String> {
        let mut eq = [Isolator::neu(rate as f32), Isolator::neu(rate as f32)];
        for w in &mut eq {
            w.setze_trennung(
                c.filter.crossover_hz[0] as f32,
                c.filter.crossover_hz[1] as f32,
            );
        }
        // Benutzertrennungen müssen vom ersten hörbaren Frame an gelten.
        for _ in 0..rate {
            if eq.iter().all(Isolator::ruht) {
                break;
            }
            for w in &mut eq {
                let _ = w.schritt(0.0, 1.0, 1.0, 1.0);
            }
        }
        let gains = c.eq.map(|v| {
            knopf_zu_gain(
                v as f32,
                c.isolator,
                c.filter.boost_db as f32,
                c.filter.cut_db as f32,
            )
        });
        let art = filterart(c.filter.kind);
        let mut filter = Sweep::neu(rate as f32);
        filter.setze_art(art);
        filter.stelle(c.filter.position as f32, c.filter.resonance as f32);
        for _ in 0..rate {
            if filter.ruht() {
                break;
            }
            let _ = filter.schritt(0.0, 0.0);
        }
        let mut effekte = Vec::new();
        for e in c
            .effects
            .iter()
            .filter(|e| effekt_aktiv(c, e, || automatisierte_mix_ids.contains(&e.id)))
        {
            if effekte.len() >= 32 {
                return Err("Ein Kanal hat mehr als 32 aktive Effekte".into());
            }
            let werk = match e.kind {
                EffectKind::Echo => {
                    let mut w = super::dsp::Echo::neu(rate as f32);
                    w.setze_zeit(e.beats * 60.0 / bpm);
                    w.setze_rueckkopplung(e.length as f32);
                    w.setze_daempfung(e.damping as f32);
                    Werk::Echo(w)
                }
                EffectKind::Hall => {
                    let mut w = super::dsp::Hall::neu(rate as f32);
                    w.setze_groesse(e.length as f32);
                    w.setze_daempfung(e.damping as f32);
                    Werk::Hall(Box::new(w))
                }
                EffectKind::Filter => Werk::Filter(super::dsp::InsertFilter::neu(
                    rate,
                    &filter_parameter(e).map_err(|grund| grund.to_string())?,
                )),
                EffectKind::Saturation => Werk::Saturation(super::dsp::InsertSaturation::neu(
                    rate,
                    &saettigung_parameter(e).map_err(|grund| grund.to_string())?,
                )),
                EffectKind::Compressor => Werk::Compressor(super::dsp::InsertCompressor::neu(
                    rate,
                    &kompressor_parameter(e).map_err(|grund| grund.to_string())?,
                )),
                EffectKind::DistortionChain => {
                    // Die Kette nach Schlüssel bauen (dieselben Namen wie im Projekt) und die Mischung aus `mix`.
                    let mut werte = super::dsp::verzerrer_vorgaben();
                    for (name, wert) in verzerrer_parameter(e)?.werte() {
                        if let Some(platz) =
                            super::dsp::verzerrer_index(name).and_then(|i| werte.get_mut(i))
                        {
                            *platz = wert as f32;
                        }
                    }
                    werte[super::dsp::VERZERRER_MIX] = e.mix as f32;
                    Werk::DistortionChain(Box::new(super::dsp::DistortionChain::neu(rate, &werte)))
                }
                EffectKind::Movement => Werk::Movement(Box::new(super::dsp::Bewegung::neu(
                    rate,
                    bpm,
                    e.mix,
                    &bewegung_parameter(e)?,
                ))),
                EffectKind::Gate => Werk::Gate(Box::new(super::dsp::Takttor::neu(
                    rate,
                    bpm,
                    &takttor_parameter(e)?,
                ))),
                _ => Werk::Spureffekt(super::dsp::baue_spureffekt(e, rate, bpm)?),
            };
            let send = (e.mix * c.effekt_send_faktor()) as f32;
            effekte.push(Effekt {
                id: e.id.clone(),
                werk,
                mix: Glaetter::neu(rate as f32, TAU_MIX_MS, e.mix as f32),
                send,
                send_faktor: if e.kind.ist_vollsignal_insert() {
                    1.0
                } else {
                    c.effekt_send_faktor() as f32
                },
                beats: e.beats,
                sidechain: None,
                send_glatt: Glaetter::neu(rate as f32, TAU_MIX_MS, send),
                laenge: Glaetter::neu(rate as f32, TAU_LIVE_MS, e.length as f32),
                daempfung: Glaetter::neu(rate as f32, TAU_LIVE_MS, e.damping as f32),
                gleitet: false,
                kurz: super::effektfolge::effekt_kurz(&e.id.0),
                basis: super::effektfolge::effekt_basiswerte(e),
                gefahren: 0,
                hand: 0,
                bau: super::effektfolge::effekt_bau(e),
                fahne: matches!(
                    e.kind,
                    EffectKind::Echo
                        | EffectKind::Hall
                        | EffectKind::TapeEcho
                        | EffectKind::FrequencyShifter
                        | EffectKind::GrainCloud
                        | EffectKind::Resonator
                ),
                haelt: matches!(
                    e.kind,
                    EffectKind::Filter
                        | EffectKind::ClubFilter
                        | EffectKind::Gate
                        | EffectKind::Vowel
                ),
            });
        }
        Ok(Self {
            eq,
            gains,
            filter,
            filter_art: art,
            filter_aktiv: abbildung_fuer(art, c.filter.position as f32).0 != Modus::Aus,
            resonanz: c.filter.resonance as f32,
            position: c.filter.position as f32,
            effekte,
            trim: 10.0f32.powf(c.trim_db as f32 / 20.0),
            gain: crate::schnitt::db_zu_linear_bounce(c.gain_db as f32),
            gain_glatt: None,
            gain_bahn: false,
            eingang_still: true,
            rate: rate as f32,
            // Dieselbe Funktion wie im Schnitt: eine Formel, eine Klemmung.
            balance: crate::schnitt::pan_gains(c.pan as f32),
            bpm,
            rampen: LiveRampen::neu(rate),
        })
    }

    /// Ein Live-Wert nach Platz und Kennung. `index` zählt die gebauten Effekte, der Steuerpfad hat Art und Bereich
    /// geprüft; hier wird nur das Ziel eines Glätters gesetzt ([`setze_live_ziel`]) — die Vollsignal-Inserts gleiten über
    /// ihren Mix-Glätter und ihre eigenen Parameter-Glätter, Echo und Hall über die Live-Glätter ([`TAU_MIX_MS`],
    /// [`TAU_LIVE_MS`]). Beats stellen die Echozeit über die Kopfblende des Echos (`Echo::setze_zeit`).
    #[inline]
    pub(crate) fn effekt_live(&mut self, index: usize, kennung: u8, wert: f32, gleiten: bool) {
        use super::effektfolge::{EFFEKT_LOSLASSEN, LIVE_BEATS};
        let los = kennung & EFFEKT_LOSLASSEN != 0;
        let kennung = kennung & !EFFEKT_LOSLASSEN;
        if !wert.is_finite() || index >= self.effekte.len() {
            return;
        }
        // Führt eine Fahrt den Regler, nimmt die Hand ihn ihr ab; eine Tat ändert nur, was danach gilt.
        if let Some(e) = self.effekte.get_mut(index) {
            let bit = 1u128.checked_shl(u32::from(kennung)).unwrap_or(0);
            if let Some(b) = e.basis.get_mut(usize::from(kennung)) {
                *b = wert;
            }
            if los {
                e.hand &= !bit;
            }
            if e.gefahren & bit != 0 {
                if gleiten && !los {
                    e.hand |= bit;
                } else if e.hand & bit == 0 {
                    return;
                }
            }
        }
        if kennung == LIVE_BEATS {
            let bpm = self.bpm;
            if let Some(e) = self.effekte.get_mut(index)
                && let Werk::Echo(w) = &mut e.werk
                && wert > 0.0
            {
                e.beats = f64::from(wert);
                w.setze_zeit(e.beats * 60.0 / bpm);
            }
            return;
        }
        let Ok(platz) = u8::try_from(index) else {
            return;
        };
        if gleiten {
            // Die Periode der Bewegung in Schlägen ist eine Wahl: Zwischenwerte wären Perioden, die niemand gewählt hat.
            let eigene_rampe = match self.effekte.get(index).map(|e| &e.werk) {
                Some(Werk::DistortionChain(_)) => true,
                Some(Werk::Movement(_)) => kennung == super::effektfolge::LIVE_PERIODE,
                // Schritte, Schrittzahl, Schrittdauer und Haltezeit sind Wahlen.
                Some(Werk::Gate(_)) => kennung >= super::effektfolge::LIVE_TORWAHL,
                Some(Werk::Spureffekt(_)) => super::effektfolge::effekt_live_gang(kennung).0,
                _ => false,
            };
            if !eigene_rampe && self.rampen.live(platz, kennung, wert) {
                return;
            }
        } else {
            self.rampen.verwirf(platz, kennung);
        }
        setze_live_ziel(&mut self.effekte, index, kennung, wert);
    }

    /// Der Wert einer Reglerfahrt für den Effekt mit der Kurzform `effekt`: ein Glätterziel im Kontrolltakt
    /// der Bank. Hält die Hand den Regler, ruht die Fahrt bis zu ihrer Freigabe. Keine Allokation.
    #[inline]
    pub(crate) fn fahrt_wert(&mut self, effekt: u32, kennung: u8, wert: f32) {
        if !wert.is_finite() {
            return;
        }
        let bit = 1u128.checked_shl(u32::from(kennung)).unwrap_or(0);
        for index in 0..self.effekte.len() {
            let Some(e) = self.effekte.get_mut(index) else {
                continue;
            };
            if e.kurz != effekt {
                continue;
            }
            if e.gefahren & bit == 0 {
                e.gefahren |= bit;
                self.rampen.verwirf(index as u8, kennung);
            } else if e.hand & bit != 0 {
                continue;
            }
            setze_live_ziel(&mut self.effekte, index, kennung, wert);
        }
    }

    /// Die Fahrt gibt den Regler frei: Der gespeicherte Wert gilt wieder, geglättet wie jeder andere.
    pub(crate) fn fahrt_frei(&mut self, effekt: u32, kennung: u8) {
        let bit = 1u128.checked_shl(u32::from(kennung)).unwrap_or(0);
        for index in 0..self.effekte.len() {
            let Some(e) = self.effekte.get_mut(index) else {
                continue;
            };
            if e.kurz != effekt || e.gefahren & bit == 0 {
                continue;
            }
            e.gefahren &= !bit;
            let hand = e.hand & bit != 0;
            e.hand &= !bit;
            let basis = e.basis.get(usize::from(kennung)).copied();
            // Unter der Hand steht das Ziel schon auf ihrem Wert (samt Rampe).
            if !hand && let Some(basis) = basis.filter(|b| b.is_finite()) {
                setze_live_ziel(&mut self.effekte, index, kennung, basis);
            }
        }
    }

    pub(crate) fn effekt_mix(&mut self, id: &ObjectId, wert: f32) -> bool {
        let Some(effekt) = self.effekte.iter_mut().find(|e| &e.id == id) else {
            return false;
        };
        if wert.is_finite() {
            let wert = wert.clamp(0.0, 1.0);
            match &mut effekt.werk {
                // Der direkte Weg setzt den Live-Glätter ohne Rampe mit: Beide Wege meinen denselben Send.
                Werk::Echo(_) | Werk::Hall(_) => {
                    effekt.send = wert * effekt.send_faktor;
                    effekt.send_glatt.setze_sofort(effekt.send);
                }
                // Nur das Ziel: Der Schritt fährt den Anteil darauf zu, statt zu springen. Der Gruppenbus setzt hier
                // je Abtastwert erst den Projektwert und dann den Bahnwert; es zählt das Ziel beim nächsten Schritt.
                Werk::Filter(_) | Werk::Saturation(_) | Werk::Compressor(_) | Werk::Gate(_) => {
                    effekt.mix.setze_ziel(wert)
                }
                // Die Kette mischt selbst; ihr Regler rampt nach dem Abstand der Werte (je Frame gesetzt: 5 ms).
                Werk::DistortionChain(w) => w.setze(super::dsp::VERZERRER_MIX, wert),
                Werk::Movement(w) => w.parameter("mix", f64::from(wert)),
                Werk::Spureffekt(w) => w.parameter("mix", f64::from(wert)),
            }
        }
        true
    }

    pub(crate) fn effekt_daempfung(&mut self, id: &ObjectId, wert: f32) -> bool {
        let Some(effekt) = self.effekte.iter_mut().find(|e| &e.id == id) else {
            return false;
        };
        if !wert.is_finite() {
            return true;
        }
        let wert = wert.clamp(0.0, 1.0);
        // Der direkte Weg setzt den Live-Glätter ohne Rampe mit.
        effekt.daempfung.setze_sofort(wert);
        match &mut effekt.werk {
            Werk::Echo(echo) => echo.setze_daempfung(wert),
            Werk::Hall(hall) => hall.setze_daempfung(wert),
            Werk::Filter(_)
            | Werk::Saturation(_)
            | Werk::Compressor(_)
            | Werk::DistortionChain(_)
            | Werk::Movement(_)
            | Werk::Gate(_)
            | Werk::Spureffekt(_) => {
                return false;
            }
        }
        true
    }

    /// Bindung erfolgt einmal im Worker nach validiertem Graphaufbau.
    pub(crate) fn verbinde_sidechain(&mut self, id: &ObjectId, bus: usize) {
        if let Some(effekt) = self.effekte.iter_mut().find(|e| &e.id == id) {
            effekt.sidechain = Some(bus);
        }
    }

    pub(crate) fn effekt_parameter(&mut self, id: &ObjectId, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let Some(effekt) = self.effekte.iter_mut().find(|e| &e.id == id) else {
            return;
        };
        match &mut effekt.werk {
            Werk::Filter(w) => w.parameter(name, wert),
            Werk::Saturation(w) => w.parameter(name, wert),
            Werk::Compressor(w) => w.parameter(name, wert),
            Werk::DistortionChain(w) => w.parameter(name, wert),
            Werk::Movement(w) => w.parameter(name, wert),
            Werk::Gate(w) => w.parameter(name, wert),
            Werk::Spureffekt(w) => w.parameter(name, wert),
            Werk::Echo(_) | Werk::Hall(_) => {}
        }
    }
    pub(crate) fn tempo(&mut self, bpm: f64) {
        self.bpm = bpm;
        for e in &mut self.effekte {
            match &mut e.werk {
                Werk::Echo(w) => w.setze_zeit(e.beats * 60.0 / bpm),
                Werk::Movement(w) => w.tempo(bpm),
                Werk::Gate(w) => w.tempo(bpm),
                Werk::Spureffekt(w) => w.tempo(bpm),
                _ => {}
            }
        }
    }

    /// Ein neuer Lauf beginnt: Frei laufende Bewegungen fangen vorn an, wie im Render.
    pub(crate) fn lauf_beginnt(&mut self) {
        for e in &mut self.effekte {
            match &mut e.werk {
                Werk::Movement(w) => w.lauf_beginnt(),
                Werk::Gate(w) => w.lauf_beginnt(),
                Werk::Spureffekt(w) => w.lauf_beginnt(),
                _ => {}
            }
        }
    }

    /// Das Stück wird angehalten: Der Klangkörper dämpft seine Saiten, Echo und Hall klingen aus.
    pub(crate) fn lauf_endet(&mut self) {
        for e in &mut self.effekte {
            if let Werk::Spureffekt(w) = &mut e.werk {
                w.lauf_endet();
            }
        }
    }

    #[inline]
    pub(crate) fn schlaglage(&mut self, schlaege: f64) {
        for e in &mut self.effekte {
            match &mut e.werk {
                Werk::Movement(w) => w.schlaglage(schlaege),
                Werk::Gate(w) => w.schlaglage(schlaege),
                Werk::Spureffekt(w) => w.schlaglage(schlaege),
                _ => {}
            }
        }
    }

    /// Die Lage an dem Frame, auf dem diese Spur gerade anschlägt. Keine Allokation.
    #[inline]
    pub(crate) fn lage_am_anschlag(&mut self, schlaege: f64) {
        for e in &mut self.effekte {
            if let Werk::Spureffekt(w) = &mut e.werk {
                w.schlaglage(schlaege);
            }
        }
    }

    /// Ein Anschlag der Stimme `stimme`: Ein Takttor, das auf sie hört, geht auf. Keine Allokation.
    #[inline]
    pub(crate) fn anschlag(&mut self, stimme: usize, staerke: u8) {
        for e in &mut self.effekte {
            if let Werk::Gate(w) = &mut e.werk {
                w.anschlag(stimme, staerke);
            }
        }
    }
    pub(crate) fn linear_gain(&mut self, v: f32) {
        self.gain = v;
        // Der Gruppenbus des Schnitts setzt je Frame; gleitet der Pegel schon (Klang je Muster), folgt der Glätter.
        if let Some(g) = self.gain_glatt.as_mut() {
            g.setze_ziel(v);
        }
    }

    /// Ein Punkt einer Pegelbahn des Musters: ein Ziel desselben Glätters wie live
    /// (`Sequenzer::setze_stimme_gain_aus_bahn`), nie ein harter Sprung. Im Renderweg je Ereignis: keine Allokation.
    pub(crate) fn bahn_gain(&mut self, v: f32) {
        if v.is_finite() {
            self.gain_bahn = true;
            self.fuehre_gain(v.clamp(0.0, 4.0));
        }
    }

    /// Das Fenster der Pegelbahn endet: Der Pegel der Spur gilt wieder.
    pub(crate) fn bahn_gain_frei(&mut self) {
        if std::mem::take(&mut self.gain_bahn) {
            self.fuehre_gain(self.gain);
        }
    }

    /// Führt den Glätter auf `v`; er beginnt am Pegel, den der Kanal gerade trägt. Klingt der Kanal gerade gar nicht, gilt
    /// `v` sofort, wie live an einer schweigenden Stimme.
    fn fuehre_gain(&mut self, v: f32) {
        let sofort =
            self.eingang_still && self.wirkung_ruht() && !super::sequenzer::klang_gleitet_immer();
        let (rate, start) = (self.rate, if sofort { v } else { self.gain });
        let glaetter = self
            .gain_glatt
            .get_or_insert_with(|| Glaetter::neu(rate, super::sequenzer::TAU_STIMME_MS, start));
        if sofort {
            glaetter.setze_sofort(v);
        } else {
            glaetter.setze_ziel(v);
        }
    }

    /// Der Spurpegel aus dem Satz eines Musters: ein Ziel, kein Sprung — derselbe Glätter wie live
    /// (`Sequenzer::setze_stimme_gain`, `TAU_STIMME_MS`, Klemmung 0 bis 4), sonst knackte ein Ton, der über die
    /// Musterkante klingt, im Render und nicht live. Der Glätter beginnt beim ersten Ereignis am Pegel, den der Kanal
    /// gerade trägt. Im Renderweg je Ereignis: keine Allokation.
    pub(crate) fn klang_gain(&mut self, v: f32) {
        if !v.is_finite() {
            return;
        }
        let v = v.clamp(0.0, 4.0);
        // Führt gerade eine Pegelbahn, merkt der Kanal den Pegel nur, wie live.
        if !self.gain_bahn {
            self.fuehre_gain(v);
        }
        self.gain = v;
    }

    /// Der Pegel dieses Frames: der Glätter, wenn der Klang je Muster ihn angelegt hat, sonst `gain`.
    #[inline]
    fn gain_jetzt(&mut self) -> f32 {
        match self.gain_glatt.as_mut() {
            Some(g) => g.naechstes(),
            None => self.gain,
        }
    }
    pub(crate) fn balance(&mut self, pan: f32) {
        self.balance = crate::schnitt::pan_gains(pan);
    }
    pub(crate) fn filterposition(&mut self, v: f32) {
        if self.position == v {
            return;
        }
        self.position = v;
        self.filter.stelle(v, self.resonanz);
        self.filter_aktiv = abbildung_fuer(self.filter_art, v).0 != Modus::Aus;
    }
    pub(crate) fn schritt_vor_fader(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.schritt_vor_fader_mit_sidechain(l, r, &[])
    }
    pub(crate) fn schritt_vor_fader_mit_sidechain(
        &mut self,
        l: f32,
        r: f32,
        keys: &[(f32, f32)],
    ) -> (f32, f32) {
        self.schritt_mit_ohr(l, r, keys, |_, _| {})
    }
    /// Derselbe Frame; `hinter` bekommt den Ton hinter jedem Effekt, die Plätze ab 1 gezählt.
    #[inline(always)]
    fn schritt_mit_ohr(
        &mut self,
        mut l: f32,
        mut r: f32,
        keys: &[(f32, f32)],
        mut hinter: impl FnMut(usize, (f32, f32)),
    ) -> (f32, f32) {
        // Für den Klangpegel je Muster: ein Vergleich je Frame.
        self.eingang_still = l == 0.0 && r == 0.0;
        l *= self.trim;
        r *= self.trim;
        if self.gains != [1.0; 3] {
            l = self.eq[0].schritt(l, self.gains[0], self.gains[1], self.gains[2]);
            r = self.eq[1].schritt(r, self.gains[0], self.gains[1], self.gains[2]);
        }
        // Zurück in der Mitte gleitet er noch in den Eingang (`Sweep`, Halte-Blende), wie live im Kanalzug.
        if self.filter_aktiv || !self.filter.herkunft_durchlass() {
            (l, r) = self.filter.schritt(l, r);
        }
        self.ziehe_rampen();
        for (platz, e) in (1..).zip(&mut self.effekte) {
            (l, r) = schritt_effekt(e, l, r, keys);
            hinter(platz, (l, r));
        }
        (l, r)
    }

    /// Was die Live-Ansicht von der Kette zeigt, einmal je Block: `spitzen` am Eingang und hinter jedem Effekt, und was ein
    /// Effekt in diesem Augenblick rechnet — der Kompressor den Pegel seines Fühlers in dBFS, die Bewegung ihre Lage im
    /// Umlauf (0 bis 1), das Takttor, wie weit es offen steht (0 bis 1), der Clubfilter seine gefahrene Lage, Sprechen die
    /// Stelle in seiner Folge (0 bis 16), der Klangkörper seine Saiten, die Dichte ihre Fühler. Die übrigen nennen nichts.
    pub(crate) fn beschreibe(&self, spitzen: [f32; MAX_KANAL_EFFEKTE + 1]) -> Kette {
        let [ein, hinter @ ..] = spitzen;
        let mut kette = Kette {
            ein,
            ..Kette::KEINE
        };
        for ((platz, e), pegel) in kette.plaetze.iter_mut().zip(&self.effekte).zip(hinter) {
            *platz = Kettenplatz {
                kurz: e.kurz,
                pegel,
                jetzt: match &e.werk {
                    Werk::Compressor(w) => w.fuehler_db(),
                    Werk::Movement(w) => w.umlauf(),
                    Werk::Gate(w) => w.offen(),
                    Werk::Spureffekt(w) => w.jetzt(),
                    Werk::Echo(_)
                    | Werk::Hall(_)
                    | Werk::Filter(_)
                    | Werk::Saturation(_)
                    | Werk::DistortionChain(_) => f32::NAN,
                },
            };
        }
        kette
    }

    #[inline]
    fn ziehe_rampen(&mut self) {
        if self.rampen.laeuft() {
            let effekte = &mut self.effekte;
            self.rampen.schritt(|index, kennung, wert| {
                setze_live_ziel(effekte, usize::from(index), kennung, wert);
            });
        }
    }
    pub(crate) fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (l, r) = self.schritt_vor_fader(l, r);
        let gain = self.gain_jetzt();
        (l * gain * self.balance.0, r * gain * self.balance.1)
    }
    pub(crate) fn schritt_mit_sidechain(
        &mut self,
        l: f32,
        r: f32,
        keys: &[(f32, f32)],
    ) -> (f32, f32) {
        let (l, r) = self.schritt_vor_fader_mit_sidechain(l, r, keys);
        let gain = self.gain_jetzt();
        (l * gain * self.balance.0, r * gain * self.balance.1)
    }
    pub(crate) fn ruht(&self) -> bool {
        // Ein gleitender Klangpegel hält wach, sonst fröre seine Rampe ein.
        self.gain_glatt.as_ref().is_none_or(Glaetter::ruht) && self.wirkung_ruht()
    }

    /// Ruhen Isolator, Filter und Effekte (alles vor dem Pegel)? Teil von [`Self::ruht`]; der Klangpegel je Muster
    /// fragt es ohne den Glätter.
    fn wirkung_ruht(&self) -> bool {
        (self.gains == [1.0; 3] || self.eq.iter().all(Isolator::ruht))
            && self.filter.ruht()
            && self.effekte.iter().all(effekt_ruht)
    }

    pub(crate) fn saeubere(&mut self) {
        for weiche in &mut self.eq {
            weiche.saeubere();
        }
        self.filter.saeubere();
        self.effekte.iter_mut().for_each(saeubere_effekt);
    }

    /// Nur Tests: ob ein Zustand eines Filter-Inserts subnormal ist.
    #[cfg(test)]
    pub(crate) fn test_insert_zustand_subnormal(&self) -> bool {
        self.effekte.iter().any(|e| match &e.werk {
            Werk::Filter(w) => w.test_zustand().iter().any(|z| z.is_subnormal()),
            Werk::Echo(_)
            | Werk::Hall(_)
            | Werk::Saturation(_)
            | Werk::Compressor(_)
            | Werk::DistortionChain(_)
            | Werk::Movement(_)
            | Werk::Gate(_)
            | Werk::Spureffekt(_) => false,
        })
    }
}

/// Ein Frame durch einen Effekt, samt seinem Trocken/Nass — in der Kette, im Übergang eines Umbaus und beim
/// Ausklingen ([`tausch`]) dieselbe Rechnung.
#[inline(always)]
fn schritt_effekt(e: &mut Effekt, l: f32, r: f32, keys: &[(f32, f32)]) -> (f32, f32) {
    if e.gleitet {
        e.ziehe_live_nach();
    }
    match &mut e.werk {
        Werk::Echo(w) => {
            let wet = w.schritt(l * e.send, r * e.send);
            (l + wet.0, r + wet.1)
        }
        Werk::Hall(w) => {
            let wet = w.schritt(l * e.send, r * e.send);
            (l + wet.0, r + wet.1)
        }
        Werk::Filter(w) => vollsignal_mix(l, r, w.schritt(l, r), e.mix.naechstes()),
        Werk::Saturation(w) => vollsignal_mix(l, r, w.schritt(l, r), e.mix.naechstes()),
        Werk::Compressor(w) => {
            let nass = match e.sidechain {
                Some(index) => {
                    w.schritt_mit_detektor(l, r, keys.get(index).copied().unwrap_or((0.0, 0.0)))
                }
                None => w.schritt(l, r),
            };
            vollsignal_mix(l, r, nass, e.mix.naechstes())
        }
        Werk::DistortionChain(w) => w.schritt(l, r),
        // Ebenso: Die Bewegung mischt hinter ihrer Weiche mit gleicher Leistung.
        Werk::Movement(w) => w.schritt(l, r),
        Werk::Spureffekt(w) => w.schritt(l, r),
        Werk::Gate(w) => vollsignal_mix(l, r, w.schritt(l, r), e.mix.naechstes()),
    }
}

/// Ob ein Effekt ausgeklungen ist und kein Regler mehr gleitet.
#[inline]
fn effekt_ruht(e: &Effekt) -> bool {
    match &e.werk {
        Werk::Echo(w) => w.ruht(),
        Werk::Hall(w) => w.ruht(),
        Werk::Filter(w) => w.ruht(),
        // Ein gleitender Drive hält wach, sonst fröre seine Rampe ein.
        Werk::Saturation(w) => w.ruht(),
        Werk::Compressor(w) => w.ruht(),
        Werk::DistortionChain(w) => w.ruht(),
        Werk::Movement(w) => w.ruht(),
        Werk::Gate(w) => w.ruht(),
        Werk::Spureffekt(w) => w.ruht(),
    }
}

/// Räumt Denormals und NaN/Inf aus einem Effekt, einmal je Block.
fn saeubere_effekt(e: &mut Effekt) {
    match &mut e.werk {
        Werk::Filter(w) => w.saeubere(),
        Werk::Saturation(w) => w.saeubere(),
        // Die Kette säubert Denormals im eigenen Kontrolltakt und hier NaN/Inf.
        Werk::DistortionChain(w) => w.saeubere(),
        // Die Bewegung und die Spureffekte räumen im eigenen Kontrolltakt: Schwelle, NaN und Inf an Eingang,
        // Leitung und Zuständen.
        Werk::Movement(_) | Werk::Spureffekt(_) => {}
        Werk::Gate(w) => w.saeubere(),
        // Echo und Hall klemmen ihre Rückkopplung je Abtastwert selbst (`echo.rs`, `hall.rs`), der Kompressor
        // seine Hülle (`InsertCompressor::schritt`), und der Mix-Glätter ebenso.
        Werk::Echo(_) | Werk::Hall(_) | Werk::Compressor(_) => {}
    }
}

#[inline]
fn vollsignal_mix(trocken_l: f32, trocken_r: f32, nass: (f32, f32), mix: f32) -> (f32, f32) {
    if mix <= 0.0 {
        (trocken_l, trocken_r)
    } else if mix >= 1.0 {
        nass
    } else {
        (
            trocken_l + mix * (nass.0 - trocken_l),
            trocken_r + mix * (nass.1 - trocken_r),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{Effect, Parameters};
    #[test]
    fn neutraler_kanal_bewahrt_stereo_und_umgeht_die_allpassweiche() {
        let mut c = ChannelSettings::default();
        c.filter.crossover_hz = [120.0, 6000.0];
        let mut w = KanonischerKanal::neu(&c, 48000, 120.0).unwrap();
        for (l, r) in [(0.25, -0.3), (0.0, -0.0), (-0.2, 0.7), (0.0, 0.0)] {
            let out = w.schritt(l, r);
            assert_eq!(out.0.to_bits(), l.to_bits());
            assert_eq!(out.1.to_bits(), r.to_bits());
        }
    }

    #[test]
    fn mixbahn_haelt_nullmix_effekt_ueber_stabile_id_aktivierbar() {
        let id = ObjectId("fx:echo-stabil".into());
        let mut c = ChannelSettings {
            effect_send: 0.8,
            ..ChannelSettings::default()
        };
        c.effects.push(Effect {
            id: id.clone(),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.25,
            parameters: Parameters::new(),
        });
        let mut kanal =
            KanonischerKanal::neu_mit_fx_bahnen(&c, 48_000, 120.0, std::slice::from_ref(&id))
                .unwrap();
        assert_eq!(kanal.effekte.len(), 1);
        assert_eq!(kanal.effekte[0].send, 0.0);
        assert!(kanal.effekt_mix(&id, 0.5));
        assert_eq!(kanal.effekte[0].send, 0.4);
        assert!(kanal.effekt_daempfung(&id, 0.75));
        assert!(!kanal.effekt_mix(&ObjectId("fx:other".into()), 1.0));

        c.effects[0].enabled = false;
        let disabled = KanonischerKanal::neu_mit_fx_bahnen(&c, 48_000, 120.0, &[id]).unwrap();
        assert!(disabled.effekte.is_empty());
    }

    #[test]
    fn saettigungsinsert_hat_dry_mix_und_arbeitet_ohne_effect_send() {
        let make = |mix| {
            let mut c = ChannelSettings {
                effect_send: 0.0,
                ..ChannelSettings::default()
            };
            c.effects.push(Effect {
                id: ObjectId("fx:saturation-channel".into()),
                kind: EffectKind::Saturation,
                enabled: true,
                bypassed: false,
                mix,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: [("driveDb".into(), serde_json::json!(18.0))]
                    .into_iter()
                    .collect(),
            });
            c
        };

        let mut trocken = KanonischerKanal::neu(&make(0.0), 48_000, 120.0).unwrap();
        assert!(trocken.effekte.is_empty());
        let input = (1.5f32, -0.25f32);
        let output = trocken.schritt(input.0, input.1);
        assert_eq!(
            (output.0.to_bits(), output.1.to_bits()),
            (input.0.to_bits(), input.1.to_bits())
        );

        let mut nass = KanonischerKanal::neu(&make(1.0), 48_000, 120.0).unwrap();
        assert_eq!(
            nass.effekte.len(),
            1,
            "Vollsignal-Inserts brauchen keinen Send"
        );
        let output = nass.schritt(input.0, input.1);
        assert_ne!(output.0.to_bits(), input.0.to_bits());
        assert_ne!(output.1.to_bits(), input.1.to_bits());
    }

    #[test]
    fn filter_und_saettigung_werden_in_der_kanonischen_reihenfolge_verarbeitet() {
        let filter = || Effect {
            id: ObjectId("fx:order-filter".into()),
            kind: EffectKind::Filter,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: [
                ("mode".into(), serde_json::json!("lowpass")),
                ("cutoffHz".into(), serde_json::json!(1_800.0)),
                (
                    "resonanceQ".into(),
                    serde_json::json!(std::f64::consts::FRAC_1_SQRT_2),
                ),
            ]
            .into_iter()
            .collect(),
        };
        let saturation = || Effect {
            id: ObjectId("fx:order-saturation".into()),
            kind: EffectKind::Saturation,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: [("driveDb".into(), serde_json::json!(18.0))]
                .into_iter()
                .collect(),
        };
        let make = |filter_first: bool| {
            let mut channel = ChannelSettings {
                effect_send: 0.0,
                ..ChannelSettings::default()
            };
            channel.effects = if filter_first {
                vec![filter(), saturation()]
            } else {
                vec![saturation(), filter()]
            };
            KanonischerKanal::neu(&channel, 48_000, 120.0).unwrap()
        };
        let mut filter_first = make(true);
        let mut saturation_first = make(false);
        let mut unterschied = 0.0f64;
        for frame in 0..24_000 {
            let phase = std::f64::consts::TAU * frame as f64 / 48.0;
            let input = (0.35 * phase.sin()) as f32;
            let a = filter_first.schritt(input, input).0;
            let b = saturation_first.schritt(input, input).0;
            unterschied += f64::from((a - b).abs());
        }
        assert!(
            unterschied > 100.0,
            "vertauschte Insert-Reihenfolge muss den Sinusverlauf aendern"
        );
    }

    /// Säubern erreicht die Zustände des Kanals: Isolator, Kanalfilter und ein 20-Hz-Filter-Insert klingen
    /// nach einem Impuls 200 000 Abtastwerte lang aus; nach `saeubere` ist kein Insert-Zustand und keine
    /// Ausgabe subnormal.
    #[test]
    fn kanal_klingt_nach_dem_saeubern_sauber_aus() {
        let mut c = ChannelSettings {
            eq: [0.8, 0.3, 0.6],
            effect_send: 0.0,
            ..ChannelSettings::default()
        };
        c.filter.position = -0.5;
        c.effects.push(Effect {
            id: ObjectId("fx:ausklang-filter".into()),
            kind: EffectKind::Filter,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: [
                ("mode".into(), serde_json::json!("lowpass")),
                ("cutoffHz".into(), serde_json::json!(20.0)),
                (
                    "resonanceQ".into(),
                    serde_json::json!(std::f64::consts::FRAC_1_SQRT_2),
                ),
            ]
            .into_iter()
            .collect(),
        });
        let mut kanal = KanonischerKanal::neu(&c, 48_000, 120.0).unwrap();
        assert!(
            kanal.filter_aktiv && kanal.gains != [1.0; 3] && kanal.effekte.len() == 1,
            "Kontrolle: Isolator, Kanalfilter und Insert rechnen wirklich mit"
        );
        let _ = kanal.schritt(1.0, -1.0);
        for _ in 0..200_000 {
            let _ = kanal.schritt(0.0, 0.0);
        }
        kanal.saeubere();
        assert!(
            !kanal.test_insert_zustand_subnormal(),
            "ein Insert-Zustand ist nach dem Säubern subnormal"
        );
        let (l, r) = kanal.schritt(0.0, 0.0);
        for y in [l, r] {
            assert!(!y.is_subnormal(), "subnormale Ausgabe {y:e}");
            assert!(y.abs() < 1e-6, "nicht ausgeklungen: {y:e}");
        }
    }

    /// Der Mix eines Vollsignal-Inserts gleitet: Ein Hochpass auf Gleichspannung gibt trocken 0,5 und bearbeitet
    /// fast 0. Springt das Ziel von 0 auf 1 und zurück, wie es eine Rechteckbahn tut, ist kein Schritt zwischen zwei
    /// Abtastwerten grösser als 0,01. Steht der Glätter, ist Mix 0 Bit für Bit trocken und Mix 1 Bit für Bit der
    /// Insert allein.
    #[test]
    fn vollsignal_mix_gleitet_statt_zu_springen_und_steht_bitgleich() {
        let id = ObjectId("fx:rechteck-hochpass".into());
        let parameter = crate::projekt::effekt_parameter::FilterEffektParameter {
            mode: crate::projekt::effekt_parameter::FilterEffektModus::Highpass,
            cutoff_hz: 1_000.0,
            resonance_q: std::f64::consts::FRAC_1_SQRT_2,
        };
        let mut c = ChannelSettings {
            effect_send: 0.0,
            ..ChannelSettings::default()
        };
        c.effects.push(Effect {
            id: id.clone(),
            kind: EffectKind::Filter,
            enabled: true,
            bypassed: false,
            mix: 0.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: [
                ("mode".into(), serde_json::json!("highpass")),
                ("cutoffHz".into(), serde_json::json!(parameter.cutoff_hz)),
                (
                    "resonanceQ".into(),
                    serde_json::json!(parameter.resonance_q),
                ),
            ]
            .into_iter()
            .collect(),
        });
        let mut kanal =
            KanonischerKanal::neu_mit_fx_bahnen(&c, 48_000, 120.0, std::slice::from_ref(&id))
                .unwrap();
        let mut referenz = super::super::dsp::InsertFilter::neu(48_000, &parameter);
        let mut groesster_schritt = 0.0f32;
        let mut vorher = 0.5f32;
        for frame in 0..72_000usize {
            // Die Rechteckbahn: 0 bis 0,5 s, 1 bis 1,0 s, danach wieder 0.
            let ziel = if (24_000..48_000).contains(&frame) {
                1.0
            } else {
                0.0
            };
            assert!(kanal.effekt_mix(&id, ziel));
            // Vor dem Fader: Gemessen wird der Insert, nicht Fader und Balance dahinter.
            let (l, _) = kanal.schritt_vor_fader(0.5, 0.5);
            let nass = referenz.schritt(0.5, 0.5).0;
            groesster_schritt = groesster_schritt.max((l - vorher).abs());
            vorher = l;
            if !(24_000..60_000).contains(&frame) {
                assert_eq!(
                    l.to_bits(),
                    0.5f32.to_bits(),
                    "Mix 0 ist trocken (Frame {frame})"
                );
            }
            if (36_000..48_000).contains(&frame) {
                assert_eq!(
                    l.to_bits(),
                    nass.to_bits(),
                    "Mix 1 ist nass (Frame {frame})"
                );
                assert!(
                    nass.abs() < 0.01,
                    "Kontrolle: nass liegt weit unter trocken ({nass})"
                );
            }
        }
        assert!(
            groesster_schritt < 0.01,
            "grösster Schritt {groesster_schritt} — der Mix springt"
        );
    }

    /// Der Send eines Echos gleitet und rastet bitgleich ein. Ein Live-Wert setzt nur das Ziel: Nach einem Frame
    /// liegt der Send zwischen altem und neuem Wert, nach einer Sekunde genau auf dem neuen, und der Gleitweg ruht
    /// wieder. Ein fremder Platz und ein nicht endlicher Wert ändern nichts.
    #[test]
    fn echo_send_gleitet_und_rastet_bitgleich_ein() {
        use super::super::effektfolge::LIVE_MIX;
        let id = ObjectId("fx:echo-live".into());
        let mut c = ChannelSettings::default();
        c.effects.push(Effect {
            id: id.clone(),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.5,
            beats: 0.5,
            length: 0.4,
            damping: 0.3,
            parameters: Parameters::new(),
        });
        let mut kanal = KanonischerKanal::neu(&c, 48_000, 120.0).unwrap();
        // Der erste Wert einer Hand setzt das Ziel sofort; erst die folgenden laufen über die Rampe.
        kanal.effekt_live(0, LIVE_MIX, 0.2, true);
        let _ = kanal.schritt(0.1, 0.1);
        let erster = kanal.test_effekt_send(&id).unwrap();
        assert!(erster < 0.5 && erster > 0.2, "der Send gleitet ({erster})");
        for _ in 0..48_000 {
            let _ = kanal.schritt(0.0, 0.0);
        }
        assert_eq!(
            kanal.test_effekt_send(&id).unwrap().to_bits(),
            0.2f32.to_bits()
        );
        assert!(!kanal.effekte[0].gleitet, "danach ruht der Gleitweg");
        kanal.effekt_live(5, LIVE_MIX, 1.0, true);
        kanal.effekt_live(0, LIVE_MIX, f32::NAN, true);
        assert!(!kanal.effekte[0].gleitet);
        assert_eq!(
            kanal.test_effekt_send(&id).unwrap().to_bits(),
            0.2f32.to_bits()
        );
    }

    /// Ein Kanal mit einem Hochpass als Vollsignal-Insert (Mix 1), eingeschwungen auf Gleichspannung 0,5: Der Ausgang ist
    /// dann `0,5 · (1 − Mix)` und zeigt den geglätteten Mix unmittelbar.
    fn hochpass_kanal() -> (KanonischerKanal, ObjectId) {
        let id = ObjectId("fx:hochpass".into());
        let mut c = ChannelSettings {
            effect_send: 0.0,
            ..ChannelSettings::default()
        };
        c.effects.push(Effect {
            id: id.clone(),
            kind: EffectKind::Filter,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: [
                ("mode".into(), serde_json::json!("highpass")),
                ("cutoffHz".into(), serde_json::json!(1_000.0)),
                (
                    "resonanceQ".into(),
                    serde_json::json!(std::f64::consts::FRAC_1_SQRT_2),
                ),
            ]
            .into_iter()
            .collect(),
        });
        let mut kanal = KanonischerKanal::neu(&c, 48_000, 120.0).unwrap();
        for _ in 0..4_800 {
            let _ = kanal.schritt_vor_fader(0.5, 0.5);
        }
        (kanal, id)
    }

    /// Eine Hand zieht den Mix in 30 Werten von 1 auf 0, je Bild einen (800 Frames, 16,7 ms bei 48 kHz).
    fn handzug(kanal: &mut KanonischerKanal, gleiten: bool, aus: &mut Vec<f32>) {
        use super::super::effektfolge::LIVE_MIX;
        for n in 1..=30u32 {
            kanal.effekt_live(0, LIVE_MIX, 1.0 - n as f32 / 30.0, gleiten);
            for _ in 0..800 {
                aus.push(kanal.schritt_vor_fader(0.5, 0.5).0);
            }
        }
    }

    /// Das Treppenmass: grösster Schritt je Frame durch den mittleren, über die Abstände 5 bis 29 (eingeschwungen).
    /// Eine Linie hat 1; ein Wert, der am Anfang jedes Abstands losrennt und am Ende steht, ein Vielfaches.
    fn treppe_b(aus: &[f32]) -> f32 {
        let fenster = &aus[4 * 800..29 * 800];
        let mut summe = 0.0f32;
        let mut groesster = 0.0f32;
        for paar in fenster.windows(2) {
            let schritt = (paar[1] - paar[0]).abs();
            summe += schritt;
            groesster = groesster.max(schritt);
        }
        groesster / (summe / (fenster.len() - 1) as f32)
    }

    /// Eine Hand stellt den Mix je Bild: Mit `gleiten` folgt der Ausgang einer Linie (Treppenmass unter 2), ohne
    /// Haufenaufruf, und nach dem letzten Wert steht er Bit für Bit trocken, die Bank ist leer. Kontrolle: derselbe
    /// Zug ohne `gleiten`.
    #[test]
    fn live_werte_gleiten_ueber_den_abstand_ohne_treppe() {
        let mut aus = Vec::with_capacity(30 * 800);
        let (mut alt, _) = hochpass_kanal();
        handzug(&mut alt, false, &mut aus);
        let treppe_alt = treppe_b(&aus);
        let (mut neu, _) = hochpass_kanal();
        aus.clear();
        crate::haufenzaehler::nullen();
        handzug(&mut neu, true, &mut aus);
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0),
            "die Rampe allokiert nicht"
        );
        let treppe_neu = treppe_b(&aus);
        assert!(
            treppe_alt > 3.0,
            "Kontrolle: ohne Rampe ist der Zug eine Treppe ({treppe_alt})"
        );
        assert!(
            treppe_neu < 2.0,
            "der Live-Weg treppt noch ({treppe_neu}, ohne Rampe {treppe_alt})"
        );
        for _ in 0..48_000 {
            let _ = neu.schritt_vor_fader(0.5, 0.5);
        }
        assert_eq!(
            neu.schritt_vor_fader(0.5, 0.5).0.to_bits(),
            0.5f32.to_bits(),
            "Mix 0 steht Bit für Bit trocken"
        );
        assert!(!neu.rampen.laeuft(), "nach dem Nachlauf ist die Bank leer");
    }

    #[test]
    fn ohne_live_werte_bitgleich() {
        use super::super::effektfolge::LIVE_MIX;
        let (mut satz, id) = hochpass_kanal();
        let (mut setter, _) = hochpass_kanal();
        for n in 0..30u32 {
            let mix = 1.0 - n as f32 / 40.0;
            let hz = 500.0 + 60.0 * n as f32;
            satz.effekt_live(0, LIVE_MIX, mix, false);
            satz.effekt_live(0, LIVE_CUTOFF, hz, false);
            assert!(setter.effekt_mix(&id, mix));
            setter.effekt_parameter(&id, "cutoffHz", f64::from(hz));
            for k in 0..800u32 {
                let x = (k as f32 * 0.05).sin() * 0.4;
                let a = satz.schritt_vor_fader(x, -x);
                let b = setter.schritt_vor_fader(x, -x);
                assert_eq!(
                    (a.0.to_bits(), a.1.to_bits()),
                    (b.0.to_bits(), b.1.to_bits()),
                    "Wert {n}, Frame {k}"
                );
            }
            assert!(!satz.rampen.laeuft(), "ein Satz belegt keinen Platz");
        }
    }

    /// Zwei Werte einer Hand starten eine Rampe zum Mix 0,2; mitten darin kommt ein Satz mit Mix 0. Danach steht der
    /// Ausgang Bit für Bit trocken. Kontrolle: derselbe Zug ohne Satz endet bei 0,2 (Ausgang 0,4) — die Rampe
    /// setzt an ihrem Ende ihr Ziel.
    #[test]
    fn satz_beendet_die_rampe() {
        use super::super::effektfolge::LIVE_MIX;
        let zug = |kanal: &mut KanonischerKanal| {
            kanal.effekt_live(0, LIVE_MIX, 0.9, true);
            for _ in 0..800 {
                let _ = kanal.schritt_vor_fader(0.5, 0.5);
            }
            kanal.effekt_live(0, LIVE_MIX, 0.2, true);
            for _ in 0..300 {
                let _ = kanal.schritt_vor_fader(0.5, 0.5);
            }
        };
        let (mut mit_satz, _) = hochpass_kanal();
        zug(&mut mit_satz);
        assert_ne!(mit_satz.rampen.laufend, 0, "Kontrolle: die Rampe läuft");
        mit_satz.effekt_live(0, LIVE_MIX, 0.0, false);
        assert_eq!(mit_satz.rampen.laufend, 0, "der Satz beendet die Rampe");
        let (mut ohne_satz, _) = hochpass_kanal();
        zug(&mut ohne_satz);
        for _ in 0..48_000 {
            let _ = mit_satz.schritt_vor_fader(0.5, 0.5);
            let _ = ohne_satz.schritt_vor_fader(0.5, 0.5);
        }
        assert_eq!(
            mit_satz.schritt_vor_fader(0.5, 0.5).0.to_bits(),
            0.5f32.to_bits()
        );
        let rest = ohne_satz.schritt_vor_fader(0.5, 0.5).0;
        assert!(
            (rest - 0.4).abs() < 1e-3,
            "ohne Satz endet die Rampe bei 0,2 ({rest})"
        );
    }

    /// Bei 48 kHz ergibt ein Abstand von 800 Frames die kürzeste Rampe (1 440 Frames, 30 ms), einer von 1 600 die
    /// längste (1 920, 40 ms); am Ende steht Bit für Bit der gelieferte Wert; die Grenzfrequenz läuft in Oktaven (in der
    /// Mitte zwischen 200 und 800 Hz stehen 400 Hz); nach dem Nachlauf ist der Platz frei; eine volle Bank nimmt nichts
    /// an. Die Kennung 4 ist die Grenzfrequenz.
    #[test]
    fn rampe_dauer_ende_oktaven_und_grenzen() {
        use super::super::effektfolge::{EFFEKT_LIVE_PARAMETER, LIVE_MIX};
        assert_eq!(EFFEKT_LIVE_PARAMETER[usize::from(LIVE_CUTOFF)], "cutoffHz");
        let mut bank = LiveRampen::neu(48_000);
        assert_eq!((bank.min, bank.max, bank.nachlauf), (1_440, 1_920, 4_800));
        let mut zuletzt = None;
        assert!(!bank.live(0, LIVE_MIX, 0.5), "der erste Wert setzt sofort");
        for _ in 0..800 {
            bank.schritt(|_, _, w| zuletzt = Some(w));
        }
        assert!(zuletzt.is_none(), "ohne Rampe schreibt die Bank nichts");
        assert!(bank.live(0, LIVE_MIX, 0.8));
        let platz = bank.platz_von(0, LIVE_MIX).unwrap();
        assert_eq!(bank.plaetze[platz].dauer, 1_440);
        for _ in 0..1_600 {
            bank.schritt(|_, _, w| zuletzt = Some(w));
        }
        assert_eq!(zuletzt.map(f32::to_bits), Some(0.8f32.to_bits()));
        assert!(bank.live(0, LIVE_MIX, 0.1));
        assert_eq!(bank.plaetze[platz].dauer, 1_920);
        for _ in 0..1_920 {
            bank.schritt(|_, _, w| zuletzt = Some(w));
        }
        assert_eq!(zuletzt.map(f32::to_bits), Some(0.1f32.to_bits()));
        for _ in 0..4_800 {
            bank.schritt(|_, _, _| {});
        }
        assert!(!bank.laeuft(), "nach dem Nachlauf ist der Platz frei");
        let mitte = Rampe {
            index: 0,
            kennung: LIVE_CUTOFF,
            log: true,
            a: rechenlage(200.0, true),
            b: rechenlage(800.0, true),
            ziel: 800.0,
            dauer: 1_440,
            lauf: 720,
            wert: 200.0,
        }
        .wert_bei();
        assert!((mitte - 400.0).abs() < 0.01, "in Oktaven geführt: {mitte}");
        let mut voll = LiveRampen::neu(48_000);
        for k in 0..8u8 {
            assert!(!voll.live(1, k, 0.5));
        }
        assert_eq!(voll.belegt, u8::MAX);
        assert!(!voll.live(2, 0, 0.5), "volle Bank: der Wert gilt sofort");
        assert!(voll.platz_von(2, 0).is_none());
    }

    #[test]
    fn vollsignal_mix_null_ist_bitgleich_trocken_und_eins_ist_nass() {
        let trocken = (0.1234567f32, -0.7654321f32);
        let nass = (-0.2f32, 0.4f32);
        let null = vollsignal_mix(trocken.0, trocken.1, nass, 0.0);
        assert_eq!(
            (null.0.to_bits(), null.1.to_bits()),
            (trocken.0.to_bits(), trocken.1.to_bits())
        );
        assert_eq!(vollsignal_mix(trocken.0, trocken.1, nass, 1.0), nass);
        let mitte = vollsignal_mix(trocken.0, trocken.1, nass, 0.5);
        assert_eq!(
            mitte,
            (
                trocken.0 + 0.5 * (nass.0 - trocken.0),
                trocken.1 + 0.5 * (nass.1 - trocken.1)
            )
        );
    }
    #[test]
    fn balance_veraendert_nur_den_eigenen_kanal_und_faderautomation_erhaelt_trim() {
        let c = ChannelSettings {
            pan: 1.0,
            trim_db: 6.0,
            gain_db: -6.0,
            ..ChannelSettings::default()
        };
        let mut w = KanonischerKanal::neu(&c, 48000, 120.0).unwrap();
        let (l, r) = w.schritt(0.3, -0.2);
        assert_eq!(l, 0.0);
        assert!((r + 0.2).abs() < 1e-6);
        w.linear_gain(0.25);
        let (l, r) = w.schritt(0.3, -0.2);
        assert_eq!(l, 0.0);
        assert!((r - (-0.2 * 10.0f32.powf(6.0 / 20.0) * 0.25)).abs() < 1e-6);
    }

    /// Ein Gesetz: Der Kanal des Arrangements und `schnitt::pan_gains` geben für jede Stellung dieselben
    /// Faktoren. Und jenseits der Skala wird geklemmt: Eine Pan-Bahn mit |p| > 1 dreht keine Phase.
    #[test]
    fn balance_ist_dieselbe_rechnung_wie_im_altweg_und_klemmt() {
        for k in 0..=40 {
            let p = -1.0 + (k as f32) * 0.05;
            let c = ChannelSettings {
                pan: f64::from(p),
                ..ChannelSettings::default()
            };
            let mut w = KanonischerKanal::neu(&c, 48000, 120.0).unwrap();
            let (l, r) = w.schritt(0.5, 0.5);
            let (gl, gr) = crate::schnitt::pan_gains(p);
            assert_eq!((l, r), (0.5 * gl, 0.5 * gr), "bei p={p}");
            // Und gegen die Zahl, nicht nur gegen die Funktion: die zugewandte Seite bleibt voll.
            assert_eq!(l.max(r), 0.5, "bei p={p}");
        }
        let mut w = KanonischerKanal::neu(&ChannelSettings::default(), 48000, 120.0).unwrap();
        for p in [
            -3.0f32,
            -1.5,
            1.5,
            7.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            w.balance(p);
            let (l, r) = w.schritt(0.5, 0.5);
            assert!(
                (0.0..=0.5).contains(&l) && (0.0..=0.5).contains(&r),
                "bei p={p}: ({l}, {r})"
            );
        }
        let p = 1.5f32;
        assert!((1.0 - p.max(0.0)) < 0.0);
    }
}
