//! A server allowing Horizon's fullbright extra (`horizon:fullbright_allowed`), sent once
//! during configuration, before the client acknowledges `FinishConfiguration`.
//!
//! Fullbright is held off on another's server (#3823, #14335), where it would light what the
//! server shows dark. A server that is fine with it sends this payload and the client lifts
//! the hold for that connection only; it never turns fullbright on by itself, and a server
//! that sends nothing changes nothing. The channel is a plain custom payload, so a
//! non-Horizon server (Paper, Velocity) can send it too, and a vanilla client discards it,
//! as it discards the build-name payload: only a Horizon client acts on it.
//!
//! The payload is one byte: `1` allows fullbright. Anything else (including no payload at
//! all, the default) holds it off.

/// The custom payload channel, sent by the server to the client in configuration.
pub const CHANNEL: &str = "horizon:fullbright_allowed";

/// The payload that allows fullbright: the single byte `1`.
pub fn allowed_payload() -> Vec<u8> {
    vec![1]
}

/// Whether `data` after the channel allows fullbright: exactly the one allow byte.
pub fn is_allowed(data: &[u8]) -> bool {
    data == [1u8].as_slice()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_allow_byte_allows() {
        assert!(is_allowed(&allowed_payload()));
        assert!(!is_allowed(&[]));
        assert!(!is_allowed(&[0]));
        assert!(!is_allowed(&[2]));
        assert!(!is_allowed(&[1, 0]));
        assert!(!is_allowed(b"true"));
    }
}
