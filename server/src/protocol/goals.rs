use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadGoal {
    pub objective: String,
    pub status: GoalStatus,
    #[serde(default)]
    pub tokens_used: u64,
    pub token_budget: Option<u64>,
    #[serde(default)]
    pub time_used_seconds: u64,
    /// Claude counts Stop hook evaluations instead of tokens and elapsed time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalStatus {
    Active,
    Paused,
    Blocked,
    UsageLimited,
    BudgetLimited,
    Complete,
}

impl Thread {
    pub(crate) fn pause_active_goal(&mut self) {
        if let Some(goal) = &mut self.goal
            && goal.status == GoalStatus::Active
            && goal.checks.is_none()
        {
            goal.status = GoalStatus::Paused;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderCommand<'a> {
    Compact,
    Show,
    Clear,
    Pause,
    Resume,
    Set(&'a str),
    Feedback(&'a str),
}

impl<'a> ProviderCommand<'a> {
    pub fn for_driver(driver: &str, text: &'a str, files: &[PathBuf]) -> Option<Self> {
        let command = Self::parse(text, files)?;
        match driver {
            "Codex" => Some(command),
            "Pi" if command == Self::Compact => Some(command),
            "Claude" if !matches!(command, Self::Feedback(_)) => Some(command),
            _ => None,
        }
    }

    // Commands with attachments are ordinary prompts in T3 Code.
    pub fn parse(text: &'a str, files: &[PathBuf]) -> Option<Self> {
        if !files.is_empty() {
            return None;
        }
        let (cmd, arg) = text
            .trim()
            .split_once(char::is_whitespace)
            .map_or((text.trim(), ""), |(cmd, arg)| (cmd, arg.trim()));
        if cmd.eq_ignore_ascii_case("/feedback") {
            return Some(Self::Feedback(arg));
        }
        if cmd.eq_ignore_ascii_case("/compact") && arg.is_empty() {
            return Some(Self::Compact);
        }
        cmd.eq_ignore_ascii_case("/goal")
            .then(|| match arg.to_ascii_lowercase().as_str() {
                "" | "edit" => Self::Show,
                "clear" => Self::Clear,
                "pause" => Self::Pause,
                "resume" => Self::Resume,
                _ => Self::Set(arg),
            })
    }

    pub fn during_turn(self) -> bool {
        matches!(self, Self::Pause | Self::Clear)
    }
}
