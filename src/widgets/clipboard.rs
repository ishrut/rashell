//! The clipboard history. Click for the list: type to filter, Enter or a
//! click copies an entry again, Delete or a right click removes it.
//! In the launcher, `#` searches the history.

use crate::widgets::kit::api::clipboard::{Clipboard, ClipboardAction};
use crate::widgets::kit::launcher::{Item, Query, fuzzy};
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::{ellipsize, scroll_offset, scrollbar};

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "clipboard",
    surfaces: &["bar", "popup"],
    launcher: Some(LauncherMeta { prefix: Some("#"), global: None }),
    params: r#"

"#,
};

#[derive(Default)]
pub struct ClipboardWidget {
    filter: String,
    selected: usize,
    offset: usize,
    /// Entries matching the filter, in history order.
    matches: Vec<String>,
}

impl ClipboardWidget {
    fn refilter(&mut self, ctx: &Ctx<Self>) {
        let filter = self.filter.to_lowercase();
        self.matches = ctx.state::<Clipboard>().map(|c| c.history.iter().filter(|t| t.to_lowercase().contains(&filter)).cloned().collect()).unwrap_or_default();
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
    }

    fn copy(&mut self, ctx: &mut Ctx<Self>, index: usize) {
        if let Some(text) = self.matches.get(index).cloned() {
            ctx.act_or_log(ClipboardAction::Copy(text));
            let popups: Vec<_> = ctx.popups().map(|p| p.id).collect();
            popups.into_iter().for_each(|p| ctx.close_popup(p));
        }
    }

    fn remove(&mut self, ctx: &mut Ctx<Self>, index: usize) {
        if let Some(text) = self.matches.get(index).cloned() {
            ctx.act_or_log(ClipboardAction::Remove(text));
        }
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let icons = theme.icons();
        // the search field
        let field = Rect::new(0, 0, area.width, 1).intersection(area);
        buf.set_style(field, Style::new().bg(theme.surface));
        let typed = if self.filter.is_empty() { ui.dim("Search the history") } else { ui.text(self.filter.clone()) };
        let prompt = Line::from(vec![Span::styled(format!(" {}  ", icons.search), Style::new().fg(theme.accent)), typed, Span::styled("▏", Style::new().fg(theme.accent))]);
        buf.set_line(0, 0, &prompt, area.width);
        let list = Rect::new(0, 2, area.width, area.height.saturating_sub(4));
        if self.matches.is_empty() {
            let empty = ctx.state::<Clipboard>().is_none_or(|c| c.history.is_empty());
            ui.empty(buf, list, icons.clipboard, if empty { "The clipboard history is empty" } else { "No match" });
        }
        let list_h = list.height as usize;
        let first = scroll_offset(&mut self.offset, self.selected, list_h);
        let width = area.width.saturating_sub(u16::from(self.matches.len() > list_h));
        scrollbar(buf, Rect::new(width, list.y, 1, list.height), first, list_h, self.matches.len(), theme.accent, theme.border);
        for (row, (i, entry)) in self.matches.iter().enumerate().skip(first).take(list_h).enumerate() {
            let flat = entry.split_whitespace().collect::<Vec<_>>().join(" ");
            let lines = entry.lines().count();
            let (icon, detail) = if lines > 1 { (icons.lines, format!("{lines} lines")) } else { (icons.text, String::new()) };
            let icon = Span::styled(icon, Style::new().fg(theme.accent));
            ui.item(buf, Rect::new(0, list.y + row as u16, width, 1), icon, ui.text(flat), ui.dim(detail), i as u64, i == self.selected);
        }
        ui.hints(buf, area.bottom().saturating_sub(1), &[(icons.enter, "copy"), ("del", "remove"), ("esc", "close")]);
    }
}

impl RashellWidget for ClipboardWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Clipboard>();
        ClipboardWidget::default()
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) | Event::Theme => {
                self.refilter(ctx);
                Redraw::Yes
            }
            Event::SurfaceOpened(id) if popup(ctx, id) => {
                self.filter.clear();
                self.selected = 0;
                self.refilter(ctx);
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(i), button, .. } if popup(ctx, surface) => {
                match button {
                    Button::Left => self.copy(ctx, i as usize),
                    _ => self.remove(ctx, i as usize),
                }
                Redraw::Yes
            }
            Event::Scroll { surface, steps, .. } if popup(ctx, surface) => {
                self.selected = (self.selected as i32 + steps).max(0) as usize;
                Redraw::Yes
            }
            Event::Key { surface, key } => {
                match key.code {
                    // Esc clears the filter first
                    KeyCode::Esc if self.filter.is_empty() => ctx.close_popup(surface),
                    KeyCode::Esc => self.filter.clear(),
                    KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down => self.selected += 1,
                    KeyCode::Enter => self.copy(ctx, self.selected),
                    KeyCode::Delete => self.remove(ctx, self.selected),
                    KeyCode::Backspace => {
                        self.filter.pop();
                    }
                    KeyCode::Char(c) if !key.ctrl() => {
                        self.filter.push(c);
                        self.selected = 0;
                    }
                    _ => return Redraw::No,
                }
                self.refilter(ctx);
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let mut spec = PopupSpec::new(format!("{} Clipboard", ctx.theme().icons().clipboard), (56, 18));
                spec.esc_closes = false;
                ctx.toggle_popup(spec);
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        let label = format!(" {} ", ctx.theme().icons().clipboard);
        surface.extent(&[Span::raw(label)])
    }

    fn query(&mut self, ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        let Some(clipboard) = ctx.state::<Clipboard>() else { return Vec::new() };
        let count = clipboard.history.len() as i32;
        clipboard
            .history
            .iter()
            .enumerate()
            .filter_map(|(i, text)| {
                let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
                // newest first among equal matches
                let score = fuzzy(&query.text, &flat)? * 4 + count - i as i32;
                let lines = text.lines().count();
                let subtitle = if lines > 1 { format!("{lines} lines") } else { String::new() };
                Some(Item::new(i.to_string(), ellipsize(&flat, 80)).subtitle(subtitle).icon("📋").score(score).action("remove", "Remove from the history"))
            })
            .collect()
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, action: &str) {
        let Some(text) = item.parse::<usize>().ok().and_then(|i| ctx.state::<Clipboard>()?.history.get(i).cloned()) else { return };
        match action {
            "remove" => ctx.act_or_log(ClipboardAction::Remove(text)),
            _ => ctx.act_or_log(ClipboardAction::Copy(text)),
        }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.popup(ctx, buf, ui);
        } else {
            let theme = *ui.theme();
            ui.segment(buf, 0, 0, &[Span::styled(format!(" {} ", theme.icons().clipboard), Style::new().fg(theme.blue))], Some(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::messages::Input;
    use crate::widgets::kit::testing::{Harness, text};

    fn state() -> StateUpdate {
        StateUpdate::Clipboard(Clipboard { history: vec!["hello world".into(), "two\nlines".into(), "another".into()] })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<ClipboardWidget>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<ClipboardWidget>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn filters() {
        let mut h = Harness::<ClipboardWidget>::new("{}");
        h.state(state());
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (40, 10));
        assert!(text(&h.render(popup)).join("\n").contains("2 lines"));
        for c in "ano".chars() {
            h.input(popup, Input::Key(Key::new(KeyCode::Char(c))));
        }
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("another") && !shown.contains("hello"), "{shown}");
        h.nerd();
        h.input(popup, Input::Key(Key::new(KeyCode::Backspace)));
        h.input(popup, Input::Key(Key::new(KeyCode::Backspace)));
        h.input(popup, Input::Key(Key::new(KeyCode::Backspace)));
        let title = format!("{} Clipboard", h.ctx().theme().icons().clipboard);
        h.preview(popup, &title, "clipboard");
    }
}
