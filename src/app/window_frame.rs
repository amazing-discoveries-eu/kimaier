use gpui::{
    CursorStyle, Decorations, Div, MouseButton, ResizeEdge, Window, WindowBackgroundAppearance,
    div, prelude::*, px,
};

use crate::ui::appearance::Theme;

pub(super) fn render(window: &Window, theme: Theme, content: Div) -> Div {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return content.bg(theme.background);
    };
    if window.is_fullscreen() {
        return content.bg(theme.background);
    }

    let rounded = !window.is_maximized() && !tiling.is_tiled();
    let corner = px(12.);
    let controls = window.window_controls();
    let titlebar = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(px(36.))
        .px(px(8.))
        .gap(px(4.))
        .bg(theme.field)
        .when(rounded, |bar| bar.rounded_t(corner))
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(13.))
        .text_color(theme.text)
        .child(
            div()
                .flex()
                .items_center()
                .flex_1()
                .h_full()
                .child("Kimaier")
                .on_mouse_down(MouseButton::Left, move |event, window, _| {
                    if event.click_count == 2 && controls.maximize {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                }),
        )
        .when(controls.minimize, |bar| {
            bar.child(
                button("minimize", "−", theme).on_click(|_, window, _| window.minimize_window()),
            )
        })
        .when(controls.maximize, |bar| {
            bar.child(button("maximize", "□", theme).on_click(|_, window, _| window.zoom_window()))
        })
        .child(
            button("close", "×", theme)
                .text_size(px(19.))
                .on_click(|_, window, _| window.remove_window()),
        );

    if rounded {
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
    }

    let frame = div().relative().size_full().child(
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.background)
            .when(rounded, |frame| {
                frame.rounded(corner).border_1().border_color(theme.border)
            })
            .child(titlebar)
            .child(div().flex_1().min_h_0().child(content)),
    );

    if window.is_maximized() {
        return frame;
    }

    let grip = px(5.);
    frame
        .when(!tiling.top, |frame| {
            frame.child(
                handle(ResizeEdge::Top, CursorStyle::ResizeUpDown)
                    .top_0()
                    .left(corner)
                    .right(corner)
                    .h(grip),
            )
        })
        .when(!tiling.bottom, |frame| {
            frame.child(
                handle(ResizeEdge::Bottom, CursorStyle::ResizeUpDown)
                    .bottom_0()
                    .left(corner)
                    .right(corner)
                    .h(grip),
            )
        })
        .when(!tiling.left, |frame| {
            frame.child(
                handle(ResizeEdge::Left, CursorStyle::ResizeLeftRight)
                    .left_0()
                    .top(corner)
                    .bottom(corner)
                    .w(grip),
            )
        })
        .when(!tiling.right, |frame| {
            frame.child(
                handle(ResizeEdge::Right, CursorStyle::ResizeLeftRight)
                    .right_0()
                    .top(corner)
                    .bottom(corner)
                    .w(grip),
            )
        })
        .when(!tiling.top && !tiling.left, |frame| {
            frame.child(
                handle(ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight)
                    .top_0()
                    .left_0()
                    .size(corner),
            )
        })
        .when(!tiling.top && !tiling.right, |frame| {
            frame.child(
                handle(ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft)
                    .top_0()
                    .right_0()
                    .size(corner),
            )
        })
        .when(!tiling.bottom && !tiling.left, |frame| {
            frame.child(
                handle(ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft)
                    .bottom_0()
                    .left_0()
                    .size(corner),
            )
        })
        .when(!tiling.bottom && !tiling.right, |frame| {
            frame.child(
                handle(ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight)
                    .bottom_0()
                    .right_0()
                    .size(corner),
            )
        })
}

fn handle(edge: ResizeEdge, cursor: CursorStyle) -> Div {
    div().absolute().occlude().cursor(cursor).on_mouse_down(
        MouseButton::Left,
        move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(edge);
        },
    )
}

fn button(id: &'static str, label: &'static str, theme: Theme) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .size(px(23.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.button)
        .hover(move |style| style.bg(theme.border))
        .cursor_pointer()
        .child(label)
}
