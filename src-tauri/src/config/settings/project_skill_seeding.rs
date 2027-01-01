use serde::{Deserialize, Serialize};

/// #5914 Per-skill switch for seeding `AgentsCommander`'s default project skills into projects.
/// On: create a missing copy and repair a pristine stale one. Off: leave the skill alone.
/// A missing field or object loads as on. Holds no IO; readers and writers live elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectSkillSeeding {
    pub question_board: bool,
    pub self_handoff: bool,
    /// Runtime only: the settings loader fell back, so the saved switch is unknown.
    #[serde(skip)]
    unreadable: bool,
    /// Save input only (`saveChanges`); never serialized.
    #[serde(default, skip_serializing)]
    save_changes: ProjectSkillSeedingChanges,
}

/// Save input only: the flags one settings save sets. An absent flag keeps the saved value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSkillSeedingChanges {
    pub question_board: Option<bool>,
    pub self_handoff: Option<bool>,
    /// Runtime only (AC-5914-005): set solely by an IPC Settings save. Never read from JSON, so a
    /// `saveChanges` decoded from disk or kept in memory is never an edit.
    #[serde(skip)]
    accepted: bool,
}

impl Default for ProjectSkillSeeding {
    fn default() -> Self {
        Self::new(true, true)
    }
}

impl ProjectSkillSeeding {
    pub fn new(question_board: bool, self_handoff: bool) -> Self {
        Self {
            question_board,
            self_handoff,
            unreadable: false,
            save_changes: ProjectSkillSeedingChanges::default(),
        }
    }

    /// IPC Settings saves only (`commands/config/settings_update.rs`): this payload's
    /// `saveChanges` is an explicit edit.
    pub(crate) fn accept_save_changes(&mut self) {
        self.save_changes.accepted = true;
    }

    /// The value a settings save writes: the base file's switch (`disk`, the authority) with only
    /// the flags this payload names in `saveChanges`, only when an IPC save accepted them.
    /// Absent = all on. A disk value that does not
    /// decode is returned unchanged (the save's disk gate already refuses such a file).
    pub fn value_for_save(&self, disk: Option<&serde_json::Value>) -> serde_json::Value {
        let mut next = match disk {
            None => Self::default(),
            Some(raw) => match Self::deserialize(raw) {
                Ok(saved) => saved,
                Err(_) => return raw.clone(),
            },
        };
        if self.save_changes.accepted {
            if let Some(enabled) = self.save_changes.question_board {
                next.question_board = enabled;
            }
            if let Some(enabled) = self.save_changes.self_handoff {
                next.self_handoff = enabled;
            }
        }
        serde_json::json!({
            "questionBoard": next.question_board,
            "selfHandoff": next.self_handoff,
        })
    }

    /// The saved switch, or `None` when the settings loader returned a fallback value. Every
    /// default-skill writer must skip all writes on `None`.
    pub fn saved(&self) -> Option<&Self> {
        (!self.unreadable).then_some(self)
    }

    /// For the settings loader's fallback arms only.
    pub(crate) fn mark_unreadable(&mut self) {
        self.unreadable = true;
    }
}
