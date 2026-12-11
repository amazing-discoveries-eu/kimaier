use std::{cell::Cell, rc::Rc};

use gpui::{
    Bounds, DispatchPhase, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    ScrollHandle, canvas, fill, point, prelude::*, px, size,
};

use super::appearance::Theme;

const WIDTH: Pixels = px(3.);
const HIT_WIDTH: Pixels = px(9.);
const MIN_THUMB: Pixels = px(16.);

#[derive(Default)]
pub struct Scrollbar {
    pub scroll: ScrollHandle,
    drag_offset: Rc<Cell<Option<Pixels>>>,
}

impl Scrollbar {
    pub fn overlay(&self, theme: Theme) -> impl IntoElement {
        let scroll = self.scroll.clone();
        let drag = self.drag_offset.clone();
        canvas(
            |bounds, _, _| bounds,
            move |_, track, window, _| {
                let max = scroll.max_offset().y;
                let Some(thumb) = thumb(track, max, scroll.offset().y) else {
                    drag.set(None);
                    return;
                };
                let color =
                    Hsla::from(theme.muted).opacity(if drag.get().is_some() { 0.9 } else { 0.65 });
                window.paint_quad(fill(thumb, color));

                let move_scroll = {
                    let scroll = scroll.clone();
                    move |position: Pixels, grab: Pixels| {
                        let travel = track.size.height - thumb.size.height;
                        let fraction = ((position - track.top() - grab) / travel).clamp(0., 1.);
                        scroll.set_offset(point(scroll.offset().x, -max * fraction));
                    }
                };
                let press = drag.clone();
                let press_scroll = move_scroll.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && event.button == MouseButton::Left
                        && track.contains(&event.position)
                    {
                        let grab = if (thumb.top()..=thumb.bottom()).contains(&event.position.y) {
                            event.position.y - thumb.top()
                        } else {
                            thumb.size.height / 2.
                        };
                        press.set(Some(grab));
                        press_scroll(event.position.y, grab);
                        window.refresh();
                        cx.stop_propagation();
                    }
                });
                let motion = drag.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && let Some(grab) = motion.get()
                    {
                        if event.pressed_button == Some(MouseButton::Left) {
                            move_scroll(event.position.y, grab);
                            cx.stop_propagation();
                        } else {
                            motion.set(None);
                        }
                        window.refresh();
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && event.button == MouseButton::Left
                        && drag.take().is_some()
                    {
                        window.refresh();
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .top(px(2.))
        .bottom(px(2.))
        .right_0()
        .w(HIT_WIDTH)
    }
}

fn thumb(track: Bounds<Pixels>, overflow: Pixels, offset: Pixels) -> Option<Bounds<Pixels>> {
    let height = track.size.height;
    if overflow <= px(0.) || height <= MIN_THUMB {
        return None;
    }
    let thumb_height = (height * (height / (height + overflow))).clamp(MIN_THUMB, height - px(1.));
    let progress = (-offset / overflow).clamp(0., 1.);
    Some(Bounds::new(
        point(
            track.right() - WIDTH - px(2.),
            track.top() + (height - thumb_height) * progress,
        ),
        size(WIDTH, thumb_height),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_appears_only_with_overflow_and_tracks_both_ends() {
        let track = Bounds::new(point(px(0.), px(4.)), size(HIT_WIDTH, px(100.)));
        assert!(thumb(track, px(0.), px(0.)).is_none());
        let top = thumb(track, px(100.), px(0.)).unwrap();
        let bottom = thumb(track, px(100.), px(-100.)).unwrap();
        assert_eq!(top.size, size(WIDTH, px(50.)));
        assert_eq!(top.top(), track.top());
        assert_eq!(bottom.bottom(), track.bottom());
    }
}
