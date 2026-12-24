pub(crate) struct PeerStatus {
    pub(crate) working: bool,
    pub(crate) session_status: &'static str,
    pub(crate) status_legacy: &'static str,
    pub(crate) session_id: Option<String>,
    pub(crate) waiting_for_input: bool,
    pub(crate) exit_code: Option<i32>,
    pub(crate) context_percent: Option<u8>,
    pub(crate) agent_id: Option<String>,
    pub(crate) effective_profile: Option<String>,
    /// The chosen session is parked on a blocking terminal menu.
    pub(crate) blocked_menu: bool,
    /// The agent-specific notice for that menu, when there is one.
    pub(crate) blocked_menu_message: Option<String>,
}

impl PeerStatus {
    pub(crate) fn none() -> Self {
        PeerStatus {
            working: false,
            session_status: "none",
            status_legacy: "unknown",
            session_id: None,
            waiting_for_input: false,
            exit_code: None,
            context_percent: None,
            agent_id: None,
            effective_profile: None,
            blocked_menu: false,
            blocked_menu_message: None,
        }
    }
}

pub(crate) trait PeerSessionIndex: Sized {
    fn load() -> Self;
    fn status(&self, peer_path: &str, expected_name: Option<&str>) -> PeerStatus;
}
