use agent_client::CallError;
use gpui::SharedString;

use crate::i18n::Strings;
use crate::views::scaffold;

/// What went wrong in the browser: the agent's refusal as it wrote it, or one of this side's own.
#[derive(Debug)]
pub enum Problem {
    Call(CallError),
    /// The chunks do not add up to the receipt the agent gave.
    Broken,
    /// The folder asked for lies outside the tree the agent opens.
    Outside,
}

impl Problem {
    pub fn said(&self, strings: &Strings) -> (SharedString, Option<SharedString>) {
        let words = &strings.files;

        match self {
            Self::Call(error) => scaffold::said(strings, error),
            Self::Broken => (words.broken_message.into(), Some(words.broken_fix.into())),
            Self::Outside => (
                words.outside_root.into(),
                Some(words.outside_root_fix.into()),
            ),
        }
    }

    /// The agent refused to read this one: the file is shown as a card, not as a failure.
    pub fn bad_request(&self) -> bool {
        matches!(self, Self::Call(error) if error.code() == "bad_request")
    }
}

impl From<CallError> for Problem {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}
