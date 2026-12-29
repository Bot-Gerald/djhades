//! Der Inhaltshash für Datenträger ohne verlässliche ChangeTime.
//!
//! Auf NTFS und ReFS unterscheidet `Dateifassung` zwei Fassungen derselben Datei an
//! der ChangeTime des Dateisystems. Auf exFAT, FAT, über Netzwerkfreigaben und
//! überall, wo sich das Dateisystem nicht eindeutig meldet, gibt es dieses Merkmal
//! nicht — dort steht an seiner Stelle der Hash über alle Bytes, einmal beim Laden
//! (nie je Block).

/// Bytes je Block: vier Bahnen zu je einem 64-Bit-Wort.
const BLOCK: usize = 32;

/// Die vier Bahnschlüssel: die Geheimnisse `_wyp[0..4]` aus wyhash
/// `final_version_4_3` (alle ungerade).
const SCHLUESSEL: [u64; 4] = [
    0x2d35_8dcc_aa6c_78a5,
    0x8bb8_4b93_962e_acc9,
    0x4b33_a62e_d433_d4a3,
    0x4d5a_2da5_1de1_aa47,
];

/// Die Startwerte der Bahnen: die Nachkommastellen von π, hexadezimal
/// (`243F6A88 85A308D3 13198A2E 03707344 A4093822 299F31D0 082EFA98 EC4E6C89`).
const START: [u64; 4] = [
    0x243f_6a88_85a3_08d3,
    0x1319_8a2e_0370_7344,
    0xa409_3822_299f_31d0,
    0x082e_fa98_ec4e_6c89,
];

/// Das MUM: Produkt in 128 Bit, obere XOR untere Hälfte. Zwei 64-Bit-Zahlen
/// ergeben nie mehr als 128 Bit, die Multiplikation kann nicht überlaufen.
#[inline(always)]
fn mum(a: u64, b: u64) -> u64 {
    let produkt = u128::from(a) * u128::from(b);
    (produkt as u64) ^ ((produkt >> 64) as u64)
}

/// Faltet einen ganzen Block in die vier Bahnen.
#[inline(always)]
fn block(bahn: &mut [u64; 4], block: &[u8; BLOCK]) {
    let (woerter, _) = block.as_chunks::<8>();
    for ((zustand, wort), schluessel) in bahn.iter_mut().zip(woerter).zip(SCHLUESSEL) {
        *zustand = mum(*zustand ^ u64::from_le_bytes(*wort), schluessel);
    }
}

/// Der fortlaufende Hash über eine Folge von Bytes.
///
/// ```text
/// let mut hash = Inhaltshash::neu();
/// hash.weiter(&stueck_eins);
/// hash.weiter(&stueck_zwei);
/// let wert: u128 = hash.fertig();
/// ```
#[derive(Clone, Debug)]
pub struct Inhaltshash {
    bahn: [u64; 4],
    laenge: u64,
    /// Der angebrochene Block, bis er voll ist.
    rest: [u8; BLOCK],
    rest_laenge: usize,
}

impl Default for Inhaltshash {
    fn default() -> Self {
        Self::neu()
    }
}

impl Inhaltshash {
    pub fn neu() -> Self {
        Self {
            bahn: START,
            laenge: 0,
            rest: [0; BLOCK],
            rest_laenge: 0,
        }
    }

    /// Hängt Bytes an. Die Zerlegung in Stücke ändert den Wert nicht.
    pub fn weiter(&mut self, mut daten: &[u8]) {
        self.laenge = self.laenge.wrapping_add(daten.len() as u64);
        if self.rest_laenge > 0 {
            let nimm = (BLOCK - self.rest_laenge).min(daten.len());
            self.rest[self.rest_laenge..self.rest_laenge + nimm].copy_from_slice(&daten[..nimm]);
            self.rest_laenge += nimm;
            daten = &daten[nimm..];
            if self.rest_laenge < BLOCK {
                return;
            }
            let voll = self.rest;
            block(&mut self.bahn, &voll);
            self.rest_laenge = 0;
        }
        let (bloecke, uebrig) = daten.as_chunks::<BLOCK>();
        for ganz in bloecke {
            block(&mut self.bahn, ganz);
        }
        self.rest[..uebrig.len()].copy_from_slice(uebrig);
        self.rest_laenge = uebrig.len();
    }

    /// Schließt ab und gibt die 128 Bit zurück.
    pub fn fertig(mut self) -> u128 {
        if self.rest_laenge > 0 {
            let mut voll = [0_u8; BLOCK];
            voll[..self.rest_laenge].copy_from_slice(&self.rest[..self.rest_laenge]);
            block(&mut self.bahn, &voll);
        }
        // Beide Hälften hängen von allen vier Bahnen ab: Erst werden je zwei Bahnen (und
        // die Länge) gefaltet, dann gehen beide Ergebnisse in beide Hälften ein. Hingen
        // die obere Hälfte nur an den ersten zwei Bahnen, änderte eine Änderung in der
        // dritten oder vierten nur die halbe Ausgabe (im Mittel 48 statt 64 von 128 Bit).
        let [a, b, c, d] = self.bahn;
        let x = mum(a ^ self.laenge, b ^ SCHLUESSEL[2]);
        let y = mum(c ^ SCHLUESSEL[1], d ^ self.laenge.rotate_left(32));
        let hoch = mum(x ^ SCHLUESSEL[3], y);
        let tief = mum(x, y ^ SCHLUESSEL[0]);
        (u128::from(hoch) << 64) | u128::from(tief)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministisches Material ohne lange gleiche Strecken (xorshift64).
    fn material(laenge: usize, samen: u64) -> Vec<u8> {
        let mut zustand = samen | 1;
        (0..laenge)
            .map(|_| {
                zustand ^= zustand << 13;
                zustand ^= zustand >> 7;
                zustand ^= zustand << 17;
                (zustand >> 24) as u8
            })
            .collect()
    }

    fn hash(daten: &[u8]) -> u128 {
        let mut h = Inhaltshash::neu();
        h.weiter(daten);
        h.fertig()
    }

    /// Bekannte Antworten. Sie halten fest, dass sich Konstanten und
    /// Rechenweg nicht aus Versehen ändern: Ein anderer Wert wäre eine andere
    /// Identität (die Caches leben nur im Speicher, nichts ist zu migrieren —
    /// aber ein Versehen soll auffallen). Berechnet mit dem Programm selbst.
    #[test]
    fn bekannte_antworten() {
        assert_eq!(hash(b""), BEKANNT_LEER);
        assert_eq!(hash(b"a"), BEKANNT_A);
        let eins_bis_hundert: Vec<u8> = (1..=100).collect();
        assert_eq!(hash(&eins_bis_hundert), BEKANNT_EINS_BIS_HUNDERT);
    }

    // Berechnet mit diesem Rechenweg.
    const BEKANNT_LEER: u128 = 0x71a5_e4b6_8417_99f3_6bf0_21f4_a468_bc96;
    const BEKANNT_A: u128 = 0xda0f_bf72_715c_3de2_ff8b_f145_8b87_da6e;
    const BEKANNT_EINS_BIS_HUNDERT: u128 = 0x3ab1_ebc7_0e76_6b48_e3c9_5d55_b9ae_ddcb;

    /// Dieselben Bytes, dieselbe Antwort — und die Zerlegung in Stücke ändert
    /// nichts, auch nicht an Block- und Wortgrenzen.
    #[test]
    fn die_zerlegung_in_stuecke_aendert_den_wert_nicht() {
        for laenge in [0_usize, 1, 7, 8, 31, 32, 33, 64, 65, 1000, 4099] {
            let daten = material(laenge, 7);
            let ganz = hash(&daten);
            for stueck in [1_usize, 3, 7, 8, 31, 32, 33, 100, 4096] {
                let mut h = Inhaltshash::neu();
                for teil in daten.chunks(stueck) {
                    h.weiter(teil);
                }
                assert_eq!(
                    h.fertig(),
                    ganz,
                    "Länge {laenge}, in Stücken zu {stueck}: anderer Wert als am Stück"
                );
            }
        }
    }

    /// Länge 0, 1 und ungerade Längen: jede Länge hat ihre eigene Antwort, auch
    /// bei lauter Nullen (die aufgefüllten Nullen dürfen sie nicht verwischen).
    #[test]
    fn jede_laenge_hat_ihren_eigenen_wert_auch_bei_lauter_nullen() {
        let werte: Vec<u128> = (0..=200).map(|n| hash(&vec![0_u8; n])).collect();
        for (i, a) in werte.iter().enumerate() {
            for (j, b) in werte.iter().enumerate().skip(i + 1) {
                assert_ne!(
                    a, b,
                    "die Längen {i} und {j} (lauter Nullen) ergeben denselben Wert"
                );
            }
        }
    }

    /// Jede Einzelbit-Änderung fällt auf — an Anfang, Mitte, Ende, an den
    /// Wort-, Bahn- und Blockgrenzen, bei Länge 1, ungeraden Längen und Längen
    /// mit angebrochenem letztem Block.
    #[test]
    fn jede_einzelbit_aenderung_faellt_auf() {
        for laenge in [1_usize, 2, 7, 8, 9, 31, 32, 33, 63, 64, 65, 99, 129, 4097] {
            let daten = material(laenge, 11);
            let basis = hash(&daten);
            let mut stellen: Vec<usize> = vec![0, laenge - 1, laenge / 2];
            // Wort- (8), Bahn- (8 je Lane) und Blockgrenzen (32), beidseitig.
            for grenze in (8..laenge).step_by(8) {
                stellen.push(grenze - 1);
                stellen.push(grenze);
            }
            stellen.sort_unstable();
            stellen.dedup();
            for stelle in stellen {
                for bit in 0..8 {
                    let mut geaendert = daten.clone();
                    geaendert[stelle] ^= 1 << bit;
                    assert_ne!(
                        hash(&geaendert),
                        basis,
                        "Länge {laenge}: Bit {bit} von Byte {stelle} änderte den Hash nicht"
                    );
                }
            }
        }
    }

    /// Jede Einzelbyte-Änderung (alle 255 anderen Werte) an den Rändern und den
    /// Grenzen eines Blocks fällt auf.
    #[test]
    fn jede_einzelbyte_aenderung_fuer_alle_werte_faellt_auf() {
        let daten = material(97, 5);
        let basis = hash(&daten);
        for stelle in [0, 1, 7, 8, 31, 32, 33, 63, 64, 95, 96] {
            for neu in 0..=255_u8 {
                if neu == daten[stelle] {
                    continue;
                }
                let mut geaendert = daten.clone();
                geaendert[stelle] = neu;
                assert_ne!(
                    hash(&geaendert),
                    basis,
                    "Byte {stelle} = {neu} änderte den Hash nicht"
                );
            }
        }
    }

    /// Auch eine Änderung tief in einer großen Datei, weit hinter dem ersten Megabyte,
    /// fällt auf.
    #[test]
    fn eine_aenderung_mitten_in_vielen_bloecken_faellt_auf() {
        let daten = material(3 * 1024 * 1024 + 5, 3);
        let basis = hash(&daten);
        for stelle in [
            0,
            200 * 1024 + 17,
            1_500_000,
            daten.len() / 2 + 1,
            daten.len() - 1,
        ] {
            let mut geaendert = daten.clone();
            geaendert[stelle] ^= 0x10;
            assert_ne!(hash(&geaendert), basis, "Byte {stelle}");
        }
        // Kontrolle: Dasselbe Material noch einmal ergibt denselben Wert.
        assert_eq!(hash(&daten), basis);
    }

    /// Zwei Bytes, die einander vertauscht werden, sind eine Änderung (die
    /// Reihenfolge zählt) — auch über Blockgrenzen hinweg.
    #[test]
    fn vertauschte_woerter_und_bloecke_fallen_auf() {
        let mut daten = material(128, 9);
        let basis = hash(&daten);
        daten.swap(3, 40);
        assert_ne!(hash(&daten), basis, "zwei Bytes vertauscht");
        let mut woerter = material(128, 9);
        let (vorn, hinten) = woerter.split_at_mut(64);
        vorn[..32].swap_with_slice(&mut hinten[..32]);
        assert_ne!(hash(&woerter), basis, "zwei ganze Blöcke vertauscht");
    }

    /// Lawine: Ein geändertes Bit ändert im Mittel die Hälfte der 128 Ausgabebits.
    /// Kein Beweis der Güte, aber ein Alarm für einen Rechenweg, der Änderungen
    /// nur in wenigen Bits sichtbar macht.
    #[test]
    fn ein_geaendertes_bit_aendert_etwa_die_haelfte_der_ausgabebits() {
        let daten = material(1000, 21);
        let basis = hash(&daten);
        let mut summe = 0_u32;
        let mut kleinste = u32::MAX;
        let versuche = 400_usize;
        for k in 0..versuche {
            let stelle = (k * 37) % daten.len();
            let mut geaendert = daten.clone();
            geaendert[stelle] ^= 1 << (k % 8);
            let unterschied = (hash(&geaendert) ^ basis).count_ones();
            summe += unterschied;
            kleinste = kleinste.min(unterschied);
        }
        let mittel = f64::from(summe) / versuche as f64;
        assert!(
            (54.0..=74.0).contains(&mittel),
            "im Mittel {mittel} von 128 Bit geändert"
        );
        assert!(kleinste >= 24, "kleinster Unterschied: {kleinste} Bit");
    }
}
