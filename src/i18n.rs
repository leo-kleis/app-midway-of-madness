//! Idioma de la interfaz (espanol o ingles). Es global porque lo consulta todo el codigo de UI
//! y cambia solo cuando el usuario lo elige.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::setup::Language;

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_language(language: Language) {
    ENGLISH.store(language == Language::English, Ordering::Relaxed);
}

pub fn language() -> Language {
    if is_english() {
        Language::English
    } else {
        Language::Spanish
    }
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

// Texto fijo en el idioma activo
pub fn tr(es: &'static str, en: &'static str) -> &'static str {
    if is_english() { en } else { es }
}

// Elige entre dos valores ya construidos (ej. nombre del item en cada idioma)
pub fn pick<'a>(es: &'a str, en: &'a str) -> &'a str {
    if is_english() && !en.is_empty() { en } else { es }
}

// Texto con formato en el idioma activo: trf!("Faltan {} de oro", "{} gold left", n)
#[macro_export]
macro_rules! trf {
    ($es:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_english() {
            format!($en $(, $arg)*)
        } else {
            format!($es $(, $arg)*)
        }
    };
}
