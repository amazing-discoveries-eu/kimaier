use gpui::{
    AnyWindowHandle, App, Bounds, Context, FocusHandle, Hsla, KeyDownEvent, Pixels, Size, TextRun,
    Window, WindowBounds, WindowKind, WindowOptions, div, point, prelude::*, px, size,
};

use super::{appearance::Theme, scrollbar::Scrollbar};

const ROW_HEIGHT: Pixels = px(26.);
const FRAME: Pixels = px(2.);
const GAP: Pixels = px(2.);
const SCREEN_MARGIN: Pixels = px(4.);

type SelectOption = Box<dyn Fn(i64, &mut App)>;

pub struct Dropdown {
    options: Vec<(i64, String)>,
    focused_index: usize,
    selected: i64,
    focus: FocusHandle,
    scrollbar: Scrollbar,
    select: SelectOption,
    parent: AnyWindowHandle,
}

impl Dropdown {
    pub fn new(
        options: Vec<(i64, String)>,
        selected: i64,
        select: SelectOption,
        parent: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focused_index = options
            .iter()
            .position(|(id, _)| *id == selected)
            .unwrap_or(0);
        let focus = cx.focus_handle();
        let scrollbar = Scrollbar::default();
        scrollbar.scroll.scroll_to_item(focused_index);
        cx.observe_window_activation(window, |_, window, _| {
            if !window.is_window_active() {
                window.remove_window();
            }
        })
        .detach();
        window.focus(&focus, cx);
        Self {
            options,
            focused_index,
            selected,
            focus,
            scrollbar,
            select,
            parent,
        }
    }

    pub fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.options.len() - 1;
        self.focused_index = match event.keystroke.key.as_str() {
            "up" => self.focused_index.saturating_sub(1),
            "down" => (self.focused_index + 1).min(last),
            "home" => 0,
            "end" => last,
            "enter" | "space" => {
                self.commit(self.options[self.focused_index].0, window, cx);
                return;
            }
            "escape" | "tab" => {
                self.request_close(window, cx, true);
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.scrollbar.scroll.scroll_to_item(self.focused_index);
        cx.notify();
    }

    fn commit(&self, id: i64, window: &mut Window, cx: &mut App) {
        (self.select)(id, cx);
        self.request_close(window, cx, true);
    }

    pub fn request_close(&self, window: &mut Window, cx: &mut App, restore_parent: bool) {
        // AppKit delivers key-window changes asynchronously. Let the activation
        // observer remove the popup after GPUI has received its focus-loss event.
        let wait_for_blur = cfg!(target_os = "macos") && window.is_window_active();
        if !wait_for_blur {
            window.remove_window();
        }
        if wait_for_blur || restore_parent {
            let parent = self.parent;
            let popup = window.window_handle();
            cx.defer(move |cx| {
                if parent
                    .update(cx, |_, window, _| window.activate_window())
                    .is_err()
                    && wait_for_blur
                {
                    let _ = popup.update(cx, |_, window, _| window.remove_window());
                }
            });
        }
    }
}

impl Render for Dropdown {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::from_window(window);
        let highlight = Hsla::from(theme.focus).opacity(0.17);
        div()
            .id("dropdown")
            .role(gpui::Role::ListBox)
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .bg(theme.field)
            .text_color(theme.text)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("options")
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scrollbar.scroll)
                    .children(self.options.iter().enumerate().map(|(index, (id, name))| {
                        let id = *id;
                        div()
                            .id(("option", index))
                            .child(div().truncate().child(name.clone()))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |view, _, window, cx| view.commit(id, window, cx)),
                            )
                            .role(gpui::Role::ListBoxOption)
                            .aria_selected(id == self.selected)
                            .w_full()
                            .h(ROW_HEIGHT)
                            .flex_shrink_0()
                            .justify_start()
                            .px(px(8.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .when(index == self.focused_index, |row| row.bg(highlight))
                            .hover(move |style| style.bg(highlight))
                    })),
            )
            .child(self.scrollbar.overlay(theme))
    }
}

pub fn window_options(
    window: &Window,
    anchor: Bounds<Pixels>,
    options: &[(i64, String)],
    cx: &App,
) -> WindowOptions {
    let display = window.display(cx).or_else(|| cx.primary_display());
    let screen = display.as_ref().map_or_else(
        || Bounds::new(point(px(0.), px(0.)), size(px(1024.), px(768.))),
        |display| display.visible_bounds(),
    );
    let font = window.text_style().font();
    let widest = options
        .iter()
        .map(|(_, label)| {
            let text = label.clone().into();
            let run = TextRun {
                len: label.len(),
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(text, px(12.), &[run], None)
                .width
        })
        .max()
        .unwrap_or(px(0.));

    let parent_bounds = if cfg!(target_os = "linux") {
        window.inner_window_bounds().get_bounds()
    } else {
        window.bounds()
    };
    let mut origin = parent_bounds.origin + anchor.origin;
    if cfg!(target_os = "macos") {
        // AppKit reports the full frame. GPUI lays out the anchor in the content view.
        origin.y += (parent_bounds.size.height - window.viewport_size().height).max(px(0.));
    }
    let anchor_on_screen = Bounds::new(origin, anchor.size);
    let bounds = popup_bounds(
        screen,
        anchor_on_screen,
        size(
            (widest + px(22.)).max(anchor.size.width),
            ROW_HEIGHT * options.len() as f32 + FRAME,
        ),
    );
    WindowOptions {
        kind: WindowKind::PopUp,
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display.map(|display| display.id()),
        focus: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

fn popup_bounds(
    screen: Bounds<Pixels>,
    anchor: Bounds<Pixels>,
    desired: Size<Pixels>,
) -> Bounds<Pixels> {
    let left = screen.left() + SCREEN_MARGIN;
    let top = screen.top() + SCREEN_MARGIN;
    let right = screen.right() - SCREEN_MARGIN;
    let bottom = screen.bottom() - SCREEN_MARGIN;
    let width = desired.width.min(right - left);
    let height = desired.height.min(bottom - top);
    let below = anchor.bottom() + GAP;
    let above = anchor.top() - GAP - height;
    let y = if below + height > bottom && above >= top {
        above
    } else {
        below
    };
    Bounds::new(
        point(
            anchor.left().clamp(left, right - width),
            y.clamp(top, bottom - height),
        ),
        size(width, height),
    )
}

#[cfg(target_os = "linux")]
pub fn anchored_options(
    options: &WindowOptions,
    parent: AnyWindowHandle,
    anchor: Bounds<Pixels>,
) -> WindowOptions {
    use gpui::popup::{
        PopupAnchor, PopupConstraintAdjustment as Adjustment, PopupGravity, PopupOptions,
    };

    WindowOptions {
        kind: WindowKind::AnchoredPopup(PopupOptions {
            parent,
            anchor_rect: anchor,
            anchor: PopupAnchor::BottomLeft,
            gravity: PopupGravity::BottomRight,
            constraint_adjustment: Adjustment::FLIP_Y
                | Adjustment::SLIDE_X
                | Adjustment::SLIDE_Y
                | Adjustment::RESIZE_X
                | Adjustment::RESIZE_Y,
            offset: point(px(0.), GAP),
            grab: true,
        }),
        titlebar: None,
        window_bounds: options.window_bounds,
        display_id: options.display_id,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_uses_display_space_below_or_above_its_anchor() {
        let display = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.)));
        let anchor = Bounds::new(point(px(80.), px(128.)), size(px(150.), px(24.)));
        let desired = size(px(240.), px(340.));
        let menu = popup_bounds(display, anchor, desired);
        assert_eq!(menu.origin, point(px(80.), px(154.)));
        assert_eq!(menu.size, desired);

        let anchor = Bounds::new(point(px(740.), px(520.)), anchor.size);
        let menu = popup_bounds(display, anchor, desired);
        assert_eq!(menu.origin, point(px(556.), px(178.)));
        assert_eq!(menu.size, desired);
    }

    #[test]
    fn a_list_taller_than_the_display_is_limited_to_the_visible_screen() {
        let display = Bounds::new(point(px(-800.), px(24.)), size(px(800.), px(576.)));
        let anchor = Bounds::new(point(px(-200.), px(215.)), size(px(140.), px(24.)));
        let menu = popup_bounds(display, anchor, size(px(900.), px(1200.)));
        assert_eq!(menu.origin, point(px(-796.), px(28.)));
        assert_eq!(menu.size, size(px(792.), px(568.)));
    }
}
