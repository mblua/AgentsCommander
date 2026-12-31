//! Physical IO for the room stops store.

use std::io;
use std::path::Path;

pub(crate) fn read_room_stops(path: &Path) -> io::Result<String> {
    std::fs::read_to_string(path)
}
