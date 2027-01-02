//! Writes the folder of the user as `~` in the text of a log line, because
//! `app.log` goes with bug reports and that folder has the name of a person.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

/// The folder of the user, as it can appear in the text of a log line.
///
/// Runs inside the logger: it calls no `log::*` macro and does not panic.
#[derive(Debug, Clone)]
pub(super) struct HomePath {
    /// The folder without separators at its end.
    folder: String,
    /// A Windows folder: `\`, `\\` (the `Debug` form) and `/` are the same
    /// separator, and the case of ASCII letters does not matter.
    windows: bool,
}

impl HomePath {
    pub(super) fn of_user() -> Option<Self> {
        Self::new(&dirs::home_dir()?.to_string_lossy())
    }

    /// `None` when the folder is a root (`/`, `C:\`) or is not absolute: to
    /// replace it would change paths that are not of the user.
    fn new(folder: &str) -> Option<Self> {
        let bytes = folder.as_bytes();
        let drive =
            bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':');
        let windows = drive || folder.starts_with(r"\\");
        let folder = folder.trim_end_matches(|c| c == '/' || (windows && c == '\\'));
        let is_root = folder.len() <= if drive { 2 } else { 0 };
        if is_root || !(windows || folder.starts_with('/')) {
            return None;
        }
        Some(Self {
            folder: folder.to_string(),
            windows,
        })
    }

    /// `text` with each path under the folder of the user written from `~`.
    pub(super) fn shorten(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        let mut at = 0;
        while let Some(found) = self.next_start(text, at) {
            match self.end_of_match(text, found) {
                Some(end) => {
                    out.push_str(&text[copied..found]);
                    out.push('~');
                    copied = end;
                    at = end;
                }
                // The first char of the folder is ASCII, so this is a char boundary.
                None => at = found + 1,
            }
        }
        out.push_str(&text[copied..]);
        out
    }

    /// The next place where the folder can begin: its first char, with no
    /// letter of another name before it (`/mnt/home/user` is another folder).
    fn next_start(&self, text: &str, from: usize) -> Option<usize> {
        let first = *self.folder.as_bytes().first()?;
        text.as_bytes()
            .iter()
            .enumerate()
            .skip(from)
            .find(|&(at, &byte)| {
                self.same_byte(byte, first)
                    && !text[..at].chars().next_back().is_some_and(is_name_char)
            })
            .map(|(at, _)| at)
    }

    /// Where the folder ends when it is at `start`, and the name ends there too.
    fn end_of_match(&self, text: &str, start: usize) -> Option<usize> {
        let bytes = text.as_bytes();
        let mut at = start;
        let mut folder = self.folder.bytes().peekable();
        while let Some(wanted) = folder.next() {
            if !self.same_byte(*bytes.get(at)?, wanted) {
                return None;
            }
            at += 1;
            if self.is_separator(wanted) {
                // `\\` in the text for one `\`, and the other way round.
                while folder.next_if(|&next| self.is_separator(next)).is_some() {}
                while self.windows && bytes.get(at).is_some_and(|&next| self.is_separator(next)) {
                    at += 1;
                }
            }
        }
        // The folder ends in a complete char, so `at` is a char boundary.
        let mut rest = text[at..].chars();
        let name_goes_on = match rest.next() {
            // `/home/user.old` is another folder; in `/home/user.` the name ended.
            Some('.') => rest.next().is_some_and(is_name_char),
            Some(next) => is_name_char(next),
            None => false,
        };
        (!name_goes_on).then_some(at)
    }

    fn same_byte(&self, a: u8, b: u8) -> bool {
        a == b
            || (self.windows
                && (a.eq_ignore_ascii_case(&b) || (self.is_separator(a) && self.is_separator(b))))
    }

    fn is_separator(&self, byte: u8) -> bool {
        byte == b'/' || (self.windows && byte == b'\\')
    }
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-')
}

#[cfg(test)]
mod tests;
