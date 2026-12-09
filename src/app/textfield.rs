//! One-line text field: real text measuring, scrolling that follows the caret, selection,
//! mouse placing of the caret. The text itself lives in `IptiviApp` (see `field_ref`).

use super::*;
use gpui::{
    Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    MouseDownEvent, MouseMoveEvent, Pixels, ShapedText, Style, TextAlign, TextRun, point, size,
};
use std::cell::{Cell, RefCell};
use std::panic::Location;
use std::rc::Rc;

/// What the last paint of a field looked like: needed to turn a mouse position into a character.
pub(super) struct FieldGeom {
    shaped: Rc<ShapedText>,
    text: String,
    left: Pixels,
    scroll: Pixels,
    line_h: Pixels,
}

pub(super) type Geoms = Rc<RefCell<HashMap<FocusedInput, FieldGeom>>>;

/// Display text of a field: the password shows dots (same number of characters).
fn shown(value: &str, mask: bool) -> String {
    if mask {
        "•".repeat(value.chars().count())
    } else {
        value.to_string()
    }
}

pub(super) struct TextField {
    which: FocusedInput,
    text: String,
    placeholder: &'static str,
    color: gpui::Hsla,
    placeholder_color: gpui::Hsla,
    focused: bool,
    cursor: usize,
    selection: Option<(usize, usize)>,
    scroll: Rc<Cell<f32>>,
    geoms: Geoms,
}

impl IntoElement for TextField {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextField {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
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
        style.min_size.width = px(0.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_h = window.line_height();
        let empty = self.text.is_empty();
        let (text, color) = if empty {
            (self.placeholder.to_string(), self.placeholder_color)
        } else {
            (self.text.clone(), self.color)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
            letter_spacing: None,
        };
        let Ok(shaped) = window
            .text_system()
            .shape_text(text.clone(), font_size, &[run], None, None)
        else {
            return;
        };
        let shaped = Rc::new(shaped);

        // Where the caret is, measured in pixels from the start of the text.
        let caret_byte = textedit::byte_of_char(&self.text, self.cursor);
        let caret_x = if empty || !self.focused {
            px(0.)
        } else {
            shaped
                .visual_position_for_byte_index(caret_byte, line_h)
                .map_or(px(0.), |p| p.x)
        };
        // The view moves only when the caret reaches an edge; never past the end of the text.
        let mut scroll = if self.focused { px(self.scroll.get()) } else { px(0.) };
        if self.focused {
            let edge = px(2.);
            if caret_x < scroll {
                scroll = caret_x;
            } else if caret_x > scroll + bounds.size.width - edge {
                scroll = caret_x - bounds.size.width + edge;
            }
            let max_scroll = (shaped.width() + edge - bounds.size.width).max(px(0.));
            scroll = scroll.clamp(px(0.), max_scroll);
            self.scroll.set(f32::from(scroll));
        }

        let origin = point(bounds.origin.x - scroll, bounds.origin.y);
        window.with_content_mask(
            Some(ContentMask {
                bounds,
                fade_out: Default::default(),
            }),
            |window| {
                if let (true, Some((a, b))) = (self.focused, self.selection) {
                    let range = textedit::byte_of_char(&self.text, a)..textedit::byte_of_char(&self.text, b);
                    for r in shaped.selection_bounds(range, line_h) {
                        let quad = Bounds::new(
                            point(origin.x + r.origin.x, bounds.origin.y),
                            size(r.size.width, line_h),
                        );
                        window.paint_quad(gpui::PaintQuad::new(quad).background(gpui::rgba(0x2563EB99)));
                    }
                }
                let _ = shaped.paint(origin, line_h, TextAlign::Left, None, window, cx);
                if self.focused {
                    let caret = Bounds::new(point(origin.x + caret_x, bounds.origin.y), size(px(2.), line_h));
                    window.paint_quad(gpui::PaintQuad::new(caret).background(rgb(crate::theme::TEXT)));
                }
            },
        );

        self.geoms.borrow_mut().insert(
            self.which.clone(),
            FieldGeom {
                shaped,
                text: if empty { String::new() } else { self.text.clone() },
                left: bounds.origin.x,
                scroll,
                line_h,
            },
        );
    }
}

impl IptiviApp {
    /// The field element for `which`; `placeholder_color` is the colour of the hint text.
    pub(super) fn text_field(
        &self,
        which: &FocusedInput,
        placeholder: &'static str,
        color: gpui::Rgba,
        placeholder_color: gpui::Rgba,
    ) -> TextField {
        let value = self.field_ref(which).map(String::as_str).unwrap_or("");
        let focused = self.focused_input == *which;
        TextField {
            which: which.clone(),
            text: shown(value, *which == FocusedInput::XtreamPass),
            placeholder,
            color: gpui::rgb_to_hsla(color),
            placeholder_color: gpui::rgb_to_hsla(placeholder_color),
            focused,
            cursor: self.input_cursor,
            selection: focused
                .then(|| textedit::selection(value, self.input_cursor, self.selection_anchor))
                .flatten(),
            scroll: Rc::clone(&self.input_scroll),
            geoms: Rc::clone(&self.field_geoms),
        }
    }

    /// Character under a window x position, by the layout of the last paint.
    fn field_index_at(&self, which: &FocusedInput, x: Pixels) -> Option<usize> {
        let geoms = self.field_geoms.borrow();
        let g = geoms.get(which)?;
        if g.text.is_empty() {
            return Some(0);
        }
        let p = point(x - g.left + g.scroll, g.line_h / 2.);
        let byte = g
            .shaped
            .closest_byte_index_for_pixel_point(p, g.line_h)
            .unwrap_or_else(|b| b);
        Some(textedit::char_of_byte(&g.text, byte))
    }

    /// Left button down on a field: focus, place the caret, select a word (double) or all (triple).
    pub(super) fn field_mouse_down(&mut self, which: &FocusedInput, ev: &MouseDownEvent) {
        let idx = self.field_index_at(which, ev.position.x).unwrap_or(0);
        if self.focused_input != *which {
            self.focused_input = which.clone();
            self.input_scroll.set(0.0);
            self.selection_anchor = None;
        }
        let len = self.field_ref(which).map_or(0, |s| textedit::end(s));
        let idx = idx.min(len);
        match ev.click_count {
            0 | 1 => {
                if ev.modifiers.shift {
                    self.selection_anchor.get_or_insert(self.input_cursor);
                } else {
                    self.selection_anchor = Some(idx);
                }
                self.input_cursor = idx;
                self.field_dragging = true;
            }
            2 => {
                let (a, b) = self.field_ref(which).map_or((0, 0), |s| textedit::word_at(s, idx));
                self.selection_anchor = Some(a);
                self.input_cursor = b;
            }
            _ => {
                self.selection_anchor = Some(0);
                self.input_cursor = len;
            }
        }
    }

    /// Pointer moves with the button held after `field_mouse_down`: the selection follows.
    pub(super) fn field_mouse_move(&mut self, which: &FocusedInput, ev: &MouseMoveEvent) -> bool {
        if !self.field_dragging || self.focused_input != *which {
            return false;
        }
        if let Some(idx) = self.field_index_at(which, ev.position.x) {
            let len = self.field_ref(which).map_or(0, |s| textedit::end(s));
            self.input_cursor = idx.min(len);
        }
        true
    }

    pub(super) fn field_mouse_up(&mut self) {
        self.field_dragging = false;
        if self.selection_anchor == Some(self.input_cursor) {
            self.selection_anchor = None;
        }
    }

    /// Wraps a field element into the box the screens use: mouse handling included.
    pub(super) fn field_mouse(&self, which: FocusedInput, cx: &mut Context<Self>) -> gpui::Div {
        let (w1, w2, w3) = (which.clone(), which.clone(), which);
        div()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.field_mouse_down(&w1, ev);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if this.field_mouse_move(&w2, ev) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.field_mouse_up();
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.field_mouse_up();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    this.focus_input(w3.clone());
                    if let Some(text) = cx
                        .read_from_primary()
                        .or_else(|| cx.read_from_clipboard())
                        .and_then(|item| item.text())
                    {
                        this.paste_into_focused(&text);
                    }
                    cx.notify();
                }),
            )
    }
}
