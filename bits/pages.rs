//! Page controls for long histories, keeping only the visible rows in the layout.

use mochi_core::command::{Action, Invocation};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

#[derive(Default)]
pub(crate) struct Page(usize);

impl Page {
    pub fn set(&mut self, index: usize) -> bool {
        std::mem::replace(&mut self.0, index) != index
    }

    pub fn select(&mut self, arg: Option<&str>) -> bool {
        arg.and_then(|s| s.parse().ok()).is_some_and(|index| self.set(index))
    }

    pub fn rows<'a, T>(&self, id: &str, items: &'a [T], size: usize) -> (&'a [T], Option<Node>) {
        let count = items.len().div_ceil(size);
        if count <= 1 {
            return (items, None);
        }
        let index = self.0.min(count - 1);
        let start = index * size;
        let end = (start + size).min(items.len());
        let action = |page: usize| Action::Command(Invocation::with_arg(format!("bit.{id}.page"), page.to_string()));
        let mut controls = Vec::with_capacity(3);
        if index > 0 {
            controls.push(Node::icon_button(glyph::CHEVRON_LEFT, "Previous page", action(index - 1)));
        }
        let range = format!("{}–{end} of {}", start + 1, items.len());
        controls.push(Node::text(range).size(TextSize::Caption).tone(Tone::Muted).into());
        if index + 1 < count {
            controls.push(Node::icon_button(glyph::CHEVRON_RIGHT, "Next page", action(index + 1)));
        }
        (&items[start..end], Some(Node::row(controls)))
    }
}
