//! Console commands, typed on the serial console. Lines are bounded and
//! nothing is allocated.

/// The longest command line, in bytes.
pub const MAX_LINE: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command<'a> {
    Help,
    /// Identify the attached printer and read its status.
    Status,
    /// Identify the attached printer and print a test label on `media`, a
    /// media ID of its Prent driver.
    Print {
        media: &'a str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TooLong,
    NotUtf8,
    Unknown,
    /// `print` without a media ID.
    MissingMedia,
    TooManyArguments,
}

impl Command<'_> {
    pub fn parse(line: &str) -> Result<Command<'_>, Error> {
        let mut words = line.split_whitespace();
        let command = match words.next() {
            Some("help") => Command::Help,
            Some("status") => Command::Status,
            Some("print") => Command::Print {
                media: words.next().ok_or(Error::MissingMedia)?,
            },
            _ => return Err(Error::Unknown),
        };
        match words.next() {
            Some(_) => Err(Error::TooManyArguments),
            None => Ok(command),
        }
    }
}

/// Assembles bytes from the console into lines.
pub struct LineBuffer {
    buffer: [u8; MAX_LINE],
    len: usize,
    overflow: bool,
}

impl Default for LineBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl LineBuffer {
    pub const fn new() -> Self {
        Self {
            buffer: [0; MAX_LINE],
            len: 0,
            overflow: false,
        }
    }

    /// Adds a byte. Returns a line, without its end, once CR or LF ends it.
    /// Blank lines are skipped, and a line longer than [`MAX_LINE`] is
    /// discarded up to its end.
    pub fn push(&mut self, byte: u8) -> Option<Result<&str, Error>> {
        match byte {
            b'\r' | b'\n' => {
                let (len, overflow) = (self.len, self.overflow);
                self.len = 0;
                self.overflow = false;
                if overflow {
                    return Some(Err(Error::TooLong));
                }
                let line = core::str::from_utf8(&self.buffer[..len]).map_err(|_| Error::NotUtf8);
                match line {
                    Ok(line) if line.trim().is_empty() => None,
                    line => Some(line),
                }
            }
            // Backspace and delete.
            0x08 | 0x7f => {
                self.len = self.len.saturating_sub(1);
                None
            }
            byte => {
                match self.buffer.get_mut(self.len) {
                    Some(slot) => {
                        *slot = byte;
                        self.len += 1;
                    }
                    None => self.overflow = true,
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &[u8]) -> Vec<Result<String, Error>> {
        let mut buffer = LineBuffer::new();
        input
            .iter()
            .filter_map(|&byte| buffer.push(byte).map(|line| line.map(str::to_owned)))
            .collect()
    }

    #[test]
    fn commands() {
        assert_eq!(Command::parse("help"), Ok(Command::Help));
        assert_eq!(Command::parse("  status "), Ok(Command::Status));
        assert_eq!(
            Command::parse("print 62"),
            Ok(Command::Print { media: "62" })
        );
        assert_eq!(
            Command::parse("print\t62x29"),
            Ok(Command::Print { media: "62x29" })
        );
    }

    #[test]
    fn invalid_commands() {
        assert_eq!(Command::parse("print"), Err(Error::MissingMedia));
        assert_eq!(Command::parse("print 62 62"), Err(Error::TooManyArguments));
        assert_eq!(Command::parse("status now"), Err(Error::TooManyArguments));
        assert_eq!(Command::parse("Print 62"), Err(Error::Unknown));
        assert_eq!(Command::parse("reboot"), Err(Error::Unknown));
        assert_eq!(Command::parse(""), Err(Error::Unknown));
    }

    #[test]
    fn line_endings() {
        assert_eq!(
            lines(b"status\r\nprint 62\n\r\nhelp\r"),
            [
                Ok("status".into()),
                Ok("print 62".into()),
                Ok("help".into())
            ]
        );
    }

    #[test]
    fn blank_lines_and_backspace() {
        assert_eq!(lines(b"  \r\n\x08\r"), []);
        assert_eq!(lines(b"stat\x08\x08atus\r"), [Ok("status".into())]);
        assert_eq!(lines(b"\x7f\x7fhelp\n"), [Ok("help".into())]);
    }

    #[test]
    fn long_lines_are_discarded() {
        let mut input = vec![b'x'; MAX_LINE];
        input.extend_from_slice(b"\nhelp\n");
        assert_eq!(lines(&input), [Ok("x".repeat(MAX_LINE)), Ok("help".into())]);

        let mut input = vec![b'x'; MAX_LINE + 1];
        input.extend_from_slice(b"\nhelp\n");
        assert_eq!(lines(&input), [Err(Error::TooLong), Ok("help".into())]);
    }

    #[test]
    fn invalid_utf8() {
        assert_eq!(lines(b"\xff\n"), [Err(Error::NotUtf8)]);
    }
}
