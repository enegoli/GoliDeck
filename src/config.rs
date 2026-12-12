//! Application configuration re-exported from `golideck-core`, plus helpers bound
//! to the runtime [`crate::paths::config_path`].

pub use golideck_core::config::*;

/// Loads `config.toml` from the active data directory, returning `Ok(None)` if absent.
pub fn load_config() -> Result<Option<Config>, String> {
    Config::load_from(&crate::paths::config_path())
}

/// Atomically writes `cfg` to `config.toml` in the active data directory.
pub fn save_config(cfg: &Config) -> Result<(), std::io::Error> {
    cfg.save_to(&crate::paths::config_path())
}
