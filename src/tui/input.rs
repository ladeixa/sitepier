use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthChar;

use crate::tui::clipboard::Clipboard;
use crate::tui::theme::Theme;

const MAX_UNDO_HISTORY: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    value: String,
    cursor: usize,
    anchor: Option<usize>,
}

/// Outcome of routing a key event to a [`TextInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputOutcome {
    /// Key was not handled by the text input (caller should handle navigation/submit/escape).
    Unhandled,
    /// Key was consumed (cursor/selection/clipboard changed), text content unchanged.
    Consumed,
    /// Text content was modified.
    Changed,
    /// Text was copied or cut to clipboard.
    Copied,
}

/// Reusable, Unicode-aware, terminal-grade text input with Readline/editor shortcuts,
/// character & word selection, undo/redo, clipboard integration, multiline paste support,
/// and horizontal viewport scrolling.
#[derive(Debug, Clone)]
pub struct TextInput {
    value: String,
    /// Byte offset in `value`, always on a UTF-8 char boundary.
    cursor: usize,
    /// Selection anchor byte offset, always on a UTF-8 char boundary.
    anchor: Option<usize>,
    /// Horizontal scroll offset measured in terminal display columns.
    scroll_col: usize,
    /// Whether pasted newlines should be preserved verbatim (e.g. inline SVG markup)
    /// or normalized to single-line spaces.
    preserve_newlines: bool,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
}

impl Default for TextInput {
    fn default() -> Self {
        Self::new("")
    }
}

impl TextInput {
    pub fn new(initial: impl Into<String>) -> Self {
        let value = initial.into();
        let cursor = value.len();
        Self {
            value,
            cursor,
            anchor: None,
            scroll_col: 0,
            preserve_newlines: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn with_preserve_newlines(mut self, preserve: bool) -> Self {
        self.preserve_newlines = preserve;
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn cursor_byte(&self) -> usize {
        self.cursor
    }

    pub fn scroll_col(&self) -> usize {
        self.scroll_col
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        self.cursor = self.value.len();
        self.anchor = None;
        self.scroll_col = 0;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn clear(&mut self) {
        if !self.value.is_empty() {
            self.push_undo();
            self.value.clear();
            self.cursor = 0;
            self.anchor = None;
            self.scroll_col = 0;
        }
    }

    /// Return the active selection byte range `(start, end)` if non-empty.
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    pub fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection_range()?;
        self.value.get(start..end)
    }

    pub fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    pub fn select_all(&mut self) {
        if !self.value.is_empty() {
            self.anchor = Some(0);
            self.cursor = self.value.len();
        }
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    /// Handle a terminal keyboard event with full Readline + modern editor keybindings.
    pub fn handle_key(&mut self, key: KeyEvent, clipboard: &mut dyn Clipboard) -> InputOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);

        match key.code {
            // Movement: Home / End (with optional Shift selection)
            KeyCode::Home => {
                self.move_to(0, shift);
                InputOutcome::Consumed
            }
            KeyCode::End => {
                self.move_to(self.value.len(), shift);
                InputOutcome::Consumed
            }

            // Movement: Left / Right (char or word with Ctrl/Alt, with optional Shift selection)
            KeyCode::Left => {
                if ctrl || alt {
                    let target = self.prev_word_boundary(self.cursor);
                    self.move_to(target, shift);
                } else if !shift && self.has_selection() {
                    if let Some((start, _)) = self.selection_range() {
                        self.cursor = start;
                        self.anchor = None;
                    }
                } else {
                    let target = self.prev_char_boundary(self.cursor);
                    self.move_to(target, shift);
                }
                InputOutcome::Consumed
            }
            KeyCode::Right => {
                if ctrl || alt {
                    let target = self.next_word_boundary(self.cursor);
                    self.move_to(target, shift);
                } else if !shift && self.has_selection() {
                    if let Some((_, end)) = self.selection_range() {
                        self.cursor = end;
                        self.anchor = None;
                    }
                } else {
                    let target = self.next_char_boundary(self.cursor);
                    self.move_to(target, shift);
                }
                InputOutcome::Consumed
            }

            // Deletion: Backspace / Ctrl+Backspace / Alt+Backspace
            KeyCode::Backspace => {
                if ctrl || alt {
                    if self.delete_prev_word() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                } else if self.delete_backward_char() {
                    InputOutcome::Changed
                } else {
                    InputOutcome::Consumed
                }
            }

            // Deletion: Delete / Ctrl+Delete / Alt+Delete
            KeyCode::Delete => {
                if ctrl || alt {
                    if self.delete_next_word() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                } else if self.delete_forward_char() {
                    InputOutcome::Changed
                } else {
                    InputOutcome::Consumed
                }
            }

            // Ctrl combinations
            KeyCode::Char(c) if ctrl && !alt => match c.to_ascii_lowercase() {
                // Ctrl+A: beginning of line (Shift+Ctrl+A selects to beginning)
                'a' => {
                    self.move_to(0, shift);
                    InputOutcome::Consumed
                }
                // Ctrl+E: end of line (Shift+Ctrl+E selects to end)
                'e' => {
                    self.move_to(self.value.len(), shift);
                    InputOutcome::Consumed
                }
                // Ctrl+U: kill to beginning of line
                'u' => {
                    if self.delete_to_start() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Ctrl+K: kill to end of line
                'k' => {
                    if self.delete_to_end() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Ctrl+W: delete previous word (or active selection)
                'w' => {
                    if self.delete_prev_word() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Ctrl+H: many terminals encode Ctrl+Backspace as Ctrl+H
                'h' => {
                    if self.delete_prev_word() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Ctrl+C: copy selection (or copy entire line when Shift is held).
                // When no selection and no Shift, return Unhandled so global Ctrl+C exit works.
                'c' => {
                    if let Some(sel) = self.selected_text().map(str::to_string) {
                        clipboard.set_text(&sel);
                        InputOutcome::Copied
                    } else if shift && !self.value.is_empty() {
                        clipboard.set_text(&self.value);
                        InputOutcome::Copied
                    } else {
                        InputOutcome::Unhandled
                    }
                }
                // Ctrl+X: cut selection (or cut entire line if nothing selected)
                'x' => {
                    let to_cut = if let Some(sel) = self.selected_text().map(str::to_string) {
                        self.push_undo();
                        self.delete_selection_inner();
                        Some(sel)
                    } else if !self.value.is_empty() {
                        self.push_undo();
                        let all = self.value.clone();
                        self.value.clear();
                        self.cursor = 0;
                        self.anchor = None;
                        Some(all)
                    } else {
                        None
                    };
                    if let Some(text) = to_cut {
                        clipboard.set_text(&text);
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Ctrl+V: paste from clipboard
                'v' => {
                    if let Some(text) = clipboard.get_text() {
                        if self.paste(&text) {
                            return InputOutcome::Changed;
                        }
                    }
                    InputOutcome::Consumed
                }
                // Ctrl+Z: undo (Ctrl+Shift+Z: redo)
                'z' => {
                    let changed = if shift { self.redo() } else { self.undo() };
                    if changed {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Ctrl+Y: redo
                'y' => {
                    if self.redo() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Ctrl+B / Ctrl+F: Emacs char navigation
                'b' => {
                    let target = self.prev_char_boundary(self.cursor);
                    self.move_to(target, shift);
                    InputOutcome::Consumed
                }
                'f' => {
                    let target = self.next_char_boundary(self.cursor);
                    self.move_to(target, shift);
                    InputOutcome::Consumed
                }
                _ => InputOutcome::Unhandled,
            },

            // Alt combinations (Readline word navigation & deletion)
            KeyCode::Char(c) if alt && !ctrl => match c.to_ascii_lowercase() {
                'b' => {
                    let target = self.prev_word_boundary(self.cursor);
                    self.move_to(target, shift);
                    InputOutcome::Consumed
                }
                'f' => {
                    let target = self.next_word_boundary(self.cursor);
                    self.move_to(target, shift);
                    InputOutcome::Consumed
                }
                'd' => {
                    if self.delete_next_word() {
                        InputOutcome::Changed
                    } else {
                        InputOutcome::Consumed
                    }
                }
                // Alt+C copies active selection or whole field cleanly without colliding with Ctrl+C
                'c' => {
                    let text = self
                        .selected_text()
                        .map(str::to_string)
                        .unwrap_or_else(|| self.value.clone());
                    if !text.is_empty() {
                        clipboard.set_text(&text);
                        InputOutcome::Copied
                    } else {
                        InputOutcome::Consumed
                    }
                }
                _ => InputOutcome::Unhandled,
            },

            // Printable character insertion (replaces selection if active)
            KeyCode::Char(c) if !ctrl && !alt => {
                self.insert_char(c);
                InputOutcome::Changed
            }

            _ => InputOutcome::Unhandled,
        }
    }

    /// Insert a single character at the cursor, replacing any active selection.
    pub fn insert_char(&mut self, ch: char) {
        self.push_undo();
        self.delete_selection_inner();
        self.value.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    /// Paste arbitrary text (including multiline terminal bracketed paste) at the cursor.
    ///
    /// Returns `true` if the field text changed.
    pub fn paste(&mut self, raw: &str) -> bool {
        let cleaned = self.sanitize_pasted(raw);
        if cleaned.is_empty() && !self.has_selection() {
            return false;
        }
        self.push_undo();
        self.delete_selection_inner();
        self.value.insert_str(self.cursor, &cleaned);
        self.cursor += cleaned.len();
        true
    }

    fn sanitize_pasted(&self, raw: &str) -> String {
        let normalized_crlf = raw.replace("\r\n", "\n").replace('\r', "\n");
        if self.preserve_newlines {
            // Preserve newlines, tabs, and indentation verbatim (crucial for multiline SVG markup),
            // filtering only stray control characters like NUL/ESC.
            normalized_crlf
                .chars()
                .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
                .collect()
        } else {
            // Single-line field: collapse newlines/tabs into single spaces and trim outer newlines.
            let mut out = String::with_capacity(normalized_crlf.len());
            let mut prev_space = false;
            for ch in normalized_crlf.trim_matches('\n').chars() {
                if ch == '\n' || ch == '\t' {
                    if !prev_space {
                        out.push(' ');
                        prev_space = true;
                    }
                } else if !ch.is_control() {
                    out.push(ch);
                    prev_space = ch == ' ';
                }
            }
            out
        }
    }

    pub fn delete_backward_char(&mut self) -> bool {
        if self.has_selection() {
            self.push_undo();
            self.delete_selection_inner();
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        self.push_undo();
        let prev = self.prev_char_boundary(self.cursor);
        self.value.drain(prev..self.cursor);
        self.cursor = prev;
        true
    }

    pub fn delete_forward_char(&mut self) -> bool {
        if self.has_selection() {
            self.push_undo();
            self.delete_selection_inner();
            return true;
        }
        if self.cursor >= self.value.len() {
            return false;
        }
        self.push_undo();
        let next = self.next_char_boundary(self.cursor);
        self.value.drain(self.cursor..next);
        true
    }

    pub fn delete_prev_word(&mut self) -> bool {
        if self.has_selection() {
            self.push_undo();
            self.delete_selection_inner();
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let target = self.prev_word_boundary(self.cursor);
        if target == self.cursor {
            return false;
        }
        self.push_undo();
        self.value.drain(target..self.cursor);
        self.cursor = target;
        true
    }

    pub fn delete_next_word(&mut self) -> bool {
        if self.has_selection() {
            self.push_undo();
            self.delete_selection_inner();
            return true;
        }
        if self.cursor >= self.value.len() {
            return false;
        }
        let target = self.next_word_boundary(self.cursor);
        if target == self.cursor {
            return false;
        }
        self.push_undo();
        self.value.drain(self.cursor..target);
        true
    }

    pub fn delete_to_start(&mut self) -> bool {
        if self.has_selection() {
            self.push_undo();
            self.delete_selection_inner();
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        self.push_undo();
        self.value.drain(0..self.cursor);
        self.cursor = 0;
        true
    }

    pub fn delete_to_end(&mut self) -> bool {
        if self.has_selection() {
            self.push_undo();
            self.delete_selection_inner();
            return true;
        }
        if self.cursor >= self.value.len() {
            return false;
        }
        self.push_undo();
        self.value.truncate(self.cursor);
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(Snapshot {
            value: self.value.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        });
        self.value = prev.value;
        self.cursor = prev.cursor.min(self.value.len());
        self.anchor = prev.anchor.map(|a| a.min(self.value.len()));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(Snapshot {
            value: self.value.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        });
        self.value = next.value;
        self.cursor = next.cursor.min(self.value.len());
        self.anchor = next.anchor.map(|a| a.min(self.value.len()));
        true
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(Snapshot {
            value: self.value.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        });
        self.redo_stack.clear();
    }

    fn delete_selection_inner(&mut self) {
        if let Some((start, end)) = self.selection_range() {
            self.value.drain(start..end);
            self.cursor = start;
            self.anchor = None;
        }
    }

    fn move_to(&mut self, target: usize, extend_selection: bool) {
        let clamped = target.min(self.value.len());
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
            self.cursor = clamped;
            if self.anchor == Some(self.cursor) {
                self.anchor = None;
            }
        } else {
            self.cursor = clamped;
            self.anchor = None;
        }
    }

    fn prev_char_boundary(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        self.value[..pos]
            .char_indices()
            .next_back()
            .map(|(idx, _)| idx)
            .unwrap_or(0)
    }

    fn next_char_boundary(&self, pos: usize) -> usize {
        if pos >= self.value.len() {
            return self.value.len();
        }
        let mut iter = self.value[pos..].char_indices();
        let _ = iter.next();
        iter.next()
            .map(|(offset, _)| pos + offset)
            .unwrap_or(self.value.len())
    }

    fn prev_word_boundary(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        let chars: Vec<(usize, char)> = self.value[..pos].char_indices().collect();
        let mut i = chars.len();
        // 1. Skip trailing whitespace / punctuation separators.
        while i > 0 && !is_word_char(chars[i - 1].1) {
            i -= 1;
        }
        // 2. Skip word characters.
        while i > 0 && is_word_char(chars[i - 1].1) {
            i -= 1;
        }
        if i == 0 {
            0
        } else {
            chars[i].0
        }
    }

    fn next_word_boundary(&self, pos: usize) -> usize {
        if pos >= self.value.len() {
            return self.value.len();
        }
        let chars: Vec<(usize, char)> = self.value[pos..]
            .char_indices()
            .map(|(off, c)| (pos + off, c))
            .collect();
        let mut i = 0;
        // 1. Skip current word characters (if starting inside a word).
        while i < chars.len() && is_word_char(chars[i].1) {
            i += 1;
        }
        // 2. Skip following separators/whitespace to land at start of next word.
        while i < chars.len() && !is_word_char(chars[i].1) {
            i += 1;
        }
        if i >= chars.len() {
            self.value.len()
        } else {
            chars[i].0
        }
    }

    /// Compute the visual display column of byte offset `byte_pos` (treating newlines/tabs as 1-col spaces).
    pub fn display_col_at(&self, byte_pos: usize) -> usize {
        let clamped = byte_pos.min(self.value.len());
        self.value[..clamped].chars().map(display_char_width).sum()
    }

    /// Compute horizontal scroll column to keep the cursor comfortably inside `viewport_width`
    /// without mutating `self` (also used to keep `scroll_col` updated).
    pub fn effective_scroll_col(&self, viewport_width: usize) -> usize {
        if viewport_width <= 2 {
            return 0;
        }
        let cursor_col = self.display_col_at(self.cursor);
        let usable = viewport_width.saturating_sub(1); // Reserve 1 col for end-of-line cursor
        let mut scroll = self.scroll_col;
        if cursor_col < scroll {
            scroll = cursor_col;
        } else if cursor_col >= scroll + usable {
            scroll = cursor_col.saturating_sub(usable) + 1;
        }
        scroll
    }

    /// Update stored horizontal scroll offset for a given viewport width.
    pub fn update_scroll(&mut self, viewport_width: usize) {
        self.scroll_col = self.effective_scroll_col(viewport_width);
    }

    /// Render the input field as styled terminal-native [`Span`]s inside `viewport_width` columns,
    /// with horizontal scrolling, selection highlight, and cursor rendering.
    pub fn render_spans<'a>(
        &self,
        viewport_width: usize,
        focused: bool,
        theme: &Theme,
    ) -> Vec<Span<'a>> {
        let width = viewport_width.max(4);
        let scroll = if focused {
            self.effective_scroll_col(width)
        } else {
            0
        };
        let total_cols: usize = self.value.chars().map(display_char_width).sum();
        let has_left = scroll > 0;
        let reserve_left = usize::from(has_left);
        let content_budget = width.saturating_sub(reserve_left + 1); // room for right indicator or cursor

        let sel = if focused {
            self.selection_range()
        } else {
            None
        };
        let base_style = Style::default().fg(theme.text);
        let sel_style = Style::default()
            .fg(theme.primary)
            .add_modifier(Modifier::REVERSED);
        let cursor_char_style = Style::default()
            .fg(theme.primary)
            .add_modifier(Modifier::REVERSED | Modifier::BOLD);

        let mut spans: Vec<Span<'a>> = Vec::new();
        if has_left {
            spans.push(Span::styled("‹", theme.muted()));
        }

        let mut col = 0usize;
        let mut used = 0usize;
        let mut cursor_drawn = false;
        let mut truncated_right = false;

        for (byte_idx, ch) in self.value.char_indices() {
            let cw = display_char_width(ch);
            if col + cw <= scroll {
                col += cw;
                continue;
            }
            if used + cw > content_budget {
                truncated_right = true;
                break;
            }
            let display_ch = if ch == '\n' || ch == '\r' || ch == '\t' {
                ' '
            } else {
                ch
            };

            let is_cursor = focused && byte_idx == self.cursor;
            let in_sel = sel
                .map(|(s, e)| byte_idx >= s && byte_idx < e)
                .unwrap_or(false);

            let style = if is_cursor {
                cursor_drawn = true;
                cursor_char_style
            } else if in_sel {
                sel_style
            } else {
                base_style
            };

            spans.push(Span::styled(display_ch.to_string(), style));
            col += cw;
            used += cw;
        }

        if focused && !cursor_drawn && self.cursor >= self.value.len() {
            spans.push(Span::styled("▌", Style::default().fg(theme.primary)));
        }

        if truncated_right || total_cols > scroll + content_budget {
            spans.push(Span::styled("›", theme.muted()));
        }

        spans
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn display_char_width(c: char) -> usize {
    if c == '\n' || c == '\r' || c == '\t' {
        1
    } else {
        UnicodeWidthChar::width(c).unwrap_or(1).max(1)
    }
}
