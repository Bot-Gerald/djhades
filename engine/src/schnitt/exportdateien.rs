//! Eigene Exportdateien bis zur vollstaendigen Veroeffentlichung. Rendern und
//! Schreiben beruehren kein vorhandenes Ziel. Die gemeinsame Schreibfolge schuetzt
//! nur Sicherung, Veroeffentlichung und Ruecknahme gegen andere ersetzende
//! Schreiber dieser Engine; der Callback benutzt sie nie. Mehrere Dateien sind
//! keine atomare Dateisystemtransaktion. Bei einem Renamefehler werden
//! ausschliesslich eigene bestaetigte Ersetzungen rueckgenommen; ein Fehler dabei
//! bewahrt die Sicherung und nennt ihren Pfad.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::SchnittFehler;

static FOLGE: AtomicU64 = AtomicU64::new(0);

struct Datei {
    ziel: PathBuf,
    temp: PathBuf,
    sicherung: Option<PathBuf>,
    veroeffentlicht: bool,
    /// Wird auch ohne `ueberschreiben` ersetzt.
    ersetzen: bool,
}

/// Ein Familienmanifest, das kein Konflikt ist: Es beschreibt keine vorhandene Datei. Eine
/// fremde oder unlesbare Datei unter diesem Namen bleibt ein Konflikt.
fn verwaistes_manifest(ziel: &Path) -> bool {
    let name = ziel.file_name().unwrap_or_default().to_string_lossy();
    let Some(master) = name.strip_suffix(".familie.json") else {
        return false;
    };
    if master.is_empty()
        || !matches!(
            fs::symlink_metadata(ziel.with_file_name(master)),
            Err(e) if e.kind() == io::ErrorKind::NotFound
        )
    {
        return false;
    }
    match fs::symlink_metadata(ziel) {
        Ok(meta) if meta.is_file() && meta.len() <= 4 * 1024 * 1024 => {}
        _ => return false,
    }
    fs::read(ziel)
        .ok()
        .and_then(|bytes| {
            serde_json::from_slice::<super::exportfamilie::Exportfamilie>(&bytes).ok()
        })
        .is_some_and(|f| f.schema == 1)
}

pub(crate) struct ExportDateien {
    dateien: Vec<Datei>,
    eigener_ordner: Option<PathBuf>,
    abgeschlossen: bool,
    ueberschreiben: bool,
}

impl Default for ExportDateien {
    fn default() -> Self {
        Self::mit_ersatz(true)
    }
}

fn nebenpfad(ziel: &Path, art: &str) -> PathBuf {
    let name = ziel.file_name().unwrap_or_default().to_string_lossy();
    let folge = FOLGE.fetch_add(1, Ordering::Relaxed);
    ziel.with_file_name(format!(".{name}.{}.{folge}.{art}", std::process::id()))
}

fn neue_datei(ziel: &Path, art: &str) -> io::Result<(PathBuf, File)> {
    for _ in 0..128 {
        let pfad = nebenpfad(ziel, art);
        match OpenOptions::new().write(true).create_new(true).open(&pfad) {
            Ok(datei) => return Ok((pfad, datei)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "kein eigener Export-Tempname frei",
    ))
}

fn loesche_eigene(pfad: &Path, fehler: &mut Vec<String>) {
    if let Err(e) = fs::remove_file(pfad)
        && e.kind() != io::ErrorKind::NotFound
    {
        fehler.push(format!("{}: {e}", pfad.display()));
    }
}

/// Derselbe Satz für jedes vorhandene Ziel ohne `ueberschreiben`.
fn ziel_existiert(ziel: &Path) -> SchnittFehler {
    SchnittFehler::Datei(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "Exportziel existiert bereits: {}; zum bewussten Ersetzen ueberschreiben=true setzen",
            ziel.display()
        ),
    ))
}

fn bereinigungsfehler(grund: SchnittFehler, fehler: Vec<String>) -> SchnittFehler {
    if fehler.is_empty() {
        grund
    } else {
        SchnittFehler::Bereinigung {
            grund: grund.to_string(),
            reste: fehler,
        }
    }
}

/// Ob ein Exportziel eine WAV ist — nur sie bekommt ein Familienmanifest.
pub(crate) fn ist_wav(pfad: &Path) -> bool {
    pfad.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

impl ExportDateien {
    /// Das Familienmanifest nur auf Wunsch.
    pub(super) fn pruefe_ton(
        &mut self,
        ergebnis: &mut [super::Exportdatei],
        rate: u32,
        familie: bool,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<(), SchnittFehler> {
        for ton in ergebnis.iter_mut().filter(|d| d.ausgabe.is_some()) {
            ton.endpruefung = Some(self.pruefe_ziel(&ton.pfad, ton.dauer_s, rate, 2, abbrechen)?);
        }
        if familie
            && let Some(master) = ergebnis.first()
            && ist_wav(&master.pfad)
            && let Some(pruefung) = &master.endpruefung
        {
            self.lege_familie_an(&master.pfad, pruefung, master.render_herkunft.clone())?;
        }
        Ok(())
    }

    /// Die strenge Endprüfung einer eigenen Tempdatei, bevor ihr Ziel veröffentlicht wird:
    /// vollständig dekodiert, Solldauer auf den Frame, Rate und Kanalzahl. Derselbe Baustein für
    /// Schnitt, Stems und Sequenzer-Beats.
    pub(crate) fn pruefe_ziel(
        &self,
        ziel: &Path,
        dauer_s: f64,
        rate: u32,
        kanaele: u16,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<super::endpruefung::Endpruefung, SchnittFehler> {
        let datei = self
            .dateien
            .iter()
            .find(|d| d.ziel == ziel)
            .ok_or_else(|| SchnittFehler::Datei(io::Error::other("Export-Temp fehlt")))?;
        let pruefung = super::endpruefung::pruefe(&datei.temp, &datei.ziel, abbrechen);
        // Der explizite Abbruch bleibt ein Abbruch, keine defekte Datei.
        if abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        let pruefung = pruefung.map_err(|e| SchnittFehler::Datei(io::Error::other(e)))?;
        pruefung
            .erwartet(dauer_s, rate, kanaele)
            .map_err(|e| SchnittFehler::Datei(io::Error::other(e)))?;
        Ok(pruefung)
    }

    /// Legt `<master>.familie.json` im selben Veröffentlichungspaket an und gibt seinen Pfad
    /// zurück. Ein verwaistes eigenes Manifest am Ziel ist kein Konflikt.
    pub(crate) fn lege_familie_an(
        &mut self,
        master: &Path,
        pruefung: &super::endpruefung::Endpruefung,
        herkunft: Option<crate::ressourcen::renderherkunft::Renderherkunft>,
    ) -> Result<PathBuf, SchnittFehler> {
        let absolut = std::env::current_dir()
            .map_err(SchnittFehler::Datei)?
            .join(master);
        let familie = super::exportfamilie::Exportfamilie::neu(absolut, pruefung.clone(), herkunft);
        let ziel = super::exportfamilie::manifest_pfad(master);
        let temp = self.vorbereiten(&ziel)?;
        let text = serde_json::to_vec_pretty(&familie)
            .map_err(|e| SchnittFehler::Datei(io::Error::other(e)))?;
        fs::write(temp, text).map_err(SchnittFehler::Datei)?;
        Ok(ziel)
    }

    /// Alle Ziele vor dem Render. So fällt ein Konflikt vor der ersten Rechnung auf — mit
    /// demselben Satz. Ein verwaistes eigenes Familienmanifest ist keiner.
    pub(crate) fn pruefe_ziele_vorab(&self, ziele: &[PathBuf]) -> Result<(), SchnittFehler> {
        for (i, ziel) in ziele.iter().enumerate() {
            if ziele[..i].iter().any(|z| gleicher_zielname(z, ziel)) {
                return Err(SchnittFehler::Datei(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "Namensvorlage ergibt mehrere Exportdateien mit demselben Ziel: {}",
                        ziel.display()
                    ),
                )));
            }
            if self.ueberschreiben {
                continue;
            }
            match fs::symlink_metadata(ziel) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(SchnittFehler::Datei(e)),
                Ok(_) if verwaistes_manifest(ziel) => {}
                Ok(_) => return Err(ziel_existiert(ziel)),
            }
        }
        Ok(())
    }

    /// WAV-INFO an jede eigene Ton-Tempdatei, zentral vor der Endprüfung: Der Hash der Endprüfung
    /// deckt so genau die veröffentlichten Bytes samt INFO, in beiden Renderwegen.
    pub(super) fn ergaenze_info(
        &self,
        ergebnis: &[super::Exportdatei],
        titel: &dyn Fn(Option<usize>) -> String,
    ) -> Result<(), SchnittFehler> {
        for ton in ergebnis.iter().filter(|d| d.ausgabe.is_some()) {
            let datei = self
                .dateien
                .iter()
                .find(|d| d.ziel == ton.pfad)
                .ok_or_else(|| SchnittFehler::Datei(io::Error::other("Export-Temp fehlt")))?;
            super::exportinfo::ergaenze(&datei.temp, &titel(ton.spur))
                .map_err(SchnittFehler::Datei)?;
        }
        Ok(())
    }

    pub(super) fn ersetzt(&self) -> bool {
        self.ueberschreiben
    }
    pub(crate) fn mit_ersatz(ueberschreiben: bool) -> Self {
        Self {
            dateien: Vec::new(),
            eigener_ordner: None,
            abgeschlossen: false,
            ueberschreiben,
        }
    }
    /// Ein sicherer Mixstamm als gemeinsamer Ordner, ohne bestehende Ablagen zu ersetzen.
    pub(super) fn exportordner(
        &mut self,
        basis: &Path,
        stamm: &str,
        getrennt: bool,
    ) -> Result<PathBuf, SchnittFehler> {
        if !getrennt {
            return Ok(basis.to_path_buf());
        }
        let ziel = basis.join(super::sicherer_name(stamm));
        match fs::create_dir(&ziel) {
            Ok(()) => self.eigener_ordner = Some(ziel.clone()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let meta = fs::symlink_metadata(&ziel).map_err(SchnittFehler::Datei)?;
                if !meta.is_dir() || meta.file_type().is_symlink() {
                    return Err(SchnittFehler::Datei(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Exportordner ist kein regulaerer Ordner",
                    )));
                }
            }
            Err(e) => return Err(SchnittFehler::Datei(e)),
        }
        Ok(ziel)
    }
    pub(crate) fn vorbereiten(&mut self, ziel: &Path) -> Result<PathBuf, SchnittFehler> {
        let (temp, datei) = self.vorbereiten_mit_datei(ziel)?;
        drop(datei);
        Ok(temp)
    }

    pub(crate) fn vorbereiten_mit_datei(
        &mut self,
        ziel: &Path,
    ) -> Result<(PathBuf, File), SchnittFehler> {
        let mut ersetzen = false;
        if !self.ueberschreiben {
            match fs::symlink_metadata(ziel) {
                Ok(_) if verwaistes_manifest(ziel) => ersetzen = true,
                Ok(_) => return Err(ziel_existiert(ziel)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(SchnittFehler::Datei(e)),
            }
        }
        if self
            .dateien
            .iter()
            .any(|d| gleicher_zielname(&d.ziel, ziel))
        {
            return Err(SchnittFehler::Datei(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "Namensvorlage ergibt mehrere Exportdateien mit demselben Ziel: {}",
                    ziel.display()
                ),
            )));
        }
        let (temp, datei) = neue_datei(ziel, "exportiert").map_err(SchnittFehler::Datei)?;
        self.dateien.push(Datei {
            ziel: ziel.to_path_buf(),
            temp: temp.clone(),
            sicherung: None,
            veroeffentlicht: false,
            ersetzen,
        });
        Ok((temp, datei))
    }

    pub(crate) fn bei_fehler(&mut self, grund: SchnittFehler) -> SchnittFehler {
        let mut fehler = Vec::new();
        for datei in &self.dateien {
            loesche_eigene(&datei.temp, &mut fehler);
            // Sicherungen nach fehlgeschlagener Ruecknahme bleiben zur Wiederherstellung.
        }
        // Niemals rekursiv: fremde Dateien und nicht zurueckgenommene Sicherungen bleiben erhalten.
        if let Some(ordner) = self.eigener_ordner.take()
            && let Err(e) = fs::remove_dir(&ordner)
            && e.kind() != io::ErrorKind::NotFound
        {
            fehler.push(format!("{}: {e}", ordner.display()));
        }
        self.abgeschlossen = true;
        bereinigungsfehler(grund, fehler)
    }

    fn sichern(
        &mut self,
        index: usize,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<(), SchnittFehler> {
        let ziel = &self.dateien[index].ziel;
        match fs::symlink_metadata(ziel) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(SchnittFehler::Datei(e)),
            Ok(meta) if !meta.is_file() => {
                return Err(SchnittFehler::Datei(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("Exportziel ist keine regulaere Datei: {}", ziel.display()),
                )));
            }
            Ok(_) => {}
        }
        let mut optionen = OpenOptions::new();
        optionen.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            optionen.share_mode(1 | 4);
        }
        let mut alt = optionen.open(ziel).map_err(SchnittFehler::Datei)?;
        let (backup, mut ausgabe) = neue_datei(ziel, "export-alt").map_err(SchnittFehler::Datei)?;
        self.dateien[index].sicherung = Some(backup);
        let mut block = [0_u8; 64 * 1024];
        loop {
            if abbrechen() {
                return Err(SchnittFehler::Abgebrochen);
            }
            let n = alt.read(&mut block).map_err(SchnittFehler::Datei)?;
            if n == 0 {
                break;
            }
            ausgabe
                .write_all(&block[..n])
                .map_err(SchnittFehler::Datei)?;
        }
        ausgabe.sync_all().map_err(SchnittFehler::Datei)
    }

    fn ruecknahme(&mut self, grund: SchnittFehler) -> SchnittFehler {
        let mut fehler = Vec::new();
        for datei in self.dateien.iter_mut().rev() {
            if datei.veroeffentlicht {
                let ruecknahme = if let Some(backup) = &datei.sicherung {
                    fs::rename(backup, &datei.ziel)
                } else {
                    // Kein altes Ziel: nur die bestaetigte eigene Ersetzung
                    // wieder auf ihren eigenen Tempnamen nehmen, dann loeschen.
                    fs::rename(&datei.ziel, &datei.temp)
                };
                match ruecknahme {
                    Ok(()) => {
                        datei.veroeffentlicht = false;
                        datei.sicherung = None;
                    }
                    Err(e) => {
                        fehler.push(format!(
                            "Ruecknahme {}: {e}; Sicherung {}",
                            datei.ziel.display(),
                            datei.sicherung.as_deref().map_or_else(
                                || "keine (vorher neues Ziel)".into(),
                                |p| p.display().to_string(),
                            )
                        ));
                        continue;
                    }
                }
            }
            if let Some(backup) = datei.sicherung.take() {
                loesche_eigene(&backup, &mut fehler);
            }
        }
        bereinigungsfehler(grund, fehler)
    }

    pub(crate) fn veroeffentliche(
        &mut self,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<(), SchnittFehler> {
        if abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        let _folge = crate::ressourcen::schreibweg::schreibfolge().map_err(SchnittFehler::Datei)?;
        // Die ganze Folge wird unter dem gehaltenen Schloss abgefangen,
        // damit auch eine Panik beim Backup/Cancelcheck zur Ruecknahme fuehrt
        // und das gemeinsame Dateischloss nicht vergiftet.
        let commit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for index in 0..self.dateien.len() {
                if abbrechen() {
                    return Err(SchnittFehler::Abgebrochen);
                }
                OpenOptions::new()
                    .write(true)
                    .open(&self.dateien[index].temp)
                    .and_then(|f| f.sync_all())
                    .map_err(SchnittFehler::Datei)?;
                if self.ueberschreiben || self.dateien[index].ersetzen {
                    self.sichern(index, abbrechen)?;
                }
            }
            if abbrechen() {
                return Err(SchnittFehler::Abgebrochen);
            }
            // Renamefehler nehmen das eigene Paket zurueck.
            for index in 0..self.dateien.len() {
                let datei = &mut self.dateien[index];
                if self.ueberschreiben || datei.ersetzen {
                    fs::rename(&datei.temp, &datei.ziel).map_err(SchnittFehler::Datei)?;
                    datei.veroeffentlicht = true;
                } else {
                    fs::hard_link(&datei.temp, &datei.ziel).map_err(|e| {
                        if e.kind() == io::ErrorKind::AlreadyExists {
                            ziel_existiert(&datei.ziel)
                        } else {
                            SchnittFehler::Datei(e)
                        }
                    })?;
                    datei.veroeffentlicht = true;
                    fs::remove_file(&datei.temp).map_err(SchnittFehler::Datei)?;
                }
                #[cfg(test)]
                nach_veroeffentlichung(index);
            }
            Ok::<(), SchnittFehler>(())
        }))
        .unwrap_or_else(|_| {
            Err(SchnittFehler::Datei(io::Error::other(
                "Panik waehrend Exportveroeffentlichung",
            )))
        });
        if let Err(e) = commit {
            return Err(self.ruecknahme(e));
        }
        let mut fehler = Vec::new();
        for datei in &mut self.dateien {
            if let Some(backup) = datei.sicherung.take() {
                loesche_eigene(&backup, &mut fehler);
            }
        }
        self.abgeschlossen = true;
        if fehler.is_empty() {
            Ok(())
        } else {
            Err(SchnittFehler::Bereinigung {
                grund: "Export vollstaendig veroeffentlicht".into(),
                reste: fehler,
            })
        }
    }
}

fn gleicher_zielname(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

impl Drop for ExportDateien {
    fn drop(&mut self) {
        if !self.abgeschlossen {
            let fehler = self.ruecknahme(SchnittFehler::Datei(io::Error::other(
                "Exportworker verlassen",
            )));
            let fehler = self.bei_fehler(fehler);
            if matches!(&fehler, SchnittFehler::Bereinigung { .. }) {
                tracing::error!(grund = %fehler, "Exportdateien nicht vollstaendig bereinigt");
            }
        }
    }
}

#[cfg(test)]
type VeroeffentlichungsBeobachter = Box<dyn FnMut(usize)>;

#[cfg(test)]
thread_local! {
    static VEROEFFENTLICHUNG: std::cell::RefCell<Option<VeroeffentlichungsBeobachter>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn nach_veroeffentlichung(index: usize) {
    VEROEFFENTLICHUNG.with(|z| {
        if let Some(beobachter) = &mut *z.borrow_mut() {
            beobachter(index);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::Arc;

    fn ton(pfad: PathBuf, dauer_s: f64) -> super::super::Exportdatei {
        super::super::Exportdatei {
            pfad,
            dauer_s,
            spur: None,
            spitze: 0.25,
            render_herkunft: None,
            endpruefung: None,
            ausgabe: Some(super::super::Ausgabestand {
                format: super::super::Bitformat::Float32,
                spitze_vor_begrenzung: 0.25,
                spitze_final: 0.25,
                true_peak_final: 0.25,
                begrenzte_frames: 0,
            }),
        }
    }

    #[test]
    fn endpruefung_vor_commit_erhaelt_altdatei_und_manifest_bei_zu_kurzem_ton() {
        let o = crate::testordner::Testordner::neu("endpruefung-altziel");
        let ziel = o.join("master.wav");
        let manifest = super::super::exportfamilie::manifest_pfad(&ziel);
        fs::write(&ziel, b"alter Master").unwrap();
        fs::write(&manifest, b"alte Familie").unwrap();
        let mut paket = ExportDateien::mit_ersatz(true);
        let temp = paket.vorbereiten(&ziel).unwrap();
        let mut wav = crate::aufnahme::WavSchreiber::neu(&temp, 48_000, 2).unwrap();
        wav.schreibe(&[0.25; 960]).unwrap();
        wav.sichere().unwrap();
        drop(wav);
        let e = paket
            .pruefe_ton(&mut [ton(ziel.clone(), 1.0)], 48_000, true, &mut || false)
            .unwrap_err();
        let _ = paket.bei_fehler(e);
        assert_eq!(fs::read(ziel).unwrap(), b"alter Master");
        assert_eq!(fs::read(manifest).unwrap(), b"alte Familie");
        assert!(!temp.exists());
        assert_eq!(fs::read_dir(&*o).unwrap().count(), 2);
    }

    #[test]
    fn endpruefung_commit_veroeffentlicht_master_und_familie_gemeinsam() {
        let o = crate::testordner::Testordner::neu("endpruefung-paket");
        let ziel = o.join("master.wav");
        let mut paket = ExportDateien::mit_ersatz(false);
        let temp = paket.vorbereiten(&ziel).unwrap();
        let mut wav = crate::aufnahme::WavSchreiber::neu(&temp, 48_000, 2).unwrap();
        wav.schreibe(&[0.25; 960]).unwrap();
        wav.sichere().unwrap();
        drop(wav);
        let mut ergebnis = [ton(ziel.clone(), 0.01)];
        paket
            .pruefe_ton(&mut ergebnis, 48_000, true, &mut || false)
            .unwrap();
        assert!(!ziel.exists());
        let manifest = super::super::exportfamilie::manifest_pfad(&ziel);
        assert!(!manifest.exists());
        paket.veroeffentliche(&mut || false).unwrap();
        let f: super::super::exportfamilie::Exportfamilie =
            serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
        assert_eq!(
            f.dateien[0].pruefung,
            ergebnis[0].endpruefung.clone().unwrap()
        );
        assert_eq!(fs::read_dir(&*o).unwrap().count(), 2);
    }

    fn kleine_wav(paket: &mut ExportDateien, ziel: &Path) {
        let temp = paket.vorbereiten(ziel).unwrap();
        let mut wav = crate::aufnahme::WavSchreiber::neu(&temp, 48_000, 2).unwrap();
        wav.schreibe(&[0.25; 960]).unwrap();
        wav.sichere().unwrap();
    }

    /// Ohne Wunsch kein Manifest. Die Endprüfung läuft trotzdem und steht am Ergebnis.
    #[test]
    fn ohne_familienwunsch_entsteht_kein_manifest() {
        let o = crate::testordner::Testordner::neu("ohne-familie");
        let ziel = o.join("master.wav");
        let mut paket = ExportDateien::mit_ersatz(false);
        kleine_wav(&mut paket, &ziel);
        let mut ergebnis = [ton(ziel.clone(), 0.01)];
        paket
            .pruefe_ton(&mut ergebnis, 48_000, false, &mut || false)
            .unwrap();
        paket.veroeffentliche(&mut || false).unwrap();
        assert!(ergebnis[0].endpruefung.is_some());
        assert!(!super::super::exportfamilie::manifest_pfad(&ziel).exists());
        assert_eq!(namen(&o), vec!["master.wav"]);
    }

    /// Ein verwaistes eigenes Manifest (Master gelöscht) ist kein Konflikt. Eine fremde Datei
    /// unter demselben Namen und ein Manifest MIT Master bleiben einer.
    #[test]
    fn verwaistes_manifest_ist_kein_konflikt_fremde_datei_schon() {
        let o = crate::testordner::Testordner::neu("verwaist");
        let ziel = o.join("master.wav");
        let manifest = super::super::exportfamilie::manifest_pfad(&ziel);
        let alt = super::super::exportfamilie::Exportfamilie::neu(
            ziel.clone(),
            super::super::endpruefung::Endpruefung {
                bytes: 1,
                frames: 1,
                abtastrate: 48_000,
                kanaele: 2,
                inhalt: "alt".into(),
                sample_peak_dbfs: -6.0,
                true_peak_dbtp: -6.0,
                endstille_frames: 0,
                stille_schwelle_dbfs: -100,
                ganz_still: false,
                dekodiert: true,
                stereo: None,
            },
            None,
        );
        fs::write(&manifest, serde_json::to_vec(&alt).unwrap()).unwrap();
        let vorab = ExportDateien::mit_ersatz(false);
        vorab
            .pruefe_ziele_vorab(&[ziel.clone(), manifest.clone()])
            .unwrap();
        let mut paket = ExportDateien::mit_ersatz(false);
        kleine_wav(&mut paket, &ziel);
        let mut ergebnis = [ton(ziel.clone(), 0.01)];
        paket
            .pruefe_ton(&mut ergebnis, 48_000, true, &mut || false)
            .unwrap();
        paket.veroeffentliche(&mut || false).unwrap();
        let neu: super::super::exportfamilie::Exportfamilie =
            serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        assert_ne!(neu.dateien[0].pruefung.inhalt, "alt", "ersetzt");
        assert_eq!(namen(&o), vec!["master.wav", "master.wav.familie.json"]);
        // Kontrolle 1: Existiert der Master, ist dasselbe Manifest ein Konflikt.
        let e = ExportDateien::mit_ersatz(false)
            .pruefe_ziele_vorab(std::slice::from_ref(&manifest))
            .unwrap_err();
        assert!(e.to_string().contains("existiert bereits"));
        // Kontrolle 2: eine fremde Datei unter dem Manifestnamen, ohne Master.
        let fremd = o.join("fremd.wav.familie.json");
        fs::write(&fremd, b"keine Familie").unwrap();
        assert!(
            ExportDateien::mit_ersatz(false)
                .pruefe_ziele_vorab(&[fremd])
                .is_err()
        );
    }

    /// Alle Ziele vor dem Render — ein vorhandener zweiter Stem fällt auf, bevor die erste
    /// Tempdatei entsteht; doppelte Namen ebenso.
    #[test]
    fn alle_ziele_werden_vor_dem_render_geprueft() {
        let o = crate::testordner::Testordner::neu("vorab");
        let mix = o.join("mix.wav");
        let stem = o.join("mix-spur2.wav");
        fs::write(&stem, b"Nutzerdatei").unwrap();
        let paket = ExportDateien::mit_ersatz(false);
        let e = paket
            .pruefe_ziele_vorab(&[mix.clone(), stem.clone()])
            .unwrap_err();
        assert!(e.to_string().contains("mix-spur2.wav"));
        assert_eq!(namen(&o), vec!["mix-spur2.wav"], "keine Tempdatei");
        assert!(
            paket
                .pruefe_ziele_vorab(&[mix.clone(), mix.clone()])
                .is_err()
        );
        // Mit bewusstem Ersetzen ist ein vorhandenes Ziel kein Konflikt.
        ExportDateien::mit_ersatz(true)
            .pruefe_ziele_vorab(&[mix, stem])
            .unwrap();
    }

    fn ordner(name: &str) -> PathBuf {
        let o = std::env::temp_dir().join(format!(
            "hades-probe-{}-{}-{name}",
            std::process::id(),
            FOLGE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&o).unwrap();
        o
    }
    fn namen(o: &Path) -> Vec<String> {
        let mut n: Vec<_> = fs::read_dir(o)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    }
    fn vorbereite(paket: &mut ExportDateien, ziel: &Path, bytes: &[u8]) {
        let temp = paket.vorbereiten(ziel).unwrap();
        fs::write(&temp, bytes).unwrap();
    }

    #[test]
    fn normalexport_schuetzt_altziele_vor_dem_staging_und_am_commit() {
        let o = ordner("neu-kollision");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        fs::write(&a, b"alt").unwrap();
        let mut paket = ExportDateien::mit_ersatz(false);
        assert!(paket.vorbereiten(&a).is_err());
        assert_eq!(fs::read(&a).unwrap(), b"alt");
        fs::remove_file(&a).unwrap();
        vorbereite(&mut paket, &a, b"neu");
        vorbereite(&mut paket, &b, b"neue Spur");
        fs::write(&b, b"konkurrierende Spur").unwrap();
        let e = paket.veroeffentliche(&mut || false).unwrap_err();
        let _ = paket.bei_fehler(e);
        assert!(
            !a.exists(),
            "eigener schon publizierter Mix wird zurückgenommen"
        );
        assert_eq!(fs::read(&b).unwrap(), b"konkurrierende Spur");
        assert_eq!(namen(&o), vec!["spur.wav"]);
        fs::remove_dir_all(o).unwrap();
    }
    struct Beobachter;
    impl Drop for Beobachter {
        fn drop(&mut self) {
            VEROEFFENTLICHUNG.with(|z| *z.borrow_mut() = None);
        }
    }
    fn beobachte(f: impl FnMut(usize) + 'static) -> Beobachter {
        VEROEFFENTLICHUNG.with(|z| *z.borrow_mut() = Some(Box::new(f)));
        Beobachter
    }

    #[test]
    fn commit_erzeugt_das_ganze_paket_und_entfernt_eigene_sicherungen() {
        let o = ordner("commit");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        let c = o.join("mix.cue");
        fs::write(&a, b"alter Mix").unwrap();
        fs::write(&c, b"alte Cue").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neuer Mix");
        vorbereite(&mut paket, &b, b"neuer Stem");
        vorbereite(&mut paket, &c, b"neue Cue");
        assert_eq!(
            fs::read(&a).unwrap(),
            b"alter Mix",
            "Staging ersetzt nichts"
        );
        paket.veroeffentliche(&mut || false).unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"neuer Mix");
        assert_eq!(fs::read(&b).unwrap(), b"neuer Stem");
        assert_eq!(fs::read(&c).unwrap(), b"neue Cue");
        assert_eq!(namen(&o), vec!["mix.cue", "mix.wav", "spur.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn cancel_vor_commit_erhaelt_alle_altziele_und_entfernt_neue_teile() {
        let o = ordner("cancel");
        let a = o.join("mix.wav");
        let b = o.join("neu.wav");
        fs::write(&a, b"alt").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu");
        vorbereite(&mut paket, &b, b"neu2");
        let e = paket.veroeffentliche(&mut || true).unwrap_err();
        assert!(matches!(paket.bei_fehler(e), SchnittFehler::Abgebrochen));
        assert_eq!(fs::read(&a).unwrap(), b"alt");
        assert!(!b.exists());
        assert_eq!(namen(&o), vec!["mix.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn cancel_zwischen_backupbloecken_erhaelt_alle_altziele() {
        let o = ordner("cancel-letzter-check");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        let alt = vec![17_u8; 128 * 1024];
        fs::write(&a, &alt).unwrap();
        fs::write(&b, b"alt-b").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu-a");
        vorbereite(&mut paket, &b, b"neu-b");
        let n = Cell::new(0);
        let sah_block = Cell::new(false);
        let e = paket
            .veroeffentliche(&mut || {
                let x = n.get() + 1;
                n.set(x);
                if x == 4 {
                    let backup = fs::read_dir(&o)
                        .unwrap()
                        .map(|e| e.unwrap().path())
                        .find(|p| p.extension().is_some_and(|x| x == "export-alt"))
                        .unwrap();
                    assert_eq!(
                        fs::metadata(backup).unwrap().len(),
                        64 * 1024,
                        "Cancel nach einem wirklich geschriebenen Backupblock"
                    );
                    sah_block.set(true);
                    true
                } else {
                    false
                }
            })
            .unwrap_err();
        assert!(sah_block.get());
        assert!(matches!(paket.bei_fehler(e), SchnittFehler::Abgebrochen));
        assert_eq!(fs::read(&a).unwrap(), alt);
        assert_eq!(fs::read(&b).unwrap(), b"alt-b");
        assert_eq!(namen(&o), vec!["mix.wav", "spur.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn cancel_nach_erster_veroeffentlichung_ist_zu_spaet_fuer_das_ganze_paket() {
        let o = ordner("spaeter-cancel");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        fs::write(&a, b"alt-a").unwrap();
        fs::write(&b, b"alt-b").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu-a");
        vorbereite(&mut paket, &b, b"neu-b");
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let im_haken = flag.clone();
        let _haken = beobachte(move |i| {
            if i == 0 {
                im_haken.store(true, Ordering::Relaxed);
            }
        });
        paket
            .veroeffentliche(&mut || flag.load(Ordering::Relaxed))
            .unwrap();
        assert!(flag.load(Ordering::Relaxed));
        assert_eq!(fs::read(&a).unwrap(), b"neu-a");
        assert_eq!(fs::read(&b).unwrap(), b"neu-b");
        assert_eq!(namen(&o), vec!["mix.wav", "spur.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn panik_nach_erster_veroeffentlichung_stellt_alle_altziele_wieder_her() {
        let o = ordner("commit-panik");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        fs::write(&a, b"alt-a").unwrap();
        fs::write(&b, b"alt-b").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu-a");
        vorbereite(&mut paket, &b, b"neu-b");
        let _haken = beobachte(|i| {
            if i == 0 {
                panic!("echte Grenze nach erstem Rename");
            }
        });
        let e = paket.veroeffentliche(&mut || false).unwrap_err();
        assert!(matches!(paket.bei_fehler(e), SchnittFehler::Datei(_)));
        assert_eq!(fs::read(&a).unwrap(), b"alt-a");
        assert_eq!(fs::read(&b).unwrap(), b"alt-b");
        assert_eq!(namen(&o), vec!["mix.wav", "spur.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn renamefehler_nach_echter_erster_ersetzung_stellt_altdateien_wieder_her() {
        use std::os::windows::fs::OpenOptionsExt;
        let o = ordner("renamefehler");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        let c = o.join("cue.cue");
        fs::write(&a, b"alt-a").unwrap();
        fs::write(&b, b"alt-b").unwrap();
        fs::write(&c, b"alt-c").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu-a");
        vorbereite(&mut paket, &b, b"neu-b");
        vorbereite(&mut paket, &c, b"neu-c");
        let publiziert = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marker = publiziert.clone();
        let pruefpfad = a.clone();
        let _haken = beobachte(move |i| {
            if i == 0 {
                assert_eq!(fs::read(&pruefpfad).unwrap(), b"neu-a");
                marker.store(true, Ordering::Relaxed);
            }
        });
        let block = OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(&b)
            .unwrap();
        let e = paket.veroeffentliche(&mut || false).unwrap_err();
        assert!(
            publiziert.load(Ordering::Relaxed),
            "keine Ersatzprobe vor dem ersten realen Rename"
        );
        assert!(matches!(paket.bei_fehler(e), SchnittFehler::Datei(_)));
        assert_eq!(fs::read(&a).unwrap(), b"alt-a");
        assert_eq!(fs::read(&b).unwrap(), b"alt-b");
        assert_eq!(fs::read(&c).unwrap(), b"alt-c");
        drop(block);
        assert_eq!(namen(&o), vec!["cue.cue", "mix.wav", "spur.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn renamefehler_nimmt_auch_ein_neues_bereits_veroeffentlichtes_ziel_zurueck() {
        use std::os::windows::fs::OpenOptionsExt;
        let o = ordner("rename-neuziel");
        let a = o.join("neu.wav");
        let b = o.join("alt.wav");
        fs::write(&b, b"alt").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu");
        vorbereite(&mut paket, &b, b"ersatz");
        let block = OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(&b)
            .unwrap();
        let e = paket.veroeffentliche(&mut || false).unwrap_err();
        assert!(matches!(paket.bei_fehler(e), SchnittFehler::Datei(_)));
        assert!(!a.exists());
        assert_eq!(fs::read(&b).unwrap(), b"alt");
        drop(block);
        assert_eq!(namen(&o), vec!["alt.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn fehlgeschlagene_ruecknahme_bewahrt_die_alte_sicherung_und_meldet_das_ziel() {
        use std::cell::RefCell;
        use std::os::windows::fs::OpenOptionsExt;
        use std::rc::Rc;
        let o = ordner("rollbackfehler");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        fs::write(&a, b"alt-a").unwrap();
        fs::write(&b, b"alt-b").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu-a");
        vorbereite(&mut paket, &b, b"neu-b");
        let halter = Rc::new(RefCell::new(None::<File>));
        let im_haken = halter.clone();
        let pfad = a.clone();
        let _haken = beobachte(move |i| {
            if i == 0 {
                *im_haken.borrow_mut() = Some(
                    OpenOptions::new()
                        .read(true)
                        .share_mode(1 | 2)
                        .open(&pfad)
                        .unwrap(),
                );
            }
        });
        let block = OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(&b)
            .unwrap();
        let e = paket.veroeffentliche(&mut || false).unwrap_err();
        let e = paket.bei_fehler(e);
        assert!(matches!(&e, SchnittFehler::Bereinigung { .. }));
        assert!(e.to_string().contains("Ruecknahme"));
        let backup = paket.dateien[0]
            .sicherung
            .as_ref()
            .expect("alte Fassung zur Wiederherstellung");
        assert_eq!(fs::read(backup).unwrap(), b"alt-a");
        assert_eq!(fs::read(&a).unwrap(), b"neu-a");
        assert_eq!(fs::read(&b).unwrap(), b"alt-b");
        drop(block);
        halter.borrow_mut().take();
        fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn ein_kollidierendes_ziel_wird_vor_jeder_veroeffentlichung_abgewiesen() {
        let o = ordner("kollision");
        let a = o.join("mix.wav");
        fs::write(&a, b"alt").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu");
        let e = paket.vorbereiten(&a).unwrap_err();
        assert!(matches!(paket.bei_fehler(e), SchnittFehler::Datei(_)));
        assert_eq!(fs::read(&a).unwrap(), b"alt");
        assert_eq!(namen(&o), vec!["mix.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn gehaltene_alte_datei_bleibt_nach_commit_bitgleich() {
        use std::os::windows::fs::OpenOptionsExt;
        let o = ordner("deck-alt");
        let a = o.join("mix.wav");
        fs::write(&a, b"alte Fassung").unwrap();
        let mut alt = OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .open(&a)
            .unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neue Fassung");
        paket.veroeffentliche(&mut || false).unwrap();
        let mut bytes = Vec::new();
        alt.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"alte Fassung");
        assert_eq!(fs::read(&a).unwrap(), b"neue Fassung");
        drop(alt);
        assert_eq!(namen(&o), vec!["mix.wav"]);
        fs::remove_dir_all(o).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn backuplesen_veraendert_die_gehaltene_altgeneration_nicht() {
        let o = ordner("backup-quellgeneration");
        let a = o.join("mix.wav");
        fs::write(&a, vec![17_u8; 256 * 1024]).unwrap();
        let h = crate::ressourcen::quellanker::Quellenhaltung::nehmen(&a, &mut || false).unwrap();
        let vorher = h.fassung().clone();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neue Fassung");
        paket.sichern(0, &mut || false).unwrap();
        assert_eq!(
            h.anker().fassung().unwrap(),
            vorher,
            "Backup darf die laufende Quellgeneration nicht invalidieren"
        );
        let e = paket.ruecknahme(SchnittFehler::Abgebrochen);
        assert!(matches!(paket.bei_fehler(e), SchnittFehler::Abgebrochen));
        assert_eq!(
            h.anker().fassung().unwrap(),
            vorher,
            "Cleanup nur eigener Kopie"
        );
        drop(h);
        assert_eq!(namen(&o), vec!["mix.wav"]);
        fs::remove_dir_all(o).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn cleanupfehler_nach_commit_meldet_eine_wirkliche_verbliebene_sicherung() {
        use std::cell::RefCell;
        use std::os::windows::fs::OpenOptionsExt;
        use std::rc::Rc;
        let o = ordner("backup-cleanupfehler");
        let a = o.join("mix.wav");
        fs::write(&a, b"alt").unwrap();
        let mut paket = ExportDateien::default();
        vorbereite(&mut paket, &a, b"neu");
        let halter = Rc::new(RefCell::new(None::<File>));
        let im_haken = halter.clone();
        let lesepfad = o.clone();
        let _haken = beobachte(move |_| {
            let p = fs::read_dir(&lesepfad)
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|p| p.extension().is_some_and(|x| x == "export-alt"))
                .unwrap();
            *im_haken.borrow_mut() = Some(
                OpenOptions::new()
                    .read(true)
                    .share_mode(1 | 2)
                    .open(p)
                    .unwrap(),
            );
        });
        let e = paket.veroeffentliche(&mut || false).unwrap_err();
        let e = paket.bei_fehler(e);
        assert!(matches!(&e, SchnittFehler::Bereinigung { .. }));
        assert!(e.to_string().contains("vollstaendig veroeffentlicht"));
        assert_eq!(fs::read(&a).unwrap(), b"neu");
        let rest = fs::read_dir(&o)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|x| x == "export-alt"))
            .unwrap();
        assert_eq!(fs::read(&rest).unwrap(), b"alt");
        assert!(e.to_string().contains(&rest.display().to_string()));
        halter.borrow_mut().take();
        fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn gleichzeitiger_writer_kann_nicht_zwischen_commit_und_ruecknahme_schreiben() {
        use std::sync::mpsc;
        use std::time::Duration;
        let o = ordner("writerfolge");
        let a = o.join("mix.wav");
        let b = o.join("spur.wav");
        fs::write(&a, b"alt-a").unwrap();
        fs::write(&b, b"alt-b").unwrap();
        let (erster_tx, erster_rx) = mpsc::channel();
        let (frei_tx, frei_rx) = mpsc::channel();
        let (zweiter_tx, zweiter_rx) = mpsc::channel();
        let (fertig_tx, fertig_rx) = mpsc::channel();
        let ziel_a = a.clone();
        let ziel_b = b.clone();
        let worker = std::thread::spawn(move || {
            let mut paket = ExportDateien::default();
            vorbereite(&mut paket, &ziel_a, b"neu-a");
            vorbereite(&mut paket, &ziel_b, b"neu-b");
            let _haken = beobachte(move |i| {
                if i == 0 {
                    erster_tx.send(()).unwrap();
                    frei_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    panic!("echter Fehler nach erster Veroeffentlichung erzwingt Ruecknahme");
                }
            });
            let e = paket.veroeffentliche(&mut || false).unwrap_err();
            assert!(matches!(paket.bei_fehler(e), SchnittFehler::Datei(_)));
        });
        erster_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let ziel_a = a.clone();
        let zweiter = std::thread::spawn(move || {
            let e = crate::ressourcen::schreibweg::ersetzend_schreiben(
                &ziel_a,
                |p| {
                    fs::write(p, b"spaeterer Writer")?;
                    zweiter_tx.send(()).unwrap();
                    Ok::<(), io::Error>(())
                },
                |e| e,
            );
            fertig_tx.send(e).unwrap();
        });
        zweiter_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let wartet = matches!(
            fertig_rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        frei_tx.send(()).unwrap();
        worker.join().unwrap();
        assert!(
            wartet,
            "der echte zweite Schreiber muss seine Tempdatei fertig haben und auf dieselbe Folge warten"
        );
        fertig_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        zweiter.join().unwrap();
        assert_eq!(
            fs::read(&a).unwrap(),
            b"spaeterer Writer",
            "Ruecknahme darf kein spaeteres Writerergebnis ueberschreiben"
        );
        assert_eq!(fs::read(&b).unwrap(), b"alt-b");
        assert_eq!(namen(&o), vec!["mix.wav", "spur.wav"]);
        fs::remove_dir_all(o).unwrap();
    }
}
