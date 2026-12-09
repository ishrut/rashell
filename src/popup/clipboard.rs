use raclettui::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::{Content, Ctx, Draw, Flow, scroll_offset};
use crate::ui::{self, Click};

#[derive(Default)]
pub struct Clipboard {
    filter: String,
    selected: usize,
    offset: usize,
    /// History entries matching the filter, as indices into the history.
    matches: Vec<usize>,
}

impl Clipboard {
    fn copy(&self, ctx: &Ctx, index: usize) -> Flow {
        let text = ctx.services.shared.lock().clipboard.get(index).cloned();
        if let Some(text) = text {
            ctx.services.clipboard.copy(text);
        }
        Flow::Close
    }
}

impl Content for Clipboard {
    type Action = usize;

    fn title(&self) -> String {
        "clipboard".into()
    }

    fn size(&self) -> (u16, u16) {
        (56, 18)
    }

    fn typing(&self) -> bool {
        !self.filter.is_empty()
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<usize>) {
        let theme = *d.theme;
        let history = &d.status.clipboard;
        let filter = self.filter.to_lowercase();
        self.matches = (0..history.len()).filter(|i| history[*i].to_lowercase().contains(&filter)).collect();
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));

        let prompt = Line::from(vec![d.colored("> ", theme.accent), d.text(self.filter.clone()), d.colored("▏", theme.accent)]);
        f.render_widget(Paragraph::new(prompt), Rect::new(area.x, area.y, area.width, 1));

        let list_h = area.height.saturating_sub(3) as usize;
        if self.matches.is_empty() {
            let text = if history.is_empty() { "the clipboard history is empty" } else { "no match" };
            f.render_widget(Paragraph::new(text).style(Style::new().fg(theme.dim)), Rect::new(area.x, area.y + 2, area.width, 1));
        }
        let first = scroll_offset(&mut self.offset, self.selected, list_h);
        for (row, (i, &index)) in self.matches.iter().enumerate().skip(first).take(list_h).enumerate() {
            let entry = history[index].split_whitespace().collect::<Vec<_>>().join(" ");
            let lines = history[index].lines().count();
            let extra = if lines > 1 { format!(" +{}", lines - 1) } else { String::new() };
            let width = (area.width as usize).saturating_sub(4 + extra.len());
            let spans = vec![
                d.dim(format!("{:>2} ", index + 1)),
                d.text(ui::ellipsize(&entry, width)),
                d.dim(extra),
            ];
            d.row(f, Rect::new(area.x, area.y + 2 + row as u16, area.width, 1), spans, index, i == self.selected);
        }

        let help = " type to filter · enter copy · del remove";
        f.render_widget(Paragraph::new(help).style(Style::new().fg(theme.dim)), Rect::new(area.x, area.bottom() - 1, area.width, 1));
    }

    fn key(&mut self, key: &KeyEvent, ctx: &Ctx) -> Flow {
        match &key.code {
            KeyCode::Esc => self.filter.clear(),
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected += 1,
            KeyCode::Enter => {
                if let Some(&index) = self.matches.get(self.selected) {
                    return self.copy(ctx, index);
                }
            }
            KeyCode::Delete => {
                if let Some(&index) = self.matches.get(self.selected) {
                    let history = &mut ctx.services.shared.lock().clipboard;
                    if index < history.len() {
                        history.remove(index);
                    }
                }
            }
            KeyCode::Backspace => {
                self.filter.pop();
            }
            KeyCode::Char(c) if !crate::ui::ctrl(key) => {
                self.filter.push(*c);
                self.selected = 0;
            }
            _ => {}
        }
        Flow::Continue
    }

    fn click(&mut self, index: usize, click: Click, ctx: &Ctx) -> Flow {
        match click {
            Click::Left => self.copy(ctx, index),
            _ => {
                let history = &mut ctx.services.shared.lock().clipboard;
                if index < history.len() {
                    history.remove(index);
                }
                Flow::Continue
            }
        }
    }

    fn scroll(&mut self, _: Option<usize>, steps: i32, _: &Ctx) {
        self.selected = (self.selected as i32 + steps).max(0) as usize;
    }
}
