//! Die Töne einer Klangbank. Im Browser liegen sie einfach im Speicher der Seite: kein Abbild, kein Freigeben.
use std::io;
use std::path::Path;

#[derive(Debug)]
pub struct Toene(Box<[i16]>);

impl From<Vec<i16>> for Toene {
    fn from(feld: Vec<i16>) -> Self {
        Self(feld.into_boxed_slice())
    }
}

impl std::ops::Deref for Toene {
    type Target = [i16];
    #[inline(always)]
    fn deref(&self) -> &[i16] {
        &self.0
    }
}

impl Toene {
    /// Es gibt keine Platte. Die Bank kommt über [`super::lege_hin`].
    pub fn lies(_pfad: &Path, _ab: u64, _n: usize) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
