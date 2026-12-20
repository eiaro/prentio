//! Wi-Fi station credentials and reconnection timing. No allocation.

use core::fmt;
use core::time::Duration;

pub const MAX_SSID_LEN: usize = 32;
/// A passphrase has 8 to 63 printable ASCII characters; a raw PSK has 64
/// hex digits (IEEE 802.11i, H.4).
pub const MAX_PASSWORD_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialsError {
    /// A password without an SSID.
    MissingSsid,
    /// The SSID is longer than 32 bytes.
    SsidTooLong,
    /// Not 8 to 63 printable ASCII characters, nor 64 hex digits.
    InvalidPassword,
}

/// Station credentials. An empty password means an open network.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Credentials<'a> {
    pub ssid: &'a str,
    pub password: &'a str,
}

impl<'a> Credentials<'a> {
    /// `None` without an SSID: Wi-Fi stays off.
    pub fn new(
        ssid: Option<&'a str>,
        password: Option<&'a str>,
    ) -> Result<Option<Self>, CredentialsError> {
        let password = password.unwrap_or_default();
        let ssid = match ssid.filter(|ssid| !ssid.is_empty()) {
            Some(ssid) => ssid,
            None if password.is_empty() => return Ok(None),
            None => return Err(CredentialsError::MissingSsid),
        };
        if ssid.len() > MAX_SSID_LEN {
            return Err(CredentialsError::SsidTooLong);
        }
        let passphrase = (8..MAX_PASSWORD_LEN).contains(&password.len())
            && password.bytes().all(|b| (0x20..=0x7e).contains(&b));
        let psk =
            password.len() == MAX_PASSWORD_LEN && password.bytes().all(|b| b.is_ascii_hexdigit());
        if !password.is_empty() && !passphrase && !psk {
            return Err(CredentialsError::InvalidPassword);
        }
        Ok(Some(Self { ssid, password }))
    }

    pub fn is_open(&self) -> bool {
        self.password.is_empty()
    }
}

/// Never shows the password.
impl fmt::Debug for Credentials<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("ssid", &self.ssid)
            .field("open", &self.is_open())
            .finish_non_exhaustive()
    }
}

/// Delays between reconnection attempts: doubling from 1 s up to 60 s, and
/// back to 1 s after a successful connection.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
}

impl Backoff {
    pub const FIRST: Duration = Duration::from_secs(1);
    pub const MAX: Duration = Duration::from_secs(60);

    pub const fn new() -> Self {
        Self { next: Self::FIRST }
    }

    /// The delay before the next attempt.
    pub fn next_delay(&mut self) -> Duration {
        let delay = self.next;
        self.next = delay.saturating_mul(2).min(Self::MAX);
        delay
    }

    pub fn reset(&mut self) {
        self.next = Self::FIRST;
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_without_ssid() {
        assert_eq!(Credentials::new(None, None), Ok(None));
        assert_eq!(Credentials::new(Some(""), Some("")), Ok(None));
        assert_eq!(
            Credentials::new(None, Some("password")),
            Err(CredentialsError::MissingSsid)
        );
    }

    #[test]
    fn valid_credentials() {
        let wpa = Credentials::new(Some("home"), Some("correct horse"))
            .unwrap()
            .unwrap();
        assert_eq!(
            (wpa.ssid, wpa.password, wpa.is_open()),
            ("home", "correct horse", false)
        );
        let open = Credentials::new(Some("café"), None).unwrap().unwrap();
        assert!(open.is_open());
        let psk = "0123456789abcdefABCDEF0123456789abcdef0123456789abcdef0123456789";
        assert!(Credentials::new(Some("x"), Some(psk)).unwrap().is_some());
        let longest = "~".repeat(63);
        assert!(Credentials::new(Some(&"s".repeat(32)), Some(&longest))
            .unwrap()
            .is_some());
    }

    #[test]
    fn invalid_credentials() {
        assert_eq!(
            Credentials::new(Some(&"s".repeat(33)), None),
            Err(CredentialsError::SsidTooLong)
        );
        for password in [
            "short",
            "tab\tinside",
            "æøåæøåæø",
            &"x".repeat(64),
            &"z".repeat(65),
        ] {
            assert_eq!(
                Credentials::new(Some("home"), Some(password)),
                Err(CredentialsError::InvalidPassword),
                "{password:?}"
            );
        }
    }

    #[test]
    fn debug_hides_the_password() {
        let credentials = Credentials::new(Some("home"), Some("secret-passphrase"))
            .unwrap()
            .unwrap();
        let shown = format!("{credentials:?}");
        assert!(shown.contains("home"));
        assert!(!shown.contains("secret"));
    }

    #[test]
    fn backoff_doubles_up_to_a_minute() {
        let mut backoff = Backoff::new();
        let delays: Vec<_> = (0..9).map(|_| backoff.next_delay().as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        backoff.reset();
        assert_eq!(backoff.next_delay(), Backoff::FIRST);
    }
}
