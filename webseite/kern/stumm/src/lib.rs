//! Dieselben Namen wie die Kiste `tracing`, ohne Wirkung: Im Browser gibt es kein Protokoll, in das jemand schaut.
#[macro_export]
macro_rules! stumm {
    ($($alles:tt)*) => {{}};
}
pub use stumm as debug;
pub use stumm as error;
pub use stumm as info;
pub use stumm as warn;
