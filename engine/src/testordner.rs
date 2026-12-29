//! Ein Temp-Ordner für Tests, der sich selbst wieder wegräumt.
//!
//! `ws.rs::raeume_alte_testordner` kommt nur zum Zug, wenn ein `ws`-Test läuft, und
//! auch dann erst nach einer Stunde Alter. Eine Altersgrenze ist eine Vermutung
//! darüber, wer noch arbeitet.
//!
//! Ein Besitzer, der weiss, wann er fertig ist, braucht keine Vermutung: Das ist
//! `Drop`. Er läuft am Ende des Tests, und er läuft auch bei einem Panic.

use std::path::{Path, PathBuf};

/// Ein Ordner unter `%TEMP%`, der beim Verlassen des Geltungsbereichs
/// verschwindet.
///
/// Er verhält sich wie ein `&Path`: `join`, `display` und jede Funktion, die
/// `&Path` oder `AsRef<Path>` nimmt, arbeiten unverändert weiter. Nur `Clone` gibt
/// es bewusst nicht.
#[derive(Debug)]
pub struct Testordner {
    pfad: PathBuf,
}

impl Testordner {
    /// Legt `%TEMP%\hades-<name>-<pid>` an, frisch geleert.
    ///
    /// `name` ist der sprechende Teil — `schnitt-warp`, `scan`, `logtest`.
    /// Das `hades-`-Präfix steht hier und nicht beim Aufrufer: Daran
    /// erkennt der Nachräumer aus `ws.rs` seine Ordner wieder, und ein
    /// vergessenes Präfix wäre ein Ordner, den niemand mehr zuordnet.
    pub fn neu(name: &str) -> Self {
        let pfad = std::env::temp_dir().join(format!("hades-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pfad);
        std::fs::create_dir_all(&pfad).unwrap();
        Self { pfad }
    }

    /// Der Pfad selbst, wo die Umwandlung nicht von allein greift.
    pub fn pfad(&self) -> &Path {
        &self.pfad
    }
}

impl std::ops::Deref for Testordner {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.pfad
    }
}

impl AsRef<Path> for Testordner {
    fn as_ref(&self) -> &Path {
        &self.pfad
    }
}

impl Drop for Testordner {
    fn drop(&mut self) {
        // Zweimal versuchen. Unter Windows hält der Dateisystem-Cache ein gerade
        // geschlossenes Handle noch einen Moment, und `remove_dir_all` scheitert dann mit
        // „Zugriff verweigert" auf eine Datei, die niemand mehr offen hat.
        if std::fs::remove_dir_all(&self.pfad).is_err() {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = std::fs::remove_dir_all(&self.pfad);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn der_ordner_ist_da_und_danach_weg() {
        let pfad;
        {
            let o = Testordner::neu("selbsttest-weg");
            pfad = o.to_path_buf();
            assert!(pfad.is_dir(), "der Ordner muss beim Anlegen da sein");
            // Ein Ordner, den niemand benutzt, beweist nichts: Der
            // spannende Fall ist der mit Inhalt.
            std::fs::write(o.join("etwas.txt"), b"inhalt").unwrap();
            assert!(o.join("etwas.txt").is_file());
        }
        assert!(
            !pfad.exists(),
            "nach dem Verlassen des Blocks darf nichts mehr dastehen: {}",
            pfad.display()
        );
    }

    /// Die eigentliche Zusicherung. Ein `remove_dir_all` am Ende einer
    /// Testfunktion räumt nur auf, wenn der Test durchläuft — genau der
    /// gefallene Test hinterlässt seinen Ordner. `Drop` läuft beim
    /// Abwickeln mit.
    #[test]
    fn auch_ein_panic_raeumt_auf() {
        let pfad =
            std::env::temp_dir().join(format!("hades-selbsttest-panik-{}", std::process::id()));
        let ergebnis = std::panic::catch_unwind(|| {
            let o = Testordner::neu("selbsttest-panik");
            std::fs::write(o.join("etwas.txt"), b"inhalt").unwrap();
            assert!(o.is_dir());
            panic!("mitten im Test");
        });
        assert!(ergebnis.is_err(), "der Panic muss auch angekommen sein");
        assert!(
            !pfad.exists(),
            "ein gefallener Test raeumt trotzdem auf: {}",
            pfad.display()
        );
    }

    /// Kontrolle zum Namen: Zwei verschiedene Namen sind zwei verschiedene
    /// Ordner, und beide tragen `hades-` und die Prozessnummer. Ohne das
    /// fände der Nachräumer in `ws.rs` sie nicht wieder, und zwei Tests
    /// löschten einander die Arbeit weg.
    #[test]
    fn jeder_name_bekommt_seinen_eigenen_ordner() {
        let a = Testordner::neu("selbsttest-a");
        let b = Testordner::neu("selbsttest-b");
        assert_ne!(a.pfad(), b.pfad());
        let pid = std::process::id().to_string();
        for o in [&a, &b] {
            let name = o.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.starts_with("hades-"), "ohne Praefix: {name}");
            assert!(name.ends_with(&pid), "ohne Prozessnummer: {name}");
        }
    }
}
