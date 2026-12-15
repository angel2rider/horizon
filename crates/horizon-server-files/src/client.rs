//! The dedicated server's `[client]` settings (`server.toml`): what a joining Horizon
//! client may use that another's server otherwise holds off. Off by default until the
//! owner opts in.
//!
//! ```toml
//! [client]
//! allow_fullbright = true
//! ```
use serde::{Deserialize, Serialize};

/// `[client]`: permissions a server grants Horizon clients, each off unless set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Let Horizon clients use fullbright on this server. The server only lifts the
    /// client's hold off (#19501); it never turns fullbright on for anyone.
    pub allow_fullbright: bool,
}

/// The `[client]` section of a whole `server.toml`'s text; the default (nothing allowed)
/// when it has none.
pub fn parse(text: &str) -> Result<Settings, String> {
    let mut table = toml::from_str::<toml::Table>(text).map_err(|e| e.to_string())?;
    match table.remove("client") {
        Some(section) => section
            .try_into::<Settings>()
            .map_err(|e| format!("[client]: {e}")),
        None => Ok(Settings::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullbright_stays_held_off_unless_the_server_allows_it() {
        assert_eq!(parse("").unwrap(), Settings::default());
        assert_eq!(
            parse("[combat]\nlegacy = true\n").unwrap(),
            Settings::default()
        );
        assert_eq!(parse("[client]\n").unwrap(), Settings::default());
        assert_eq!(
            parse("[client]\nallow_fullbright = true\n").unwrap(),
            Settings {
                allow_fullbright: true
            }
        );
        assert_eq!(
            parse("[client]\nallow_fullbright = false\n").unwrap(),
            Settings::default()
        );
        assert!(parse("[client]\nallow_fullbright = \"yes\"\n").is_err());
        assert!(parse("[client]\nallow_everything = true\n").is_err());
    }
}
