use std::sync::Arc;
use std::time::Instant;
use terminal_snapshot_renderer::{
    encode_api_json_success_from_model, encode_api_success_payload,
    encode_host_json_success_from_model, encode_host_success_payload,
    terminal_snapshot_json_bytes_from_model, terminal_snapshot_payload_bytes, TerminalScreenModel,
    TerminalSnapshotFormat, TerminalSnapshotPayload,
};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerminalSnapshotSourcePlane {
    HostCli,
    ContainerApi,
}

impl TerminalSnapshotSourcePlane {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::HostCli => "host_cli",
            Self::ContainerApi => "container_api",
        }
    }
}

pub(crate) struct TerminalSnapshotServiceRequest {
    pub request_id: Uuid,
    pub target: String,
    pub format: TerminalSnapshotFormat,
    pub source_plane: TerminalSnapshotSourcePlane,
    pub host_authorization_deadline: Option<(Instant, chrono::DateTime<chrono::Utc>)>,
}

impl std::fmt::Debug for TerminalSnapshotServiceRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TerminalSnapshotServiceRequest")
            .field("format", &self.format)
            .field("source_plane", &self.source_plane)
            .field(
                "has_host_authorization_deadline",
                &self.host_authorization_deadline.is_some(),
            )
            .finish_non_exhaustive()
    }
}

pub(crate) enum TerminalSnapshotRequesterSelector {
    Host {
        token: Uuid,
        expected_root: crate::path_identity::VerifiedPathIdentity,
        claimed_from: String,
    },
    ApiSession(Uuid),
}

impl std::fmt::Debug for TerminalSnapshotRequesterSelector {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Host { .. } => "TerminalSnapshotRequesterSelector::Host",
            Self::ApiSession(_) => "TerminalSnapshotRequesterSelector::ApiSession",
        })
    }
}

pub(crate) enum PreparedSnapshotPayload {
    Json {
        request_id: String,
        requester: String,
        target: String,
        model: Arc<TerminalScreenModel>,
    },
    Png(Box<TerminalSnapshotPayload>),
}

impl std::fmt::Debug for PreparedSnapshotPayload {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json { model, .. } => formatter
                .debug_struct("PreparedSnapshotPayload::Json")
                .field("model", model)
                .finish(),
            Self::Png(payload) => formatter
                .debug_tuple("PreparedSnapshotPayload::Png")
                .field(payload)
                .finish(),
        }
    }
}

impl PreparedSnapshotPayload {
    #[cfg(test)]
    pub(super) fn retained_content_bytes(&self) -> usize {
        match self {
            Self::Json { model, .. } => model
                .screen
                .lines
                .iter()
                .map(|line| line.cells.len())
                .sum::<usize>()
                .saturating_mul(std::mem::size_of::<terminal_snapshot_renderer::TerminalCell>()),
            Self::Png(payload) => match &**payload {
                TerminalSnapshotPayload::Png { png, .. } => png.len(),
                TerminalSnapshotPayload::Json { .. } => 0,
            },
        }
    }

    pub(super) fn payload_bytes(&self) -> Result<u64, terminal_snapshot_renderer::ProtocolError> {
        match self {
            Self::Json {
                request_id,
                requester,
                target,
                model,
            } => terminal_snapshot_json_bytes_from_model(request_id, requester, target, model),
            Self::Png(payload) => terminal_snapshot_payload_bytes(payload),
        }
    }

    pub(super) fn encode_api(&self) -> Result<Vec<u8>, terminal_snapshot_renderer::ProtocolError> {
        match self {
            Self::Json {
                request_id,
                requester,
                target,
                model,
            } => encode_api_json_success_from_model(request_id, requester, target, model),
            Self::Png(payload) => encode_api_success_payload(payload),
        }
    }

    pub(super) fn encode_host(
        &self,
        request_id: &str,
        confirmation_tag: &str,
        expires_at: &str,
    ) -> Result<Vec<u8>, terminal_snapshot_renderer::ProtocolError> {
        match self {
            Self::Json {
                request_id: payload_request_id,
                requester,
                target,
                model,
            } => {
                if payload_request_id != request_id {
                    return Err(terminal_snapshot_renderer::ProtocolError::Invalid);
                }
                encode_host_json_success_from_model(
                    request_id,
                    confirmation_tag,
                    expires_at,
                    requester,
                    target,
                    model,
                )
            }
            Self::Png(payload) => {
                encode_host_success_payload(request_id, confirmation_tag, expires_at, payload)
            }
        }
    }
}
