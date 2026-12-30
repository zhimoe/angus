//! OSC 7501 Program Status Protocol (Rex) reports for the interactive TUI.
//! Messages stay local to Angus; compatible terminals decide how to surface them.

use crate::app::{App, Overlay};
use crate::base64_encode;
use angus_wire::{APP_NAME, TurnStatus};
use std::io::{IsTerminal, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramStatus {
    Unreported,
    Idle,
    Working,
    WaitPermission,
    WaitQuestion,
    WaitAuth,
    Done,
    Error,
    BudgetLimit,
    TurnLimit,
}

impl ProgramStatus {
    fn fields(self) -> Option<(&'static str, &'static str, &'static str)> {
        match self {
            Self::Unreported => None,
            Self::Idle => Some(("idle", "", "")),
            Self::Working => Some(("working", "", "")),
            Self::WaitPermission => Some(("blocked", "permission", "Waiting for tool approval")),
            Self::WaitQuestion => Some(("blocked", "question", "Waiting for an answer")),
            Self::WaitAuth => Some(("blocked", "auth", "Waiting for a credential")),
            Self::Done => Some(("done", "", "")),
            Self::Error => Some(("error", "", "Work failed")),
            Self::BudgetLimit => Some(("error", "", "Run reached its cost budget")),
            Self::TurnLimit => Some(("idle", "", "Paused at the configured turn limit")),
        }
    }

    /// Encode this status as an OSC 7501 escape sequence with `app=Angus`.
    pub fn sequence(self) -> Option<String> {
        let (state, kind, message) = self.fields()?;
        let mut out = format!("\x1b]7501;state={state}:app={APP_NAME}");
        if !kind.is_empty() {
            out.push_str(":kind=");
            out.push_str(kind);
        }
        if !message.is_empty() {
            out.push_str(":msg=");
            out.push_str(&base64_encode(message.as_bytes()));
        }
        out.push_str("\x1b\\");
        Some(out)
    }

    /// Map a completed turn status to the resting OSC 7501 status.
    pub fn from_turn_status(status: TurnStatus) -> Self {
        match status {
            TurnStatus::Completed => Self::Done,
            TurnStatus::Cancelled | TurnStatus::Interrupted => Self::Idle,
            TurnStatus::BudgetExceeded => Self::BudgetLimit,
            TurnStatus::MaxSteps => Self::TurnLimit,
            TurnStatus::Failed => Self::Error,
        }
    }
}

pub fn env_enabled(setting: &str, tmux: &str, sty: &str, rex_block: &str) -> bool {
    let setting = setting.trim();
    if setting == "0" {
        return false;
    }
    if setting == "1" {
        return true;
    }
    if !setting.is_empty() {
        return false;
    }
    if !tmux.is_empty() || !sty.is_empty() {
        return false;
    }
    rex_block.starts_with("block:")
}

fn interactive_terminal() -> bool {
    if std::env::var("TERM")
        .map(|v| v.trim().eq_ignore_ascii_case("dumb"))
        .unwrap_or(false)
    {
        return false;
    }
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

pub struct ProgramStatusReporter {
    enabled: bool,
    last: ProgramStatus,
}

impl ProgramStatusReporter {
    pub fn new() -> Self {
        let enabled = interactive_terminal()
            && env_enabled(
                &std::env::var("ANGUS_PROGRAM_STATUS").unwrap_or_default(),
                &std::env::var("TMUX").unwrap_or_default(),
                &std::env::var("STY").unwrap_or_default(),
                &std::env::var("REX_BLOCK").unwrap_or_default(),
            );
        Self {
            enabled,
            last: ProgramStatus::Unreported,
        }
    }

    pub fn report(&mut self, status: ProgramStatus) {
        if !self.enabled || status == ProgramStatus::Unreported || status == self.last {
            return;
        }
        let Some(seq) = status.sequence() else {
            return;
        };
        let mut stdout = std::io::stdout();
        if stdout.write_all(seq.as_bytes()).is_ok() && stdout.flush().is_ok() {
            self.last = status;
        }
    }

    pub fn sync_app(&mut self, app: &App) {
        self.report(desired_status(app));
    }
}

impl Default for ProgramStatusReporter {
    fn default() -> Self {
        Self::new()
    }
}

/// Compute the OSC 7501 status corresponding to the current TUI state.
pub fn desired_status(app: &App) -> ProgramStatus {
    if app.connect_request.is_some() {
        return ProgramStatus::WaitAuth;
    }
    match &app.overlay {
        Some(Overlay::Approval(_)) => return ProgramStatus::WaitPermission,
        Some(Overlay::Question(_)) => return ProgramStatus::WaitQuestion,
        _ => {}
    }
    if app.running {
        return ProgramStatus::Working;
    }
    app.last_turn_status
        .map(ProgramStatus::from_turn_status)
        .unwrap_or(ProgramStatus::Idle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences_use_capitalized_app_name() {
        assert_eq!(
            ProgramStatus::Idle.sequence().as_deref(),
            Some("\x1b]7501;state=idle:app=Angus\x1b\\")
        );
        assert_eq!(
            ProgramStatus::Working.sequence().as_deref(),
            Some("\x1b]7501;state=working:app=Angus\x1b\\")
        );
        assert_eq!(
            ProgramStatus::WaitPermission.sequence().as_deref(),
            Some(
                "\x1b]7501;state=blocked:app=Angus:kind=permission:msg=V2FpdGluZyBmb3IgdG9vbCBhcHByb3ZhbA==\x1b\\"
            )
        );
        assert_eq!(
            ProgramStatus::WaitQuestion.sequence().as_deref(),
            Some(
                "\x1b]7501;state=blocked:app=Angus:kind=question:msg=V2FpdGluZyBmb3IgYW4gYW5zd2Vy\x1b\\"
            )
        );
        assert_eq!(
            ProgramStatus::WaitAuth.sequence().as_deref(),
            Some(
                "\x1b]7501;state=blocked:app=Angus:kind=auth:msg=V2FpdGluZyBmb3IgYSBjcmVkZW50aWFs\x1b\\"
            )
        );
        assert_eq!(
            ProgramStatus::Done.sequence().as_deref(),
            Some("\x1b]7501;state=done:app=Angus\x1b\\")
        );
        assert_eq!(
            ProgramStatus::Error.sequence().as_deref(),
            Some("\x1b]7501;state=error:app=Angus:msg=V29yayBmYWlsZWQ=\x1b\\")
        );
        assert_eq!(ProgramStatus::Unreported.sequence(), None);
    }

    #[test]
    fn env_detection_matches_rex_protocol() {
        assert!(env_enabled("", "", "", "block:test"));
        assert!(!env_enabled("", "", "", ""));
        assert!(!env_enabled("", "", "", "other"));
        assert!(!env_enabled("", "1", "", "block:test"));
        assert!(!env_enabled("", "", "1", "block:test"));
        assert!(env_enabled("1", "1", "1", ""));
        assert!(!env_enabled("0", "", "", "block:test"));
        assert!(!env_enabled("nope", "", "", "block:test"));
    }

    #[test]
    fn turn_status_mapping_matches_lifecycle() {
        assert_eq!(
            ProgramStatus::from_turn_status(TurnStatus::Completed),
            ProgramStatus::Done
        );
        assert_eq!(
            ProgramStatus::from_turn_status(TurnStatus::Cancelled),
            ProgramStatus::Idle
        );
        assert_eq!(
            ProgramStatus::from_turn_status(TurnStatus::Interrupted),
            ProgramStatus::Idle
        );
        assert_eq!(
            ProgramStatus::from_turn_status(TurnStatus::BudgetExceeded),
            ProgramStatus::BudgetLimit
        );
        assert_eq!(
            ProgramStatus::from_turn_status(TurnStatus::MaxSteps),
            ProgramStatus::TurnLimit
        );
        assert_eq!(
            ProgramStatus::from_turn_status(TurnStatus::Failed),
            ProgramStatus::Error
        );
    }
}
