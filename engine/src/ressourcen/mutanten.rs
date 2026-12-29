//! Schalter im Testbau: Mit `HADES_MUTANT=<name>[,<name>…]` läuft derselbe Bau ohne eine bestimmte Schutzmaßnahme,
//! und die Probe, die sie prüft, muss fallen. Im Betrieb gibt es den Schalter nicht (das Modul ist `cfg(test)`),
//! und ohne die Umgebungsvariable ist jede Schutzmaßnahme an.
//!
//! Ein Beispiel: `warme_decoder_aus` (ressourcen/pcm_stream.rs, `WarmeDecoder::nimm` — jeder PCM-Block öffnet einen
//! frischen Decoder, bei AAC mit dem Weg vom Dateianfang).
#![allow(dead_code)]

use std::sync::OnceLock;

/// Die Variable wird einmal gelesen.
pub(crate) fn aktiv(name: &str) -> bool {
    static LISTE: OnceLock<String> = OnceLock::new();
    LISTE
        .get_or_init(|| std::env::var("HADES_MUTANT").unwrap_or_default())
        .split(',')
        .map(str::trim)
        .any(|eintrag| !eintrag.is_empty() && eintrag == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ohne_umgebungsvariable_ist_keine_mutante_an() {
        if std::env::var_os("HADES_MUTANT").is_none() {
            assert!(!aktiv("vorab_aus"));
            assert!(!aktiv(""));
        }
    }
}
