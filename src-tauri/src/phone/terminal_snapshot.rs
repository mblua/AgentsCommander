//! Terminal snapshot mailbox: re-exports for the
//! scanner (`SnapshotMailboxScanner`), requests, publishing, host and shutdown.
//! Logic lives in the submodules.

mod failure;
mod process;
mod publish;
mod request;
mod scanner;
mod shutdown;
pub(crate) mod task;

#[cfg(test)]
use failure::publish_trusted_failure;
pub(crate) use process::TerminalSnapshotHost;
#[cfg(test)]
use publish::{path_is_absent, protocol_cleanup_name, publish_response_bytes, safe_remove};
pub(crate) use request::confirmation_tag;
pub(crate) use request::HostTerminalSnapshotRequest;
#[cfg(test)]
use request::{REQUEST_KIND, REQUEST_VERSION};
pub(crate) use scanner::verified_requester_root_from_discovered_path;
pub(crate) use scanner::SnapshotMailboxScanner;
pub(crate) use shutdown::SnapshotScannerDrainResult;
pub(crate) use shutdown::SnapshotScannerShutdownOwner;
#[cfg(test)]
pub(crate) use shutdown::SnapshotScannerTaskStartControl;

#[cfg(test)]
mod tests;
