// `unsafe` solo se permite en shop::capture, que llama a la API de Windows
#![deny(unsafe_code)]

pub mod changelog;
pub mod extractor;
pub mod freshness;
pub mod gsi;
pub mod history;
pub mod i18n;
pub mod setup;
pub mod kv1;
pub mod kv3;
pub mod models;
pub mod opendota;
pub mod shop;
pub mod single_instance;
pub mod souvenir_scan;
pub mod tree;
pub mod ui;
pub mod updater;
pub mod vpk;
pub mod vtex;
