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

// Native tochart pads labels in UTF-16 units. All bar glyphs and numeric
// values occupy one terminal cell per unit. The difference between the
// two widths of a whole row is therefore exactly the label correction,
// even for a secondary series with a blank label or an empty bar.
#[derive(Clone, Copy, Default)]
pub struct Bars {
    pub first: usize,
    pub extra: usize,
}

impl Bars {
    pub fn measure(&mut self, index: usize, row: &str) {
        if row.is_empty() {
            // Title and legend each end in an empty line. Bar rows always
            // contain a numeric value, including zero and negative values.
            self.first = index + 1;
            self.extra = 0;
            return;
        }
        let line = clean(row);
        let needed =
            width(line.trim_start_matches(' ')).saturating_sub(line.encode_utf16().count());
        self.extra = self.extra.max(needed);
    }

    pub fn line(self, index: usize, row: &str) -> String {
        let line = clean(row);
        if index < self.first {
            return line;
        }
        let units = line.encode_utf16().count();
        let content = line.trim_start_matches(' ');
        // Never allocate based on an unbounded value from a saved manifest.
        let padding = (units + self.extra.min(units)).saturating_sub(width(content));
        format!("{}{content}", " ".repeat(padding))
    }

    pub fn from_rows(start: usize, rows: &[serde_json::Value]) -> Self {
        let mut bars = Self::default();
        for (i, row) in rows.iter().enumerate() {
            bars.measure(start + i, super::model::text(row));
        }
        bars
    }

    pub fn save(self, meta: &mut serde_json::Value) {
        meta["chartHeader"] = self.first.into();
        meta["chartExtra"] = self.extra.into();
    }

    pub fn cached(meta: &serde_json::Value) -> Option<Self> {
        Some(Self {
            first: meta["chartHeader"].as_u64()? as usize,
            extra: meta["chartExtra"].as_u64()? as usize,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_labels_use_cells_and_preserve_headings_and_values() {
        let mut chart = Bars::default();
        let rows = [
            "  North  2026",
            "",
            "  █ late  █ 2025",
            "",
            "   A  ███ 10",
            "東京大駅  █▏ 11",
            "   A    0",
            "       -1",
        ];
        for (i, row) in rows.iter().enumerate() {
            chart.measure(i, row);
        }
        assert_eq!(chart.first, 4);
        assert_eq!(chart.extra, 4);
        for (i, row) in rows[..4].iter().enumerate() {
            assert_eq!(chart.line(i, row), *row);
        }
        assert_eq!(chart.line(4, rows[4]), "       A  ███ 10");
        assert_eq!(chart.line(5, rows[5]), rows[5]);
        assert_eq!(chart.line(6, rows[6]), "       A    0");
        assert_eq!(chart.line(7, rows[7]), "           -1");
        let plain = Bars::default();
        assert_eq!(plain.line(0, "  e\u{301}  █▌ 1.5"), "   e\u{301}  █▌ 1.5");
        assert_eq!(plain.line(0, "   北  █▏ 20"), "  北  █▏ 20");
        assert_eq!(plain.line(0, "\x1b[2m   北\x1b[0m  █▏ 20"), "  北  █▏ 20");
    }
}
