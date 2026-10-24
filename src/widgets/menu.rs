use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState, StatefulWidget, Widget},
};

/// Selectable list with a highlighted row, matching nmtui's menu behavior.
pub struct Menu<'a> {
    items: &'a [String],
    selected: usize,
}

impl<'a> Menu<'a> {
    pub fn new(items: &'a [String], selected: usize) -> Self {
        Self { items, selected }
    }
}

impl Widget for Menu<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let items: Vec<ListItem> = self
            .items
            .iter()
            .map(|item| ListItem::new(Line::from(Span::raw(item.clone()))))
            .collect();

        let list = List::new(items)
            .style(Style::new().fg(Color::White))
            .highlight_style(
                Style::new()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("> ");

        let mut state = ListState::default();
        if !self.items.is_empty() {
            state.select(Some(self.selected.min(self.items.len() - 1)));
        }

        StatefulWidget::render(list, area, buf, &mut state);
    }
}
