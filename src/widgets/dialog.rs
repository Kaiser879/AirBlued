use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, Clear},
};

/// nmtui-style centered window: clears the area, draws a border + title and
/// returns the inner rectangle for content.
pub struct Dialog<'a> {
    title: &'a str,
    width: u16,
    height: u16,
}

impl<'a> Dialog<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            width: 60,
            height: 20,
        }
    }

    pub fn size(mut self, width: u16, height: u16) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    pub fn render(self, frame: &mut Frame, area: Rect) -> Rect {
        let area = centered(area, self.width, self.height);

        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .title(format!(" {} ", self.title))
            .title_style(Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD))
            .border_style(Style::new().fg(Color::Cyan));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    }
}

pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}
