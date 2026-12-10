//! The system tray: an icon per application item (StatusNotifierItem).
//! A click activates the item, a middle click its secondary action, a right
//! click (or a click on menu-only items) opens its menu, scrolling scrolls it.

use std::path::Path;

use crate::widgets::sdk::RequestId;
use crate::widgets::sdk::api::Reply;
use crate::widgets::sdk::api::tray::{MenuEntry, Tray, TrayAction, TrayIcon, TrayItem};
use crate::widgets::sdk::prelude::*;
use crate::widgets::sdk::ui::ellipsize;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "tray",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
hide_passive = true   # hide items that say they are idle
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    hide_passive: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { hide_passive: true }
    }
}

/// An entry of the open menu, flattened: (depth, entry).
type Row = (usize, MenuEntry);

pub struct TrayWidget {
    params: Params,
    /// The item whose menu is open, and its entries.
    menu: Option<(String, Vec<Row>)>,
    /// The menu being fetched, for which item.
    loading: Option<(RequestId, String)>,
    selected: usize,
}

fn flatten(entries: &[MenuEntry], depth: usize, out: &mut Vec<Row>) {
    for entry in entries {
        out.push((depth, entry.clone()));
        flatten(&entry.children, depth + 1, out);
    }
}

impl TrayWidget {
    fn items<'a>(&self, ctx: &'a Ctx<Self>) -> Vec<&'a TrayItem> {
        let Some(tray) = ctx.state::<Tray>() else { return Vec::new() };
        tray.items.iter().filter(|i| !(self.params.hide_passive && i.status == "Passive")).collect()
    }

    /// The image source of an item's icon.
    fn source(item: &TrayItem) -> Option<ImageSource> {
        match &item.icon {
            TrayIcon::Pixels { width, height, data } => Some(ImageSource::Rgba { width: *width, height: *height, data: data.clone() }),
            TrayIcon::Name { name, theme_path } => {
                // the item's own icon directory first
                let own = theme_path.as_ref().and_then(|dir| {
                    ["png", "svg"].iter().map(|ext| Path::new(dir).join(format!("{name}.{ext}"))).find(|p| p.is_file())
                });
                Some(match own {
                    Some(path) => ImageSource::File(path.to_string_lossy().into_owned()),
                    None => ImageSource::Icon(name.clone()),
                })
            }
            TrayIcon::None => None,
        }
    }

    fn load_icons(&self, ctx: &mut Ctx<Self>) {
        let sources: Vec<ImageSource> = self.items(ctx).into_iter().filter_map(Self::source).collect();
        for source in sources {
            ctx.load_image(source);
        }
    }

    fn open_menu(&mut self, ctx: &mut Ctx<Self>, item: &str) {
        let request = ctx.request(TrayAction::Menu(item.to_string()));
        self.loading = Some((request, item.to_string()));
    }

    fn click_entry(&mut self, ctx: &mut Ctx<Self>, index: usize) {
        let Some((item, rows)) = &self.menu else { return };
        let Some((_, entry)) = rows.get(index) else { return };
        if !entry.enabled || entry.separator || !entry.children.is_empty() {
            return;
        }
        ctx.act_or_log(TrayAction::MenuClick(item.clone(), entry.id));
        let popups: Vec<_> = ctx.popups().map(|p| p.id).collect();
        popups.into_iter().for_each(|p| ctx.close_popup(p));
        self.menu = None;
    }

    fn render_menu(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let Some((_, rows)) = &self.menu else { return };
        for (i, (depth, entry)) in rows.iter().enumerate() {
            let y = i as u16;
            if y >= buf.area.height {
                break;
            }
            let rect = Rect::new(0, y, buf.area.width, 1);
            if entry.separator {
                buf.set_stringn(0, y, "─".repeat(buf.area.width as usize), buf.area.width as usize, Style::new().fg(theme.border));
                continue;
            }
            let mark = match entry.toggle {
                Some(true) => "▣ ",
                Some(false) => "□ ",
                None => "",
            };
            let arrow = if entry.children.is_empty() { "" } else { " ›" };
            let style = if entry.enabled { theme.text() } else { theme.dimmed() };
            let text = format!("{}{mark}{}{arrow}", "  ".repeat(*depth + 1), entry.label);
            let line = Line::from(Span::styled(ellipsize(&text, buf.area.width as usize), style));
            ui.row(buf, rect, line, i as u64, i == self.selected);
        }
    }
}

impl RashellWidget for TrayWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Tray>();
        TrayWidget { params: ctx.params().unwrap_or_default(), menu: None, loading: None, selected: 0 }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        let item_at = |this: &Self, ctx: &Ctx<Self>, hit: Option<u64>| hit.and_then(|h| this.items(ctx).get(h as usize).map(|i| (*i).clone()));
        match event {
            Event::State(_) => {
                self.load_icons(ctx);
                Redraw::Yes
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Theme | Event::ImageLoaded { .. } => Redraw::Yes,
            Event::Reply { request, result } if self.loading.as_ref().is_some_and(|(r, _)| *r == request) => {
                let (_, item) = self.loading.take().unwrap_or_else(|| (request, String::new()));
                if let Ok(Reply::Menu(entries)) = result {
                    let mut rows = Vec::new();
                    flatten(&entries, 0, &mut rows);
                    if !rows.is_empty() {
                        let height = (rows.len() as u16).min(30);
                        let width = rows.iter().map(|(d, e)| e.label.chars().count() + d * 2 + 6).max().unwrap_or(20).clamp(20, 60) as u16;
                        self.menu = Some((item, rows));
                        self.selected = 0;
                        let open: Vec<_> = ctx.popups().map(|p| p.id).collect();
                        open.into_iter().for_each(|p| ctx.close_popup(p));
                        ctx.open_popup(PopupSpec::new("menu", (width, height)));
                    }
                }
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(i), .. } if popup(ctx, surface) => {
                self.click_entry(ctx, i as usize);
                Redraw::Yes
            }
            Event::Key { key, .. } => {
                let len = self.menu.as_ref().map_or(0, |(_, rows)| rows.len());
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(len.saturating_sub(1)),
                    KeyCode::Enter => self.click_entry(ctx, self.selected),
                    _ => return Redraw::No,
                }
                Redraw::Yes
            }
            Event::SurfaceClosed(_) if ctx.popups().next().is_none() => {
                self.menu = None;
                Redraw::No
            }
            Event::Click { hit, button, .. } => {
                let Some(item) = item_at(self, ctx, hit) else { return Redraw::No };
                match button {
                    Button::Left if !item.menu_only => ctx.act_or_log(TrayAction::Activate(item.id)),
                    Button::Middle => ctx.act_or_log(TrayAction::SecondaryActivate(item.id)),
                    _ if item.has_menu => self.open_menu(ctx, &item.id),
                    _ => ctx.act_or_log(TrayAction::Activate(item.id)),
                }
                Redraw::No
            }
            Event::Scroll { hit, steps, .. } => {
                if let Some(item) = item_at(self, ctx, hit) {
                    ctx.act_or_log(TrayAction::Scroll(item.id, -steps));
                }
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        let count = self.items(ctx).len() as u16;
        if count == 0 {
            return (0, 0);
        }
        // three cells per icon: a space and a two cell icon
        if surface.is_vertical() { (surface.max.0, count.min(surface.max.1)) } else { ((count * 3 + 1).min(surface.max.0), 1.min(surface.max.1)) }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.render_menu(buf, ui);
            return;
        }
        let theme = *ui.theme();
        let area = buf.area;
        for (i, item) in self.items(ctx).into_iter().enumerate() {
            let rect = if surface.is_vertical() {
                Rect::new(area.width.saturating_sub(2) / 2, i as u16, 2, 1)
            } else {
                Rect::new(1 + i as u16 * 3, 0, 2, 1)
            }
            .intersection(area);
            if rect.is_empty() {
                continue;
            }
            let ready = Self::source(item).and_then(|s| ctx.images_for_source(&s)).filter(|id| ctx.image_ready(*id) == Some(true));
            match ready {
                Some(id) => ui.image(buf, rect, id),
                None => {
                    let name = if item.title.is_empty() { &item.app } else { &item.title };
                    let letter = name.chars().next().unwrap_or('?').to_uppercase().to_string();
                    let color = if item.status == "NeedsAttention" { theme.red } else { theme.accent };
                    buf.set_stringn(rect.x, rect.y, letter, rect.width as usize, Style::new().fg(color));
                }
            }
            if ui.hovered(rect) {
                buf.set_style(rect, theme.hover());
            }
            ui.hit(rect, i as u64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::api::StateUpdate;
    use crate::widgets::sdk::testing::{Harness, text};

    fn state() -> StateUpdate {
        let item = |id: &str, title: &str, status: &str| TrayItem {
            id: id.into(),
            app: id.into(),
            title: title.into(),
            tooltip: String::new(),
            status: status.into(),
            icon: TrayIcon::None,
            has_menu: true,
            menu_only: false,
        };
        StateUpdate::Tray(Tray { items: vec![item(":1.2/a", "steam", "Active"), item(":1.3/b", "idle", "Passive"), item(":1.4/c", "nm", "NeedsAttention")] })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<TrayWidget>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<TrayWidget>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn icons_and_passive_items() {
        let mut h = Harness::<TrayWidget>::new("{}");
        h.state(state());
        assert_eq!(text(&h.render_bar((40, 1))), [" S  N  "]);
        let mut h = Harness::<TrayWidget>::new(r#"{"hide_passive":false}"#);
        h.state(state());
        assert_eq!(h.render_bar((40, 1)).area.width, 10);
    }

    #[test]
    fn menus_flatten() {
        let entry = |id, label: &str, children| MenuEntry { id, label: label.into(), enabled: true, separator: false, toggle: None, children };
        let mut rows = Vec::new();
        flatten(&[entry(1, "a", vec![entry(2, "b", vec![])]), entry(3, "c", vec![])], 0, &mut rows);
        assert_eq!(rows.iter().map(|(d, e)| (*d, e.id)).collect::<Vec<_>>(), [(0, 1), (1, 2), (0, 3)]);
    }
}
