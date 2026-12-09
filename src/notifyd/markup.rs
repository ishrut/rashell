//! The markup of notification bodies: `<b>`, `<i>`, `<u>`, `<a href>`
//! and `<br>`, with the entities the spec allows. Other tags are dropped.

/// How a run of text looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub link: bool,
}

/// A run of text with one look.
pub type Run = (String, Flags);

fn decode(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&nbsp;", " ").replace("&amp;", "&")
}

/// Runs of `text`; `\n` breaks lines.
pub fn parse(text: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut flags = Flags::default();
    let mut rest = text;
    let push = |text: &str, flags: Flags, runs: &mut Vec<Run>| {
        if text.is_empty() {
            return;
        }
        let text = decode(text);
        match runs.last_mut() {
            Some((last, f)) if *f == flags => last.push_str(&text),
            _ => runs.push((text, flags)),
        }
    };
    while let Some(start) = rest.find('<') {
        push(&rest[..start], flags, &mut runs);
        let Some(end) = rest[start..].find('>') else {
            // a lone `<` is text
            push(&rest[start..], flags, &mut runs);
            return runs;
        };
        let tag = rest[start + 1..start + end].trim().to_ascii_lowercase();
        let (closing, name) = match tag.strip_prefix('/') {
            Some(name) => (true, name.trim().to_string()),
            None => (false, tag.split_whitespace().next().unwrap_or("").trim_end_matches('/').to_string()),
        };
        match name.as_str() {
            "b" => flags.bold = !closing,
            "i" => flags.italic = !closing,
            "u" => flags.underline = !closing,
            "a" => flags.link = !closing,
            "br" => push("\n", flags, &mut runs),
            _ => {}
        }
        rest = &rest[start + end + 1..];
    }
    push(rest, flags, &mut runs);
    runs
}

/// The text without markup.
pub fn plain(text: &str) -> String {
    parse(text).into_iter().map(|(t, _)| t).collect()
}

/// Wraps runs into lines of at most `width` characters, at spaces when
/// possible.
pub fn wrap(runs: &[Run], width: usize) -> Vec<Vec<Run>> {
    let width = width.max(1);
    let mut lines: Vec<Vec<Run>> = vec![Vec::new()];
    let mut used = 0;
    // words keep their trailing space; newlines end lines
    for (text, flags) in runs {
        for (i, paragraph) in text.split('\n').enumerate() {
            if i > 0 {
                lines.push(Vec::new());
                used = 0;
            }
            for word in paragraph.split_inclusive(' ') {
                let mut word = word.to_string();
                while !word.is_empty() {
                    let len = word.chars().count();
                    let fits = used + len.min(width) <= width || used == 0;
                    if !fits {
                        lines.push(Vec::new());
                        used = 0;
                        if word == " " {
                            break;
                        }
                        continue;
                    }
                    // a word longer than a line is cut
                    let take = len.min(width - used.min(width)).max(1);
                    let head: String = word.chars().take(take).collect();
                    word = word.chars().skip(take).collect();
                    used += head.chars().count();
                    let line = lines.last_mut().expect("there is a line");
                    match line.last_mut() {
                        Some((last, f)) if f == flags => last.push_str(&head),
                        _ => line.push((head, *flags)),
                    }
                    if !word.is_empty() {
                        lines.push(Vec::new());
                        used = 0;
                    }
                }
            }
        }
    }
    // no trailing spaces, no empty last line
    for line in &mut lines {
        if let Some((last, _)) = line.last_mut() {
            let trimmed = last.trim_end().to_string();
            *last = trimmed;
        }
    }
    while lines.len() > 1 && lines.last().is_some_and(|l| l.iter().all(|(t, _)| t.is_empty())) {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tags_and_entities() {
        let runs = parse("a <b>bold</b> &amp; <i>it<u>al</u></i><br/>x <img src=\"y\"/>z &lt;3");
        let bold = Flags { bold: true, ..Flags::default() };
        assert_eq!(runs[0], ("a ".to_string(), Flags::default()));
        assert_eq!(runs[1], ("bold".to_string(), bold));
        assert_eq!(plain("a <b>bold</b> &amp; <i>it<u>al</u></i><br/>x <img src=\"y\"/>z &lt;3"), "a bold & ital\nx z <3");
        assert_eq!(plain("1 < 2"), "1 < 2");
        assert_eq!(plain("<a href=\"https://x\">link</a>"), "link");
    }

    #[test]
    fn wraps_words_and_keeps_styles() {
        let runs = parse("hello <b>big</b> world, a verylongwordthatgoeson");
        let lines = wrap(&runs, 10);
        let text: Vec<String> = lines.iter().map(|l| l.iter().map(|(t, _)| t.as_str()).collect()).collect();
        assert_eq!(text, ["hello big", "world, a", "verylongwo", "rdthatgoes", "on"]);
        assert!(lines[0].iter().any(|(t, f)| t == "big" && f.bold));
        let breaks: Vec<usize> = wrap(&parse("a<br>b\nc"), 20).iter().map(Vec::len).collect();
        assert_eq!(breaks.len(), 3);
        assert_eq!(wrap(&[], 5).len(), 1);
        assert_eq!(wrap(&parse("abc"), 0).len(), 3);
    }
}
