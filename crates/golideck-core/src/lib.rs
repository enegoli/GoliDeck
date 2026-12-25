//! Platform-independent core logic, data models, parsers, and security validators
//! for GoliDeck.
//!
//! This crate has **zero** Win32 / OS-API dependencies and forbids `unsafe` code,
//! so unit tests run completely offline without linking or invoking any AV-sensitive
//! Windows APIs.

#![forbid(unsafe_code)]

pub mod apps_filter;
pub mod civil;
pub mod config;
pub mod fs_util;
pub mod hotkey;
pub mod html;
pub mod i18n;
pub mod json;
pub mod layout;
pub mod notes;
pub mod paths;
pub mod pe_inspect;
pub mod places;
pub mod resolve_parse;
pub mod security;
pub mod shapes;
pub mod stack;
pub mod timers;
pub mod vector;
pub mod weather;
