//! State of the modal spell-check dialog (F7): the misspelling under review,
//! the suggested corrections, and the editable replacement.
//!
//! The dialog walks the document, one misspelling at a time, starting at the cursor and
//! going on from the top at the end, see [`SpellPass`]. It holds
//! no dictionary and performs no edits: [`crate::app::App`] scans the document,
//! hands each misspelling here via [`SpellDialogState::new`] /
//! [`SpellDialogState::show`], and applies whatever the user picks. The running
//! tally survives those hand-offs so the closing status line can report what
//! the pass did.
//!
//! Tab / Shift-Tab move focus between the replacement field and the buttons,
//! Up / Down pick a suggestion (filling the field with it), and the app owns the
//! accelerators: Enter and Ctrl+R replace, Ctrl+N and Ctrl+P go to the next and
//! the previous misspelling, Ctrl+Z undoes, Esc closes.

use crate::find::TextField;
use crate::spell::{ContextWindow, Misspelling, Place};

/// A focusable element of the dialog: the replacement field, or one of the
/// buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpellControl {
    /// The editable replacement ("Change to").
    ChangeTo,
    Replace,
    ReplaceAll,
    Add,
    Ignore,
    IgnoreAll,
    Close,
}

impl SpellControl {
    /// Whether this element is a button (rather than the text field).
    pub fn is_button(self) -> bool {
        !matches!(self, SpellControl::ChangeTo)
    }
}

/// Tab order: the replacement field, then the buttons as they're laid out —
/// left to right, top row before bottom.
const FOCUS_ORDER: [SpellControl; 7] = [
    SpellControl::ChangeTo,
    SpellControl::Replace,
    SpellControl::ReplaceAll,
    SpellControl::Add,
    SpellControl::Ignore,
    SpellControl::IgnoreAll,
    SpellControl::Close,
];

/// What a spell-check pass has done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpellTally {
    pub replaced: usize,
    pub ignored: usize,
    pub added: usize,
}

impl SpellTally {
    pub fn is_empty(self) -> bool {
        self.replaced == 0 && self.ignored == 0 && self.added == 0
    }

    /// The tally as status-bar text: `2 replaced, 1 ignored`.
    pub fn summary(self) -> String {
        let mut parts = Vec::new();
        if self.replaced > 0 {
            parts.push(format!("{} replaced", self.replaced));
        }
        if self.ignored > 0 {
            parts.push(format!("{} ignored", self.ignored));
        }
        if self.added > 0 {
            parts.push(format!("{} added to dictionary", self.added));
        }
        parts.join(", ")
    }
}

/// Which part of the document is left to check.
#[derive(Clone, Debug)]
pub struct SpellPass {
    /// Where the cursor was.
    origin: Place,
    /// Where the pass starts, and where it ends after going on from the top. This is
    /// in front of the origin after going back from there.
    start: Place,
    /// Everything up to here has been reviewed.
    reviewed: Place,
    /// Whether it went on from the top.
    wrapped: bool,
    /// The end of the selection, if only that is checked.
    end: Option<Place>,
    /// The words that were left as they are, but only this once.
    ignored: Vec<Place>,
}

impl SpellPass {
    /// A pass from `start` to `end`, or over the whole document without one.
    pub fn new(start: Place, end: Option<Place>) -> Self {
        Self {
            origin: start.clone(),
            reviewed: start.clone(),
            start,
            wrapped: false,
            end,
            ignored: Vec::new(),
        }
    }

    pub fn is_selection(&self) -> bool {
        self.end.is_some()
    }

    /// Where the cursor was, or the start of the selection.
    pub fn origin(&self) -> &Place {
        &self.origin
    }

    pub fn end(&self) -> Option<&Place> {
        self.end.as_ref()
    }

    /// Those of all misspellings that are left, in the order to review them.
    pub fn pending(&self, all: Vec<Misspelling>) -> Vec<Misspelling> {
        let (before, mut pending): (Vec<_>, Vec<_>) =
            all.into_iter().partition(|word| word.place() < self.start);
        if let Some(end) = &self.end {
            pending.retain(|word| word.end_place() <= *end);
        } else if self.wrapped {
            pending = before;
        } else {
            pending.extend(before);
        }
        // What is in front of the start is still to come unless this wrapped.
        pending.retain(|word| {
            word.place() >= self.reviewed || (!self.wrapped && word.place() < self.start)
        });
        pending
    }

    /// Go on behind this word.
    pub fn review(&mut self, word: &Misspelling) {
        self.wrapped |= word.place() < self.start;
        self.reviewed = word.end_place();
    }

    /// Go on behind this word, and leave it as it is.
    pub fn ignore(&mut self, word: &Misspelling) {
        self.review(word);
        self.ignored.push(word.place());
    }

    /// Go back from `current` to the misspelling in front of it, out of all there are.
    /// Returns `false` if it is the first one.
    pub fn go_back(&mut self, current: &Misspelling, all: &[Misspelling]) -> bool {
        let current = current.place();
        let is_wrapped = current < self.start;
        let places = all.iter().map(Misspelling::place);
        let previous = places.filter(|place| *place < current).max();
        let previous = match previous {
            Some(previous) if is_wrapped || previous >= self.start => previous,
            // Nobody has seen the words in front of the start yet, so start there instead.
            Some(previous) if self.end.is_none() => {
                self.start = previous.clone();
                previous
            }
            // From the top back to the end of the document.
            None if is_wrapped => {
                let last = all.iter().map(Misspelling::place).max();
                match last.filter(|last| *last >= self.start) {
                    Some(last) => last,
                    None => return false,
                }
            }
            _ => return false,
        };
        self.wrapped = previous < self.start;
        self.reviewed = previous;
        true
    }

    /// Call when a word was replaced with one of this length. If there are several, begin
    /// with the last one.
    pub fn shift(&mut self, word: &Misspelling, length: usize) {
        let places = [&mut self.origin, &mut self.start, &mut self.reviewed];
        let places = places.into_iter().chain(&mut self.end);
        for place in places.chain(&mut self.ignored) {
            let shares_text = word.shares_text_with(place);
            let offset = &mut place.1.2;
            if shares_text && *offset >= word.end {
                *offset = *offset - (word.end - word.start) + length;
            }
        }
    }
}

/// How to take back a decision.
#[derive(Clone, Debug)]
pub enum SpellUndo {
    /// Nothing but where the pass is.
    Move,
    /// Undo the last edit of the document.
    Replace,
    /// Report this word again.
    IgnoreAll(String),
    /// Remove this word from the dictionary.
    Add(String),
}

pub struct SpellDialogState {
    /// The misspelling under review.
    current: Misspelling,
    /// Excerpt of the paragraph around it, for the context line.
    context: ContextWindow,
    /// Misspellings left to review, including the current one.
    remaining: usize,
    suggestions: Vec<String>,
    /// Index into `suggestions`, or `None` when there are none.
    selected: Option<usize>,
    /// The text "Replace" will insert; seeded from the selected suggestion and
    /// editable, so a word the dictionary can't guess can still be fixed here.
    pub replacement: TextField,
    focus: SpellControl,
    tally: SpellTally,
    pub pass: SpellPass,
    /// The decisions so far, with what it was like before each of them.
    history: Vec<(SpellUndo, SpellPass, SpellTally)>,
}

impl SpellDialogState {
    /// Open the dialog on `current`, the first of `remaining` misspellings.
    pub fn new(
        current: Misspelling,
        context: ContextWindow,
        suggestions: Vec<String>,
        remaining: usize,
        pass: SpellPass,
    ) -> Self {
        let mut dialog = Self {
            current,
            context,
            remaining,
            suggestions,
            selected: None,
            replacement: TextField::default(),
            focus: SpellControl::ChangeTo,
            tally: SpellTally::default(),
            pass,
            history: Vec::new(),
        };
        dialog.seed_replacement();
        dialog
    }

    /// Move on to the next misspelling, keeping the tally and the focus.
    pub fn show(
        &mut self,
        current: Misspelling,
        context: ContextWindow,
        suggestions: Vec<String>,
        remaining: usize,
    ) {
        self.current = current;
        self.context = context;
        self.suggestions = suggestions;
        self.remaining = remaining;
        self.seed_replacement();
    }

    /// Preselect the best suggestion and put it in the replacement field. With
    /// no suggestions the field starts on the misspelled word itself, so it can
    /// be edited into shape.
    fn seed_replacement(&mut self) {
        self.selected = if self.suggestions.is_empty() {
            None
        } else {
            Some(0)
        };
        let first = self.suggestions.first();
        self.replacement = TextField::new(first.unwrap_or(&self.current.word).clone());
    }

    pub fn current(&self) -> &Misspelling {
        &self.current
    }

    pub fn context(&self) -> &ContextWindow {
        &self.context
    }

    pub fn remaining(&self) -> usize {
        self.remaining
    }

    pub fn suggestions(&self) -> &[String] {
        &self.suggestions
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn focus(&self) -> SpellControl {
        self.focus
    }

    pub fn tally(&self) -> SpellTally {
        self.tally
    }

    /// Whether "Replace" can do anything: an empty replacement, or one equal to
    /// the misspelled word, is a no-op.
    pub fn can_replace(&self) -> bool {
        let replacement = self.replacement.text().trim();
        !replacement.is_empty() && replacement != self.current.word
    }

    pub fn count_replaced(&mut self, words: usize) {
        self.tally.replaced += words;
    }

    pub fn count_ignored(&mut self, words: usize) {
        self.tally.ignored += words;
    }

    pub fn count_added(&mut self) {
        self.tally.added += 1;
    }

    /// Go on behind the current word.
    pub fn ignore(&mut self) {
        self.remember(SpellUndo::Move);
        self.pass.ignore(&self.current);
        self.tally.ignored += 1;
    }

    /// Go back to the previous one of all misspellings. If it was ignored, that no longer
    /// counts. Returns `false` if there is none.
    pub fn go_back(&mut self, all: &[Misspelling]) -> bool {
        let mut pass = self.pass.clone();
        if !pass.go_back(&self.current, all) {
            return false;
        }
        self.remember(SpellUndo::Move);
        let count = pass.ignored.len();
        let reviewed = pass.reviewed.clone();
        pass.ignored.retain(|place| *place != reviewed);
        self.tally.ignored -= count - pass.ignored.len();
        self.pass = pass;
        true
    }

    /// Remember what it is like before a decision.
    pub fn remember(&mut self, undo: SpellUndo) {
        self.history.push((undo, self.pass.clone(), self.tally));
    }

    /// Go back to before the last decision. The caller has to take back what it did.
    pub fn undo(&mut self) -> Option<SpellUndo> {
        let (undo, pass, tally) = self.history.pop()?;
        self.pass = pass;
        self.tally = tally;
        Some(undo)
    }

    pub fn set_focus(&mut self, control: SpellControl) {
        self.focus = control;
    }

    pub fn focus_next(&mut self) {
        self.move_focus(1);
    }

    pub fn focus_prev(&mut self) {
        self.move_focus(-1);
    }

    fn move_focus(&mut self, delta: i32) {
        let len = FOCUS_ORDER.len() as i32;
        let current = FOCUS_ORDER
            .iter()
            .position(|control| *control == self.focus)
            .unwrap_or(0) as i32;
        let next = (current + delta).rem_euclid(len) as usize;
        self.focus = FOCUS_ORDER[next];
    }

    /// Move the suggestion selection by `delta`, filling the replacement field
    /// with the newly selected word. Stops at either end rather than wrapping,
    /// so holding a cursor key doesn't cycle.
    pub fn select_suggestion(&mut self, delta: i32) {
        if self.suggestions.is_empty() {
            return;
        }
        let last = self.suggestions.len() as i32 - 1;
        let current = self.selected.unwrap_or(0) as i32;
        self.pick_suggestion((current + delta).clamp(0, last) as usize);
    }

    /// Fill the replacement field with this suggestion.
    pub fn pick_suggestion(&mut self, index: usize) {
        if let Some(suggestion) = self.suggestions.get(index) {
            self.replacement = TextField::new(suggestion.clone());
            self.selected = Some(index);
        }
    }

    /// Edit the replacement, if it has the focus.
    pub fn edit(&mut self, edit: impl FnOnce(&mut TextField)) {
        if self.focus != SpellControl::ChangeTo {
            return;
        }
        let before = self.replacement.text().to_string();
        edit(&mut self.replacement);
        if self.replacement.text() != before {
            // Now it is the user's own correction, no longer a suggestion.
            self.selected = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use rutle::tree_path::TreePath;

    use super::*;
    use crate::spell::context_window;

    fn misspelling(word: &str) -> Misspelling {
        Misspelling {
            footnote: None,
            path: TreePath::root(0),
            cell: None,
            block_index: 0,
            start: 0,
            end: word.len(),
            word: word.to_string(),
        }
    }

    fn dialog(word: &str, suggestions: &[&str]) -> SpellDialogState {
        let current = misspelling(word);
        let context = context_window(word, 0, word.len(), 40);
        SpellDialogState::new(
            current,
            context,
            suggestions.iter().map(|s| s.to_string()).collect(),
            1,
            SpellPass::new(misspelling(word).place(), None),
        )
    }

    #[test]
    fn the_best_suggestion_seeds_the_replacement() {
        let dialog = dialog("packk", &["pack", "packs", "peck"]);
        assert_eq!(dialog.selected(), Some(0));
        assert_eq!(dialog.replacement.text(), "pack");
        assert!(dialog.can_replace());
        assert_eq!(dialog.focus(), SpellControl::ChangeTo);
    }

    #[test]
    fn without_suggestions_the_field_holds_the_word_itself() {
        let dialog = dialog("qwrtzp", &[]);
        assert_eq!(dialog.selected(), None);
        assert_eq!(dialog.replacement.text(), "qwrtzp");
        // Replacing a word with itself is a no-op, so the button stays inert
        // until the field is edited.
        assert!(!dialog.can_replace());
    }

    #[test]
    fn cursor_keys_pick_a_suggestion_and_stop_at_the_ends() {
        let mut dialog = dialog("packk", &["pack", "packs", "peck"]);
        dialog.select_suggestion(1);
        assert_eq!(dialog.selected(), Some(1));
        assert_eq!(dialog.replacement.text(), "packs");
        dialog.select_suggestion(1);
        dialog.select_suggestion(1);
        assert_eq!(
            dialog.selected(),
            Some(2),
            "selection stops at the last one"
        );
        dialog.select_suggestion(-9);
        assert_eq!(dialog.selected(), Some(0), "and at the first");
        assert_eq!(dialog.replacement.text(), "pack");
    }

    #[test]
    fn typing_edits_the_replacement_and_drops_the_suggestion() {
        let mut dialog = dialog("packk", &["pack", "packs"]);
        dialog.edit(TextField::backspace);
        dialog.edit(TextField::move_left);
        dialog.edit(TextField::move_end);
        dialog.edit(|field| field.insert_str("t"));
        assert_eq!(dialog.replacement.text(), "pact");
        assert_eq!(dialog.selected(), None, "the correction is now the user's");
    }

    #[test]
    fn focus_cycles_through_the_field_and_the_buttons() {
        let mut dialog = dialog("packk", &["pack"]);
        for expected in FOCUS_ORDER
            .iter()
            .skip(1)
            .chain([SpellControl::ChangeTo].iter())
        {
            dialog.focus_next();
            assert_eq!(dialog.focus(), *expected);
        }
        dialog.focus_prev();
        assert_eq!(dialog.focus(), SpellControl::Close);
        assert!(dialog.focus().is_button());
    }

    #[test]
    fn typing_is_ignored_while_a_button_has_focus() {
        let mut dialog = dialog("packk", &["pack"]);
        dialog.focus_next();
        assert_eq!(dialog.focus(), SpellControl::Replace);
        dialog.edit(|field| field.insert_str("x"));
        dialog.edit(TextField::backspace);
        assert_eq!(dialog.replacement.text(), "pack");
    }

    #[test]
    fn showing_the_next_word_keeps_the_tally() {
        let mut dialog = dialog("packk", &["pack"]);
        dialog.count_replaced(1);
        dialog.count_ignored(1);
        let next = misspelling("essentails");
        dialog.show(
            next,
            context_window("essentails", 0, 10, 40),
            vec!["essentials".to_string()],
            1,
        );
        assert_eq!(dialog.current().word, "essentails");
        assert_eq!(dialog.replacement.text(), "essentials");
        assert_eq!(
            dialog.tally(),
            SpellTally {
                replaced: 1,
                ignored: 1,
                added: 0
            }
        );
        assert_eq!(dialog.tally().summary(), "1 replaced, 1 ignored");
    }

    fn word_at(paragraph: usize, start: usize) -> Misspelling {
        Misspelling {
            path: TreePath::root(paragraph),
            start,
            end: start + 3,
            ..misspelling("abc")
        }
    }

    fn starts(words: &[Misspelling]) -> Vec<usize> {
        words.iter().map(|word| word.start).collect()
    }

    #[test]
    fn a_pass_goes_on_from_the_top() {
        let all = || vec![word_at(0, 0), word_at(0, 10), word_at(0, 20)];
        let mut pass = SpellPass::new(word_at(0, 10).place(), None);
        for expected in [&[10, 20, 0][..], &[20, 0], &[0], &[]] {
            let pending = pass.pending(all());
            assert_eq!(starts(&pending), expected);
            if let Some(next) = pending.first() {
                pass.review(next);
            }
        }
    }

    #[test]
    fn a_pass_keeps_its_start_when_words_in_front_of_it_change() {
        let mut pass = SpellPass::new(word_at(0, 10).place(), None);
        pass.review(&word_at(0, 10));
        pass.review(&word_at(0, 0));
        pass.shift(&word_at(0, 0), 8);
        // This has been reviewed already, and is where the pass ends.
        assert!(pass.pending(vec![word_at(0, 15)]).is_empty());
        assert_eq!(starts(&pass.pending(vec![word_at(0, 9)])), [9]);
    }

    #[test]
    fn going_back_reaches_all_words_and_none_is_skipped_afterwards() {
        let all = || vec![word_at(0, 0), word_at(0, 10), word_at(0, 20)];
        let mut pass = SpellPass::new(word_at(0, 10).place(), None);
        let current = |pass: &SpellPass| pass.pending(all()).first().cloned();
        let go_back = |pass: &mut SpellPass| {
            let word = current(pass).unwrap();
            pass.go_back(&word, &all())
        };
        assert!(go_back(&mut pass));
        assert_eq!(starts(&pass.pending(all())), [0, 10, 20]);
        assert!(!go_back(&mut pass), "this is the first one");
        assert_eq!(starts(&pass.pending(all())), [0, 10, 20]);
        assert_eq!(*pass.origin(), word_at(0, 10).place());

        // From the top back to the end.
        let mut pass = SpellPass::new(word_at(0, 10).place(), None);
        pass.review(&word_at(0, 10));
        pass.review(&word_at(0, 20));
        assert_eq!(starts(&pass.pending(all())), [0]);
        assert!(go_back(&mut pass));
        assert_eq!(starts(&pass.pending(all())), [20, 0]);
    }

    #[test]
    fn going_back_stays_in_the_selection() {
        let all = vec![word_at(0, 0), word_at(0, 10), word_at(0, 20)];
        let end = word_at(0, 20).end_place();
        let mut pass = SpellPass::new(word_at(0, 5).place(), Some(end));
        assert!(!pass.go_back(&word_at(0, 10), &all));
        pass.review(&word_at(0, 10));
        assert!(pass.go_back(&word_at(0, 20), &all));
        assert_eq!(starts(&pass.pending(all)), [10, 20]);
    }

    #[test]
    fn a_pass_stays_in_the_selection() {
        let all = vec![word_at(0, 0), word_at(0, 10), word_at(0, 20)];
        let end = word_at(0, 10).end_place();
        let pass = SpellPass::new(word_at(0, 5).place(), Some(end));
        assert_eq!(starts(&pass.pending(all)), [10]);
    }
}
