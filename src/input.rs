use unicode_width::UnicodeWidthChar;

/// UTF-8 safe text input buffer with char-indexed cursor, text selection, and optional multiline editing.
/// Supports Vietnamese diacritics, Ctrl+A select-all, Shift+Arrow selection, and full Unicode editing.
#[derive(Debug, Clone, Default)]
pub struct TextInput {
    pub value: String,
    /// Cursor position in scalar `char` count (0..=chars().count()).
    pub cursor: usize,
    /// Selection anchor in scalar `char` count when text is highlighted.
    pub anchor: Option<usize>,
}

/// Sliced visible segments of a single line in `TextInput` for rendering with selection highlighting.
#[derive(Debug, Clone, Default)]
pub struct VisibleInputSegments {
    pub before_sel: String,
    pub selected: String,
    pub after_sel: String,
    /// Cursor column offset inside the visible window (when no selection is active).
    pub before_cursor: String,
    pub after_cursor: String,
    pub has_selection: bool,
    pub is_cursor_line: bool,
    /// True when an empty line falls strictly inside a multiline selection.
    pub empty_line_selected: bool,
}

impl TextInput {
    pub fn from_string(s: String) -> Self {
        let cursor = s.chars().count();
        Self {
            value: s,
            cursor,
            anchor: None,
        }
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
        self.anchor = None;
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }

    fn char_len(&self) -> usize {
        self.value.chars().count()
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map_or(self.value.len(), |(i, _)| i)
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        let len = self.char_len();
        let a = a.min(len);
        let c = self.cursor.min(len);
        if a == c {
            None
        } else if a < c {
            Some((a, c))
        } else {
            Some((c, a))
        }
    }

    pub fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    pub fn select_all(&mut self) {
        let len = self.char_len();
        if len > 0 {
            self.anchor = Some(0);
            self.cursor = len;
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (lo, hi) = self.selection_range()?;
        let start = self.byte_index(lo);
        let end = self.byte_index(hi);
        Some(self.value[start..end].to_string())
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((lo, hi)) = self.selection_range() else {
            self.anchor = None;
            return false;
        };
        let start = self.byte_index(lo);
        let end = self.byte_index(hi);
        self.value.replace_range(start..end, "");
        self.cursor = lo;
        self.anchor = None;
        true
    }

    pub fn insert_char(&mut self, ch: char) {
        self.delete_selection();
        let idx = self.byte_index(self.cursor);
        self.value.insert(idx, ch);
        self.cursor += 1;
    }

    pub fn insert_newline(&mut self) {
        self.insert_char('\n');
    }

    pub fn insert_str(&mut self, s: &str) {
        if !s.is_empty() {
            self.delete_selection();
        }
        for ch in s.chars() {
            if !ch.is_control() {
                let idx = self.byte_index(self.cursor);
                self.value.insert(idx, ch);
                self.cursor += 1;
            }
        }
    }

    /// Inserts pasted text while preserving newlines (`\r\n` / `\r` normalized to `\n`).
    pub fn insert_str_multiline(&mut self, s: &str) {
        let normalized = s.replace("\r\n", "\n").replace('\r', "\n");
        let mut filtered = String::with_capacity(normalized.len());
        for ch in normalized.chars() {
            if ch == '\n' {
                filtered.push('\n');
            } else if ch == '\t' {
                filtered.push_str("  ");
            } else if !ch.is_control() {
                filtered.push(ch);
            }
        }
        if filtered.is_empty() {
            return;
        }
        self.delete_selection();
        let idx = self.byte_index(self.cursor);
        self.value.insert_str(idx, &filtered);
        self.cursor += filtered.chars().count();
    }

    pub fn line_count(&self) -> usize {
        self.value.bytes().filter(|&b| b == b'\n').count() + 1
    }

    fn line_ranges_from_chars(chars: &[char]) -> Vec<(usize, usize)> {
        let mut ranges = Vec::new();
        let mut start = 0usize;
        for (i, &ch) in chars.iter().enumerate() {
            if ch == '\n' {
                ranges.push((start, i));
                start = i + 1;
            }
        }
        ranges.push((start, chars.len()));
        ranges
    }

    /// Returns 0-based `(line_idx, col_in_chars)` for the current cursor.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let chars: Vec<char> = self.value.chars().collect();
        let cursor = self.cursor.min(chars.len());
        let ranges = Self::line_ranges_from_chars(&chars);
        for (idx, &(start, end)) in ranges.iter().enumerate() {
            if cursor >= start && cursor <= end {
                return (idx, cursor - start);
            }
        }
        (ranges.len().saturating_sub(1), 0)
    }

    fn cursor_up_target(&self, from_cursor: usize) -> usize {
        let chars: Vec<char> = self.value.chars().collect();
        let cursor = from_cursor.min(chars.len());
        let ranges = Self::line_ranges_from_chars(&chars);
        for (idx, &(start, end)) in ranges.iter().enumerate() {
            if cursor >= start && cursor <= end {
                if idx == 0 {
                    return 0;
                }
                let col = cursor - start;
                let (p_start, p_end) = ranges[idx - 1];
                return p_start + col.min(p_end - p_start);
            }
        }
        0
    }

    fn cursor_down_target(&self, from_cursor: usize) -> usize {
        let chars: Vec<char> = self.value.chars().collect();
        let cursor = from_cursor.min(chars.len());
        let ranges = Self::line_ranges_from_chars(&chars);
        for (idx, &(start, end)) in ranges.iter().enumerate() {
            if cursor >= start && cursor <= end {
                if idx + 1 >= ranges.len() {
                    return chars.len();
                }
                let col = cursor - start;
                let (n_start, n_end) = ranges[idx + 1];
                return n_start + col.min(n_end - n_start);
            }
        }
        chars.len()
    }

    fn current_line_bounds(&self) -> (usize, usize) {
        let chars: Vec<char> = self.value.chars().collect();
        let cursor = self.cursor.min(chars.len());
        let ranges = Self::line_ranges_from_chars(&chars);
        for &(start, end) in &ranges {
            if cursor >= start && cursor <= end {
                return (start, end);
            }
        }
        (0, chars.len())
    }

    pub fn move_up(&mut self) {
        let base = if let Some((lo, _)) = self.selection_range() {
            self.anchor = None;
            lo
        } else {
            self.anchor = None;
            self.cursor
        };
        self.cursor = self.cursor_up_target(base);
    }

    pub fn move_down(&mut self) {
        let base = if let Some((_, hi)) = self.selection_range() {
            self.anchor = None;
            hi
        } else {
            self.anchor = None;
            self.cursor
        };
        self.cursor = self.cursor_down_target(base);
    }

    pub fn select_up(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = self.cursor_up_target(self.cursor);
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn select_down(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = self.cursor_down_target(self.cursor);
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn move_line_home(&mut self) {
        self.anchor = None;
        let (start, _) = self.current_line_bounds();
        self.cursor = start;
    }

    pub fn move_line_end(&mut self) {
        self.anchor = None;
        let (_, end) = self.current_line_bounds();
        self.cursor = end;
    }

    pub fn select_line_home(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        let (start, _) = self.current_line_bounds();
        self.cursor = start;
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn select_line_end(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        let (_, end) = self.current_line_bounds();
        self.cursor = end;
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor == 0 {
            return;
        }
        let prev = self.cursor - 1;
        let start = self.byte_index(prev);
        let end = self.byte_index(self.cursor);
        self.value.replace_range(start..end, "");
        self.cursor = prev;
    }

    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        let len = self.char_len();
        if self.cursor >= len {
            return;
        }
        let start = self.byte_index(self.cursor);
        let end = self.byte_index(self.cursor + 1);
        self.value.replace_range(start..end, "");
    }

    pub fn move_left(&mut self) {
        if let Some((lo, _)) = self.selection_range() {
            self.cursor = lo;
            self.anchor = None;
            return;
        }
        self.anchor = None;
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    pub fn move_right(&mut self) {
        if let Some((_, hi)) = self.selection_range() {
            self.cursor = hi;
            self.anchor = None;
            return;
        }
        self.anchor = None;
        let len = self.char_len();
        if self.cursor < len {
            self.cursor += 1;
        }
    }

    pub fn move_home(&mut self) {
        self.anchor = None;
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.anchor = None;
        self.cursor = self.char_len();
    }

    fn word_left_target(&self, from: usize) -> usize {
        let chars: Vec<char> = self.value.chars().collect();
        let mut idx = from.min(chars.len());
        while idx > 0 && !chars[idx - 1].is_alphanumeric() {
            idx -= 1;
        }
        while idx > 0 && chars[idx - 1].is_alphanumeric() {
            idx -= 1;
        }
        idx
    }

    fn word_right_target(&self, from: usize) -> usize {
        let chars: Vec<char> = self.value.chars().collect();
        let len = chars.len();
        let mut idx = from.min(len);
        while idx < len && !chars[idx].is_alphanumeric() {
            idx += 1;
        }
        while idx < len && chars[idx].is_alphanumeric() {
            idx += 1;
        }
        idx
    }

    pub fn move_word_left(&mut self) {
        let base = if let Some((lo, _)) = self.selection_range() {
            lo
        } else {
            self.cursor
        };
        self.anchor = None;
        self.cursor = self.word_left_target(base);
    }

    pub fn move_word_right(&mut self) {
        let base = if let Some((_, hi)) = self.selection_range() {
            hi
        } else {
            self.cursor
        };
        self.anchor = None;
        self.cursor = self.word_right_target(base);
    }

    pub fn select_word_left(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = self.word_left_target(self.cursor);
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn select_word_right(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = self.word_right_target(self.cursor);
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn delete_word_backward(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor == 0 {
            return;
        }
        let target = self.word_left_target(self.cursor);
        if target < self.cursor {
            let start = self.byte_index(target);
            let end = self.byte_index(self.cursor);
            self.value.replace_range(start..end, "");
            self.cursor = target;
        }
    }

    pub fn delete_to_line_start(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (line_start, _) = self.current_line_bounds();
        if self.cursor > line_start {
            let start = self.byte_index(line_start);
            let end = self.byte_index(self.cursor);
            self.value.replace_range(start..end, "");
            self.cursor = line_start;
        }
    }

    pub fn select_left(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        if self.cursor > 0 {
            self.cursor -= 1;
        }
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn select_right(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        let len = self.char_len();
        if self.cursor < len {
            self.cursor += 1;
        }
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn select_home(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = 0;
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn select_end(&mut self) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = self.char_len();
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    /// Returns `(before_cursor, at_or_after_cursor)` sliced to fit `max_width` terminal columns.
    #[allow(dead_code)]
    pub fn visible_parts(&self, max_width: usize, masked: bool) -> (String, String) {
        let seg = self.visible_segments(max_width, masked);
        (seg.before_cursor, seg.after_cursor)
    }

    /// Computes horizontal viewport window keeping the cursor visible, with selection split.
    pub fn visible_segments(&self, max_width: usize, masked: bool) -> VisibleInputSegments {
        if max_width == 0 {
            return VisibleInputSegments::default();
        }

        let chars: Vec<char> = if masked {
            vec!['•'; self.char_len()]
        } else {
            self.value.chars().collect()
        };

        let cursor = self.cursor.min(chars.len());
        let sel = self.selection_range();
        let reserve_cursor = if sel.is_some() { 0usize } else { 1usize };
        let budget = max_width.saturating_sub(reserve_cursor);

        // Compute horizontal window start so cursor stays in view
        let mut width_before = 0usize;
        let mut start = cursor;
        while start > 0 {
            let w = chars[start - 1].width().unwrap_or(0);
            if width_before + w > budget {
                break;
            }
            width_before += w;
            start -= 1;
        }

        let mut remaining = budget.saturating_sub(width_before);
        let mut end = cursor;
        while end < chars.len() {
            let w = chars[end].width().unwrap_or(0);
            if w > remaining {
                break;
            }
            remaining -= w;
            end += 1;
        }

        let before_cursor: String = chars[start..cursor].iter().collect();
        let after_cursor: String = chars[cursor..end].iter().collect();

        if let Some((sel_lo, sel_hi)) = sel {
            let vis_lo = sel_lo.clamp(start, end);
            let vis_hi = sel_hi.clamp(start, end);
            VisibleInputSegments {
                before_sel: chars[start..vis_lo].iter().collect(),
                selected: chars[vis_lo..vis_hi].iter().collect(),
                after_sel: chars[vis_hi..end].iter().collect(),
                before_cursor,
                after_cursor,
                has_selection: vis_hi > vis_lo,
                is_cursor_line: true,
                empty_line_selected: false,
            }
        } else {
            VisibleInputSegments {
                before_sel: String::new(),
                selected: String::new(),
                after_sel: String::new(),
                before_cursor,
                after_cursor,
                has_selection: false,
                is_cursor_line: true,
                empty_line_selected: false,
            }
        }
    }

    /// Computes up to `max_lines` vertically scrolled rows keeping the cursor line visible,
    /// with per-line horizontal scrolling on the active line and full multiline selection support.
    pub fn visible_multiline_segments(
        &self,
        max_width: usize,
        max_lines: usize,
    ) -> Vec<VisibleInputSegments> {
        if max_width == 0 || max_lines == 0 {
            return Vec::new();
        }

        let chars: Vec<char> = self.value.chars().collect();
        let cursor = self.cursor.min(chars.len());
        let ranges = Self::line_ranges_from_chars(&chars);
        let sel = self.selection_range();

        let cursor_line = ranges
            .iter()
            .position(|&(s, e)| cursor >= s && cursor <= e)
            .unwrap_or(ranges.len().saturating_sub(1));

        let total_lines = ranges.len();
        let top_line = (cursor_line + 1)
            .saturating_sub(max_lines)
            .min(total_lines.saturating_sub(max_lines));
        let end_line = (top_line + max_lines).min(total_lines);

        let mut out = Vec::with_capacity(end_line - top_line);
        for (line_idx, &(line_start, line_end)) in ranges.iter().enumerate().take(end_line).skip(top_line) {
            let row = &chars[line_start..line_end];
            let is_cursor_line = line_idx == cursor_line;
            let row_cursor = if is_cursor_line {
                cursor.saturating_sub(line_start).min(row.len())
            } else {
                0
            };

            let (vis_start, vis_end) = if is_cursor_line {
                let reserve = if sel.is_some() { 0usize } else { 1usize };
                let budget = max_width.saturating_sub(reserve);
                let mut width_before = 0usize;
                let mut start = row_cursor;
                while start > 0 {
                    let w = row[start - 1].width().unwrap_or(0);
                    if width_before + w > budget {
                        break;
                    }
                    width_before += w;
                    start -= 1;
                }
                let mut remaining = budget.saturating_sub(width_before);
                let mut end = row_cursor;
                while end < row.len() {
                    let w = row[end].width().unwrap_or(0);
                    if w > remaining {
                        break;
                    }
                    remaining -= w;
                    end += 1;
                }
                (start, end)
            } else {
                let mut used = 0usize;
                let mut end = 0usize;
                while end < row.len() {
                    let w = row[end].width().unwrap_or(0);
                    if used + w > max_width {
                        break;
                    }
                    used += w;
                    end += 1;
                }
                (0, end)
            };

            let before_cursor: String = if is_cursor_line {
                row[vis_start..row_cursor].iter().collect()
            } else {
                row[vis_start..vis_end].iter().collect()
            };
            let after_cursor: String = if is_cursor_line {
                row[row_cursor..vis_end].iter().collect()
            } else {
                String::new()
            };

            if let Some((sel_lo, sel_hi)) = sel {
                let line_sel_lo = sel_lo.clamp(line_start, line_end) - line_start;
                let line_sel_hi = sel_hi.clamp(line_start, line_end) - line_start;
                let vis_lo = line_sel_lo.clamp(vis_start, vis_end);
                let vis_hi = line_sel_hi.clamp(vis_start, vis_end);
                let empty_line_selected =
                    row.is_empty() && sel_lo <= line_start && sel_hi > line_end;
                out.push(VisibleInputSegments {
                    before_sel: row[vis_start..vis_lo].iter().collect(),
                    selected: row[vis_lo..vis_hi].iter().collect(),
                    after_sel: row[vis_hi..vis_end].iter().collect(),
                    before_cursor,
                    after_cursor,
                    has_selection: vis_hi > vis_lo || empty_line_selected,
                    is_cursor_line,
                    empty_line_selected,
                });
            } else {
                out.push(VisibleInputSegments {
                    before_sel: String::new(),
                    selected: String::new(),
                    after_sel: String::new(),
                    before_cursor,
                    after_cursor,
                    has_selection: false,
                    is_cursor_line,
                    empty_line_selected: false,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_utf8_editing() {
        let mut input = TextInput::default();
        input.insert_str("Chào bạn");
        assert_eq!(input.as_str(), "Chào bạn");
        input.move_left();
        input.move_left();
        input.backspace();
        assert_eq!(input.as_str(), "Chào ạn");
        input.insert_char('b');
        assert_eq!(input.as_str(), "Chào bạn");
        input.move_home();
        input.delete();
        assert_eq!(input.as_str(), "hào bạn");
    }

    #[test]
    fn visible_parts_masked() {
        let input = TextInput::from_string("secret".into());
        let (before, after) = input.visible_parts(20, true);
        assert_eq!(before, "••••••");
        assert_eq!(after, "");
    }

    #[test]
    fn select_all_and_replace_or_delete() {
        let mut input = TextInput::from_string("Xin chào EChat".into());
        input.select_all();
        assert!(input.has_selection());
        assert_eq!(input.selected_text().as_deref(), Some("Xin chào EChat"));

        // Typing replaces entire selection
        input.insert_str("Mới");
        assert_eq!(input.as_str(), "Mới");
        assert!(!input.has_selection());

        // Shift+Left selects tail and Backspace removes it
        input.select_left();
        input.select_left();
        assert_eq!(input.selected_text().as_deref(), Some("ới"));
        input.backspace();
        assert_eq!(input.as_str(), "M");
    }

    #[test]
    fn multiline_newline_navigation_and_selection() {
        let mut input = TextInput::default();
        input.insert_str("Dòng 1");
        input.insert_newline();
        input.insert_str("Dòng 2 dài hơn");
        input.insert_newline();
        input.insert_str("D3");
        assert_eq!(input.line_count(), 3);
        assert_eq!(input.cursor_line_col(), (2, 2));

        // Move up keeps column clamped to target line
        input.move_up();
        assert_eq!(input.cursor_line_col(), (1, 2));
        input.move_line_end();
        assert_eq!(input.cursor_line_col(), (1, 14));
        input.move_up();
        assert_eq!(input.cursor_line_col(), (0, 6));
        input.move_line_home();
        assert_eq!(input.cursor_line_col(), (0, 0));

        // Paste multiline normalizes CRLF
        input.move_down();
        input.move_down();
        input.move_line_end();
        input.insert_str_multiline("\r\nD4\rD5");
        assert_eq!(input.line_count(), 5);
        assert_eq!(input.cursor_line_col(), (4, 2));

        // Select all spans every line and visible_multiline_segments scrolls to cursor
        input.select_all();
        let rows = input.visible_multiline_segments(30, 3);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.has_selection));
        assert!(rows[2].is_cursor_line);
        assert_eq!(rows[2].selected, "D5");
    }

    #[test]
    fn macos_word_navigation_and_line_deletion() {
        let mut input = TextInput::from_string("Xin chào EChat macOS".to_string());
        input.move_word_left();
        assert_eq!(input.cursor, 15); // before "macOS"
        input.move_word_left();
        assert_eq!(input.cursor, 9); // before "EChat"
        input.select_word_right();
        assert_eq!(input.selected_text().as_deref(), Some("EChat"));
        input.move_word_right();
        assert_eq!(input.cursor, 20); // end of "macOS"

        input.delete_word_backward();
        assert_eq!(input.as_str(), "Xin chào EChat ");
        input.delete_to_line_start();
        assert_eq!(input.as_str(), "");
    }
}
