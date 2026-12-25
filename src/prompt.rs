//! Modal question with a row of buttons, for decisions that could lose work.
//!
//! Left/Right and Tab move between the buttons, Enter activates the focused
//! one, and the first letter of a button's label activates it directly. Esc
//! cancels. The surrounding [`crate::app::App`] runs the chosen action.

use crate::downloads::{RemoteDictionary, display_size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptAction {
    /// Save, then go on with the command that asked.
    Save,
    /// Go on without saving.
    Discard,
    Overwrite,
    Recover,
    DiscardRecovery,
    Download,
    Cancel,
}

pub struct PromptButton {
    pub label: &'static str,
    pub action: PromptAction,
}

const fn button(label: &'static str, action: PromptAction) -> PromptButton {
    PromptButton { label, action }
}

const UNSAVED_BUTTONS: &[PromptButton] = &[
    button("Save", PromptAction::Save),
    button("Discard", PromptAction::Discard),
    button("Cancel", PromptAction::Cancel),
];

const OVERWRITE_BUTTONS: &[PromptButton] = &[
    button("Overwrite", PromptAction::Overwrite),
    button("Cancel", PromptAction::Cancel),
];

const RECOVER_BUTTONS: &[PromptButton] = &[
    button("Recover", PromptAction::Recover),
    button("Discard", PromptAction::DiscardRecovery),
    button("Later", PromptAction::Cancel),
];

const DOWNLOAD_BUTTONS: &[PromptButton] = &[
    button("Download", PromptAction::Download),
    button("Cancel", PromptAction::Cancel),
];

pub struct PromptState {
    pub title: &'static str,
    pub message: String,
    pub buttons: &'static [PromptButton],
    focus: usize,
}

impl PromptState {
    /// Ask what to do with unsaved changes before a command, such as "quitting",
    /// that would lose them.
    pub fn unsaved(document: &str, command: &str) -> Self {
        Self {
            title: "Unsaved Changes",
            message: format!("Save changes to {document} before {command}?"),
            buttons: UNSAVED_BUTTONS,
            focus: 0,
        }
    }

    /// Ask before overwriting a file that another program has changed.
    pub fn overwrite(document: &str) -> Self {
        Self {
            title: "File Changed",
            message: format!("{document} was changed by another program. Overwrite it?"),
            buttons: OVERWRITE_BUTTONS,
            // Pressing Enter without looking must not lose anything.
            focus: 1,
        }
    }

    /// Ask what to do with the changes a previous session left behind.
    pub fn recover(document: &str) -> Self {
        Self {
            title: "Unsaved Changes Found",
            message: format!("Pure ended before {document} was saved. Recover the changes?"),
            buttons: RECOVER_BUTTONS,
            focus: 0,
        }
    }

    /// Ask before going online for a dictionary.
    pub fn download(dictionary: &RemoteDictionary) -> Self {
        Self {
            title: "Download Dictionary",
            message: format!(
                "Download {} from github.com/wooorm/dictionaries? Size: {}, license: {}",
                dictionary.name,
                display_size(dictionary.size()),
                dictionary.license
            ),
            buttons: DOWNLOAD_BUTTONS,
            focus: 0,
        }
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn move_focus(&mut self, delta: i32) {
        let len = self.buttons.len() as i32;
        self.focus = (self.focus as i32 + delta).rem_euclid(len) as usize;
    }

    pub fn focused_action(&self) -> PromptAction {
        self.buttons[self.focus].action
    }

    /// The action of the button whose label starts with `ch`.
    pub fn action_for_key(&self, ch: char) -> Option<PromptAction> {
        self.buttons
            .iter()
            .find(|button| button.label.starts_with(ch.to_ascii_uppercase()))
            .map(|button| button.action)
    }
}
