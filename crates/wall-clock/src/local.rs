//! The time zone the operating system is set to.
use crate::civil::Civil;
use crate::datetime::DateTime;
use crate::zone::{LocalResult, Zone};

#[cfg(any(windows, test))]
mod annual_rule;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

/// The system time zone, looked up each time it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local;

impl Local {
    pub fn now() -> DateTime<Self> {
        DateTime::now_in(Self)
    }
}

impl Zone for Local {
    fn offset_at(&self, unix_seconds: i64, nanos: u32) -> i32 {
        system::offset_at(unix_seconds, nanos)
    }

    fn offsets_for(&self, civil: Civil) -> LocalResult<i32> {
        system::offsets_for(civil)
    }
}
