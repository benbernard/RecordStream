//! Convert arbitrary output to safe terminal text. Run this only on display
//! copies. The stage and its downstream consumers always see the original bytes.
use unicode_width::UnicodeWidthStr;

pub fn clean(value: &str) -> String {
    let mut line = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for ch in chars.by_ref() {
                if ('@'..='~').contains(&ch) {
                    break;
                }
            }
        } else if c == '\t' {
            line.push_str("  ");
        } else if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
            line.push(' ');
        } else {
            line.push(c);
        }
    }
    line
}

pub fn width(value: &str) -> usize {
    UnicodeWidthStr::width(value)
}

// Native tochart right-aligns labels in UTF-16 units. For terminal display
// only, find the two spaces before a bar and align the label in cells. Work
// from the numeric end so labels themselves can contain spaces and blocks.
fn bar_label(line: &str) -> Option<&str> {
    let (left, number) = line.rsplit_once(' ')?;
    number.parse::<f64>().ok()?;
    let bar = left.trim_end_matches(' ');
    let prefix = bar.trim_end_matches(['█', '▉', '▊', '▋', '▌', '▍', '▎', '▏']);
    if prefix.len() != bar.len() {
        prefix.strip_suffix("  ")
    } else {
        // Zero or negative values have an empty bar and two spaces before it.
        (left.len() >= bar.len() + 2 && !bar.is_empty()).then_some(bar)
    }
}

/// Measure over the whole stage so the bars stay put when a wide label
/// scrolls out of view. The longest label can require extra cells.
pub fn chart_extra(value: &str) -> usize {
    let line = clean(value);
    bar_label(&line).map_or(0, |label| {
        width(label.trim_start_matches(' ')).saturating_sub(label.encode_utf16().count())
    })
}

pub fn chart_line(value: &str, extra: usize) -> String {
    let line = clean(value);
    let Some(label) = bar_label(&line) else {
        return line;
    };
    let name = label.trim_start_matches(' ');
    let units = label.encode_utf16().count();
    // Bound allocation even for a damaged cache manifest.
    let spaces = (units + extra.min(units)).saturating_sub(width(name));
    format!("{}{name}{}", " ".repeat(spaces), &line[label.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_labels_use_cells_and_preserve_title_and_values() {
        let short = "   A  ███ 10";
        let wide = "東京大駅  █▏ 11";
        let extra = chart_extra(wide);
        assert_eq!(extra, 4);
        assert_eq!(chart_line(short, extra), "       A  ███ 10");
        assert_eq!(chart_line(wide, extra), wide);
        assert_eq!(chart_line("   A    0", extra), "       A    0");
        assert_eq!(chart_line("  e\u{301}  █▌ 1.5", 0), "   e\u{301}  █▌ 1.5");
        assert_eq!(chart_line("    North 2026", extra), "    North 2026");
        assert_eq!(chart_line("   北  █▏ 20", 0), "  北  █▏ 20");
    }
}
