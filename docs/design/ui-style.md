# UI style

One look for every popup, panel and the control center, decided in
December 2026. The helpers in `src/widgets/kit/ui.rs` draw each piece, so
widgets don't style these by hand.

## Pieces

- **Popup titles**: the widget's icon and a capitalized name in the
  border, accent and bold: `╭─ 󰐥 Power ───╮`. `PopupSpec::new` takes the
  whole title, e.g. `format!("{} Power", icons.power)`.
- **Section headings** (`Ui::heading`): an accent icon, the name in bold,
  a rule in the border color to the edge: ` 󰂯 Devices ─────────`.
- **List rows** (`Ui::item`): an icon column colored by meaning, the label,
  and a dim detail right-aligned. One highlight across the row: the
  pointer's while it is on the surface, the keyboard selection otherwise.
  The icon gets two cells, as Nerd Font glyphs draw wider than one.
- **Buttons** (`Ui::button`): chips with rounded ends in the Nerd set, an
  icon before the label where one fits. Filled with the accent when on.
- **Key hints** (`Ui::hints`): a footer of keys drawn as small chips on the
  surface color, their actions dim beside them: ` ⏎ connect  s scan`.
- **Empty states** (`Ui::empty`): a dim icon and a short sentence,
  centered.

## Colors

- Icons are accent by default.
- State: green for on or connected, yellow while busy, red for errors and
  for actions that can't be undone (shut down, forget, clear).
- Secondary text is `theme.dim`; nothing else is hardcoded.

## Icons

Every glyph comes from `Icons` (`src/widgets/kit/icons.rs`) in its three
sets, so `icons = "ascii"` and `"unicode"` keep working.
