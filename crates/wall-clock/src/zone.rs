//! Where a wall clock stands: UTC or a fixed offset.
use crate::civil::Civil;
use crate::text;
use std::fmt;

/// What a wall-clock reading resolves to in a zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalResult<T> {
    Single(T),
    /// The clock showed the reading twice.
    Ambiguous(T, T),
    /// The clock skipped the reading, or it is out of range.
    None,
}

impl<T: fmt::Debug> LocalResult<T> {
    /// # Panics
    /// Unless the result is `Single`.
    pub fn unwrap(self) -> T {
        match self {
            Self::Single(value) => value,
            other => panic!("not a single local time: {other:?}"),
        }
    }
}

/// The offsets of a zone, in seconds east of UTC.
pub trait Zone: Copy + fmt::Debug {
    /// The offset at an instant. Some zones change within a second, so it takes nanoseconds.
    fn offset_at(&self, unix_seconds: i64, nanos: u32) -> i32;

    /// The offsets a wall-clock reading may have.
    fn offsets_for(&self, civil: Civil) -> LocalResult<i32>;

    /// How `Display` names the zone after the time.
    fn suffix(offset: i32) -> String {
        text::offset_to_the_second(offset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utc;

impl Zone for Utc {
    fn offset_at(&self, _: i64, _: u32) -> i32 {
        0
    }

    fn offsets_for(&self, _: Civil) -> LocalResult<i32> {
        LocalResult::Single(0)
    }

    fn suffix(_: i32) -> String {
        "UTC".into()
    }
}

/// Seconds east of UTC, the same at every instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedOffset(pub(crate) i32);

impl FixedOffset {
    pub fn local_minus_utc(&self) -> i32 {
        self.0
    }
}

impl Zone for FixedOffset {
    fn offset_at(&self, _: i64, _: u32) -> i32 {
        self.0
    }

    fn offsets_for(&self, _: Civil) -> LocalResult<i32> {
        LocalResult::Single(self.0)
    }
}
