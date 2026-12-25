//! Modal list to pick from, such as the places in the document to jump to. Typing narrows it down,
//! Up/Down select an entry, and Enter picks it.

use rutle::DocumentPosition;

/// What an item stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum PickerTarget {
    Position(DocumentPosition),
    /// The language of the document.
    Language(String),
    /// The language of a dictionary that has to be downloaded first.
    Download(String),
}

pub struct PickerItem {
    pub label: String,
    pub target: PickerTarget,
}

pub struct PickerState {
    pub title: &'static str,
    /// What the keys do.
    pub hint: &'static str,
    items: Vec<PickerItem>,
    filter: String,
    /// Index into the items that match the filter.
    selected: usize,
}

impl PickerState {
    pub fn new(title: &'static str, items: Vec<PickerItem>) -> Self {
        Self {
            title,
            hint: "Enter: go there   Esc: cancel",
            items,
            filter: String::new(),
            selected: 0,
        }
    }

    /// Starts with the given item instead of the first one.
    pub fn with_selected(mut self, index: usize) -> Self {
        self.selected = index;
        self
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The items that contain all the words of the filter.
    pub fn matches(&self) -> Vec<&PickerItem> {
        let filter = self.filter.to_lowercase();
        let words: Vec<&str> = filter.split_whitespace().collect();
        self.items
            .iter()
            .filter(|item| {
                let label = item.label.to_lowercase();
                words.iter().all(|word| label.contains(word))
            })
            .collect()
    }

    pub fn selected_target(&self) -> Option<PickerTarget> {
        let matches = self.matches();
        matches.get(self.selected).map(|item| item.target.clone())
    }

    /// Move the selection, stopping at both ends.
    pub fn move_selection(&mut self, delta: i32) {
        let last = self.matches().len().saturating_sub(1);
        self.selected = self
            .selected
            .saturating_add_signed(delta as isize)
            .min(last);
    }

    pub fn insert_str(&mut self, text: &str) {
        self.filter.extend(text.chars().filter(|c| !c.is_control()));
        self.selected = 0;
    }

    pub fn backspace(&mut self) {
        self.filter.pop();
        self.selected = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_narrows_the_list_down() {
        let items = ["Alpha one", "Beta one", "Beta two"].map(|label| PickerItem {
            label: label.to_string(),
            target: PickerTarget::Position(DocumentPosition::new(label.len(), 0)),
        });
        let mut picker = PickerState::new("Test", items.into());
        picker.move_selection(5);
        assert_eq!(picker.selected(), 2);
        picker.insert_str("one be");
        let labels: Vec<_> = picker.matches().iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Beta one"]);
        assert_eq!(picker.selected(), 0);
        picker.insert_str("x");
        assert!(picker.selected_target().is_none());
    }
}
