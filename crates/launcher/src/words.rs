//! The launcher's language: that of its settings. (Its words stand with those both programs share: `config::texts`.)

use config::texts;
pub use config::texts::{fill, say};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static LANGUAGE: AtomicUsize = AtomicUsize::new(0);
/// The language the settings choose: one by its name, or the first of the system's that there is.
pub fn choose(setting: &str) {
    texts::read_in(|| LANGUAGE.load(Relaxed));
    let one = |l: &str| texts::number(match l.split(['-', '_']).next().unwrap_or_default() {
        "en" | "british" => "english",
        "fr" => "french",
        "es" => "spanish",
        "pt" => "portuguese",
        "de" => "german",
        "it" => "italian",
        "nl" => "dutch",
        "pl" => "polish",
        "ru" => "russian",
        "da" => "danish",
        "no" | "nb" | "nn" => "norwegian",
        "sv" => "swedish",
        "fi" => "finnish",
        "tr" => "turkish",
        l => l,
    });
    let systems = || sdl::languages().iter().find_map(|l| one(l));
    LANGUAGE.store(one(setting).or_else(systems).unwrap_or(0), Relaxed);
}
