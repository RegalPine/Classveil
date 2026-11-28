//! The workbench's only text-input control (JRX-TECH-013 §3.2, TECH-019 §10.6).
//!
//! gpui 0.2.2 ships an *input protocol* but no input widget: `EntityInputHandler`
//! is what a platform IME talks to, and every editing gesture is an [`Action`]
//! the view must handle itself. This module closes that gap once. The live
//! screen accepts typed text in exactly one place — the in-source find box — and
//! paths reach the shell through the picker or a drag, so the control here is
//! general (mono, placeholder, disabled) precisely so the second field a future
//! page needs does not invent its own key handling.
//!
//! The rules mirror [`crate::widgets`]: the control holds *editing* state only
//! (text, selection, marked range). It never decides what a submitted path means
//! — that stays in the shell, reached through [`TextInput::on_submit`] and
//! [`TextInput::on_change`]. All offsets the control stores are **UTF-8 byte**
//! indices into `content`; the platform hands it UTF-16, so
//! [`TextInput::range_from_utf16`] / [`TextInput::range_to_utf16`] translate at
//! the boundary and nothing else in the crate has to know UTF-16 exists.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, MouseButton, MouseDownEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill,
    point, prelude::*, px, relative, size,
};

use crate::widgets::theme::{self, FieldColors};

// Editing gestures the input owns. They are declared here and bound in
// [`default_key_bindings`] so a field behaves like a text field before any
// product shortcut is layered on top.
actions!(
    classveil_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        Cancel,
    ]
);

/// The keymap that makes [`TextInput`] editable, scoped to the `TextInput` key
/// context so a bare `Backspace` never reaches the shell's action table and
/// `Escape` inside a field stays the field's (DT-027's no-⌘-rule reasoning).
#[must_use]
pub fn default_key_bindings() -> Vec<gpui::KeyBinding> {
    let context = Some("TextInput");
    vec![
        gpui::KeyBinding::new("backspace", Backspace, context),
        gpui::KeyBinding::new("shift-backspace", Backspace, context),
        gpui::KeyBinding::new("delete", Delete, context),
        gpui::KeyBinding::new("left", Left, context),
        gpui::KeyBinding::new("right", Right, context),
        gpui::KeyBinding::new("shift-left", SelectLeft, context),
        gpui::KeyBinding::new("shift-right", SelectRight, context),
        gpui::KeyBinding::new("home", Home, context),
        gpui::KeyBinding::new("end", End, context),
        gpui::KeyBinding::new("cmd-a", SelectAll, context),
        gpui::KeyBinding::new("ctrl-a", SelectAll, context),
        gpui::KeyBinding::new("cmd-v", Paste, context),
        gpui::KeyBinding::new("ctrl-v", Paste, context),
        gpui::KeyBinding::new("cmd-x", Cut, context),
        gpui::KeyBinding::new("ctrl-x", Cut, context),
        gpui::KeyBinding::new("cmd-c", Copy, context),
        gpui::KeyBinding::new("ctrl-c", Copy, context),
        gpui::KeyBinding::new("enter", Submit, context),
        gpui::KeyBinding::new("escape", Cancel, context),
    ]
}

/// What the control reports back to the shell: the *current* text, never an
/// interpretation of it.
type Handler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// A single-line text field: gpui's input protocol plus caret, selection,
/// placeholder and mouse caret placement.
pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    /// The shaped line of the previous frame, which is what lets
    /// [`EntityInputHandler::bounds_for_range`] place the IME candidate window
    /// and [`TextInput::place_caret`] map a click to an offset.
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    monospace: bool,
    disabled: bool,
    /// The resolved colours, taken from the palette the shell is rendering with
    /// (`theme::FieldColors`) rather than from a global style table.
    colors: FieldColors,
    on_change: Option<Handler>,
    on_submit: Option<Handler>,
    on_cancel: Option<Handler>,
}

impl TextInput {
    /// An empty field. The owner holds the entity for the lifetime of the view
    /// it sits in, so the caret and selection survive a rebuild.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: SharedString::default(),
            placeholder: SharedString::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            monospace: false,
            disabled: false,
            colors: FieldColors::new(&crate::style::LIGHT),
            on_change: None,
            on_submit: None,
            on_cancel: None,
        }
    }

    // --- construction-time configuration ---

    #[must_use]
    pub fn with_value(mut self, value: impl Into<SharedString>) -> Self {
        let value: SharedString = value.into();
        self.content = Self::one_line(&value).into_owned().into();
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Renders in the mono family, which is how the prototype shows a path.
    #[must_use]
    pub fn mono(mut self, mono: bool) -> Self {
        self.monospace = mono;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The palette this field paints with. The shell passes the one it renders
    /// with, so a theme switch cannot leave a field in the old colours.
    #[must_use]
    pub fn colors(mut self, colors: FieldColors) -> Self {
        self.colors = colors;
        self
    }

    /// Same palette, applied to a field the shell already owns. The find box is
    /// built once and lives across theme switches, so the colours have to be
    /// refreshable without rebuilding the entity (which would drop the caret).
    pub fn set_colors(&mut self, colors: FieldColors) {
        self.colors = colors;
    }

    #[must_use]
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.set_on_change(handler);
        self
    }

    /// A change handler attached after the entity exists, for the same reason
    /// [`TextInput::set_on_submit`] needs one: the shell that listens has to
    /// reference the field's own entity.
    pub fn set_on_change(&mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) {
        self.on_change = Some(Rc::new(handler));
    }

    #[must_use]
    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    /// A submit handler attached after the entity exists.
    ///
    /// The find box needs the shell's own [`gpui::Entity`] to run a search, and
    /// that handle is only available once the view is built — so a builder method
    /// cannot express it. This is the same handler, assigned one step later.
    pub fn set_on_submit(&mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) {
        self.on_submit = Some(Rc::new(handler));
    }

    #[must_use]
    pub fn on_cancel(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    // --- read side ---

    /// The current text, verbatim.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.content
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    #[must_use]
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// Replaces the whole value from outside the editing pipeline — a dialog, a
    /// drop or a shell-routed paste. Deliberately does **not** fire
    /// [`TextInput::on_change`]: the shell set the value, so re-entering the
    /// shell would be a feedback loop. The caret goes to the end, which is where
    /// a user expects to keep typing.
    pub fn set_value(&mut self, value: &str, cx: &mut Context<Self>) {
        let value = Self::one_line(value);
        let len = value.len();
        self.content = value.into_owned().into();
        self.selected_range = len..len;
        self.marked_range = None;
        cx.notify();
    }

    /// Collapses line endings into a single space.
    ///
    /// This is a *single-line* field, and gpui's `shape_line` asserts that its
    /// text holds no newline — a stray one from a drop or a clipboard would
    /// panic the frame rather than show up as a wrapped value. Endings are
    /// flattened instead of dropped, so pasting a copied list still reads well.
    fn one_line(text: &str) -> std::borrow::Cow<'_, str> {
        if !text.contains(['\n', '\r']) {
            return std::borrow::Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut pending = false;
        for ch in text.chars() {
            if ch == '\n' || ch == '\r' {
                pending = true;
                continue;
            }
            if pending {
                out.push(' ');
                pending = false;
            }
            out.push(ch);
        }
        std::borrow::Cow::Owned(out)
    }

    /// Selects the whole value, so ⌘F into the find box lets the user overwrite
    /// the previous query with one keystroke.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    // --- editing primitives, all pure so they are testable without a frame ---

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// Clamps to a `char` boundary: an IME or a platform could hand us a UTF-16
    /// offset that decodes into the middle of a multi-byte unit, and slicing
    /// there would panic inside the frame.
    fn clamp(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.content.len());
        while offset > 0 && !self.content.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    fn set_caret(&mut self, offset: usize) {
        let offset = self.clamp(offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
    }

    fn move_to(&mut self, offset: usize, extend: bool) {
        let offset = self.clamp(offset);
        let anchor = if extend { self.cursor_offset() } else { offset };
        if anchor <= offset {
            self.selected_range = anchor..offset;
            self.selection_reversed = false;
        } else {
            self.selected_range = offset..anchor;
            self.selection_reversed = true;
        }
    }

    /// One character left, over bytes, so a CJK path never splits.
    fn previous_offset(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        self.content[..offset]
            .chars()
            .next_back()
            .map_or(0, |ch| offset - ch.len_utf8())
    }

    fn next_offset(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        self.content[offset..]
            .chars()
            .next()
            .map_or(offset, |ch| offset + ch.len_utf8())
    }

    /// Applies an edit and returns the caret offset it leaves behind.
    fn splice(&mut self, range: Range<usize>, text: &str) -> usize {
        let text = Self::one_line(text);
        let start = self.clamp(range.start);
        let end = self.clamp(range.end).max(start);
        let mut next = String::with_capacity(self.content.len() + text.len());
        next.push_str(&self.content[..start]);
        next.push_str(&text);
        next.push_str(&self.content[end..]);
        self.content = next.into();
        start + text.len()
    }

    /// The single mutation funnel: every edit, from any source, lands here, so
    /// `on_change` can never be forgotten by a new code path (§9.3 discipline
    /// applied to the widget itself).
    fn replace_range(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let caret = self.splice(range, text);
        self.set_caret(caret);
        cx.notify();
        self.emit_change(window, cx);
    }

    fn emit_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handler) = self.on_change.clone() else {
            return;
        };
        let content = self.content.clone();
        handler(&content, window, cx);
    }

    fn selected_text(&self) -> String {
        self.content[self.selected_range.clone()].to_string()
    }

    /// Maps a click inside the painted field to a text offset. Falls back to the
    /// ends when there is no shaped line yet (the first frame).
    fn place_caret(&mut self, position: Point<Pixels>) {
        let index = match (self.last_layout.as_ref(), self.last_bounds) {
            (Some(line), Some(bounds)) => line.closest_index_for_x(position.x - bounds.left()),
            (Some(line), None) => line.closest_index_for_x(position.x),
            (None, Some(bounds)) => {
                if position.x < bounds.center().x {
                    0
                } else {
                    self.content.len()
                }
            }
            (None, None) => return,
        };
        self.set_caret(self.clamp(index));
    }

    // --- actions ---

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let mut range = self.selected_range.clone();
        if range.is_empty() {
            range.start = self.previous_offset(range.start);
        }
        self.replace_range(range, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let mut range = self.selected_range.clone();
        if range.is_empty() {
            range.end = self.next_offset(range.end);
        }
        self.replace_range(range, "", window, cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.previous_offset(self.selected_range.start)
        } else {
            self.selected_range.start
        };
        self.move_to(offset, false);
        cx.notify();
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.next_offset(self.selected_range.end)
        } else {
            self.selected_range.end
        };
        self.move_to(offset, false);
        cx.notify();
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let offset = self.previous_offset(self.cursor_offset());
        self.move_to(offset, true);
        cx.notify();
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let offset = self.next_offset(self.cursor_offset());
        self.move_to(offset, true);
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, false);
        cx.notify();
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let len = self.content.len();
        self.move_to(len, false);
        cx.notify();
    }

    fn select_all_action(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all(cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let selected = self.selected_text();
        if selected.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(selected));
        let range = self.selected_range.clone();
        self.replace_range(range, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        // A path is single-line by construction: `splice` flattens any line
        // ending the clipboard hands over, so a copied list still yields a
        // usable value instead of a value the field cannot paint.
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let range = self.selected_range.clone();
        self.replace_range(range, &text, window, cx);
    }

    fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        let handler = self.on_submit.clone();
        let content = self.content.clone();
        self.marked_range = None;
        let len = self.content.len();
        self.set_caret(len);
        cx.notify();
        if let Some(handler) = handler {
            handler(&content, window, cx);
        }
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        let handler = self.on_cancel.clone();
        cx.notify();
        if let Some(handler) = handler {
            handler(&self.content, window, cx);
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The UTF-16 ↔ UTF-8 bridge the platform IME requires. gpui 0.2.2 exports no
/// helpers for this (`EntityInputHandler` speaks UTF-16 by contract), so the
/// conversion lives with the only type that speaks it.
impl TextInput {
    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf16_count = 0;
        for (byte_offset, ch) in self.content.char_indices() {
            if utf16_count >= offset {
                return byte_offset;
            }
            utf16_count += ch.len_utf16();
        }
        self.content.len()
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        for (byte_offset, ch) in self.content.char_indices() {
            if byte_offset >= offset {
                return utf16_offset;
            }
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        // Committing ends the composition: the mark must not outlive the text it
        // marked, or the next keystroke would replace an underlined ghost.
        self.marked_range = None;
        self.replace_range(range, text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        // Composing text is *not* a committed edit: `splice` runs without
        // `emit_change`, so the shell never searches against half an IME word.
        let text = Self::one_line(text);
        let caret = self.splice(range, &text);
        self.marked_range = Some(caret - text.len()..caret);
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .unwrap_or_else(|| caret..caret);
        self.selection_reversed = false;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let bounds = self.last_bounds.unwrap_or(element_bounds);
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line = self.last_layout.as_ref()?;
        let bounds = self.last_bounds?;
        // The contract is UTF-16, the layout speaks UTF-8 bytes.
        let utf8_index = line.index_for_x(position.x - bounds.origin.x)?;
        Some(self.offset_to_utf16(utf8_index))
    }
}

/// The measured, painted text area. Kept out of the wrapper `div` because the
/// caret and the selection band are drawn from the *shaped* line, and gpui only
/// hands a shaped line to code that lays it out itself.
struct TextElement {
    input: Entity<TextInput>,
}

/// What `prepaint` produced for `paint`, so nothing is shaped twice per frame.
struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let is_placeholder = input.content.is_empty();
        let display_text = if is_placeholder {
            input.placeholder.clone()
        } else {
            input.content.clone()
        };
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();
        let colors = input.colors;
        let font = theme::font_for(&style, input.monospace);

        let run = TextRun {
            len: display_text.len(),
            font,
            color: if is_placeholder {
                colors.placeholder
            } else {
                colors.ink
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked_range.as_ref() {
            Some(marked) if !is_placeholder => {
                let end = marked.end.min(display_text.len());
                let start = marked.start.min(end);
                vec![
                    TextRun {
                        len: start,
                        ..run.clone()
                    },
                    TextRun {
                        len: end - start,
                        underline: Some(UnderlineStyle {
                            color: Some(colors.ink),
                            thickness: px(1.0),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun {
                        len: display_text.len() - end,
                        ..run
                    },
                ]
                .into_iter()
                .filter(|run| run.len > 0)
                .collect()
            }
            _ => vec![run],
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);
        let cursor_pos = line.x_for_index(cursor.min(line.len()));
        let selection_band = if is_placeholder || selected_range.is_empty() {
            None
        } else {
            Some(fill(
                Bounds::from_corners(
                    point(
                        bounds.left() + line.x_for_index(selected_range.start.min(line.len())),
                        bounds.top(),
                    ),
                    point(
                        bounds.left() + line.x_for_index(selected_range.end.min(line.len())),
                        bounds.bottom(),
                    ),
                ),
                colors.selection,
            ))
        };
        let caret = if is_placeholder || !selected_range.is_empty() {
            None
        } else {
            Some(fill(
                Bounds::new(
                    point(bounds.left() + cursor_pos, bounds.top()),
                    size(px(1.), bounds.size.height),
                ),
                colors.caret,
            ))
        };

        PrepaintState {
            line: Some(line),
            cursor: caret,
            selection: selection_band,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        if let Some(line) = prepaint.line.take() {
            // Left-anchored inside the padded wrapper: that keeps the caret and
            // the text on one x origin instead of a per-galley bearing.
            let _ = line.paint(bounds.origin, window.line_height(), window, cx);
            self.input.update(cx, |input, _cx| {
                input.last_layout = Some(line);
                input.last_bounds = Some(bounds);
            });
        }
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let focused = self.focus_handle.is_focused(window);
        let disabled = self.disabled;
        let colors = self.colors;
        div()
            .id("text-input")
            .relative()
            .w_full()
            .h(px(30.))
            .flex()
            .items_center()
            .px(px(6.))
            .rounded(px(6.))
            .border(theme::hairline())
            .key_context("TextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .bg(if disabled {
                colors.disabled
            } else {
                colors.fill
            })
            .border_color(if focused { colors.focus } else { colors.border })
            .when(disabled, |this| this.opacity(0.55))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all_action))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle);
                    this.place_caret(event.position);
                    cx.notify();
                }),
            )
            .child(TextElement { input: entity })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    /// Runs one editing gesture against the live entity, the way the platform
    /// would after a key press or an IME callback.
    fn edit(
        cx: &mut VisualTestContext,
        input: &Entity<TextInput>,
        run: impl FnOnce(&mut TextInput, &mut Window, &mut Context<TextInput>),
    ) {
        cx.update(|window, app| input.update(app, |this, cx| run(this, window, cx)));
    }

    fn value(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> String {
        input.read_with(cx, |input, _| input.value().to_owned())
    }

    #[gpui::test]
    fn utf16_offsets_roundtrip_through_cjk_and_astral_text(cx: &mut TestAppContext) {
        let (input, cx) =
            cx.add_window_view(|_window, cx| TextInput::new(cx).with_value("反编译 A😀B"));
        // CJK is 3 bytes / 1 UTF-16 unit, the emoji 4 bytes / 2 units. A naive
        // `len * 2` conversion corrupts both, so every boundary must round-trip.
        for (byte, units) in [
            (0usize, 0usize),
            (3, 1),
            (6, 2),
            (9, 3),
            (10, 4),
            (11, 5),
            (15, 7),
            (16, 8),
        ] {
            let utf16 = input.read_with(cx, |input, _| input.offset_to_utf16(byte));
            let back = input.read_with(cx, |input, _| input.offset_from_utf16(utf16));
            assert_eq!(utf16, units, "byte {byte} is not unit {units}");
            assert_eq!(back, byte, "byte {byte} -> utf16 {utf16} -> byte {back}");
        }
        // 3 CJK (3 bytes each) + a space + `A` + the emoji (4 bytes) + `B`
        // = 16 bytes, carried as 8 UTF-16 units.
        assert_eq!(input.read_with(cx, |input, _| input.content.len()), 16);
        assert_eq!(input.read_with(cx, |input, _| input.offset_to_utf16(16)), 8);
        // A platform may address the *interior* of a character — a stray byte
        // offset, a lone surrogate. There the mapping is lossy by construction,
        // so what must hold is that it still lands on a boundary.
        for byte in [1usize, 2, 4, 7, 12, 13, 14] {
            let resolved = input.read_with(cx, |input, _| {
                input.offset_from_utf16(input.offset_to_utf16(byte))
            });
            assert!(
                input.read_with(cx, |input, _| input.content.is_char_boundary(resolved)),
                "byte {byte} resolved to {resolved}, which slices a character"
            );
        }
        // One unit past the emoji's high surrogate is its low surrogate: that may
        // not resolve between them.
        let half = input.read_with(cx, |input, _| {
            input.offset_from_utf16(input.offset_to_utf16(11) + 1)
        });
        assert_eq!(half, 15, "a split surrogate resolves past the whole glyph");
    }

    #[gpui::test]
    fn typing_and_deleting_never_split_a_multi_byte_char(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|_window, cx| TextInput::new(cx));
        edit(cx, &input, |this, window, cx| {
            this.replace_text_in_range(None, "反编译abc", window, cx)
        });
        assert_eq!(value(&input, cx), "反编译abc");
        // Backspace walks whole characters, not bytes.
        for expect in ["反编译ab", "反编译a", "反编译"] {
            edit(cx, &input, |this, window, cx| {
                this.backspace(&Backspace, window, cx)
            });
            assert_eq!(value(&input, cx), expect);
        }
        edit(cx, &input, |this, window, cx| this.home(&Home, window, cx));
        edit(cx, &input, |this, window, cx| {
            this.delete(&Delete, window, cx)
        });
        assert_eq!(value(&input, cx), "编译");
        // Clearing everything must not panic on a char boundary.
        for _ in 0..4 {
            edit(cx, &input, |this, window, cx| {
                this.select_all_action(&SelectAll, window, cx);
                this.backspace(&Backspace, window, cx);
            });
        }
        assert_eq!(value(&input, cx), "");
    }

    #[gpui::test]
    fn arrows_and_selection_walk_whole_characters(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|_window, cx| TextInput::new(cx).with_value("反编译"));
        edit(cx, &input, |this, window, cx| {
            this.end(&End, window, cx);
            this.select_left(&SelectLeft, window, cx);
        });
        assert_eq!(
            input.read_with(cx, |input, _| input.selected_text()),
            "译",
            "one shift-left selects one CJK character"
        );
        edit(cx, &input, |this, window, cx| this.left(&Left, window, cx));
        assert!(
            input
                .read_with(cx, |input, _| input.selected_range.clone())
                .is_empty(),
            "a plain arrow collapses the selection"
        );
        assert_eq!(
            input.read_with(cx, |input, _| input.cursor_offset()),
            6,
            "it collapses onto the selection's edge, never into a glyph"
        );
        edit(cx, &input, |this, window, cx| this.left(&Left, window, cx));
        assert_eq!(
            input.read_with(cx, |input, _| input.cursor_offset()),
            3,
            "and the next press walks one whole character, not one byte"
        );
    }

    #[gpui::test]
    fn a_composing_edit_does_not_fire_on_change(cx: &mut TestAppContext) {
        // The shell searches as you type, so an in-progress IME composition must
        // not be reported as a committed value (it would flash a partial word),
        // while the commit *must* be reported (otherwise the search never runs).
        let reports = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let logged = reports.clone();
        let (input, cx) = cx.add_window_view(move |_window, cx| {
            TextInput::new(cx).on_change(move |value, _window, _cx| {
                logged.borrow_mut().push(value.to_owned());
            })
        });
        edit(cx, &input, |this, window, cx| {
            this.replace_and_mark_text_in_range(None, "反", None, window, cx)
        });
        assert_eq!(value(&input, cx), "反");
        assert_eq!(
            input.read_with(cx, |input, _| input.marked_range.clone()),
            Some(0..3)
        );
        assert!(
            reports.borrow().is_empty(),
            "composing text is not a committed edit: {reports:?}"
        );
        // Committing the composition replaces the mark and reports once.
        edit(cx, &input, |this, window, cx| {
            this.replace_text_in_range(None, "编译", window, cx)
        });
        assert_eq!(value(&input, cx), "编译");
        assert_eq!(
            input.read_with(cx, |input, _| input.marked_range.clone()),
            None
        );
        assert_eq!(&*reports.borrow(), &["编译".to_string()]);
    }

    #[gpui::test]
    fn copy_and_paste_round_trip_through_the_clipboard(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|_window, cx| TextInput::new(cx).with_value("a b"));
        edit(cx, &input, |this, window, cx| {
            this.select_all_action(&SelectAll, window, cx);
            this.copy(&Copy, window, cx);
        });
        assert_eq!(
            cx.read_from_clipboard().and_then(|i| i.text()),
            Some("a b".into()),
            "gpui owns the clipboard, not the shell"
        );
        // A pasted multi-line payload is flattened rather than rejected: this is
        // a single-line field, and gpui cannot even shape a line carrying `\n`.
        edit(cx, &input, |this, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("x\n\ny".to_string()));
            this.select_all_action(&SelectAll, window, cx);
            this.paste(&Paste, window, cx);
        });
        assert_eq!(value(&input, cx), "x y");
        // The same rule guards the programmatic side, so a drop or a shell
        // rewrite cannot put the field into a state it cannot paint.
        edit(cx, &input, |this, _window, cx| {
            this.set_value("C:\\temp\\a.jar\n", cx)
        });
        assert_eq!(value(&input, cx), "C:\\temp\\a.jar");
    }

    #[gpui::test]
    fn every_input_binding_parses(cx: &mut TestAppContext) {
        // `KeyBinding::new` panics on an unparseable keystroke, so the keymap is
        // only trustworthy if a test builds it.
        cx.update(|app| app.bind_keys(default_key_bindings()));
    }
}
