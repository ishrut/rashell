//! Launcher provider: a calculator. Type an expression (`=` forces it):
//! `+ - * / % ^`, parentheses, `sqrt sin cos tan ln log abs round floor
//! ceil`, `pi` and `e`. Enter copies the result.

use crate::widgets::kit::api::ClipboardAction;
use crate::widgets::kit::launcher::{Item, Query};
use crate::widgets::kit::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "calc",
    surfaces: &[],
    launcher: Some(LauncherMeta { prefix: Some("="), global: Some(true) }),
    params: r#"

"#,
};

/// A recursive descent parser over the expression's characters.
struct Parser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.chars.peek().is_some_and(|c| c.is_whitespace()) {
            self.chars.next();
        }
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip();
        if self.chars.peek() == Some(&c) {
            self.chars.next();
            true
        } else {
            false
        }
    }

    // expr := term (('+' | '-') term)*
    fn expr(&mut self) -> Option<f64> {
        let mut value = self.term()?;
        loop {
            if self.eat('+') {
                value += self.term()?;
            } else if self.eat('-') {
                value -= self.term()?;
            } else {
                return Some(value);
            }
        }
    }

    // term := unary (('*' | '/' | '%') unary)*
    fn term(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        loop {
            if self.eat('*') || self.eat('×') {
                value *= self.unary()?;
            } else if self.eat('/') || self.eat('÷') {
                value /= self.unary()?;
            } else if self.eat('%') {
                value %= self.unary()?;
            } else {
                return Some(value);
            }
        }
    }

    // unary := ('-' | '+') unary | power      (so -2^2 is -(2^2))
    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.unary()?);
        }
        if self.eat('+') {
            return self.unary();
        }
        self.power()
    }

    // power := atom ('^' unary)?             (right associative)
    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if self.eat('^') { Some(base.powf(self.unary()?)) } else { Some(base) }
    }

    fn atom(&mut self) -> Option<f64> {
        self.skip();
        if self.eat('(') {
            let value = self.expr()?;
            return self.eat(')').then_some(value);
        }
        let c = *self.chars.peek()?;
        if c.is_ascii_digit() || c == '.' {
            let mut number = String::new();
            while let Some(&c) = self.chars.peek().filter(|c| c.is_ascii_digit() || **c == '.' || **c == '_') {
                if c != '_' {
                    number.push(c);
                }
                self.chars.next();
            }
            return number.parse().ok();
        }
        if c.is_alphabetic() {
            let mut name = String::new();
            while let Some(&c) = self.chars.peek().filter(|c| c.is_alphanumeric()) {
                name.push(c);
                self.chars.next();
            }
            return match name.as_str() {
                "pi" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                function => {
                    let arg = self.atom()?;
                    Some(match function {
                        "sqrt" => arg.sqrt(),
                        "sin" => arg.sin(),
                        "cos" => arg.cos(),
                        "tan" => arg.tan(),
                        "ln" => arg.ln(),
                        "log" => arg.log10(),
                        "abs" => arg.abs(),
                        "round" => arg.round(),
                        "floor" => arg.floor(),
                        "ceil" => arg.ceil(),
                        _ => return None,
                    })
                }
            };
        }
        None
    }
}

/// Evaluates an expression, `None` when it isn't one.
fn eval(text: &str) -> Option<f64> {
    let mut parser = Parser { chars: text.chars().peekable() };
    let value = parser.expr()?;
    parser.skip();
    (parser.chars.peek().is_none() && value.is_finite()).then_some(value)
}

/// A result without float noise: `0.30000000000000004` shows as `0.3`.
fn format(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    let text = format!("{value:.12}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Whether the text looks like it is meant as arithmetic, not an app name.
fn looks_like_math(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit()) && text.chars().any(|c| "+-*/%^()×÷".contains(c) || c.is_ascii_digit())
}

pub struct Calc;

impl RashellWidget for Calc {
    type Message = ();

    fn new(_ctx: &mut Ctx<Self>) -> Self {
        Calc
    }

    fn update(&mut self, _ctx: &mut Ctx<Self>, _event: Event<()>) -> Redraw {
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo) -> (u16, u16) {
        (0, 0)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}

    fn query(&mut self, _ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        let text = query.text.trim();
        if !looks_like_math(text) {
            return Vec::new();
        }
        match eval(text) {
            Some(value) => {
                let result = format(value);
                // above app matches: a calculation is what was typed
                vec![Item::new(result.clone(), format!("= {result}")).subtitle(format!("{text} · enter to copy")).icon("=").score(1000)]
            }
            None => Vec::new(),
        }
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        ctx.act_or_log(ClipboardAction::Copy(item.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::testing::Harness;

    #[test]
    fn arithmetic() {
        assert_eq!(eval("1 + 2 * 3"), Some(7.0));
        assert_eq!(eval("(1 + 2) * 3"), Some(9.0));
        assert_eq!(eval("2 ^ 3 ^ 2"), Some(512.0));
        assert_eq!(eval("-2^2"), Some(-4.0));
        assert_eq!(eval("10 % 4"), Some(2.0));
        assert_eq!(eval("sqrt 16 + abs(-1)"), Some(5.0));
        assert_eq!(format(eval("0.1 + 0.2").unwrap()), "0.3");
        assert_eq!(format(eval("2 * pi").unwrap()), "6.28318530718");
        assert_eq!(eval("1 +"), None);
        assert_eq!(eval("1 / 0"), None);
        assert_eq!(eval("firefox"), None);
        assert_eq!(eval("1_000 * 2"), Some(2000.0));
    }

    #[test]
    fn answers_queries() {
        let mut h = Harness::<Calc>::new("{}");
        assert_eq!(h.query("2+2")[0].title, "= 4");
        assert!(h.query("fire").is_empty());
        assert!(h.query("").is_empty());
        h.assert_any_size();
    }
}
